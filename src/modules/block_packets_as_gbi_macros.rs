//! Rust-only repair: display-list packets written as one block each, `{ Gfx *g = cursor++; g->w0 = A; g->w1 = B; }`,
//! become the SDK's macros, and the runs the SDK writes with one composite macro become that macro.
//!
//! ```text
//! { Gfx *g = cur++; g->w0 = ((f & 7) << 21) | (((w - 1) & 0xFFF) | 0xFD100000); g->w1 = img; }
//! { Gfx *g = cur++; g->w0 = ((f & 7) << 21) | ((((b - a) * 2 + 9) >> 3 & 0x1FF) << 9) | 0xF5100000; g->w1 = 0x07000000; }
//! { .. 0xE6000000 .. } { .. 0xF4000000 .. } { .. 0xE7000000 .. } { .. 0xF5100000 .. } { .. 0xF2000000 .. }
//!                                    ->
//! gDPLoadTextureTile(cur++, img, f, G_IM_SIZ_16b, w, 0, a, t, b, u, 0, 0, 0, 0, 0, 0, 0);
//! ```
//!
//! A hand-written or machine-made block form (`gfx_reserved_packet_blocks`, `goto_carrier_tail_packets` and agents
//! write it) has every instruction's operands but not the macro's expression: `_SHIFTL` converts each field to
//! unsigned before its mask, the fields come in the macro's order, and a composite macro mentions an argument once for
//! each packet that uses it. GCC then evaluates a float argument's conversion where the macro mentions it and merges
//! the identical expansions of several switch arms. Case: a 375-instruction N64 texture drawer (SN GCC 2.7.2 -O2), a
//! `switch` whose three arms each load a texture tile and then one texture rectangle with float corners:
//! 14315 -> 540 as the macros, 300 with the arms' `s16` conversion locals written as casts in the arguments, 0 with the
//! other two corners given that cast too.
//!
//! The words are decoded by `gbi_macro_commands` (the same field tables as m2c's raw stores get). On top of it:
//! seven packets FD F5 E6 F4 E7 F5 F2 are `gDPLoadTextureTile` (or `_4b` when the load is 8-bit and the render tile
//! 4-bit), when the two tiles agree and the line field really is the macro's own function of the corners, checked by
//! evaluating both on sample values; six packets FD E8 F5 E6 F0 E7 are `gDPLoadTLUT_pal16` or `_pal256`. An assignment
//! standing between two packets of a run (a macro is one statement, so the source cannot have had it there) moves
//! before the macro, unless an earlier packet of that macro reads the name. Missing macros are defined before the
//! function, on the packet type the blocks use.
//!
//! A JSON rule cannot say this: the macro and its arguments come from decoding each word's bit fields, and the
//! composite needs the seven packets compared with each other. Proposals; the byte judge decides.

use super::csource::blank;
use super::gbi_macro_commands::{macros, masked_for, prelude, GFX};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "block_packets_as_gbi_macros",
    families: &["block_packets_as_gbi_macros"],
    needs: &["source", "name", "header"],
    order: 56,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "block_packets_as_gbi_macros";
type Text = Vec<char>;

