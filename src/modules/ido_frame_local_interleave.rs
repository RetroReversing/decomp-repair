//! Rust-only repair: the plain (non-`register`) locals of an IDO function declared among its `register` locals, in
//! every order and placement, all of them moved at once, nearest their first use first.
//!
//! ```text
//! s32 f(void *a) {                       s32 f(void *a) {
//!     register void *p;                      register void *p;
//!     register s32 i;                        register s32 i;
//!     register void *c;                      register void *c;
//!     register s32 n;            ->          Pos q;
//!     register void *d;                      register s32 n;
//!     Pos r;                                 register void *d;
//!     Pos q;                                 Pos r;
//!     ...                                    ...
//! ```
//!
//! Why (N64 IDO 5.3 `-O1 -mips1 -G 0`, a 224-instruction puzzle-board neighbour check with eight `register` locals and
//! two 2-byte `Pos` records copied out of a piece in two loops): at `-O1` every declared local, `register` ones too,
//! gets a frame home laid out top-down in declaration order (docs/learnings, `ido_sp_frame_gaps`). m2c declares the
//! address-taken records after all the register locals, so both sit at the bottom of the frame (0x38, 0x3C) where
//! the target has one at 0x50 and the other at 0x3C: each record was declared right after the register locals of the
//! loop that uses it. Moving one record alone scored the same or worse (164, 173), both together 164 -> 155 (and
//! 9 -> 0 after `scaled_byte_offset_subscript`). Earlier agents padded the frame (`s32 pad[N]`), which only moves the
//! whole block. `ido_sp_declaration_order` needs m2c's `spXX` names, `stack_record_declaration_sites` a recovered
//! argument record, and `byte_spill_declaration_order` swaps one pair: none places several plain locals among the
//! register ones together.
//!
//! Children: for 1-3 plain single-declarator locals and at least one `register` local in the leading declarations,
//! each order and placement of the plain ones in the gaps between the register lines, the original skipped, at most
//! `LIMIT`. Ranked by how far each plain local lands from its first use: its gap `f` counts the register locals the
//! body names before it, and gaps `f` and `f + 1` cost nothing (both records of the case above went to `f + 1`: just
//! after the register local their loop assigns from them); then placements that keep the plain locals apart. Hypothesis (IDO is proprietary): the homes follow declaration order at `-O2` too,
//! for the locals that stay in memory; the judge decides.
use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_frame_local_interleave";
const LIMIT: usize = 48;
const MAX_PLAIN: usize = 3;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_register(line: &str) -> bool {
    line.trim_start().starts_with("register ")
}

/// A plain local this family may move: one declarator, not `register`, `static` or `extern`.
fn is_plain(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty()
        && !t.contains(',')
        && !is_register(line)
        && !t.starts_with("static ")
        && !t.starts_with("extern ")
}

/// Every order of `0..k`.
fn orders(k: usize) -> Vec<Vec<usize>> {
    if k == 0 {
        return vec![vec![]];
    }
    let mut out = vec![];
    for rest in orders(k - 1) {
        for at in 0..=rest.len() {
            let mut o = rest.clone();
            o.insert(at, k - 1);
            out.push(o);
        }
    }
    out
}

/// Position of the first whole-word use of `word` in `text`.
fn first_use(text: &str, word: &str) -> usize {
    let bytes = text.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut from = 0;
    while let Some(k) = text[from..].find(word) {
        let at = from + k;
        let after = at + word.len();
        if (at == 0 || !ident(bytes[at - 1])) && (after >= bytes.len() || !ident(bytes[after])) {
            return at;
        }
        from = at + 1;
    }
    usize::MAX
}

/// The declared name of a one-declarator line: the last identifier before `;` or `[`.
fn declared_name(line: &str) -> String {
    let t = line.trim().trim_end_matches(';');
    let t = t.split('[').next().unwrap_or(t);
    t.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).find(|w| !w.is_empty()).unwrap_or("").to_string()
}

