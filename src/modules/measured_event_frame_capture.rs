//! measured_event_frame_capture.py: stage an early count and reserve the measured stack event space.
//! Domain: `rows` are (marker, target, candidate) triples of str; a hexadecimal digit Python's `int` accepts that is not
//! ASCII (in `normalized_integer_lines`) answers `None` (keep the Python).
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, span};
use super::{cs, escape};

type Text = Vec<char>;
pub type Row = (Text, Text, Text);

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn has(t: &[char], p: &str) -> bool { let p = cs(p); t.windows(p.len()).any(|w| w == &p[..]) }

fn side(rows: &[Row], n: usize) -> Option<Text> {
    let lines: Vec<Text> = rows.iter().map(|r| if n == 1 { r.1.clone() } else { r.2.clone() }).filter(|l| !l.is_empty()).collect();
    Some(normalized_integer_lines(&lines)?.join(&'\n'))
}

/// `variants(source, name, header, rows)`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(60..=100).contains(&rows.len()) { return none; }
    let target = side(rows, 1)?;
    let candidate = side(rows, 2)?;
    let tr = re(r"lw \$v1, \(\$s0\)\nmove \$s1, \$a0\naddiu \$v0, \$zero, -1\nsw \$v0, 60\(\$s1\)\naddiu \$v0, \$zero, 16000\nsw \$v0, 72\(\$s1\)\nsw \$v1, 68\(\$s1\)");
    if tr.search(&target, 0).is_none() || !has(&target, "addiu $sp, $sp, -64") || !has(&candidate, "addiu $sp, $sp, -48")
        || !has(&target, "sh $v0, 24($sp)") || !has(&target, "addiu $a1, $sp, 24") { return none; }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return none };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_count)\b").search(&part.clean, 0).is_some() { return none; }
    part.end = end;
    let init = re(&format!(
        r"(?P<first>M2C_FIELD\((?P<dst>{IDENT}), s32 \*, 0x3C\)\s*=\s*-1\s*;)\s*(?P<count>M2C_FIELD\((?P=dst), u32 \*, 0x44\)\s*=\s*\(u32\)\s*M2C_FIELD\((?P<src>{IDENT}), u32 \*, 0\)\s*;)\s*(?P<third>M2C_FIELD\((?P=dst), s32 \*, 0x48\)\s*=\s*0x3[Ee]80\s*;)"
    ));
    let body = part.body();
    let hits = finditer(&init, body, 0, body.len());
    if hits.len() != 1 { return none; }
    let hit = &hits[0];
    let n = |k: &str| init.names[k];
    let (dst, src) = (group(body, hit, n("dst")), group(body, hit, n("src")));
    let sig = re(&format!(r"\bvoid\s+{}\s*\(void\s*\*\s*{}\s*,\s*void\s*\*\s*{}\s*\)\s*$", esc(name), esc(dst), esc(src)));
    if dst == src || sig.search(&part.clean[..part.opening], 0).is_none() || re(r"\b__repair_count\b").search(header, 0).is_some() { return none; }
    let decl_rx = re(&format!(r"\bs16\s+(?P<event>{IDENT})\s*;"));
    let decls = finditer(&decl_rx, body, 0, body.len());
    if decls.len() != 1 { return none; }
    let decl = &decls[0];
    let event = group(body, decl, decl_rx.names["event"]);
    let e = esc(event);
    let initr = finditer(&re(&format!(r"\b{e}\s*=\s*5\s*;")), body, 0, body.len());
    let address = finditer(&re(&format!(r"(?&)\s*{e}\b")), body, 0, body.len());
    if initr.len() != 1 || address.len() != 1 || re(&format!(r"\b{e}\b")).find_all(body).len() != 3 { return none; }
    let original = &source[(part.opening + 1).min(source.len())..part.end.saturating_sub(1).max(0).min(source.len())];
    if has(original, "/*") || has(original, "//") || has(original, "#") { return none; }
    let start = part.opening + 1;
    let j = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
    let m2c = |o: &[char], t: &str, nn: &str| j(&[&cs("M2C_FIELD("), o, &cs(&format!(", {t}, {nn})"))]);
    let replacement = j(&[
        &cs("__repair_count = M2C_FIELD("), src, &cs(", u32 *, 0);\n    "),
        group(body, hit, n("first")), &cs("\n    "), group(body, hit, n("third")), &cs("\n    "),
        &m2c(dst, "u32 *", "0x44"), &cs(" = __repair_count;"),
    ]);
    let (hs, he) = span(hit, 0);
    let (ds, de) = span(decl, 0);
    let (is, ie) = span(&initr[0], 0);
    let (as_, ae) = span(&address[0], 0);
    let fixed = edit(source, &[
        (start, start, cs("\n    u32 __repair_count;")),
        (start + hs, start + he, replacement),
        (start + ds, start + de, j(&[&cs("s16 "), event, &cs("[9];")])),
        (start + is, start + ie, j(&[event, &cs("[0] = 5;")])),
        (start + as_, start + ae, j(&[&cs("&"), event, &cs("[0]")])),
    ]);
    Some(vec![("measured_event_frame_capture".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_event_frame_capture.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
