//! Rust-only repair: a table at a fixed offset of a structure, read by index, written as the structure's array member.
//!
//! `*(T *)(base + K + (i * sizeof(T)))` (in any order, staged in a local or not) is pointer arithmetic: GCC folds the
//! constant into the index term (`i * 4 + K`, then `+ base`). The game's source had `base->table[i]`: an ARRAY_REF of a
//! structure member builds `(base + K)` first and adds the scaled index to it, so the target adds `K` to the register
//! holding `base`. A cast element pointer (`((T *)(base + K))[i]`) stays pointer arithmetic; only a member does this.
//!
//! ```text
//! struct __table_C_s32 { char pad[0xC]; s32 a[1]; };
//! x = ((struct __table_C_s32 *)(base))->a[i];
//! ```
//!
//! Measured with a GBA game's `old_agbcc -mthumb-interwork -O2`: a 39-instruction leaf whose only row was
//! `adds r0, #0xc` for the target's `adds r1, #0xc` went 5 -> 0.
//!
//! An address staged in a local by the statement just before (`a = (char *)(E); x = *(T *)(a);`, `a` used nowhere
//! else) is read through the member too and the staging statement is dropped. Every site together, then each alone.

use std::collections::HashSet;

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "base_offset_member_index",
    families: &["base_offset_member_index"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "base_offset_member_index";
const LIMIT: usize = 12;

struct Site {
    /// The span of the access (`*(T *)(E)` or `M2C_FIELD(E, T *, K)`).
    start: usize,
    end: usize,
    /// The staging statement to drop, when the address came from a local.
    staged: Option<(usize, usize)>,
    element: String,
    offset: u64,
    base: String,
    index: String,
}

pub(super) fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub(super) fn text(s: &[char]) -> String {
    s.iter().collect()
}

/// The index just past the parenthesis closing the one at `open`.
pub(super) fn closing(s: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in s.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

/// Positions of `target` at bracket depth 0.
pub(super) fn top_level(s: &str, target: char) -> Vec<usize> {
    let mut depth = 0i32;
    let mut out = vec![];
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if c == target && depth == 0 => out.push(i),
            _ => {}
        }
    }
    out
}

fn split_at_each<'a>(s: &'a str, cuts: &[usize]) -> Vec<&'a str> {
    let mut parts = vec![];
    let mut from = 0;
    for &at in cuts {
        parts.push(s[from..at].trim());
        from = at + 1;
    }
    parts.push(s[from..].trim());
    parts
}

pub(super) fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn integer_type(t: &str) -> bool {
    matches!(
        t,
        "s32" | "u32" | "int" | "unsigned int" | "signed int" | "unsigned" | "long" | "unsigned long" | "uintptr_t"
    )
}

/// A type whose values are added to in bytes: a 32-bit integer, or a pointer to bytes or `void`.
pub(super) fn byte_addressed(t: &str) -> bool {
    let t = squeeze(t);
    if integer_type(&t) {
        return true;
    }
    let Some(pointee) = t.strip_suffix('*') else { return false };
    matches!(pointee.trim(), "s8" | "u8" | "char" | "signed char" | "unsigned char" | "void")
}

fn element_size(t: &str) -> Option<u64> {
    let t = squeeze(t);
    if let Some(pointee) = t.strip_suffix('*') {
        let plain = pointee.chars().all(|c| word(c) || c == ' ' || c == '*');
        return (plain && !pointee.trim().is_empty() && !t.contains("volatile")).then_some(4);
    }
    match t.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(1),
        "s16" | "u16" | "short" | "unsigned short" | "signed short" => Some(2),
        "s32" | "u32" | "int" | "unsigned int" | "signed int" | "f32" | "float" => Some(4),
        _ => None,
    }
}

/// A leading `(type)` cast: the type and the rest.
fn leading_cast(s: &str) -> Option<(String, &str)> {
    let s = s.trim();
    if !s.starts_with('(') {
        return None;
    }
    let chars: Vec<char> = s.chars().collect();
    let end = closing(&chars, 0)?;
    let end_byte: usize = chars[..end].iter().map(|c| c.len_utf8()).sum();
    let inner = squeeze(&s[1..end_byte - 1]);
    let rest = s[end_byte..].trim();
    if rest.is_empty() || !(byte_addressed(&inner) || element_size(inner.trim_end_matches([' ', '*'])).is_some()) {
        return None;
    }
    Some((inner, rest))
}

