//! measured_kmc_wrappers.py: small KMC wrappers recovered when the linked diff exposes a result lifetime.
//! Complete for every argument; `None` ("keep the Python") only when `mips.normalized_integer_lines` hands its input back.
use super::csource::{blank, strip, sub};
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn s(t: &[char]) -> String { t.iter().collect() }

struct Hit { names: BTreeMap<String, usize>, caps: Caps, text: Text }

impl Hit {
    fn g(&self, n: &str) -> Text { group(&self.text, &self.caps, self.names[n]).to_vec() }
    fn span(&self, n: &str) -> (usize, usize) { span(&self.caps, self.names[n]) }
}

fn mk(r: &Regex, caps: Caps, text: &[char]) -> Hit {
    Hit { names: r.names.iter().map(|(k, v)| (k.clone(), *v)).collect(), caps, text: text.to_vec() }
}

fn fullmatch(p: &str, t: &[char]) -> Option<Hit> {
    let r = re(&format!(r"(?:{p})\Z"));
    let c = r.match_at(t, 0)?;
    Some(mk(&r, c, t))
}

fn search(p: &str, t: &[char]) -> Option<Hit> {
    let r = re(p);
    let c = r.search(t, 0)?;
    Some(mk(&r, c, t))
}

fn bool_mask() -> String {
    format!(r"addiu \$sp, \$sp, -(?P<frame>\d+)\nsw \$ra, (?P<ra>\d+)\(\$sp\)\njal (?P<call>{IDENT})\nnop\nsltu \$v1, \$zero, \$v0\nnegu \$v1, \$v1\nlw \$ra, (?P=ra)\(\$sp\)\nand \$v0, \$v0, \$v1\njr \$ra\naddiu \$sp, \$sp, (?P=frame)")
}
fn bool_source() -> String {
    format!(r"\s*s32 (?P<value>{IDENT});\s*(?P=value)\s*=\s*(?P<call>{IDENT})\(\s*\);\s*return\s+(?P=value)\s*&\s*(?P<mask>-\(\s*(?P=value)\s*\))\s*;\s*")
}
const COPY: &str = r"lw \$v1, \(\$a1\)\nmove \$v0, \$a0\nsw \$v1, (?P<first>\d+)\(\$v0\)\nlw \$v1, 4\(\$a1\)\nsw \$v1, (?P<second>\d+)\(\$v0\)\nlw \$v1, 8\(\$a1\)\njr \$ra\nsw \$v1, (?P<third>\d+)\(\$v0\)";
fn copy_source() -> String {
    format!(r"\s*M2C_FIELD\((?P<dst>{IDENT}), s32 \*, (?P<dstoff>{NUMBER})\)\s*=\s*(?:\(s32\)\s*)?M2C_FIELD\((?P<src>{IDENT}), s32 \*, (?P<srcoff>{NUMBER})\)\s*;")
}
const RETURN_ZERO: &str = r"lw \$ra, (?P<offset>\d+)\(\$sp\)\nmove \$v0, \$zero\njr \$ra\naddiu \$sp, \$sp, \d+$";
fn statement_call() -> String { format!(r"(?P<call>{IDENT})\s*\([0-9a-fA-FxXuU,\s-]*\);") }
fn field_write() -> String {
    format!(r"M2C_FIELD\((?:{IDENT}|M2C_FIELD\(&{IDENT}, void \*\*, {NUMBER}\)), [su](?:8|16) \*, {NUMBER}\)\s*=\s*{NUMBER};")
}
fn io_target() -> String {
    format!(r"lui \$v0, (?P<hi>\d+)\nori \$v0, \$v0, (?P<lo>\d+)\nlw \$v0, \(\$v0\)\nandi \$v0, \$v0, (?P<mask>\d+)\nbeqz \$v0, 36\nlui \$v0, %hi\((?P<out>D_[\da-fA-F]{{8}})\)\nsw \$a0, %lo\((?P=out)\)\(\$v0\)\nj (?P<name>{IDENT})\+40\nmove \$v0, \$zero\naddiu \$v0, \$zero, -1\njr \$ra\nnop")
}
fn io_source() -> String {
    format!(r"\s*if\s*\(\s*\*\(volatile s32 \*\)(?P<read>{NUMBER})\s*&\s*(?P<mask>{NUMBER})\s*\)\s*\{{\s*goto\s+(?P<label>{IDENT});\s*\}}\s*return\s+-1;\s*(?P=label)\s*:\s*\{{\s*(?P<out>D_[\da-fA-F]{{8}})\s*=\s*(?P<arg>{IDENT});\s*return\s+0;\s*\}}\s*")
}

fn words_join(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() { out.push(' '); }
        out.extend_from_slice(w);
    }
    out
}

fn decimal(t: &[char]) -> Option<u128> { s(t).parse::<u128>().ok() }

fn rows_missing(rows: &[(Text, Text, Text)], op: &str) -> bool {
    rows.iter().any(|(mark, left, right)| *mark != cs(" ") && words_join(left) == cs(op) && right.is_empty())
}