pub(super) const COMPOSITES: &str = "#ifndef G_IM_SIZ_8b\n#define G_IM_SIZ_8b 1\n#endif\n#ifndef G_IM_SIZ_16b\n#define G_IM_SIZ_16b 2\n#endif\n#ifndef G_IM_SIZ_32b\n#define G_IM_SIZ_32b 3\n#endif\n\
#ifndef G_IM_SIZ_8b_TILE_BYTES\n#define G_IM_SIZ_8b_TILE_BYTES 1\n#endif\n#ifndef G_IM_SIZ_16b_TILE_BYTES\n#define G_IM_SIZ_16b_TILE_BYTES 2\n#endif\n#ifndef G_IM_SIZ_32b_TILE_BYTES\n#define G_IM_SIZ_32b_TILE_BYTES 2\n#endif\n\
#ifndef G_IM_SIZ_8b_LINE_BYTES\n#define G_IM_SIZ_8b_LINE_BYTES 1\n#endif\n#ifndef G_IM_SIZ_16b_LINE_BYTES\n#define G_IM_SIZ_16b_LINE_BYTES 2\n#endif\n#ifndef G_IM_SIZ_32b_LINE_BYTES\n#define G_IM_SIZ_32b_LINE_BYTES 2\n#endif\n\
#ifndef gDPLoadTextureTile\n#define gDPLoadTextureTile(pkt, timg, fmt, siz, width, height, uls, ult, lrs, lrt, pal, cms, cmt, masks, maskt, shifts, shiftt) { gDPSetTextureImage(pkt, fmt, siz, width, timg); gDPSetTile(pkt, fmt, siz, (((((lrs) - (uls) + 1) * siz##_TILE_BYTES) + 7) >> 3), 0, 7, 0, cmt, maskt, shiftt, cms, masks, shifts); gDPLoadSync(pkt); gDPLoadTile(pkt, 7, (uls) << 2, (ult) << 2, (lrs) << 2, (lrt) << 2); gDPPipeSync(pkt); gDPSetTile(pkt, fmt, siz, (((((lrs) - (uls) + 1) * siz##_LINE_BYTES) + 7) >> 3), 0, 0, pal, cmt, maskt, shiftt, cms, masks, shifts); gDPSetTileSize(pkt, 0, (uls) << 2, (ult) << 2, (lrs) << 2, (lrt) << 2); }\n#endif\n\
#ifndef gDPLoadTextureTile_4b\n#define gDPLoadTextureTile_4b(pkt, timg, fmt, width, height, uls, ult, lrs, lrt, pal, cms, cmt, masks, maskt, shifts, shiftt) { gDPSetTextureImage(pkt, fmt, 1, ((width) >> 1), timg); gDPSetTile(pkt, fmt, 1, (((((lrs) - (uls) + 1) >> 1) + 7) >> 3), 0, 7, 0, cmt, maskt, shiftt, cms, masks, shifts); gDPLoadSync(pkt); gDPLoadTile(pkt, 7, (uls) << 1, (ult) << 2, (lrs) << 1, (lrt) << 2); gDPPipeSync(pkt); gDPSetTile(pkt, fmt, 0, (((((lrs) - (uls) + 1) >> 1) + 7) >> 3), 0, 0, pal, cmt, maskt, shiftt, cms, masks, shifts); gDPSetTileSize(pkt, 0, (uls) << 2, (ult) << 2, (lrs) << 2, (lrt) << 2); }\n#endif\n\
#ifndef gDPLoadTLUT_pal16\n#define gDPLoadTLUT_pal16(pkt, pal, dram) { gDPSetTextureImage(pkt, 0, 2, 1, dram); gDPTileSync(pkt); gDPSetTile(pkt, 0, 0, 0, (256 + (((pal) & 0xf) * 16)), 7, 0, 0, 0, 0, 0, 0, 0); gDPLoadSync(pkt); gDPLoadTLUTCmd(pkt, 7, 15); gDPPipeSync(pkt); }\n#endif\n\
#ifndef gDPLoadTLUT_pal256\n#define gDPLoadTLUT_pal256(pkt, dram) { gDPSetTextureImage(pkt, 0, 2, 1, dram); gDPTileSync(pkt); gDPSetTile(pkt, 0, 0, 0, 256, 7, 0, 0, 0, 0, 0, 0, 0); gDPLoadSync(pkt); gDPLoadTLUTCmd(pkt, 7, 255); gDPPipeSync(pkt); }\n#endif\n";

/// One macro call, with the assignments that stood between its packets (or before it, inside the run).
#[derive(Clone, Debug)]
struct Item {
    name: String,
    args: Vec<String>,
    before: Vec<(String, String)>,
}

