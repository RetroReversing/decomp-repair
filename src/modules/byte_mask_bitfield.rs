//! Rust-only repair: a byte cleared or set with a mask of contiguous bits, written as a bit-field store.
//!
//! `*flags &= -3;` and `((struct { u8 lo_:1; u8 f_:1; u8 hi_:6; } *) flags)->f_ = 0;` are one program, but old_agbcc
//! narrows the compound mask to the byte (`movs r0, #0xfd`) and loads the bit-field's as a word, where it can derive it
//! from a constant just stored (`movs r0, #0xf; ... subs r0, #0x12`). The stored constant is only known to it as a word
//! when that store, too, goes through a struct member, so the two are also offered together: on two functions of one
//! GBA game (`-mthumb-interwork -O2`) neither alone moved the score and both gave 200 -> 0. (Why the member store keeps
//! the constant as a word: not checked in the compiler source.)
//!
//! Children, per masked byte: with the nearest literal byte store ahead of it written through a one-member struct, then
//! the bit-field alone. Then every masked update of one byte at once (when others are masked too), and every masked byte:
//! a 200-instruction GBA function sets and clears two bits of one byte in four arms, scored 1660 with any one of them
//! written as a bit-field and 0 with the four, while its other flag byte keeps `|= 1`.
//!
//! A struct's `u8` member counts as a byte too, and so does the staged form `lv = (u8) (k = -5, k &= lv)` that
//! `constant_operand_local` writes. agbcc builds the byte's address first and the negated mask after it for a bit-field
//! (`adds r1, r3, #0; adds r1, #0x29; movs r0, #5; negs r0, r0`), where the plain member builds the mask first or loads
//! `movs r0, #0xfb`. For those two shapes there are two more children: the member declared as three bit-fields and the
//! run assigned (when nothing else names it), and the byte's address held in a pointer local ahead of the constant's.
//! Two GBA functions (`old_agbcc -mthumb-interwork -O2`, 32 and 42 instructions) went 120 -> 0 with each of the three.
//!
//! When the target's literal pool holds the address of a function m2c declared as data (`extern M2C_UNK sub_X;` stored by
//! value), each child is offered again, after the plain ones, with that function declared as one: reading a word at the
//! function instead of its address hides how the mask is built, so on a 28-instruction GBA function neither edit moved
//! the score alone (350 and 950) and both gave 0. A second one went 415 -> 70 (570 and
//! 1415 alone), then to 0. The declaration is the shipped rule `thumb_code_symbol_value_address`'s.
use super::constant_store_local::{assignment, literal};
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_mask_bitfield",
    families: &["byte_mask_bitfield"],
    needs: &["source", "name", "asm"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_mask_bitfield";
/// Masked updates offered one by one; the children that rewrite several take all of them.
const SITES: usize = 6;
/// Bytes with several masked updates that get a child of their own.
const GROUPS: usize = 4;
type Text = Vec<char>;

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The index of the bracket that closes the one `text` opens with.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0i64;
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn byte_type(text: &str) -> bool {
    ["u8", "s8", "unsignedchar", "signedchar", "char"].contains(&text)
}

/// Whether `name` is declared a pointer to a byte somewhere in `text`.
fn byte_pointer(text: &str, name: &str) -> bool {
    text.split([';', '{', '}', '(', ')', ',']).any(|piece| {
        let Some((kind, rest)) = piece.split_once('*') else { return false };
        let rest = rest.trim();
        byte_type(&squeeze(kind)) && rest.split(|c| !ident_char(c)).next() == Some(name)
    })
}

/// `text` without the parentheses around the whole of it.
fn peeled(mut text: &str) -> &str {
    text = text.trim();
    while text.starts_with('(') && closing(text) == Some(text.len() - 1) {
        text = text[1..text.len() - 1].trim();
    }
    text
}

/// Whether `text` is a byte pointer's cast and what it steps to: `(u8 *)p`, and with `sum` `(u8 *)p + 0x28` too.
fn byte_address(text: &str, sum: bool) -> bool {
    let text = text.trim();
    if !text.starts_with('(') {
        return false;
    }
    let Some(close) = closing(text) else { return false };
    let operand = text[close + 1..].trim();
    if operand.is_empty() || !squeeze(&text[1..close]).strip_suffix('*').is_some_and(byte_type) {
        return false;
    }
    // Only a sum keeps the cast's type: a comparison, a comma or an assignment would not be an address.
    let mut depth = 0i64;
    operand.replace("->", ".").chars().all(|c| {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        depth > 0 || ident_char(c) || matches!(c, ')' | ']' | '.') || sum && (c.is_whitespace() || matches!(c, '+' | '-'))
    })
}

/// Whether `lv` reads one byte of memory and can be written twice: `M2C_FIELD(p, u8 *, K)`, `*(u8 *)(..)`,
/// `*((u8 *)p + K)`, `((u8 *)p)[K]`, or `*p` for a byte pointer `p`, in parentheses of its own or not (m2c's field macro
/// written out keeps them).
fn byte_lvalue(text: &str, lv: &str) -> bool {
    let lv = peeled(lv);
    if lv.contains("++") || lv.contains("--") || lv.contains("volatile") || lv.contains('?') {
        return false;
    }
    if let Some(rest) = lv.strip_prefix("M2C_FIELD") {
        let rest = rest.trim_start();
        if closing(rest) != Some(rest.len() - 1) {
            return false;
        }
        let kind = rest.split(',').nth(1).map(squeeze).unwrap_or_default();
        return kind.strip_suffix('*').is_some_and(byte_type);
    }
    let Some(rest) = lv.strip_prefix('*') else {
        // `((u8 *)p)[K]`
        let Some(close) = closing(lv).filter(|_| lv.starts_with('(')) else { return false };
        let index = lv[close + 1..].trim();
        return index.starts_with('[') && closing(index) == Some(index.len() - 1) && byte_address(&lv[1..close], false);
    };
    let rest = rest.trim_start();
    if !rest.is_empty() && rest.chars().all(ident_char) {
        return byte_pointer(text, rest);
    }
    if !rest.starts_with('(') {
        return false;
    }
    let Some(close) = closing(rest) else { return false };
    if close == rest.len() - 1 {
        return byte_address(&rest[1..close], true);
    }
    let kind = squeeze(&rest[1..close]);
    let operand = rest[close + 1..].trim_start();
    let whole = operand.chars().all(ident_char) && !operand.is_empty()
        || operand.starts_with('(') && closing(operand) == Some(operand.len() - 1);
    kind.strip_suffix('*').is_some_and(byte_type) && whole
}

/// The name of the `u8` struct member `lv` ends in (`p->m`, `(((T *) p)->m)`), when the source declares it.
fn byte_member<'a>(text: &str, lv: &'a str) -> Option<&'a str> {
    if lv.contains("++") || lv.contains("--") || lv.contains('?') {
        return None;
    }
    let lv = bare(lv);
    let at = lv.rfind("->").map(|i| i + 2).into_iter().chain(lv.rfind('.').map(|i| i + 1)).max()?;
    let name = lv[at..].trim();
    if name.is_empty() || !name.chars().all(ident_char) || name.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    declaration(text, name).map(|_| name)
}