/// `s` without parentheses around all of it.
pub(super) fn unwrap_parens(s: &str) -> &str {
    let mut s = s.trim();
    loop {
        let chars: Vec<char> = s.chars().collect();
        if chars.first() == Some(&'(') && closing(&chars, 0) == Some(chars.len()) {
            s = s[1..s.len() - 1].trim();
        } else {
            return s;
        }
    }
}

/// The additive leaves of an address, each with the outermost cast it carried. `None` when it is not a plain sum.
pub(super) fn leaves(expr: &str, cast: Option<String>, out: &mut Vec<(String, Option<String>)>) -> Option<()> {
    let expr = unwrap_parens(expr);
    let plus = top_level(expr, '+');
    if !plus.is_empty() {
        if expr.contains("++") {
            return None;
        }
        // A cast on the whole of a sum applies to its result; one inside binds to the first term only.
        for part in split_at_each(expr, &plus) {
            leaves(part, None, out)?;
        }
        return Some(());
    }
    if let Some((kind, rest)) = leading_cast(expr) {
        if rest.starts_with('(') && closing(&rest.chars().collect::<Vec<_>>(), 0) == Some(rest.chars().count()) {
            return leaves(rest, cast.or(Some(kind)), out);
        }
        out.push((rest.to_string(), cast.or(Some(kind))));
        return Some(());
    }
    out.push((expr.to_string(), cast));
    Some(())
}

pub(super) fn number(s: &str) -> Option<u64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0')) {
        s.parse().ok()
    } else {
        None
    }
}

/// Whether `s` is one operand without side effects: no binary operator at depth 0, no call other than `M2C_FIELD`.
pub(super) fn operand(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.contains("++") || s.contains("--") || s.replace("==", "").contains('=') {
        return false;
    }
    let chars: Vec<char> = s.chars().collect();
    for i in 0..chars.len() {
        if chars[i] != '(' {
            continue;
        }
        let mut at = i;
        while at > 0 && chars[at - 1] == ' ' {
            at -= 1;
        }
        let end = at;
        while at > 0 && word(chars[at - 1]) {
            at -= 1;
        }
        if at < end && text(&chars[at..end]) != "M2C_FIELD" {
            return false;
        }
    }
    let flat = s.replace("->", ".");
    let mut rest = flat.as_str();
    // Leading casts and unary operators belong to the operand.
    loop {
        rest = rest.trim_start_matches(['*', '&', '-', '~', '!', ' ']);
        match leading_cast(rest) {
            Some((_, after)) => rest = after,
            None => break,
        }
    }
    ['-', '/', '%', '&', '|', '^', '<', '>', '?', ':', ',', '*', '+'].iter().all(|&op| top_level(rest, op).is_empty())
}

/// `X * size`, `size * X` or `X << log2(size)`: the index `X`.
fn scaled(leaf: &str, size: u64) -> Option<String> {
    let leaf = unwrap_parens(leaf);
    for at in top_level(leaf, '*') {
        let (left, right) = (leaf[..at].trim(), leaf[at + 1..].trim());
        if number(right) == Some(size) && operand(left) {
            return Some(unwrap_parens(left).to_string());
        }
        if number(left) == Some(size) && operand(right) {
            return Some(unwrap_parens(right).to_string());
        }
    }
    if let Some(at) = leaf.rfind("<<") {
        let (left, right) = (leaf[..at].trim(), leaf[at + 2..].trim());
        if number(right).is_some_and(|n| n < 8 && 1u64 << n == size) && operand(left) {
            return Some(unwrap_parens(left).to_string());
        }
    }
    None
}