#[derive(Clone)]
struct Packet {
    start: usize,
    end: usize,
    kind: String,
    cursor: String,
    words: bool,
    w0: String,
    w1: String,
    gap: Vec<(String, String)>,
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The text without the parentheses that wrap all of it.
fn bare(text: &str) -> String {
    let mut t: Vec<char> = text.trim().chars().collect();
    loop {
        if t.first() != Some(&'(') || t.last() != Some(&')') {
            break;
        }
        let mut depth = 0i32;
        let mut closes_at_end = true;
        for (i, &c) in t.iter().enumerate() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < t.len() {
                        closes_at_end = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if !closes_at_end {
            break;
        }
        t = t[1..t.len() - 1].iter().collect::<String>().trim().chars().collect();
    }
    t.into_iter().collect()
}

/// A C integer literal's value (hexadecimal or decimal, `U`/`L` suffixes), through wrapping parentheses.
fn num(text: &str) -> Option<i128> {
    let t = bare(text);
    let t = t.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) || (t.len() > 1 && t.starts_with('0')) {
        return None;
    }
    t.parse().ok()
}

/// The binary operators of `text` outside every bracket, each with its place.
fn top_operators(text: &[char]) -> Vec<(usize, String)> {
    let (mut out, mut depth, mut i) = (vec![], 0i32, 0usize);
    let mut operand_before = false;
    while i < text.len() {
        let c = text[i];
        let two: String = text[i..(i + 2).min(text.len())].iter().collect();
        if c == '(' || c == '[' {
            depth += 1;
            operand_before = false;
        } else if c == ')' || c == ']' {
            depth -= 1;
            operand_before = true;
        } else if c.is_whitespace() {
        } else if two == "->" {
            i += 1;
        } else if c.is_alphanumeric() || c == '_' || c == '.' {
            operand_before = true;
        } else {
            let op = if ["<<", ">>", "<=", ">=", "==", "!=", "&&", "||"].contains(&two.as_str()) { two } else { c.to_string() };
            if depth == 0 && operand_before {
                out.push((i, op.clone()));
            }
            i += op.chars().count() - 1;
            operand_before = false;
        }
        i += 1;
    }
    out
}

/// `X` when `text` is `X << k` (or `X * 2^k`, or a literal that is a multiple of it).
fn unshifted(text: &str, k: u32) -> Option<String> {
    let t = bare(text);
    if let Some(n) = num(&t) {
        return (n % (1 << k) == 0).then(|| (n >> k).to_string());
    }
    let chars: Vec<char> = t.chars().collect();
    let ops = top_operators(&chars);
    let (at, op) = ops.last()?;
    let right: String = chars[at + op.chars().count()..].iter().collect();
    let left: String = chars[..*at].iter().collect();
    let allowed: &[&str] = match op.as_str() {
        "<<" if num(&right) == Some(k as i128) => &["<<", ">>", "+", "-", "*", "/", "%"],
        "*" if num(&right) == Some(1 << k) => &["*", "/", "%"],
        _ => return None,
    };
    ops[..ops.len() - 1].iter().all(|(_, o)| allowed.contains(&o.as_str())).then(|| bare(&left))
}

/// `X` when `text` is `X >> 1`, or twice a literal.
fn doubled(text: &str) -> Option<String> {
    let t = bare(text);
    if let Some(n) = num(&t) {
        return Some((n * 2).to_string());
    }
    let chars: Vec<char> = t.chars().collect();
    let ops = top_operators(&chars);
    let (at, op) = ops.last()?;
    let right: String = chars[at + op.chars().count()..].iter().collect();
    if op != ">>" || num(&right) != Some(1) || !ops[..ops.len() - 1].iter().all(|(_, o)| ["<<", ">>", "+", "-", "*", "/", "%"].contains(&o.as_str())) {
        return None;
    }
    Some(bare(&chars[..*at].iter().collect::<String>()))
}

const ROUNDS: i128 = 64;
const TYPE_WORDS: &[&str] = &["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "int", "unsigned", "signed", "short", "char", "long", "f32", "float"];

/// A small integer evaluator for a packet field's expression: names and members take the sample values `env` gives,
/// casts to scalar types are read through. `None` for anything else (a call, a comparison, a conditional).
struct Eval<'a> {
    t: Vec<char>,
    at: usize,
    env: &'a dyn Fn(&str) -> i128,
}

impl Eval<'_> {
    fn skip(&mut self) {
        while self.at < self.t.len() && self.t[self.at].is_whitespace() {
            self.at += 1;
        }
    }
    fn eat(&mut self, op: &str) -> bool {
        self.skip();
        let o: Vec<char> = op.chars().collect();
        if self.t[self.at.min(self.t.len())..].starts_with(&o) {
            // `<` of `<<`, `&` of `&&` and `|` of `||` are other operators
            let next = self.t.get(self.at + o.len()).copied();
            if o.len() == 1 && matches!(o[0], '&' | '|') && next == Some(o[0]) {
                return false;
            }
            self.at += o.len();
            return true;
        }
        false
    }
    fn level(&mut self, depth: usize) -> Option<i128> {
        const LEVELS: &[&[&str]] = &[&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"], &["*", "/", "%"]];
        if depth == LEVELS.len() {
            return self.unary();
        }
        let mut value = self.level(depth + 1)?;
        loop {
            let Some(op) = LEVELS[depth].iter().find(|op| self.eat(op)) else { return Some(value) };
            let right = self.level(depth + 1)?;
            value = match *op {
                "|" => value | right,
                "^" => value ^ right,
                "&" => value & right,
                "<<" => value.checked_shl(u32::try_from(right).ok().filter(|r| *r < 64)?)?,
                ">>" => value >> u32::try_from(right).ok().filter(|r| *r < 64)?,
                "+" => value.checked_add(right)?,
                "-" => value.checked_sub(right)?,
                "*" => value.checked_mul(right)?,
                "/" => value.checked_div(right)?,
                _ => value.checked_rem(right)?,
            };
        }
    }
    fn unary(&mut self) -> Option<i128> {
        self.skip();
        if self.eat("-") {
            return self.unary().map(|v| -v);
        }
        if self.eat("+") {
            return self.unary();
        }
        if self.eat("~") {
            return self.unary().map(|v| !v);
        }
        if self.t.get(self.at) == Some(&'(') {
            // a cast to a scalar type
            let close = (self.at..self.t.len()).find(|&i| self.t[i] == ')')?;
            let inner: String = self.t[self.at + 1..close].iter().collect();
            let words: Vec<&str> = inner.split_whitespace().collect();
            if !words.is_empty() && words.iter().all(|w| TYPE_WORDS.contains(w)) {
                self.at = close + 1;
                return self.unary();
            }
            self.at += 1;
            let value = self.level(0)?;
            return self.eat(")").then_some(value);
        }
        let start = self.at;
        while self.at < self.t.len() {
            let c = self.t[self.at];
            if c.is_alphanumeric() || c == '_' || c == '.' {
                self.at += 1;
            } else if c == '-' && self.t.get(self.at + 1) == Some(&'>') && self.at > start {
                self.at += 2;
            } else {
                break;
            }
        }
        if self.at == start {
            return None;
        }
        let word: String = self.t[start..self.at].iter().collect();
        self.skip();
        if matches!(self.t.get(self.at), Some('(') | Some('[')) {
            return None;
        }
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            return num(&word);
        }
        Some((self.env)(&word))
    }
}

fn eval(text: &str, round: i128) -> Option<i128> {
    let env = move |name: &str| {
        let seed = name.bytes().fold(7i128, |a, b| (a * 31 + b as i128) % 9973);
        // another value each round, so two names' difference runs through every remainder a shift can drop
        1 + (seed * (round + 1) * 2_654_435_761 + round * 40_503) % 1021
    };
    let mut e = Eval { t: text.chars().collect(), at: 0, env: &env };
    let value = e.level(0)?;
    e.skip();
    (e.at == e.t.len()).then_some(value)
}

/// Two expressions that are the same text, or the same value on every sample.
fn same(a: &str, b: &str) -> bool {
    bare(a) == bare(b) || (0..ROUNDS).all(|r| eval(a, r).is_some() && eval(a, r) == eval(b, r))
}

