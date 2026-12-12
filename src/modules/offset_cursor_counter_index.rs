//! Rust-only repair: byte-offset cursors stepped beside a loop counter, read through a byte pointer, written as indexes
//! of the counter into the array they walk.
//!
//! ```text
//! {                                                    {
//!     u8 *b = (u8 *)&tbl;
//!     s32 xo = 0x12 * (s32)sizeof(P);
//!     s32 yo = xo + (s32)sizeof(s16);
//!     for (i = 0x12; i >= 0; i--, xo -= (s32)sizeof(P),      for (i = 0x12; i >= 0; i--) {
//!              yo -= (s32)sizeof(P)) {         ->              x = ((s16 *)&tbl)[i * (s32)sizeof(P) / (s32)sizeof(s16)];
//!         x = *(s16 *)(b + xo);                                y = ((s16 *)&tbl)[(i * (s32)sizeof(P) + (s32)sizeof(s16)) / (s32)sizeof(s16)];
//!         y = *(s16 *)(b + yo);
//! ```
//!
//! The case (SN GCC 2.7.2, `-O2`, a 1,016-instruction N64 menu-drawing function, 582 -> 557): an icon loop that reads
//! each icon's x and y. With the cursors, loop.c reduces each to its own induction variable and keeps the byte pointer
//! in a register of its own; indexed off the counter, strength reduction makes the two address givs the target has, and
//! the y load moves to the register the target uses. `*(s16 *)(b + i * 4)` through the byte pointer local scored far
//! worse (5341): the base must be the array itself, so the pointer local goes when it only feeds these reads.
//!
//! Offered for `for (i = N; ...; i--, o -= X, ...)` (or `i++` with `o += X`) whose cursors are declared in the same
//! block before the loop as `s32 o = N * X;`, `s32 o = N * X + C;` or `s32 o = o2 + C;` (`o2` another such cursor),
//! are read in the body only as `*(T *)(b + o)`, and are not mentioned after the loop. The index divides the byte offset
//! by `sizeof(T)`, which is exact when the reads were aligned, as reads of `T` are. Variants: the array itself as the
//! base (when `b` is a block local `u8 *b = (u8 *)&g;` that only these reads use), then `b` kept.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::update_chain_block_local::{is_ident, matching, mentions, s};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "offset_cursor_counter_index",
    families: &["offset_cursor_counter_index"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "offset_cursor_counter_index";

type Text = Vec<char>;

fn norm(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Split `t` at top-level commas.
fn split_commas(t: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut start) = (0, 0);
    for (k, &c) in t.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push((start, k));
                start = k + 1;
            }
            _ => {}
        }
    }
    out.push((start, t.len()));
    out
}

struct Cursor {
    name: String,
    decl: (usize, usize), // the declaration line
    offset: String,       // the byte offset written off the counter
}

/// The declaration `s32 o = init;` of `o` in `clean[lo..hi]` on its own line: (line span, init).
fn declaration(clean: &[char], o: &str, lo: usize, hi: usize) -> Option<((usize, usize), String)> {
    let text = s(&clean[lo..hi]);
    for (line_off, line) in line_spans(&text) {
        let l = &text[line_off..line_off + line];
        let t = l.trim();
        for ty in ["s32 ", "int ", "u32 ", "unsigned int "] {
            if let Some(rest) = t.strip_prefix(ty) {
                let rest = rest.trim_start();
                if let Some(r) = rest.strip_prefix(o) {
                    let r = r.trim_start();
                    if let Some(init) = r.strip_prefix('=') {
                        if let Some(init) = init.trim().strip_suffix(';') {
                            let a = lo + text[..line_off].chars().count();
                            let b = a + l.chars().count() + 1;
                            return Some(((a, b.min(hi)), init.trim().to_string()));
                        }
                    }
                }
            }
        }
    }
    None
}

fn line_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut start = 0;
    for (k, c) in text.char_indices() {
        if c == '\n' {
            out.push((start, k - start));
            start = k + 1;
        }
    }
    out.push((start, text.len() - start));
    out
}