/// The byte range of the one `u8 name;` declaration in `text`, without its `;`.
fn declaration(text: &str, name: &str) -> Option<(usize, usize)> {
    let mut found = vec![];
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if matches!(c, ';' | '{' | '}') {
            let piece = &text[start..i];
            let words: Vec<&str> = piece.split_whitespace().collect();
            if c == ';' && matches!(words.as_slice(), [kind, member] if *member == name && matches!(*kind, "u8")) {
                found.push((start + piece.len() - piece.trim_start().len(), i));
            }
            start = i + 1;
        }
    }
    match found.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// An integer literal, `-K` or `~K`.
fn mask(text: &str) -> Option<i64> {
    let text = squeeze(text);
    let (op, digits) = match text.chars().next()? {
        c @ ('-' | '~') => (Some(c), &text[1..]),
        _ => (None, text.as_str()),
    };
    let digits = digits.trim_end_matches(['u', 'U', 'l', 'L']);
    let n = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => digits.parse().ok()?,
    };
    if !(0..=0xFFFF_FFFF).contains(&n) {
        return None;
    }
    Some(match op {
        Some('-') => -n,
        Some('~') => !n,
        _ => n,
    })
}

/// `(low bit, width)` of the one run of bits a `&` clears or a `|` sets in a byte, when it is not the whole byte.
fn run(value: i64, clears: bool) -> Option<(u32, u32)> {
    let bits = if clears { !value & 0xFF } else { value };
    if bits <= 0 || bits >= 0xFF {
        return None;
    }
    let low = bits.trailing_zeros();
    let run = bits >> low;
    (run & (run + 1) == 0).then(|| (low, run.count_ones()))
}

