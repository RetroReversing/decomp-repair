//! stack_io_drafts.py: recover stack aggregates passed to IO routines in two measured MIPS drafts.
//! `request` and `inode` take the located function (`view(source, name)`, built by the dispatch) and `loc` as insertion-ordered pairs.
//! `request`'s `resolve` is `Option<&dyn Fn(&[char]) -> Option<i128>>` (None: the Python's falsy `resolve`). The outer `None`
//! of `request`/`inode` ("ni") is returned where Python raises (`int()` of a number that does not fit `i128`, a non-ASCII hexadecimal digit
//! in `normalized_integer_lines`, a negative `end`); the inner one is Python's `None`.
use super::inode_cache_drafts;
use super::integer_repair_support::{integer, View};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{py_int, re, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, join};
use super::{cs, escape, rx};
use std::collections::HashMap;

pub const INODE_READ: &str = "__osPfsRWInode";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

const REQUEST_COPY: [&str; 8] = [
    "lwl $v0, 0($sp)", "lwr $v0, 3($sp)", "lwl $v1, 4($sp)", "lwr $v1, 7($sp)",
    "swl $v0, 0($a3)", "swr $v0, 3($a3)", "swl $v1, 4($a3)", "swr $v1, 7($a3)",
];

type Text = Vec<char>;

fn request_pattern() -> Text {
    cs(r"(?P<dest>@I) = (?:\(char \*\))?&(?P<base>@I) \+ (?P<offset>@N); (?P<index>@I) = 0; M2C_FIELD\(&(?P=base), s32 \*, (?P<status>@N)\) = 1; sp1 = (?P<b1>@N); M2C_FIELD\(&(?P=base), s8 \*, (?P<command>@N)\) = (?P<arg>@I); sp0 = (?P<b0>@N); sp2 = (?P<b2>@N); sp3 = (?P=arg); sp4 = (?P<b4>@N); sp5 = (?P<b5>@N); sp6 = (?P<b6>@N); sp7 = (?P<b7>@N); if \(\(s32\) M2C_FIELD\(&(?P<count>@I), u8 \*, (?P<count_offset>@N)\) > 0\) { do { M2C_FIELD\((?P=dest), s8 \*, 0\) = M2C_UNALIGNED32\(sp0\); M2C_FIELD\((?P=dest), M2C_UNK \*, 4\) = M2C_UNALIGNED32\(sp4\); (?P=index) \+= 1; (?P=dest) \+= 8; } while \((?P=index) < \(s32\) M2C_FIELD\(&(?P=count), u8 \*, (?P=count_offset)\)\); } \*(?P=dest) = (?P<end>@N);"
        .replace("@I", IDENT).replace("@N", NUMBER).as_str())
}

fn inode_pattern() -> Text {
    cs(r"(?P<total>@I) = 0; if \(!\(M2C_FIELD\((?P<arg>@I), s32 \*, 0\) & 1\)\) { return 5; } (?P<status>@I) = 2; if \(__osCheckId\((?P=arg)\) != 2\) { (?P<bank>@I) = 0; if \(\(u8\) M2C_FIELD\((?P=arg), u8 \*, 0x64\) > 0U\) { (?P<loop>@I): (?P<wanted>@I) = (?P=bank) & 0xFF; (?P=status) = __osPfsRWInode\((?P=arg), \(u16 \(\*\)\[\]\) &sp10\[0\], 0, (?P=wanted)\); if \((?P=status) == 0\) { (?P<first>@I) = 1; if \((?P=wanted) == 0\) { (?P=first) = M2C_FIELD\((?P=arg), s32 \*, 0x60\); } (?P<index>@I) = (?P=first); if \((?P=index) < 0x80\) { (?P<cursor>@I) = &\(&sp10\[0\]\)\[(?P=index)\]; do { (?P=index) \+= 1; (?P=total) \+= \*(?P=cursor) == 3; (?P=cursor) \+= 2; } while \((?P=index) < 0x80\); } (?P=bank) \+= 1; if \(\(u32\) \((?P=bank) & 0xFF\) >= \(u8\) M2C_FIELD\((?P=arg), u8 \*, 0x64\)\) { goto (?P<done>@I); } goto (?P=loop); } } else { (?P=done): \*(?P<result>@I) = (?P=total) << 8; (?P=status) = 0; } } return (?P=status);"
        .replace("@I", IDENT).as_str())
}