/// The declared type of a parameter or local of the function.
pub(super) fn declared(function: &str, name: &str) -> Option<String> {
    let chars: Vec<char> = function.chars().collect();
    let n: Vec<char> = name.chars().collect();
    for i in 0..chars.len() {
        if !chars[i..].starts_with(&n)
            || (i > 0 && word(chars[i - 1]))
            || chars.get(i + n.len()).is_some_and(|&c| word(c))
        {
            continue;
        }
        let after = chars[i + n.len()..].iter().find(|c| !c.is_whitespace());
        if !matches!(after, Some(';' | ',' | ')' | '=')) {
            continue;
        }
        let mut from = i;
        while from > 0 && (word(chars[from - 1]) || chars[from - 1] == '*' || chars[from - 1].is_whitespace()) {
            from -= 1;
        }
        // Only a declaration starts after `(`, `,`, `;`, `{` or `}` and is nothing but type words.
        if from == 0 || !matches!(chars[from - 1], '(' | ',' | ';' | '{' | '}') {
            continue;
        }
        let kind = squeeze(&text(&chars[from..i]));
        if kind.is_empty() || kind.starts_with('*') || kind.starts_with("return") {
            continue;
        }
        return Some(kind);
    }
    None
}

pub(super) fn base_is_bytes(function: &str, base: &str, cast: &Option<String>) -> bool {
    if let Some(kind) = cast {
        return byte_addressed(kind);
    }
    let base = unwrap_parens(base);
    if base.chars().all(word) {
        return declared(function, base).is_some_and(|kind| byte_addressed(&kind));
    }
    // A loaded value: the type the load reads it as.
    if let Some(rest) = base.strip_prefix('*') {
        if let Some((kind, _)) = leading_cast(rest) {
            return kind.strip_suffix('*').is_some_and(|loaded| byte_addressed(loaded.trim()));
        }
        return false;
    }
    if let Some(rest) = base.strip_prefix("M2C_FIELD(").and_then(|r| r.strip_suffix(')')) {
        let parts = split_at_each(rest, &top_level(rest, ','));
        return parts.len() == 3
            && squeeze(parts[1]).strip_suffix('*').is_some_and(|loaded| byte_addressed(loaded.trim()));
    }
    false
}

/// The base, offset and index of an address read as `element`.
fn analyse(function: &str, expr: &str, element: &str, extra: u64) -> Option<(String, u64, String)> {
    let size = element_size(element)?;
    if size < 2 {
        return analyse_bytes(function, expr, extra);
    }
    let mut found = vec![];
    leaves(expr, None, &mut found)?;
    let (mut base, mut index, mut offset) = (None, None, extra);
    for (leaf, cast) in found {
        if let Some(value) = number(unwrap_parens(&leaf)) {
            offset = offset.checked_add(value)?;
        } else if let Some(x) = scaled(&leaf, size) {
            if index.replace(x).is_some() {
                return None;
            }
        } else if operand(&leaf) && base_is_bytes(function, &leaf, &cast) {
            if base.replace(unwrap_parens(&leaf).to_string()).is_some() {
                return None;
            }
        } else {
            return None;
        }
    }
    if offset % size != 0 || offset > 0x10_0000 {
        return None;
    }
    Some((base?, offset, index?))
}

/// An integer value: a load read as an integer, or a declared integer parameter or local.
fn integer_value(function: &str, leaf: &str) -> bool {
    let whole = |kind: &str| element_size(kind).is_some() && !kind.contains('*') && !matches!(squeeze(kind).as_str(), "f32" | "float");
    let leaf = unwrap_parens(leaf);
    if leaf.chars().all(word) {
        return declared(function, leaf).is_some_and(|kind| whole(&kind));
    }
    if let Some(rest) = leaf.strip_prefix('*') {
        return leading_cast(rest).is_some_and(|(kind, _)| kind.strip_suffix('*').is_some_and(|t| whole(t.trim())));
    }
    if let Some(rest) = leaf.strip_prefix("M2C_FIELD(").and_then(|r| r.strip_suffix(')')) {
        let parts = split_at_each(rest, &top_level(rest, ','));
        return parts.len() == 3 && squeeze(parts[1]).strip_suffix('*').is_some_and(|t| whole(t.trim()));
    }
    false
}