/// `line` is what the macro computes from the corners: `((lrs - uls + 1) * bytes + 7) >> 3`, or the 4-bit form.
fn line_of(line: &str, uls: &str, lrs: &str, bytes: i128) -> bool {
    (0..ROUNDS).all(|r| {
        let (Some(l), Some(a), Some(b)) = (eval(line, r), eval(uls, r), eval(lrs, r)) else { return false };
        let texels = if bytes == 0 { (b - a + 1) >> 1 } else { (b - a + 1) * bytes };
        l == (texels + 7) >> 3
    })
}

/// `(w - 1) + 1`, which the decoder writes for a width field, as `w`.
fn width_of(text: &str) -> String {
    let t = bare(text);
    if let Some(inner) = t.strip_suffix(" + 1") {
        let inner = bare(inner);
        let chars: Vec<char> = inner.chars().collect();
        if let Some((at, op)) = top_operators(&chars).last() {
            if op == "-" && num(&chars[at + 1..].iter().collect::<String>()) == Some(1) {
                return bare(&chars[..*at].iter().collect::<String>());
            }
        }
    }
    t
}

fn is(item: &Item, name: &str, args: usize) -> bool {
    item.name == name && item.args.len() == args
}

/// Seven macros that are one texture tile load.
fn tile_load(w: &[Item]) -> Option<Item> {
    let shape = is(&w[0], "gDPSetTextureImage", 4) && is(&w[1], "gDPSetTile", 12) && is(&w[2], "gDPLoadSync", 0) && is(&w[3], "gDPLoadTile", 5)
        && is(&w[4], "gDPPipeSync", 0) && is(&w[5], "gDPSetTile", 12) && is(&w[6], "gDPSetTileSize", 5);
    if !shape {
        return None;
    }
    let (image, load, tile, render, size) = (&w[0].args, &w[1].args, &w[3].args, &w[5].args, &w[6].args);
    let fmt = bare(&image[0]);
    if !same(&load[0], &fmt) || !same(&render[0], &fmt) || load[6..] != render[6..] {
        return None;
    }
    let fixed = num(&load[3]) == Some(0) && num(&load[4]) == Some(7) && num(&load[5]) == Some(0) && num(&tile[0]) == Some(7)
        && num(&render[3]) == Some(0) && num(&render[4]) == Some(0) && num(&size[0]) == Some(0);
    if !fixed {
        return None;
    }
    let sizes = (num(&image[1])?, num(&load[1])?, num(&render[1])?);
    let four = sizes == (1, 1, 0);
    if !four && !(sizes.0 == sizes.1 && sizes.1 == sizes.2 && (1..=3).contains(&sizes.0)) {
        return None;
    }
    let corners: Vec<String> = size[1..].iter().map(|c| unshifted(c, 2)).collect::<Option<_>>()?;
    for (i, corner) in corners.iter().enumerate() {
        let by = if four && i % 2 == 0 { 1 } else { 2 };
        if !same(&unshifted(&tile[i + 1], by)?, corner) {
            return None;
        }
    }
    let bytes = if four { 0 } else if sizes.0 == 1 { 1 } else { 2 };
    if !line_of(&load[2], &corners[0], &corners[2], bytes) || !line_of(&render[2], &corners[0], &corners[2], bytes) {
        return None;
    }
    let mut args = vec![bare(&image[3]), fmt];
    if four {
        args.push(doubled(&width_of(&image[2]))?);
    } else {
        args.push(["G_IM_SIZ_8b", "G_IM_SIZ_16b", "G_IM_SIZ_32b"][sizes.0 as usize - 1].to_string());
        args.push(width_of(&image[2]));
    }
    args.push("0".to_string());
    args.extend(corners);
    // pal, cms, cmt, masks, maskt, shifts, shiftt from palette, cmt, maskt, shiftt, cms, masks, shifts
    args.extend([5, 9, 6, 10, 7, 11, 8].iter().map(|&i| bare(&render[i])));
    Some(Item { name: if four { "gDPLoadTextureTile_4b" } else { "gDPLoadTextureTile" }.to_string(), args, before: w.iter().flat_map(|i| i.before.clone()).collect() })
}

/// Six macros that load a palette.
fn palette_load(w: &[Item]) -> Option<Item> {
    let shape = is(&w[0], "gDPSetTextureImage", 4) && is(&w[1], "gDPTileSync", 0) && is(&w[2], "gDPSetTile", 12) && is(&w[3], "gDPLoadSync", 0)
        && is(&w[4], "gDPLoadTLUTCmd", 2) && is(&w[5], "gDPPipeSync", 0);
    if !shape {
        return None;
    }
    let (image, tile, load) = (&w[0].args, &w[2].args, &w[4].args);
    let zero = |a: &String| num(a) == Some(0);
    if num(&image[0]) != Some(0) || num(&image[1]) != Some(2) || num(&width_of(&image[2])) != Some(1) || num(&load[0]) != Some(7) {
        return None;
    }
    if !tile[..3].iter().all(zero) || num(&tile[4]) != Some(7) || !tile[5..].iter().all(zero) {
        return None;
    }
    let (memory, count) = (num(&tile[3])?, num(&load[1])?);
    let before = w.iter().flat_map(|i| i.before.clone()).collect();
    let image = bare(&image[3]);
    match count {
        15 if (256..512).contains(&memory) && memory % 16 == 0 => Some(Item { name: "gDPLoadTLUT_pal16".to_string(), args: vec![((memory - 256) / 16).to_string(), image], before }),
        255 if memory == 256 => Some(Item { name: "gDPLoadTLUT_pal256".to_string(), args: vec![image], before }),
        _ => None,
    }
}