/// Without the integer casts and the parentheses around the whole of it.
fn bare(mut text: &str) -> &str {
    loop {
        text = text.trim();
        if !text.starts_with('(') {
            return text;
        }
        let Some(close) = closing(text) else { return text };
        if close == text.len() - 1 {
            text = &text[1..close];
        } else if byte_type(&squeeze(&text[1..close])) || ["s32", "u32", "int"].contains(&text[1..close].trim()) {
            text = &text[close + 1..];
        } else {
            return text;
        }
    }
}

/// The two operands of the one `op` outside every bracket.
fn operands(text: &str, op: char) -> Option<(&str, &str)> {
    let mut depth = 0i64;
    let mut at = None;
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth == 0 && c == op => {
                if at.is_some() {
                    return None;
                }
                at = Some(i);
            }
            _ => {}
        }
    }
    at.map(|i| (&text[..i], &text[i + 1..]))
}

/// A statement `start..end` (without its `;`) rewritten as `text`.
struct Rewrite {
    start: usize,
    end: usize,
    text: String,
}

/// A masked byte update: `lv &= K`, `lv = (u8) (K & lv)` or `lv = (u8) (k = K, k &= lv)`.
struct Mask<'a> {
    lv: &'a str,
    clears: bool,
    constant: &'a str,
    value: i64,
    low: u32,
    width: u32,
    /// The staged form's own local.
    local: Option<&'a str>,
}

fn masked<'a>(body: &str, statement: &'a str) -> Option<Mask<'a>> {
    let (lv, clears, constant, local) = match staged(statement) {
        Some(found) => found,
        None => {
            let (lv, clears, constant) = compound(statement).or_else(|| spelled_out(statement))?;
            (lv, clears, constant, None)
        }
    };
    if !byte_lvalue(body, lv) && byte_member(body, lv).is_none() {
        return None;
    }
    let value = mask(constant)?;
    let (low, width) = run(value, clears)?;
    Some(Mask { lv, clears, constant, value, low, width, local })
}

fn members(names: [&str; 3], low: u32, width: u32) -> String {
    [(names[0], low), (names[1], width), (names[2], 8 - low - width)]
        .iter()
        .filter(|(_, w)| *w != 0)
        .map(|(n, w)| format!("u8 {n}:{w}; "))
        .collect()
}

fn assigned(site: &Mask) -> u32 {
    if site.clears { 0 } else { (1u32 << site.width) - 1 }
}

/// The bit-field store a masked byte update is, through a cast of the byte's address.
fn field(site: &Mask) -> String {
    let fields = members(["lo_", "f_", "hi_"], site.low, site.width);
    format!("((struct {{ {fields}}} *) &{})->f_ = {}", site.lv, assigned(site))
}

fn compound(statement: &str) -> Option<(&str, bool, &str)> {
    for (token, clears) in [("&=", true), ("|=", false)] {
        if let Some((lv, k)) = statement.split_once(token) {
            let k = bare(k);
            mask(k)?;
            return Some((lv.trim(), clears, k));
        }
    }
    None
}

