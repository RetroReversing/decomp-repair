//! measured_indexed_storage.py: measured ordering and byte scaling for KMC address calculations.
//! A Python exception (`int` refusing a literal) or a value beyond `i128` is `ni`. `passthrough_argument_repairs._entry_a0_reaches`
//! and `measured_address_repairs._offset_pairs` are the Rust twins.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::measured_address_repairs::offset_pairs;
use super::passthrough_argument_repairs::entry_a0_reaches;
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);
type R<T> = Result<T, ()>;

fn s32_field() -> String {
    format!(r"M2C_FIELD\(&{IDENT}, s32 \*, {NUMBER}\)")
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn is(t: &[char], s: &str) -> bool {
    t.iter().copied().eq(s.chars())
}
fn starts(t: &[char], s: &str) -> bool {
    t.starts_with(&cs(s))
}
fn txt_has(hay: &[char], s: &str) -> bool {
    super::pattern_repairs::contains(hay, s)
}
fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn gs(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}
fn full(p: &str) -> crate::pyre::Regex {
    re(&format!("(?:{p})\\Z"))
}
fn blank_with(header: &[char], clean: &[char], opening: usize) -> Text {
    let mut t = blank(header);
    t.extend_from_slice(slice(clean, 0, opening));
    t
}
fn int_(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}
fn is_blank(t: &[char]) -> bool {
    t.iter().all(|&c| crate::scan::py_isspace(c))
}

fn guarded_counter(part: &View, header: &[char], rows: &[Row], asm: &[char]) -> R<Option<Text>> {
    let local = "__repair_counter_address";
    let mut both = part.source.clone();
    both.extend_from_slice(header);
    if rows.len() != 32 || txt_has(&both, local) {
        return Ok(None);
    }
    let t: Vec<&Text> = rows.iter().map(|r| &r.1).collect();
    let order = [2usize, 3, 0, 1, 5, 4];
    if (0..6).any(|i| rows[i].2 != *t[order[i]])
        || rows[6..].iter().any(|r| !is(&r.0, " "))
        || !is(t[6], "slt $v0, $a0, $a1")
        || !starts(t[7], "beqz $v0, ")
        || !is(t[8], "nop")
        || !starts(t[9], "bltzl $a0, ")
        || !is(t[10], "sw $zero, ($v1)")
        || !is(t[13], "lw $v1, ($v1)")
        || !is(t[21], "sw $v1, ($a2)")
    {
        return Ok(None);
    }
    let f = s32_field();
    let pat = re_m(&format!(
        r"^(?P<pad>[ \t]*)if \((?P<counter>{f}) < (?P<position>{f})\) (?P<brace>{{)\n(?P=pad)    if \((?P=counter) < 0\) {{\s*(?P=counter) = 0;\s*}}"
    ));
    let body = part.body();
    let Some(fm) = pat.search(body, 0) else { return Ok(None) };
    let (pad, counter, position, brace) = (g(body, &fm, 1), g(body, &fm, 2), g(body, &fm, 3), gs(&fm, 4));
    if counter == position {
        return Ok(None);
    }
    let (_, addresses) = offset_pairs(asm)?;
    let field = full(&format!(r"M2C_FIELD\(&({IDENT}), s32 \*, ({NUMBER})\)"));
    for (register, key) in [("$v1", counter), ("$a2", position)] {
        let e = field.match_at(key, 0).ok_or(())?;
        let symbol = g(key, &e, 1);
        let off = int_(g(key, &e, 2))?;
        let known = addresses.iter().any(|(r, b, o)| is(r, register) && b == symbol && *o == off);
        let ctx = blank_with(header, &part.clean, part.opening);
        let vol = re(&format!(r"\bvolatile\b[^;{{}}\n]*\b{}\b", st(symbol)));
        if !known || vol.search(&ctx, 0).is_some() {
            return Ok(None);
        }
    }
    let begin = part.opening + 1;
    let Some(arm) = close(&part.clean, begin + brace.0, '{', '}') else { return Ok(None) };
    if arm == 0 {
        return Ok(None);
    }
    let tail = slice(&part.clean, begin + fm[1].unwrap(), arm - 1);
    let copy = finditer(
        &re_m(&format!(r"^\s*{} = (?:\(s32\) )?(?P<read>{});", st(&escape(position)), st(&escape(counter)))),
        tail,
        0,
        tail.len(),
    );
    if copy.len() != 1 || !is_blank(slice_from(tail, copy[0][1].unwrap())) {
        return Ok(None);
    }
    let fend = fm[1].unwrap();
    let rd = gs(&copy[0], 1);
    let pos = gs(&fm, 3);
    let cnt = gs(&fm, 2);
    let mut a = cs("\n");
    a.extend_from_slice(pad);
    a.extend(cs(&format!("s32 *{local};")));
    let mut b = position.to_vec();
    b.extend(cs(" > "));
    b.extend_from_slice(counter);
    let mut c = pad.to_vec();
    c.extend(cs(&format!("    {local} = &")));
    c.extend_from_slice(counter);
    c.extend(cs(";\n"));
    Ok(Some(edit(
        &part.source,
        &[
            (begin, begin, a),
            (begin + cnt.0, begin + pos.1, b),
            (begin + brace.1 + 1, begin + brace.1 + 1, c),
            (begin + fend + rd.0, begin + fend + rd.1, cs(&format!("*{local}"))),
        ],
    )))
}

fn first_byte_base(part: &View, header: &[char], rows: &[Row]) -> R<Option<Text>> {
    let local = "__repair_first_store_base";
    let mut both = part.source.clone();
    both.extend_from_slice(header);
    if !(15..=80).contains(&rows.len()) || txt_has(&both, local) {
        return Ok(None);
    }
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| !is(&rows[i].0, " ")).collect();
    if changed != [0, 3] || !rows[0].1.is_empty() || !rows[3].2.is_empty() || rows[0].2 != rows[3].1 {
        return Ok(None);
    }
    let target: Vec<&Text> = rows.iter().map(|r| &r.1).filter(|t| !t.is_empty()).collect();
    let mut joined: Text = vec![];
    for (i, t) in target.iter().take(10).enumerate() {
        if i > 0 {
            joined.push('\n');
        }
        joined.extend_from_slice(t);
    }
    let byte_base = full(&format!(
        r"lui \$v1, %hi\((?P<base>{IDENT})\)\nlw \$v1, %lo\((?P=base)\)\(\$v1\)\nsll \$a1, \$a0, (?P<shift1>[0-4])\naddu \$a1, \$a1, \$a0\nsll \$a1, \$a1, (?P<shift2>[0-4])\naddiu \$v0, \$zero, -?{NUMBER}\naddu \$v1, \$v1, \$a1\nsb \$v0, (?P<first>{NUMBER})\(\$v1\)\nlui \$v0, %hi\((?P=base)\)\nlw \$v0, %lo\((?P=base)\)\(\$v0\)"
    ));
    let Some(m) = byte_base.match_at(&joined, 0) else { return Ok(None) };
    let base = g(&joined, &m, 1);
    let ctx = blank_with(header, &part.clean, part.opening);
    let body = part.body();
    let before = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bvolatile\b[^;{{}}\n]*\b{}\b", st(base))).search(&ctx, 0).is_some()
        || re(r"\b(?:volatile|restrict)\b").search(body, 0).is_some()
        || re_m(&format!(r"^[ \t]*extern s32 {};", st(base))).search(before, 0).is_none()
    {
        return Ok(None);
    }
    let b = st(base);
    let src = re(&format!(
        r"\n(?P<pad>[ \t]+)s32 (?P<index>{IDENT});\s*(?P=index) = (?P<formal>{IDENT}) \* (?P<scale>{NUMBER});\s*M2C_FIELD\(\((?P<base>{b}) \+ (?P=index)\), s8 \*, (?P<first>{NUMBER})\) = -?{NUMBER};\s*M2C_FIELD\(\({b} \+ (?P=index)\), s8 \*, {NUMBER}\) = -?{NUMBER};"
    ));
    let Some(sm) = src.match_at(body, 0) else { return Ok(None) };
    let s1 = int_(g(&joined, &m, 2))?;
    let s2 = int_(g(&joined, &m, 3))?;
    let stride = ((1i128 << s1) + 1) << s2;
    if int_(g(body, &sm, 4))? != stride || int_(g(body, &sm, 6))? != int_(g(&joined, &m, 4))? {
        return Ok(None);
    }
    let formal = st(g(body, &sm, 3));
    if re(&format!(r"\(s32 {formal}\)\s*$")).search(before, 0).is_none() {
        return Ok(None);
    }
    let start = part.opening + 1;
    let location = start + gs(&sm, 2).1 + 1;
    let mut ins = cs("\n");
    ins.extend_from_slice(g(body, &sm, 1));
    ins.extend(cs(&format!("s32 {local} = {b};")));
    let bs = gs(&sm, 5);
    Ok(Some(edit(&part.source, &[(location, location, ins), (start + bs.0, start + bs.1, cs(local))])))
}

