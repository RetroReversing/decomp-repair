//! stack_slot_record_copy.py: m2c's stack slots stored word by word through a pointer, as the local record the game copied.
//! A Python `ValueError` (`int(text, 0)` on a number like `08`, or one past 128 bits) is `Err(())`: `ni`.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, re_m};
use super::scaffold_strip::unfence;
use super::wave3_m_util::{grp, int0};
use super::cs;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "stack_slot_record_copy";
const UNFENCED: &str = "stack_slot_record_copy_unfenced";
const BUMP_LATE: &str = "stack_slot_record_copy_bump_late";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn tx(t: &[char]) -> String {
    t.iter().collect()
}
fn num(t: &[char]) -> R<i128> {
    int0(t)?.map(|v| v as i128).ok_or(())
}
fn replace_all(t: &[char], old: &[char], new: &[char]) -> Text {
    if old.is_empty() {
        return t.to_vec();
    }
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}
fn sub_all(re: &crate::pyre::Regex, repl: &[char], t: &[char], count: usize) -> Text {
    super::wave3_m_util::sub(re, repl, t, count)
}
fn ends_stmt(t: &[char]) -> bool {
    let mut e = t.len();
    while e > 0 && crate::scan::py_isspace(t[e - 1]) {
        e -= 1;
    }
    matches!(t[..e].last(), Some('{') | Some('}') | Some(';'))
}

fn frame_re() -> crate::pyre::Regex {
    re_m(&format!(r"^[ \t]*(?:u8|s8|char)[ \t]+(?P<array>sp)\[(?P<size>{NUM})\];[ \t]*\n"))
}
fn slot_re() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+(?P<name>sp[0-9A-F]+)[ \t]+\(\*\([ \t]*(?P<type>{ID})[ \t]*\*\)[ \t]*\([ \t]*sp[ \t]*\+[ \t]*(?P<off>{NUM})[ \t]*\)\)[ \t]*\n"
    ))
}
fn store_re() -> crate::pyre::Regex {
    re(&format!(
        r"M2C_FIELD\(\s*(?P<base>{ID})\s*,\s*(?:s32|u32)\s*\*\s*,\s*(?P<off>{NUM})\s*\)\s*=\s*(?:\(\s*(?:s32|u32)\s*\)\s*)?(?P<slot>sp[0-9A-F]+)\s*;"
    ))
}

type Slots = Vec<(Text, i128)>;
struct Store {
    start: usize,
    end: usize,
    base: Text,
    off: Text,
    slot: Text,
}

fn copy_run(clean: &[char], lo: usize, hi: usize, slots: &Slots) -> R<Option<(Vec<Store>, i128)>> {
    let sr = store_re();
    let (gb, go, gs) = (sr.names["base"], sr.names["off"], sr.names["slot"]);
    let mut run: Vec<Store> = vec![];
    for m in finditer(&sr, clean, lo, hi) {
        let st = Store {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            base: grp(clean, &m, gb).unwrap().to_vec(),
            off: grp(clean, &m, go).unwrap().to_vec(),
            slot: grp(clean, &m, gs).unwrap().to_vec(),
        };
        if let Some(last) = run.last() {
            if !strip(&clean[last.end..st.start]).is_empty() || st.base != run[0].base {
                run.clear();
            }
        }
        if !slots.iter().any(|(n, _)| *n == st.slot) {
            run.clear();
            continue;
        }
        run.push(st);
        if run.len() == slots.len() {
            let mut starts: Vec<i128> = vec![];
            for s in &run {
                let off = slots.iter().find(|(n, _)| *n == s.slot).unwrap().1;
                let v = num(&s.off)? - off;
                if !starts.contains(&v) {
                    starts.push(v);
                }
            }
            let mut names: Vec<&Text> = run.iter().map(|s| &s.slot).collect();
            names.sort();
            names.dedup();
            if names.len() == slots.len() && starts.len() == 1 && starts[0] >= 0 {
                return Ok(Some((run, starts[0])));
            }
            run.remove(0);
        }
    }
    Ok(None)
}