fn spelled_out(statement: &str) -> Option<(&str, bool, &str)> {
    let (lv, value) = sides(statement)?;
    for (op, clears) in [('&', true), ('|', false)] {
        if let Some((a, b)) = operands(value, op) {
            for (k, read) in [(a, b), (b, a)] {
                if squeeze(bare(read)) == squeeze(bare(lv)) && mask(bare(k)).is_some() {
                    return Some((lv, clears, bare(k)));
                }
            }
        }
    }
    None
}

/// The two sides of a plain assignment, the right one without casts and outer parentheses.
fn sides(statement: &str) -> Option<(&str, &str)> {
    let chars: Vec<char> = statement.chars().collect();
    let eq = assignment(&chars)?;
    let byte = statement.char_indices().nth(eq)?.0;
    Some((statement[..byte].trim(), bare(&statement[byte + 1..])))
}

type Staged<'a> = (&'a str, bool, &'a str, Option<&'a str>);

fn staged(statement: &str) -> Option<Staged<'_>> {
    let (lv, value) = sides(statement)?;
    let (load, apply) = operands(value, ',')?;
    let (local, constant) = load.split_once('=')?;
    let (local, constant) = (local.trim(), bare(constant));
    if local.is_empty() || !local.chars().all(ident_char) || mask(constant).is_none() {
        return None;
    }
    for (token, clears) in [("&=", true), ("|=", false)] {
        if let Some((target, read)) = apply.split_once(token) {
            if target.trim() == local && squeeze(bare(read)) == squeeze(bare(lv)) {
                return Some((lv, clears, constant, Some(local)));
            }
        }
    }
    None
}

/// A literal byte store `lv = K` written through a one-member struct.
fn member(body: &str, statement: &str) -> Option<String> {
    let chars: Vec<char> = statement.chars().collect();
    let eq = assignment(&chars)?;
    let byte = statement.char_indices().nth(eq)?.0;
    let (lv, rhs) = (statement[..byte].trim(), &statement[byte + 1..]);
    let value = rhs[literal(rhs)?..].trim();
    byte_lvalue(body, lv).then(|| format!("((struct {{ u8 v_; }} *) &{lv})->v_ = {value}"))
}

/// Byte offsets of the whole word `word` in `text`.
fn mentions(text: &str, word: &str) -> Vec<usize> {
    text.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| {
            !text[..i].chars().next_back().is_some_and(ident_char)
                && !text[i + word.len()..].chars().next().is_some_and(ident_char)
        })
        .collect()
}

/// The child with the staged form's local dropped once only its declaration names it.
fn without_local(child: Text, local: Option<&str>) -> Text {
    let Some(local) = local else { return child };
    let text: String = child.iter().collect();
    if mentions(&text, local).len() != 1 {
        return child;
    }
    let line = format!("s32 {local};");
    let kept: String = text.split_inclusive('\n').filter(|l| l.trim() != line).collect();
    cs(&kept)
}

/// The member's declaration rewritten as three bit-fields and the statement as an assignment to the run, when the
/// statement is the only use of the member.
fn declared(source: &[char], body: &str, top: usize, at: (usize, usize), site: &Mask) -> Option<Text> {
    let name = byte_member(body, site.lv)?;
    let (from, to) = (body.char_indices().nth(top)?.0, body.len());
    let here: String = body.chars().skip(at.0).take(at.1 - at.0).collect();
    let uses = |text: &str| {
        mentions(text, name).iter().filter(|&&i| {
            let before = text[..i].trim_end();
            before.ends_with("->") || before.ends_with('.')
        }).count()
    };
    if uses(&body[from..to]) != uses(&here) {
        return None;
    }
    let (start, stop) = declaration(&body[..from], name)?;
    let (start, stop) = (body[..start].chars().count(), body[..stop].chars().count());
    let bit = format!("{name}_bit{}", site.low);
    let fields = members([&format!("{name}_lo"), &bit, &format!("{name}_hi")], site.low, site.width);
    let lv = site.lv.trim();
    let tail = lv.rfind(name)?;
    let access = format!("{}{bit}{} = {}", &lv[..tail], &lv[tail + name.len()..], assigned(site));
    // The `;` of the last field is the declaration's own.
    let fields = fields.trim_end().trim_end_matches(';');
    Some(without_local(edit(source, &[(start, stop, cs(fields)), (at.0, at.1, cs(&access))]), site.local))
}

