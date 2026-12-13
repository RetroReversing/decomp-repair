//! measured_relocated_lifetimes.py: repairs for separately relocated byte addresses and repeated pointer loads.
//! `variants(source, name, header, rows, asm, changed)`: `rows` are `(marker, target, actual)` triples (the dispatch answers
//! `ni` for a row that is not three strings), `changed` row indexes. `None` (`ni`) where the Python raises: a row index out
//! of range, a number that does not fit 128 bits or a hex number of over 30 digits in the target assembly.
use super::integer_repair_support::{calls, edit, integer, split_args, view, IDENT, NUMBER};
use super::mips_returns::instructions;
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Row = [Text; 3];
type R<T> = Result<T, ()>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn g<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    Some(&t[m[2 * n]?..m[2 * n + 1]?])
}

fn words(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect()
}

fn replace_all(t: &[char], old: &str, new: &str) -> Text {
    let (o, n) = (cs(old), cs(new));
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(&o) {
            out.extend_from_slice(&n);
            i += o.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn normalized(asm: &[char]) -> R<Text> {
    let lines: Vec<Text> = instructions(asm).iter().map(|op| words(op).join(&' ')).collect();
    let text = lines.join(&'\n');
    let r = re(r"(?<!\w)0x[\da-fA-F]+\b");
    let (mut out, mut last) = (vec![], 0);
    for m in r.find_all(&text) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let digits = &text[a + 2..b];
        if digits.len() > 30 || !digits.iter().all(|c| c.is_ascii_hexdigit()) {
            return Err(());
        }
        out.extend_from_slice(&text[last..a]);
        out.extend(cs(&u128::from_str_radix(&st(digits), 16).map_err(|_| ())?.to_string()));
        last = b;
    }
    out.extend_from_slice(&text[last..]);
    Ok(out)
}

fn num(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

fn row(rows: &[Row], i: isize) -> R<&Row> {
    if i < 0 { return Err(()); }
    rows.get(i as usize).ok_or(())
}

fn context_slot(source: &[char], name: &[char], header: &[char], rows: &[Row], changed: &[isize]) -> R<Option<Text>> {
    if !(1..=8).contains(&changed.len()) || !(15..=30).contains(&rows.len()) || !st(source).contains("M2C_FIELD") {
        return Ok(None);
    }
    let joined: Vec<&[char]> = rows.iter().map(|r| &r[1][..]).filter(|t| !t.is_empty()).collect();
    let joined = joined.join(&'\n');
    let pat = format!(
        r"jal ({IDENT})\nmove (\$s[0-7]), \$a0\nlui \$a0, %hi\(({IDENT})\)\nlw \$a0, %lo\(\3\)\(\$a0\)\nsw \2, ({NUMBER})\(\$a0\)\nlw \$a1, \4\(\$a0\)\naddiu \$v1, \$zero, ({NUMBER})\nsh \$v1, ({NUMBER})?\(\$a0\)\nlw \$v1, ({NUMBER})\(\$a1\)\nsw \$v1, ({NUMBER})\(\$a0\)\njal ({IDENT})\nmove \$a0, \$v0"
    );
    let Some(target) = re(&pat).search(&joined, 0) else { return Ok(None) };
    let mut any = false;
    for &i in changed {
        if row(rows, i)?[1].starts_with(&cs("lw $a1, ")) {
            any = true;
            break;
        }
    }
    if !any {
        return Ok(None);
    }
    let (local, slot) = (cs("__repair_context"), cs("__repair_context_slot"));
    let mut hs = source.to_vec();
    hs.extend_from_slice(header);
    if super::wave3_m_util::find_sub(&hs, &local, 0).is_some() {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let tg = |n: usize| g(&joined, &target, n);
    let (open, base, slot_t, flag_t, flag_off_t, field_t, output_t, close) =
        (tg(1).unwrap(), tg(3).unwrap(), tg(4).unwrap(), tg(5).unwrap(), tg(6), tg(7).unwrap(), tg(8).unwrap(), tg(9).unwrap());
    let b = st(base);
    let before = &part.clean[..part.opening];
    let mut hv = header.to_vec();
    hv.extend_from_slice(before);
    if re(&format!(r"\bextern\s+void\s*\*\s*{b}\s*;")).search(before, 0).is_none()
        || re(&format!(r"\bvolatile\b[^;{{}}\n]*\b{b}\b")).search(&hv, 0).is_some()
    {
        return Ok(None);
    }
    let sig = re(&format!(r"\bvoid\s+{}\(void\s*\*\s*({IDENT})\)\s*$", st(&escape(name)))).search(before, 0);
    let Some(sig) = sig else { return Ok(None) };
    let arg = &before[sig[2].unwrap()..sig[3].unwrap()];
    let pat = format!(
        r"\s*s32 ({IDENT});\s*void \*({IDENT});\s*\1 = {o}\(\);\s*(M2C_FIELD\({b}, void \*\*, ({NUMBER})\)) = {a};\s*\2 = \3;\s*M2C_FIELD\({b}, s16 \*, ({NUMBER})\) = ({NUMBER});\s*M2C_FIELD\({b}, s32 \*, ({NUMBER})\) = (?:\(s32\) )?M2C_FIELD\(\2, s32 \*, ({NUMBER})\);\s*{c}\(\1, \2\);\s*\}}?\s*",
        o = st(open), a = st(arg), c = st(close)
    );
    let body = part.body();
    let Some(draft) = fullmatch(&[&cs(&pat)], 0, body) else { return Ok(None) };
    let d = |n: usize| g(body, &draft, n).unwrap();
    let zero = cs("0");
    for (dv, tv) in [(d(5), flag_off_t.unwrap_or(&zero)), (d(6), flag_t), (d(7), output_t), (d(8), field_t)] {
        if num(dv)? != num(tv)? {
            return Ok(None);
        }
    }
    if num(d(4))? != num(slot_t)? {
        return Ok(None);
    }
    let (saved, reload) = (d(1), d(2));
    let closing = match (part.opening..part.end.min(part.clean.len())).rev().find(|&i| part.clean[i] == '}') {
        Some(c) => c,
        None => return Err(()),
    };
    let s = |x: &[char]| st(x);
    let replacement = format!(
        "\n    void *{local};\n    void **{slot};\n    s32 {saved};\n    void *{reload};\n\n    {saved} = {open}();\n    {local} = {base};\n    {dslot} = {arg};\n    {slot} = &{dslot};\n    M2C_FIELD({local}, s16 *, {fo}) = {fl};\n    {reload} = *{slot};\n    M2C_FIELD({local}, s32 *, {out}) = (s32) M2C_FIELD({reload}, s32 *, {fi});\n    {close}({saved}, {reload});\n",
        local = s(&local), slot = s(&slot), saved = s(saved), reload = s(reload), open = s(open), base = b, dslot = s(d(3)), arg = s(arg),
        fo = s(d(5)), fl = s(d(6)), out = s(d(7)), fi = s(d(8)), close = s(close)
    );
    Ok(Some(edit(source, &[(part.opening + 1, closing, cs(&replacement))])))
}

fn indexed_cosine(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char], changed: &[isize]) -> R<Option<Text>> {
    let first = changed[0];
    if changed != [first, first + 1, first + 2, first + 4, first + 5] {
        return Ok(None);
    }
    let r0 = row(rows, first)?;
    if fullmatch(&[&cs(r"andi \$a0, \$a0, (?:0xffff|65535)")], 0, &r0[1]).is_none()
        || fullmatch(&[&cs(r"andi \$a1, \$a0, (?:0xffff|65535)")], 0, &r0[2]).is_none()
    {
        return Ok(None);
    }
    for &i in &changed[1..4] {
        let r = row(rows, i)?;
        if r[2] != replace_all(&r[1], "$a0", "$a1") {
            return Ok(None);
        }
    }
    let last = row(rows, *changed.last().unwrap())?;
    if last[1] != cs("sll $v0, $v0, 2") || last[2] != cs("sll $v0, $v0, 4") {
        return Ok(None);
    }
    let target = normalized(asm)?;
    let index_pat = format!(
        r"^andi \$a0, \$a0, 65535\nsll \$v0, \$a0, 1\naddu \$v0, \$v0, \$a0\nsll \$v0, \$v0, 3\naddu \$v0, \$v0, \$a0\nsll \$v0, \$v0, 2\nlui \$v1, %hi\(({IDENT})\)\naddiu \$v1, \$v1, %lo\(\1\)\naddu \$s0, \$v0, \$v1$"
    );
    let Some(indexed) = re_m(&index_pat).search(&target, 0) else { return Ok(None) };
    if re_m(r"^jal __cosf\ncvt\.s\.d (\$(?:fa0|f12)), \1$").search(&target, 0).is_none() {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let en = st(&escape(name));
    if re(&format!(r"\b{en}\s*\(")).search(header, 0).is_some() {
        return Ok(None);
    }
    let before = &part.clean[..part.opening];
    let Some(sig) = re(&format!(r"\bvoid\s+{en}\(\s*(s32)\s+({IDENT})\s*\)\s*$")).search(before, 0) else { return Ok(None) };
    let type_span = (sig[2].unwrap(), sig[3].unwrap());
    let formal = st(&before[sig[4].unwrap()..sig[5].unwrap()]);
    let symbol = st(&target[indexed[2].unwrap()..indexed[3].unwrap()]);
    let region = slice(&part.clean, part.opening + 1, part.end);
    let mask_pat = format!(
        r"^[ \t]*({IDENT})\s*=\s*{formal}\s*&\s*({NUMBER});[ \t]*\n\s*{IDENT}\s*=\s*\((\1)\s*\*\s*({NUMBER})\)\s*\+\s*((?&){symbol})\s*;"
    );
    let Some(mask) = re_m(&mask_pat).search(region, 0) else { return Ok(None) };
    let mg = |n: usize| g(region, &mask, n).unwrap();
    if num(mg(2))? != 65535 || num(mg(4))? != 100 {
        return Ok(None);
    }
    let temporary = st(mg(1));
    let body = part.body();
    let decl = re_m(&format!(r"^[ \t]*s32\s+{temporary}\s*;[ \t]*\n")).search(slice(body, 0, mask[0].unwrap()), 0);
    let site = calls(&part, &cs("__cosf"));
    let Some(decl) = decl else { return Ok(None) };
    if site.len() != 1
        || re(&format!(r"\b{temporary}\b")).find_all(body).len() != 4
        || re(&format!(r"\b{formal}\b")).find_all(body).len() != 1
    {
        return Ok(None);
    }
    let (arg_start, arg_end) = site[0];
    let args = split_args(slice(&part.clean, arg_start, arg_end));
    if args.len() != 2 || st(strip(slice(&part.clean, arg_start + args[1].0, arg_end))) != temporary {
        return Ok(None);
    }
    let Some(proto) = re_m(r"^\s*f32\s+__cosf\(\s*f32(\s*,\s*s32)\s*\)\s*;").search(before, 0) else { return Ok(None) };
    let start = part.opening + 1;
    let assignment_end = match region[mask[5].unwrap()..].iter().position(|&c| c == '\n') {
        Some(p) => mask[5].unwrap() + p + 1,
        None => return Err(()),
    };
    let edits: Vec<Edit> = vec![
        (type_span.0, type_span.1, cs("u16")),
        (start + decl[0].unwrap(), start + decl[1].unwrap(), vec![]),
        (start + mask[0].unwrap(), start + assignment_end, vec![]),
        (start + mask[6].unwrap(), start + mask[7].unwrap(), cs(&formal)),
        (start + mask[10].unwrap(), start + mask[10].unwrap(), cs("(u8 *)")),
        (proto[2].unwrap(), proto[3].unwrap(), vec![]),
        (arg_start + args[0].1, arg_end, vec![]),
    ];
    Ok(Some(edit(source, &edits)))
}

fn callback_reset(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char], changed: &[isize]) -> R<Option<Text>> {
    let first = changed[0];
    if changed != [first, first + 1, first + 2, first + 3, first + 4, first + 12] {
        return Ok(None);
    }
    for &at in changed {
        let r = row(rows, at)?;
        let (a, b) = if at <= first + 2 { ("$v1", "$v0") } else { ("$a0", "$v1") };
        if r[0] != cs("r") || r[2] != replace_all(&r[1], a, b) {
            return Ok(None);
        }
    }
    let target = normalized(asm)?;
    let pat = format!(
        r"^lui \$v1, %hi\(({IDENT})\)\nlw \$v1, %lo\(\1\)\(\$v1\)\nsb \$zero, (\d+)\(\$v1\)\nlui \$a0, %hi\(\1\)\nlw \$a0, %lo\(\1\)\(\$a0\)\nlui \$v0, %hi\(({IDENT})\)\naddiu \$v0, \$v0, %lo\(\3\)\nsw \$v0, (\d+)\(\$v1\)\nlui \$v0, %hi\(({IDENT})\)\naddiu \$v0, \$v0, %lo\(\5\)\nsw \$v0, (\d+)\(\$v1\)\naddiu \$v0, \$zero, -1\nsb \$v0, (\d+)\(\$a0\)\nlui \$v1, %hi\(\1\)\nlw \$v1, %lo\(\1\)\(\$v1\)\n(?:addu \$v0, \$zero, \$zero|move \$v0, \$zero)\nsb \$zero, (\d+)\(\$v1\)$"
    );
    let Some(reset) = re_m(&pat).search(&target, 0) else { return Ok(None) };
    let part = view(source, name);
    let Some(part) = part else { return Ok(None) };
    let mut hs = source.to_vec();
    hs.extend_from_slice(header);
    if super::wave3_m_util::find_sub(&hs, &cs("__repair_reset_"), 0).is_some() {
        return Ok(None);
    }
    let rg = |n: usize| g(&target, &reset, n).unwrap();
    let base = st(rg(1));
    if re(&format!(r"\bextern\s+void\s*\*\s*{base}\s*;")).search(&part.clean[..part.opening], 0).is_none() {
        return Ok(None);
    }
    let (h1, h2) = (st(rg(3)), st(rg(5)));
    let pattern = format!(
        r"^([ \t]*)M2C_FIELD\({base}, s8 \*, ({NUMBER})\) = 0;\s*M2C_FIELD\({base}, M2C_UNK \*\*, ({NUMBER})\) = &{h1};\s*M2C_FIELD\({base}, M2C_UNK \*\*, ({NUMBER})\) = &{h2};\s*M2C_FIELD\({base}, s8 \*, ({NUMBER})\) = -1;\s*M2C_FIELD\({base}, s8 \*, ({NUMBER})\) = 0;(?=\s*return 0;)"
    );
    let clean = &part.clean[..part.end.min(part.clean.len())];
    let Some(m) = re_m(&pattern).search(clean, part.opening + 1) else { return Ok(None) };
    // match groups first, slot1, slot2, second, last against reset groups 2, 4, 6, 7, 8
    for (mi, ri) in [(2, 2), (3, 4), (4, 6), (5, 7), (6, 8)] {
        let want = rg(ri);
        if !want.iter().all(|c| c.is_ascii_digit()) {
            return Err(());
        }
        if num(g(clean, &m, mi).unwrap())? != super::pattern_repairs::py_int(want, 10).ok_or(())? {
            return Ok(None);
        }
    }
    let mg = |n: usize| st(g(clean, &m, n).unwrap());
    let indent = mg(1);
    let (fb, sb, inv) = ("__repair_reset_first", "__repair_reset_second", "__repair_reset_invalid");
    let body = format!(
        "\n{indent}{inv} = -1;\n{indent}{fb} = {base};\n{indent}M2C_FIELD({fb}, s8 *, {a}) = 0;\n{indent}{sb} = {base};\n{indent}M2C_FIELD({fb}, M2C_UNK **, {b}) = &{h1};\n{indent}M2C_FIELD({fb}, M2C_UNK **, {c}) = &{h2};\n{indent}M2C_FIELD({sb}, s8 *, {d}) = {inv};\n{indent}M2C_FIELD({base}, s8 *, {e}) = 0;\n",
        a = mg(2), b = mg(3), c = mg(4), d = mg(5), e = mg(6)
    );
    let declarations = format!("\n    char *{fb}, *{sb};\n    int {inv};");
    let trimmed = body.trim_matches('\n');
    Ok(Some(edit(
        source,
        &[(part.opening + 1, part.opening + 1, cs(&declarations)), (m[0].unwrap(), m[1].unwrap(), cs(trimmed))],
    )))
}

/// `variants(source, name, header, rows, asm, changed)`; `Err`: the Python raises (or a number outside the supported range).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char], changed: &[isize]) -> R<Vec<(Text, Text)>> {
    if asm.is_empty() {
        return Ok(vec![]);
    }
    if let Some(c) = context_slot(source, name, header, rows, changed)? {
        if !c.is_empty() {
            return Ok(vec![(cs("stored_context_slot_reload"), c)]);
        }
    }
    let has = |s: &str| st(source).contains(s);
    if changed.len() == 5 && has("__cosf") {
        if let Some(c) = indexed_cosine(source, name, header, rows, asm, changed)? {
            if !c.is_empty() {
                return Ok(vec![(cs("narrow_index_and_float_call"), c)]);
            }
        }
    }
    if changed.len() == 6 && has("M2C_FIELD") {
        if let Some(c) = callback_reset(source, name, header, rows, asm, changed)? {
            if !c.is_empty() {
                return Ok(vec![(cs("callback_reset_pointer_reloads"), c)]);
            }
        }
    }
    Ok(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_relocated_lifetimes.variants" => {
            let mut rows: Vec<Row> = vec![];
            for r in items(a[3]) {
                let it = items(r);
                if it.len() != 3 {
                    return Some("ni".into());
                }
                rows.push([text(it[0]), text(it[1]), text(it[2])]);
            }
            let changed: Vec<isize> = items(a[5]).into_iter().map(int).collect();
            let asm = if a[4] == "none" { vec![] } else { text(a[4]) };
            let header = text(a[2]);
            Some(match variants(&text(a[0]), &text(a[1]), &header, &rows, &asm, &changed) {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused() { let _ = DOTALL; }
