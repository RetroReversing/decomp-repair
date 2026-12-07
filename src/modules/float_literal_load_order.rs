//! A float literal store written one statement too early: `fx->a8 = 7.68f;` before `fx->a4 = o->x + 12.8f;`
//! where the target builds 12.8f's constant (`lui $at, 0x414C; ori $at, $at, 0xCCCD`) a few instructions before
//! 7.68f's. Swap the two statements.
//!
//! Hypothesis from one function (KMC GCC 2.7.2 -O2): the `lui`/`ori`/`mtc1` that build a float constant are emitted
//! where the literal is used, in source order, and the scheduler keeps them in that order even when it moves the
//! literal's store above the computed one (the store has no input latency). So the stores' order in the target
//! says nothing here, and the constants' order says which statement came first. A 447-instruction projectile task
//! had the literal store first at two sites: 3260 -> 2830 with both swapped, and, with `store_run_move`'s slide of
//! an integer flag store, 0.
//!
//! Each adjacent pair of simple statements at one indentation where the first is `lhs = LITERAL;` (a nonzero float
//! literal) and the second uses another nonzero float literal, neither touching the other's left side, is a site.
//! A site is swapped when the target builds the second literal's word within a few instructions before the first's
//! more often than after it. One child per site and, with several, one child with every site swapped.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_literal_load_order",
    families: &["float_literal_load_order"],
    needs: &["source", "name", "asm"],
    order: 170,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_literal_load_order";
const WINDOW: usize = 8;
const MAX_SITES: usize = 8;

/// Every nonzero float literal (`12.8f`, `.5F`, `1e3f`) in `text`, as its single-precision bits.
fn float_literals(text: &str) -> Vec<u32> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let starts = (c.is_ascii_digit() || (c == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()))
            && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'.'));
        if !starts {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
            j += 1;
        }
        if j < b.len() && (b[j] == b'e' || b[j] == b'E') {
            let mut k = j + 1;
            if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
                k += 1;
            }
            if k < b.len() && b[k].is_ascii_digit() {
                while k < b.len() && b[k].is_ascii_digit() {
                    k += 1;
                }
                j = k;
            }
        }
        let number = &text[i..j];
        let suffixed = j < b.len() && (b[j] == b'f' || b[j] == b'F');
        let hex = number == "0" && j < b.len() && (b[j] == b'x' || b[j] == b'X');
        if suffixed && !hex && (number.contains('.') || number.contains(['e', 'E'])) {
            if let Ok(v) = number.parse::<f32>() {
                if v != 0.0 {
                    out.push(v.to_bits());
                }
            }
            j += 1;
        }
        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
            j += 1;
        }
        i = j;
    }
    out
}

fn parse_imm(text: &str) -> Option<u32> {
    let t = text.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        t.parse::<i64>().ok()?
    };
    Some((if neg { -v } else { v }) as u32)
}

/// (instruction index, word) for every `lui r, HI` (with the `ori r, r, LO` right after it, when there is one).
fn built_words(asm: &str) -> Vec<(usize, u32)> {
    let insns: Vec<(String, Vec<String>)> = asm
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty() && !l.ends_with(':') && !l.starts_with('.') && !l.starts_with("glabel"))
        .map(|l| {
            let mut it = l.splitn(2, char::is_whitespace);
            let op = it.next().unwrap_or("").to_string();
            let ops = it.next().unwrap_or("").split(',').map(|o| o.trim().to_string()).collect();
            (op, ops)
        })
        .collect();
    let mut out = vec![];
    for (i, (op, ops)) in insns.iter().enumerate() {
        if op != "lui" || ops.len() != 2 {
            continue;
        }
        let Some(hi) = parse_imm(&ops[1]) else { continue };
        let mut word = (hi & 0xFFFF) << 16;
        if let Some((nop, nops)) = insns.get(i + 1) {
            if nop == "ori" && nops.len() == 3 && nops[0] == ops[0] && nops[1] == ops[0] {
                if let Some(lo) = parse_imm(&nops[2]) {
                    word |= lo & 0xFFFF;
                }
            }
        }
        out.push((i, word));
    }
    out
}

fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// `lhs = rhs;` on one line: (lhs, rhs), for a plain statement only.
fn assignment(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    for kw in ["if", "for", "while", "do", "return", "switch", "case", "else", "goto", "}", "{"] {
        if body.starts_with(kw) && body[kw.len()..].chars().next().map_or(true, |c| !c.is_alphanumeric() && c != '_') {
            return None;
        }
    }
    if body.contains(';') || body.contains('{') || body.contains('}') {
        return None;
    }
    let b = body.as_bytes();
    let mut at = None;
    for i in 0..b.len() {
        if b[i] == b'=' {
            let prev = if i > 0 { b[i - 1] } else { b' ' };
            let next = if i + 1 < b.len() { b[i + 1] } else { b' ' };
            if next == b'=' || matches!(prev, b'=' | b'!' | b'<' | b'>') {
                return None;
            }
            at = Some(i);
            break;
        }
    }
    let i = at?;
    let lhs = body[..i].trim_end_matches(|c: char| "+-*/|&^%<> ".contains(c)).trim().to_string();
    if lhs.is_empty() {
        return None;
    }
    Some((lhs, body[i + 1..].trim().to_string()))
}

fn is_literal(rhs: &str) -> Option<u32> {
    let lits = float_literals(rhs);
    if lits.len() != 1 {
        return None;
    }
    let t = rhs.trim_start_matches('(').trim_end_matches(')');
    let numeric = t.trim_end_matches(['f', 'F']);
    if numeric.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-')) {
        Some(lits[0])
    } else {
        None
    }
}

fn mentions(text: &str, name: &str) -> bool {
    let tb = text.as_bytes();
    let nb = name.as_bytes();
    if nb.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(p) = text[from..].find(name) {
        let s = from + p;
        let e = s + nb.len();
        let before = s == 0 || !(tb[s - 1].is_ascii_alphanumeric() || tb[s - 1] == b'_');
        let after = e >= tb.len() || !(tb[e].is_ascii_alphanumeric() || tb[e] == b'_');
        if before && after {
            return true;
        }
        from = s + 1;
    }
    false
}

/// Whether the target builds `second` shortly before `first` more often than shortly after it.
fn second_built_first(words: &[(usize, u32)], first: u32, second: u32) -> bool {
    let (mut before, mut after) = (0, 0);
    for &(pa, wa) in words.iter().filter(|(_, w)| *w == first) {
        for &(pb, _) in words.iter().filter(|(_, w)| *w == second) {
            if pb < pa && pa - pb <= WINDOW {
                before += 1;
            } else if pa < pb && pb - pa <= WINDOW {
                after += 1;
            }
        }
        let _ = wa;
    }
    before > after
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let asm: String = asm.iter().collect();
    let words = built_words(&asm);
    if words.is_empty() {
        return vec![];
    }
    let text: String = source.iter().collect();
    // Byte offsets of the body: the view's indices count chars.
    let to_byte = |ci: usize| text.char_indices().nth(ci).map_or(text.len(), |(b, _)| b);
    let (open, end) = (to_byte(part.opening), to_byte(part.end));
    let mut lines: Vec<(usize, &str)> = vec![]; // (byte start, line without newline)
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches('\n');
        if pos > open && pos + bare.len() < end {
            lines.push((pos, bare));
        }
        pos += line.len();
    }
    let mut sites = vec![];
    let mut k = 0;
    while k + 1 < lines.len() && sites.len() < MAX_SITES {
        let (a, b) = (lines[k].1, lines[k + 1].1);
        let swap = (|| {
            if indent(a) != indent(b) {
                return None;
            }
            let (la, ra) = assignment(a)?;
            let (lb, rb) = assignment(b)?;
            let first = is_literal(&ra)?;
            if la == lb || mentions(b, &la) || mentions(&ra, &lb) {
                return None;
            }
            let others: Vec<u32> = float_literals(&rb).into_iter().filter(|w| *w != first).collect();
            if others.is_empty() || !others.iter().any(|&w| second_built_first(&words, first, w)) {
                return None;
            }
            Some(())
        })();
        if swap.is_some() {
            sites.push(k);
            k += 2;
        } else {
            k += 1;
        }
    }
    let rebuild = |chosen: &[usize]| -> Vec<char> {
        let mut out = String::with_capacity(text.len());
        let mut cursor = 0;
        for &k in chosen {
            let (sa, a) = lines[k];
            let (sb, b) = lines[k + 1];
            out.push_str(&text[cursor..sa]);
            out.push_str(b);
            out.push_str(&text[sa + a.len()..sb]);
            out.push_str(a);
            cursor = sb + b.len();
        }
        out.push_str(&text[cursor..]);
        out.chars().collect()
    };
    let mut out = vec![];
    if sites.len() > 1 {
        out.push((cs(FAMILY), rebuild(&sites)));
    }
    for &k in &sites {
        out.push((cs(FAMILY), rebuild(&[k])));
    }
    out.retain(|(_, t)| t.as_slice() != source);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_literal_load_order.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct { float x; float a4; float a8; float ac; } Fx;\n\
