//! observed_repairs.py: small, bounded source hypotheses from repair captures. `variants(source, name)`: a named
//! compiler-runtime signature, a shared final return, direct compound stores, a redundant loop guard and float-bit
//! call arguments (at most ten).
//! Left to Python (`None`): a function whose span holds no `{` (Python then indexes from the end of the text).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, slice_from, span, splice, Edit};
use super::{cs, escape, rx};

const FAMILY_RUNTIME: &str = "runtime_scalar_signature";
const ID: &str = r"[A-Za-z_]\w*";
const FLOATS: [(&str, &str); 4] =
    [("0x3DCCCCCD", "0.1f"), ("0x3F000000", "0.5f"), ("0x3F800000", "1.0f"), ("0x40000000", "2.0f")];

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `for a, b, value in sorted(edits, reverse=True): text = text[:a] + value + text[b:]`.
fn apply_reverse(source: &[char], mut edits: Vec<Edit>) -> Text {
    edits.sort();
    edits.reverse();
    splice(source.to_vec(), &edits)
}

fn find_from(t: &[char], ch: char, start: usize, end: usize) -> Option<usize> {
    (start..end.min(t.len())).find(|&i| t[i] == ch)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = find_from(&clean, '{', sp.0, sp.1)?;
    let body = slice(&clean, opening, sp.1);
    if re_m(r"\bvolatile\b|^\s*#").search(&clean, 0).is_some() {
        return Some(vec![]);
    }
    let mut result: Vec<(String, Text)> = vec![];
    let runtime: [(&str, &str); 2] = [
        ("__d_to_ull", "u64 __d_to_ull(f64 value) { return (u64)value; }"),
        ("__ll_mod", "s64 __ll_mod(s64 a, s64 b) { s64 r = a % b; if ((r < 0 && b > 0) || (r > 0 && b < 0)) r += b; return r; }"),
    ];
    for (k, v) in runtime {
        if name == cs(k).as_slice() {
            result.push((FAMILY_RUNTIME.into(), join(&[&source[..sp.0], &cs(v), &cs("\n"), slice_from(source, sp.1)])));
        }
    }
    // a shared final return
    if let Some(fin) = re(r"\breturn\s+(-?\d+)\s*;\s*}$").search(body, 0) {
        let blocked = re(&format!(r"\b(?:goto|switch)\b|{ID}\s*:(?!:)")).search(body, 0).is_some();
        if !blocked {
            let fstart = span(&fin, 0).0;
            let value = group(body, &fin, 1);
            let pat = rx(&[&cs(r"\breturn\s+"), &escape(value), &cs(r"\s*;")], 0);
            let head = slice(body, 0, fstart);
            for early in finditer(&pat, head, 0, head.len()).into_iter().take(2) {
                let label = cs("decomp_shared_return");
                if rx(&[&cs(r"\b"), &label, &cs(r"\b")], 0).search(&clean, 0).is_some() {
                    continue;
                }
                let (es, ee) = span(&early, 0);
                let edits: Vec<Edit> = vec![
                    (opening + fstart, opening + fstart, join(&[&label, &cs(":\n")])),
                    (opening + es, opening + ee, join(&[&cs("goto "), &label, &cs(";")])),
                ];
                result.push(("shared_return_tail".into(), apply_reverse(source, edits)));
            }
        }
    }
    // direct scalar/field stores
    let lhs = format!(r"{ID}(?:\s*(?:->|\.)\s*{ID}|\[\d+\])*");
    let compound = re(&format!(r"(?P<lhs>{lhs})\s*=\s*(?P=lhs)\s*(?P<op>[|&^])\s*(?P<rhs>0[xX][0-9A-Fa-f]+|\d+)\s*;"));
    for hit in finditer(&compound, body, 0, body.len()).into_iter().take(4) {
        let (a, b) = (opening + span(&hit, 0).0, opening + span(&hit, 0).1);
        let ins = join(&[group(body, &hit, 1), &cs(" "), group(body, &hit, 2), &cs("= "), group(body, &hit, 3), &cs(";")]);
        result.push(("direct_compound_store".into(), join(&[&source[..a.min(source.len())], &ins, slice_from(source, b)])));
    }
    // a redundant nonzero guard around a counted loop
    let pattern = format!(
        r"\bif\s*\(\s*(?P<n>{ID})\s*!=\s*0\s*\)\s*{{\s*(?P<loop>for\s*\(\s*(?P<i>{ID})\s*=\s*0\s*;\s*(?P=i)\s*<\s*(?P=n)\s*;\s*(?P=i)\+\+\s*\)\s*{{)"
    );
    for hit in finditer(&re(&pattern), body, 0, body.len()).into_iter().take(2) {
        let hs = span(&hit, 0).0;
        let loop_start = opening + span(&hit, 2).0;
        let loop_end = close(&clean, opening + span(&hit, 0).1 - 1, '{', '}');
        let guard_open = find_from(body, '{', hs, body.len())?;
        let guard_end = close(&clean, opening + guard_open, '{', '}');
        if let (Some(le), Some(ge)) = (loop_end, guard_end) {
            if strip(slice(&clean, le, ge.saturating_sub(1))).is_empty() {
                result.push((
                    "redundant_loop_guard".into(),
                    join(&[slice(source, 0, opening + hs), slice(source, loop_start, le), slice_from(source, ge)]),
                ));
            }
        }
    }
    // candidate-local prototypes: bit-pattern constants and their float interpretation
    let call_re = re(&format!(r"\b({ID})\s*\("));
    for call in finditer(&call_re, body, 0, body.len()) {
        let callee = group(body, &call, 1);
        if ["if", "while", "for", "sizeof", "switch"].iter().any(|k| callee == cs(k).as_slice()) {
            continue;
        }
        let call_end = span(&call, 0).1;
        let Some(end) = close_paren(body, call_end - 1) else { continue };
        let args: Vec<Text> = slice(body, call_end, end - 1).split(|c| *c == ',').map(|x| x.to_vec()).collect();
        let proto_re = rx(&[&cs(r"\b(?:extern\s+)?(?:s32|int|void)\s+"), &escape(callee), &cs(r"\s*\(([^;{}()]*)\)\s*;")], 0);
        let head = slice(&clean, 0, opening);
        let proto = finditer(&proto_re, head, 0, head.len());
        let calls_re = rx(&[&cs(r"\b"), &escape(callee), &cs(r"\s*\(")], 0);
        if proto.len() != 1 || finditer(&calls_re, body, 0, body.len()).len() != 1 {
            continue;
        }
        let (ts, te) = span(&proto[0], 1);
        let types: Vec<Text> = head[ts..te].split(|c| *c == ',').map(|x| x.to_vec()).collect();
        if types.len() != args.len() {
            continue;
        }
        for index in 0..args.len() {
            let key: String = strip(&args[index]).iter().map(|c| c.to_ascii_uppercase()).collect::<String>().replace("0X", "0x");
            let Some((_, value)) = FLOATS.iter().find(|(k, _)| *k == key) else { continue };
            let ty = strip(&types[index]);
            if !["s32", "int", "u32", "unsigned int"].iter().any(|k| ty == cs(k).as_slice()) {
                continue;
            }
            let (mut new_args, mut new_types) = (args.clone(), types.clone());
            new_args[index] = cs(value);
            new_types[index] = cs("f32");
            let comma = |v: &[Text]| -> Text { v.join(&',') };
            let edits: Vec<Edit> = vec![(opening + call_end, opening + end - 1, comma(&new_args)), (ts, te, comma(&new_types))];
            result.push(("float_argument_bits".into(), apply_reverse(source, edits)));
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for r in result {
        if !seen.contains(&r) {
            seen.push(r);
        }
    }
    seen.truncate(10);
    Some(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "observed_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))))
        }
        _ => None,
    }
}