fn partition_tail(t: &[char]) -> Text {
    let sep = cs(", ");
    match t.windows(2).position(|w| w == &sep[..]) { Some(p) => t[p + 2..].to_vec(), None => vec![] }
}

fn copy_destination(part: &View, name: &[char], header: &[char], w: &Hit) -> Option<Text> {
    let before = slice(&part.clean, 0, part.opening);
    let sig = search(&format!(r"\b(?P<type>void\s+){}\s*\(\s*void\s*\*\s*(?P<dst>{IDENT}),\s*void\s*\*\s*(?P<src>{IDENT})\s*\)\s*$", esc(name)), before)?;
    // `signature.start()` is the start of the whole match
    let start = sig.caps[0].unwrap();
    let mut hay = blank(header);
    hay.extend_from_slice(slice(&part.clean, 0, start));
    hay.extend_from_slice(&part.clean[part.end.min(part.clean.len())..]);
    if re(&format!(r"\b{}\b", esc(name))).search(&hay, 0).is_some() { return None; }
    let body = part.body();
    let cs_re = re(&copy_source());
    let stores = finditer(&cs_re, body, 0, body.len());
    if stores.len() != 3 { return None; }
    if !strip(&sub(&cs_re, body, &[])).is_empty() { return None; }
    for (store, (field, offset)) in stores.iter().zip([("first", 0i128), ("second", 4), ("third", 8)]) {
        let h = mk(&cs_re, store.clone(), body);
        if h.g("src") != sig.g("src") || h.g("dst") != sig.g("dst") { return None; }
        if integer(&h.g("srcoff")) != Some(offset) { return None; }
        let want = decimal(&w.g(field)).map(|v| v as i128);
        if integer(&h.g("dstoff")) != want || want.is_none() { return None; }
    }
    let (a, b) = sig.span("type");
    Some(edit(&part.source, &[(a, b, cs("void *")), (part.end - 1, part.end - 1, [cs("    return "), sig.g("dst"), cs(";\n")].concat())]))
}

fn unsigned_nonzero(part: &View, name: &[char], w: &Hit) -> Option<Text> {
    let before = fullmatch(&bool_source(), part.body())?;
    let target_call = w.g("call");
    if before.g("call") != target_call || target_call == name { return None; }
    search(&format!(r"\bs32\s+{}\(\s*void\s*\)\s*$", esc(name)), slice(&part.clean, 0, part.opening))?;
    let value = before.g("value");
    let start = part.opening + 1;
    let (l, r) = before.span("mask");
    Some(edit(&part.source, &[(start + l, start + r, [cs("-((u32)"), value, cs(" > 0)")].concat())]))
}

fn void_callees(part: &View, name: &[char], header: &[char], w: &Hit, ops: &[Text]) -> Result<Option<Text>, ()> {
    let first = ops.first().ok_or(())?;
    if *first != cs("addiu $sp, $sp, -24") && *first != cs("addiu $sp, $sp, -32") { return Ok(None); }
    let ra = [cs("sw $ra, "), w.g("offset"), cs("($sp)")].concat();
    if !ops.contains(&ra) { return Ok(None); }
    let body = words_join(part.body());
    let marker = cs("return 0;");
    let Some(at) = body.windows(marker.len()).rposition(|x| x == &marker[..]) else { return Ok(None) };
    let (head, end) = (&body[..at], &body[at + marker.len()..]);
    if !end.is_empty() || head.is_empty() { return Ok(None); }
    if search(&format!(r"\bs32\s+{}\(\s*void\s*\)\s*$", esc(name)), slice(&part.clean, 0, part.opening)).is_none() { return Ok(None); }
    let sc = re(&statement_call());
    let calls: Vec<Text> = sc.find_all(head).iter().map(|m| group(head, m, sc.names["call"]).to_vec()).collect();
    let target: Vec<Text> = ops.iter().filter(|o| o.starts_with(&cs("jal "))).map(|o| o[4..].to_vec()).collect();
    if !(1..=3).contains(&calls.len()) || calls != target || calls.iter().any(|c| c == name) { return Ok(None); }
    let fw = re(&field_write());
    let rest = sub(&fw, &sub(&sc, head, &[]), &[]);
    if !strip(&rest).is_empty() || fw.search(head, 0).is_none() { return Ok(None); }
    if ops.len() < 5 { return Err(()); }
    if re(r"^(?:sb|sh) .*\(\$v[01]\)$").search(&ops[ops.len() - 5], 0).is_none() { return Ok(None); }
    let mut edits = vec![];
    let mut seen: Vec<&Text> = vec![];
    for callee in &calls {
        if seen.contains(&callee) { continue; }
        seen.push(callee);
        let c = esc(callee);
        let proto = re_m(&format!(r"^\s*(?:extern\s+)?(?P<type>M2C_UNK)\s+{c}\s*\([^(){{}}#]*\)\s*;"));
        let decls = finditer(&proto, &part.clean, 0, part.opening);
        let mut hay = blank(header);
        hay.extend_from_slice(&part.clean[part.end.min(part.clean.len())..]);
        if decls.is_empty() || re(&format!(r"\b{c}\b")).search(&hay, 0).is_some() { return Ok(None); }
        let d = &decls[0];
        let mut earlier = slice(&part.clean, 0, d[0].unwrap()).to_vec();
        earlier.extend_from_slice(slice(&part.clean, d[1].unwrap(), part.opening));
        if decls.len() != 1 || re(&format!(r"\b{c}\b")).search(&earlier, 0).is_some() { return Ok(None); }
        let (a, b) = span(d, proto.names["type"]);
        edits.push((a, b, cs("void")));
    }
    Ok(Some(edit(&part.source, &edits)))
}

