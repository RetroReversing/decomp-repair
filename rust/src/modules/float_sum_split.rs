//! float_sum_split.py: a float field advanced by a call's result, `F = F + call(F) * k;`, split so GCC 2.7.2 allocates the
//! field after the product. Public Python-named function: `variants(source, name, arch='mips', asm='', header='')`.
//! The typed kernels (`top_offsets`, `unwrap_parens`, `statements_scheduling`) are the Python-side kernels' twins.
//! `None` ("ni"): where Python would raise.
use super::cs;
use super::csource::{blank, find};
use super::pattern_repairs::{find_text, lstrip, re, rstrip, slice};
use crate::pyre::DOTALL;
use crate::scan::{py_isspace, statements_scheduling, top_offsets, unwrap_parens};

type Text = Vec<char>;

const FAMILY: &str = "float_sum_split";
const ID: &str = r"[A-Za-z_]\w*";

fn norm(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_top_level(text, ch)` for `ch` in `=`, `+`, `*`, `(`: offsets at bracket depth 0, `==`, `+=`, `++` excluded.
/// (`before`/`after` are Python slices: the empty string counts as "in" the operator sets.)
fn top_level(text: &[char], ch: char) -> Vec<usize> {
    let found = top_offsets(text, &[ch], 3).unwrap_or_default();
    found
        .into_iter()
        .filter(|&i| {
            let before = if i == 0 { None } else { Some(text[i - 1]) };
            let after = text.get(i + 1).copied();
            if ch == '=' && (before.map_or(true, |b| "=!<>+-*/%&|^".contains(b)) || after == Some('=')) {
                return false;
            }
            if ch == '+' && (before == Some('+') || after.map_or(true, |a| a == '+' || a == '=')) {
                return false;
            }
            true
        })
        .collect()
}

/// `_product(term)`: `(call, other factor, callee)`.
fn product(term: &[char]) -> Option<(Text, Text, Text)> {
    let term = unwrap_parens(term);
    let stars = top_level(&term, '*');
    if stars.len() != 1 {
        return None;
    }
    let (left, right) = (strip(&term[..stars[0]]).to_vec(), strip(&term[stars[0] + 1..]).to_vec());
    let cast = re(r"^\(\s*(?:f32|float|s32|int)\s*\)\s*");
    let full = super::rx(&[&cs(&format!(r"(?:({ID})\s*\(.*\))\Z"))], DOTALL);
    let call_re = re(&format!(r"\b{ID}\s*\("));
    for (call, other) in [(&left, &right), (&right, &left)] {
        let c = unwrap_parens(call);
        let c = match cast.search(&c, 0) {
            Some(m) => c[m[1].unwrap()..].to_vec(),
            None => c,
        };
        let Some(hit) = full.match_at(&c, 0) else { continue };
        let other_wo = super::wave31a_util::replace_sub(other, &cs("(f32)"), &[]);
        if top_level(other, '(').is_empty() && call_re.search(&other_wo, 0).is_none() {
            let callee = c[hit[2].unwrap()..hit[3].unwrap()].to_vec();
            return Some((c, other.to_vec(), callee));
        }
    }
    None
}

fn return_type(source: &[char], upto: usize, callee: &[char]) -> Text {
    let head = slice(source, 0, upto);
    let pat = re(&format!(r"(?m)^\s*((?:(?:unsigned|signed)\s+)?{ID})\s+{}\s*\(", String::from_iter(callee)));
    match pat.search(head, 0) {
        Some(m) if m[2].is_some() => {
            let t = head[m[2].unwrap()..m[3].unwrap()].to_vec();
            if t == cs("return") || t == cs("else") { cs("s32") } else { t }
        }
        _ => cs("s32"),
    }
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

#[allow(clippy::too_many_arguments)]
fn captured_field_update(clean: &[char], opening: usize, closing: usize, start: usize, stop: usize, lvalue: &[char], call: &[char], factor: &[char], kind: &[char], indent: &[char]) -> Option<Text> {
    if !strip(slice(clean, opening + 1, start)).is_empty() || !strip(slice(clean, stop, closing)).is_empty() || !(kind == cs("f32") || kind == cs("float")) {
        return None;
    }
    let full = |p: &str, t: &[char]| re(&format!(r"(?:{p})\Z")).match_at(t, 0);
    full(&format!(r"M2C_FIELD\(\s*{ID}\s*,\s*(?:f32|float)\s*\*\s*,\s*(?:0x[0-9a-fA-F]+|\d+)\s*\)"), lvalue)?;
    let argument = full(&format!(r"({ID})\s*\(\s*\(\s*(s32|int)\s*\)\s*(.+)\)"), call)?;
    let field = &call[argument[6].unwrap()..argument[7].unwrap()];
    if norm(field) != norm(lvalue) || full(&format!(r"(?:\(\s*(?:float|f32)\s*\)\s*)?{ID}"), factor).is_none() {
        return None;
    }
    let callee = &call[argument[2].unwrap()..argument[3].unwrap()];
    let cast = &call[argument[4].unwrap()..argument[5].unwrap()];
    let mut sep = cs("\n");
    sep.extend_from_slice(indent);
    let lines: Vec<Text> = vec![
        cat(&[kind, &cs(" v_split = "), lvalue, &cs(";")]),
        cat(&[kind, &cs(" t_split;")]),
        cat(&[&cs("do { t_split = ("), callee, &cs("(("), cast, &cs(") v_split) * "), factor, &cs("); } while (0);")]),
        cat(&[lvalue, &cs(" += t_split;")]),
    ];
    Some(lines.join(&sep[..]))
}

/// `variants(source, name, arch='mips', asm='', header='')` with `arch` already known to be a string.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Option<Vec<(String, Text)>> {
    if arch != cs("mips") {
        return Some(vec![]);
    }
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let closing = match clean[..span.1.min(clean.len())].iter().rposition(|&c| c == '}') {
        Some(c) => c,
        None => return Some(vec![]),
    };
    if closing < opening || re(r"\bvolatile\b").search(slice(&clean, span.0, span.1), 0).is_some() {
        return Some(vec![]);
    }
    let float_re = re(r"\b(f32|float|f64|double)\s*\*\s*[,)]");
    let mut out: Vec<(String, Text)> = vec![];
    for (a, b) in statements_scheduling(&clean, opening as isize + 1, closing as isize)? {
        let text = slice(&clean, a, b.saturating_sub(1));
        let eq = top_level(text, '=');
        if eq.len() != 1 {
            continue;
        }
        let lvalue = strip(&text[..eq[0]]).to_vec();
        let rhs = unwrap_parens(&text[eq[0] + 1..]);
        let plus = top_level(&rhs, '+');
        let Some(kind) = float_re.search(&lvalue, 0) else { continue };
        if plus.len() != 1 || !lvalue.contains(&'(') {
            continue;
        }
        let kind = lvalue[kind[2].unwrap()..kind[3].unwrap()].to_vec();
        let (left, right) = (strip(&rhs[..plus[0]]).to_vec(), strip(&rhs[plus[0] + 1..]).to_vec());
        for (same, other) in [(&left, &right), (&right, &left)] {
            let prod = product(other);
            let Some((call, factor, callee)) = prod else { continue };
            let nl = norm(&lvalue);
            if norm(same) != nl || find_text(&norm(&call), &nl, 0).is_none() {
                continue;
            }
            let t = kind.clone();
            let mut temps: Vec<Text> = vec![];
            for k in ["d", "v", "t"] {
                if re(&format!(r"\b(?:{k}_split)\b")).search(source, 0).is_none() {
                    temps.push(cs(&format!("{k}_split")));
                }
            }
            if temps.len() != 3 {
                continue;
            }
            let (d, v, w) = (&temps[0], &temps[1], &temps[2]);
            let decl = cat(&[&return_type(source, span.0, &callee), &cs(" "), d, &cs("; "), &t, &cs(" "), v, &cs("; "), &t, &cs(" "), w, &cs(";")]);
            let line_start = source[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let ind = &source[line_start..a];
            let indent: Text = if strip(ind).is_empty() { ind.to_vec() } else { cs("    ") };
            let captured = captured_field_update(&clean, opening, closing, a, b, &lvalue, &call, &factor, &t, &indent);
            let other_norm = norm(&unwrap_parens(other));
            let mut want = norm(&call);
            want.push('*');
            if let Some(cap) = captured {
                if other_norm.starts_with(&want) {
                    out.push((FAMILY.to_string(), cat(&[&source[..a], &cap, &source[b..]])));
                }
            }
            for scoped in [true, false] {
                let prod_line = cat(&[w, &cs(" = "), d, &cs(" * "), &factor, &cs(";")]);
                let lines: Vec<Text> = vec![
                    cat(&[d, &cs(" = "), &call, &cs(";")]),
                    if scoped { cat(&[&cs("do { "), &prod_line, &cs(" } while (0);")]) } else { prod_line },
                    cat(&[v, &cs(" = "), &lvalue, &cs(";")]),
                    cat(&[&lvalue, &cs(" = "), v, &cs(" + "), w, &cs(";")]),
                ];
                let mut sep = cs("\n");
                sep.extend_from_slice(&indent);
                let body = lines.join(&sep[..]);
                let src = cat(&[&source[..a], &body, &source[b..]]);
                let f = find(&src, name)?;
                let open_at = (f.0..src.len()).find(|&i| src[i] == '{')?;
                let src = cat(&[&src[..open_at + 1], &cs("\n    "), &decl, &src[open_at + 1..]]);
                out.push((FAMILY.to_string(), src));
            }
            break;
        }
    }
    out.retain(|x| x.1 != source);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_sum_split.variants" => {
            if a.len() != 5 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            if a[2] == "none" {
                // `None != 'mips'`: no proposals
                return Some("[]".into());
            }
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