/// The composite macro that these single-packet macros (name, arguments after the cursor) are, for a source that has
/// them already.
pub(super) fn composite(calls: &[(String, Vec<String>)]) -> Option<(String, Vec<String>)> {
    let items: Vec<Item> = calls.iter().map(|(name, args)| Item { name: name.clone(), args: args.clone(), before: vec![] }).collect();
    let found = match items.len() {
        7 => tile_load(&items),
        6 => palette_load(&items),
        _ => None,
    }?;
    Some((found.name, found.args))
}

fn fold(items: Vec<Item>) -> Vec<Item> {
    let (mut out, mut i) = (vec![], 0);
    while i < items.len() {
        if i + 7 <= items.len() {
            if let Some(found) = tile_load(&items[i..i + 7]) {
                out.push(found);
                i += 7;
                continue;
            }
        }
        if i + 6 <= items.len() {
            if let Some(found) = palette_load(&items[i..i + 6]) {
                out.push(found);
                i += 6;
                continue;
            }
        }
        out.push(items[i].clone());
        i += 1;
    }
    out
}

fn mentions(text: &str, name: &str) -> bool {
    re(&format!(r"(?<![\w.>]){name}\b")).search(&cs(text), 0).is_some()
}

/// The block packets of the body, each with the plain assignments that stand between it and the packet before.
fn packets(clean: &[char]) -> Vec<Packet> {
    let block = re(concat!(
        r"\{\s*(\w+)\s*\*\s*(\w+)\s*=\s*(?:\(\s*\w+\s*\*\s*\)\s*)?\(?\s*([A-Za-z_]\w*(?:(?:->|\.)\w+)*)\s*\+\+\s*\)?\s*;",
        r"\s*(\w+)\s*->\s*(words\s*\.\s*)?w0\s*=(?!=)\s*([^;{}]+?)\s*;",
        r"\s*(\w+)\s*->\s*(words\s*\.\s*)?w1\s*=(?!=)\s*([^;{}]+?)\s*;\s*\}"
    ));
    let assignment = re(r"\A\s*([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}=]+?)\s*\Z");
    let mut out: Vec<Packet> = vec![];
    for m in block.find_all(clean) {
        let g = |k: usize| st(group(clean, &m, k));
        if g(2) != g(4) || g(2) != g(7) || g(5).is_empty() != g(8).is_empty() {
            continue;
        }
        let (start, end) = (m[0].unwrap_or(0), m[1].unwrap_or(0));
        // the statements since the packet before: all plain assignments, or this packet starts a run of its own
        let mut gap = vec![];
        if let Some(last) = out.last() {
            let between: String = clean[last.end..start].iter().collect();
            let mut parts: Vec<&str> = between.split(';').collect();
            let tail = parts.pop().unwrap_or("");
            let plain: Option<Vec<(String, String)>> = parts.iter().map(|p| {
                let chars = cs(p);
                assignment.search(&chars, 0).map(|a| (st(group(&chars, &a, 1)), st(group(&chars, &a, 2))))
            }).collect();
            match plain {
                Some(list) if tail.trim().is_empty() && last.kind == g(1) && last.cursor == g(3) => gap = list,
                _ => gap = vec![("".to_string(), "".to_string())],
            }
        } else {
            gap = vec![("".to_string(), "".to_string())];
        }
        out.push(Packet { start, end, kind: g(1), cursor: g(3), words: !g(5).is_empty(), w0: g(6), w1: g(9), gap });
    }
    out
}

/// The macros of one run of packets, composites folded; `None` when nothing of it decodes.
fn run_items(run: &[Packet], clean: &[char], used: &mut Vec<&'static str>) -> Option<Vec<Item>> {
    let masked = masked_for(clean);
    let commands: Vec<(Text, Text)> = run.iter().map(|p| (cs(&p.w0), cs(&p.w1))).collect();
    let decoded = macros(&commands, &masked, false).ok()?;
    if decoded.iter().all(|c| c.0 == "gRawWords") {
        return None;
    }
    let (mut items, mut at) = (vec![], 0usize);
    for (name, args) in &decoded {
        let count = if name.starts_with("gSPTextureRectangle") { 3 } else { 1 };
        let mut before = vec![];
        for k in at..at + count {
            for (set, value) in if k == 0 { &[][..] } else { &run[k].gap[..] } {
                // moved before the macro: no earlier packet of the macro may read it, and it may not read the cursor
                if run[at..k].iter().any(|p| mentions(&p.w0, set) || mentions(&p.w1, set)) || mentions(value, &run[0].cursor) {
                    return None;
                }
                before.push((set.clone(), value.clone()));
            }
        }
        at += count;
        if !used.contains(name) {
            used.push(name);
        }
        let mut args: Vec<String> = args.iter().map(|a| st(a)).collect();
        if *name == "gDPSetTextureImage" && args.len() == 4 {
            args[2] = width_of(&args[2]);
        }
        items.push(Item { name: name.to_string(), args, before });
    }
    Some(fold(items))
}

