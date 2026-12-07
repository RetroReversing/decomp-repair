//! mips.py: what decompdecomp knows about the MIPS processor itself (instruction word fields, relocation masks,
//! `asm_reason`, `boundary_reason`, call-argument scans, the edit hints regional search uses).
//!
//! Hub module: other ports call `crate::modules::mips::...`. Words are `i64` where Python's functions take any `int`
//! (`fields`, `signed_immediate`, `jump_target`, `is_frame`) and `u32` where they come out of `bytes`.
//! Left to Python (they need `rabbitizer` or `capstone`, which have no Rust twin): `allegrex_lines`,
//! `rabbitizer_category`, `gp_from_entry`, `boundary_instruction`, `ends_in_delay_branch` and `place` (whose vote tie-break
//! depends on CPython's `set` iteration order of its `own` set). `asm_reason` calls `mips_handwritten.reason`, not ported
//! yet: it takes that function as a parameter (`handwritten`); `code_before` takes `rabbitizer`'s `isValid` as `valid`.
use super::mips_compare::splitlines;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::sync::OnceLock;

pub const OPCODE_SHIFT: i64 = 26;
pub const RS_SHIFT: i64 = 21;
pub const RT_SHIFT: i64 = 16;
pub const RD_SHIFT: i64 = 11;
pub const REGISTER_BITS: i64 = 0x1F;
pub const FUNCT_BITS: i64 = 0x3F;
pub const IMMEDIATE_BITS: i64 = 0xFFFF;
pub const IMMEDIATE_SIGN: i64 = 0x8000;
pub const JUMP_TARGET_BITS: i64 = 0x03FF_FFFF;
pub const REGION_BITS: i64 = 0xF000_0000;
pub const UPPER_SHIFT: i64 = 16;
pub const ADDRESS_BITS: i64 = 0xFFFF_FFFF;
pub const R_MIPS_26: i64 = 4;
pub const R_MIPS_HI16: i64 = 5;
pub const R_MIPS_LO16: i64 = 6;
pub const R_MIPS_GPREL16: i64 = 7;
pub const R_MIPS_GOT16: i64 = 21;
/// `RELOC_MASKS`: relocation type -> (byte offset from r_offset, length, big-endian bitmask to clear).
pub const RELOC_MASKS: [(i64, (i64, i64, i64)); 5] = [
    (R_MIPS_26, (0, 4, JUMP_TARGET_BITS)),
    (R_MIPS_HI16, (0, 4, IMMEDIATE_BITS)),
    (R_MIPS_LO16, (0, 4, IMMEDIATE_BITS)),
    (R_MIPS_GPREL16, (0, 4, IMMEDIATE_BITS)),
    (R_MIPS_GOT16, (0, 4, IMMEDIATE_BITS)),
];
pub const SPECIAL: i64 = 0x00;
pub const REGIMM: i64 = 0x01;
pub const J: i64 = 0x02;
pub const JAL: i64 = 0x03;
pub const BEQ: i64 = 0x04;
pub const COP1: i64 = 0x11;
pub const ADDIU: i64 = 0x09;
pub const ORI: i64 = 0x0D;
pub const LUI: i64 = 0x0F;
pub const DADDIU: i64 = 0x19;
pub const SW: i64 = 0x2B;
pub const SD: i64 = 0x3F;
pub const SQ: i64 = 0x1F;
pub const GPR_STORES: [i64; 3] = [SW, SD, SQ];
pub const JR: i64 = 0x08;
pub const JALR: i64 = 0x09;
pub const SYSCALL: i64 = 0x0C;
pub const ADDU: i64 = 0x21;
pub const DADDU: i64 = 0x2D;
pub const MOVES: [i64; 3] = [ADDU, 0x25, DADDU];
pub const BRANCHES: [i64; 8] = [BEQ, 0x05, 0x06, 0x07, 0x14, 0x15, 0x16, 0x17];
pub const REGIMM_BRANCHES: [i64; 8] = [0x00, 0x01, 0x02, 0x03, 0x10, 0x11, 0x12, 0x13];
pub const BGEZ: i64 = 0x01;
pub const BGEZAL: i64 = 0x11;
pub const BC1: i64 = 0x08;
pub const ZERO: i64 = 0;
pub const V0: i64 = 2;
pub const SP: i64 = 29;
pub const RA: i64 = 31;
pub const JR_RA: i64 = 0x03E0_0008;
pub const COP0: i64 = 0x10;
pub const COP2: i64 = 0x12;
pub const CACHE: i64 = 0x2F;
pub const LL: i64 = 0x30;
pub const SC: i64 = 0x38;
pub const CONTROL_ACCESS_LIMIT: usize = 12;
pub const WORD_CONVERSION_LIMIT: usize = 48;
pub const LONG_FORMAT: i64 = 0x15;
pub const DOUBLEWORD_MOVES: [i64; 2] = [0x01, 0x05];
pub const LONG_CONVERSIONS: [i64; 5] = [0x08, 0x09, 0x0A, 0x0B, 0x25];
pub const COP2_MEMORY: [i64; 4] = [0x32, 0x3A, 0x36, 0x3E];
pub const EABI_ARGUMENTS: [i64; 4] = [8, 9, 10, 11];
pub const SCAN_BLOCK: i64 = 0x400;
pub const GP: i64 = 28;
pub const GP_SEARCH_BYTES: i64 = 0x400;
pub const ALLEGREX: &str = "allegrex";
pub const VFPU_OPCODES: [i64; 14] = [COP2, 0x18, 0x19, 0x1B, 0x32, 0x34, 0x35, 0x36, 0x37, 0x3A, 0x3C, 0x3D, 0x3E, 0x3F];
pub const SPECIAL3: i64 = 0x1F;
pub const EXT: i64 = 0x00;
pub const INS: i64 = 0x04;
pub const BSHFL: i64 = 0x20;
pub const BACK_FUNCTIONS: usize = 64;