/// Byte elements have no scale to tell the index by: the base is the one byte *pointer*, the index the one other operand,
/// an integer. The member array adds the index to the base's register, where byte arithmetic adds the base to the index's.
fn analyse_bytes(function: &str, expr: &str, extra: u64) -> Option<(String, u64, String)> {
    let mut found = vec![];
    leaves(expr, None, &mut found)?;
    let (mut base, mut index, mut offset) = (None, None, extra);
    for (leaf, cast) in found {
        if let Some(value) = number(unwrap_parens(&leaf)) {
            offset = offset.checked_add(value)?;
            continue;
        }
        if !operand(&leaf) {
            return None;
        }
        let pointer = match &cast {
            Some(kind) => kind.ends_with('*') && byte_addressed(kind),
            None => declared(function, unwrap_parens(&leaf)).is_some_and(|kind| kind.ends_with('*') && byte_addressed(&kind)),
        };
        let slot = if pointer {
            &mut base
        } else if cast.is_none() && integer_value(function, &leaf) {
            &mut index
        } else {
            return None;
        };
        if slot.replace(unwrap_parens(&leaf).to_string()).is_some() {
            return None;
        }
    }
    if offset == 0 || offset > 0x10_0000 {
        return None;
    }
    Some((base?, offset, index?))
}

/// The start of the statement holding `at`.
fn statement_start(clean: &[char], from: usize, at: usize) -> usize {
    let mut depth = 0i32;
    let mut i = at;
    while i > from {
        match clean[i - 1] {
            ')' => depth += 1,
            '(' => depth -= 1,
            ';' | '{' | '}' if depth <= 0 => break,
            _ => {}
        }
        i -= 1;
    }
    while i < at && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn occurrences(s: &[char], name: &str) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    (0..s.len())
        .filter(|&i| {
            s[i..].starts_with(&n) && (i == 0 || !word(s[i - 1])) && !s.get(i + n.len()).is_some_and(|&c| word(c))
        })
        .collect()
}

/// For an address that is a lone local assigned by the statement just before the access, used nowhere else: the
/// assigned expression and the span of the assignment.
fn staged(clean: &[char], opening: usize, end: usize, at: usize, local: &str) -> Option<(String, (usize, usize))> {
    let body = &clean[opening..end];
    let uses = occurrences(body, local);
    // The declaration, the assignment and this access.
    if uses.len() != 3 {
        return None;
    }
    let statement = statement_start(clean, opening + 1, at);
    let head = text(&clean[statement..at]);
    if ["for", "while", "do"].iter().any(|k| head.starts_with(k) && !head[k.len()..].starts_with(word)) {
        return None;
    }
    let mut semi = statement;
    while semi > opening && clean[semi - 1].is_whitespace() {
        semi -= 1;
    }
    if semi == 0 || clean[semi - 1] != ';' {
        return None;
    }
    let previous = statement_start(clean, opening + 1, semi - 1);
    let assignment = text(&clean[previous..semi - 1]);
    let value = assignment.strip_prefix(local)?.trim_start().strip_prefix('=')?;
    if value.starts_with('=') {
        return None;
    }
    // Another call in the accessing statement could change what the address reads.
    let mut stop = at;
    while stop < end && clean[stop] != ';' && clean[stop] != '{' {
        stop += 1;
    }
    let whole: Vec<char> = clean[statement..stop].to_vec();
    for i in 0..whole.len() {
        if whole[i] != '(' {
            continue;
        }
        let mut from = i;
        while from > 0 && whole[from - 1] == ' ' {
            from -= 1;
        }
        let close = from;
        while from > 0 && word(whole[from - 1]) {
            from -= 1;
        }
        if from < close && !matches!(text(&whole[from..close]).as_str(), "if" | "switch" | "return" | "M2C_FIELD") {
            return None;
        }
    }
    Some((value.trim().to_string(), (previous, semi)))
}