/// With `inline`, a narrow local set between the packets is written as its cast in the arguments; with `unify`, the
/// other corners of a tile load that are converted to a word take that cast too.
fn respell(items: &mut [Item], clean: &[char], unify: bool, gone: &mut Vec<String>) {
    let body: String = clean.iter().collect();
    for item in items.iter_mut() {
        let mut casts: Vec<String> = vec![];
        let mut kept = vec![];
        for (name, value) in std::mem::take(&mut item.before) {
            let declared = re(&format!(r"(?:\A|[;{{}}])\s*([su](?:8|16))\s+(?:\w+\s*,\s*)*{name}\s*[;,]")).search(&cs(&body), 0).map(|m| st(group(&cs(&body), &m, 1)));
            let used = item.args.iter().any(|a| mentions(a, &name));
            match declared {
                Some(kind) if used && !value.contains(',') => {
                    let plain = value.chars().all(|c| c.is_alphanumeric() || c == '_');
                    let cast = if plain { format!("({kind}){value}") } else { format!("({kind})({value})") };
                    let word = re(&format!(r"(?<![\w.>]){name}\b"));
                    for a in item.args.iter_mut() {
                        let chars = cs(a);
                        let mut out = String::new();
                        let mut from = 0;
                        for m in word.find_all(&chars) {
                            out.extend(&chars[from..m[0].unwrap_or(0)]);
                            out.push_str(&cast);
                            from = m[1].unwrap_or(0);
                        }
                        out.extend(&chars[from..]);
                        *a = out;
                    }
                    if !casts.contains(&kind) {
                        casts.push(kind);
                    }
                    if !gone.contains(&name) {
                        gone.push(name);
                    }
                }
                _ => kept.push((name, value)),
            }
        }
        item.before = kept;
        if unify && casts.len() == 1 && item.name.starts_with("gDPLoadTextureTile") {
            let first = if item.name.ends_with("_4b") { 4 } else { 5 };
            let word = re(r"\A\((?:s32|u32|int)\)\s*(\w+|\([^()]*\))\Z");
            for a in item.args[first..first + 4].iter_mut() {
                let chars = cs(a);
                if let Some(m) = word.search(&chars, 0) {
                    *a = format!("({}){}", casts[0], st(group(&chars, &m, 1)));
                }
            }
        }
    }
}