/// `fields(word)`: (opcode, rs, rt, rd, function).
pub fn fields(word: i64) -> (i64, i64, i64, i64, i64) {
    (word >> OPCODE_SHIFT, (word >> RS_SHIFT) & REGISTER_BITS, (word >> RT_SHIFT) & REGISTER_BITS, (word >> RD_SHIFT) & REGISTER_BITS, word & FUNCT_BITS)
}

/// `signed_immediate(word)`: the 16-bit immediate, sign-extended.
pub fn signed_immediate(word: i64) -> i64 {
    ((word & IMMEDIATE_BITS) ^ IMMEDIATE_SIGN) - IMMEDIATE_SIGN
}

/// `jump_target(word, at)`.
pub fn jump_target(word: i64, at: i64) -> i64 {
    ((word & JUMP_TARGET_BITS) << 2) | (at & REGION_BITS)
}

/// `is_frame(word)`: `addiu $sp, $sp, -N`.
pub fn is_frame(word: i64) -> bool {
    (word & 0xFFFF_8000) == 0x27BD_8000
}

/// `jal_targets(words, region)`.
pub fn jal_targets(words: &[i64], region: i64) -> Vec<i64> {
    words.iter().filter(|&&w| w >> OPCODE_SHIFT == JAL).map(|&w| jump_target(w, region)).collect()
}

// ---------------------------------------------------------------------------------------------- Python int()

/// The result of Python's `int(text, base)`.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum PyInt {
    /// the value
    Value(i128),
    /// Python raises `ValueError`
    Invalid,
    /// beyond `i128` or a non-ASCII digit: the caller keeps the Python
    Unknown,
}

/// `int(text, base)` for `base` 0 (prefix decides) or 16 (an optional `0x`), as Python parses it: surrounding whitespace,
/// a sign, single underscores between digits, and with base 0 no leading zeros on a nonzero decimal.
pub fn py_int(text: &[char], base: u32) -> PyInt {
    let mut a = 0;
    let mut e = text.len();
    while a < e && py_isspace(text[a]) {
        a += 1;
    }
    while e > a && py_isspace(text[e - 1]) {
        e -= 1;
    }
    let mut t = &text[a..e];
    if t.iter().any(|c| !c.is_ascii()) {
        return PyInt::Unknown;
    }
    let mut neg = false;
    if let Some(&c) = t.first() {
        if c == '+' || c == '-' {
            neg = c == '-';
            t = &t[1..];
        }
    }
    let mut base = base;
    let mut prefixed = false;
    if t.len() >= 2 && t[0] == '0' {
        let p = t[1].to_ascii_lowercase();
        let pb = match p {
            'x' => 16,
            'o' => 8,
            'b' => 2,
            _ => 0,
        };
        if pb != 0 && (base == 0 || base == pb) {
            base = pb;
            t = &t[2..];
            prefixed = true;
        }
    }
    if base == 0 {
        base = 10;
        // no leading zeros unless all zeros
        if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0' && c != '_') {
            return PyInt::Invalid;
        }
    }
    if t.is_empty() {
        return PyInt::Invalid;
    }
    // underscores: only singly between digits (after a prefix one may lead)
    let mut digits = vec![];
    let mut prev_us = prefixed; // right after a prefix an underscore is allowed
    let mut first = true;
    for &c in t {
        if c == '_' {
            if prev_us && !(first && prefixed) {
                return PyInt::Invalid;
            }
            if first && !prefixed {
                return PyInt::Invalid;
            }
            prev_us = true;
            first = false;
            continue;
        }
        match c.to_digit(base) {
            Some(d) => digits.push(d),
            None => return PyInt::Invalid,
        }
        prev_us = false;
        first = false;
    }
    if prev_us {
        return PyInt::Invalid;
    }
    let mut v: i128 = 0;
    for d in digits {
        v = match v.checked_mul(base as i128).and_then(|x| x.checked_add(d as i128)) {
            Some(x) if x < (1i128 << 100) => x,
            _ => return PyInt::Unknown,
        };
    }
    PyInt::Value(if neg { -v } else { v })
}

/// Decimal digits of the hexadecimal number `hex` (ASCII hex digits), as `str(int(hex, 16))` writes them (no sign).
pub fn hex_to_decimal(hex: &[char]) -> String {
    let mut limbs: Vec<u32> = vec![0]; // base 1e9, little endian
    for c in hex {
        let d = c.to_digit(16).unwrap() as u64;
        let mut carry = d;
        for l in limbs.iter_mut() {
            let v = *l as u64 * 16 + carry;
            *l = (v % 1_000_000_000) as u32;
            carry = v / 1_000_000_000;
        }
        if carry > 0 {
            limbs.push(carry as u32);
        }
    }
    let mut s = format!("{}", limbs.last().unwrap());
    for l in limbs.iter().rev().skip(1) {
        s.push_str(&format!("{:09}", l));
    }
    s
}

fn is_hex(c: char) -> bool {
    c.is_ascii_hexdigit()
}

/// Python `str.split()` with no separator.
fn split_ws(t: &[char]) -> Vec<Vec<char>> {
    let mut out = vec![];
    let mut cur = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn strip(t: &[char]) -> &[char] {
    super::mips_compare::strip(t)
}

fn find_char(t: &[char], c: char) -> Option<usize> {
    t.iter().position(|&x| x == c)
}

/// `str.splitlines(keepends=True)`.
fn splitlines_keepends(t: &[char]) -> Vec<Vec<char>> {
    let mut out = vec![];
    let mut cur = vec![];
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        cur.push(c);
        if matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            if c == '\r' && i + 1 < t.len() && t[i + 1] == '\n' {
                i += 1;
                cur.push('\n');
            }
            out.push(std::mem::take(&mut cur));
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

macro_rules! regex {
    ($name:ident, $pat:expr, $flags:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| rx(&[&cs($pat)], $flags))
        }
    };
}

