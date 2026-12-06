//! The prologue's parameter copies in the target's order: a word parameter whose copy follows a narrow parameter's
//! was declared narrow too.
//!
//! GCC 2.x's `assign_parms` (function.c) copies each word parameter out of its argument register at once, but queues
//! the conversion of a promoted narrow one (`(set (reg:HI) (subreg:HI (reg:SI <copy of $a1>)))`) and emits the queue
//! after every parameter; combine folds the copy into that conversion, so the `move $sN,$a1` of an `s16` parameter
//! lands after the copies of the word parameters behind it. A target whose copies run `$a1, $a2, $a3` with the
//! `$a1` parameter narrow therefore had narrow `$a2` and `$a3` parameters as well.
//!
//! The evidence (SN GCC 2.7.2 `-O1 -g`, a 148-instruction N64 text-line drawer, `(u8 *str, s16 len, u32 width, s32
//! offset, u8 draw)`): the copies came out `$a2, $a3, $a1` against the target's `$a1, $a2, $a3` (15); every declaration
//! order and word type compiled identically. `u16 width` with `u8`/`s8`/`s16`/`u16 offset` and its local copy
//! (`s32 off = offset;`) of the same type was exact; a narrow parameter copied into an `s32` local adds an extension
//! (200-310). The children retype every such parameter to one width, with and without its plain local copies.
use super::csource::{blank, find, splitlines};
use super::integer_repair_support::split_args;
use super::pattern_repairs::{close, group, re, re_m, slice, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_copy_order_narrow",
    families: &["param_copy_order_narrow"],
    needs: &["source", "name", "asm"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_copy_order_narrow";
const LIMIT: usize = 8;
const WORD: &str = r"(?:s32|u32|int|signed\s+int|unsigned\s+int|unsigned|signed)";
const NARROW: &str = r"\b(?:[su]8|[su]16|char|short)\b";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The argument registers (0-3) the prologue copies into saved registers, in the order it copies them.
pub fn copy_order(asm: &[char]) -> Vec<usize> {
    let line = re(r"^\s*(?:/\*.*?\*/)?\s*(?:[0-9A-Fa-f]+:\s*)?([a-z][\w.]*)\s+([^\n]*)$");
    let copy = re(r"^\$(?:s[0-7]|fp|s8)\s*,\s*\$a([0-3])\s*(?:,\s*\$zero\s*)?$");
    let mut order = vec![];
    for l in splitlines(asm) {
        let Some(m) = line.match_at(l, 0) else { continue };
        let op = st(group(l, &m, 1));
        if op.starts_with('j') || op.starts_with('b') {
            break;
        }
        if !matches!(op.as_str(), "addu" | "move" | "or") {
            continue;
        }
        let args = super::csource::strip(group(l, &m, 2));
        if let Some(c) = copy.match_at(args, 0) {
            let n = st(group(args, &c, 1)).parse::<usize>().unwrap_or(9);
            if !order.contains(&n) {
                order.push(n);
            }
        }
    }
    order
}

/// `variants(source, name, asm)`: (family, source) children.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let order = copy_order(asm);
    if order.len() < 2 {
        return vec![];
    }
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[s0..s1.min(clean.len())].iter().position(|&c| c == '{').map(|p| s0 + p) else { return vec![] };
    let head = re(&format!(r"\b{}\s*\(", st(&escape(name))));
    let Some(h) = head.search(slice(&clean, s0, opening), 0) else { return vec![] };
    let start = s0 + h[1].unwrap() - 1;
    let Some(end) = close(&clean, start, '(', ')') else { return vec![] };
    let params: Vec<(usize, usize)> =
        split_args(slice(&clean, start + 1, end - 1)).iter().map(|&(a, b)| (start + 1 + a, start + 1 + b)).collect();
    let floaty = re(r"\b(?:f32|f64|float|double|long\s+long|s64|u64)\b|\.\.\.");
    if params.iter().any(|&(a, b)| floaty.search(slice(&clean, a, b), 0).is_some()) {
        return vec![];
    }
    let narrow = re(NARROW);
    let word = re(&format!(r"^\s*(?:register\s+)?({WORD})\s+([A-Za-z_]\w*)\s*$"));
    let is_narrow = |i: usize| {
        params.get(i).is_some_and(|&(a, b)| {
            let t = slice(&clean, a, b);
            !t.contains(&'*') && narrow.search(t, 0).is_some()
        })
    };
    // Word parameters the target copies after a narrow one: the compiler would have copied them first.
    let mut late: Vec<(usize, usize, Text)> = vec![];
    for (k, &reg) in order.iter().enumerate() {
        if is_narrow(reg) || !order[..k].iter().any(|&r| is_narrow(r)) {
            continue;
        }
        let Some(&(a, b)) = params.get(reg) else { return vec![] };
        let Some(m) = word.match_at(slice(&clean, a, b), 0) else { return vec![] };
        let (ts, te) = span(&m, 1);
        late.push((a + ts, a + te, group(slice(&clean, a, b), &m, 2).to_vec()));
    }
    if late.is_empty() {
        return vec![];
    }
    // Plain local copies of those parameters (`s32 off = offset;`) take the same width.
    let body = slice(&clean, opening, s1);
    let mut copies: Vec<(usize, usize)> = vec![];
    for (_, _, p) in &late {
        let pat = re_m(&format!(r"^[ \t]*(?:register\s+)?({WORD})\s+[A-Za-z_]\w*\s*=\s*{}\s*;", st(&escape(p))));
        for m in super::pattern_repairs::finditer(&pat, body, 0, body.len()) {
            let (a, b) = span(&m, 1);
            copies.push((opening + a, opening + b));
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let options: Vec<bool> = if copies.is_empty() { vec![false] } else { vec![true, false] };
    for width in ["u16", "s16", "u8", "s8"] {
        for &with_copies in &options {
            let mut edits: Vec<(usize, usize)> = late.iter().map(|&(a, b, _)| (a, b)).collect();
            if with_copies {
                edits.extend(copies.iter().copied());
            }
            edits.sort();
            let mut text = source.to_vec();
            for &(a, b) in edits.iter().rev() {
                text = [&text[..a], &cs(width)[..], &text[b..]].concat();
            }
            if !out.iter().any(|(_, t)| *t == text) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_copy_order_narrow.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n  addiu $sp, $sp, -0x68\n  sw $ra, 0x5C($sp)\n  addu $s6, $a0, $zero\n  addu $s3, $a1, $zero\n  addu $s0, $a2, $zero\n  addu $s1, $a3, $zero\n  lbu $t0, 0x7B($sp)\n  jal g\n  nop\n";
    const SRC: &str = "void f(u8 *str, s16 len, u32 width, s32 offset, u8 draw)\n{\n  s32 off = offset;\n  g(str, len, width, off, draw);\n}\n";

    #[test]
    fn reads_the_copy_order() {
        assert_eq!(copy_order(&cs(ASM)), vec![0, 1, 2, 3]);
        assert_eq!(copy_order(&cs("  move $s0, $a2\n  move $s1, $a1\n  jal g\n  move $s2, $a3\n")), vec![2, 1]);
    }

    #[test]
    fn narrows_the_word_parameters_copied_after_a_narrow_one() {
        let out = variants(&cs(SRC), &cs("f"), &cs(ASM));
        let all: Vec<String> = out.iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(all[0], "void f(u8 *str, s16 len, u16 width, u16 offset, u8 draw)\n{\n  u16 off = offset;\n  g(str, len, width, off, draw);\n}\n");
        assert!(all.iter().any(|t| t.contains("u8 width, u8 offset") && t.contains("u8 off = offset;")));
        assert!(all.iter().any(|t| t.contains("s16 width, s16 offset") && t.contains("s32 off = offset;")));
        assert_eq!(out.len(), LIMIT);
    }

    #[test]
    fn declines_when_the_order_is_the_compilers() {
        let asm = ASM.replace("  addu $s3, $a1, $zero\n", "").replace("  addu $s1, $a3, $zero\n", "  addu $s1, $a3, $zero\n  addu $s3, $a1, $zero\n");
        assert!(variants(&cs(SRC), &cs("f"), &cs(&asm)).is_empty());
        assert!(variants(&cs(SRC), &cs("f"), &cs("")).is_empty());
    }
}