/// The byte's address in a pointer local, then the constant in its own.
fn pointer_first(source: &[char], body: &str, at: (usize, usize), site: &Mask) -> Option<Text> {
    let n = (0..64).find(|n| mentions(body, &format!("bytep{n}_")).is_empty() && mentions(body, &format!("bytek{n}_")).is_empty())?;
    let (pointer, constant) = (format!("bytep{n}_"), format!("bytek{n}_"));
    let line = source[..at.0].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent: String = source[line..at.0].iter().take_while(|c| c.is_whitespace()).collect();
    let op = if site.clears { '&' } else { '|' };
    let block = format!(
        "{{\n{indent}    u8 *{pointer} = &{};\n{indent}    s32 {constant} = {};\n{indent}    *{pointer} = (u8) ({constant} {op}= *{pointer});\n{indent}}}",
        site.lv, site.constant
    );
    // The block takes the statement's `;` with it.
    Some(without_local(edit(source, &[(at.0, at.1 + 1, cs(&block))]), site.local))
}

/// The statements of `top..end` that end in `;`, without their leading space.
fn statements(t: &[char], top: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut start) = (0i64, top);
    for i in top..end {
        match t[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' if depth == 0 => start = i + 1,
            ';' if depth == 0 => {
                let mut a = start;
                while a < i && t[a].is_whitespace() {
                    a += 1;
                }
                out.push((a, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

fn apply(source: &[char], rewrites: &[&Rewrite]) -> Text {
    let edits: Vec<_> = rewrites.iter().map(|r| (r.start, r.end, cs(&r.text))).collect();
    edit(source, &edits)
}

/// `text` with the code symbols it declares as data declared as functions, by the shipped rule that does it alone.
fn with_code_symbols(text: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let string = |t: &[char]| t.iter().collect::<String>();
    let loaded = crate::rule_files::load();
    let rule = loaded.get("thumb_code_symbol_value_address")?;
    rule.apply(&string(text), &string(name), &string(asm), "").pop().map(|(_, child)| cs(&child))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out = masks(source, name);
    let both: Vec<_> = out.iter().filter_map(|(family, child)| Some((family.clone(), with_code_symbols(child, name, asm)?))).collect();
    out.extend(both);
    out
}

fn masks(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    // Declarations of the parameters and the locals alike.
    let body: String = t.iter().collect();
    let mut fields: Vec<((usize, usize), Mask, Rewrite)> = vec![];
    let mut members: Vec<Rewrite> = vec![];
    let found = statements(t, top, end);
    let texts: Vec<String> = found.iter().map(|&(a, b)| t[a..b].iter().collect()).collect();
    for (&(a, b), statement) in found.iter().zip(&texts) {
        // A comment or a literal inside the statement would be lost in the rewrite.
        if t[a..b] != source[a..b] {
            continue;
        }
        if let Some(site) = masked(&body, statement) {
            let text = field(&site);
            fields.push(((a, b), site, Rewrite { start: a, end: b, text }));
        } else if let Some(text) = member(&body, statement) {
            members.push(Rewrite { start: a, end: b, text });
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for (at, site, rewrite) in fields.iter().take(SITES) {
        // A byte reached as a struct's member, or already staged in the constant's local.
        let named = byte_member(&body, site.lv).is_some() && !byte_lvalue(&body, site.lv);
        if named {
            if let Some(child) = declared(source, &body, top, *at, site) {
                out.push((cs(FAMILY), child));
            }
        }
        if let Some(store) = members.iter().rev().find(|m| m.start < at.0) {
            out.push((cs(FAMILY), without_local(apply(source, &[store, rewrite]), site.local)));
        }
        out.push((cs(FAMILY), without_local(apply(source, &[rewrite]), site.local)));
        if (named || site.local.is_some()) && (!site.clears || site.value < 0) {
            if let Some(child) = pointer_first(source, &body, *at, site) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    let mut bytes: Vec<(String, Vec<&Rewrite>)> = vec![];
    for (_, site, rewrite) in &fields {
        let byte = squeeze(peeled(site.lv));
        match bytes.iter_mut().find(|(b, _)| *b == byte) {
            Some((_, group)) => group.push(rewrite),
            None => bytes.push((byte, vec![rewrite])),
        }
    }
    if bytes.len() > 1 {
        for (_, group) in bytes.iter().filter(|(_, group)| group.len() > 1).take(GROUPS) {
            out.push((cs(FAMILY), apply(source, group)));
        }
    }
    if fields.len() > 1 {
        let all: Vec<&Rewrite> = fields.iter().map(|(_, _, r)| r).collect();
        out.push((cs(FAMILY), apply(source, &all)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_mask_bitfield.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &a.get(2).map_or(vec![], |asm| text(asm)));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[]).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_mask_after_a_byte_store_is_offered_with_the_store_as_a_member() {
        let out = run("void f(void *a) {\n    u8 *p;\n    M2C_FIELD(a, s8 *, 0x2B) = 0xF;\n    p = (a + 0x2B) - 3;\n    *p &= -3;\n}\n");
        assert_eq!(out[0], "void f(void *a) {\n    u8 *p;\n    ((struct { u8 v_; } *) &M2C_FIELD(a, s8 *, 0x2B))->v_ = 0xF;\n    p = (a + 0x2B) - 3;\n    ((struct { u8 lo_:1; u8 f_:1; u8 hi_:6; } *) &*p)->f_ = 0;\n}\n");
        assert_eq!(out.len(), 2, "{out:?}");
    }

    #[test]
    fn m2c_spelled_out_updates_and_set_bits() {
        let out = run("void f(u8 *p) {\n    M2C_FIELD(p, u8 *, 0xC) = (u8) (0xF7 & M2C_FIELD(p, u8 *, 0xC));\n    *(u8 *)(p + 1) |= 0xF0;\n}\n");
        assert_eq!(out[0], "void f(u8 *p) {\n    ((struct { u8 lo_:3; u8 f_:1; u8 hi_:4; } *) &M2C_FIELD(p, u8 *, 0xC))->f_ = 0;\n    *(u8 *)(p + 1) |= 0xF0;\n}\n");
        assert_eq!(out[1], "void f(u8 *p) {\n    M2C_FIELD(p, u8 *, 0xC) = (u8) (0xF7 & M2C_FIELD(p, u8 *, 0xC));\n    ((struct { u8 lo_:4; u8 f_:4; } *) &*(u8 *)(p + 1))->f_ = 15;\n}\n");
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn a_staged_mask_on_a_struct_member_is_declared_as_a_bit_field() {
        let out = run("typedef struct {\n    char pad0[0x29];\n    u8 m29;\n} R;\nvoid f(void *p) {\n    s32 opk0_;\n    (((R *) p)->m29) = (u8) (opk0_ = -5, opk0_ &= (((R *) p)->m29));\n}\n");
        assert_eq!(out[0], "typedef struct {\n    char pad0[0x29];\n    u8 m29_lo:2; u8 m29_bit2:1; u8 m29_hi:5;\n} R;\nvoid f(void *p) {\n    (((R *) p)->m29_bit2) = 0;\n}\n");
        assert_eq!(out[1], "typedef struct {\n    char pad0[0x29];\n    u8 m29;\n} R;\nvoid f(void *p) {\n    ((struct { u8 lo_:2; u8 f_:1; u8 hi_:5; } *) &(((R *) p)->m29))->f_ = 0;\n}\n");
        assert!(out[2].contains("    {\n        u8 *bytep0_ = &(((R *) p)->m29);\n        s32 bytek0_ = -5;\n        *bytep0_ = (u8) (bytek0_ &= *bytep0_);\n    }\n}"), "{}", out[2]);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn a_byte_in_parentheses_is_the_same_byte() {
        let out = run("void f(void *p) {\n    s32 k;\n    (*(u8 *)((s8 *)p + 0)) = (u8) (k = -2, k &= (*(u8 *)((s8 *)p + 0)));\n}\n");
        assert_eq!(out[0], "void f(void *p) {\n    ((struct { u8 f_:1; u8 hi_:7; } *) &(*(u8 *)((s8 *)p + 0)))->f_ = 0;\n}\n");
        assert!(run("void f(void *p) {\n    (*(u16 *)((s8 *)p + 0)) &= -2;\n}\n").is_empty());
    }

    #[test]
    fn every_update_of_one_byte_is_one_child_and_leaves_the_other_bytes() {
        let src = "typedef struct {\n    u8 mC;\n} S;\nvoid f(void *a, S *s) {\n    if (g()) {\n        *((u8 *)a + 0x28) = 0x20 | *((u8 *)a + 0x28);\n        s->mC |= 1;\n    } else {\n        *((u8 *)a + 0x28) = -0x21 & *((u8 *)a + 0x28);\n    }\n    ((u8 *)a)[3] |= 4;\n}\n";
        let set = |v: u32| format!("((struct {{ u8 lo_:5; u8 f_:1; u8 hi_:2; }} *) &*((u8 *)a + 0x28))->f_ = {v};");
        let byte = src
            .replace("*((u8 *)a + 0x28) = 0x20 | *((u8 *)a + 0x28);", &set(1))
            .replace("*((u8 *)a + 0x28) = -0x21 & *((u8 *)a + 0x28);", &set(0));
        let out = run(src);
        assert_eq!(out[out.len() - 2], byte);
        assert!(out[out.len() - 1].contains("&((u8 *)a)[3])->f_ = 1;"), "{}", out[out.len() - 1]);
        assert!(!out[out.len() - 1].contains("|= 1"));
    }

    #[test]
    fn the_child_of_every_byte_has_more_updates_than_are_offered_alone() {
        let src = format!("void f(u8 *p) {{\n{}}}\n", "    *p |= 4;\n".repeat(9));
        let out = run(&src);
        assert_eq!(out.len(), 7);
        assert!(!out[6].contains("|="), "{}", out[6]);
    }

    #[test]
    fn only_a_byte_address_is_a_byte() {
        for lv in ["*((u16 *)a + 1)", "*((u8 *)a == b)", "((u16 *)a)[1]", "((u8 *)a + 1)[2]", "*((u8 *)a, b)"] {
            assert!(run(&format!("void f(u8 *a, u16 *b) {{\n    {lv} |= 4;\n}}\n")).is_empty(), "{lv}");
        }
    }

    #[test]
    fn a_member_read_elsewhere_keeps_its_declaration() {
        let out = run("typedef struct {\n    u8 m1;\n} R;\nvoid f(R *p) {\n    p->m1 &= -9;\n    g(p->m1);\n}\n");
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out.iter().all(|child| child.contains("    u8 m1;\n")));
    }

    #[test]
    fn a_function_stored_as_data_is_declared_with_the_mask() {
        let src = "extern M2C_UNK sub_0800EF54;\nextern M2C_UNK sub_08000000;\nvoid f(u8 *p) {\n    *(s32 *)(p + 4) = sub_0800EF54;\n    *p &= -0x11;\n}\n";
        let with = |asm: &str| -> Vec<String> { variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| t.iter().collect()).collect() };
        let plain = with("");
        let both = with("_0800EFA0: .4byte sub_0800EF54\n");
        assert_eq!(both.len(), plain.len() * 2);
        assert_eq!(both[..plain.len()], plain[..]);
        assert_eq!(both[plain.len()], plain[0].replace("extern M2C_UNK sub_0800EF54;", "void sub_0800EF54(void);"));
    }

    #[test]
    fn leaves_words_split_masks_and_volatiles() {
        assert!(run("void f(s32 *w, u8 *b) {\n    *w &= -3;\n    *b &= 0xA5;\n    *b &= 0;\n    *(volatile u8 *)b &= -3;\n    *(u16 *)b |= 2;\n    *b++ &= -3;\n    b[0] = b[1] & 0xF7;\n}\n").is_empty());
    }
}