regex!(re_normalize, r"(?<![\w])(-?0x[\da-fA-F]+)\b", 0);
regex!(re_instruction_start, r"^\s*[a-z][a-z0-9.]*\s+", 0);
regex!(re_control, r"^\s*(?:d?m[ft]c0|[cm][ft]c[12])\s+", 0);
regex!(re_register_number, r"\$(\d+)\b", 0);

/// `normalized_integer_lines(lines)`: whitespace collapsed, hexadecimal integers (`-?0x...` not preceded by a word
/// character) written in decimal. `None`: a hexadecimal digit that is not ASCII (Python's `int` accepts it): keep the Python.
pub fn normalized_integer_lines(lines: &[Vec<char>]) -> Option<Vec<Vec<char>>> {
    let re = re_normalize();
    let mut out = vec![];
    for line in lines {
        let mut joined: Vec<char> = vec![];
        for (i, w) in split_ws(line).iter().enumerate() {
            if i > 0 {
                joined.push(' ');
            }
            joined.extend_from_slice(w);
        }
        let mut res = vec![];
        let mut last = 0;
        for m in re.find_all(&joined) {
            let (s, e) = (m[2].unwrap(), m[3].unwrap());
            let g = &joined[s..e];
            let (neg, rest) = if g[0] == '-' { (true, &g[3..]) } else { (false, &g[2..]) };
            if !rest.iter().all(|&c| is_hex(c)) {
                return None;
            }
            res.extend_from_slice(&joined[last..s]);
            let dec = hex_to_decimal(rest);
            if neg && dec != "0" {
                res.push('-');
            }
            res.extend(dec.chars());
            last = e;
        }
        res.extend_from_slice(&joined[last..]);
        out.push(res);
    }
    Some(out)
}

const ABI_NAMES: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "t8",
    "t9", "k0", "k1", "gp", "sp", "fp", "ra",
];

/// `abi_register_names(text)`: `$4` -> `$a0` in each instruction's operands (before any `#` comment; for the
/// coprocessor-control moves only before the first comma). `None`: a non-ASCII digit after `$` (keep the Python).
pub fn abi_register_names(text: &[char]) -> Option<Vec<char>> {
    let mut out = vec![];
    for line in splitlines_keepends(text) {
        let (code, rest): (&[char], &[char]) = match find_char(&line, '#') {
            Some(p) => (&line[..p], &line[p..]),
            None => (&line[..], &[]),
        };
        if re_instruction_start().match_at(code, 0).is_some() {
            let control = re_control().match_at(code, 0).is_some();
            let comma: i64 = if control { find_char(code, ',').map_or(-1, |p| p as i64) } else { code.len() as i64 };
            let mut res = vec![];
            let mut last = 0;
            for m in re_register_number().find_all(code) {
                let (ms, me) = (m[0].unwrap(), m[1].unwrap());
                let (ds, de) = (m[2].unwrap(), m[3].unwrap());
                let digits = &code[ds..de];
                if !digits.iter().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                let trimmed: String = digits.iter().collect::<String>().trim_start_matches('0').to_string();
                let n: i64 = if trimmed.len() > 3 { 1000 } else { trimmed.parse().unwrap_or(0) };
                if n < 32 && (ms as i64) < comma {
                    res.extend_from_slice(&code[last..ms]);
                    res.push('$');
                    res.extend(ABI_NAMES[n as usize].chars());
                    last = me;
                }
            }
            res.extend_from_slice(&code[last..]);
            out.extend(res);
        } else {
            out.extend_from_slice(code);
        }
        out.extend_from_slice(rest);
    }
    Some(out)
}

// ----------------------------------------------------------------------------------------------------- code_before

/// `code_before(rom, start, floor)`: where code that begins with a stack frame at `start` really begins. `valid(word)` is
/// `rabbitizer.Instruction(word).isValid()` (big-endian word, shorter at the end of `rom` as Python slices it).
/// `None`: an index below 0 was reached (Python's negative slicing): keep the Python.
pub fn code_before(rom: &[u8], start: i64, floor: i64, valid: &dyn Fn(u32) -> bool) -> Option<i64> {
    let word = |at: i64| -> Option<u32> {
        if at < 0 {
            return None;
        }
        let a = (at as usize).min(rom.len());
        let b = (at as usize + 4).min(rom.len());
        Some(rom[a..b].iter().fold(0u32, |x, &y| (x << 8) | y as u32))
    };
    let mut pos = start;
    for _ in 0..BACK_FUNCTIONS {
        let mut at = if pos - 8 >= floor && word(pos - 8)? as i64 == JR_RA { pos - 8 } else { pos };
        let mut boundary: Option<i64> = None;
        loop {
            if !(at - 4 >= floor && at - 4 >= pos - 2 * SCAN_BLOCK) {
                boundary = if at == floor { Some(at) } else { None };
                break;
            }
            at -= 4;
            if at - 4 >= floor && word(at - 4)? as i64 == JR_RA {
                boundary = Some(at + 4);
                break;
            }
            if !valid(word(at)?) {
                break;
            }
        }
        let mut b = match boundary {
            None => return Some(pos),
            Some(b) => b,
        };
        while b < pos && word(b)? == 0 {
            b += 4;
        }
        if b >= pos {
            return Some(pos);
        }
        pos = b;
    }
    Some(pos)
}

// ------------------------------------------------------------------------------------------------------ asm_reason

const TEMPS: [i64; 15] = [1, 2, 3, 8, 9, 10, 11, 12, 13, 14, 15, 24, 25, 26, 27];

fn is_load(op: i64) -> bool {
    (0x20..0x28).contains(&op) || matches!(op, 0x37 | 0x1A | 0x1B | 0x1E)
}
fn is_store(op: i64) -> bool {
    (0x28..0x2F).contains(&op) || matches!(op, 0x3F | 0x2C | 0x2D | 0x1F)
}

