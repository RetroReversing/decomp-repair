//! shared_float_equality_ladder.py: two equal-arm float equality tests sharing one body, rewritten with gotos.
//! Complete for every argument.
use super::csource::{find, strip};
use super::float_comparisons_shared_arm::evidence;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice};
use super::wave3_m_util::{fullmatch, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "shared_float_equality_ladder";
const LIMIT: usize = 8;
const FLOAT: &str = r"-?(?:[0-9]+\.[0-9]*|[0-9]*\.[0-9]+)[fF]";

struct Arm { var: Text, value: Text, brace: usize, tail: usize }

/// `_arm(clean, at, limit)`.
fn arm(clean: &[char], at: usize, limit: usize) -> Option<Arm> {
    let head = re(r"\bif\s*\(").match_at(clean, at)?;
    let he = head[1].unwrap();
    let end = close_paren(clean, he - 1);
    let cond = end.and_then(|e| {
        let t = slice(clean, he, e - 1);
        let pat = cs(&format!(r"\s*({IDENT})\s*==\s*({FLOAT})\s*"));
        fullmatch(&[&pat], 0, t).map(|m| (t.to_vec(), m))
    });
    let opening = end.and_then(|e| re(r"\s*\{").match_at(slice(clean, e, limit), 0));
    let (Some((t, m)), Some(op), Some(end)) = (cond, opening, end) else { return None };
    let brace = end + op[1].unwrap() - 1;
    let tail = close(clean, brace, '{', '}')?;
    Some(Arm { var: t[m[2].unwrap()..m[3].unwrap()].to_vec(), value: t[m[4].unwrap()..m[5].unwrap()].to_vec(), brace, tail })
}

fn defined(macros: &[char], token: &str) -> bool {
    re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{token}\b")).search(macros, 0).is_some()
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !evidence(asm) { return vec![]; }
    let (Some(part), Some(sp)) = (view(source, name), find(source, name)) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, sp.0, part.end), 0).is_some() { return vec![]; }
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;").search(&macros, 0).is_some() || defined(&macros, "f32") { return vec![]; }
    let clean = &part.clean;
    let mut out = vec![];
    for first in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let fs = first[0].unwrap();
        let Some(cond) = arm(clean, fs, part.end) else { continue };
        let end = cond.tail;
        let Some(next_if) = re(r"\s*else\s+(?=if\b)").match_at(slice(clean, end, part.end), 0) else { continue };
        let Some(second) = arm(clean, end + next_if[1].unwrap(), part.end) else { continue };
        if second.var != cond.var || second.value == cond.value { continue; }
        let Some(other) = re(r"\s*else\s*\{").match_at(slice(clean, second.tail, part.end), 0) else { continue };
        let other_open = second.tail + other[1].unwrap() - 1;
        let Some(other_end) = close(clean, other_open, '{', '}') else { continue };
        let var_s: String = escape(&cond.var).iter().collect();
        if re(&format!(r"\bf32\s+{var_s}\s*;")).find_all(slice(clean, part.opening, part.end)).len() != 1 || defined_only(&macros, &var_s) { continue; }
        let shared = slice(source, cond.brace, end);
        let duplicate = slice(source, second.brace, second.tail);
        let normal = slice(source, other_open, other_end);
        if strip(shared) != strip(duplicate) || re(r"/[*/]|#").search(slice(source, fs, other_end), 0).is_some() { continue; }
        let arms = slice(clean, cond.brace, other_end);
        if re(&format!(r"\b(?:case|default|goto|break|continue|return|static)\b|\b{IDENT}\s*:(?!:)")).search(arms, 0).is_some() { continue; }
        let both: Text = [shared, normal].concat();
        if re(r"\b__(?:LINE|FILE|COUNTER)__\b").search(&both, 0).is_some() { continue; }
        let tokens: Vec<Text> = finditer(&re(r"\b[A-Za-z_]\w*\b"), &both, 0, both.len()).iter().map(|m| both[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if tokens.iter().any(|t| *t != cs("M2C_FIELD") && defined(&macros, &escape(t).iter().collect::<String>())) { continue; }
        if tokens.contains(&cs("M2C_FIELD")) {
            let macro_re = re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$");
            let count = finditer(&re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b"), &macros, 0, macros.len()).len();
            if count != 1 || macro_re.search(&macros, 0).is_none() { continue; }
        }
        let mut index = 0;
        while re(&format!(r"\bshared_(?:arm|done)_{index}\b")).search(&macros, 0).is_some() { index += 1; }
        let (shared_label, done_label) = (format!("shared_arm_{index}"), format!("shared_done_{index}"));
        let line = source[..fs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: String = source[line..fs].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        let g = |t: &[char]| t.iter().collect::<String>();
        let replacement = format!(
            "if ({v} == {a}) goto {sl};\n{indent}if ({v} == {b}) goto {sl};\n{indent}{n}\n{indent}goto {dl};\n{sl}:\n{indent}{sh}\n{dl}:;",
            v = g(&cond.var), a = g(&cond.value), b = g(&second.value), sl = shared_label, dl = done_label, n = g(normal), sh = g(shared));
        out.push((cs(FAMILY), edit(source, &[(fs, other_end, cs(&replacement))])));
        if out.len() >= LIMIT { break; }
    }
    let _ = span;
    out
}

/// The `#define`/`#undef` of `var` (already `re.escape`d) in `macros`.
fn defined_only(macros: &[char], var: &str) -> bool { defined(macros, var) }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_float_equality_ladder.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
