//! fixed_code_stack.py: a word array shared by the fixed Huffman table fills and builder calls. Public: `evidence(rows)`,
//! `applies(lines)`, `rewrite(part, name, loc, body, end, lines)`. `applies` and `rewrite` answer `Err(())` (handed back as
//! `ni`) when `normalized_integer_lines` hands over (a non-ASCII hex digit) or an offset literal exceeds 128 bits.
//! `rewrite` takes the `View` the caller made of the function (`integer_repair_support.view`) and `loc`, the local name -> type table.
use super::integer_repair_support::{integer, View, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{slice_from};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use std::collections::BTreeMap;

type Text = Vec<char>;

/// `BUILDER`.
pub const BUILDER: &str = "huft_build";

fn body_pattern() -> String {
    let mut p = String::new();
    p += &format!(r"if \(M2C_FIELD\(&(?P<state>{IDENT}), s32 \*, (?P<lit>{NUMBER})\) == 0\) {{ ");
    p += &format!(r"(?P<reverse>{IDENT}) = 0x8F; (?P<first>{IDENT}) = &sp25C; ");
    p += r"do { \*(?P=first) = 8; (?P=reverse) -= 1; (?P=first) -= 4; } while \((?P=reverse) >= 0\); ";
    p += &format!(r"(?P<counter>{IDENT}) = 0x90; (?P<second>{IDENT}) = &sp260; ");
    p += r"do { \*(?P=second) = 9; (?P=counter) \+= 1; (?P=second) \+= 4; } while \((?P=counter) < 0x100\); ";
    for (pointer, bound, length) in [("third", "0x118", 7), ("fourth", "0x120", 8)] {
        p += &format!(r"if \((?P=counter) < {bound}\) {{ ");
        p += &format!(r"(?P<{pointer}>{IDENT}) = &\(&sp20\[0\]\)\[(?P=counter)\]; ");
        p += &format!(r"do {{ \*(?P={pointer}) = {length}; (?P=counter) \+= 1; (?P={pointer}) \+= 4; }} ");
        p += &format!(r"while \((?P=counter) < {bound}\); }} ");
    }
    p += &format!(r"(?P<lit_slot>{IDENT}) = (?:\(char \*\))?&(?P=state) \+ (?P<lit_bits>{NUMBER}); ");
    p += r"M2C_FIELD\(&(?P=state), s32 \*, (?P=lit_bits)\) = 7; ";
    p += &format!(r"(?P<lit_result>{IDENT}) = {BUILDER}\(&sp20\[0\], 0x120, 0x101, &(?P<lit_len>{IDENT}), ");
    p += &format!(r"(?&)(?P<lit_extra>{IDENT}), (?P=lit_slot) - 8, (?P=lit_slot)\); (?P<status>{IDENT}) = (?P=lit_result); ");
    p += r"if \((?P=status) != 0\) { M2C_FIELD\((?P=lit_slot), s32 \*, -8\) = 0; return (?P=lit_result); } ";
    p += &format!(r"(?P<fifth>{IDENT}) = &sp20\[0\]; do {{ \*(?P=fifth) = 5; (?P=status) \+= 1; (?P=fifth) \+= 4; }} ");
    p += &format!(r"while \((?P=status) < 0x1E\); (?P<dist_slot>{IDENT}) = (?:\(char \*\))?&(?P=state) \+ (?P<dist_bits>{NUMBER}); ");
    p += r"M2C_FIELD\(&(?P=state), s32 \*, (?P=dist_bits)\) = 5; ";
    p += &format!(r"(?P<dist_result>{IDENT}) = {BUILDER}\(&sp20\[0\], 0x1E, 0, &(?P<dist_len>{IDENT}), ");
    p += &format!(r"(?&)(?P<dist_extra>{IDENT}), (?P=dist_slot) - 8, (?P=dist_slot)\); ");
    p += r"if \((?P=dist_result) >= 2\) { huft_free\(M2C_FIELD\(&(?P=state), s32 \*, (?P=lit)\)\); ";
    p += &format!(r"M2C_FIELD\(&(?P=state), s32 \*, (?P=lit)\) = 0; return (?P=dist_result); }} goto (?P<done>{IDENT}); }} ");
    p += &format!(r"(?P=done): return inflate_codes\(M2C_FIELD\(&(?P=state), s32 \*, (?P=lit)\), ");
    p += &format!(r"M2C_FIELD\(&(?P=state), s32 \*, (?P<dist>{NUMBER})\), M2C_FIELD\(&(?P=state), s32 \*, (?P=lit_bits)\), ");
    p += r"M2C_FIELD\(&(?P=state), s32 \*, (?P=dist_bits)\)\) != 0;";
    p
}

/// `evidence(rows)`: confirm the shared stack slot and both passes through the length table.
pub fn evidence(rows: &[Text]) -> bool {
    let strs: Vec<String> = rows.iter().map(|r| r.iter().collect()).collect();
    let calls: Vec<&str> = strs.iter().map(|s| s.as_str()).filter(|l| l.starts_with("jal ") || l.starts_with("jalr ")).collect();
    let required = [
        "addiu $sp, $sp, -1200", "sw $s0, 1184($sp)", "addiu $v0, $sp, 604", "addiu $v1, $sp, 608",
        "addiu $s0, $zero, 143", "addiu $s0, $zero, 144", "addiu $v0, $v0, -4", "addiu $v1, $v1, 4",
        "slti $v0, $s0, 256", "slti $v0, $s0, 280", "slti $v0, $s0, 288", "slti $v0, $s0, 30",
        "addiu $a1, $zero, 288", "addiu $a1, $zero, 30", "addiu $a2, $zero, 257",
    ];
    let n = |t: &str| strs.iter().filter(|s| s.as_str() == t).count();
    calls == ["jal huft_build", "jal huft_build", "jal huft_free", "jal inflate_codes"]
        && required.iter().all(|r| n(r) > 0)
        && n("addiu $a0, $sp, 32") == 2
        && n("addu $s0, $v0, $zero") == 2
}

/// `applies(lines)`; `Err(())`: `normalized_integer_lines` hands over.
pub fn applies(lines: &[Text]) -> Result<bool, ()> {
    Ok(evidence(&normalized_integer_lines(lines).ok_or(())?))
}

fn is_sub(hay: &[char], needle: &[char]) -> bool {
    super::pattern_repairs::find_text(hay, needle, 0).is_some()
}

/// `rewrite(part, name, loc, body, end, lines)`: `Ok(None)` is Python's `None`.
pub fn rewrite(part: &View, name: &[char], loc: &BTreeMap<Text, Text>, body: &[char], end: usize, lines: &[Text]) -> Result<Option<Text>, ()> {
    let pat = body_pattern();
    let probe = rx(&[&cs(&pat)], 0);
    let Some(m) = fullmatch(&[&cs(&pat)], 0, body) else { return Ok(None) };
    let g = |k: &str| -> Text {
        let i = probe.names[k];
        match (m.get(2 * i).copied().flatten(), m.get(2 * i + 1).copied().flatten()) {
            (Some(a), Some(b)) => body[a..b].to_vec(),
            _ => vec![],
        }
    };
    let nm: String = escape(name).iter().collect();
    if rx(&[&cs(&format!(r"\bs32\s+{nm}\(void\)\s*$"))], 0).search(&part.clean[..part.opening], 0).is_none() {
        return Ok(None);
    }
    let mut types: BTreeMap<Text, Text> = BTreeMap::new();
    for k in [cs("sp25C"), cs("sp260"), g("reverse"), g("counter"), g("status"), g("lit_result"), g("dist_result")] {
        types.insert(k, cs("s32"));
    }
    for k in ["first", "second", "third", "fourth", "fifth"] {
        types.insert(g(k), cs("s32*"));
    }
    for k in ["lit_slot", "dist_slot"] {
        types.insert(g(k), cs("void*"));
    }
    if types.len() != 14 || types != *loc {
        return Ok(None);
    }
    let state = g("state");
    let rows = normalized_integer_lines(lines).ok_or(())?;
    for key in ["lit", "dist", "lit_bits", "dist_bits"] {
        if rows.is_empty() {
            return Ok(None);
        }
        let v = integer(&g(key)).ok_or(())?;
        let mut want = cs("%lo(");
        want.extend_from_slice(&state);
        want.extend(cs(&format!(" + {v})")));
        if !rows.iter().any(|r| is_sub(r, &want)) {
            return Ok(None);
        }
    }
    if !evidence(&rows) {
        return Ok(None);
    }
    for key in ["lit_len", "lit_extra", "dist_len", "dist_extra"] {
        let mut want = cs("%lo(");
        want.extend(g(key));
        want.push(')');
        if !rows.iter().any(|r| is_sub(r, &want)) {
            return Ok(None);
        }
    }
    let (lit, dist, lit_bits, dist_bits) = (g("lit"), g("dist"), g("lit_bits"), g("dist_bits"));
    let base = integer(&lit).ok_or(())?;
    let mut diffs = vec![];
    for x in [&dist, &lit_bits, &dist_bits] {
        diffs.push(integer(x).ok_or(())? - base);
    }
    if diffs != [4, 8, 12] {
        return Ok(None);
    }
    let (i, lengths) = ("__m2c_copy_index", "__m2c_copy_lengths");
    let (left, right) = (g("lit_slot").iter().collect::<String>(), g("dist_slot").iter().collect::<String>());
    let s = |t: &[char]| -> String { t.iter().collect() };
    let mut fills = String::new();
    for (start, bound, width) in [(format!("{i} = 0"), 144, 8), (String::new(), 256, 9), (String::new(), 280, 7), (String::new(), 288, 8)] {
        fills += &format!("        for ({start}; {i} < {bound}; {i}++) {lengths}[{i}] = {width};\n");
    }
    let (state, lit, dist, lit_bits, dist_bits) = (s(&state), s(&lit), s(&dist), s(&lit_bits), s(&dist_bits));
    let (lit_len, lit_extra, dist_len, dist_extra, done) = (s(&g("lit_len")), s(&g("lit_extra")), s(&g("dist_len")), s(&g("dist_extra")), s(&g("done")));
    let tpl = format!(
        "
    s32 {lengths}[288];
    s32 {i};
    void *{left};
    void *{right};

    if (M2C_FIELD(&{state}, s32 *, {lit}) == 0) {{
{fills}        {left} = (char *)&{state} + {lit_bits};
        M2C_FIELD(&{state}, s32 *, {lit_bits}) = 7;
        {i} = {BUILDER}({lengths}, 0x120, 0x101, &{lit_len}, &{lit_extra}, {left} - 8, {left});
        if ({i} != 0) {{
            M2C_FIELD({left}, s32 *, -8) = 0;
            return {i};
        }}
        for (; {i} < 30; {i}++) {lengths}[{i}] = 5;
        {right} = (char *)&{state} + {dist_bits};
        M2C_FIELD(&{state}, s32 *, {dist_bits}) = 5;
        {i} = {BUILDER}({lengths}, 0x1E, 0, &{dist_len}, &{dist_extra}, {right} - 8, {right});
        if ({i} >= 2) {{
            huft_free(M2C_FIELD(&{state}, s32 *, {lit}));
            M2C_FIELD(&{state}, s32 *, {lit}) = 0;
            return {i};
        }}
        goto {done};
    }}
{done}:
    return inflate_codes(M2C_FIELD(&{state}, s32 *, {lit}), M2C_FIELD(&{state}, s32 *, {dist}),
                         M2C_FIELD(&{state}, s32 *, {lit_bits}), M2C_FIELD(&{state}, s32 *, {dist_bits})) != 0;
}}");
    let mut out = part.source[..(part.opening + 1).min(part.source.len())].to_vec();
    out.extend(cs(&tpl));
    out.extend_from_slice(slice_from(&part.source, end + 1));
    Ok(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fixed_code_stack.evidence" => {
            let rows: Vec<Text> = items(a[0]).iter().map(|x| text(x)).collect();
            Some(b(evidence(&rows)))
        }
        "fixed_code_stack.applies" => {
            let lines: Vec<Text> = items(a[0]).iter().map(|x| text(x)).collect();
            Some(applies(&lines).map_or("ni".into(), b))
        }
        "fixed_code_stack.rewrite" => {
            let source = text(a[0]);
            let nm = text(a[1]);
            let Some(part) = super::integer_repair_support::view(&source, &nm) else { return Some("none".into()) };
            let mut loc = BTreeMap::new();
            for pair in items(a[2]) {
                let kv = items(pair);
                loc.insert(text(kv[0]), text(kv[1]));
            }
            let end = int(a[4]);
            if end < 0 {
                return Some("ni".into());
            }
            let lines: Vec<Text> = items(a[5]).iter().map(|x| text(x)).collect();
            match rewrite(&part, &nm, &loc, &text(a[3]), end as usize, &lines) {
                Ok(v) => Some(opt(v, |t| s(&t))),
                Err(()) => Some("ni".into()),
            }
        }
        _ => None,
    }
}
