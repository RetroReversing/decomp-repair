//! initializer_single_use_inline.py: a local initialised in its declaration and read once, by the next statement, written
//! where it is read (`variants(source, name, header='', limit=8)`). Complete.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::local_inline_repairs::{block_end, plain};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip, sub};
use super::cs;

const FAMILY: &str = "initializer_single_use_inline";
const SCALAR: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int|f32|float)";
const CAST: &str = r"(?<![\w\]])(?<![\w\]]\s)\(\s*(?:const\s+|struct\s+|unsigned\s+)?[A-Za-z_]\w*(?:\s*\*)*\s*\)(?=\s*[\w(&*~!])";

fn calls(text: &[char]) -> bool {
    let t = sub(&re(r"\breturn\b"), &cs("="), text, 0);
    let t = sub(&re(CAST), &[], &t, 0);
    re(r"[\w\])]\s*\(").search(&t, 0).is_some()
}

fn volatile(expression: &[char], body: &[char], context: &[char]) -> bool {
    if re(r"\bvolatile\b").search(body, 0).is_some() {
        return true;
    }
    for w in re(r"[A-Za-z_]\w*").find_all(expression) {
        let word = esc(&expression[w[0].unwrap()..w[1].unwrap()]);
        if re(&format!(r"\bvolatile\b[^;{{}}]*\b{word}\b")).search(context, 0).is_some() {
            return true;
        }
    }
    false
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

fn same_type(expression: &[char], kind: &[char], context: &[char]) -> bool {
    if fullmatch(&[&cs(r"[A-Za-z_]\w*")], 0, expression).is_none() {
        return false;
    }
    let pat = re_m(&format!(r"^[ \t]*extern\s+([^;()\[\]{{}}=,]*?[\s*])\s*{}\s*;", esc(expression)));
    let found = finditer(&pat, context, 0, context.len());
    !found.is_empty() && found.iter().all(|m| squash(group(context, m, 1)) == squash(kind))
}

pub fn variants(source: &[char], name: &[char], header: &[char], limit: usize) -> Vec<(&'static str, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let (clean, base) = (&part.clean, part.opening + 1);
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(clean);
    let decl_p = format!(r"(?:(?<=[{{;])|^)[ \t]*({SCALAR}(?:\s*\*+|(?=\s))|[A-Za-z_]\w*\s*\*+)\s*([A-Za-z_]\w*)\s*=(?!=)\s*([^;{{}}=,]+);");
    let decl_re = re_m(&decl_p);
    let next = re(r"\s*([^;{}]+;)");
    let control = re(r"^(?:if|for|while|do|switch|else|case|default|goto)\b|^[A-Za-z_]\w*\s*:(?!:)");
    let cast = re(CAST);
    let mut result: Vec<(&'static str, Text)> = vec![];
    for decl in finditer(&decl_re, clean, base, part.end) {
        let kind = strip(group(clean, &decl, 1)).to_vec();
        let local = group(clean, &decl, 2).to_vec();
        let (es, ee) = span(&decl, 3);
        let expression = strip(&source[es..ee]).to_vec();
        let bare = sub(&cast, &[], &expression, 0);
        if !plain(&bare) || calls(&expression) || volatile(&expression, part.body(), &context) {
            continue;
        }
        let d_end = decl[1].unwrap();
        let d_start = decl[0].unwrap();
        let Some(following) = next.match_at(&clean[..part.end.min(clean.len())], d_end) else { continue };
        let (ss, se) = span(&following, 1);
        let statement = strip(&clean[ss..se]).to_vec();
        if control.search(&statement, 0).map_or(false, |m| m[0] == Some(0)) || calls(&statement) || statement.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-']) {
            continue;
        }
        let Some(block) = block_end(clean, base, d_start, part.end) else { continue };
        let tail = &clean[d_end..block.max(d_end)];
        let reads = finditer(&re(&format!(r"(?<![\w.])(?<!->){}\b", esc(&local))), tail, 0, tail.len());
        if reads.len() != 1 {
            continue;
        }
        let at = d_end + reads[0][0].unwrap();
        if !(ss <= at && at < se) {
            continue;
        }
        let before = super::pattern_repairs::rstrip(&clean[..at]);
        let after = super::pattern_repairs::lstrip(&clean[(at + local.len()).min(clean.len())..]);
        if before.last() == Some(&'&') && !(before.len() >= 2 && before[before.len() - 2] == '&') {
            continue;
        }
        if re(r"(?:[-+*/%&|^]|<<|>>)?=(?!=)").match_at(after, 0).is_some() {
            continue;
        }
        if finditer(&re(r"(?<![=!<>])=(?!=)"), &statement, 0, statement.len()).len() > 1 {
            continue;
        }
        let simple = fullmatch(&[&cs(r"[A-Za-z_]\w*")], 0, &expression).is_some();
        let mut text = expression.clone();
        if !same_type(&expression, &kind, &context) {
            text = if simple {
                cs(&format!("({}) {}", st(&kind), st(&expression)))
            } else {
                cs(&format!("({}) ({})", st(&kind), st(&expression)))
            };
        }
        let bracketed = before.last() == Some(&'[') && after.first() == Some(&']');
        if !bracketed && fullmatch(&[&cs(r"[A-Za-z_]\w*")], 0, &text).is_none() {
            text = cs(&format!("({})", st(&text)));
        }
        let mut stop = d_end;
        if let Some(rel) = clean[d_end.min(clean.len())..].iter().position(|&c| c == '\n') {
            let line_end = d_end + rel;
            if strip(&clean[stop..line_end]).is_empty() {
                stop = line_end + 1;
            }
        }
        result.push((FAMILY, edit(source, &[(d_start, stop, vec![]), (at, at + local.len(), text)])));
        if result.len() >= limit {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{int, text};
    match name {
        "initializer_single_use_inline.variants" => {
            let h = text(a.get(2).copied().unwrap_or("-"));
            let limit = a.get(3).map_or(8, |l| int(l) as usize);
            Some(encode(&variants(&text(a[0]), &text(a[1]), &h, limit)))
        }
        _ => None,
    }
}
