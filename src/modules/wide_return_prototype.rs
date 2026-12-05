//! wide_return_prototype.py: a callee declared to return a 64-bit integer whose results are only kept in 32-bit
//! variables, re-declared `s32` (and `u32` when a result goes to an unsigned variable).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, re_m, rstrip, span, IDENT};

type Text = Vec<char>;

const FAMILY: &str = "wide_return_prototype";

/// `_declared(source, var)`: the type text of `var`'s declaration (a local or an extern), `None` when absent.
fn declared(source: &[char], var: &[char]) -> Option<Text> {
    let v: String = var.iter().collect();
    let hit = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?((?:register[ \t]+|volatile[ \t]+|const[ \t]+|unsigned[ \t]+|signed[ \t]+)*[A-Za-z_]\w*(?:[ \t]+(?:long|int|short|char))*[ \t*]+){v}[ \t]*(?:;|=|,|\[)"
    ))
    .search(source, 0)?;
    Some(group(source, &hit, 1).to_vec())
}

/// `variants(source, name)`: one `s32` child per wide prototype of a called function, plus a `u32` one when a result is unsigned.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let proto_re = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?((?:volatile[ \t]+)?(?:unsigned[ \t]+long[ \t]+long|signed[ \t]+long[ \t]+long|long[ \t]+long|s64|u64))[ \t]+({IDENT})[ \t]*\(([^;{{}}]*)\)[ \t]*;"
    ));
    let wide = re(r"\b(?:long\s+long|s64|u64|f64|double|float|f32)\b");
    let unsigned_re = re(r"\b(?:unsigned|u8|u16|u32)\b");
    let fn_body = &clean[part.opening..part.end.min(clean.len())];
    let upto = &clean[..part.end.min(clean.len())];
    let mut out: Vec<(String, Text)> = vec![];
    for proto in proto_re.find_all(&clean[..part.opening]) {
        let f = group(clean, &proto, 2);
        if f == name {
            continue;
        }
        let fs: String = f.iter().collect();
        let calls = re(&format!(r"(?<![\w.>]){fs}\s*\(")).find_all(fn_body);
        if calls.is_empty() {
            continue;
        }
        let (mut unsigned, mut ok) = (false, true);
        for call in &calls {
            let at = part.opening + span(call, 0).0;
            let before = rstrip(&clean[..at]);
            if matches!(before.last(), Some(';' | '{' | '}')) {
                continue;
            }
            let Some(assign) = re(&format!(r"({IDENT})\s*=\s*(?:\([^()]*\)\s*)?$")).search(before, 0) else { continue };
            let kind = declared(upto, group(before, &assign, 1));
            match kind {
                Some(k) if wide.search(&k, 0).is_none() => unsigned = unsigned || unsigned_re.search(&k, 0).is_some(),
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let (t0, t1) = span(&proto, 1);
        let kinds: &[&str] = if unsigned { &["u32", "s32"] } else { &["s32"] };
        for k in kinds {
            out.push((FAMILY.to_string(), edit(source, &[(t0, t1, k.chars().collect())])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wide_return_prototype.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
