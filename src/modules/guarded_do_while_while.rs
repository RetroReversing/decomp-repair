//! guarded_do_while_while: m2c's rotated `while` loop (`l = K; if (l < x) { do { t = x - s; x = t; } while (l < t); }`)
//! written back as the plain loop (`while (x > K) { x -= s; }`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 1070 -> 910): an angle wrapped into range by
//! two such loops. The bound held in a local gave it a saved float register and the step's copy a second one; written
//! as `while`, the bound is reloaded in each test as the target does. Both the bound and the step's temporary must be
//! used nowhere else.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_do_while_while",
    families: &["guarded_do_while_while"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_do_while_while";

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn count(text: &str, word: &str) -> usize {
    let b = text.as_bytes();
    text.match_indices(word)
        .filter(|(s, _)| {
            let e = s + word.len();
            (*s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
        })
        .count()
}

/// `a OP b` with OP one of `<`, `>`, `<=`, `>=`.
fn relation(t: &str) -> Option<(String, &'static str, String)> {
    for op in [" <= ", " >= ", " < ", " > "] {
        if let Some(p) = t.find(op) {
            return Some((t[..p].trim().to_string(), match op.trim() {
                "<" => "<",
                ">" => ">",
                "<=" => "<=",
                _ => ">=",
            }, t[p + op.len()..].trim().to_string()));
        }
    }
    None
}

fn flip(op: &str) -> &'static str {
    match op {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        _ => "<=",
    }
}

fn inner<'a>(t: &'a str, pre: &str, post: &str) -> Option<&'a str> {
    t.trim().strip_prefix(pre)?.strip_suffix(post)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut found: Vec<(usize, String)> = vec![];
    let mut n = 0;
    while n + 7 <= lines.len() {
        let w = &lines[n..n + 7];
        let indent: String = w[0].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let go = (|| -> Option<String> {
            let (l, k) = inner(w[0], "", ";")?.split_once(" = ")?;
            let cond = inner(w[1], "if (", ") {")?;
            (w[2].trim() == "do {").then_some(())?;
            let (t, step) = inner(w[3], "", ";")?.split_once(" = ")?;
            let (x2, t2) = inner(w[4], "", ";")?.split_once(" = ")?;
            let back = inner(w[5], "} while (", ");")?;
            (w[6].trim() == "}").then_some(())?;
            let (a, op, b) = relation(cond)?;
            // x is the side that is not l; the loop test is the guard with t for x
            let (x, op) = if a == l { (b.clone(), flip(op)) } else if b == l { (a.clone(), op) } else { return None };
            let back_ok = back == cond.replacen(&x, t, 1) || back == cond.replace(&x, t);
            if x2 != x || t2 != t || !back_ok {
                return None;
            }
            let (sx, rest) = step.split_once(' ')?;
            let (sop, amount) = rest.split_once(' ')?;
            if sx != x || !(sop == "-" || sop == "+") {
                return None;
            }
            // l and t: only these mentions (and their declarations)
            if count(&text, l) > 4 || count(&text, t) > 4 {
                return None;
            }
            Some(format!("{indent}while ({x} {op} {k}) {{\n{indent}    {x} {sop}= {amount};\n{indent}}}\n"))
        })();
        if let Some(new) = go {
            found.push((n, new));
            n += 7;
        } else {
            n += 1;
        }
    }
    if found.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&(usize, String)]| -> String {
        let mut out = String::new();
        let mut n = 0;
        while n < lines.len() {
            if let Some((_, new)) = chosen.iter().find(|(at, _)| *at == n) {
                out.push_str(new);
                n += 7;
            } else {
                out.push_str(lines[n]);
                n += 1;
            }
        }
        format!("{pre}{out}{post}")
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let all: Vec<&(usize, String)> = found.iter().collect();
    let mut sets: Vec<Vec<&(usize, String)>> = vec![all.clone()];
    if all.len() > 1 {
        sets.extend(all.iter().map(|f| vec![*f]));
    }
    for set in sets {
        let whole = build(&set);
        if whole != src && !out.iter().any(|(_, c)| c.iter().collect::<String>() == whole) {
            out.push((cs(FAMILY), cs(&whole)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_do_while_while.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    f32 l;\n    f32 t;\n    f32 m;\n    f32 u;\n    l = *(f32 *)0x218188;\n    if (l < A.y) {\n        do {\n            t = A.y - *(f32 *)0x21818C;\n            A.y = t;\n        } while (l < t);\n    }\n    m = *(f32 *)0x218190;\n    if (A.y < m) {\n        do {\n            u = A.y + *(f32 *)0x218194;\n            A.y = u;\n        } while (u < m);\n    }\n}\n";

    #[test]
    fn both_loops_as_while() {
        let k = kids(SRC);
        assert_eq!(k.len(), 3);
        assert!(k[0].contains("    while (A.y > *(f32 *)0x218188) {\n        A.y -= *(f32 *)0x21818C;\n    }\n    while (A.y < *(f32 *)0x218190) {\n        A.y += *(f32 *)0x218194;\n    }\n"), "{}", k[0]);
    }

    #[test]
    fn a_bound_used_later_is_left_alone() {
        let src = SRC.replace("    m = *(f32 *)0x218190;\n", "    m = *(f32 *)0x218190;\n    g(m, m);\n");
        assert_eq!(kids(&src).len(), 1);
    }
}
