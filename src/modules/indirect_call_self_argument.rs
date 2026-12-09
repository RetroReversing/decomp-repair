//! indirect_call_self_argument: a call through a function-pointer local that m2c gave the pointer itself as its last
//! argument (`fp(x, fp);`: the register that held the callee is still live at the `jalr`), written as the call with
//! that argument dropped, the pointer cast to a `void` function of the remaining parameters (`((void (*)(void *)) fp)(x)`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 1125 -> 910): the target calls `jalr $a1`
//! with only `$a0` set up; m2c read `$a1` as an argument. `indirect_call_arity` keeps the pointer's own type; here the
//! declared type (`M2C_UNK (*fp)(void *, M2C_UNK)`) has to change at the call too.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "indirect_call_self_argument",
    families: &["indirect_call_self_argument"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "indirect_call_self_argument";

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn split_args(args: &str) -> Option<Vec<String>> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in args.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    (depth == 0).then(|| {
        if !cur.trim().is_empty() {
            out.push(cur.trim().to_string());
        }
        out
    })
}

/// `RET (*name)(PARAMS);` declarations: name -> parameter types.
fn pointers(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    for line in text.lines() {
        let t = line.trim();
        let Some(open) = t.find("(*") else { continue };
        let Some(close) = t[open..].find(')').map(|i| open + i) else { continue };
        let name = t[open + 2..close].trim();
        if name.is_empty() || !name.chars().all(is_ident_char) || !t.ends_with(");") || t.contains('=') {
            continue;
        }
        let params = &t[close + 1..t.len() - 1].trim();
        let Some(inner) = params.strip_prefix('(').and_then(|p| p.strip_suffix(')')) else { continue };
        if let Some(ps) = split_args(inner) {
            out.push((name.to_string(), ps));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (fp, params) in pointers(&text) {
        let needle = format!("{fp}(");
        let b = text.as_bytes();
        let mut child = text.clone();
        let mut changed = false;
        let mut hits: Vec<(usize, usize, String)> = vec![];
        for (p, _) in text.match_indices(&needle) {
            if p > 0 && (is_ident_char(b[p - 1] as char) || text[..p].trim_end().ends_with("(*")) {
                continue;
            }
            // the matching `)`
            let open = p + fp.len();
            let mut depth = 0;
            let mut close = None;
            for (i, c) in text[open..].char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(open + i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(close) = close else { continue };
            if !text[close + 1..].trim_start().starts_with(';') {
                continue;
            }
            let Some(args) = split_args(&text[open + 1..close]) else { continue };
            if args.len() < 2 || args.last().map(|a| a.as_str()) != Some(fp.as_str()) || args.len() != params.len() {
                continue;
            }
            let kept = &args[..args.len() - 1];
            let types = params[..params.len() - 1].join(", ");
            hits.push((p, close + 1, format!("((void (*)({types})){fp})({})", kept.join(", "))));
        }
        for (st, en, new) in hits.into_iter().rev() {
            child.replace_range(st..en, &new);
            changed = true;
        }
        if changed {
            let whole = format!("{pre}{child}{post}");
            if whole != src {
                out.push((cs(FAMILY), cs(&whole)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indirect_call_self_argument.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn drops_the_pointer_passed_to_itself() {
        let src = "void f(void) {\n    M2C_UNK (*fp)(void *, M2C_UNK);\n    fp = g->h;\n    if (fp != NULL) {\n        fp((p->m88), fp);\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1);
        assert!(k[0].contains("        ((void (*)(void *))fp)((p->m88));\n"), "{}", k[0]);
    }

    #[test]
    fn a_call_passing_something_else_is_left_alone() {
        let src = "void f(void) {\n    M2C_UNK (*fp)(void *, M2C_UNK);\n    fp(a, b);\n}\n";
        assert!(kids(src).is_empty());
    }
}
