//! switch_tail_scope_unwrap.py: a `do { } while (0)` wrapping the last cases of a `switch`, taken off (with the dead
//! `phantom_` blocks inside it). Complete.
use super::allocation_weight_combination::{unwrap_edit, wrappers};
use super::cs;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, lstrip, re, rstrip, slice, Edit};

type Text = Vec<char>;

const FAMILY: &str = "switch_tail_scope_unwrap";
const LIMIT: usize = 4;
const PADDING: &str = r"\{\s*(?:long\s+long|s64|u64)\s+phantom_\w+\s*=\s*[^;{}]*;\s*\}\s*";

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let case_re = re(r"(?:^|[;{}\s])case\s+[^:;{}]+:");
    let cont_re = re(r"\bcontinue\b");
    let decl_re = re(r"(?:^|[;{}])\s*(?:s32|u32|u16|s16|u8|s8|f32|f64|int|char|short|long|void)\b[^;{}()]*;");
    let pad_re = re(PADDING);
    let switch_re = re(r"\bswitch\s*\([^{};]*\)\s*$");
    for w in wrappers(clean, part.opening + 1, part.end - 1).into_iter().take(LIMIT) {
        let body = slice(clean, w.1 + 1, w.2 - 1);
        let after = slice(clean, w.3, part.end - 1);
        if case_re.search(body, 0).is_none()
            || cont_re.search(body, 0).is_some()
            || !lstrip(after).starts_with(&['}'])
            || (decl_re.search(body, 0).is_some() && pad_re.search(body, 0).is_none())
        {
            continue;
        }
        let (mut depth, mut at) = (0i64, w.0);
        while at > part.opening && depth >= 0 {
            at -= 1;
            depth += (clean[at] == '}') as i64 - (clean[at] == '{') as i64;
        }
        if switch_re.search(rstrip(&clean[..at]), 0).is_none() {
            continue;
        }
        let mut edits: Vec<Edit> = unwrap_edit(w);
        for pad in finditer(&pad_re, clean, w.1, w.2) {
            edits.push((pad[0].unwrap(), pad[1].unwrap(), vec![]));
        }
        let text = edit(source, &edits);
        if text != source {
            out.push((FAMILY.to_string(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_tail_scope_unwrap.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
