//! stack_store_pair_sink: a value computed into a local and stored to a local array or struct at once (`y = e1;
//! out[1] = y;`), moved with its store below the independent assignments after it (`x = e0; y = e1; out[1] = y;`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 3670 -> 910): m2c wrote a projection's second
//! coordinate and its store to the stack before the first coordinate; the target computes the first one first. On a
//! function this large `statement_slide` reaches its cap of children before this statement, and `stored_pair_slide`
//! only reads stores to globals and members; this family only looks at stores to local arrays and structs.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_store_pair_sink",
    families: &["stack_store_pair_sink"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_store_pair_sink";
const REACH: usize = 3;
const LIMIT: usize = 12;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn words(t: &str) -> Vec<String> {
    t.split(|c: char| !is_ident_char(c)).filter(|w| is_ident(w)).map(str::to_string).collect()
}

/// `lhs = rhs;` on one line: (lhs, rhs).
fn assign(line: &str) -> Option<(String, String)> {
    let t = line.trim().strip_suffix(';')?;
    let (l, r) = t.split_once(" = ")?;
    let l = l.trim();
    if l.ends_with(['+', '-', '*', '/', '|', '&', '^', '<', '>', '!', '=']) || r.contains(" = ") {
        return None;
    }
    Some((l.to_string(), r.trim().to_string()))
}

/// The function's local arrays and structs (declarations of the form `T name[...];` or `T name;` with T not a scalar).
fn aggregates(text: &str) -> Vec<String> {
    let scalars = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "f64", "int", "char", "short", "long", "float", "double", "void"];
    let mut out = vec![];
    for line in text.lines() {
        let t = line.trim();
        let Some(body) = t.strip_suffix(';') else { continue };
        let w: Vec<&str> = body.split_whitespace().collect();
        if w.len() != 2 || !is_ident(w[0]) || w[0] == "return" {
            continue;
        }
        if let Some((n, _)) = w[1].split_once('[') {
            if is_ident(n) {
                out.push(n.to_string());
            }
        } else if is_ident(w[1]) && !scalars.contains(&w[0]) && !w[0].starts_with("M2C") {
            out.push(w[1].to_string());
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
    let locals = aggregates(&text);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    // the pairs moved by one statement each (`pair`, the line it goes below)
    let mut firsts: Vec<usize> = vec![];
    for n in 0..lines.len().saturating_sub(2) {
        let (Some((v, rhs)), Some((store, val))) = (assign(lines[n]), assign(lines[n + 1])) else { continue };
        let base: String = store.chars().take_while(|c| is_ident_char(*c)).collect();
        if !is_ident(&v) || val != v || !locals.contains(&base) || store == base || indent(lines[n]) != indent(lines[n + 1]) {
            continue;
        }
        let mut pair_words = words(&rhs);
        pair_words.extend([v.clone(), base.clone()]);
        // independent assignments after the pair, at the same depth
        let mut k = n + 2;
        while k < lines.len() && k < n + 2 + REACH {
            let Some((l, r)) = assign(lines[k]) else { break };
            let mine = words(&format!("{l} {r}"));
            let lhs_words = words(&l);
            let target: String = l.chars().take_while(|c| is_ident_char(*c)).collect();
            if indent(lines[k]) != indent(lines[n]) || mine.contains(&v) || mine.contains(&base)
                || lhs_words.iter().any(|w| pair_words.contains(w) && *w == target)
            {
                break;
            }
            k += 1;
            if k == n + 3 && firsts.last().is_none_or(|&f| n >= f + 3) {
                firsts.push(n);
            }
            let mut child: Vec<&str> = lines.clone();
            let pair: Vec<&str> = child.drain(n..n + 2).collect();
            let at = k - 2;
            for (j, l) in pair.into_iter().enumerate() {
                child.insert(at + j, l);
            }
            let whole = format!("{pre}{}{post}", child.concat());
            if whole != src {
                out.push((cs(FAMILY), cs(&whole)));
            }
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    // every pair of the function moved at once (a projection written twice moves in both copies)
    if firsts.len() > 1 {
        let mut child: Vec<&str> = lines.clone();
        for &n in &firsts {
            child.swap(n + 1, n + 2);
            child.swap(n, n + 1);
        }
        let whole = format!("{pre}{}{post}", child.concat());
        if whole != src {
            out.insert(0, (cs(FAMILY), cs(&whole)));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_store_pair_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    f32 out[3];\n    f32 x;\n    f32 y;\n    y = a * m[3];\n    out[1] = y;\n    x = a * m[0];\n    out[0] = x;\n}\n";

    #[test]
    fn moves_the_value_and_its_store_below_the_next_assignment() {
        let k = kids(SRC);
        assert_eq!(k[0], "void f(void) {\n    f32 out[3];\n    f32 x;\n    f32 y;\n    x = a * m[0];\n    y = a * m[3];\n    out[1] = y;\n    out[0] = x;\n}\n");
    }

    #[test]
    fn two_copies_move_together() {
        let two = SRC.replace("    out[0] = x;\n", "    out[0] = x;\n    y = b * m[3];\n    out[1] = y;\n    x = b * m[0];\n    out[0] = x;\n");
        let k = kids(&two);
        assert!(k[0].contains("    x = a * m[0];\n    y = a * m[3];\n    out[1] = y;\n    out[0] = x;\n    x = b * m[0];\n    y = b * m[3];\n"), "{}", k[0]);
    }

    #[test]
    fn a_dependent_statement_stops_it() {
        assert!(kids(&SRC.replace("x = a * m[0];", "x = y * m[0];")).is_empty());
    }
}
