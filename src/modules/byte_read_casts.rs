//! byte_read_casts.py: a wide local loaded from a byte member, read later as the byte it holds (`(u8) v` at later reads).
//! Complete for every argument.
use super::csource::blank;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "byte_read_casts";
const LIMIT: usize = 4;
const WIDE: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?|signed(?:\s+int)?)";
const BYTE: &str = r"(?:u8|unsigned\s+char)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_names(text, name)`: whole-word occurrences not preceded by `->` or `.`.
fn names(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let member = re(r"(?:->|\.)\s*$");
    re(&format!(r"\b{}\b", esc(name)))
        .find_all(text)
        .iter()
        .map(|m| span(m, 0))
        .filter(|&(s, _)| member.search(slice(text, 0, s), 0).is_none())
        .collect()
}

fn byte_field(context: &[char], field: &[char]) -> bool {
    re(&format!(r"\b(?P<type>{BYTE})\s+(?P<names>[^;{{}}]*\b{}\b[^;{{}}]*);", esc(field))).search(context, 0).is_some()
}

/// `_wide_local(part, v)`: span of the declaration within `clean[opening+1:end]`.
fn wide_local(part: &View, v: &[char]) -> Option<(usize, usize)> {
    let body = slice(&part.clean, part.opening + 1, part.end);
    let v = esc(v);
    re_m(&format!(r"(?m)^[ \t]*{WIDE}\s+(?:{IDENT}\s*,\s*)*{v}\b(?:\s*,\s*{IDENT})*\s*;")).search(body, 0).map(|m| (m[0].unwrap(), m[1].unwrap()))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend(blank(source));
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let mut result = vec![];
    let assign_re = re(&format!(r"(?P<v>{IDENT})\s*=\s*(?P<base>{IDENT})\s*->\s*(?P<field>{IDENT})\s*;"));
    let write_after = re(r"\s*(?:\+\+|--|[-+*/&|^<>]*=(?!=))");
    let write_before = re(r"(?:\+\+|--|(?&))\s*$");
    for assign in finditer(&assign_re, clean, body_start, part.end) {
        let v = grp(clean, &assign, 1).unwrap();
        let field = grp(clean, &assign, 3).unwrap();
        let Some(declared) = wide_local(&part, v) else { continue };
        if !byte_field(&context, field) {
            continue;
        }
        let region = slice(clean, body_start, part.end);
        let occurrences = names(region, v);
        let writes: Vec<(usize, usize)> = occurrences
            .iter()
            .copied()
            .filter(|&(s, e)| {
                write_after.match_at(slice_from(clean, body_start + e), 0).is_some() || write_before.search(slice(clean, 0, body_start + s), 0).is_some()
            })
            .collect();
        let (v_start, _) = span(&assign, 1);
        if writes.len() != 1 || body_start + writes[0].0 != v_start {
            continue;
        }
        let a_end = assign[1].unwrap();
        let reads: Vec<(usize, usize)> = occurrences
            .iter()
            .copied()
            .filter(|&(s, e)| body_start + s >= a_end && (s, e) != writes[0] && !(declared.0 <= s && s < declared.1))
            .filter(|&(s, _)| s >= a_end - body_start)
            .collect();
        if reads.len() < 2 {
            continue;
        }
        let vs: String = v.iter().collect();
        for chosen in [&reads[1..], &reads[..]] {
            let edits: Vec<Edit> = chosen.iter().map(|&(s, e)| (body_start + s, body_start + e, cs(&format!("(u8){vs}")))).collect();
            result.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_read_casts.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
