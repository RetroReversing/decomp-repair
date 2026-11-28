//! constant_store_early_local.py: a literal stored after a float-to-integer conversion, held in a local set before the
//! conversion's float arithmetic.
use super::adjacent_halfword_fields::int_base0;
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, span};
use super::wave7_i_util::*;
use super::{cs, escape};

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "constant_store_early_local";
const LIMIT: usize = 6;
const WINDOW: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn lines_of(t: &[char]) -> Vec<Text> {
    t.split(|&c| c == '\n').map(|l| l.to_vec()).collect()
}

fn join(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name)`. Outer `None`: a literal Python's `int(x, 0)` rejects or one beyond 128 bits.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(sp) = find(source, name) else { return none };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let Some(opening) = opening else { return none };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return none };
    if clean[opening..end].contains(&'#') {
        return none;
    }
    let float_re = re(&format!(r"\b(?:f32|f64|float|double)\s+({IDENT})\s*;"));
    let region = &clean[opening..end];
    let floats: Vec<Text> = float_re.find_all(region).iter().map(|m| group(region, m, 1).to_vec()).collect();
    let conversion = re(&format!(r"^[ \t]*({IDENT})\s*=\s*\((?:u32|s32|u16|s16|u8|s8)\)\s*({IDENT})\s*;[ \t]*$"));
    let literal = re(&format!(
        r"^([ \t]*\*\s*\(\(\s*([su](?:8|16|32))\s*\*\s*\)\s*\(\(\(\s*char\s*\*\s*\)\s*[^;=]*?\)\s*\+\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\)\s*=\s*)(0[xX][0-9a-fA-F]+|[1-9]\d*)[uU]?(\s*;[ \t]*)$"
    ));
    let call = re(&format!(r"(?<![\w)])(?!(?:if|while|for|switch|return|sizeof)\b){IDENT}\s*\("));
    let lines = lines_of(source);
    let cleaned = lines_of(&clean);
    let first = source[..opening].iter().filter(|&&c| c == '\n').count();
    let last = source[..(end - 1).min(source.len())].iter().filter(|&&c| c == '\n').count();
    let mut result: Vec<(String, Text)> = vec![];
    let mut index = first + 1;
    while index < last {
        let cur = index;
        index += 1;
        let Some(hit) = conversion.match_at(&cleaned[cur], 0) else { continue };
        let src_name = group(&cleaned[cur], &hit, 2);
        if !floats.iter().any(|f| &f[..] == src_name) {
            continue;
        }
        let dest = group(&cleaned[cur], &hit, 1).to_vec();
        let assign = re(&format!(r"^[ \t]*{}\s*=(?!=)", st(&escape(src_name))));
        let stop = first.max(cur.saturating_sub(8));
        let computed = (stop + 1..=cur).rev().find(|&k| assign.match_at(&cleaned[k], 0).is_some());
        let Some(computed) = computed else { continue };
        for later in cur + 1..last.min(cur + 1 + WINDOW) {
            if call.search(&cleaned[later], 0).is_some() || cleaned[later].contains(&'{') || cleaned[later].contains(&'}') {
                break;
            }
            let Some(store) = literal.match_at(&lines[later], 0) else { continue };
            let value = group(&lines[later], &store, 3);
            if int_base0(value)? > 0x7FFF {
                continue;
            }
            let local = format!("cst_{:x}", int_base0(value)?);
            if re(&format!(r"\b{local}\b")).search(source, 0).is_some() {
                continue;
            }
            let indent: Text = lines[computed].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut edited = lines.clone();
            let mut l = group(&lines[later], &store, 1).to_vec();
            l.extend(cs(&local));
            l.extend_from_slice(group(&lines[later], &store, 4));
            edited[later] = l;
            let mut c = indent;
            c.extend(cs(&format!("{local} = {};\n", st(value))));
            c.extend_from_slice(&lines[computed]);
            edited[computed] = c;
            let mut f = lines[first].clone();
            f.extend(cs(&format!("\n  s32 {local};")));
            edited[first] = f;
            result.push((FAMILY.to_string(), join(&edited)));
            let before = later - 1;
            if before > cur
                && re(&format!(r"\b{}\b", st(&escape(&dest)))).search(&lines[before], 0).is_some()
                && call.search(&cleaned[before], 0).is_none()
            {
                let mut swapped = edited.clone();
                swapped[before] = edited[later].clone();
                swapped[later] = edited[before].clone();
                result.push((FAMILY.to_string(), join(&swapped)));
            }
            break;
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    result.truncate(LIMIT);
    let _ = span;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_store_early_local.variants" => Some(answer(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
