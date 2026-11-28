//! or_compound_steps.py: a word built as `v = (a << 8) | (b << 16);` written in two statements.
use super::csource::strip;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{re, re_m, slice, slice_from};
use super::wave3_m_util::{finditer, grp};
use super::{cs, escape};

type Text = Vec<char>;

pub const FAMILY: &str = "or_compound_steps";
const LIMIT: usize = 8;
const TYPE: &str = r"(?:(?:unsigned|signed|register)\s+)*(?:u8|s8|u16|s16|u32|s32|int|long|short|char|unsigned)";

/// `_python_top_or(expr)`: the operands of the top-level `|`, when there is exactly one.
pub fn top_or(expr: &[char]) -> Option<(Text, Text)> {
    let (mut depth, mut cuts) = (0i64, vec![]);
    for (at, &c) in expr.iter().enumerate() {
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        // `expr[at+1:at+2] not in '|='`: an empty slice is "in", so a final `|` never cuts
        let next_ok = matches!(expr.get(at + 1), Some(&n) if n != '|' && n != '=');
        if c == '|' && depth == 0 && !(at > 0 && expr[at - 1] == '|') && next_ok {
            cuts.push(at);
        }
    }
    if cuts.len() != 1 {
        return None;
    }
    let (left, right) = (strip(&expr[..cuts[0]]).to_vec(), strip(&expr[cuts[0] + 1..]).to_vec());
    if left.is_empty() || right.is_empty() { None } else { Some((left, right)) }
}

/// `_shift(text)`: a `<<` at depth zero, after peeling whole-parenthesised wrappers.
pub fn shift(text: &[char]) -> bool {
    let mut inner: Text = text.to_vec();
    while inner.first() == Some(&'(') && inner.last() == Some(&')') {
        let mut depth = 0i64;
        let mut broke = false;
        for (at, &c) in inner.iter().enumerate() {
            depth += (c == '(') as i64 - (c == ')') as i64;
            if depth == 0 && at < inner.len() - 1 {
                broke = true;
                break;
            }
        }
        if broke {
            break;
        }
        inner = strip(&inner[1..inner.len() - 1]).to_vec();
    }
    let mut depth = 0i64;
    for (at, &c) in inner.iter().enumerate() {
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        if depth == 0 && inner.get(at) == Some(&'<') && inner.get(at + 1) == Some(&'<') {
            return true;
        }
    }
    false
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.wrapping_sub(1));
    let mut out: Vec<(String, Text)> = vec![];
    let pattern = re_m(&format!(r"^([ \t]*)(?:({TYPE}\s*\**)\s*)?({IDENT})\s*=(?!=)\s*([^;{{}}]+);[ \t]*\n"));
    let decl_line = re(&format!(r"[ \t]*{TYPE}\s*\**\s*{IDENT}\s*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;[ \t]*\n"));
    for found in finditer(&pattern, clean, lo, hi) {
        let (es, ee) = (found[8].unwrap(), found[9].unwrap());
        let expr = slice(source, es, ee);
        let Some((p0, p1)) = top_or(expr) else { continue };
        if !(shift(&p0) && shift(&p1)) {
            continue;
        }
        let var = grp(clean, &found, 3).unwrap();
        let indent = grp(clean, &found, 1).unwrap();
        if re(&format!(r"\b{}\b", escape(var).iter().collect::<String>())).search(expr, 0).is_some() {
            continue;
        }
        let ty = grp(clean, &found, 2);
        for (first, second) in [(&p0, &p1), (&p1, &p0)] {
            let mut steps: Text = vec![];
            for (op, v) in [("=", first), ("|=", second)] {
                steps.extend_from_slice(indent);
                steps.extend_from_slice(var);
                steps.extend(cs(&format!(" {op} ")));
                steps.extend_from_slice(v);
                steps.extend(cs(";\n"));
            }
            let child = if let Some(ty) = ty {
                let mut at = found[1].unwrap();
                while let Some(more) = decl_line.match_at(clean, at) {
                    at = more[1].unwrap();
                }
                let mut c = slice(source, 0, found[0].unwrap()).to_vec();
                c.extend_from_slice(indent);
                c.extend_from_slice(strip(ty));
                c.push(' ');
                c.extend_from_slice(var);
                c.extend(cs(";\n"));
                c.extend_from_slice(slice(source, found[1].unwrap(), at));
                c.extend(steps);
                c.extend_from_slice(slice_from(source, at));
                c
            } else {
                let mut c = slice(source, 0, found[0].unwrap()).to_vec();
                c.extend(steps);
                c.extend_from_slice(slice_from(source, found[1].unwrap()));
                c
            };
            out.push((FAMILY.to_string(), child));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave7_i_util::answer;
    match name {
        "or_compound_steps.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]), &text(a[2]))))),
        _ => None,
    }
}