fn sites(clean: &[char], opening: usize, end: usize, function: &str) -> Vec<Site> {
    let mut out: Vec<Site> = vec![];
    let macro_name: Vec<char> = "M2C_FIELD(".chars().collect();
    let mut i = opening;
    while i < end {
        let at = i;
        i += 1;
        if clean[at..].starts_with(&macro_name) && !word(clean[at - 1]) {
            let open = at + macro_name.len() - 1;
            let Some(stop) = closing(clean, open) else { continue };
            let inner = text(&clean[open + 1..stop - 1]);
            let parts = split_at_each(&inner, &top_level(&inner, ','));
            if parts.len() != 3 {
                continue;
            }
            let (Some(element), Some(extra)) = (squeeze(parts[1]).strip_suffix('*').map(|t| t.trim().to_string()), number(parts[2]))
            else {
                continue;
            };
            if let Some((base, offset, index)) = analyse(function, parts[0], &element, extra) {
                out.push(Site { start: at, end: stop, staged: None, element, offset, base, index });
                i = stop;
            }
            continue;
        }
        if clean[at] != '*' {
            continue;
        }
        // A dereference, not a product: nothing that ends an operand stands before it.
        let mut before = at;
        while before > opening && clean[before - 1].is_whitespace() {
            before -= 1;
        }
        let last = clean[before - 1];
        if (word(last) && !text(&clean[opening..before]).ends_with("return")) || last == ']' {
            continue;
        }
        let mut open = at + 1;
        while open < end && clean[open].is_whitespace() {
            open += 1;
        }
        if clean.get(open) != Some(&'(') {
            continue;
        }
        let Some(cast_end) = closing(clean, open) else { continue };
        let kind = squeeze(&text(&clean[open + 1..cast_end - 1]));
        let Some(element) = kind.strip_suffix('*').map(|t| t.trim().to_string()) else { continue };
        if element_size(&element).is_none() {
            continue;
        }
        let mut value = cast_end;
        while value < end && clean[value].is_whitespace() {
            value += 1;
        }
        if clean.get(value) != Some(&'(') {
            continue;
        }
        let Some(stop) = closing(clean, value) else { continue };
        let expr = text(&clean[value + 1..stop - 1]);
        let local = unwrap_parens(&expr).to_string();
        let (expr, staging) = if !local.is_empty() && local.chars().all(word) {
            match staged(clean, opening, end, at, &local) {
                Some((value, span)) => (value, Some(span)),
                None => continue,
            }
        } else {
            (expr, None)
        };
        if let Some((base, offset, index)) = analyse(function, &expr, &element, 0) {
            out.push(Site { start: at, end: stop, staged: staging, element, offset, base, index });
            i = stop;
        }
    }
    out
}

fn record(site: &Site) -> (String, String) {
    let tag: String = squeeze(&site.element)
        .chars()
        .map(|c| if c == '*' { 'p' } else if c == ' ' { '_' } else { c })
        .collect();
    let name = format!("__table_{:X}_{tag}", site.offset);
    let pad = if site.offset > 0 { format!("char pad[0x{:X}]; ", site.offset) } else { String::new() };
    let declaration = format!("struct {name} {{ {pad}{} a[1]; }};\n", site.element);
    (name, declaration)
}