fn t(s: &str) -> Text { cs(s) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn starts(l: &[char], p: &str) -> bool { l.starts_with(&cs(p)) }
fn has(rows: &[Text], p: &str) -> bool { let p = cs(p); rows.iter().any(|r| *r == p) }

/// `request_evidence(lines)`; `None` when `normalized_integer_lines` hands over (ni).
pub fn request_evidence(lines: &[Text]) -> Option<bool> {
    let rows = normalized_integer_lines(lines)?;
    Some(request_evidence_rows(&rows))
}

fn request_evidence_rows(rows: &[Text]) -> bool {
    let copy = REQUEST_COPY.join("\n");
    let text = rows.iter().map(|r| st(r)).collect::<Vec<_>>().join("\n");
    text.contains(&copy) && has(rows, "addiu $sp, $sp, -16")
        && has(rows, "addiu $a3, $a3, 8") && has(rows, "slt $v0, $a2, $v0")
        && has(rows, "addiu $a2, $a2, 1") && rows.iter().filter(|l| starts(l, "lbu ")).count() == 2
        && !rows.iter().any(|l| starts(l, "jal ") || starts(l, "jalr "))
}

fn dict_eq(loc: &[(Text, Text)], expected: &[(Text, Text)]) -> bool {
    // `expected` was built with dict semantics (later duplicates overwrite); `loc` comes from a dict
    let mut e: Vec<(Text, Text)> = vec![];
    for (k, v) in expected {
        match e.iter_mut().find(|x| x.0 == *k) { Some(x) => x.1 = v.clone(), None => e.push((k.clone(), v.clone())) }
    }
    loc.len() == e.len() && loc.iter().all(|(k, v)| e.iter().any(|(k2, v2)| k == k2 && v == v2))
}

#[derive(Clone, PartialEq)]
enum V { Arg, Int(i128), Missing }

/// `request(part, name, context, loc, body, end, lines, resolve)`.
pub fn request(part: &View, name: &[char], context: &[char], loc: &[(Text, Text)], body: &[char], end: isize, lines: &[Text],
               resolve: Option<&dyn Fn(&[char]) -> Option<i128>>) -> Option<Option<Text>> {
    let pattern = request_pattern();
    let names = rx(&[&pattern], 0).names.clone();
    let Some(m) = fullmatch(&[&pattern], 0, body) else { return Some(None) };
    let Some(resolve) = resolve else { return Some(None) };
    if !request_evidence(lines)? { return Some(None); }
    let g = |k: &str| -> Text { grp(body, &m, names[k]).unwrap().to_vec() };
    let mut expected: Vec<(Text, Text)> = (0..8).map(|i| (t(&format!("sp{i}")), t("s8"))).collect();
    expected.push((g("dest"), t("s8*")));
    expected.push((g("index"), t("s32")));
    if !dict_eq(loc, &expected) { return Some(None); }
    let (arg, base, count) = (g("arg"), g("base"), g("count"));
    let mut set: Vec<Text> = vec![];
    for x in [&arg, &base, &count, &g("dest"), &g("index")] { if !set.contains(x) { set.push(x.clone()); } }
    if set.len() != 5 { return Some(None); }
    let ename = st(&escape(name));
    let prefix_clean = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(&format!(r"\bvoid\s+{ename}\(s8 {}\)\s*$", st(&arg))).search(prefix_clean, 0) else { return Some(None) };
    let mut prefix: Text = part.source[..sig[0].unwrap()].to_vec();
    for symbol in [&base, &count] {
        let sy = st(symbol);
        let Some(d) = re(&format!(r"\bextern M2C_UNK {sy};")).search(&prefix, 0) else { return Some(None) };
        if re(&format!(r"\bvolatile\b[^;{{}}\n]*\b{sy}\b")).search(context, 0).is_some() { return Some(None); }
        prefix = join(&[&prefix[..d[0].unwrap()], &prefix[d[1].unwrap()..]]);
    }
    let rows = normalized_integer_lines(lines)?;
    let mut alias_of: Vec<(&str, String)> = vec![];
    let fields: [(&str, &Text, &str, Option<&str>, &str); 4] = [
        ("offset", &base, "addiu", Some("$a3, $a3"), "unsigned char"),
        ("status", &base, "sw", Some("$v0"), "int"),
        ("command", &base, "sb", Some("$a0"), "unsigned char"),
        ("count_offset", &count, "lbu", None, "unsigned char"),
    ];
    for (field, symbol, op, reg, ctype) in fields {
        let offset = integer(&g(field))?;
        let Some(address) = resolve(symbol) else { return Some(None) };
        let sum = address + offset;
        if !(0..=0xffffffff).contains(&sum) { return Some(None); }
        let reloc = format!("%lo({} + {})", st(symbol), offset);
        if field == "count_offset" {
            let mut hits: Vec<&Text> = vec![];
            for l in &rows { if starts(l, "lbu ") && !hits.contains(&l) { hits.push(l); } }
            let want: Vec<Text> = ["$a1", "$v0"].iter().map(|r| t(&format!("lbu {r}, {reloc}({r})"))).collect();
            if !(hits.len() == want.len() && hits.iter().all(|h| want.contains(h))) { return Some(None); }
        } else {
            let tail = if field == "offset" { "" } else { "($at)" };
            if !has(&rows, &format!("{op} {}, {reloc}{tail}", reg.unwrap())) { return Some(None); }
        }
        let alias = format!("D_{sum:08X}");
        let both = join(&[&part.clean, context]);
        if alias_of.iter().any(|(_, a)| *a == alias) || re(&format!(r"\b{alias}\b")).search(&both, 0).is_some() { return Some(None); }
        prefix.extend(t(&format!("extern {ctype} {alias};\n")));
        alias_of.push((field, alias));
    }
    let al = |k: &str| alias_of.iter().find(|(f, _)| *f == k).unwrap().1.clone();
    // Track byte stores through constant registers, including the branch delay slot.
    let mut values: Vec<(Text, V)> = vec![(t("$a0"), V::Arg)];
    let mut stores: Vec<(i64, V)> = vec![];
    let addiu = rx(&[&cs(r"(?:addiu (\$\w+), \$zero, (\d+))")], 0);
    let sb = rx(&[&cs(r"(?:sb (\$\w+), ([0-7])\(\$sp\))")], 0);
    for line in &rows {
        if REQUEST_COPY.iter().any(|c| *line == t(c)) { break; }
        if let Some(h) = fullmatch(&[&cs(r"addiu (\$\w+), \$zero, (\d+)")], 0, line) {
            let _ = &addiu;
            let reg = grp(line, &h, 1).unwrap().to_vec();
            let n = py_int(grp(line, &h, 2).unwrap(), 10)?;
            match values.iter_mut().find(|(k, _)| *k == reg) { Some(e) => e.1 = V::Int(n), None => values.push((reg, V::Int(n))) }
        }
        if let Some(h) = fullmatch(&[&cs(r"sb (\$\w+), ([0-7])\(\$sp\)")], 0, line) {
            let _ = &sb;
            let reg = grp(line, &h, 1).unwrap().to_vec();
            let off = py_int(grp(line, &h, 2).unwrap(), 10)? as i64;
            if stores.iter().any(|(k, _)| *k == off) { return Some(None); }
            let v = values.iter().find(|(k, _)| *k == reg).map_or(V::Missing, |(_, v)| v.clone());
            stores.push((off, v));
        }
    }
    let mut exp: Vec<(i64, V)> = vec![];
    for i in 0..8i64 {
        exp.push((i, if i == 3 { V::Arg } else { V::Int(integer(&g(&format!("b{i}")))?) }));
    }
    let stop = integer(&g("end"))?;
    let same = stores.len() == exp.len() && stores.iter().all(|(k, v)| exp.iter().any(|(k2, v2)| k == k2 && v == v2));
    if !same || exp.iter().any(|(_, v)| matches!(v, V::Int(n) if !(0..=255).contains(n))) { return Some(None); }
    let joined = rows.iter().map(|r| st(r)).collect::<Vec<_>>().join("\n");
    if !joined.contains(&format!("addiu $v0, $zero, {stop}\nsb $v0, 0($a3)")) { return Some(None); }
    let argname = st(&arg);
    let initial: String = exp.iter().map(|(i, v)| format!("    __m2c_copy_packet.bytes[{i}] = {};\n", match v { V::Int(n) => n.to_string(), _ => argname.clone() })).collect();
    let nm = st(name);
    let out = format!("typedef struct {{ unsigned char bytes[8]; }} __m2c_copy_packet_t;
void {nm}(unsigned char {argname}) {{
    unsigned char *__m2c_copy_cursor = &{};
    __m2c_copy_packet_t __m2c_copy_packet;
    int __m2c_copy_index;
    {} = {argname};
    {} = 1;
{initial}    for (__m2c_copy_index = 0; __m2c_copy_index < {}; __m2c_copy_index++) {{
        *(__m2c_copy_packet_t *)__m2c_copy_cursor = __m2c_copy_packet;
        __m2c_copy_cursor += sizeof(__m2c_copy_packet_t);
    }}
    *__m2c_copy_cursor = {stop};
}}", al("offset"), al("command"), al("status"), al("count_offset"));
    if end + 1 < 0 { return None; }
    let lead = &prefix[prefix.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(prefix.len())..];
    Some(Some(join(&[lead, &t(&out), slice_from(&part.source, (end + 1) as usize)])))
}

/// `inode_evidence(lines)`; `None`: ni.
pub fn inode_evidence(lines: &[Text]) -> Option<bool> {
    let rows = normalized_integer_lines(lines)?;
    Some(scan_evidence(&rows) || inode_cache_drafts::evidence(&rows))
}

fn scan_evidence(rows: &[Text]) -> bool {
    let calls: Vec<&Text> = rows.iter().filter(|l| starts(l, "jal ") || starts(l, "jalr ")).collect();
    let required = [
        "addiu $sp, $sp, -304", "sw $s0, 272($sp)", "addiu $s4, $sp, 16", "addiu $a1, $sp, 16", "addu $a2, $zero, $zero", "andi $s0, $s1, 255",
        "lw $v0, 0($s2)", "lbu $v0, 100($s2)", "lw $v0, 96($s2)", "lhu $v0, 0($v1)", "xori $v0, $v0, 3", "addiu $v1, $v1, 2",
        "sll $v0, $s3, 8", "sw $v0, 0($s5)",
    ];
    calls.len() == 2 && *calls[0] == t("jal __osCheckId") && *calls[1] == t(&format!("jal {INODE_READ}"))
        && required.iter().all(|r| has(rows, r)) && rows.iter().filter(|r| ***r == *t("slti $v0, $a0, 128")).count() == 2
}

/// `inode(part, name, context, loc, body, end, lines)`.
pub fn inode(part: &View, name: &[char], context: &[char], loc: &[(Text, Text)], body: &[char], end: isize, lines: &[Text]) -> Option<Option<Text>> {
    let rows = normalized_integer_lines(lines)?;
    if let Some(fixed) = inode_cache_drafts::rewrite(part, name, context, loc, body, end, &rows) { return Some(Some(fixed)); }
    let pattern = inode_pattern();
    let names: HashMap<String, usize> = rx(&[&pattern], 0).names.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    let Some(m) = fullmatch(&[&pattern], 0, body) else { return Some(None) };
    if !scan_evidence(&rows) { return Some(None); }
    let g = |k: &str| -> Text { grp(body, &m, names[k]).unwrap().to_vec() };
    let integers: Vec<Text> = ["total", "status", "bank", "wanted", "first", "index"].iter().map(|k| g(k)).collect();
    let (arg, result, cursor) = (g("arg"), g("result"), g("cursor"));
    let mut set: Vec<Text> = vec![];
    for x in integers.iter().chain([&arg, &result, &cursor]) { if !set.contains(x) { set.push(x.clone()); } }
    if set.len() != 9 { return Some(None); }
    let mut expected: Vec<(Text, Text)> = integers.iter().map(|k| (k.clone(), t("s32"))).collect();
    expected.push((cursor.clone(), t("u16*")));
    if !dict_eq(loc, &expected) { return Some(None); }
    let ename = st(&escape(name));
    let prefix_clean = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(&format!(r"\bs32\s+{ename}\(void \*{}, s32 \*{}\)\s*$", st(&arg), st(&result))).search(prefix_clean, 0) else { return Some(None) };
    if re(&format!(r"\b{INODE_READ}\b")).search(context, 0).is_some() { return Some(None); }
    let Some(decl) = re(&format!(r"\bs32 {INODE_READ}\(void \*, u16 \(\*\)\[\], M2C_UNK, s32\);")).search(slice(&part.clean, 0, sig[0].unwrap()), 0) else { return Some(None) };
    if re(&format!(r"\b{INODE_READ}\b")).find_all(&part.clean).len() != 2 { return Some(None); }
    let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
    let decl_text = st(&part.clean[ds..de]).replace("u16 (*)[]", "u16 *");
    let (a, r) = (st(&arg), st(&result));
    let out = format!("
    u16 __m2c_copy_words[128];
    u32 __m2c_copy_bank;
    s32 __m2c_copy_index;
    s32 __m2c_copy_first;
    u32 __m2c_copy_wanted;
    u32 __m2c_copy_free = 0;
    s32 __m2c_copy_status;
    if (!(M2C_FIELD({a}, u32 *, 0) & 1)) return 5;
    if (__osCheckId({a}) == 2) return 2;
    __m2c_copy_bank = 0;
    if (__m2c_copy_free < M2C_FIELD({a}, u8 *, 0x64)) {{
        do {{
            __m2c_copy_wanted = __m2c_copy_bank & 0xff;
            __m2c_copy_status = __osPfsRWInode({a}, __m2c_copy_words, 0, __m2c_copy_wanted);
            if (__m2c_copy_status != 0) return __m2c_copy_status;
            __m2c_copy_first = __m2c_copy_wanted ? 1 : M2C_FIELD({a}, s32 *, 0x60);
            for (__m2c_copy_index = __m2c_copy_first; __m2c_copy_index < 128; __m2c_copy_index++) {{
                __m2c_copy_free += __m2c_copy_words[__m2c_copy_index] == 3;
            }}
            __m2c_copy_bank++;
        }} while ((__m2c_copy_bank & 0xff) < M2C_FIELD({a}, u8 *, 0x64));
    }}
    *{r} = __m2c_copy_free << 8;
    return 0;
}}");
    if end + 1 < 0 { return None; }
    Some(Some(join(&[&part.source[..ds], &t(&decl_text), slice(&part.source, de, part.opening + 1), &t(&out), slice_from(&part.source, (end + 1) as usize)])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let lines = |x: &str| -> Vec<Text> { items(x).iter().map(|r| text(r)).collect() };
    let locs = |x: &str| -> Vec<(Text, Text)> { items(x).iter().map(|p| { let kv = items(p); (text(kv[0]), text(kv[1])) }).collect() };
    match name {
        "stack_io_drafts.request_evidence" => Some(request_evidence(&lines(a[0])).map_or("ni".into(), b)),
        "stack_io_drafts.inode_evidence" => Some(inode_evidence(&lines(a[0])).map_or("ni".into(), b)),
        "stack_io_drafts.request" | "stack_io_drafts.inode" => {
            // a[0] source, a[1] name, a[2] context, a[3] loc pairs, a[4] body, a[5] end, a[6] lines, (request) a[7] symbol table pairs or none
            let (source, nm) = (text(a[0]), text(a[1]));
            let Some(part) = super::integer_repair_support::view(&source, &nm) else { return Some("none".into()) };
            let (context, loc, body, end, ls) = (text(a[2]), locs(a[3]), text(a[4]), int(a[5]), lines(a[6]));
            let r = if name.ends_with("inode") {
                inode(&part, &nm, &context, &loc, &body, end, &ls)
            } else if a[7] == "none" {
                request(&part, &nm, &context, &loc, &body, end, &ls, None)
            } else {
                let table: Vec<(Text, i128)> = items(a[7]).iter().map(|p| { let kv = items(p); (text(kv[0]), kv[1].parse().unwrap()) }).collect();
                let f = move |sym: &[char]| table.iter().find(|(k, _)| k == sym).map(|(_, v)| *v);
                request(&part, &nm, &context, &loc, &body, end, &ls, Some(&f))
            };
            Some(r.map_or("ni".into(), |x| opt(x, |t| s(&t))))
        }
        _ => None,
    }
}