void f(Fx *fx, Fx *o) {\n    fx->a8 = 7.68f;\n    fx->a4 = o->x + 12.8f;\n    g();\n    fx->a8 = 7.68f;\n    fx->a4 = o->x + 12.8f;\n}\n";

    const ASM: &str = "lui $at, 0x414C\nori $at, $at, 0xCCCD\nmtc1 $at, $f4\nnop\nlwc1 $f0, 0x0($a1)\n\
lui $at, 0x40F5\nori $at, $at, 0xC28F\nmtc1 $at, $f2\nnop\nadd.s $f0, $f0, $f4\nswc1 $f2, 0x8($a0)\n\
swc1 $f0, 0x4($a0)\njal g\nnop\n\
lui $at, 0x414C\nori $at, $at, 0xCCCD\nmtc1 $at, $f4\nnop\n\
lui $at, 0x40F5\nori $at, $at, 0xC28F\nmtc1 $at, $f2\n";

    fn texts(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn literal_store_follows_the_constant_built_first() {
        let got = texts(SRC, ASM);
        let both = "    fx->a4 = o->x + 12.8f;\n    fx->a8 = 7.68f;\n    g();\n    fx->a4 = o->x + 12.8f;\n    fx->a8 = 7.68f;\n";
        assert!(got[0].contains(both), "{}", got[0]);
        assert_eq!(got.len(), 3);
        assert!(got[1].starts_with(&SRC[..SRC.find("    fx->a8").unwrap()]));
    }

    #[test]
    fn keeps_the_order_the_target_already_has() {
        let asm = ASM.replace("0x414C\nori $at, $at, 0xCCCD", "0xAAAA\nori $at, $at, 0x0001");
        assert!(texts(SRC, &asm).is_empty());
        let reversed = "lui $at, 0x40F5\nori $at, $at, 0xC28F\nmtc1 $at, $f2\nlui $at, 0x414C\nori $at, $at, 0xCCCD\n";
        assert!(texts(SRC, reversed).is_empty());
    }

    #[test]
    fn leaves_dependent_statements() {
        let src = "void f(float *p) {\n    p[0] = 7.68f;\n    p[1] = p[0] + 12.8f;\n}\n";
        assert!(texts(src, ASM).is_empty());
        let reads = "void f(float *p, float *q) {\n    q[0] = 7.68f;\n    p[1] = q[0] + 12.8f;\n}\n";
        assert!(texts(reads, ASM).is_empty());
    }

    #[test]
    fn reads_float_literals() {
        assert_eq!(float_literals("x + 12.8f - 0.0f + 3 + 0x10 + 1e3f + .5F"), vec![12.8f32.to_bits(), 1000f32.to_bits(), 0.5f32.to_bits()]);
    }
}
