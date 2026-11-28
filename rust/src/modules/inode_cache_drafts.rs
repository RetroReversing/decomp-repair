//! inode_cache_drafts.py: recover the typed inode page and byte map from a MIPS cache initializer.
//! `rewrite` takes the located function (`view(source, name)`, built by the dispatch); `None` when it is absent, as the Python
//! caller's `part` would be.
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};

const READ: &str = "__osPfsRWInode";

fn body_pattern() -> Vec<char> {
    let p = [
        r"(?P<clear>@I) = 0xFF; (?P<dest>@I) = (?P<cache>@I) \+ 0xFF; ",
        r"do { M2C_FIELD\((?P=dest), s8 \*, 0x101\) = 0; (?P=clear) -= 1; (?P=dest) -= 1; } ",
        r"while \((?P=clear) >= 0\); M2C_FIELD\((?P=cache), s8 \*, 0x100\) = 0xFF; ",
        r"(?P<counter>@I) = 0; if \(M2C_FIELD\((?P<fs>@I), u8 \*, 0x64\) != 0\) { ",
        r"(?P<bank>@I) = 0 & 0xFF; (?P<loop>@I): (?P<first>@I) = 1; ",
        r"if \((?P=bank) == 0\) { (?P=first) = M2C_FIELD\((?P=fs), s32 \*, 0x60\); } ",
        r"(?P<status>@I) = @R\((?P=fs), \(u16 \(\*\)\[\]\) &sp10\[0\], 0, (?P=bank)\); ",
        r"(?P<result>@I) = (?P=status); if \(!\(\((?P=status) != 0\) & \((?P=status) != 3\)\)\) { ",
        r"(?P<index>@I) = (?P=first); if \((?P=index) < 0x80\) { ",
        r"(?P<page>@I) = &\(&sp10\[0\]\)\[(?P=index)\]; do { (?P<entry>@I) = \*(?P=page); ",
        r"(?P<word>@I) = (?P=entry) & 0xFFFF; (?P=index) \+= 1; ",
        r"if \((?P=word) >= M2C_FIELD\((?P=fs), s32 \*, 0x60\)\) { (?P<high>@I) = \(u32\) (?P=word) >> 8; ",
        r"if \((?P=high) != (?P=bank)\) { (?P<slot>@I) = (?P=cache) \+ ",
        r"\(\(\(u32\) \((?P=entry) & 0xFF\) >> 2\) \+ \(\((?P=high) & 7\) << 5\)\); ",
        r"M2C_FIELD\((?P=slot), u8 \*, 0x101\) = \(u8\) \(M2C_FIELD\((?P=slot), u8 \*, 0x101\) \| \(1 << \((?P=bank) & 7\)\)\); ",
        r"} } (?P=page) \+= 2; } while \((?P=index) < 0x80\); } ",
        r"(?P=counter) \+= 1; (?P=bank) = (?P=counter) & 0xFF; ",
        r"if \(\(u32\) \((?P=counter) & 0xFF\) >= \(u8\) M2C_FIELD\((?P=fs), u8 \*, 0x64\)\) { goto (?P<done>@I); } ",
        r"goto (?P=loop); } } else { (?P=done): (?P=result) = 0; } return (?P=result);",
    ];
    p.concat().replace("@I", IDENT).replace("@R", READ).chars().collect()
}

/// `evidence(rows)`: the stack page, paired byte-map accesses and first-bank check.
pub fn evidence(rows: &[Vec<char>]) -> bool {
    let calls: Vec<&Vec<char>> = rows.iter().filter(|l| l.starts_with(&cs("jal ")) || l.starts_with(&cs("jalr "))).collect();
    let required = [
        "addiu $sp, $sp, -304", "sw $s0, 272($sp)", "addiu $s5, $sp, 16", "addiu $a1, $sp, 16", "andi $s0, $s3, 255", "lw $s1, 96($s2)",
        "lbu $v0, 100($s2)", "sb $zero, 257($v0)", "sb $v0, 256($s4)", "lhu $a0, 0($a2)", "sllv $t0, $s6, $v0", "lbu $v1, 257($v0)",
        "sb $v1, 257($v0)", "addiu $a2, $a2, 2", "srl $v1, $v1, 8", "srl $v0, $v0, 2", "sll $v1, $v1, 5",
    ];
    calls.len() == 1
        && *calls[0] == cs(&format!("jal {READ}"))
        && required.iter().all(|r| rows.contains(&cs(r)))
        && rows.iter().filter(|r| **r == cs("slti $v0, $a1, 128")).count() == 2
}

fn text(v: &[char]) -> String {
    v.iter().collect()
}

