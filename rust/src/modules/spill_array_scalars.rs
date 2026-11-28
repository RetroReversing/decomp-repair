//! spill_array_scalars.py: split local `spNN[k]` stack arrays into scalar locals, chaining `stack_word_half_read`.
//! Returns `None`/`"ni"` when Python raises `ValueError` in `int(..., 0)` (nonzero leading-zero decimals like `010` or
//! >4300-digit decimal literals, or bad asm offsets in `stack_word_half_read`). Numbers > 2^100 saturate.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{contains, digit_value, finditer, group, re, rstrip, slice, Edit};
use super::{cs, stack_word_half_read};

type Text = Vec<char>;
const FAMILY: &str = "spill_array_scalars";
const LIMIT: i128 = 128;
const BIG: i128 = 1 << 100;

fn int0(t: &[char]) -> Result<i128, ()> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        let mut v: i128 = 0;
        for &c in &t[2..] {
            v = v.saturating_mul(16).saturating_add(c.to_digit(16).ok_or(())? as i128).min(BIG);
        }
        return Ok(v);
    }
    if t.len() > 4300 {
        return Err(());
    }
    if t.len() > 1 && digit_value(t[0]) == Some(0) {
        for &c in t {
            if digit_value(c).ok_or(())? != 0 {
                return Err(());
            }
        }
    }
    let mut v: i128 = 0;
    for &c in t {
        let d = digit_value(c).ok_or(())?;
        v = v.saturating_mul(10).saturating_add(d as i128).min(BIG);
    }
    Ok(v)
}

fn split(source: &[char], name: &[char]) -> Result<Option<Text>, ()> {
    let Some(part) = view(source, name) else { return Ok(None) };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() {
        return Ok(None);
    }
    let decl_re = re(r"(?<=[;{}])\s*([su]32|M2C_UNK|int)\s+(sp[0-9A-F]+)\s*\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\]\s*;");
    let indexed_re = re(r"\s*\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\]");
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&decl_re, &part.clean, part.opening, part.end) {
        let ty = group(&part.clean, &hit, 1);
        let array = group(&part.clean, &hit, 2);
        let size = int0(group(&part.clean, &hit, 3))?;
        let array_str: String = array.iter().collect();
        if !(2..=LIMIT).contains(&size) || re(&format!(r"\b{array_str}_\d")).search(&part.clean, 0).is_some() {
            continue;
        }
        let mention_re = re(&format!(r"\b{array_str}\b"));
        let name_start = hit[4].unwrap();
        let mut uses: Vec<Edit> = vec![];
        let mut broke = false;
        for u in finditer(&mention_re, &part.clean, part.opening, part.end) {
            let use_start = u[0].unwrap();
            if name_start == use_start {
                continue;
            }
            let use_end = u[1].unwrap();
            let Some(index) = indexed_re.match_at(&part.clean, use_end) else {
                broke = true;
                break;
            };
            let idx = int0(group(&part.clean, &index, 1))?;
            let before = rstrip(slice(&part.clean, part.opening, use_start));
            let addr_of = before.ends_with(&['&']) && !before.ends_with(&['&', '&']);
            if idx >= size || addr_of {
                broke = true;
                break;
            }
            uses.push((use_start, index[1].unwrap(), cs(&format!("{array_str}_{idx}"))));
        }
        if !broke && !uses.is_empty() {
            let ty_str: String = ty.iter().collect();
            let locals = (0..size)
                .map(|idx| format!("{ty_str} {array_str}_{idx};"))
                .collect::<Vec<_>>()
                .join(" ");
            edits.push((hit[2].unwrap(), hit[1].unwrap(), cs(&locals)));
            edits.extend(uses);
        }
    }
    Ok(if edits.is_empty() { None } else { Some(edit(source, &edits)) })
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    if asm.iter().any(|c| !c.is_ascii() && digit_value(*c).is_some())
        || (contains(source, "unksp")
            && re(r"\b(?:unksp|sp)[0-9A-F]+\[\d+\]")
                .find_all(source)
                .into_iter()
                .any(|m| source[m[0].unwrap()..m[1].unwrap()].iter().any(|c| !c.is_ascii())))
    {
        return None;
    }
    let mut out: Vec<Text> = vec![];
    for (_, narrowed) in stack_word_half_read::variants(source, name, asm)?.into_iter().take(1) {
        if let Some(s) = split(&narrowed, name).ok()? {
            out.push(s);
        }
    }
    let plain = split(source, name).ok()?;
    if let Some(p) = plain {
        if out.is_empty() {
            out.push(p);
        }
    }
    Some(out.into_iter().map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "spill_array_scalars.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(
                variants(&text(a[0]), &text(a[1]), &asm)
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