fn relocated_words(part: &View, header: &[char], rows: &[Row], asm: &[char]) -> R<Option<Text>> {
    if !(20..=80).contains(&rows.len()) || !txt_has(&part.source, "M2C_UNK") {
        return Ok(None);
    }
    let Some(sc) = full(r"sll \$v1, \$a0, ([1-9]|[12][0-9])").match_at(&rows[2].1, 0) else { return Ok(None) };
    let shift = int_(g(&rows[2].1, &sc, 1))?;
    if !is(&rows[2].2, &format!("sll $a0, $a0, {}", shift + 2)) {
        return Ok(None);
    }
    let mut target: Text = vec![];
    for (i, r) in rows[3..].iter().enumerate() {
        if i > 0 {
            target.push('\n');
        }
        target.extend_from_slice(&r.1);
    }
    let Some(end) = re_m(&format!(r"^jal (?P<callee>{IDENT})\nmove \$a1, \$zero\n")).search(&target, 0) else { return Ok(None) };
    let end_start = end[0].unwrap();
    let word = re(&format!(
        r"(?:(?:addiu \$v0, \$zero, (?P<small>{NUMBER})|lui \$v0, (?P<high>{NUMBER})\nori \$v0, \$v0, (?P<low>{NUMBER}))\n)lui \$at, %hi\((?P<symbol>{IDENT})\)\naddu \$at, \$at, \$v1\nsw \$v0, %lo\((?P=symbol)\)\(\$at\)\n"
    ));
    let stores = finditer(&word, &target, 0, end_start);
    let mut joined: Text = vec![];
    for m in &stores {
        joined.extend_from_slice(&target[m[0].unwrap()..m[1].unwrap()]);
    }
    let mut symbols: Vec<&[char]> = stores.iter().map(|m| g(&target, m, 4)).collect();
    symbols.sort();
    symbols.dedup();
    if !(3..=12).contains(&stores.len()) || joined != target[..end_start] || symbols.len() != stores.len() {
        return Ok(None);
    }
    let changed: Vec<(&Text, &Text)> = rows[3..].iter().filter(|r| !is(&r.0, " ")).map(|r| (&r.1, &r.2)).collect();
    let ok = changed.len() == stores.len() + 1
        && changed[..stores.len()].iter().all(|(a, b)| is(a, "addu $at, $at, $v1") && is(b, "addu $at, $at, $a0"))
        && is(changed[stores.len()].0, "move $a1, $zero")
        && is(changed[stores.len()].1, "move $a0, $zero");
    if !ok {
        return Ok(None);
    }
    let callee = g(&target, &end, 1).to_vec();
    if !entry_a0_reaches(asm, &callee, &[])? {
        return Ok(None);
    }
    let external = blank(header);
    let before_src = slice(&part.source, 0, part.opening);
    let before = slice(&part.clean, 0, part.opening);
    let callee_s = st(&callee);
    let Some(proto) = re_m(&format!(r"^[ \t]*M2C_UNK {callee_s}\((?P<type>M2C_UNK)\);[ \t]*/\* extern \*/")).search(before_src, 0) else { return Ok(None) };
    let body = part.body();
    let Some(asg) = re(&format!(r"\s*s32 (?P<index>{IDENT});\s*(?P=index) = (?P<arg>{IDENT}) << (?P<shift>{NUMBER});")).match_at(body, 0) else { return Ok(None) };
    if int_(g(body, &asg, 3))? != shift
        || re(&format!(r"\b{callee_s}\b")).search(&external, 0).is_some()
        || re(&format!(r"\(s32 {}\)\s*$", st(g(body, &asg, 2)))).search(before, 0).is_none()
    {
        return Ok(None);
    }
    let index = st(g(body, &asg, 1));
    let arg = g(body, &asg, 2).to_vec();
    let mut remaining = slice_from(body, asg[1].unwrap());
    let mut position = part.opening + 1 + asg[1].unwrap();
    let ptype = gs(&proto, 1);
    let mut updates = vec![(ptype.0, ptype.1, cs("s32, s32"))];
    for store in &stores {
        let symbol = st(g(&target, store, 4));
        let decl = re_m(&format!(r"^[ \t]*extern (?P<type>M2C_UNK) {symbol};")).search(before, 0);
        let stmt = re(&format!(r"\s*(?P<lhs>\*\(&{symbol} \+ {index}\)) = (?P<value>{NUMBER});")).match_at(remaining, 0);
        let value = if store[2].is_some() {
            int_(g(&target, store, 1))?
        } else {
            let (h, l) = (int_(g(&target, store, 2))?, int_(g(&target, store, 3))?);
            if h.abs() >= 1 << 100 {
                return Err(());
            }
            (h << 16) | l
        };
        let (Some(decl), Some(stmt)) = (decl, stmt) else { return Ok(None) };
        if int_(g(remaining, &stmt, 2))? != value || re(&format!(r"\b{symbol}\b")).search(&external, 0).is_some() {
            return Ok(None);
        }
        let dt = gs(&decl, 1);
        let lhs = gs(&stmt, 1);
        updates.push((dt.0, dt.1, cs("s32")));
        updates.push((position + lhs.0, position + lhs.1, cs(&format!("*(s32 *)((u8 *)&{symbol} + {index})"))));
        let e = stmt[1].unwrap();
        remaining = slice_from(remaining, e);
        position += e;
    }
    let Some(call) = full(&format!(r"\s*{callee_s}\((?P<value>0)\);\s*}}?\s*")).match_at(remaining, 0) else { return Ok(None) };
    let at = position + gs(&call, 1).0;
    let mut ins = arg;
    ins.extend(cs(", "));
    updates.push((at, at, ins));
    Ok(Some(edit(&part.source, &updates)))
}

/// `variants(source, name, header, rows, asm)`. `None`: Python would raise.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    if !txt_has(source, "M2C_FIELD") && !txt_has(source, "M2C_UNK") {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if let Some(c) = guarded_counter(&part, header, rows, asm).ok()? {
        return Some(vec![(cs("guarded_counter_address"), c)]);
    }
    if let Some(c) = first_byte_base(&part, header, rows).ok()? {
        return Some(vec![(cs("first_indexed_byte_base"), c)]);
    }
    if let Some(c) = relocated_words(&part, header, rows, asm).ok()? {
        return Some(vec![(cs("relocated_indexed_word_stores"), c)]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_indexed_storage.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|p| { let it = items(p); (text(it[0]), text(it[1]), text(it[2])) }).collect();
            let asm = if a[4] == "none" { vec![] } else { text(a[4]) };
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &asm).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