/// `_mips_transfer(w)`: an unconditional transfer a function can end with.
pub fn mips_transfer(w: i64) -> bool {
    let (op, rs, rt, _, funct) = fields(w);
    if op == SPECIAL {
        return funct == JR || funct == JALR;
    }
    if op == J || op == JAL {
        return true;
    }
    if op == BEQ && rs == ZERO && rt == ZERO {
        return true;
    }
    op == REGIMM && rs == ZERO && (rt == BGEZ || rt == BGEZAL)
}

/// `_mips_branch(w)`.
pub fn mips_branch(w: i64) -> bool {
    let (op, rs) = (w >> OPCODE_SHIFT, (w >> RS_SHIFT) & REGISTER_BITS);
    mips_transfer(w) || op == REGIMM || BRANCHES.contains(&op) || ((op == COP1 || op == COP2) && rs == BC1)
}

fn bit(r: i64) -> u64 {
    1u64 << r
}

/// `_mips_uses(w, cpu)`: (general registers read, written) as bit masks (bit n = register n); `None`: not known.
pub fn mips_uses(w: i64, cpu: &str) -> Option<(u64, u64)> {
    let (op, rs, rt, rd, f) = fields(w);
    if cpu == ALLEGREX && op == SPECIAL3 {
        return match f {
            EXT => Some((bit(rs), bit(rt))),
            INS => Some((bit(rs) | bit(rt), bit(rt))),
            BSHFL => Some((bit(rt), bit(rd))),
            _ => None,
        };
    }
    if op == SPECIAL {
        return match f {
            0 | 2 | 3 => Some((bit(rt), bit(rd))),
            4 | 6 | 7 | 0x14 | 0x16 | 0x17 => Some((bit(rs) | bit(rt), bit(rd))),
            0x38 | 0x3A | 0x3B | 0x3C | 0x3E | 0x3F => Some((bit(rt), bit(rd))),
            8 => Some((bit(rs), 0)),
            9 => Some((bit(rs), bit(rd))),
            0x10 | 0x12 => Some((0, bit(rd))),
            0x11 | 0x13 => Some((bit(rs), 0)),
            0x18..=0x1F => Some((bit(rs) | bit(rt), 0)),
            0x20..=0x2F => Some((bit(rs) | bit(rt), bit(rd))),
            0x0C | 0x0D | 0x0F => Some((0, 0)),
            0x30..=0x36 => Some((bit(rs) | bit(rt), 0)),
            _ => None,
        };
    }
    if matches!(op, 8..=14 | 0x18 | 0x19) {
        return Some((bit(rs), bit(rt)));
    }
    if op == 15 {
        return Some((0, bit(rt)));
    }
    if is_load(op) {
        return Some((bit(rs), bit(rt)));
    }
    if is_store(op) {
        return Some((bit(rs) | bit(rt), 0));
    }
    if matches!(op, 0x31 | 0x35 | 0x39 | 0x3D) {
        return Some((bit(rs), 0));
    }
    if op == 0x11 {
        return Some(if matches!(rs, 0 | 1 | 2) {
            (0, bit(rt))
        } else if matches!(rs, 4 | 5 | 6) {
            (bit(rt), 0)
        } else {
            (0, 0)
        });
    }
    if matches!(op, 4 | 5 | 0x14 | 0x15) {
        return Some((bit(rs) | bit(rt), 0));
    }
    if matches!(op, 1 | 6 | 7 | 0x16 | 0x17) {
        return Some((bit(rs), 0));
    }
    if op == 2 || op == 3 {
        return Some((0, if op == 3 { bit(31) } else { 0 }));
    }
    None
}

/// `padding_reason(code)`: `Some(reason)` for non-empty all-zero code whose length is a multiple of 4.
pub fn padding_reason(code: &[u8]) -> Option<&'static str> {
    if !code.is_empty() && code.len() % 4 == 0 && code.iter().all(|&b| b == 0) {
        return Some("contains only NOPs: zero-filled padding or a code fragment, not a complete C function");
    }
    None
}

fn early_message(early: u64, args: &str) -> String {
    let r = early.trailing_zeros() as i64;
    let name = match r {
        1 => "at".to_string(),
        2 => "v0".to_string(),
        3 => "v1".to_string(),
        24 => "t8".to_string(),
        25 => "t9".to_string(),
        26 => "k0".to_string(),
        27 => "k1".to_string(),
        _ => format!("t{}", r - 8),
    };
    format!("reads {name} before setting it: compiled code gets its arguments in {args}")
}