fn record_copy(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(span) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|i| i + span.0) else { return Ok(None) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(None) };
    if end == 0 {
        return Ok(None);
    }
    let fr = frame_re();
    let Some(frame) = fr.search(&clean[..end], opening) else { return Ok(None) };
    let size = num(grp(&clean, &frame, fr.names["size"]).unwrap())?;
    let sr = slot_re();
    let (gn, gt, go) = (sr.names["name"], sr.names["type"], sr.names["off"]);
    let defines = sr.find_all(&clean);
    let mut slots: Slots = vec![];
    for m in &defines {
        let ty = tx(grp(&clean, m, gt).unwrap());
        if ty == "s32" || ty == "u32" {
            let (n, o) = (grp(&clean, m, gn).unwrap().to_vec(), num(grp(&clean, m, go).unwrap())?);
            match slots.iter_mut().find(|e| e.0 == n) {
                Some(e) => e.1 = o,
                None => slots.push((n, o)),
            }
        }
    }
    let mut offs: Vec<i128> = slots.iter().map(|e| e.1).collect();
    offs.sort();
    let want: Vec<i128> = (0..size).step_by(4).collect();
    if slots.len() != defines.len() || size < 8 || size % 4 != 0 || offs != want {
        return Ok(None);
    }
    let body = &clean[opening..end];
    if re(r"\bsp\b").find_all(body).len() != 1 {
        return Ok(None);
    }
    let alt: Vec<String> = slots.iter().map(|e| tx(&e.0)).collect();
    if re(&format!(r"(?&)\s*\(?\s*(?:{})\b", alt.join("|"))).search(body, 0).is_some() {
        return Ok(None);
    }
    let Some((run, start)) = copy_run(&clean, opening, end, &slots)? else { return Ok(None) };
    let words = size / 4;
    let record = format!("__repair_slots{words}");
    let local = "__repair_frame";
    if re(&format!(r"\b{local}\b")).search(source, 0).is_some() {
        return Ok(None);
    }
    let base = tx(&run[0].base);
    let destination = if start != 0 { format!("(s8 *) ({base}) + 0x{start:X}") } else { format!("(s8 *) ({base})") };
    let copy = format!("*({record} *) ({destination}) = {local};");
    let mut inner: Text = source[opening..run[0].start].to_vec();
    inner.extend(copy.chars());
    inner.extend_from_slice(&source[run.last().unwrap().end..end]);
    for (slot, offset) in &slots {
        let r = re(&format!(r"(?<![\w.>]){}\b", tx(slot)));
        inner = sub_all(&r, &cs(&format!("{local}.w[{}]", offset / 4)), &inner, 0);
    }
    inner = sub_all(&fr, &cs(&format!("    {record} {local};\n")), &inner, 1);
    let typedef = if re(&format!(r"\b{record}\b")).search(source, 0).is_some() {
        String::new()
    } else {
        format!("typedef struct {{ s32 w[{words}]; }} {record};\n")
    };
    let mut before = source[..span.0].to_vec();
    let mut after = source[end..].to_vec();
    for m in &defines {
        let line = &source[m[0].unwrap()..m[1].unwrap()];
        before = replace_all(&before, line, &[]);
        after = replace_all(&after, line, &[]);
    }
    let mut out = before;
    out.extend(typedef.chars());
    out.extend_from_slice(&source[span.0..opening]);
    out.extend(inner);
    out.extend(after);
    Ok(Some(out))
}

fn bump_re() -> crate::pyre::Regex {
    re(&format!(
        r"(?:\(\s*\*\s*(?P<p>{ID})\s*\)|(?<![\w.>\])])\*\s*(?P<q>{ID})|(?<![\w.>*])(?P<g>{ID}))\s*=\s*(?P<value>{ID})\s*\+\s*1\s*;"
    ))
}

fn bare_blocks(clean: &[char], lo: usize, hi: usize) -> bool {
    let mut stack: Vec<usize> = vec![];
    let mut openers = std::collections::HashMap::new();
    for (i, &c) in clean[..hi.min(clean.len())].iter().enumerate() {
        if c == '{' {
            stack.push(i);
        } else if c == '}' {
            if let Some(o) = stack.pop() {
                openers.insert(i, o);
            }
        }
    }
    for (i, &c) in clean[lo.min(hi)..hi.min(clean.len())].iter().enumerate() {
        if c != '{' && c != '}' {
            continue;
        }
        let at = lo + i;
        let opener = if c == '{' { Some(at) } else { openers.get(&at).copied() };
        match opener {
            None => return false,
            Some(o) => {
                if !ends_stmt(&clean[..o]) {
                    return false;
                }
            }
        }
    }
    true
}

fn bump_late(source: &[char], name: &[char]) -> Option<Text> {
    let span = find(source, name)?;
    let clean = blank(source);
    let br = bump_re();
    let (gp, gq, gg) = (br.names["p"], br.names["q"], br.names["g"]);
    let member = re(r"[\s{}]*(?P<write>__repair_frame\.w\[\d+\]\s*=(?!=)[^;{}]*;)");
    let gw = member.names["write"];
    for bump in finditer(&br, &clean, span.0, span.1) {
        let (bs, be) = (bump[0].unwrap(), bump[1].unwrap());
        if !ends_stmt(&clean[..bs]) {
            continue;
        }
        let target = grp(&clean, &bump, gp).filter(|t| !t.is_empty()).or_else(|| grp(&clean, &bump, gq).filter(|t| !t.is_empty())).or_else(|| grp(&clean, &bump, gg))?;
        let tr = re(&format!(r"\b{}\b", tx(target)));
        let mut cursor = be;
        while let Some(m) = member.match_at(&clean, cursor) {
            let (ws, we) = (m[2 * gw].unwrap(), m[2 * gw + 1].unwrap());
            if tr.search(&clean[ws..we], 0).is_some() || !bare_blocks(&clean, cursor, ws) {
                break;
            }
            cursor = m[1].unwrap();
        }
        if cursor == be {
            continue;
        }
        let mut out = source[..bs].to_vec();
        out.extend_from_slice(&source[be..cursor]);
        out.push(' ');
        out.extend_from_slice(&source[bs..be]);
        out.extend_from_slice(&source[cursor..]);
        return Some(out);
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(copied) = record_copy(source, name)? else { return Ok(vec![]) };
    if copied.is_empty() {
        return Ok(vec![]);
    }
    let opened = unfence(&copied, name).filter(|t| !t.is_empty());
    let late = bump_late(opened.as_ref().unwrap_or(&copied), name).filter(|t| !t.is_empty());
    let mut out = vec![];
    if let Some(l) = late {
        out.push((BUMP_LATE.to_string(), l));
    }
    if let Some(o) = opened {
        out.push((UNFENCED.to_string(), o));
    }
    out.push((FAMILY.to_string(), copied));
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_slot_record_copy.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".into(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
