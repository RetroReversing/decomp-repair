//! ido_packed_stack_word.py: restore IDO's byte-wise bitfield updates to one stack word.
//!
//! `None` / `ni` (keep the Python): `abi_register_names` or `normalized_integer_lines` hand over, a matched number does not fit
//! an `i128`, or Python would raise (`prefix.index`, `row.split()[0]`).
use super::escape;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, span};
use super::shared_default_drafts::instructions;
use super::wave6m_util::*;

struct Tail {
    start: usize,
    call: Text,
    addr: i128,
    slot: i128,
    clear: i128,
    frame: i128,
}

fn count_lines(rows: &[Text], row: &[char]) -> usize {
    rows.iter().filter(|r| r.as_slice() == row).count()
}

/// `_target(asm)`: `Ok(None)` is Python's `None`; `Err(())` keeps the Python.
fn target(asm: &[char]) -> Result<Option<(Tail, usize)>, ()> {
    let has = |n: &str| super::pattern_repairs::contains(asm, n);
    if asm.is_empty() || !has("sb") || !has("sra") || !has("jal") {
        return Ok(None);
    }
    let rows = normalized_integer_lines(&instructions(asm)?.0).ok_or(())?;
    if rows.len() != 33 && rows.len() != 37 {
        return Ok(None);
    }
    let text = join_lines(&rows);
    let tail_re = re(&format!(
        r"lui \$a0, \((\d+) >> 16\)\nori \$a0, \$a0, \(\1 & 65535\)\njal ({IDENT})\nlw \$a1, (\d+)\(\$sp\)\nlui \$a0, \((\d+) >> 16\)\njal \2\nor \$a1, \$zero, \$zero\nlw \$ra, \d+\(\$sp\)\naddiu \$sp, \$sp, (\d+)\njr \$ra\nnop$"
    ));
    let Some(m) = tail_re.search(&text, 0) else { return Ok(None) };
    let num = |k: usize| py_int(group(&text, &m, k), 10).ok_or(());
    let (addr, slot, clear, frame) = (num(1)?, num(3)?, num(4)?, num(5)?);
    let call = group(&text, &m, 2).to_vec();
    let start = span(&m, 0).0;
    if slot % 4 != 0 || !(16 <= slot && slot <= frame - 4) || !(0 <= clear && clear <= 0xFFFF0000) || clear % 65536 != 0 {
        return Ok(None);
    }
    let init = chars(&format!("sw $zero, {slot}($sp)"));
    if rows[0] != chars(&format!("addiu $sp, $sp, -{frame}")) || count_lines(&rows, &init) != 1 {
        return Ok(None);
    }
    let fields: usize = if rows.len() == 37 { 3 } else { 2 };
    let nl = text[..start].iter().filter(|&&c| c == '\n').count();
    // `rows[1:nl]`
    let prefix: Vec<Text> = if nl > 1 { rows[1..nl.min(rows.len())].to_vec() } else { vec![] };
    for row in &prefix {
        let first = row.split(|&c| crate::scan::py_isspace(c)).find(|w| !w.is_empty()).ok_or(())?;
        let ok = ["sw", "lw", "lb", "sb", "sll", "sra", "andi", "or", "ori"].iter().any(|o| first == chars(o).as_slice());
        if !ok {
            return Ok(None);
        }
    }
    let mut access: Vec<(Text, i128)> = vec![];
    for h in finditer(&re_m(r"^(lb|sb) \$\w+, (\d+)\(\$sp\)$"), &text, 0, text.len()) {
        access.push((group(&text, &h, 1).to_vec(), py_int(group(&text, &h, 2), 10).ok_or(())?));
    }
    access.sort();
    let mut expected: Vec<(Text, i128)> = vec![];
    for op in ["lb", "sb"] {
        for i in 0..fields as i128 {
            expected.push((chars(op), slot + i));
        }
    }
    if access != expected {
        return Ok(None);
    }
    let init_index = prefix.iter().position(|r| *r == init).ok_or(())?;
    for (index, row) in prefix.iter().enumerate() {
        if (row.starts_with(&chars("lb ")) || row.starts_with(&chars("sb "))) && init_index >= index {
            return Ok(None);
        }
    }
    let mut masks: Vec<i128> = vec![252, 65283, 31, 65504];
    if fields == 3 {
        masks.push(65287);
    }
    masks.sort();
    let mut found: Vec<i128> = vec![];
    for h in finditer(&re_m(r"^andi \$\w+, \$\w+, (\d+)$"), &text, 0, text.len()) {
        found.push(py_int(group(&text, &h, 1), 10).ok_or(())?);
    }
    found.sort();
    if found != masks {
        return Ok(None);
    }
    for shift in [26, 27] {
        for op in ["sll", "sra"] {
            let n = finditer(&re_m(&format!(r"^{op} \$\w+, \$\w+, {shift}$")), &text, 0, text.len()).len();
            if n != 1 {
                return Ok(None);
            }
        }
    }
    let constant = re_m(r"^ori \$\w+, \$\w+, (\d+)$").search(&text[..start], 0);
    let c = match &constant {
        Some(h) => Some(py_int(group(&text, h, 1), 10).ok_or(())?),
        None => None,
    };
    if (fields == 3 && c != Some(32)) || (fields == 2 && constant.is_some()) {
        return Ok(None);
    }
    Ok(Some((Tail { start, call, addr, slot, clear, frame }, fields)))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    target(asm).ok().map(|t| t.is_some())
}