/// `asm_reason(code, big_endian, *, eabi, cop2, cpu)`: why this MIPS function cannot come from a compiler, `None` for
/// "no reason". `handwritten(body)` stands for `mips_handwritten.reason(body)` (not ported): it gets the words with trailing
/// zero padding removed and answers its reason or `None`.
pub fn asm_reason(code: &[u8], big_endian: bool, eabi: bool, cop2: &str, cpu: &str, handwritten: &dyn Fn(&[u32]) -> Option<String>) -> Option<String> {
    let words: Vec<u32> = (0..code.len().saturating_sub(3)).step_by(4).map(|at| {
        let b = [code[at], code[at + 1], code[at + 2], code[at + 3]];
        if big_endian { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }
    }).collect();
    if words.is_empty() {
        return None;
    }
    if let Some(why) = padding_reason(code) {
        return Some(why.to_string());
    }
    for &w in &words {
        let w = w as i64;
        let op = w >> OPCODE_SHIFT;
        if op == SPECIAL && w & FUNCT_BITS == SYSCALL {
            return Some("makes a system call (syscall): a kernel entry stub, written in assembly; C has no way to emit it (the PS2's libkernl stubs: addiu v1, n; syscall; jr ra)".into());
        }
        if op == COP0 {
            return Some("uses coprocessor 0 (the system's: mfc0, mtc0, rfe, eret): no C compiler emits it".into());
        }
        if cpu == ALLEGREX && VFPU_OPCODES.contains(&op) {
            return Some("uses the VFPU (the PSP's vector unit: lv.q, vadd, vmmul...): hand-written assembly or inline asm, which decompdecomp doesn't take".into());
        }
        if !cop2.is_empty() && (op == COP2 || COP2_MEMORY.contains(&op)) {
            return Some(format!("uses {cop2} (coprocessor 2): C reaches it only through inline asm"));
        }
        if op == CACHE {
            return Some("uses the cache instruction (cache): a cache-maintenance routine, written in assembly; C has no way to emit it".into());
        }
        if op == LL || op == SC {
            return Some("uses ll/sc (load-linked, store-conditional): an atomic routine, written in assembly; C has no way to emit them".into());
        }
    }
    let rs_of = |w: i64| (w >> RS_SHIFT) & 0x1F;
    if words.len() <= WORD_CONVERSION_LIMIT
        && words.iter().any(|&w| {
            let w = w as i64;
            w >> OPCODE_SHIFT == COP1
                && (rs_of(w) == DOUBLEWORD_MOVES[0] || rs_of(w) == DOUBLEWORD_MOVES[1] || rs_of(w) == LONG_FORMAT
                    || ((rs_of(w) == 0x10 || rs_of(w) == 0x11) && LONG_CONVERSIONS.contains(&(w & FUNCT_BITS))))
        })
    {
        return Some("converts between a float and a 64-bit integer (dmfc1, dmtc1, cvt.d.l, trunc.l.d...): one of the compiler runtime's conversion routines (libgcc's __d_to_ull, __ll_to_d and the like), which compiled game code calls and never contains".into());
    }
    if words.len() <= CONTROL_ACCESS_LIMIT
        && words.iter().any(|&w| {
            let w = w as i64;
            w >> OPCODE_SHIFT == COP1 && (rs_of(w) == 0x02 || rs_of(w) == 0x06) && (w >> RD_SHIFT) & 0x1F == 31
        })
    {
        return Some("reads or writes the floating-point control register (cfc1/ctc1 $31) in a few instructions: an accessor of the SDK's or the compiler's runtime (osGetFpcCsr, __osSetFpcCsr), written in assembly".into());
    }
    let mut body = words.clone();
    while body.len() > 1 && *body.last().unwrap() == 0 {
        body.pop();
    }
    let tail = &body[body.len().saturating_sub(2)..];
    if !tail.iter().any(|&w| mips_transfer(w as i64)) {
        return None;
    }
    if let Some(why) = handwritten(&body) {
        return Some(why);
    }
    let mut temps: u64 = TEMPS.iter().fold(0, |m, &r| m | bit(r));
    if eabi {
        for r in EABI_ARGUMENTS {
            temps &= !bit(r);
        }
    }
    let args = if eabi { "a0-a3 and t0-t3" } else { "a0-a3" };
    let mut written: u64 = 1;
    for (i, &w) in words.iter().take(64).enumerate() {
        let uses = mips_uses(w as i64, cpu)?;
        let early = (uses.0 & !written) & temps;
        if early != 0 {
            return Some(early_message(early, args));
        }
        written |= uses.1;
        if mips_branch(w as i64) && i + 1 < words.len() {
            if let Some(slot) = mips_uses(words[i + 1] as i64, cpu) {
                let early = (slot.0 & !written) & temps;
                if early != 0 {
                    return Some(early_message(early, args));
                }
            }
            return None;
        }
    }
    None
}

// -------------------------------------------------------------------------------------------- spimdisasm listings

regex!(re_asm_line, r"^(\s*/\* [0-9A-Fa-f]+ [0-9A-Fa-f]+ ([0-9A-Fa-f]{8}) \*/\s+)\S.*$", MULTILINE);
regex!(re_eight_bytes, r"^(\s*/\* [0-9A-Fa-f]+ [0-9A-Fa-f]{8} ([0-9A-Fa-f]{16}) \*/\s*)\.d(?:ouble|word)\b.*$", MULTILINE);

fn hex_bytes(h: &[char]) -> Vec<u8> {
    h.chunks(2).map(|p| (p[0].to_digit(16).unwrap() * 16 + p[1].to_digit(16).unwrap()) as u8).collect()
}

fn word_of(raw: &[u8], big_endian: bool) -> u32 {
    let b = [raw[0], raw[1], raw[2], raw[3]];
    if big_endian { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }
}

/// `raw_cop2(text, big_endian)`: coprocessor 2 instruction lines of spimdisasm assembly written as `.word 0x........`.
pub fn raw_cop2(text: &[char], big_endian: bool) -> Vec<char> {
    let mut out = vec![];
    let mut last = 0;
    for m in re_asm_line().find_all(text) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        let word = word_of(&hex_bytes(&text[m[4].unwrap()..m[5].unwrap()]), big_endian);
        out.extend_from_slice(&text[last..s]);
        if (word as i64) >> OPCODE_SHIFT == COP2 {
            out.extend_from_slice(&text[m[2].unwrap()..m[3].unwrap()]);
            out.extend(format!(".word 0x{word:08X}").chars());
        } else {
            out.extend_from_slice(&text[s..e]);
        }
        last = e;
    }
    out.extend_from_slice(&text[last..]);
    out
}

/// `raw_doubles(text, big_endian)`: 8-byte `.double`/`.dword` data lines written as two `.word`s.
pub fn raw_doubles(text: &[char], big_endian: bool) -> Vec<char> {
    let mut out = vec![];
    let mut last = 0;
    for m in re_eight_bytes().find_all(text) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        let raw = hex_bytes(&text[m[4].unwrap()..m[5].unwrap()]);
        out.extend_from_slice(&text[last..s]);
        out.extend_from_slice(&text[m[2].unwrap()..m[3].unwrap()]);
        out.extend(format!(".word 0x{:08X}, 0x{:08X}", word_of(&raw[..4], big_endian), word_of(&raw[4..], big_endian)).chars());
        last = e;
    }
    out.extend_from_slice(&text[last..]);
    out
}

// -------------------------------------------------------------------------------------- prepared_call_arguments

