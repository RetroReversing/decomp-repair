//! out_of_line_guard_repairs.py: move an existing failure action before its shared cleanup label. Complete for every argument.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, re, re_m, slice, Edit};
use super::terminal_guard_repairs::declarations;
use super::wave3_m_util::{fullmatch, grp, span, sub};
use super::{cs, escape};

const FAMILY: &str = "out_of_line_guard_failure";

fn word(w: &[char]) -> String {
    format!(r"\b{}\b", String::from_iter(escape(w)))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Vec<char>)> {
    let none = vec![];
    let Some(part) = view(source, name) else { return none };
    if source.len().max(header.len()) > 128000 {
        return none;
    }
    let body = part.body().to_vec();
    let mut joined = source.to_vec();
    joined.push('\n');
    joined.extend_from_slice(header);
    let context = blank(&joined);
    if re_m(r"\\\r?\n|\?\?|%:|^\s*#\s*(?!define\b)\w+|\b(?:asm|__asm|__asm__|__LINE__|__COUNTER__|__label__|namespace|class|template)\b")
        .search(&context, 0)
        .is_some()
    {
        return none;
    }
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    for m in define.find_all(&context) {
        let macro_name = grp(&context, &m, 1).unwrap();
        if re(&word(macro_name)).search(&body, 0).is_some() {
            return none;
        }
    }
    let Some(hit) = re(r"\bif\s*\(").search(&body, 0) else { return none };
    let hs = hit[0].unwrap();
    if re(r"[{}]|\b(?:return|goto|for|while|switch|do)\b").search(&body[..hs], 0).is_some() {
        return none;
    }
    let start = part.opening + 1;
    let Some(condition) = close_paren(&part.clean, start + hit[1].unwrap() - 1).filter(|&c| c != 0) else { return none };
    let Some(arm) = re(r"\s*\{").match_at(&part.clean[condition..], 0) else { return none };
    let brace = condition + arm[1].unwrap() - 1;
    let Some(end) = close(&part.clean, brace, '{', '}').filter(|&c| c != 0) else { return none };
    if re(r"\s*else\b").match_at(&part.clean[end..], 0).is_some() {
        return none;
    }
    let pat = cs(&format!(r"\s*([^;{{}}]+;)\s*goto\s+({IDENT})\s*;\s*"));
    let inner = slice(&part.clean, brace + 1, end - 1);
    let Some(failure) = fullmatch(&[&pat], 0, inner) else { return none };
    let (f1, f2) = (span(&failure, 1), span(&failure, 2));
    if re(r"(?<![!=<>])=(?!=)").search(&inner[f1.0..f1.1], 0).is_none() {
        return none;
    }
    if declarations(&part, brace + 1 + f1.0, brace + 1 + f1.1) {
        return none;
    }
    let label_name = inner[f2.0..f2.1].to_vec();
    let lre = re_m(&format!(r"^[ \t]*{}\s*:", String::from_iter(escape(&label_name))));
    let tail = slice(&part.clean, end, part.end);
    let cleanup = lre.find_all(tail);
    if cleanup.len() != 1 {
        return none;
    }
    let label = end + cleanup[0][0].unwrap();
    if super::wave3_m_util::strip(slice(&part.clean, end, label)).is_empty() {
        return none;
    }
    let middle = slice(&part.clean, end, label).to_vec();
    let declared = sub(&re(r"\b(?:goto|return)\b[^;]*;"), &[';'], &middle, 0);
    let mut masked_src = source[..end].to_vec();
    masked_src.extend_from_slice(&declared);
    masked_src.extend_from_slice(&source[label..]);
    let Some(masked) = view(&masked_src, name) else { return none };
    if declarations(&masked, end, end + declared.len()) {
        return none;
    }
    let count = |c: char| middle.iter().filter(|&&x| x == c).count();
    if count('{') != count('}') || re(r"\b(?:case|default|switch|try|catch)\b").search(&middle, 0).is_some() {
        return none;
    }
    let mut fresh = cs("decomp_failure");
    while re(&word(&fresh)).search(&context, 0).is_some() {
        fresh.push('_');
    }
    let action = source[brace + 1 + f1.0..brace + 1 + f1.1].to_vec();
    let mut first = cs(" goto ");
    first.extend_from_slice(&fresh);
    first.extend(cs("; "));
    let mut second = cs("    goto ");
    second.extend_from_slice(&label_name);
    second.extend(cs(";\n"));
    second.extend_from_slice(&fresh);
    second.extend(cs(":\n    "));
    second.extend_from_slice(&action);
    second.push('\n');
    let edits: Vec<Edit> = vec![(brace + 1, end - 1, first), (label, label, second)];
    vec![(FAMILY.to_string(), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "out_of_line_guard_repairs.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