/// `rewrite(part, name, context, loc, body, end, rows)`: `loc` is the location-to-type map (insertion order).
pub fn rewrite(part: &View, name: &[char], context: &[char], loc: &[(Vec<char>, Vec<char>)], body: &[char], end: isize, rows: &[Vec<char>]) -> Option<Vec<char>> {
    let pattern = body_pattern();
    let regex = crate::pyre::Regex::new(&pattern, 0).ok()?;
    let m = fullmatch(&[&pattern], 0, body);
    let _ = regex;
    let m = m?;
    let read_word = re(&format!(r"\b{READ}\b"));
    let mut both = part.clean.clone();
    both.extend_from_slice(context);
    if !evidence(rows)
        || read_word.search(context, 0).is_some()
        || re_m(r"^\s*#\s*define\s+(bank|page|map|unused)\b").search(&both, 0).is_some()
    {
        return None;
    }
    let names = regex_names();
    let g = |key: &str| grp(body, &m, names[key]).unwrap().to_vec();
    let (fs, cache) = (g("fs"), g("cache"));
    let mut types: Vec<(Vec<char>, &str)> = vec![];
    let mut put = |k: Vec<char>, t: &'static str| {
        if let Some(e) = types.iter_mut().find(|e| e.0 == k) {
            e.1 = t;
        } else {
            types.push((k, t));
        }
    };
    for key in ["clear", "counter", "bank", "first", "status", "result", "index", "word"] {
        put(g(key), "s32");
    }
    put(g("dest"), "void*");
    put(g("page"), "u16*");
    put(g("entry"), "u16");
    put(g("high"), "u32");
    put(g("slot"), "void*");
    let same = loc.len() == types.len() && loc.iter().all(|(k, v)| types.iter().any(|(k2, v2)| k == k2 && text(v) == *v2));
    // Python: `loc != types` compares dicts; the last duplicate key of `loc` wins there, and dispatch builds `loc` the same way.
    if types.len() != 13 || types.iter().any(|(k, _)| *k == fs || *k == cache) || fs == cache || !same {
        return None;
    }
    let prefix = slice(&part.clean, 0, part.opening);
    let esc = |t: &[char]| escape(t).iter().collect::<String>();
    let signature = re(&format!(r"\bs32\s+{}\(void \*{}, void \*{}\)\s*$", esc(name), esc(&fs), esc(&cache))).search(prefix, 0)?;
    let sig_start = signature[0].unwrap();
    let decl = re(&format!(r"\bs32 {READ}\(void \*, u16 \(\*\)\[\], M2C_UNK, s32\);")).search(slice(&part.clean, 0, sig_start), 0)?;
    if re(&format!(r"\b{READ}\b")).find_all(&part.clean).len() != 2 {
        return None;
    }
    let (fs, cache, name_s) = (text(&fs), text(&cache), text(name));
    let middle = format!(
        r#"int {name_s}(void *{fs}, __m2c_copy_cache_t *{cache}) {{
    __m2c_copy_entry_t __m2c_copy_page[128];
    unsigned char __m2c_copy_bank;
    __m2c_copy_entry_t __m2c_copy_entry;
    int __m2c_copy_index;
    int __m2c_copy_offset;
    int __m2c_copy_slot;
    int __m2c_copy_status;
    for (__m2c_copy_index = 0; __m2c_copy_index < 256; __m2c_copy_index++) {{
        {cache}->map[__m2c_copy_index] = 0;
    }}
    {cache}->bank = 255;
    for (__m2c_copy_bank = 0; __m2c_copy_bank < *((unsigned char *){fs} + 100); __m2c_copy_bank++) {{
        __m2c_copy_offset = __m2c_copy_bank > 0 ? 1 : *(int *)((unsigned char *){fs} + 96);
        __m2c_copy_status = {READ}({fs}, __m2c_copy_page, 0, __m2c_copy_bank);
        if (__m2c_copy_status != 0 && __m2c_copy_status != 3) return __m2c_copy_status;
        for (__m2c_copy_index = __m2c_copy_offset; __m2c_copy_index < 128; __m2c_copy_index++) {{
            __m2c_copy_entry = __m2c_copy_page[__m2c_copy_index];
            if (__m2c_copy_entry.word >= *(int *)((unsigned char *){fs} + 96)
                    && __m2c_copy_entry.bytes.bank != __m2c_copy_bank) {{
                __m2c_copy_slot = (__m2c_copy_entry.bytes.page >> 2) + ((__m2c_copy_entry.bytes.bank % 8) * 32);
                {cache}->map[__m2c_copy_slot] |= 1 << (__m2c_copy_bank % 8);
            }}
        }}
    }}
    return 0;
}}"#
    );
    let head = format!(
        r#"typedef struct {{
    unsigned short unused[128];
    unsigned char bank;
    unsigned char map[256];
}} __m2c_copy_cache_t;
typedef union {{
    unsigned short word;
    struct {{ unsigned char bank, page; }} bytes;
}} __m2c_copy_entry_t;
int {READ}(void *, __m2c_copy_entry_t *, unsigned char, unsigned char);
"#
    );
    let src = &part.source;
    let mut out = slice(src, 0, decl[0].unwrap()).to_vec();
    out.extend(head.chars());
    out.extend_from_slice(slice(src, decl[1].unwrap(), sig_start));
    out.extend(middle.chars());
    out.extend_from_slice(if end < -1 { &src[..0] } else { slice_from(src, (end + 1) as usize) });
    Some(out)
}

fn regex_names() -> std::collections::HashMap<String, usize> {
    let r = crate::pyre::Regex::new(&body_pattern(), 0).unwrap();
    r.names.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inode_cache_drafts.evidence" => {
            let rows: Vec<Vec<char>> = items(a[0]).iter().map(|r| text_of(r)).collect();
            Some(b(evidence(&rows)))
        }
        "inode_cache_drafts.rewrite" => {
            // a[0] source, a[1] name, a[2] context, a[3] loc pairs, a[4] body, a[5] end, a[6] rows
            let source = super::fmt::text(a[0]);
            let nm = super::fmt::text(a[1]);
            let Some(part) = view(&source, &nm) else { return Some("none".into()) };
            let loc: Vec<(Vec<char>, Vec<char>)> = items(a[3])
                .iter()
                .map(|p| {
                    let kv = items(p);
                    (super::fmt::text(kv[0]), super::fmt::text(kv[1]))
                })
                .collect();
            let rows: Vec<Vec<char>> = items(a[6]).iter().map(|r| text_of(r)).collect();
            let r = rewrite(&part, &nm, &super::fmt::text(a[2]), &loc, &super::fmt::text(a[4]), int(a[5]), &rows);
            Some(opt(r, |t| s(&t)))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}