regex!(re_callee_suffix, r"_([0-9A-Fa-f]{8})$", 0);
regex!(re_comment_prefix, r"^\s*/\*.*?\*/", 0);
regex!(re_argument_write, r"\b[a-z][a-z0-9.]*\s+\$a([0-3])\s*,", 0);

/// `prepared_call_arguments(assembly, callee)`: how many o32 argument registers are set up before the first direct
/// `jal callee` (or `jal func_<hex>` for a callee named `..._XXXXXXXX`), delay slot included; 0 without such a call.
pub fn prepared_call_arguments(assembly: &[char], callee: &[char]) -> i64 {
    let suffix = re_callee_suffix().search(callee, 0);
    let mut names = escape(callee);
    if let Some(m) = &suffix {
        names.extend(cs("|func_"));
        names.extend_from_slice(&callee[m[2].unwrap()..m[3].unwrap()]);
    }
    let call = rx(&[&cs(r"\bjal\s+(?:"), &names, &cs(r")\b")], 0);
    let lines = splitlines(assembly);
    for (index, line) in lines.iter().enumerate() {
        if call.search(line, 0).is_none() {
            continue;
        }
        let from = index.saturating_sub(12);
        let mut before: Vec<&Vec<char>> = lines[from..index].iter().collect();
        for previous in (0..before.len()).rev() {
            let l = before[previous];
            let stripped: Vec<char> = match re_comment_prefix().search(l, 0) {
                Some(m) if m[0] == Some(0) => l[m[1].unwrap()..].to_vec(),
                _ => l.clone(),
            };
            let t = strip(&stripped);
            if t.is_empty() {
                continue;
            }
            let end = t.iter().position(|&c| py_isspace(c)).unwrap_or(t.len());
            let mnemonic: String = t[..end].iter().collect();
            if (mnemonic.starts_with('b') || mnemonic.starts_with('j')) && mnemonic != "break" {
                let falls_through = matches!(mnemonic.as_str(), "beq" | "beqz" | "bne" | "bnez" | "bgez" | "bgtz" | "blez" | "bltz" | "bc1f" | "bc1t");
                let delay = if falls_through { 1 } else { 2 };
                before = before.split_off((previous + delay).min(before.len()));
                break;
            }
        }
        let mut window: Vec<&Vec<char>> = before;
        if index + 1 < lines.len() {
            window.push(&lines[index + 1]);
        }
        let mut best: i64 = -1;
        for text in window {
            for m in re_argument_write().find_all(text) {
                let d = text[m[2].unwrap()] as i64 - '0' as i64;
                best = best.max(d);
            }
        }
        return best + 1;
    }
    0
}

// ----------------------------------------------------------------------------------------------- boundary_reason

const BOUNDARY_MESSAGE: &str = "Target falls through its extent or lacks a transfer delay slot. It may be truncated or a separate entry into a larger function. Inspect adjacent original bytes and segment boundaries before spending candidate compiles; reimport or join proven pieces. This is not proof of handwritten assembly. Review this extent before automatic candidate searches; an explicit boundary decision can keep an intentional entry point.";

/// `boundary_reason(code, big_endian)`: the advisory message when reachable direct flow falls out of `code`, else `None`.
pub fn boundary_reason(code: &[u8], big_endian: bool) -> Option<&'static str> {
    if code.is_empty() || code.len() % 4 != 0 || code.iter().all(|&b| b == 0) {
        return None;
    }
    let words: Vec<i64> = code.chunks(4).map(|c| word_of(c, big_endian) as i64).collect();
    let n = words.len() as i64;
    let mut pending: Vec<i64> = vec![0];
    let mut seen = std::collections::HashSet::new();
    let mut incomplete = false;
    while let Some(i) = pending.pop() {
        if seen.len() >= 8192 {
            pending.push(i);
            break;
        }
        if seen.contains(&i) {
            continue;
        }
        if i >= n {
            incomplete = true;
            break;
        }
        if i < 0 {
            continue;
        }
        seen.insert(i);
        let w = words[i as usize];
        let (op, rs, rt, _, funct) = fields(w);
        let branch = BRANCHES.contains(&op) || op == REGIMM || (op == COP1 && rs == BC1);
        let jump = op == J || op == JAL || (op == SPECIAL && (funct == JR || funct == JALR));
        if !branch && !jump {
            pending.push(i + 1);
            continue;
        }
        if i + 1 >= n {
            incomplete = true;
            break;
        }
        if jump {
            if op == JAL || (op == SPECIAL && funct == JALR) {
                pending.push(i + 2);
            }
            continue;
        }
        if op == REGIMM && matches!(rt, 0x10..=0x13) {
            pending.push(i + 2);
        } else {
            let dest = i + 1 + signed_immediate(w);
            if 0 <= dest && dest < n {
                pending.push(dest);
            }
            let unconditional = (op == BEQ && rs == rt) || (op == REGIMM && rs == ZERO && rt == BGEZ);
            if !unconditional {
                pending.push(i + 2);
            }
        }
    }
    if incomplete { Some(BOUNDARY_MESSAGE) } else { None }
}

/// `gcc_register_aliases(number)`: names a legacy GCC hard register goes by (empty when out of range).
pub fn gcc_register_aliases(number: i64) -> Vec<String> {
    if (32..64).contains(&number) {
        return vec![format!("f{}", number - 32), number.to_string()];
    }
    if !(0..32).contains(&number) {
        return vec![];
    }
    let mut v = vec![ABI_NAMES[number as usize].to_string(), number.to_string()];
    if number == 30 {
        v.push("s8".into());
    }
    v
}

// ------------------------------------------------------------------------------------------------ built_floats

/// An instruction row: capstone's mnemonic and operand text (`scoring.Insn.mnemonic`, `.operands`).
#[derive(Clone, Debug)]
pub struct Insn {
    pub mnemonic: Vec<char>,
    pub operands: Vec<char>,
}

fn starts_with(t: &[char], p: &[char]) -> bool {
    t.len() >= p.len() && t[..p.len()] == *p
}