/// `*(T *)(b + o)` reads of `o` in `clean[lo..hi]`: (span, T, b).
fn reads(clean: &[char], o: &str, lo: usize, hi: usize) -> Option<Vec<((usize, usize), String, String)>> {
    let mut out = vec![];
    for p in mentions(clean, &cs(o), lo, hi) {
        // walk back over `b + ` to `(`, then the cast, then `*`
        let before = s(&clean[lo..p]);
        let t = before.trim_end();
        let t = t.strip_suffix('+')?.trim_end();
        let b_len = t.chars().rev().take_while(|c| is_ident(*c)).count();
        if b_len == 0 {
            return None;
        }
        let b: String = t.chars().skip(t.chars().count() - b_len).collect();
        let t = t[..t.len() - b.len()].trim_end();
        let t = t.strip_suffix('(')?.trim_end();
        let t = t.strip_suffix(')')?;
        let cast_open = t.rfind('(')?;
        let cast = t[cast_open + 1..].trim();
        let ty = cast.strip_suffix('*')?.trim().to_string();
        if ty.is_empty() || !ty.chars().all(|c| is_ident(c) || c == ' ') {
            return None;
        }
        let t2 = t[..cast_open].trim_end();
        let star = t2.strip_suffix('*')?;
        let start = lo + star.chars().count();
        // after `o`: `)`
        let mut k = p + o.chars().count();
        while k < hi && clean[k].is_whitespace() {
            k += 1;
        }
        if k >= hi || clean[k] != ')' {
            return None;
        }
        out.push(((start, k + 1), ty, b));
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let mut out: Vec<Text> = vec![];
    for f in mentions(clean, &cs("for"), lo, hi) {
        let mut k = f + 3;
        while k < hi && clean[k].is_whitespace() {
            k += 1;
        }
        if k >= hi || clean[k] != '(' {
            continue;
        }
        let Some(hclose) = matching(clean, k) else { continue };
        let header = &clean[k + 1..hclose];
        let parts: Vec<(usize, usize)> = {
            let mut v = vec![];
            let (mut depth, mut start) = (0, 0);
            for (j, &c) in header.iter().enumerate() {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    ';' if depth == 0 => {
                        v.push((start, j));
                        start = j + 1;
                    }
                    _ => {}
                }
            }
            v.push((start, header.len()));
            v
        };
        if parts.len() != 3 {
            continue;
        }
        let init = s(&header[parts[0].0..parts[0].1]);
        let Some((counter, n)) = init.split_once('=') else { continue };
        let (counter, n) = (counter.trim().to_string(), n.trim().to_string());
        if counter.is_empty() || !counter.chars().all(is_ident) || n.is_empty() {
            continue;
        }
        let incr_base = k + 1 + parts[2].0;
        let incr = &header[parts[2].0..parts[2].1];
        let pieces = split_commas(incr);
        let mut down = None;
        let mut steps: Vec<(String, String, (usize, usize))> = vec![];
        let mut ok = true;
        for &(a, b) in &pieces {
            let p = norm(&s(&incr[a..b]));
            if [format!("{counter}--"), format!("--{counter}"), format!("{counter} -= 1")].contains(&p) {
                down = Some(true);
            } else if [format!("{counter}++"), format!("++{counter}"), format!("{counter} += 1")].contains(&p) {
                down = Some(false);
            } else if let Some((o, x)) = p.split_once(" -= ").map(|(o, x)| (o, x, true)).or(p.split_once(" += ").map(|(o, x)| (o, x, false))).map(|(o, x, dn)| ((o.to_string(), dn), x.to_string())) {
                steps.push((o.0.clone(), format!("{}{}", if o.1 { "-" } else { "+" }, x), (incr_base + a, incr_base + b)));
            } else {
                ok = false;
            }
        }
        let Some(down) = down else { continue };
        if !ok || steps.is_empty() {
            continue;
        }
        // the block holding the loop
        let opens = super::update_chain_block_local::enclosing(clean, lo - 1, f);
        let Some(&bopen) = opens.first() else { continue };
        let Some(bclose) = matching(clean, bopen) else { continue };
        // the loop's body
        let mut bk = hclose + 1;
        while bk < hi && clean[bk].is_whitespace() {
            bk += 1;
        }
        if bk >= hi || clean[bk] != '{' {
            continue;
        }
        let Some(body_close) = matching(clean, bk) else { continue };
        let mut cursors: Vec<Cursor> = vec![];
        let mut good = true;
        for (o, step, _) in &steps {
            if !o.chars().all(is_ident) {
                good = false;
                break;
            }
            let sign_ok = step.starts_with(if down { '-' } else { '+' });
            let x = norm(&step[1..]);
            let Some((decl, init)) = declaration(clean, o, bopen + 1, f) else {
                good = false;
                break;
            };
            let init = norm(&init);
            let base = format!("{} * {x}", norm(&n));
            let offset = if init == base {
                Some(format!("{counter} * {x}"))
            } else if let Some(c) = init.strip_prefix(&format!("{base} + ")) {
                Some(format!("{counter} * {x} + {c}"))
            } else if let Some((o2, c)) = init.split_once(" + ") {
                cursors.iter().find(|cu| cu.name == o2).map(|cu| format!("{} + {c}", cu.offset))
            } else {
                None
            };
            let Some(offset) = offset.filter(|_| sign_ok) else {
                good = false;
                break;
            };
            // never mentioned after the loop (the exact count of mentions is checked with the reads below)
            if !mentions(clean, &cs(o), body_close, bclose).is_empty() {
                good = false;
                break;
            }
            cursors.push(Cursor { name: o.clone(), decl, offset });
        }
        if !good || cursors.len() != steps.len() {
            continue;
        }
        // every mention of each cursor: its declaration, another cursor's initializer, the step, the reads
        let mut read_edits: Vec<((usize, usize), String, String, String)> = vec![];
        for cu in &cursors {
            let Some(rs) = reads(clean, &cu.name, bk, body_close) else {
                good = false;
                break;
            };
            let all = mentions(clean, &cs(&cu.name), bopen, bclose).len();
            let in_inits = cursors.iter().filter(|c2| c2.name != cu.name && mentions(clean, &cs(&cu.name), c2.decl.0, c2.decl.1).len() == 1).count();
            if all != 2 + rs.len() + in_inits {
                good = false;
                break;
            }
            for (span, ty, b) in rs {
                read_edits.push((span, ty, b, cu.offset.clone()));
            }
        }
        if !good || read_edits.is_empty() {
            continue;
        }
        // the byte pointer local, when it only feeds these reads
        let bases: Vec<String> = read_edits.iter().map(|r| r.2.clone()).collect();
        let one_base = bases.iter().all(|b| *b == bases[0]);
        let mut global: Option<(String, (usize, usize))> = None;
        if one_base {
            let b = &bases[0];
            if let Some((decl, init)) = pointer_decl(clean, b, bopen + 1, f) {
                let uses = mentions(clean, &cs(b), lo, hi).len();
                if uses == 1 + read_edits.len() {
                    global = Some((init, decl));
                }
            }
        }
        let mut base_edits: Vec<Edit> = cursors.iter().map(|c| (c.decl.0, c.decl.1, vec![])).collect();
        // the increment keeps only the counter's own step
        let counter_piece = pieces
            .iter()
            .map(|&(a, b)| s(&incr[a..b]).trim().to_string())
            .find(|p| !steps.iter().any(|(o, _, _)| p.starts_with(o.as_str())))
            .unwrap_or_default();
        base_edits.push((incr_base, k + 1 + parts[2].1, cs(&format!(" {counter_piece}"))));
        let mut choices: Vec<Option<(String, (usize, usize))>> = vec![];
        if global.is_some() {
            choices.push(global.clone());
        }
        choices.push(None);
        for choice in choices {
            let mut edits = base_edits.clone();
            if let Some((_, decl)) = &choice {
                edits.push((decl.0, decl.1, vec![]));
            }
            for (span, ty, b, offset) in &read_edits {
                let base = match &choice {
                    Some((g, _)) => g.clone(),
                    None => b.clone(),
                };
                let size = format!("(s32)sizeof({ty})");
                let index = if offset.contains(" + ") { format!("({offset}) / {size}") } else { format!("{offset} / {size}") };
                edits.push((span.0, span.1, cs(&format!("(({ty} *){base})[{index}]"))));
            }
            out.push(edit(source, &edits));
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(4)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

/// `u8 *b = (u8 *)&g;` (or `(u8 *)g`) on its own line in `clean[lo..hi]`: (line span, `&g` or `g`).
fn pointer_decl(clean: &[char], b: &str, lo: usize, hi: usize) -> Option<((usize, usize), String)> {
    let text = s(&clean[lo..hi]);
    for (line_off, line) in line_spans(&text) {
        let l = &text[line_off..line_off + line];
        let t = norm(l);
        for ty in ["u8", "s8", "char", "unsigned char"] {
            let head = format!("{ty} *{b} = ({ty} *)");
            if let Some(rest) = t.strip_prefix(&head) {
                let g = rest.strip_suffix(';')?.trim().to_string();
                let bare = g.strip_prefix('&').unwrap_or(&g).trim();
                if !bare.is_empty() && bare.chars().all(is_ident) {
                    let a = lo + text[..line_off].chars().count();
                    let b2 = a + l.chars().count() + 1;
                    return Some(((a, b2.min(hi)), g));
                }
            }
        }
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "offset_cursor_counter_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 scroll) {\n    s32 i;\n    s32 x;\n    s32 y;\n    {\n        u8 *b = (u8 *)&D_tbl;\n        s32 xo = 0x12 * (s32)sizeof(P);\n        s32 yo = xo + (s32)sizeof(s16);\n\n        for (i = 0x12; i >= 0; i--, xo -= (s32)sizeof(P), yo -= (s32)sizeof(P)) {\n            x = *(s16 *)(b + xo) + scroll;\n            y = *(s16 *)(b + yo);\n            g(x, y);\n        }\n    }\n}\n";

    #[test]
    fn indexes_the_array_off_the_counter() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 2, "{res:?}");
        let t = s(&res[0].1);
        assert!(t.contains("for (i = 0x12; i >= 0; i--) {"), "{t}");
        assert!(t.contains("x = ((s16 *)&D_tbl)[i * (s32)sizeof(P) / (s32)sizeof(s16)] + scroll;"), "{t}");
        assert!(t.contains("y = ((s16 *)&D_tbl)[(i * (s32)sizeof(P) + (s32)sizeof(s16)) / (s32)sizeof(s16)];"), "{t}");
        assert!(!t.contains("xo") && !t.contains("u8 *b"), "{t}");
        // the second keeps the byte pointer
        let kept = s(&res[1].1);
        assert!(kept.contains("u8 *b = (u8 *)&D_tbl;") && kept.contains("((s16 *)b)[i * (s32)sizeof(P) / (s32)sizeof(s16)]"), "{kept}");
    }

    #[test]
    fn leaves_a_cursor_read_after_the_loop_or_stepped_the_wrong_way() {
        let after = SRC.replace("            g(x, y);\n        }\n", "            g(x, y);\n        }\n        g(xo, 0);\n");
        assert!(variants(&cs(&after), &cs("f")).is_empty());
        let up = SRC.replace("xo -= (s32)sizeof(P)", "xo += (s32)sizeof(P)");
        assert!(variants(&cs(&up), &cs("f")).is_empty());
        let other = SRC.replace("g(x, y);", "g(x, yo);");
        assert!(variants(&cs(&other), &cs("f")).is_empty());
    }
}