/// `rewrite(source, name, asm, header='')`: `Some(None)` is Python's `None`, `None` keeps the Python.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    use super::pattern_repairs::contains;
    let both = cat(&[source, header]);
    if source.is_empty() || !contains(source, "unksp") || contains(&both, "_m2c_packed_") {
        return Some(None);
    }
    let Some((tail, fields)) = target(asm).ok()? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(None) };
    let nm: String = escape(name).iter().collect();
    let sig_re = re(&format!(r"\bvoid\s+{nm}\(s32 ({IDENT}), s32 ({IDENT})\)\s*$"));
    let Some(sig) = sig_re.search(&part.clean[..part.opening], 0) else { return Some(None) };
    let x = group(&part.clean, &sig, 1).to_vec();
    let y = group(&part.clean, &sig, 2).to_vec();
    let xs: String = x.iter().collect();
    let ys: String = y.iter().collect();
    let slot = tail.slot;
    let raw = format!("sp{slot:X}");
    let low = format!("unksp{:X}", slot + 1);
    let third = format!("unksp{:X}", slot + 2);
    let call: String = tail.call.iter().collect();
    let extra = if fields == 3 { format!(r"{third} = \({third} & 0xFF07\) \| 0x20; ") } else { String::new() };
    let pat = format!(
        r"s32 {raw}; {raw} = 0; {raw} = \(\(\(\(s32\) \({xs} << 0x1A\) >> 0x1A\) \* 4\) & 0xFC\) \| \(\(s8\) {raw} & 0xFF03\); {low} = \(\(\(s32\) \({ys} << 0x1B\) >> 0x1B\) & 0x1F\) \| \({low} & 0xFFE0\); {extra}{call}\(({NUMBER}), \(s32\) {raw}\); {call}\(({NUMBER}), 0\);\Z"
    );
    let inner = if part.opening + 1 < end - 1 { &part.clean[part.opening + 1..end - 1] } else { &[][..] };
    let squeezed = squeeze_ws(inner);
    let Some(d) = re(&pat).match_at(&squeezed, 0) else { return Some(None) };
    let addr_t = group(&squeezed, &d, 1).to_vec();
    let clear_t = group(&squeezed, &d, 2).to_vec();
    if integer(&addr_t)? != tail.addr || integer(&clear_t)? != tail.clear {
        return Some(None);
    }
    if re(&format!(r"\b(?:{low}|{third})\b")).search(header, 0).is_some() {
        return Some(None);
    }
    let setting = if fields == 3 { "    _m2c_packed_word.bits.z = 4;\n" } else { "" };
    let (a, c) = (addr_t.iter().collect::<String>(), clear_t.iter().collect::<String>());
    let body = format!(
        "\n    union {{\n        s32 value;\n        struct {{ signed int x:6; unsigned int padding:5; signed int y:5; int z:5; }} bits;\n    }} _m2c_packed_word;\n\n    _m2c_packed_word.value = 0;\n    _m2c_packed_word.bits.x = ({xs} << 26) >> 26;\n    _m2c_packed_word.bits.y = ({ys} << 27) >> 27;\n{setting}    {call}({a}, _m2c_packed_word.value);\n    {call}({c}, 0);\n"
    );
    let _ = (tail.start, tail.frame);
    Some(Some(edit(source, &[(part.opening + 1, end - 1, chars(&body))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_packed_stack_word.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "ido_packed_stack_word.rewrite" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header).map_or("ni".into(), |v| opt(v, |t| s(&t))))
        }
        _ => None,
    }
}