fn apply(source: &[char], from: usize, chosen: &[&Site]) -> String {
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut declarations: Vec<String> = vec![];
    let existing = text(source);
    for site in chosen {
        let (name, declaration) = record(site);
        if !existing.contains(&format!("struct {name} {{")) && !declarations.contains(&declaration) {
            declarations.push(declaration);
        }
        edits.push((site.start, site.end, format!("((struct {name} *)({}))->a[{}]", site.base, site.index)));
        if let Some((start, mut stop)) = site.staged {
            while stop < source.len() && source[stop].is_whitespace() {
                stop += 1;
            }
            edits.push((start, stop, String::new()));
        }
    }
    edits.sort_by_key(|e| e.0);
    let mut out = source.to_vec();
    for (start, stop, new) in edits.into_iter().rev() {
        out.splice(start..stop, new.chars());
    }
    // The records go on their own lines above the line that starts the definition.
    let mut line = from;
    while line > 0 && source[line - 1] != '\n' {
        line -= 1;
    }
    out.splice(line..line, declarations.concat().chars());
    text(&out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((from, _)) = super::csource::find(source, name) else {
        return vec![];
    };
    // Index expressions are taken from the comment-blanked text, which also blanks literals: they hold none.
    let function = text(&part.clean[from..part.end]);
    let found = sites(&part.clean, part.opening, part.end, &function);
    let mut choices: Vec<Vec<&Site>> = vec![];
    if found.len() > 1 {
        choices.push(found.iter().collect());
    }
    choices.extend(found.iter().map(|s| vec![s]));
    let mut seen = HashSet::new();
    choices
        .into_iter()
        .map(|chosen| apply(source, from, &chosen))
        .filter(|candidate| seen.insert(candidate.clone()))
        .take(LIMIT)
        .map(|candidate| (cs(FAMILY), cs(&candidate)))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "base_offset_member_index.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn reads_a_staged_address_through_an_array_member() {
        let out = children(
            "s32 f(void *arg0, s32 arg1) {\nchar *addr;\n    void *p;\n    void *o;\n    o = arg0;\naddr = (char *)(arg1 + 0xC + ((*(u8 *)((s8 *)o + 0x23)) * 4));\n\n    p = *(s32 *)(addr);\n    return (s32)p;\n}\n",
        );
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "struct __table_C_s32 { char pad[0xC]; s32 a[1]; };\ns32 f(void *arg0, s32 arg1) {\nchar *addr;\n    void *p;\n    void *o;\n    o = arg0;\np = ((struct __table_C_s32 *)(arg1))->a[*(u8 *)((s8 *)o + 0x23)];\n    return (s32)p;\n}\n"
        );
    }

    #[test]
    fn inline_sums_and_m2c_fields_with_each_site_alone() {
        let out = children(
            "s32 f(u8 *base, s32 i, s32 j) {\n    return M2C_FIELD((base + (i * 4)), s32 *, 0x10) + *(u16 *)(((s8 *)base + (j << 1)) + 8);\n}\n",
        );
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("((struct __table_10_s32 *)(base))->a[i] + ((struct __table_8_u16 *)(base))->a[j]"));
        assert!(out[0].contains("struct __table_8_u16 { char pad[0x8]; u16 a[1]; };"));
        assert!(out[1].contains("->a[i] + *(u16 *)"));
    }

    #[test]
    fn leaves_element_arithmetic_and_reused_addresses_alone() {
        // `words + 4` counts in words, not bytes.
        assert!(children("s32 f(s32 *words, s32 i) {\n    return *(s32 *)(words + 4 + (i * 4));\n}\n").is_empty());
        // The scale is not the element's size.
        assert!(children("s32 f(s32 b, s32 i) {\n    return *(s32 *)(b + 4 + (i * 8));\n}\n").is_empty());
        // The staged address is read again.
        assert!(children(
            "s32 f(s32 b, s32 i) {\n    char *a;\n    a = (char *)(b + 4 + (i * 4));\n    return *(s32 *)(a) + (s32)a;\n}\n"
        )
        .is_empty());
        // A call as the index would be moved.
        assert!(children("s32 f(s32 b) {\n    return *(s32 *)(b + 4 + (g() * 4));\n}\n").is_empty());
        // A product is not a dereference.
        assert!(children("s32 f(s32 b, s32 i) {\n    return i * (b + 4);\n}\n").is_empty());
    }

    #[test]
    fn byte_elements_take_the_byte_pointer_as_the_base() {
        let out = children("void f(u8 *m) {\n    *(s8 *)(m + 0xDA7 + *(s8 *)(m + 0xD39)) ^= 1;\n}\n");
        assert!(out[0].contains("((struct __table_DA7_s8 *)(m))->a[*(s8 *)(m + 0xD39)] ^= 1;"), "{out:?}");
        // Two pointers, or a plain integer base: nothing tells which is which.
        assert!(children("s8 f(u8 *a, u8 *b) {\n    return *(s8 *)(a + 4 + b);\n}\n").is_empty());
        assert!(children("s8 f(s32 a, s32 i) {\n    return *(s8 *)(a + 4 + i);\n}\n").is_empty());
    }
}