fn io_write(part: &View, name: &[char], header: &[char], w: &Hit) -> Option<Text> {
    let local = cs("__repair_mmio_status");
    let body = fullmatch(&io_source(), part.body())?;
    let sig = search(&format!(r"\bs32\s+{}\(\s*s32\s+({IDENT})\s*\)\s*$", esc(name)), slice(&part.clean, 0, part.opening))?;
    let contains = |h: &[char]| h.windows(local.len()).any(|x| x == &local[..]);
    if sig.g_idx(1) != body.g("arg") || name != &w.g("name")[..] || body.g("out") != w.g("out") || contains(&part.source) || contains(header) { return None; }
    let status = integer(&body.g("read"))?;
    let out = body.g("out");
    let output = i128::from_str_radix(&s(&out[2..]), 16).ok()?;
    let mask = integer(&body.g("mask"))?;
    let (hi, lo, wm) = (decimal(&w.g("hi"))?, decimal(&w.g("lo"))?, decimal(&w.g("mask"))?);
    let range = |v: i128| (0xA0000000..0xC0000000).contains(&v);
    if !range(status) || !range(output) || status % 4 != 0 || output % 4 != 0 || status == output || mask <= 0 { return None; }
    if hi > 0xFFFF_FFFF || lo > 0xFFFF_FFFF || status != ((hi << 16) | lo) as i128 || wm as i128 != mask { return None; }
    let (read, m, arg) = (s(&body.g("read")), s(&body.g("mask")), s(&body.g("arg")));
    let l = s(&local);
    let fixed = format!("\n    s32 {l};\n\n    if (*(volatile s32 *){read} & {m}) {{\n        *(volatile s32 *)0x{output:08X} = {arg};\n        {l} = 0;\n    }} else {{\n        {l} = -1;\n    }}\n    return {l};\n");
    Some(edit(&part.source, &[(part.opening + 1, part.end - 1, cs(&fixed))]))
}

impl Hit {
    fn g_idx(&self, i: usize) -> Text { group(&self.text, &self.caps, i).to_vec() }
}

fn run(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if !(8..=22).contains(&rows.len()) || !rows.iter().any(|(m, _, _)| *m != cs(" ")) { return Some(vec![]); }
    let lefts: Vec<Text> = rows.iter().filter(|(_, l, _)| !l.is_empty()).map(|(_, l, _)| l.clone()).collect();
    let target = normalized_integer_lines(&lefts)?;
    let trace: Text = target.join(&'\n');
    let family;
    let witness;
    let which;
    if let (Some(h), true) = (fullmatch(COPY, &trace), rows_missing(rows, "move $v0, $a0")) {
        family = "measured_return_copy_destination"; witness = h; which = 0;
    } else if let (Some(h), true) = (fullmatch(&bool_mask(), &trace), rows_missing(rows, "sltu $v1, $zero, $v0")) {
        family = "measured_unsigned_nonzero_mask"; witness = h; which = 1;
    } else if let Some(h) = fullmatch(&io_target(), &trace).filter(|h| {
        let want = [cs("lui $at, %hi("), h.g("out"), cs(")")].concat();
        rows.iter().any(|(_, _, r)| r.starts_with(&want))
    }) {
        family = "measured_mmio_write_status"; witness = h; which = 2;
    } else if let Some(h) = search(RETURN_ZERO, &trace).filter(|_| rows.iter().any(|(_, l, r)| {
        (l.starts_with(&cs("lui $v0, %hi(")) || l.starts_with(&cs("lui $v1, %hi("))) && r.starts_with(&cs("lui $")) && partition_tail(l) == partition_tail(r) && l != r
    })) {
        family = "measured_void_wrapper_callees"; witness = h; which = 3;
    } else {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    part.end = end;
    let fixed = match which {
        0 => copy_destination(&part, name, header, &witness),
        1 => unsigned_nonzero(&part, name, &witness),
        2 => io_write(&part, name, header, &witness),
        _ => void_callees(&part, name, header, &witness, &target).ok()?,
    };
    Some(fixed.map(|f| vec![(family.to_string(), f)]).unwrap_or_default())
}

/// `variants(source, name, header, rows)`: `rows` are `(mark, left, right)` strings.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    run(source, name, header, rows)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_wrappers.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                None => Some("ni".into()),
            }
        }
        _ => None,
    }
}