/// `built_floats(insns)`: `{instruction index: a float's 32 bits}` (as `(index, bits)` in insertion order) for floats built
/// in a register by `lui` (+ optional `ori`) then `mtc1`. `None`: an integer too large or non-ASCII for `int(text, 0)`.
pub fn built_floats(insns: &[Insn]) -> Option<Vec<(usize, i128)>> {
    let mut out = vec![];
    for (i, ins) in insns.iter().enumerate() {
        if ins.mnemonic != cs("lui") {
            continue;
        }
        let comma = find_char(&ins.operands, ',');
        let (register, value): (&[char], &[char]) = match comma {
            Some(p) => (&ins.operands[..p], &ins.operands[p + 1..]),
            None => (&ins.operands[..], &[]),
        };
        let mut bits = match py_int(value, 0) {
            PyInt::Value(v) => v << 16,
            PyInt::Invalid => continue,
            PyInt::Unknown => return None,
        };
        let mut j = i + 1;
        if j < insns.len() && insns[j].mnemonic == cs("ori") {
            let mut prefix = register.to_vec();
            prefix.extend(cs(", "));
            prefix.extend_from_slice(register);
            prefix.push(',');
            if starts_with(&insns[j].operands, &prefix) {
                let ops = &insns[j].operands;
                let last = ops.iter().rposition(|&c| c == ',').unwrap();
                match py_int(&ops[last + 1..], 0) {
                    PyInt::Value(v) => bits |= v,
                    PyInt::Invalid => continue,
                    PyInt::Unknown => return None,
                }
                j += 1;
            }
        }
        for k in j..(j + 3).min(insns.len()) {
            let mut prefix = register.to_vec();
            prefix.push(',');
            if insns[k].mnemonic == cs("mtc1") && starts_with(&insns[k].operands, &prefix) {
                out.push((i, bits));
                break;
            }
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------------- edit_hint

fn load_width(m: &str) -> Option<(i64, Option<bool>)> {
    Some(match m {
        "lb" => (1, Some(true)),
        "lbu" => (1, Some(false)),
        "lh" => (2, Some(true)),
        "lhu" => (2, Some(false)),
        "lw" => (4, Some(true)),
        "lwu" => (4, Some(false)),
        "sb" => (1, None),
        "sh" => (2, None),
        "sw" => (4, None),
        _ => return None,
    })
}
const BRANCH_NAMES: [&str; 20] = [
    "beq", "bne", "beqz", "bnez", "blez", "bgtz", "bltz", "bgez", "beql", "bnel", "beqzl", "bnezl", "blezl", "bgtzl", "bltzl", "bgezl", "bc1t", "bc1f", "bc1tl", "bc1fl",
];
fn operator(m: &str) -> Option<&'static str> {
    Some(match m {
        "addu" | "addiu" => "+",
        "subu" => "-",
        "and" | "andi" => "&",
        "or" | "ori" => "|",
        "xor" | "xori" => "^",
        "sll" | "sllv" => "<<",
        "srl" | "srlv" | "sra" | "srav" => ">>",
        "mult" | "multu" => "*",
        "div" | "divu" => "/",
        "slt" | "slti" | "sltu" | "sltiu" => "<",
        _ => return None,
    })
}

/// What `_small_constant` answers: `Some(n)`, or `None` (Python `None`).
/// `Err(())`: an integer the port cannot parse like Python (keep the Python).
fn small_constant(text: &[char]) -> Result<Option<i128>, ()> {
    let (mnemonic, operands): (&[char], &[char]) = match find_char(text, ' ') {
        Some(p) => (&text[..p], &text[p + 1..]),
        None => (text, &[]),
    };
    let parts: Vec<&[char]> = operands.split(|&c| c == ',').map(strip).collect();
    let m: String = mnemonic.iter().collect();
    let parse = |t: &[char]| match py_int(t, 0) {
        PyInt::Value(v) => Ok(Some(v)),
        PyInt::Invalid => Ok(None),
        PyInt::Unknown => Err(()),
    };
    let zero = cs("$zero");
    if m == "move" && parts.len() == 2 && parts[1] == &zero[..] {
        return Ok(Some(0));
    }
    if matches!(m.as_str(), "addiu" | "ori" | "li") && parts.len() == 3 && parts[1] == &zero[..] {
        return parse(parts[2]);
    }
    if m == "li" && parts.len() == 2 {
        return parse(parts[1]);
    }
    Ok(None)
}

/// The tuples `edit_hint` returns.
#[derive(Debug, Clone, PartialEq)]
pub enum EditHint {
    /// `('constant', ours, theirs)`
    Constant(i128, i128),
    /// `('compare',)`
    Compare,
    /// `('width', bytes, signed or None)`
    Width(i64, Option<bool>),
    /// `('call',)`
    Call,
    /// `('operator', theirs, ours)`
    Operator(&'static str, &'static str),
    /// `('signed', target is signed)`
    Signed(bool),
}

/// `edit_hint(target_text, compiled_text)`: `Ok(None)` is Python `None`. `Err(())`: Python raises (`IndexError` on an
/// `slt` row without operands) or reads an integer in a way the port does not: keep the Python.
pub fn edit_hint(target_text: &[char], compiled_text: &[char]) -> Result<Option<EditHint>, ()> {
    let theirs_k = small_constant(target_text)?;
    let ours_k = small_constant(compiled_text)?;
    if let (Some(t), Some(o)) = (theirs_k, ours_k) {
        if t != o {
            return Ok(Some(EditHint::Constant(o, t)));
        }
    }
    let first = |t: &[char]| -> String { t[..find_char(t, ' ').unwrap_or(t.len())].iter().collect() };
    let (target, compiled) = (first(target_text), first(compiled_text));
    if target == compiled && (target == "slt" || target == "sltu") && target_text != compiled_text {
        let operands = |t: &[char]| -> Result<Vec<Vec<char>>, ()> {
            let p = find_char(t, ' ').ok_or(())?;
            Ok(t[p + 1..].split(|&c| c == ',').map(|x| strip(x).to_vec()).collect())
        };
        let ours = operands(compiled_text)?;
        let theirs = operands(target_text)?;
        if ours.len() == 3 && theirs.len() == 3 && ours[1] == theirs[2] && ours[2] == theirs[1] {
            return Ok(Some(EditHint::Compare));
        }
    }
    if let (Some(a), Some(b)) = (load_width(&target), load_width(&compiled)) {
        let _ = b;
        if target != compiled {
            return Ok(Some(EditHint::Width(a.0, a.1)));
        }
    }
    if BRANCH_NAMES.contains(&target.as_str()) && BRANCH_NAMES.contains(&compiled.as_str()) {
        return Ok(Some(EditHint::Compare));
    }
    if target == "jal" || target == "jalr" || compiled == "jal" || compiled == "jalr" {
        return Ok(Some(EditHint::Call));
    }
    if let (Some(theirs), Some(ours)) = (operator(&target), operator(&compiled)) {
        if theirs != ours {
            return Ok(Some(EditHint::Operator(theirs, ours)));
        }
        let unsigned = (target.ends_with('u') && !matches!(target.as_str(), "addu" | "subu" | "mult" | "div")) || target == "srl" || target == "srlv";
        return Ok(Some(EditHint::Signed(!unsigned)));
    }
    Ok(None)
}

/// `is_padding(code, big_endian)`.
pub fn is_padding(code: &[u8]) -> bool {
    !code.is_empty() && code.iter().all(|&b| b == 0)
}

// ------------------------------------------------------------------------------------------------------- dispatch

fn bytes_arg(a: &str) -> Vec<u8> {
    super::fmt::items(a).iter().map(|x| x.parse::<u8>().unwrap()).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let words = |x: &str| -> Vec<i64> { items(x).iter().map(|y| y.parse().unwrap()).collect() };
    match name {
        "mips.normalized_integer_lines" => {
            let lines: Vec<Vec<char>> = items(a[0]).iter().map(|x| text(x)).collect();
            Some(normalized_integer_lines(&lines).map_or("ni".into(), |r| tuple(&r.iter().map(|v| s(v)).collect::<Vec<_>>())))
        }
        "mips.abi_register_names" => Some(abi_register_names(&text(a[0])).map_or("ni".into(), |r| s(&r))),
        "mips.fields" => {
            let f = fields(int(a[0]) as i64);
            Some(format!("({},{},{},{},{})", f.0, f.1, f.2, f.3, f.4))
        }
        "mips.signed_immediate" => Some(i(signed_immediate(int(a[0]) as i64))),
        "mips.jump_target" => Some(i(jump_target(int(a[0]) as i64, int(a[1]) as i64))),
        "mips.is_frame" => Some(b(is_frame(int(a[0]) as i64))),
        "mips.jal_targets" => Some(list(&jal_targets(&words(a[0]), int(a[1]) as i64), |v| v.to_string())),
        "mips.padding_reason" => Some(opt(padding_reason(&bytes_arg(a[0])), |v| s(&cs(v)))),
        // `mips_handwritten.reason` is the crate's own port (the trapping arithmetic, self-clears and unsaved s registers)
        "mips.asm_reason" => {
            let handwritten = |body: &[u32]| super::mips_handwritten::reason(&body.iter().map(|w| *w as i64).collect::<Vec<_>>());
            let r = asm_reason(&bytes_arg(a[0]), boolean(a[1]), boolean(a[2]), &text(a[3]).iter().collect::<String>(), &text(a[4]).iter().collect::<String>(), &handwritten);
            Some(opt(r, |v| s(&cs(&v))))
        }
        "mips.boundary_reason" => Some(opt(boundary_reason(&bytes_arg(a[0]), boolean(a[1])), |v| s(&cs(v)))),
        "mips.prepared_call_arguments" => Some(i(prepared_call_arguments(&text(a[0]), &text(a[1])))),
        "mips.gcc_register_aliases" => Some(tuple(&gcc_register_aliases(int(a[0]) as i64).iter().map(|x| s(&cs(x))).collect::<Vec<_>>())),
        "mips.built_floats" => {
            let rows: Vec<Insn> = items(a[0]).iter().map(|r| {
                let p = items(r);
                Insn { mnemonic: text(p[0]), operands: text(p[1]) }
            }).collect();
            Some(built_floats(&rows).map_or("ni".into(), |r| format!("[{}]", r.iter().map(|(k, v)| format!("[{k},{v}]")).collect::<Vec<_>>().join(","))))
        }
        "mips.edit_hint" => Some(match edit_hint(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".into(),
            Ok(None) => "none".into(),
            Ok(Some(h)) => match h {
                EditHint::Constant(o, t) => format!("({},{o},{t})", s(&cs("constant"))),
                EditHint::Compare => format!("({})", s(&cs("compare"))),
                EditHint::Width(n, sg) => format!("({},{n},{})", s(&cs("width")), sg.map_or("none".into(), b)),
                EditHint::Call => format!("({})", s(&cs("call"))),
                EditHint::Operator(t, o) => format!("({},{},{})", s(&cs("operator")), s(&cs(t)), s(&cs(o))),
                EditHint::Signed(v) => format!("({},{})", s(&cs("signed")), b(v)),
            },
        }),
        "mips.is_padding" => Some(b(is_padding(&bytes_arg(a[0])))),
        "mips.raw_cop2" => Some(s(&raw_cop2(&text(a[0]), boolean(a[1])))),
        "mips.raw_doubles" => Some(s(&raw_doubles(&text(a[0]), boolean(a[1])))),
        // test-only: `valid` is "the word's top bit is clear" (the test stubs `rabbitizer` the same way)
        "mips.code_before" => {
            let r = code_before(&bytes_arg(a[0]), int(a[1]) as i64, int(a[2]) as i64, &|w| w & 0x8000_0000 == 0);
            Some(r.map_or("ni".into(), i))
        }
        _ => None,
    }
}