/// Every nondecreasing sequence of `k` gap numbers in `0..=gaps`.
fn placements(k: usize, gaps: usize) -> Vec<Vec<usize>> {
    let mut out = vec![];
    let mut cur = vec![0usize; k];
    loop {
        out.push(cur.clone());
        // Next nondecreasing sequence.
        let mut i = k;
        loop {
            if i == 0 {
                return out;
            }
            i -= 1;
            if cur[i] < gaps {
                cur[i] += 1;
                for j in i + 1..k {
                    cur[j] = cur[i];
                }
                break;
            }
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let body: String = source[start..end].iter().collect();
    let Some((lines, a, b)) = declaration_block(&body) else { return vec![] };
    let decls: Vec<&String> = lines[a..b].iter().filter(|l| !l.trim().is_empty()).collect();
    let registers: Vec<&String> = decls.iter().copied().filter(|l| is_register(l)).collect();
    let plain: Vec<&String> = decls.iter().copied().filter(|l| !is_register(l)).collect();
    if registers.is_empty() || plain.is_empty() || plain.len() > MAX_PLAIN || !plain.iter().all(|l| is_plain(l)) {
        return vec![];
    }
    let rest: String = lines[b..].concat();
    let uses: Vec<usize> = registers.iter().map(|l| first_use(&rest, &declared_name(l))).collect();
    // The gap of each plain local's first use: the register locals named before it.
    let home: Vec<usize> = plain
        .iter()
        .map(|l| {
            let at = first_use(&rest, &declared_name(l));
            uses.iter().filter(|&&u| u < at).count()
        })
        .collect();
    let mut ranked: Vec<(Vec<usize>, Vec<usize>)> = vec![];
    for order in orders(plain.len()) {
        for placement in placements(plain.len(), registers.len()) {
            ranked.push((order.clone(), placement));
        }
    }
    ranked.sort_by_key(|(order, placement)| {
        let distance: usize = order
            .iter()
            .zip(placement)
            .map(|(&local, &gap)| {
                let f = home[local];
                if gap == f || gap == f + 1 { 0 } else if gap < f { f - gap } else { gap - f - 1 }
            })
            .sum();
        let together = placement.windows(2).filter(|w| w[0] == w[1]).count();
        (distance, together)
    });
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (order, placement) in ranked {
        let mut block: Vec<String> = vec![];
        let mut next = 0;
        for gap in 0..=registers.len() {
            while next < plain.len() && placement[next] == gap {
                block.push(plain[order[next]].clone());
                next += 1;
            }
            if gap < registers.len() {
                block.push(registers[gap].clone());
            }
        }
        let mut text: String = lines[..a].concat();
        text.push_str(&block.concat());
        text.push_str(&lines[b..].concat());
        let mut child: Vec<char> = source[..start].to_vec();
        child.extend(text.chars());
        child.extend_from_slice(&source[end..]);
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
            if out.len() == LIMIT {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function] = args else { return None };
    if name != "ido_frame_local_interleave.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(function)), |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 f(void *arg0) {\n    register void *var_s0;\n    register s32 var_s1;\n    register void *temp_s2;\n    register s32 var_s3;\n    register u8 temp_s4;\n    register s32 var_s5;\n    register void *temp_s6;\n    register void *var_s7;\n    Pos sp2;\n    Pos sp1;\n\n    var_s0 = *(void **)arg0;\n    for (var_s1 = 0; var_s1 < 4; var_s1++) {\n        sp1 = *(Pos *)((char *)var_s0 + var_s1 * 2);\n        temp_s2 = g(sp1.x, sp1.y);\n    }\n    var_s3 = 0;\n    temp_s4 = h(var_s0);\n    for (var_s5 = 0; var_s5 < 4; var_s5++) {\n        sp2 = *(Pos *)((char *)var_s0 + var_s5 * 2);\n        temp_s6 = g(sp2.x, sp2.y);\n        var_s3 += *(u8 *)temp_s6 != temp_s4;\n    }\n    var_s7 = h(var_s0);\n    return var_s3 + g(var_s7, 0);\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn places_both_records_beside_their_loops_register_locals() {
        // The order that matched: sp1 after temp_s2, sp2 after temp_s6, among the first few children.
        let out = children(SOURCE);
        let want = "    register void *temp_s2;\n    Pos sp1;\n    register s32 var_s3;\n    register u8 temp_s4;\n    register s32 var_s5;\n    register void *temp_s6;\n    Pos sp2;\n    register void *var_s7;\n";
        let at = out.iter().position(|c| c.contains(want));
        assert!(at.is_some_and(|k| k < 4), "{at:?} of {}", out.len());
        assert!(out.len() <= LIMIT);
        assert!(!out.iter().any(|c| c == SOURCE));
    }

    #[test]
    fn placements_are_combinations_with_repetition() {
        assert_eq!(placements(2, 2).len(), 6);
        assert_eq!(placements(1, 8).len(), 9);
        assert_eq!(orders(3).len(), 6);
        assert_eq!(declared_name("    Pos sp1;\n"), "sp1");
        assert_eq!(declared_name("    u8 buf[4];\n"), "buf");
    }

    #[test]
    fn needs_register_locals_and_few_plain_ones() {
        assert!(children("s32 f(void) {\n    s32 a;\n    s32 b;\n    return 0;\n}\n").is_empty());
        assert!(children("s32 f(void) {\n    register s32 a;\n    s32 b, c;\n    return 0;\n}\n").is_empty());
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        // fmt.rs reads a bare dotted-hex string as text and writes the children hex-encoded.
        let hex = |t: &str| super::super::fmt::s(&cs(t))[2..].to_string();
        let answer = dispatch("ido_frame_local_interleave.variants", &[&hex(SOURCE), &hex("f")]).unwrap();
        assert!(answer.starts_with("[(") && answer.contains(&hex("ido_frame_local_interleave")), "{answer}");
        assert!(dispatch("ido_frame_local_interleave.variants", &["u:x"]).is_none());
    }
}
