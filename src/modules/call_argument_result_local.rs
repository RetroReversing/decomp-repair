//! call_argument_result_local.py: `G = (f((H + 7) & ~7) + 7) & ~7;` through one local holding the argument, then the
//! result. Complete for every argument.
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, span, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "call_argument_result_local";
const LIMIT: usize = 4;
const INTEGER: &str = r"(?:(?:un)?signed\s+)?(?:char|short|int|long)|[su](?:8|16|32)";
const KEYWORDS: [&str; 9] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else", "case"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn pick_name(clean: &[char]) -> Option<Text> {
    ["temp", "carry", "value", "staged"].iter().map(|c| cs(c)).find(|c| re(&format!(r"\b{}\b", esc(c))).search(clean, 0).is_none())
}

fn type_of(clean: &[char], lhs: &[char]) -> Text {
    let base: Text = re(IDENT).match_at(lhs, 0).map(|m| lhs[..m[1].unwrap()].to_vec()).unwrap_or_default();
    let b: String = base.iter().collect();
    match re_m(&format!(r"^\s*(?:extern\s+|static\s+)?({INTEGER})\s+{b}\s*(?:\[[^\]]*\])?\s*[;=]")).search(clean, 0) {
        Some(h) => {
            let t = grp(clean, &h, 1).unwrap();
            let words: Vec<String> = t.iter().collect::<String>().split(|c: char| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(String::from).collect();
            cs(&words.join(" "))
        }
        None => cs("s32"),
    }
}

/// Whether a declaration above or in the function gives `name` a float type, as a value or a function's result.
fn declared_float(clean: &[char], name: &str) -> bool {
    re(&format!(r"\b(?:f32|f64|float|double)\s+(?:[A-Za-z_]\w*\s*(?:\[[^\]]*\])?\s*,\s*)*{name}\b")).search(clean, 0).is_some()
}

/// The code with every `M2C_FIELD(p, T *, k)` read as one name of the same length: a member read is no call, and its
/// commas and parentheses are not the statement's.
fn members_as_names(clean: &[char]) -> Text {
    let mut out = clean.to_vec();
    for hit in finditer(&re(r"(?<![\w.>])M2C_FIELD\s*\("), clean, 0, clean.len()) {
        let (a, open) = (hit[0].unwrap(), hit[1].unwrap() - 1);
        if let Some(end) = close(clean, open, '(', ')') {
            out[a..end].fill('m');
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let Some(local) = pick_name(&part.clean) else { return vec![] };
    let statement = re(&format!(r"(?<=[;{{}}])(\s*)({IDENT}(?:\s*\[[^\];]*\])?)\s*=(?!=)\s*([^;{{}}]+);"));
    let bad = re(r"\+\+|--|(?<![=!<>])=(?!=)|\?|,(?![^()]*\))");
    let callee_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let integer_full = re(&format!(r"\A(?:{INTEGER})\Z"));
    let plain = re(&format!(r#"\A(?:{IDENT}|(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*|"[^"]*")\Z"#));
    let mut out: Vec<Text> = vec![];
    let body_start = part.opening + 1;
    let clean = &members_as_names(&part.clean);
    for hit in finditer(&statement, clean, body_start, part.end - 1) {
        let (es, ee) = span(&hit, 3);
        let expression = slice(clean, es, ee);
        if bad.search(expression, 0).is_some() {
            continue;
        }
        let callees: Vec<_> = callee_re
            .find_all(expression)
            .into_iter()
            .filter(|c| {
                let n = grp(expression, c, 1).unwrap();
                !KEYWORDS.iter().any(|k| cs(k) == n) && integer_full.match_at(n, 0).is_none()
            })
            .collect();
        if callees.len() != 1 {
            continue;
        }
        let open_at = es + callees[0][1].unwrap() - 1;
        let Some(end) = close(clean, open_at, '(', ')') else { continue };
        let inside = slice(clean, open_at + 1, end - 1);
        for (a, b) in split_args(inside) {
            let seg = &inside[a..b];
            let argument = strip(seg);
            if argument.is_empty() || plain.match_at(argument, 0).is_some() {
                continue;
            }
            let lead = seg.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
            let start = open_at + 1 + a + lead;
            let stop = start + argument.len();
            let (ls, le) = span(&hit, 2);
            // the local takes the argument and then the result: neither may be a float, which it would cut
            let mut kind = type_of(clean, slice(clean, ls, le));
            let names: Vec<String> = re(IDENT).find_all(argument).iter().map(|m| grp(argument, m, 0).unwrap().iter().collect()).collect();
            let callee: String = grp(expression, &callees[0], 1).unwrap().iter().collect();
            let target: String = re(IDENT).match_at(slice(clean, ls, le), 0).map(|m| slice(clean, ls, le)[..m[1].unwrap()].iter().collect()).unwrap_or_default();
            if re(r"\b(?:f32|f64|float|double)\b|\d\.\d*|(?<![\w.])\.\d").search(slice(&part.clean, start, stop), 0).is_some()
                || names.iter().chain([&callee, &target]).any(|n| declared_float(&part.clean, n))
            {
                continue;
            }
            if !["int", "long", "s32", "u32", "signed int", "unsigned int", "signed long", "unsigned long"].contains(&kind.iter().collect::<String>().as_str()) {
                kind = cs("s32");
            }
            let indent = grp(clean, &hit, 1).unwrap().to_vec();
            let mut written: Text = source[es..start].to_vec();
            written.extend_from_slice(&local);
            written.extend_from_slice(&source[stop..ee]);
            let written = strip(&written).to_vec();
            let mut rep: Text = vec![];
            for piece in [&indent[..], &local, &cs(" = "), &source[start..stop], &cs(";"), &indent, &local, &cs(" = "), &written, &cs(";"),
                          &indent, &source[ls..le], &cs(" = "), &local, &cs(";")] {
                rep.extend_from_slice(piece);
            }
            let mut decl = cs("\n    ");
            decl.extend_from_slice(&kind);
            decl.push(' ');
            decl.extend_from_slice(&local);
            decl.push(';');
            let edits: Vec<Edit> = vec![(body_start, body_start, decl), (hit[0].unwrap(), hit[1].unwrap(), rep)];
            out.push(edit(source, &edits));
            if out.len() == LIMIT {
                break;
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut unique: Vec<Text> = vec![];
    for t in out {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    unique.into_iter().filter(|t| t != source).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_argument_result_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("grow")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_member_read_in_m2c_spelling_is_part_of_the_argument() {
        let out = run("void grow(s32 n) {\n    s32 buf;\n    buf = make(4, M2C_FIELD(*(void **)0x100, s32 *, 8) + n + 1, 8);\n}\n");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("temp = M2C_FIELD(*(void **)0x100, s32 *, 8) + n + 1;\n    temp = make(4, temp, 8);\n    buf = temp;"), "{}", out[0]);
    }

    #[test]
    fn a_member_read_is_no_call() {
        assert!(run("void grow(s32 n) {\n    s32 left;\n    left = n - M2C_FIELD(*(void **)0x100, s32 *, 0);\n}\n").is_empty());
        assert!(run("void grow(void *p) {\n    s32 left;\n    left = make(M2C_FIELD(p, s32 *, 4));\n}\n").is_empty());
    }

    #[test]
    fn a_float_argument_or_result_gets_no_integer_local() {
        assert!(run("void grow(f32 a, f32 b) {\n    s32 v;\n    v = make(a / b);\n}\n").is_empty());
        assert!(run("f32 make(s32);\nvoid grow(s32 n) {\n    f32 v;\n    v = make(n + 1);\n}\n").is_empty());
        let out = run("void grow(s32 n) {\n    u8 v;\n    v = make(n + 0x100);\n}\n");
        assert!(out[0].contains("    s32 temp;"), "{}", out[0]);
    }
}
