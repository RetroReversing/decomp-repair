//! Rust-only repair: two frame addresses held in swapped registers, read from the measured difference.
//!
//! In an N64 SN64 GCC 2.8.1 `-O2` game many open near-misses differ only by register rows that form one closed
//! two-register swap, and the swap's anchor is a pair of frame addresses: the target computes
//! `addiu $s0,$sp,0x28` / `addiu $s1,$sp,0x2c` where the candidate has the same two instructions with `$s0` and `$s1`
//! exchanged. GCC numbers pseudos in the order the RTL creates them and global allocation hands out the callee-saved
//! registers by priority, ties broken by pseudo number, so the address that should get the first register has to be
//! created first: by the pointer local declared or assigned first, or, with no pointer local, by the frame local
//! declared first.
//!
//! The blind `local_declaration_order` tries every adjacent declaration pair; this reads which two frame addresses the
//! swap is about (`$sp` offsets, m2c's `spNN` names) and offers only those: the two pointer locals' declarations
//! swapped, their two adjacent assignments swapped, or the two frame locals' declarations swapped.
use super::integer_repair_support::view;
use super::wave6m_util::decode_rows;
use super::RustRepairMeta;
use std::collections::BTreeMap;

const FAMILY: &str = "measured_frame_address_register_swap";
type Text = Vec<char>;
type Row = (Text, Text, Text);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows"],
    order: 118,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn registers(line: &str) -> Vec<String> {
    let mut out = vec![];
    let b: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '$' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_alphanumeric() {
                j += 1;
            }
            out.push(b[i..j].iter().collect());
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn normalised(line: &str) -> String {
    let mut out = String::new();
    let b: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '$' {
            out.push_str("$r");
            i += 1;
            while i < b.len() && b[i].is_ascii_alphanumeric() {
                i += 1;
            }
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The two-register swaps the register rows agree on: `(a, b)` where every register row maps target `a` to candidate
/// `b` and `b` to `a`, with at least two rows of evidence and no row mapping either elsewhere.
fn swaps(rows: &[Row]) -> Vec<(String, String)> {
    let mut seen: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for (marker, target, candidate) in rows {
        if marker.as_slice() != ['r'] {
            continue;
        }
        let (t, c) = (st(target), st(candidate));
        if normalised(&t) != normalised(&c) {
            continue;
        }
        let (a, b) = (registers(&t), registers(&c));
        if a.len() != b.len() {
            continue;
        }
        for (x, y) in a.into_iter().zip(b) {
            *seen.entry(x).or_default().entry(y).or_default() += 1;
        }
    }
    let single = |x: &str| -> Option<(String, usize)> {
        let to = seen.get(x)?;
        let moved: Vec<_> = to.iter().filter(|(y, _)| y.as_str() != x).collect();
        (moved.len() == 1).then(|| (moved[0].0.clone(), *moved[0].1))
    };
    let mut out = vec![];
    for x in seen.keys() {
        let Some((y, n)) = single(x) else { continue };
        if x < &y && single(&y).is_some_and(|(back, m)| &back == x && n + m >= 2) {
            out.push((x.clone(), y));
        }
    }
    out
}

/// `addiu $reg, $sp, N` -> (reg, N).
fn frame_address(line: &str) -> Option<(String, u64)> {
    let rest = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let rest = rest.strip_prefix("addiu ")?;
    let parts: Vec<&str> = rest.split(',').map(str::trim).collect();
    if parts.len() != 3 || parts[1] != "$sp" {
        return None;
    }
    let n = parts[2];
    let value = match n.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16).ok()?,
        None => n.parse().ok()?,
    };
    Some((parts[0].to_string(), value))
}

/// The frame offset each of the two swapped registers is set to in the candidate.
fn anchors(rows: &[Row], a: &str, b: &str) -> Option<(u64, u64)> {
    let mut found: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for (_, _, candidate) in rows {
        if let Some((reg, n)) = frame_address(&st(candidate)) {
            found.entry(reg).or_default().push(n);
        }
    }
    let one = |r: &str| match found.get(r).map(Vec::as_slice) {
        Some([n]) => Some(*n),
        _ => None,
    };
    let (x, y) = (one(a)?, one(b)?);
    (x != y).then_some((x, y))
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The m2c name of the frame local at `offset` as the body spells it (`sp28`, `sp2C`, `sp2c`), if it occurs.
fn frame_name(body: &str, offset: u64) -> Option<String> {
    [format!("sp{offset:X}"), format!("sp{offset:x}")]
        .into_iter()
        .find(|n| word_at(body, n).is_some())
}

fn word_at(text: &str, word: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let before = text[..at].chars().next_back().is_some_and(is_ident);
        let after = text[at + word.len()..].chars().next().is_some_and(is_ident);
        if !before && !after {
            return Some(at);
        }
        from = at + word.len();
    }
    None
}

/// Lines of the body as (start, end) byte spans into `body`, the newline included.
fn lines(body: &str) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut start = 0;
    for (i, c) in body.char_indices() {
        if c == '\n' {
            out.push((start, i + 1));
            start = i + 1;
        }
    }
    if start < body.len() {
        out.push((start, body.len()));
    }
    out
}

