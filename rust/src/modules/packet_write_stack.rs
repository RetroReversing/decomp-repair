//! packet_write_stack.py: recover the separate status object and unaligned reply in a packet write.
//! `rewrite` takes the located function (`view(source, name)`, built by the dispatch); `Ok(None)` is Python's `None`,
//! `Err(())` a case Python answers in a way the port cannot (a literal beyond 128 bits, a non-ASCII hex digit): the
//! dispatch answers `ni` and the Python stays.
use super::integer_repair_support::{integer, view, View, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

const STATUS: &str = "pakQueryStatus";
const CALLS: [&str; 9] = [
    "pif_lock", STATUS, STATUS, "pfs_build_write_cmd", "__osSiRawStartDma", "osRecvMesg", "__osSiRawStartDma", "osRecvMesg", "pif_unlock",
];
type Text = Vec<char>;

fn body_pattern() -> Text {
    let mut p = String::new();
    p.push_str(r"pif_lock\(\); (?P<base>@I) = (?:\(char \*\))?&(?P<order>@I) \+ (?P<offset>@N); ");
    p.push_str(r"(?P<result>@I) = @S\((?P<queue>@I), &sp20\); if \((?P=result) == 0\) { ");
    p.push_str(r"(?P<kind>@I) = sp20 & 0xC000 & 0xFFFF; ");
    p.push_str(r"if \((?P=kind) == 0x8000\) { if \(\(u32\) \((?P<channel>@I) & 0xFF\) >= 0x40U\) { ");
    p.push_str(r"(?P=result) = -1U; } } else if \((?P=kind) != 0xC000\) { (?P=result) = 8; } ");
    p.push_str(r"if \((?P=result) != 0\) { } else { (?P<loop>@I): if \(sp22 & 0x80\) { ");
    p.push_str(r"@S\((?P=queue), &sp20\); goto (?P=loop); } pfs_build_write_cmd\((?P=channel) & 0xFF, (?P<data>@I)\); ");
    p.push_str(r"(?P<dma>@I) = (?:\(char \*\))?&(?P=order) \+ (?P=offset); ");
    p.push_str(r"__osSiRawStartDma\(1, (?P=dma)\); osRecvMesg\((?P=queue), 0, 1\); __osSiRawStartDma\(0, (?P=dma)\); ");
    p.push_str(r"M2C_FIELD\(&(?P<stream>@I), s8 \*, (?P<stamp>@N)\) = 5; osRecvMesg\((?P=queue), 0, 1\); ");
    let reads: Vec<String> = [("10", "4"), ("14", "8"), ("18", "0xC")]
        .iter()
        .map(|(slot, offset)| format!(r"sp{slot} = M2C_UNALIGNED32\(M2C_FIELD\((?P=base), M2C_UNK \*, {offset}\)\);"))
        .collect();
    p.push_str(&reads.join(" "));
    p.push(' ');
    p.push_str(r"(?P=result) = \(u32\) \(sp11 & 0xC0\) >> 4; } } pif_unlock\(\); return (?P=result);");
    p.replace("@I", IDENT).replace("@N", NUMBER).replace("@S", STATUS).chars().collect()
}

fn t(s: &[char]) -> String {
    s.iter().collect()
}

/// `' '.join(line.split())`.
fn collapse(line: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in line.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_instructions(lines)`; `None`: `normalized_integer_lines` hands back.
fn instructions(lines: &[Text]) -> Option<Vec<Text>> {
    let mut text: Text = vec![];
    for (k, l) in lines.iter().enumerate() {
        if k > 0 {
            text.push('\n');
        }
        text.extend(collapse(l));
    }
    let rx = re(r"\((0x[\da-fA-F]+) & 0xFFFF\)");
    let mut out: Text = vec![];
    let mut last = 0;
    for m in rx.find_all(&text) {
        out.extend_from_slice(&text[last..m[0].unwrap()]);
        out.extend_from_slice(&text[m[2].unwrap()..m[3].unwrap()]);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&text[last..]);
    let mut split: Vec<Text> = out.split(|&c| c == '\n').map(|s| s.to_vec()).collect();
    if split.last().map_or(false, |l| l.is_empty()) {
        split.pop();
    }
    normalized_integer_lines(&split)
}

/// `evidence(rows)`.
pub fn evidence(rows: &[Text]) -> bool {
    let calls: Vec<Text> = rows
        .iter()
        .filter(|l| l.starts_with(&cs("jal ")) || l.starts_with(&cs("jalr ")))
        .map(|l| l[4..].to_vec())
        .collect();
    if calls.len() != CALLS.len() || calls.iter().zip(CALLS.iter()).any(|(a, b)| *a != cs(b)) {
        return false;
    }
    if rows.iter().filter(|r| **r == cs("addiu $a1, $sp, 32")).count() != 2 {
        return false;
    }
    let mut seq: Vec<String> = vec![];
    for (reg, offset) in [("$v0", 4), ("$v1", 8), ("$a0", 12)] {
        for (op, delta) in [("lwl", 0), ("lwr", 3)] {
            seq.push(format!("{op} {reg}, {}($s2)", offset + delta));
        }
    }
    for (reg, offset) in [("$v0", 16), ("$v1", 20), ("$a0", 24)] {
        for (op, delta) in [("swl", 0), ("swr", 3)] {
            seq.push(format!("{op} {reg}, {}($sp)", offset + delta));
        }
    }
    seq.extend(["lbu $v0, 17($sp)", "andi $v0, $v0, 192", "srl $s0, $v0, 4"].map(String::from));
    let joined: String = rows.iter().map(|r| t(r)).collect::<Vec<_>>().join("\n");
    joined.contains(&seq.join("\n"))
        && rows.contains(&cs("addiu $sp, $sp, -64"))
        && ["lhu $v1, 32($sp)", "lbu $v0, 34($sp)", "andi $v0, $v0, 128", "andi $v1, $v1, 49152", "sltiu $v0, $v0, 64"]
            .iter()
            .all(|r| rows.contains(&cs(r)))
}

/// `applies(lines)`; `None`: hand back.
pub fn applies(lines: &[Text]) -> Option<bool> {
    Some(evidence(&instructions(lines)?))
}

/// `rewrite(part, name, context, loc, body, end, lines)`; `loc` is the location-to-type map (a dict: later duplicates win).
pub fn rewrite(part: &View, name: &[char], context: &[char], loc: &[(Text, Text)], body: &[char], end: isize, lines: &[Text]) -> Result<Option<Text>, ()> {
    let pattern = body_pattern();
    let Some(m) = fullmatch(&[&pattern], 0, body) else { return Ok(None) };
    let Some(rows) = instructions(lines) else { return Err(()) };
    if !evidence(&rows) {
        return Ok(None);
    }
    let names = crate::pyre::Regex::new(&pattern, 0).map_err(|_| ())?.names.clone();
    let g = |k: &str| grp(body, &m, names[k]).unwrap().to_vec();
    let (queue, channel, data, order, stream) = (g("queue"), g("channel"), g("data"), g("order"), g("stream"));
    let mut types: BTreeMap<Text, Text> = BTreeMap::new();
    let mut keys: Vec<Text> = vec![];
    for (k, v) in [("sp10", "M2C_UNK"), ("sp14", "M2C_UNK"), ("sp18", "M2C_UNK"), ("sp20", "u16")] {
        types.insert(cs(k), cs(v));
        keys.push(cs(k));
    }
    for (k, v) in [("kind", "s32"), ("result", "u32"), ("base", "void*"), ("dma", "void*")] {
        types.insert(g(k), cs(v));
        keys.push(g(k));
    }
    let mut dict: BTreeMap<Text, Text> = BTreeMap::new();
    for (k, v) in loc {
        dict.insert(k.clone(), v.clone());
    }
    let distinct: BTreeSet<&Text> = [&queue, &channel, &data, &order, &stream].into_iter().collect();
    if types.len() != 8 || types != dict || distinct.len() != 5 {
        return Ok(None);
    }
    let clean = &part.clean;
    let prefix_src = slice(clean, 0, part.opening);
    let (q, c, d) = (t(&queue), t(&channel), t(&data));
    let sig = re(&format!(r"\bu32\s+{}\(s32 {q}, s32 {c}, M2C_UNK {d}\)\s*$", t(&escape(name))));
    let Some(signature) = sig.search(prefix_src, 0) else { return Ok(None) };
    let before = slice(clean, 0, signature[0].unwrap());
    let mut prefix: Text = vec![];
    for (k, w) in before.split(|&x| py_isspace(x)).filter(|w| !w.is_empty()).enumerate() {
        if k > 0 {
            prefix.push(' ');
        }
        prefix.extend_from_slice(w);
    }
    let declarations: Vec<Text> = re(r"[^;]+;").find_all(&prefix).iter().map(|m| prefix[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let (order_s, stream_s, name_s) = (t(&order), t(&stream), t(name));
    let mut expected: BTreeSet<String> = [
        "M2C_UNK __osSiRawStartDma(M2C_UNK, void *);",
        "M2C_UNK osRecvMesg(s32, M2C_UNK, M2C_UNK);",
        "u32 pakQueryStatus(s32, u16 *);",
        "M2C_UNK pfs_build_write_cmd(s32, M2C_UNK);",
        "M2C_UNK pif_lock();",
        "M2C_UNK pif_unlock();",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    expected.insert(format!("extern M2C_UNK {order_s};"));
    expected.insert(format!("extern M2C_UNK {stream_s};"));
    let have: BTreeSet<String> = declarations.iter().map(|x| t(crate::modules::csource::strip(x))).collect();
    let mut words: Vec<String> = CALLS.iter().map(|s| s.to_string()).collect();
    words.extend([order_s.clone(), stream_s.clone(), name_s.clone()]);
    let existing: Vec<String> = words.iter().map(|w| t(&escape(&cs(w)))).collect();
    let after = if end + 1 >= 0 { slice_from(clean, (end + 1) as usize) } else { slice_from(clean, (clean.len() as isize + end + 1).max(0) as usize) };
    if declarations.len() != expected.len()
        || have != expected
        || prefix.last() != Some(&';')
        || re(&format!(r"\b(?:{})\b", existing.join("|"))).search(context, 0).is_some()
        || !crate::modules::csource::strip(after).is_empty()
        || re_m(r"^\s*#\s*define\s+bytes\b").search(context, 0).is_some()
    {
        return Ok(None);
    }
    let (offset, stamp) = (g("offset"), g("stamp"));
    let (Some(off), Some(stm)) = (integer(&offset), integer(&stamp)) else { return Err(()) };
    let rows_s: BTreeSet<String> = rows.iter().map(|r| t(r)).collect();
    if ![
        format!("addiu $s2, $s2, %lo({order_s} + {off})"),
        format!("addiu $s0, $s0, %lo({order_s} + {off})"),
        format!("sb $v0, %lo({stream_s} + {stm})($at)"),
    ]
    .iter()
    .all(|r| rows_s.contains(r))
    {
        return Ok(None);
    }
    let offset = t(&offset);
    let stamp = t(&stamp);
    let out = format!(
        r#"int __osSiRawStartDma(int, void *);
int osRecvMesg(int, void *, int);
int {STATUS}(int, unsigned char *);
void pfs_build_write_cmd(unsigned char, unsigned char *);
void pif_lock(void);
void pif_unlock(void);
extern unsigned char {stream_s}[];
extern unsigned char {order_s}[];
typedef struct {{ unsigned char bytes[12]; }} __m2c_copy_reply_t;

int {name_s}(int {q}, unsigned char {c}, unsigned char *{d}) {{
    int __m2c_copy_result;
    unsigned short __m2c_copy_kind;
    unsigned char *__m2c_copy_base = {order_s} + {offset};
    __m2c_copy_reply_t __m2c_copy_reply;
    unsigned char __m2c_copy_status[4];
    pif_lock();
    __m2c_copy_result = {STATUS}({q}, __m2c_copy_status);
    __m2c_copy_kind = *(unsigned short *)__m2c_copy_status & 0xc000;
    if (__m2c_copy_result == 0) {{
        switch (__m2c_copy_kind) {{
        case 0x8000:
            if ({c} >= 0x40) __m2c_copy_result = -1;
            break;
        case 0xc000:
            break;
        default:
            __m2c_copy_result = 8;
        }}
    }}
    if (__m2c_copy_result != 0) {{
        pif_unlock();
        return __m2c_copy_result;
    }}
    while (__m2c_copy_status[2] & 0x80) {STATUS}({q}, __m2c_copy_status);
    pfs_build_write_cmd({c}, {d});
    __osSiRawStartDma(1, {order_s} + {offset});
    osRecvMesg({q}, 0, 1);
    __osSiRawStartDma(0, {order_s} + {offset});
    {stream_s}[{stamp}] = 5;
    osRecvMesg({q}, 0, 1);
    __m2c_copy_base += 4;
    __m2c_copy_reply = *(__m2c_copy_reply_t *)__m2c_copy_base;
    __m2c_copy_result = (__m2c_copy_reply.bytes[1] & 0xc0) >> 4;
    pif_unlock();
    return __m2c_copy_result;
}}
"#
    );
    Ok(Some(cs(&out)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let rows_of = |x: &str| -> Vec<Text> { items(x).iter().map(|r| text(r)).collect() };
    match name {
        "packet_write_stack.evidence" => Some(b(evidence(&rows_of(a[0])))),
        "packet_write_stack.applies" => Some(applies(&rows_of(a[0])).map_or("ni".to_string(), b)),
        "packet_write_stack.rewrite" => {
            // a[0] source, a[1] name, a[2] context, a[3] loc pairs, a[4] body, a[5] end, a[6] lines
            let source = text(a[0]);
            let nm = text(a[1]);
            let Some(part) = view(&source, &nm) else { return Some("none".into()) };
            let loc: Vec<(Text, Text)> = items(a[3])
                .iter()
                .map(|p| {
                    let kv = items(p);
                    (text(kv[0]), text(kv[1]))
                })
                .collect();
            Some(match rewrite(&part, &nm, &text(a[2]), &loc, &text(a[4]), int(a[5]), &rows_of(a[6])) {
                Ok(r) => opt(r, |x| s(&x)),
                Err(()) => "ni".to_string(),
            })
        }
        _ => None,
    }
}