/// `variants(source, name, header='')`: the macros; then with the conversion locals as casts; then with the other
/// corners cast alike.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(close) = part.clean[..part.end].iter().rposition(|&c| c == '}') else { return vec![] };
    let offset = part.opening + 1;
    let raw: Text = part.source[offset..close].to_vec();
    if !raw.iter().collect::<String>().contains("w0") {
        return vec![];
    }
    let clean = blank(&raw);
    let all = packets(&clean);
    if all.is_empty() || all.iter().any(|p| p.kind != all[0].kind || p.words != all[0].words) {
        return vec![];
    }
    let mut runs: Vec<Vec<Packet>> = vec![];
    for p in all {
        match runs.last_mut() {
            Some(run) if p.gap.first().map_or(true, |g| !g.0.is_empty()) => run.push(p),
            _ => runs.push(vec![p]),
        }
    }
    let mut used: Vec<&'static str> = vec![];
    let planned: Vec<(usize, usize, String, Vec<Item>)> = runs.iter().filter_map(|run| {
        let items = run_items(run, &clean, &mut used)?;
        Some((run[0].start, run[run.len() - 1].end, run[0].cursor.clone(), items))
    }).collect();
    if planned.is_empty() {
        return vec![];
    }
    let (kind, words) = (runs[0][0].kind.clone(), runs[0][0].words);
    let composite = planned.iter().any(|r| r.3.iter().any(|i| i.name.starts_with("gDPLoadTextureTile") || i.name.starts_with("gDPLoadTLUT_")));
    let mut top: String = prelude(&used, header, &part.source[..part.opening]).iter().collect();
    if kind != "Gfx" {
        top = top.replace(&format!("{GFX}\n"), "").replace("Gfx *_g = (Gfx *)", &format!("{kind} *_g = ({kind} *)"));
    }
    if !words {
        top = top.replace("_g->words.", "_g->");
    }
    if composite {
        top.push_str(COMPOSITES);
    }
    let line = part.source[..part.opening].iter().enumerate().rev().find(|(i, &c)| c == '\n' && part.source.get(i + 1).is_some_and(|c| !c.is_whitespace() && *c != '{')).map_or(0, |p| p.0 + 1);
    let mut children: Vec<Text> = vec![];
    for mode in 0..3 {
        let mut gone: Vec<String> = vec![];
        let mut edits: Vec<Edit> = vec![(line, line, cs(&top))];
        for (start, end, cursor, items) in &planned {
            let mut items = items.clone();
            if mode > 0 {
                respell(&mut items, &clean, mode == 2, &mut gone);
            }
            let lead: String = raw[..*start].iter().rev().take_while(|c| **c == ' ' || **c == '\t').collect::<String>().chars().rev().collect();
            let own_line = raw[..*start].iter().rev().find(|c| **c != ' ' && **c != '\t').map_or(true, |c| *c == '\n');
            let join = if own_line { format!("\n{lead}") } else { " ".to_string() };
            let mut lines: Vec<String> = vec![];
            for item in &items {
                lines.extend(item.before.iter().map(|(n, v)| format!("{n} = {v};")));
                let args: String = item.args.iter().map(|a| format!(", {a}")).collect();
                lines.push(format!("{}({cursor}++{args});", item.name));
            }
            edits.push((offset + start, offset + end, cs(&lines.join(&join))));
        }
        let mut child = edit(source, &edits);
        // a local every use of which became a cast: without its declaration, or no child while something else reads it
        let mut whole = true;
        for local in &gone {
            let Some(now) = view(&child, name) else { whole = false; break };
            let body: Text = now.clean[now.opening..now.end].to_vec();
            let uses = re(&format!(r"(?<![\w.>]){local}\b")).find_all(&body);
            let declaration = re(&format!(r"\n[ \t]*[su](?:8|16)\s+{local}\s*;[ \t]*(?=\n)")).search(&body, 0);
            match declaration {
                Some(d) if uses.len() == 1 => child = edit(&child, &[(now.opening + d[0].unwrap_or(0), now.opening + d[1].unwrap_or(0), vec![])]),
                _ => { whole = false; break }
            }
        }
        if whole && !children.contains(&child) {
            children.push(child);
        }
    }
    children.into_iter().map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "block_packets_as_gbi_macros.variants" => {
            let h = text(a.get(2).copied().unwrap_or(""));
            let v = variants(&text(a[0]), &text(a[1]), &h);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    const HEAD: &str = "typedef struct { u32 w0; u32 w1; } Pkt;\nextern Pkt *cur;\n";

    fn load(siz: &str, line: &str) -> String {
        format!("    {{ Pkt *g = cur++; g->w0 = ((fmt & 7) << 21) | (((w - 1) & 0xFFF) | 0xFD{siz}0000); g->w1 = img; }}\n    b = bf;\n    a = af;\n    {{ Pkt *g = cur++; g->w0 = ((fmt & 7) << 21) | (({line} & 0x1FF) << 9) | 0xF5{siz}0000; g->w1 = 0x07000000; }}\n    {{ Pkt *g = cur++; g->w0 = 0xE6000000; g->w1 = 0; }}\n    {{ Pkt *g = cur++; g->w0 = (((a << 2) & 0xFFF) << 12) | ((((s32)t << 2) & 0xFFF) | 0xF4000000); g->w1 = (((b << 2) & 0xFFF) << 12) | ((((s32)u << 2) & 0xFFF) | 0x07000000); }}\n    {{ Pkt *g = cur++; g->w0 = 0xE7000000; g->w1 = 0; }}\n    {{ Pkt *g = cur++; g->w0 = ((fmt & 7) << 21) | (({line} & 0x1FF) << 9) | 0xF5{siz}0000; g->w1 = 0; }}\n    {{ Pkt *g = cur++; g->w0 = (((a << 2) & 0xFFF) << 12) | ((((s32)t << 2) & 0xFFF) | 0xF2000000); g->w1 = (((b << 2) & 0xFFF) << 12) | (((s32)u << 2) & 0xFFF); }}\n")
    }

    #[test]
    fn seven_block_packets_become_one_tile_load_and_three_a_rectangle() {
        let body = load("10", "(((b - a) * 2 + 9) >> 3)");
        let source = format!("{HEAD}void f(f32 x, f32 af, f32 bf, f32 t, f32 u, s32 img, s16 w, s16 fmt) {{\n    s16 a;\n    s16 b;\n\n{body}    {{ Pkt *g = cur++; g->w0 = ((((u32)(x * 4.0f)) & 0xFFF) << 12) | ((((u32)(u * 4.0f)) & 0xFFF) | 0xE4000000); g->w1 = ((((u32)(af * 4.0f)) & 0xFFF) << 12) | (((u32)(t * 4.0f)) & 0xFFF); }}\n    {{ Pkt *g = cur++; g->w0 = 0xB4000000; g->w1 = ((u32)(af * 32.0f) << 16) | (((u32)(t * 32.0f)) & 0xFFFF); }}\n    {{ Pkt *g = cur++; g->w0 = 0xB3000000; g->w1 = ((u32)(bf * 1024.0f) << 16) | (((u32)(u * 1024.0f)) & 0xFFFF); }}\n}}\n");
        let v = child(&source);
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].contains("    b = bf;\n    a = af;\n    gDPLoadTextureTile(cur++, img, fmt, G_IM_SIZ_16b, w, 0, a, (s32)t, b, (s32)u, 0, 0, 0, 0, 0, 0, 0);\n"), "{}", v[0]);
        assert!(v[0].contains("gSPTextureRectangleF3D(cur++, af * 4.0f, t * 4.0f, x * 4.0f, u * 4.0f, 0, af * 32.0f, t * 32.0f, bf * 1024.0f, u * 1024.0f);"), "{}", v[0]);
        // the macros are defined on the blocks' own packet type, and nothing is left of the blocks
        assert!(v[0].contains("Pkt *_g = (Pkt *)(pkt); _g->w0 =") && !v[0].contains("words") && !v[0].contains("} Gfx;"), "{}", v[0]);
        assert!(v[0].contains("#ifndef gDPLoadTextureTile\n") && !v[0].contains("Pkt *g = cur++"), "{}", v[0]);
        assert!(v[1].contains("gDPLoadTextureTile(cur++, img, fmt, G_IM_SIZ_16b, w, 0, (s16)af, (s32)t, (s16)bf, (s32)u, 0,") && !v[1].contains("s16 a;") && !v[1].contains("a = af;"), "{}", v[1]);
        assert!(v[2].contains("gDPLoadTextureTile(cur++, img, fmt, G_IM_SIZ_16b, w, 0, (s16)af, (s16)t, (s16)bf, (s16)u, 0,"), "{}", v[2]);
    }

    #[test]
    fn the_line_field_must_be_the_macros_own() {
        // 8-bit texels: one byte each
        let source = format!("{HEAD}void f(s32 af, s32 bf, s32 t, s32 u, s32 img, s16 w, s16 fmt) {{\n    s32 a;\n    s32 b;\n\n{}}}\n", load("08", "((b - a + 8) >> 3)"));
        let v = child(&source);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("gDPLoadTextureTile(cur++, img, fmt, G_IM_SIZ_8b, w, 0, a, (s32)t, b, (s32)u, 0, 0, 0, 0, 0, 0, 0);"), "{}", v[0]);
        // another line: the seven macros stay apart
        let source = format!("{HEAD}void f(s32 af, s32 bf, s32 t, s32 u, s32 img, s16 w, s16 fmt) {{\n    s32 a;\n    s32 b;\n\n{}}}\n", load("08", "((b - a + 9) >> 3)"));
        let v = child(&source);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(!v[0].contains("gDPLoadTextureTile(") && v[0].contains("gDPSetTileSize(cur++, 0, a << 2, (s32)t << 2, b << 2, (s32)u << 2);"), "{}", v[0]);
    }

    #[test]
    fn a_palette_load_and_a_four_bit_tile() {
        let source = format!("{HEAD}void f(Rec *r) {{\n    {{ Pkt *g = cur++; g->w0 = 0xFD100000; g->w1 = r->lut; }}\n    {{ Pkt *g = cur++; g->w0 = 0xE8000000; g->w1 = 0; }}\n    {{ Pkt *g = cur++; g->w0 = 0xF5000100; g->w1 = 0x07000000; }}\n    {{ Pkt *g = cur++; g->w0 = 0xE6000000; g->w1 = 0; }}\n    {{ Pkt *g = cur++; g->w0 = 0xF0000000; g->w1 = 0x0703C000; }}\n    {{ Pkt *g = cur++; g->w0 = 0xE7000000; g->w1 = 0; }}\n    {{ Pkt *g = cur++; g->w0 = 0xFD480000 | (((r->w >> 1) - 1) & 0xFFF); g->w1 = r->img; }}\n    {{ Pkt *g = cur++; g->w0 = 0xF5480000 | (((((r->w - 1 + 1) >> 1) + 7) >> 3) & 0x1FF) << 9; g->w1 = 0x07014060; }}\n    {{ Pkt *g = cur++; g->w0 = 0xE6000000; g->w1 = 0; }}\n    {{ Pkt *g = cur++; g->w0 = 0xF4000000; g->w1 = 0x07000000 | (((r->w - 1) * 2) & 0xFFF) << 12 | ((r->h - 1) * 4) & 0xFFF; }}\n    {{ Pkt *g = cur++; g->w0 = 0xE7000000; g->w1 = 0; }}\n    {{ Pkt *g = cur++; g->w0 = 0xF5400000 | (((((r->w - 1 + 1) >> 1) + 7) >> 3) & 0x1FF) << 9; g->w1 = 0x14060; }}\n    {{ Pkt *g = cur++; g->w0 = 0xF2000000; g->w1 = ((((r->w - 1) * 4) & 0xFFF) << 12) | (((r->h - 1) * 4) & 0xFFF); }}\n}}\n");
        let v = child(&source);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("gDPLoadTLUT_pal16(cur++, 0, r->lut);"), "{}", v[0]);
        assert!(v[0].contains("gDPLoadTextureTile_4b(cur++, r->img, 2, r->w, 0, 0, 0, r->w - 1, r->h - 1, 0, 0, 0, 6, 5, 0, 0);"), "{}", v[0]);
    }

    #[test]
    fn declines_without_a_decodable_block_packet() {
        assert!(child(&format!("{HEAD}void f(s32 a, s32 b) {{\n    {{ Pkt *g = cur++; g->w0 = a; g->w1 = b; }}\n}}\n")).is_empty());
        assert!(child(&format!("{HEAD}void f(s32 a) {{\n    Pkt *g = cur++;\n    g->w0 = 0xE7000000;\n    g->w1 = 0;\n}}\n")).is_empty());
        // an assignment between two packets of a rectangle that the first packet reads cannot move before it
        assert!(child(&format!("{HEAD}void f(s32 x, s32 y) {{\n    {{ Pkt *g = cur++; g->w0 = ((x & 0xFFF) << 12) | ((y & 0xFFF) | 0xE4000000); g->w1 = 0; }}\n    x = y;\n    {{ Pkt *g = cur++; g->w0 = 0xB4000000; g->w1 = x; }}\n    {{ Pkt *g = cur++; g->w0 = 0xB3000000; g->w1 = 0x04000400; }}\n}}\n")).is_empty());
    }
}