/// The single line declaring `name` alone (`T name;`, `T *name;`, `T name[4];`, no initializer, no commas).
fn declaration(body: &str, name: &str) -> Option<(usize, usize)> {
    let mut hits = lines(body).into_iter().filter(|&(s, e)| {
        let line = body[s..e].trim();
        let Some(stem) = line.strip_suffix(';') else { return false };
        if stem.contains(['=', ',', '(']) || stem.starts_with("return") {
            return false;
        }
        let stem = stem.split('[').next().unwrap_or("").trim_end();
        stem.ends_with(name)
            && stem.len() > name.len()
            && !is_ident(stem[..stem.len() - name.len()].chars().next_back().unwrap_or(' '))
            && stem[..stem.len() - name.len()].trim().len() > 0
    });
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

/// The single statement line `p = &spNN;` (or with a cast) assigning the frame address to a pointer local.
fn address_assignment(body: &str, frame: &str) -> Option<(String, (usize, usize))> {
    let mut hits = vec![];
    for (s, e) in lines(body) {
        let line = body[s..e].trim();
        let Some(stem) = line.strip_suffix(';') else { continue };
        let Some((left, right)) = stem.split_once('=') else { continue };
        let (left, right) = (left.trim(), right.trim());
        if !left.chars().all(is_ident) || left.is_empty() || right.contains('=') {
            continue;
        }
        let right = right.trim_start_matches(|c: char| c != '&');
        if right.strip_prefix('&').map(str::trim) == Some(frame) {
            hits.push((left.to_string(), (s, e)));
        }
    }
    (hits.len() == 1).then(|| hits.remove(0))
}

fn swap_spans(text: &str, a: (usize, usize), b: (usize, usize)) -> Option<String> {
    let (first, second) = if a.0 < b.0 { (a, b) } else { (b, a) };
    if first.1 > second.0 {
        return None;
    }
    Some(format!(
        "{}{}{}{}{}",
        &text[..first.0],
        &text[second.0..second.1],
        &text[first.1..second.0],
        &text[first.0..first.1],
        &text[second.1..]
    ))
}

fn adjacent(body: &str, a: (usize, usize), b: (usize, usize)) -> bool {
    let (first, second) = if a.0 < b.0 { (a, b) } else { (b, a) };
    body[first.1..second.0].trim().is_empty()
}

pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let (open, close) = (part.opening + 1, part.end.saturating_sub(1));
    if open >= close || close > source.len() {
        return vec![];
    }
    let before: String = source[..open].iter().collect();
    let body: String = source[open..close].iter().collect();
    let after: String = source[close..].iter().collect();
    if body.contains('#') {
        return vec![];
    }
    let mut bodies: Vec<String> = vec![];
    for (a, b) in swaps(rows) {
        let Some((x, y)) = anchors(rows, &a, &b) else { continue };
        let (Some(fx), Some(fy)) = (frame_name(&body, x), frame_name(&body, y)) else {
            continue;
        };
        // The pointer locals that carry the two addresses: their declarations, then their assignments.
        if let (Some((px, ax)), Some((py, ay))) =
            (address_assignment(&body, &fx), address_assignment(&body, &fy))
        {
            if px != py {
                if let (Some(dx), Some(dy)) = (declaration(&body, &px), declaration(&body, &py)) {
                    bodies.extend(swap_spans(&body, dx, dy));
                }
                if adjacent(&body, ax, ay) {
                    bodies.extend(swap_spans(&body, ax, ay));
                }
            }
        }
        // The frame locals themselves, for addresses passed straight to calls.
        if let (Some(dx), Some(dy)) = (declaration(&body, &fx), declaration(&body, &fy)) {
            bodies.extend(swap_spans(&body, dx, dy));
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for b in bodies {
        let text: Text = format!("{before}{b}{after}").chars().collect();
        if text != source && !out.iter().any(|(_, s)| *s == text) {
            out.push((FAMILY.chars().collect(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "measured_frame_address_register_swap.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &decode_rows(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Text {
        s.chars().collect()
    }

    fn row(m: &str, t: &str, k: &str) -> Row {
        (c(m), c(t), c(k))
    }

    fn swapped_rows() -> Vec<Row> {
        vec![
            row("r", "addiu $s0, $sp, 0x2c", "addiu $s1, $sp, 0x2c"),
            row("r", "addiu $s1, $sp, 0x28", "addiu $s0, $sp, 0x28"),
            row(" ", "jal func_80001000", "jal func_80001000"),
            row("r", "move $a0, $s0", "move $a0, $s1"),
            row("r", "move $a1, $s1", "move $a1, $s0"),
        ]
    }

    fn results(source: &str, rows: &[Row]) -> Vec<String> {
        variants(&c(source), &c("func"), rows)
            .into_iter()
            .map(|(f, s)| {
                assert_eq!(st(&f), FAMILY);
                st(&s)
            })
            .collect()
    }

    #[test]
    fn swaps_pointer_declarations_and_assignments() {
        let source = "void func(void) {\n    s32 sp28;\n    s32 sp2C;\n    s32 *a;\n    s32 *b;\n\n    a = &sp28;\n    b = &sp2C;\n    func_80001000(a, b);\n    func_80001000(b, a);\n}\n";
        let out = results(source, &swapped_rows());
        assert!(out.iter().any(|s| s.contains("    s32 *b;\n    s32 *a;\n")));
        assert!(out.iter().any(|s| s.contains("    b = &sp2C;\n    a = &sp28;\n")));
        assert!(out.iter().any(|s| s.contains("    s32 sp2C;\n    s32 sp28;\n")));
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn swaps_frame_locals_when_addresses_are_used_directly() {
        let source = "void func(void) {\n    u8 sp28[4];\n    s32 sp2C;\n\n    func_80001000(&sp28, &sp2C);\n}\n";
        let out = results(source, &swapped_rows());
        assert_eq!(out, vec![source.replace("    u8 sp28[4];\n    s32 sp2C;\n", "    s32 sp2C;\n    u8 sp28[4];\n")]);
    }

    #[test]
    fn ignores_incoherent_or_unanchored_differences() {
        let source = "void func(void) {\n    s32 sp28;\n    s32 sp2C;\n\n    func_80001000(&sp28, &sp2C);\n}\n";
        // $s0 maps to two different registers: not one swap.
        let mut rows = swapped_rows();
        rows.push(row("r", "move $a2, $s0", "move $a2, $s2"));
        assert!(results(source, &rows).is_empty());
        // A coherent v0/v1 swap with no frame address to anchor it offers nothing.
        let rows = vec![
            row("r", "srav $v0, $a1, $a2", "srav $v1, $a1, $a2"),
            row("r", "lw $v1, 4($a3)", "lw $v0, 4($a3)"),
        ];
        assert!(results(source, &rows).is_empty());
        assert!(results(source, &[]).is_empty());
    }

    #[test]
    fn reads_the_swap_from_register_rows() {
        assert_eq!(swaps(&swapped_rows()), vec![("$s0".to_string(), "$s1".to_string())]);
    }

    #[test]
    fn dispatch_answers_its_own_name_only() {
        assert!(dispatch("other.variants", &[]).is_none());
    }
}
