//! Seven display-list packets written as SDK's `gDPLoadTextureTile` (or its 4-bit form), with the arguments read out of the words.
//!
//! m2c shows what cse left of the macro's arithmetic: `(width + 1) >> 1` for `((s + width) - s + 1) >> 1`, one mask fewer, a row pointer
//! kept in a local where the macro names the row eight times. No edit of single words gives the original back, as its
//! instructions follow from every argument being written out at each use. So the words are decoded instead: the run set image, set tile, load
//! sync, load tile, pipe sync, set tile, set tile size (`slot_cursor_packets` writes such runs one block a packet) gives format, size, image,
//! width, the upper left corner and what is added to it, and the macro is written with those. Every local a word reads is
//! replaced by its value first; a width or height kept masked (`w & 0xFFFF`) becomes a `u16` local, set once in front of all the loads that share it.
//!
//! Children: the corner read unsigned (`srl` for the line's shifts) and as the draft has it, each with either local set first.
//! A run whose image, tile, sync or size command isn't there, or whose two tiles have different modes, declines.
//! Case: a glyph loader with one load per texel size, 422 instructions (KMC GCC 2.7.2): 12397 -> 0 in one child.
//!
//! With 0xF3 in fourth place the run is the SDK's `gDPLoadTextureBlock`: its highest texel, line and corner are taken as they are, and
//! the draft's `if (n >= 0x800) { n = 0x7FF; }` between the words goes back into the word as the macro's `MIN(n, 0x7FF)`.
//!
//! `returned_cursor_tile_load` does the same for a function that is given the cursor and returns it (`gfx = f(gfx, size, ..)`), whose packets
//! m2c writes at `gfx + K` through a local each, with the arms joined by gotos at a shared tail. No path is rebuilt as C: each is followed
//! from the entry to its return with the locals' values, its words are put in order by their offsets, and one macro a path is
//! written, in a `switch` where every branch compares the same value with constants. The far corner of a load whose draft lost that value is the image's
//! width less one. A parameter used only narrowed is declared that wide, in a child of its own.
//! Case: a tile loader of 213 instructions (SN GCC 2.8.1): 12491 -> 0 in one child.
use super::c_tree::*;
use super::integer_repair_support::view;
use super::slot_cursor_packets::{as_fields, assigned, effects, leaves, sets, shared_ends, unread};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
pub(super) type Env = BTreeMap<String, E>;

const FAMILY: &str = "packet_run_tile_load";
const RETURNED: &str = "returned_cursor_tile_load";
const MACRO: &str = "__LoadTextureTile";
const BLOCK: &str = "__LoadTextureBlock";
/// The macros these repairs write: a call of one leaves every value as it was.
const WRITTEN: [&str; 4] = [MACRO, BLOCK, "__FillRectangle", "__ClippedRectangle"];
/// The longest value a local is replaced by, as text.
const LONGEST: usize = 4000;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, RETURNED],
    needs: &["source", "name", "header"],
    order: 58,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub(super) const DEFINES: &str = r"#define __SH(v, s, w) ((u32) (((u32) (v) & ((1 << (w)) - 1)) << (s)))
#define __PKT(g, a, b) { __Packet *_g = (__Packet *) (g); (g) = (void *) (_g + 1); _g->w0 = (a); _g->w1 = (u32) (b); }
#define __SetTile(g, f, z, l, t, p, ct, mt, st, cs, ms, ss) \
    __PKT(g, __SH(0xF5, 24, 8) | __SH(f, 21, 3) | __SH(z, 19, 2) | __SH(l, 9, 9), \
        __SH(t, 24, 3) | __SH(p, 20, 4) | __SH(ct, 18, 2) | __SH(mt, 14, 4) | __SH(st, 10, 4) | __SH(cs, 8, 2) | __SH(ms, 4, 4) | __SH(ss, 0, 4))
#define __TileCmd(g, c, t, uls, ult, lrs, lrt) \
    __PKT(g, __SH(c, 24, 8) | __SH(uls, 12, 12) | __SH(ult, 0, 12), __SH(t, 24, 3) | __SH(lrs, 12, 12) | __SH(lrt, 0, 12))
";
const LOAD: &str = r"#define __LoadTextureTile@K@(g, i, f, z, n, w, uls, ult, lrs, lrt, p, cs, ct, ms, mt, ss, st) \
    __PKT(g, __SH(0xFD, 24, 8) | __SH(f, 21, 3) | __SH(@LZ@, 19, 2) | __SH(@W@ - 1, 0, 12), i) \
    __SetTile(g, f, @LZ@, (@LINE@ + 7) >> 3, 7, 0, ct, mt, st, cs, ms, ss) \
    __PKT(g, __SH(0xE6, 24, 8), 0) \
    __TileCmd(g, 0xF4, 7, (uls) << @S@, (ult) << 2, (lrs) << @S@, (lrt) << 2) \
    __PKT(g, __SH(0xE7, 24, 8), 0) \
    __SetTile(g, f, z, (@LINE@ + 7) >> 3, 0, p, ct, mt, st, cs, ms, ss) \
    __TileCmd(g, 0xF2, 0, (uls) << 2, (ult) << 2, (lrs) << 2, (lrt) << 2)
";

/// The SDK's `gDPLoadTextureBlock`: the whole image as one block, with the highest texel cut off at 0x7FF inside the word.
const LOAD_BLOCK: &str = r"#define __TILE_MIN(a, b) ((a) < (b) ? (a) : (b))
#define __TILE_WORDS(n) (1 > (n) ? 1 : (n))
#define __TILE_DXT(n) ((0x800 + __TILE_WORDS(n) - 1) / __TILE_WORDS(n))
#define __LoadTextureBlock(g, i, f, lz, z, n, m, lrs, dxt, line, uls, ult, lrw, lrh, p, cs, ct, ms, mt, ss, st) \
    __PKT(g, __SH(0xFD, 24, 8) | __SH(f, 21, 3) | __SH(lz, 19, 2) | __SH((n) - 1, 0, 12), i) \
    __PKT(g, __SH(0xF5, 24, 8) | __SH(f, 21, 3) | __SH(lz, 19, 2) | __SH(m, 0, 9), \
        __SH(7, 24, 3) | __SH(ct, 18, 2) | __SH(mt, 14, 4) | __SH(st, 10, 4) | __SH(cs, 8, 2) | __SH(ms, 4, 4) | __SH(ss, 0, 4)) \
    __PKT(g, __SH(0xE6, 24, 8), 0) \
    __PKT(g, __SH(0xF3, 24, 8), __SH(7, 24, 3) | __SH(__TILE_MIN(lrs, 0x7FF), 12, 12) | __SH(dxt, 0, 12)) \
    __PKT(g, __SH(0xE7, 24, 8), 0) \
    __PKT(g, __SH(0xF5, 24, 8) | __SH(f, 21, 3) | __SH(z, 19, 2) | __SH(line, 9, 9) | __SH(m, 0, 9), \
        __SH(p, 20, 4) | __SH(ct, 18, 2) | __SH(mt, 14, 4) | __SH(st, 10, 4) | __SH(cs, 8, 2) | __SH(ms, 4, 4) | __SH(ss, 0, 4)) \
    __TileCmd(g, 0xF2, 0, (uls) << 2, (ult) << 2, (lrw) << 2, (lrh) << 2)
";

/// The macros a text calls, with what they stand on.
fn macros(printed: &str) -> String {
    let mut out = DEFINES.to_string();
    for four in [false, true] {
        if printed.contains(&format!("{MACRO}{}(", if four { "_4b" } else { "" })) {
            out.push_str(&load_macro(four));
        }
    }
    if printed.contains(&format!("{BLOCK}(")) {
        out.push_str(LOAD_BLOCK);
    }
    out
}

fn load_macro(four: bool) -> String {
    let put = |k: &str, z: &str, w: &str, line: &str, s: &str| LOAD.replace("@K@", k).replace("@LZ@", z).replace("@W@", w).replace("@LINE@", line).replace("@S@", s);
    if four {
        put("_4b", "1", "((w) >> 1)", "(((lrs) - (uls) + 1) >> 1)", "1")
    } else {
        put("", "z", "(w)", "(((lrs) - (uls) + 1) * n)", "2")
    }
}

/// One packet: the cursor it steps and its two words, every local in them replaced by its value.
pub(super) struct Packet {
    pub(super) cursor: E,
    pub(super) w0: E,
    pub(super) w1: E,
}

/// A command word taken apart: its constant bits, and each value with the bit it starts at.
#[derive(Default)]
pub(super) struct Fields {
    pub(super) constant: i64,
    pub(super) values: Vec<(i64, E)>,
}

pub(super) fn bare(e: &E) -> &E {
    match e {
        E::Cast(t, a) if t.ptr == 0 && matches!(t.base.as_str(), "s32" | "u32" | "int") => bare(a),
        e => e,
    }
}

fn power(e: &E, u: &Unit) -> Option<i64> {
    fold(e, u).filter(|v| *v > 0 && v & (v - 1) == 0).map(|v| i64::from(v.trailing_zeros()))
}

/// `e` as `value << shift`.
pub(super) fn shifted(e: &E, u: &Unit) -> (E, i64) {
    match bare(e) {
        E::Bin("<<", a, k) => fold(k, u).map_or((e.clone(), 0), |k| ((**a).clone(), k)),
        E::Bin("*", a, k) => power(k, u).map_or((e.clone(), 0), |k| ((**a).clone(), k)),
        x => (x.clone(), 0),
    }
}

impl Fields {
    pub(super) fn of(e: &E, u: &Unit) -> Fields {
        let mut out = Fields::default();
        out.add(e, u);
        out
    }
    fn add(&mut self, e: &E, u: &Unit) {
        if let Some(v) = fold(e, u) {
            self.constant |= v & 0xFFFF_FFFF;
            return;
        }
        if let E::Bin("|", a, b) = bare(e) {
            self.add(a, u);
            self.add(b, u);
            return;
        }
        let (inner, at) = shifted(e, u);
        let value = match bare(&inner) {
            // `(x >> 3) & 0xFFC` is `(x >> 5) * 4` in twelve bits
            E::Bin("&", a, m) if fold(m, u).is_some_and(|m| m > 0 && m & 3 != 3) => {
                let low = i64::from(fold(m, u).unwrap_or(1).trailing_zeros());
                match bare(a) {
                    E::Bin(">>", x, k) if low > 0 && fold(k, u).is_some() => bin("<<", bin(">>", (**x).clone(), num(fold(k, u).unwrap_or(0) + low)), num(low)),
                    _ => (**a).clone(),
                }
            }
            E::Bin("&", a, m) if fold(m, u).is_some() => (**a).clone(),
            x => x.clone(),
        };
        self.values.push((at, value));
    }
    /// The value of the field of `width` bits at `at`; a value shifted further is one that was scaled after its mask.
    pub(super) fn get(&self, at: i64, width: i64) -> Option<E> {
        let mut found = self.values.iter().filter(|(k, _)| (at..at + width).contains(k));
        match (found.next(), found.next()) {
            (Some((k, v)), None) => Some(if *k == at { v.clone() } else { bin("<<", v.clone(), num(k - at)) }),
            (None, _) => Some(num(self.constant >> at & ((1 << width) - 1))),
            _ => None,
        }
    }
    fn number(&self, at: i64, width: i64, u: &Unit) -> Option<i64> {
        self.get(at, width).and_then(|v| fold(&v, u))
    }
    /// A coordinate in quarter texels, without its scale.
    fn corner(&self, at: i64, scale: i64, u: &Unit) -> Option<E> {
        let v = self.get(at, 12)?;
        // `w * 4 - 4` is `(w - 1) * 4`
        if let E::Bin("-", a, k) = bare(&v) {
            if let (Some(k), (inner, by)) = (fold(k, u), shifted(a, u)) {
                if by == scale && k % (1 << scale) == 0 {
                    return Some(bin("-", inner, num(k >> scale)));
                }
            }
        }
        if let Some(n) = fold(&v, u) {
            return (n % (1 << scale) == 0).then(|| num(n >> scale));
        }
        let (inner, k) = shifted(&v, u);
        match k - scale {
            0 => Some(inner),
            more @ 1..=8 => Some(bin("<<", inner, num(more))),
            _ => None,
        }
    }
}

/// An expression's text without the names m2c gave the record of each pointer: the same row is read through a record of its own each time.
pub(super) fn alike(e: &E) -> String {
    fn plain(e: E) -> E {
        match map_kids(e, &mut plain) {
            E::Cast(t, a) if t.ptr > 0 => E::Cast(Ty::to("void"), a),
            E::Cast(_, a) => *a,
            e => e,
        }
    }
    show(&plain(e.clone()))
}

/// What is added to `from` in `to`.
fn beyond(from: &E, to: &E) -> Option<E> {
    if let E::Bin("+", a, b) = bare(to) {
        for (x, w) in [(a, b), (b, a)] {
            if alike(x) == alike(from) {
                return Some((**w).clone());
            }
        }
    }
    None
}

struct Load {
    cursor: E,
    /// `img, fmt, siz, line, width`
    head: Vec<E>,
    corner: [E; 2],
    /// Width and height, and whether they are 16 bits wide.
    size: [(E, bool); 2],
    /// The far corner itself, where it isn't told as the near one and a size.
    far: [Option<E>; 2],
    /// Palette and tile modes, in the macro's order.
    modes: Vec<E>,
    four: bool,
    /// A block load, whose arguments are all in `head`.
    block: bool,
}

/// The highest texel of a block load, as the macro takes it: without its bound of 0x7FF.
fn unbounded(e: &E, u: &Unit) -> Option<E> {
    match bare(e) {
        E::Tern(c, a, b) if fold(b, u) == Some(0x7FF) => match bare(c) {
            E::Bin("<", x, k) if alike(x) == alike(a) && matches!(fold(k, u), Some(0x7FF | 0x800)) => Some((**a).clone()),
            _ => None,
        },
        E::Bin("&", a, m) if fold(m, u) == Some(0xFFF) => unbounded(a, u),
        e => fold(e, u).filter(|v| *v < 0x7FF).map(num),
    }
}

/// `if (n >= 0x800) { n = 0x7FF; }`, a bound on one local: the local and its new value.
pub(super) fn bounded<'e>(s: &'e S, u: &Unit) -> Option<(&'e str, E)> {
    let S::If(E::Bin(op @ (">=" | ">"), n, k), body, other) = s else { return None };
    let ([set], true, E::Id(n)) = (body.as_slice(), other.is_empty(), &**n) else { return None };
    let (m, top) = sets(set)?;
    let top = fold(top, u)?;
    let least = fold(k, u)? + i64::from(*op == ">");
    (m == n && least == top + 1).then(|| (n.as_str(), E::Tern(Box::new(bin("<", id(n), num(top))), Box::new(id(n)), Box::new(num(top)))))
}

/// The palette and the modes of the tile that is drawn with, which the tile it is loaded through shares.
fn modes(drawn: &Fields, loaded: &Fields) -> Option<Vec<E>> {
    let mut out = vec![drawn.get(20, 4)?];
    for (at, width) in [(8, 2), (18, 2), (4, 4), (14, 4), (0, 4), (10, 4)] {
        let v = drawn.get(at, width)?;
        if alike(&v) != alike(&loaded.get(at, width)?) {
            return None;
        }
        out.push(v);
    }
    Some(out)
}

/// A value on the way where `n` is above 0, or where it isn't.
fn given(e: E, n: &E, above: bool) -> E {
    if let E::Tern(c, a, b) = &e {
        if let E::Bin(op, x, k) = &**c {
            let holds = match (*op, &**k) {
                (">" | "!=", E::Num(0, _)) => Some(above),
                ("<=" | "==", E::Num(0, _)) => Some(!above),
                _ => None,
            };
            if let Some(yes) = holds.filter(|_| alike(x) == alike(n)) {
                return given(if yes { (**a).clone() } else { (**b).clone() }, n, above);
            }
        }
    }
    map_kids(e, &mut |k| given(k, n, above))
}

/// `(x < 0 ? x + 3 : x) >> 2` is `x * 2 / 8`, and `(x < 0 ? x + 7 : x) >> 3` is `x / 8`.
fn divided(e: E, u: &Unit) -> E {
    let e = map_kids(e, &mut |k| divided(k, u));
    if let E::Bin(">>", a, k) = &e {
        if let (E::Tern(c, more, x), Some(k @ 1..=15)) = (bare(a), fold(k, u)) {
            let negative = matches!(&**c, E::Bin("<", y, z) if alike(y) == alike(x) && fold(z, u) == Some(0));
            if negative && beyond(x, more).and_then(|n| fold(&n, u)) == Some((1 << k) - 1) {
                // a halfword's quarter has no test of its sign; the SDK's bytes of a row over 8 have
                return match k {
                    2 => bin("/", bin("*", (**x).clone(), num(2)), num(8)),
                    k => bin("/", (**x).clone(), num(1 << k)),
                };
            }
        }
    }
    e
}

/// The step from row to row, `0x800 / n` rounded up with `n` at least 1, where the draft spells its cases out: `n`.
fn row_step(e: &E, u: &Unit) -> Option<E> {
    let mut words = None;
    walk(e, &mut |x| {
        if let E::Bin("/", _, n) = x {
            words.get_or_insert_with(|| bare(n).clone());
        }
    });
    let n = words?;
    // `(w >> k) > 0` tests the sign of bytes over 8, which a shift doesn't have
    let mut signed = false;
    walk(e, &mut |x| signed |= matches!(x, E::Bin(">" | "<=", a, z) if matches!(**z, E::Num(0, _)) && alike(a) == alike(&n)));
    let strip = |e: E| match bare(&e) {
        E::Bin("&", a, m) if fold(m, u) == Some(0xFFF) => bare(a).clone(),
        e => e.clone(),
    };
    let one = strip(given(e.clone(), &n, false));
    let E::Bin("/", over, by) = strip(given(e.clone(), &n, true)) else { return None };
    (fold(&one, u) == Some(0x800) && alike(&by) == alike(&n) && beyond(&n, &over).and_then(|k| fold(&k, u)) == Some(0x7FF)).then(|| match divided(n, u) {
        E::Bin(">>", x, k) if signed => match fold(&k, u) {
            Some(k @ 1..=3) => bin("/", bin("*", *x, num(8 >> k)), num(8)),
            _ => E::Bin(">>", x, k),
        },
        n => n,
    })
}

/// Set image, set tile 7, load sync, load block, pipe sync, set tile 0 and set tile size, taken apart.
fn decoded_block(p: &[Packet], u: &Unit) -> Option<Load> {
    let w0: Vec<Fields> = p.iter().map(|p| Fields::of(&p.w0, u)).collect();
    let w1: Vec<Fields> = p.iter().map(|p| Fields::of(&p.w1, u)).collect();
    if w1[1].number(24, 3, u) != Some(7) || w1[5].number(24, 3, u) != Some(0) || w1[3].number(24, 3, u) != Some(7) {
        return None;
    }
    let same = |a: &E, b: &E| (alike(a) == alike(b)).then_some(());
    // the format and the load's size stand in the first two words, the format and the place in texture memory in both tiles
    let format = w0[0].get(21, 3)?;
    same(&format, &w0[1].get(21, 3)?)?;
    same(&format, &w0[5].get(21, 3)?)?;
    let (load, size) = (w0[0].number(19, 2, u)?, w0[5].get(19, 2)?);
    let place = w0[5].number(0, 9, u)?;
    if w0[1].number(19, 2, u)? != load || w0[1].number(9, 9, u)? != 0 || w0[1].number(0, 9, u)? != place {
        return None;
    }
    if w0[3].number(0, 24, u)? != 0 || w1[1].number(20, 4, u)? != 0 {
        return None;
    }
    let modes = modes(&w1[5], &w1[1])?;
    let last = unbounded(&w1[3].get(12, 12)?, u)?;
    let head = vec![
        p[0].w1.clone(),
        format,
        num(load),
        size,
        num(w0[0].number(0, 12, u)? + 1),
        num(place),
        last,
        match w1[3].get(0, 12)? {
            step => row_step(&step, u).map_or(step, |n| E::Call(Box::new(id("__TILE_DXT")), vec![n])),
        },
        w0[5].get(9, 9)?,
        w0[6].corner(12, 2, u)?,
        w0[6].corner(0, 2, u)?,
        w1[6].corner(12, 2, u)?,
        w1[6].corner(0, 2, u)?,
    ];
    let none = || (num(0), false);
    Some(Load { cursor: p[0].cursor.clone(), head, corner: [num(0), num(0)], size: [none(), none()], far: [None, None], modes, four: false, block: true })
}

fn decoded(p: &[Packet], u: &Unit, lost: &dyn Fn(&E) -> bool) -> Option<Load> {
    let w0: Vec<Fields> = p.iter().map(|p| Fields::of(&p.w0, u)).collect();
    let w1: Vec<Fields> = p.iter().map(|p| Fields::of(&p.w1, u)).collect();
    let commands: Vec<i64> = w0.iter().map(|f| f.constant >> 24 & 0xFF).collect();
    if commands == [0xFD, 0xF5, 0xE6, 0xF3, 0xE7, 0xF5, 0xF2] && p.iter().all(|x| x.cursor == p[0].cursor) {
        return decoded_block(p, u);
    }
    if commands != [0xFD, 0xF5, 0xE6, 0xF4, 0xE7, 0xF5, 0xF2] || p.iter().any(|x| x.cursor != p[0].cursor) {
        return None;
    }
    if w1[1].number(24, 3, u) != Some(7) || w1[5].number(24, 3, u) != Some(0) {
        return None;
    }
    let told = modes(&w1[5], &w1[1])?;
    let load_size = w0[0].number(19, 2, u)?;
    let size = w0[5].number(19, 2, u)?;
    let four = size == 0 && load_size == 1;
    if !four && size != load_size {
        return None;
    }
    let mut width = match bare(&w0[0].get(0, 12)?) {
        E::Bin("-", a, b) if matches!(**b, E::Num(1, _)) => (**a).clone(),
        E::Bin("+", a, b) if fold(b, u) == Some(-1) => (**a).clone(),
        e => num(fold(e, u)? + 1),
    };
    if four {
        width = match bare(&width) {
            E::Bin(">>", a, b) if matches!(**b, E::Num(1, _)) => (**a).clone(),
            E::Bin("/", a, b) if matches!(**b, E::Num(2, _)) => (**a).clone(),
            e => num(fold(e, u)? * 2),
        };
    }
    let corner = [w0[6].corner(12, 2, u)?, w0[6].corner(0, 2, u)?];
    let scale = if four { 1 } else { 2 };
    if alike(&w0[3].corner(12, scale, u)?) != alike(&corner[0]) || alike(&w0[3].corner(0, 2, u)?) != alike(&corner[1]) {
        return None;
    }
    let mut spans = vec![];
    let mut absolute = [None, None];
    for (k, at) in [(0, 12), (1, 0)] {
        let far = w1[6].corner(at, 2, u)?;
        let mut span = match (beyond(&corner[k], &far), fold(&corner[k], u)) {
            (Some(s), _) => s,
            (None, Some(0)) if lost(&far) && k == 0 => bin("-", width.clone(), num(1)),
            (None, Some(0)) if !lost(&far) => far,
            (None, None) if !lost(&far) => {
                absolute[k] = Some(far);
                num(0)
            }
            _ => return None,
        };
        let mut narrow = false;
        loop {
            span = match span {
                E::Bin("&", a, m) if fold(&m, u) == Some(0xFFFF) => *a,
                E::Cast(t, a) if t.ptr == 0 && t.base == "u16" => *a,
                s => {
                    span = s;
                    break;
                }
            };
            narrow = true;
        }
        spans.push((span, narrow));
    }
    let far = absolute;
    let head = vec![p[0].w1.clone(), w0[0].get(21, 3)?, num(size), num(if size > 1 { 2 } else { 1 }), width];
    let [w, h] = <[(E, bool); 2]>::try_from(spans).ok()?;
    Some(Load { cursor: p[0].cursor.clone(), head, corner, size: [w, h], far, modes: told, four, block: false })
}

/// `do { .. } while (0)` and blocks without declarations, as their statements.
pub(super) fn flat(body: Vec<S>) -> Vec<S> {
    let mut out = vec![];
    for mut s in body {
        for b in bodies_mut(&mut s) {
            *b = flat(std::mem::take(b));
        }
        match s {
            S::Do(b, E::Num(0, _)) if !b.iter().any(|s| leaves(s) || matches!(s, S::Decl(_))) => out.extend(b),
            S::Block(b) if !b.iter().any(|s| matches!(s, S::Decl(_))) => out.extend(b),
            S::Expr(E::Cast(t, e)) if t.base == "void" && t.ptr == 0 && !effects(&e) => {}
            s => out.push(s),
        }
    }
    out
}

/// The values the locals have at a statement, followed through the lists of a function.
pub(super) struct Values<'a> {
    pub(super) unit: &'a Unit,
    pub(super) locals: &'a BTreeSet<String>,
    /// Keep the locals that hold something read from memory or divided, in conditions and in what is taken out of the words.
    pub(super) keep: bool,
}

struct Pass<'a> {
    values: Values<'a>,
    loads: Vec<Load>,
}

const PLACE: &str = "__tile_load_";

impl Values<'_> {
    pub(super) fn known(&self, env: &Env, e: &E) -> E {
        fn put(e: E, env: &Env) -> E {
            match e {
                E::Id(n) => env.get(&n).cloned().unwrap_or(E::Id(n)),
                e => map_kids(e, &mut |k| put(k, env)),
            }
        }
        put(e.clone(), env)
    }
    pub(super) fn set(&self, env: &mut Env, n: &str, v: &E) {
        let v = self.known(env, v);
        env.remove(n);
        env.retain(|_, e| !uses(e, n));
        if self.locals.contains(n) && !effects(&v) && !uses(&v, n) && show(&v).len() < LONGEST {
            env.insert(n.to_string(), v);
        }
    }
    /// A local an `if` gives one of two values, taken as `c ? a : b`.
    pub(super) fn chosen(&self, env: &mut Env, s: &S) -> bool {
        if let Some((n, v)) = bounded(s, self.unit).filter(|(n, _)| self.locals.contains(*n)) {
            self.set(env, n, &v);
            return true;
        }
        let Some((c, n, a, b)) = one_of_two(s) else { return false };
        let before = id(n);
        if !self.locals.contains(n) || b.is_none() && !env.contains_key(n) {
            return false;
        }
        let part = |e: &E| Box::new(self.known(env, e));
        let v = E::Tern(part(c), part(a), part(b.unwrap_or(&before)));
        self.set(env, n, &v);
        true
    }
    /// A `__pkt` block's words; what it does besides goes to `others`, or refuses it.
    pub(super) fn packet(&self, env: &mut Env, s: &S, mut others: Option<&mut Vec<S>>) -> Option<Packet> {
        let S::Block(b) = s else { return None };
        let (Some(S::Decl(v)), Some(step)) = (b.first(), b.get(1)) else { return None };
        if v.len() != 1 || v[0].name != "__pkt" {
            return None;
        }
        let S::Expr(E::Asg("=", cursor, _)) = step else { return None };
        let (mut w0, mut w1) = (None, None);
        for s in &b[2..] {
            if self.chosen(env, s) {
                continue;
            }
            match s {
                S::Expr(E::Asg("=", a, v)) => match &**a {
                    E::Mem(_, m, true) if m == "w0" => w0 = Some(self.known(env, v)),
                    E::Mem(_, m, true) if m == "w1" => w1 = Some(self.known(env, v)),
                    E::Id(n) => self.set(env, n, v),
                    _ => return None,
                },
                s => {
                    let others = others.as_deref_mut()?;
                    for n in assigned(s) {
                        env.remove(&n);
                        env.retain(|_, e| !uses(e, &n));
                    }
                    others.push(s.clone());
                }
            }
        }
        Some(Packet { cursor: (**cursor).clone(), w0: w0?, w1: w1? })
    }
    /// `e` with the locals named again that hold a part of it read from memory or divided.
    pub(super) fn named(&self, e: E, env: &Env) -> E {
        if !self.keep {
            return e;
        }
        fn costly(v: &E) -> bool {
            let mut y = false;
            walk(v, &mut |x| y |= matches!(x, E::Bin("/" | "%", ..) | E::Mem(..) | E::Index(..) | E::Un("*", _)));
            y
        }
        fn put(e: E, held: &[(&String, &E)]) -> E {
            match held.iter().find(|(_, v)| **v == e) {
                Some((n, _)) => id(n),
                None => map_kids(e, &mut |k| put(k, held)),
            }
        }
        let held: Vec<(&String, &E)> = env.iter().filter(|(_, v)| costly(v)).collect();
        put(e, &held)
    }
    /// Goes past a statement that is no setting of a local, with `inside` for each list in it.
    pub(super) fn past(&self, env: &mut Env, s: &mut S, inside: &mut dyn FnMut(Vec<S>, &mut Env) -> Vec<S>) {
        if let S::If(c, ..) = &mut *s {
            if !effects(c) && !self.keep {
                *c = self.known(env, c);
            }
        }
        let changed = assigned(s);
        let looped = matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..));
        if looped {
            env.retain(|n, e| !changed.contains(n) && !changed.iter().any(|c| uses(e, c)));
        }
        for b in bodies_mut(s) {
            let mut arm = env.clone();
            *b = inside(std::mem::take(b), &mut arm);
        }
        env.retain(|n, e| !changed.contains(n) && !changed.iter().any(|c| uses(e, c)));
        let mut calls = matches!(s, S::Label(_) | S::Case(_) | S::Default);
        each_expr(std::slice::from_ref(s), &mut |e| calls |= matches!(e, E::Call(f, _) if !matches!(&**f, E::Id(n) if WRITTEN.iter().any(|w| n.starts_with(w)))));
        if calls {
            env.clear();
        }
    }
}

/// One packet that sets a tile or its size, as the macro the loads are made of.
fn tile(p: &Packet, u: &Unit) -> Option<S> {
    let (w0, w1) = (Fields::of(&p.w0, u), Fields::of(&p.w1, u));
    let get = |f: &Fields, fields: &[(i64, i64)]| fields.iter().map(|(at, width)| f.get(*at, *width)).collect::<Option<Vec<E>>>();
    let (name, args) = match w0.constant >> 24 & 0xFF {
        0xF2 => ("__TileCmd", [vec![E::Num(0xF2, "0xF2".into())], get(&w1, &[(24, 3)])?, get(&w0, &[(12, 12), (0, 12)])?, get(&w1, &[(12, 12), (0, 12)])?].concat()),
        0xF5 if w0.number(0, 9, u) == Some(0) => ("__SetTile", [get(&w0, &[(21, 3), (19, 2), (9, 9)])?, get(&w1, &[(24, 3), (20, 4), (18, 2), (14, 4), (10, 4), (8, 2), (4, 4), (0, 4)])?].concat()),
        _ => return None,
    };
    Some(S::Expr(E::Call(Box::new(id(name)), [vec![p.cursor.clone()], args].concat())))
}

impl Pass<'_> {
    /// The single packets the loads left that set a tile.
    fn tiles(&self, body: Vec<S>, env: &mut Env) -> Vec<S> {
        let mut out = vec![];
        for mut s in body {
            if let Some((n, v)) = sets(&s).filter(|(n, v)| self.values.locals.contains(*n) && !effects(v)) {
                self.values.set(env, n, v);
            } else if self.values.chosen(env, &s) {
            } else if let Some(p) = self.values.packet(env, &s, None) {
                if let (Some(call), S::Block(b)) = (tile(&p, self.values.unit), &s) {
                    out.extend(b.iter().skip(2).filter(|s| sets(s).is_some() || matches!(s, S::If(..))).cloned());
                    s = call;
                }
            } else {
                self.values.past(env, &mut s, &mut |b, env| self.tiles(b, env));
            }
            out.push(s);
        }
        out
    }
    fn list(&mut self, body: Vec<S>, env: &mut Env) -> Vec<S> {
        let mut out: Vec<S> = vec![];
        let mut run: Vec<(usize, Packet)> = vec![];
        for mut s in body {
            if let Some((n, v)) = sets(&s) {
                if self.values.locals.contains(n) && !effects(v) {
                    self.values.set(env, n, v);
                    out.push(s);
                    continue;
                }
            }
            if self.values.chosen(env, &s) {
                out.push(s);
                continue;
            }
            if let Some(p) = self.values.packet(env, &s, None) {
                run.push((out.len(), p));
                out.push(s);
                if run.len() >= 7 {
                    let last = run.len() - 7;
                    let words: Vec<Packet> = run.split_off(last).into_iter().map(|(at, p)| { run.push((at, Packet { cursor: num(0), w0: num(0), w1: num(0) })); p }).collect();
                    if let Some(mut load) = decoded(&words, self.values.unit, &|_| false) {
                        for e in load.head.iter_mut().chain(&mut load.corner).chain(load.size.iter_mut().map(|s| &mut s.0)).chain(load.far.iter_mut().flatten()) {
                            *e = self.values.named(e.clone(), env);
                        }
                        let at: BTreeSet<usize> = run[last..].iter().map(|r| r.0).collect();
                        // the locals set between and inside the packets stay in front, for what reads them later
                        let mut kept = vec![];
                        for (k, s) in out.drain(..).enumerate() {
                            match s {
                                S::Block(b) if at.contains(&k) => kept.extend(b.into_iter().skip(2).filter(|s| sets(s).is_some() || matches!(s, S::If(..)))),
                                s => kept.push(s),
                            }
                        }
                        out = kept;
                        out.push(S::Expr(id(&format!("{PLACE}{}", self.loads.len()))));
                        self.loads.push(load);
                        run.clear();
                    } else {
                        for (slot, p) in run[last..].iter_mut().zip(words) {
                            slot.1 = p;
                        }
                    }
                }
                continue;
            }
            run.clear();
            let Pass { values, loads } = self;
            let mut inner = Pass { values: Values { ..*values }, loads: std::mem::take(loads) };
            self.values.past(env, &mut s, &mut |b, env| inner.list(b, env));
            self.loads = inner.loads;
            out.push(s);
        }
        out
    }
}

fn holds(s: &S) -> usize {
    let mut n = 0;
    each_expr(std::slice::from_ref(s), &mut |e| n += usize::from(matches!(e, E::Id(x) if x.starts_with(PLACE))));
    n
}

/// `if (c) { n = a; }` or `if (c) { n = a; } else { n = b; }`.
fn one_of_two(s: &S) -> Option<(&E, &str, &E, Option<&E>)> {
    let S::If(c, body, other) = s else { return None };
    let [set] = body.as_slice() else { return None };
    let (n, a) = sets(set).filter(|(_, v)| !effects(v) && !effects(c))?;
    let b = match other.as_slice() {
        [] => None,
        [set] => Some(sets(set).filter(|(m, v)| *m == n && !effects(v))?.1),
        _ => return None,
    };
    Some((c, n, a, b))
}

/// `if (n > K) { n = K; }`, whatever it compares, as the local and how often the condition reads it.
pub(super) fn own_bound(s: &S) -> Option<(&str, usize)> {
    let (c, n, _, _) = one_of_two(s)?;
    let mut reads = 0;
    walk(c, &mut |e| reads += usize::from(matches!(e, E::Id(x) if x == n)));
    Some((n, reads))
}

/// Settings that read nothing but the local they set, dropped where no one else reads it: `n = n & 0xFFFF;` keeps `n` alive by itself.
pub(super) fn self_read(body: &mut Vec<S>, names: &BTreeSet<String>) {
    let (mut all, mut own) = (BTreeMap::new(), BTreeMap::new());
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            *all.entry(n.clone()).or_insert(0usize) += 1;
        }
    });
    each(body, &mut |s| {
        if let Some((n, v)) = sets(s).filter(|(_, v)| !effects(v)) {
            let mut reads = 1;
            walk(v, &mut |e| reads += usize::from(matches!(e, E::Id(x) if x == n)));
            *own.entry(n.to_string()).or_insert(0usize) += reads;
        }
        if let Some((n, reads)) = own_bound(s) {
            *own.entry(n.to_string()).or_insert(0usize) += reads;
        }
    });
    fn go(body: &mut Vec<S>, dead: &BTreeSet<String>) {
        body.retain(|s| !sets(s).is_some_and(|(n, _)| dead.contains(n)) && !own_bound(s).is_some_and(|(n, _)| dead.contains(n)));
        for s in body.iter_mut() {
            for b in bodies_mut(s) {
                go(b, dead);
            }
        }
    }
    go(body, &names.iter().filter(|n| own.contains_key(*n) && own.get(*n) == all.get(*n)).cloned().collect());
}

/// `first` in front of the statement that holds every load.
fn in_front(body: &mut Vec<S>, all: usize, first: Vec<S>) {
    for s in body.iter_mut() {
        let inner = bodies(s).iter().position(|b| b.iter().map(holds).sum::<usize>() == all);
        if let (Some(k), false) = (inner, matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) | S::Switch(..))) {
            return in_front(bodies_mut(s).swap_remove(k), all, first);
        }
    }
    let at = body.iter().position(|s| holds(s) > 0).unwrap_or(0);
    body.splice(at..at, first);
}

fn placed(body: &mut Vec<S>, calls: &[Vec<S>]) {
    for s in std::mem::take(body) {
        match s {
            S::Expr(E::Id(n)) if n.starts_with(PLACE) => body.extend(n[PLACE.len()..].parse::<usize>().ok().and_then(|k| calls.get(k)).cloned().unwrap_or_default()),
            mut s => {
                for b in bodies_mut(&mut s) {
                    placed(b, calls);
                }
                body.push(s);
            }
        }
    }
}

fn call(l: &Load, area: [E; 4]) -> S {
    let mut args = vec![l.cursor.clone()];
    args.extend(l.head.iter().cloned());
    if !l.block {
        args.extend(area);
    }
    args.extend(l.modes.iter().cloned());
    let name = if l.block { BLOCK.to_string() } else { format!("{MACRO}{}", if l.four { "_4b" } else { "" }) };
    S::Expr(E::Call(Box::new(id(&name)), args))
}

/// Drops the `if`s that only set locals nothing reads any more.
fn emptied(body: &mut Vec<S>) {
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            emptied(b);
        }
    }
    body.retain(|s| !matches!(s, S::If(c, a, b) if a.is_empty() && b.is_empty() && !effects(c)));
}

fn child(loads: &[Load], body: &[S], names: &BTreeSet<String>, unsigned: bool, height_first: bool) -> Vec<S> {
    let mut body = body.to_vec();
    let sizes: Vec<String> = loads.iter().map(|l| l.size.iter().map(|(e, _)| alike(e)).collect()).collect();
    let shared = sizes.iter().all(|s| *s == sizes[0]);
    let locals = ["tile_width", "tile_height"];
    let order = if height_first { [1, 0] } else { [0, 1] };
    let settings = |l: &Load| -> Vec<S> { order.iter().filter(|k| l.size[**k].1).map(|k| asg(id(locals[*k]), l.size[*k].0.clone())).collect() };
    let calls: Vec<Vec<S>> = loads
        .iter()
        .map(|l| {
            let corner = |k: usize| if unsigned && !matches!(l.corner[k], E::Num(..)) { E::Cast(Ty::of("u32"), Box::new(l.corner[k].clone())) } else { l.corner[k].clone() };
            let far = |k: usize| if let Some(e) = &l.far[k] { e.clone() } else { bin("+", corner(k), if l.size[k].1 { id(locals[k]) } else { l.size[k].0.clone() }) };
            let mut out = if shared { vec![] } else { settings(l) };
            out.push(call(l, [corner(0), corner(1), far(0), far(1)]));
            out
        })
        .collect();
    if shared {
        in_front(&mut body, loads.len(), settings(&loads[0]));
    }
    placed(&mut body, &calls);
    // a local read only by one that goes is dropped in the next round
    loop {
        let before = body.clone();
        self_read(&mut body, names);
        unread(&mut body, names);
        emptied(&mut body);
        if body == before {
            break;
        }
    }
    let declared: Vec<Var> = (0..2)
        .filter(|k| loads.iter().any(|l| l.size[*k].1))
        .map(|k| Var { name: locals[k].into(), ty: Ty::of("u16"), init: None, storage: String::new() })
        .collect();
    if !declared.is_empty() {
        body.insert(0, S::Decl(declared));
    }
    body
}

/// One step of the function with its gotos as jumps.
enum Op {
    Set(String, E),
    Store(E, E),
    /// Goes on when the condition holds, else to the place.
    Branch(E, usize),
    Jump(String),
    To(usize),
    Return(Option<E>),
}

enum Path {
    If(E, Box<Path>, Box<Path>),
    /// The words by offset, and how far the returned cursor is on.
    End(BTreeMap<i64, E>, i64),
}

struct Paths<'a> {
    unit: &'a Unit,
    cursor: &'a str,
    types: BTreeMap<String, Ty>,
    ops: Vec<Op>,
    labels: BTreeMap<String, usize>,
    left: usize,
}

/// `(x << 16) >> n`, a 16-bit parameter widened, as `(s16) x` shifted by the rest.
fn widened(e: E, u: &Unit) -> E {
    let e = map_kids(e, &mut |k| widened(k, u));
    if let E::Bin(">>", a, n) = &e {
        if let (E::Bin("<<", x, k), Some(n @ 1..=31)) = (bare(a), fold(n, u)) {
            if fold(k, u) == Some(16) {
                let x = E::Cast(Ty::of("s16"), x.clone());
                return match n - 16 {
                    0 => x,
                    more if more > 0 => bin(">>", x, num(more)),
                    less => bin("<<", x, num(-less)),
                };
            }
        }
    }
    e
}

impl Paths<'_> {
    fn compile(&mut self, body: &[S]) -> Option<()> {
        for s in body {
            match s {
                S::Decl(v) if v.iter().all(|v| v.init.is_none()) => {}
                S::Block(b) => self.compile(b)?,
                S::Do(b, E::Num(0, _)) if !b.iter().any(|s| matches!(s, S::Break | S::Continue)) => self.compile(b)?,
                S::Expr(E::Asg("=", a, v)) if !effects(v) => match &**a {
                    E::Id(n) if self.types.contains_key(n) && n != self.cursor => self.ops.push(Op::Set(n.clone(), (**v).clone())),
                    E::Un("*", p) if !effects(p) => self.ops.push(Op::Store((**p).clone(), (**v).clone())),
                    _ => return None,
                },
                S::If(c, a, b) if !effects(c) => {
                    let branch = self.ops.len();
                    self.ops.push(Op::Branch(c.clone(), 0));
                    self.compile(a)?;
                    let over = self.ops.len();
                    self.ops.push(Op::To(0));
                    let other = self.ops.len();
                    self.compile(b)?;
                    self.ops[branch] = Op::Branch(c.clone(), other);
                    self.ops[over] = Op::To(self.ops.len());
                }
                S::Label(l) => {
                    self.labels.insert(l.clone(), self.ops.len());
                }
                S::Goto(l) => self.ops.push(Op::Jump(l.clone())),
                S::Return(v) => self.ops.push(Op::Return(v.clone())),
                _ => return None,
            }
        }
        Some(())
    }
    /// The type of an address, as far as its step goes.
    fn typed(&self, e: &E) -> Option<Ty> {
        match e {
            E::Cast(t, _) => Some(t.clone()),
            E::Id(n) => self.types.get(n).cloned(),
            E::Bin("+", a, _) => self.typed(a),
            _ => None,
        }
    }
    /// How far an address is past the cursor.
    fn past(&self, e: &E) -> Option<i64> {
        match e {
            E::Id(n) if n == self.cursor => Some(0),
            E::Cast(_, a) => self.past(a),
            E::Bin("+", a, k) => {
                let step = match self.typed(a)? {
                    t if t.is_ptr() && t.inner().is_some_and(|t| t.ptr == 0 && t.base != "void") => self.unit.size(&t.inner()?)?,
                    _ => 1,
                };
                Some(self.past(a)? + fold(k, self.unit)? * step)
            }
            _ => None,
        }
    }
    fn known(env: &Env, e: &E) -> E {
        match e {
            E::Id(n) => env.get(n).cloned().unwrap_or_else(|| e.clone()),
            e => map_kids(e.clone(), &mut |k| Self::known(env, &k)),
        }
    }
    fn follow(&mut self, mut at: usize, mut env: Env, mut words: BTreeMap<i64, E>) -> Option<Path> {
        loop {
            self.left = self.left.checked_sub(1)?;
            match self.ops.get(at)? {
                Op::Set(n, v) => {
                    let v = Self::known(&env, v);
                    let v = match self.types.get(n) {
                        Some(t) if t.is_ptr() => E::Cast(t.clone(), Box::new(v)),
                        _ => v,
                    };
                    if show(&v).len() > LONGEST {
                        return None;
                    }
                    env.insert(n.clone(), v);
                }
                Op::Store(p, v) => {
                    let to = self.past(&Self::known(&env, p))?;
                    if to % 4 != 0 || words.insert(to, widened(Self::known(&env, v), self.unit)).is_some() {
                        return None;
                    }
                }
                Op::Branch(c, other) => {
                    let (c, other) = (widened(Self::known(&env, c), self.unit), *other);
                    let yes = self.follow(at + 1, env.clone(), words.clone())?;
                    let no = self.follow(other, env, words)?;
                    return Some(Path::If(c, Box::new(yes), Box::new(no)));
                }
                Op::Jump(l) => {
                    at = *self.labels.get(l)?;
                    continue;
                }
                Op::To(k) => {
                    at = *k;
                    continue;
                }
                Op::Return(v) => {
                    let v = Self::known(&env, v.as_ref()?);
                    // a local the draft never sets on this path: the words say how far it is
                    let lost = matches!(&v, E::Id(n) if n != self.cursor && self.types.contains_key(n));
                    let end = if lost { words.len() as i64 * 4 } else { self.past(&v)? };
                    return Some(Path::End(words, end));
                }
            }
            at += 1;
        }
    }
    /// The macros a path's words are; none for a path that writes nothing.
    fn loads(&self, words: &BTreeMap<i64, E>, end: i64) -> Option<Vec<Load>> {
        if end % 56 != 0 || words.len() as i64 * 4 != end || words.keys().zip(0..).any(|(k, n)| *k != n * 4) {
            return None;
        }
        let packets: Vec<Packet> = (0..end / 8).map(|k| Packet { cursor: id(self.cursor), w0: words[&(k * 8)].clone(), w1: words[&(k * 8 + 4)].clone() }).collect();
        let unset = |e: &E| self.types.keys().any(|n| n != self.cursor && uses(e, n));
        let loads: Vec<Load> = packets.chunks(7).map(|p| decoded(p, self.unit, &unset)).collect::<Option<_>>()?;
        let read = |l: &Load| l.head.iter().chain(&l.corner).chain(l.size.iter().map(|s| &s.0)).chain(l.far.iter().flatten()).any(unset);
        (!loads.iter().any(read)).then_some(loads)
    }
    fn arm(&self, words: &BTreeMap<i64, E>, end: i64) -> Option<Vec<S>> {
        let area = |l: &Load| {
            let far = |k: usize| {
                if let Some(e) = &l.far[k] {
                    return e.clone();
                }
                let size = if l.size[k].1 { E::Cast(Ty::of("u16"), Box::new(l.size[k].0.clone())) } else { l.size[k].0.clone() };
                if matches!(l.corner[k], E::Num(0, _)) { size } else { bin("+", l.corner[k].clone(), size) }
            };
            [l.corner[0].clone(), l.corner[1].clone(), far(0), far(1)]
        };
        Some(self.loads(words, end)?.iter().map(|l| call(l, area(l))).collect())
    }
    fn tree(&self, p: &Path) -> Option<Vec<S>> {
        Some(match p {
            Path::End(w, end) => self.arm(w, *end)?,
            Path::If(c, a, b) => {
                let (a, b) = (self.tree(a)?, self.tree(b)?);
                match (a.is_empty(), b.is_empty()) {
                    (true, true) => vec![],
                    (true, false) => vec![S::If(not(c), b, vec![])],
                    _ => vec![S::If(c.clone(), a, b)],
                }
            }
        })
    }
    /// The paths as a `switch` on the one value every branch compares with a constant.
    fn switch(&self, p: &Path) -> Option<Vec<S>> {
        fn compared<'e>(p: &'e Path, u: &Unit, out: &mut Vec<(&'e E, i64)>) -> bool {
            match p {
                Path::End(..) => true,
                Path::If(E::Bin("==" | "!=" | "<" | ">" | "<=" | ">=", a, k), x, y) => {
                    fold(k, u).is_some_and(|k| { out.push((&**a, k)); true }) && compared(x, u, out) && compared(y, u, out)
                }
                Path::If(..) => false,
            }
        }
        fn taken<'e>(p: &'e Path, v: i64, u: &Unit) -> Option<&'e Path> {
            let Path::If(E::Bin(op, _, k), a, b) = p else { return Some(p) };
            let k = fold(k, u)?;
            let yes = match *op {
                "==" => v == k,
                "!=" => v != k,
                "<" => v < k,
                ">" => v > k,
                "<=" => v <= k,
                _ => v >= k,
            };
            taken(if yes { a } else { b }, v, u)
        }
        let mut found = vec![];
        if !compared(p, self.unit, &mut found) || found.len() < 2 || found.iter().any(|f| alike(f.0) != alike(found[0].0)) {
            return None;
        }
        let mut values: BTreeSet<i64> = found.iter().map(|f| f.1).collect();
        let past = values.last()? + 1;
        values.extend((0..past).take(16));
        let at = |v: i64| match taken(p, v, self.unit)? {
            Path::End(w, end) => self.arm(w, *end),
            Path::If(..) => None,
        };
        let other = at(past)?;
        let mut arms = vec![];
        for v in values {
            let arm = at(v)?;
            if arm != other {
                arms.push(S::Case(num(v)));
                arms.extend(arm);
                arms.push(S::Break);
            }
        }
        if !other.is_empty() {
            arms.push(S::Default);
            arms.extend(other);
        }
        Some(vec![S::Switch(found[0].0.clone(), arms)])
    }
}

/// Parameters every use of which (or one at least) narrows them, with the type they are narrowed to, and the uses without it.
fn narrowed(body: &mut Vec<S>, func: &Func, u: &Unit, every: bool) -> Vec<(String, &'static str)> {
    let kind = |e: &E| -> Option<(String, &'static str)> {
        match e {
            E::Cast(t, a) if t.ptr == 0 => match (&**a, t.base.as_str()) {
                (E::Id(n), "s16") => Some((n.clone(), "s16")),
                (E::Id(n), "u16") => Some((n.clone(), "u16")),
                (E::Id(n), "u8") => Some((n.clone(), "u8")),
                (E::Id(n), "s8") => Some((n.clone(), "s8")),
                _ => None,
            },
            E::Bin("&", a, m) => match (&**a, fold(m, u)) {
                (E::Id(n), Some(0xFF)) => Some((n.clone(), "u8")),
                (E::Id(n), Some(0xFFFF)) => Some((n.clone(), "u16")),
                _ => None,
            },
            _ => None,
        }
    };
    let mut out = vec![];
    for p in func.params.iter().filter(|p| p.ty.ptr == 0) {
        let wide = matches!(p.ty.base.as_str(), "s32" | "u32" | "int");
        let (mut all, mut to) = (0, BTreeMap::new());
        each_expr(body, &mut |e| {
            all += usize::from(matches!(e, E::Id(n) if *n == p.name));
            if let Some((_, t)) = kind(e).filter(|k| k.0 == p.name) {
                *to.entry(t).or_insert(0usize) += 1;
            }
        });
        if let (1, Some((t, n))) = (to.len(), to.iter().next()) {
            if wide && (*n == all || !every) || p.ty.base == **t {
                out.push((p.name.clone(), *t));
            }
        }
    }
    map_body(body, &mut |e| {
        fn go(e: E, kind: &dyn Fn(&E) -> Option<(String, &'static str)>, out: &[(String, &'static str)]) -> E {
            match kind(&e) {
                Some(k) if out.contains(&k) => id(&k.0),
                _ => map_kids(e, &mut |x| go(x, kind, out)),
            }
        }
        go(e, &kind, &out)
    });
    out
}

/// A signature with these parameters' types.
fn declared(signature: &str, to: &[(String, &str)]) -> String {
    to.iter().fold(signature.to_string(), |text, (n, t)| {
        let at = super::rx(&[&cs(&format!(r"\b(?:s32|u32|int)(\s+){n}\b(?=\s*[,)])"))], 0);
        super::csource::sub_with(&at, &cs(&text), |_, _| cs(&format!("{t} {n}"))).iter().collect()
    })
}

fn returned(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let n: String = name.iter().collect();
    let (unit, func) = read(source, header, &n)?;
    let opening = view(source, name)?.opening;
    let mut types: BTreeMap<String, Ty> = BTreeMap::new();
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            types.extend(v.iter().filter(|v| v.ty.dims.is_empty()).map(|v| (v.name.clone(), v.ty.clone())));
        }
    });
    let cursor = func.params.iter().find(|p| p.ty.is_ptr())?;
    types.insert(cursor.name.clone(), cursor.ty.clone());
    let mut p = Paths { unit: &unit, cursor: &cursor.name, types, ops: vec![], labels: BTreeMap::new(), left: 4000 };
    p.compile(&func.body)?;
    let path = p.follow(0, Env::new(), BTreeMap::new())?;
    let mut body = p.switch(&path).or_else(|| p.tree(&path)).filter(|b| !b.is_empty())?;
    body.push(S::Return(Some(id(&cursor.name))));
    let mut slim = body.clone();
    let to = narrowed(&mut slim, &func, &unit, true);
    let signature: String = source[func.start..opening].iter().collect();
    let narrow = declared(&signature, &to);
    let mut out = vec![];
    for (signature, mut body) in [(narrow, slim), (signature, body)].into_iter().skip(usize::from(to.is_empty())) {
        as_fields(&mut body, &source.iter().collect::<String>());
        let mut printed = String::new();
        print(&body, 1, &mut printed);
        let mut t: String = source[..func.start].iter().collect();
        if !t.contains("} __Packet;") {
            t.push_str("typedef struct { s32 w0; s32 w1; } __Packet;\n");
        }
        t.push_str(&macros(&printed));
        t.push_str(&signature);
        t.push_str("{\n");
        t.push_str(&printed);
        t.push('}');
        t.extend(&source[func.end..]);
        out.push((cs(RETURNED), cs(&t)));
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    if !text.contains(MACRO) && !text.contains("__pkt->w0") && ["0xE6000000", "0xF4", "0xF2", "return"].iter().all(|w| text.contains(w)) {
        return returned(source, name, header).unwrap_or_default();
    }
    if !text.contains("__pkt->w0") || text.contains(MACRO) || text.contains(BLOCK) || text.contains("tile_width") || !text.to_uppercase().contains("XF2") {
        return vec![];
    }
    let n: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &n) else { return vec![] };
    let mut locals = BTreeSet::new();
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            locals.extend(v.iter().filter(|v| v.ty.dims.is_empty() && v.storage.is_empty() && v.name != "__pkt").map(|v| v.name.clone()));
        }
    });
    // a parameter that is set again holds a value like a local
    each(&func.body, &mut |s| locals.extend(sets(s).filter(|(n, _)| func.params.iter().any(|p| p.name == *n)).map(|(n, _)| n.to_string())));
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    let Some(opening) = view(source, name).map(|v| v.opening) else { return vec![] };
    for keep in [false, true] {
        let mut pass = Pass { values: Values { unit: &unit, locals: &locals, keep }, loads: vec![] };
        let mut body = pass.list(flat(func.body.clone()), &mut Env::new());
        let loads = std::mem::take(&mut pass.loads);
        body = pass.tiles(body, &mut Env::new());
        // a tile's arguments are written out at each use in the source, which is where its words come from
        if loads.is_empty() || keep && loads.iter().all(|l| !l.block) {
            break;
        }
        shared_ends(&mut body, &mut 0);
        for (unsigned, height_first) in [(true, true), (false, true), (true, false), (false, false)] {
            let wide = child(&loads, &body, &locals, unsigned, height_first);
            let mut slim = wide.clone();
            let to = narrowed(&mut slim, &func, &unit, false);
            for (mut body, to) in [(slim, to), (wide, vec![])] {
                as_fields(&mut body, &text);
                let mut t: String = source[..func.start].iter().collect();
                let mut printed = String::new();
                print(&body, 1, &mut printed);
                t.push_str(&macros(&printed));
                t.push_str(&declared(&source[func.start..opening].iter().collect::<String>(), &to));
                t.push_str("{\n");
                t.push_str(&printed);
                t.push('}');
                t.extend(&source[func.end..]);
                if seen.insert(t.clone()) {
                    out.push((cs(FAMILY), cs(&t)));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packet_run_tile_load.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A load of an 8-bit image, as `slot_cursor_packets` leaves m2c's.
    fn draft(tail: &str) -> String {
        let packet = |a: &str, b: &str| format!("{{ __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); __pkt->w0 = {a}; __pkt->w1 = {b}; }}\n");
        let words = [
            packet("(s32) (((fmt & 7) << 0x15) | (((im->w - 1) & 0xFFF) | 0xFD080000))", "(s32) im->data"),
            "n = n & 0xFFFF;\n".into(),
            packet("(s32) (((fmt & 7) << 0x15) | (((((u32) (n + 8) >> 3) & 0x1FF) << 9) | 0xF5080000))", "0x07080200"),
            packet("0xE6000000", "0"),
            packet("(s32) ((((r->s * 4) & 0xFFF) << 0xC) | (((r->t * 4) & 0xFFF) | 0xF4000000))", "(s32) (((((r->s + n) * 4) & 0xFFF) << 0xC) | ((((r->t + (h & 0xFFFF)) * 4) & 0xFFF) | 0x07000000))"),
            packet("0xE7000000", "0"),
            packet("(s32) (((fmt & 7) << 0x15) | (((((u32) (n + 8) >> 3) & 0x1FF) << 9) | 0xF5080000))", "0x80200"),
            packet("(s32) ((((r->s * 4) & 0xFFF) << 0xC) | (((r->t * 4) & 0xFFF) | 0xF2000000))", tail),
        ];
        format!("typedef struct {{ s32 s; s32 t; u16 n; }} Row;\ntypedef struct {{ u16 w; u8 *data; }} Image;\ntypedef struct {{ s32 w0; s32 w1; }} __Packet;\nextern void *G;\nvoid f(Row *r, Image *im, s32 fmt, s32 h) {{\n    s32 n;\n    n = r->n;\n    {}}}\n", words.concat())
    }
    const TAIL: &str = "(s32) ((((r->s + n) * 4) & 0xFFF) << 0xC | (((r->t + (h & 0xFFFF)) * 4) & 0xFFF))";

    #[test]
    fn seven_packets_become_the_macro_with_their_arguments() {
        let found = variants(&cs(&draft(TAIL)), &cs("f"), &[]);
        let text: String = found[0].1.iter().collect();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(found.len(), 4);
        assert!(text.contains("u16 tile_width; u16 tile_height; tile_height = h; tile_width = r->n; __LoadTextureTile(G, (s32) im->data, fmt, 1, 1, im->w, (u32) r->s, (u32) r->t, (u32) r->s + tile_width, (u32) r->t + tile_height, 0, 2, 2, 0, 0, 0, 0); }"), "{text}");
    }

    #[test]
    fn another_mode_or_a_missing_command_declines() {
        for (a, b) in [("0x80200", "0x80100"), ("0xE6000000", "0xE8000000"), ("0xF2000000", "0xF3000000")] {
            assert!(variants(&cs(&draft(TAIL).replace(a, b)), &cs("f"), &[]).is_empty(), "{b}");
        }
        // the tile drawn with has another palette mode than the one it is loaded through
        assert!(variants(&cs(&draft(TAIL).replacen("0x80200", "0x80210", 1)), &cs("f"), &[]).is_empty());
    }

    #[test]
    fn a_block_load_keeps_its_bound_inside_the_word() {
        let packet = |a: &str, b: &str| format!("{{ __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); __pkt->w0 = {a}; __pkt->w1 = {b}; }}\n");
        let words = [
            packet("t | 0xFD100000", "(s32) im->data"),
            packet("t | 0xF5100000", "0x07080200"),
            packet("0xE6000000", "0"),
            "{ __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); __pkt->w0 = 0xF3000000; n = ((u32) (im->w * h) >> 1) - 1; if (n >= 0x800U) { n = 0x7FF; } __pkt->w1 = (s32) (((n & 0xFFF) << 0xC) | 0x07000000); }\n".into(),
            packet("0xE7000000", "0"),
            packet("(s32) (t | ((((im->w >> 3) & 0x1FF) << 9) | 0xF5080000))", "0x80200"),
            packet("0xF2000000", "(s32) ((((im->w - 1) * 4) & 0xFFF) << 0xC | (((h - 1) * 4) & 0xFFF))"),
        ];
        let draft = format!("typedef struct {{ u16 w; u8 *data; }} Image;\ntypedef struct {{ s32 w0; s32 w1; }} __Packet;\nextern void *G;\nvoid f(Image *im, s32 fmt, s32 h) {{\n    s32 t;\n    u32 n;\n    t = (fmt & 7) << 0x15;\n    {}}}\n", words.concat());
        let found = variants(&cs(&draft), &cs("f"), &[]);
        assert_eq!(found.len(), 1);
        let text = found[0].1.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains("s32 h) { __LoadTextureBlock(G, (s32) im->data, fmt, 2, 1, 1, 0, ((u32) (im->w * h) >> 1) - 1, 0, im->w >> 3, 0, 0, im->w - 1, h - 1, 0, 2, 2, 0, 0, 0, 0); }"), "{text}");
        // a highest texel without the SDK's bound, or bounded elsewhere
        for (a, b) in [("if (n >= 0x800U) { n = 0x7FF; }", ""), ("0x800U", "0x400U")] {
            assert!(variants(&cs(&draft.replace(a, b)), &cs("f"), &[]).is_empty(), "{b}");
        }
    }

    #[test]
    fn a_block_load_spelled_out_in_cases_is_one_macro() {
        let packet = |a: &str, b: &str| format!("{{ __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); __pkt->w0 = {a}; __pkt->w1 = {b}; }}\n");
        let mask = "((m & 0xF) << 0xE)";
        let words = [
            packet("0xFD100000", "image"),
            packet("0xF5100000", &format!("(s32) ({mask} | 0x07000000)")),
            packet("0xE6000000", "0"),
            "{ __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); __pkt->w0 = 0xF3000000;
                a = w & 0xFFFF; b = a; if (a < 0) { b = a + 3; } b = b >> 2; c = 0x800; if (b > 0) { c = b + 0x7FF; }
                n = a * (h & 0xFFFF) - 1; if (n >= 0x800) { n = 0x7FF; }
                d = a; if (a < 0) { d = a + 3; } d = d >> 2;
                if (d <= 0) { e = c & 0xFFF; } else { e = (c / d) & 0xFFF; }
                __pkt->w1 = (s32) (((n & 0xFFF) << 0xC) | 0x07000000 | e); }\n".into(),
            packet("0xE7000000", "0"),
            packet("(s32) (((((s32) ((w & 0xFFFF) * 2 + 7) >> 3) & 0x1FF) << 9) | 0xF5100000)", &format!("(s32) (((p & 0xF) << 0x14) | {mask})")),
            packet("(s32) ((((x * 4) & 0xFFF) << 0xC) | (((y * 4) & 0xFFF) | 0xF2000000))", "(s32) ((((x + (w & 0xFFFF) - 1) * 4) & 0xFFF) << 0xC | (((y + (h & 0xFFFF) - 1) * 4) & 0xFFF))"),
        ];
        let draft = format!("typedef struct {{ s32 w0; s32 w1; }} __Packet;\nextern void *G;\nvoid f(s32 image, s32 w, s32 h, s32 x, s32 y, s32 m, s32 p) {{\n    s32 a; s32 b; s32 c; s32 d; s32 e; s32 n;\n    {}}}\n", words.concat());
        let made = |t: &str| variants(&cs(t), &cs("f"), &[]).into_iter().map(|(_, t)| t.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
        let found = made(&draft);
        // the mask is no constant, the step's four cases are one division, and the copies and their ifs are gone
        assert!(found[0].contains("void f(s32 image, u16 w, u16 h, s32 x, s32 y, s32 m, s32 p) { __LoadTextureBlock(G, image, 0, 2, 2, 1, 0, w * h - 1, __TILE_DXT(w * 2 / 8), (s32) (w * 2 + 7) >> 3, x, y, x + w - 1, y + h - 1, p, 0, 0, 0, m, 0, 0); }"), "{found:?}");
        // half as many words, told by the sign, are bytes over 8 as well; told by zero they are a shift
        let half = draft.replace("b = a; if (a < 0) { b = a + 3; } b = b >> 2;", "b = a >> 1;").replace("d = a; if (a < 0) { d = a + 3; } d = d >> 2;", "d = a >> 1;");
        assert!(made(&half)[0].contains("__TILE_DXT(w * 4 / 8)"), "{:?}", made(&half));
        let zero = half.replace("if (b > 0) { c = b + 0x7FF; }", "if (b != 0) { c = b + 0x7FF; }").replace("if (d <= 0) {", "if (d == 0) {");
        assert!(made(&zero)[0].contains("__TILE_DXT(w >> 1)"), "{:?}", made(&zero));
        // a single packet that sets a tile next to a load is written like the load's own
        let more = format!("{}f(0, 0, 0, 0, 0, 0, 0);\n{}{}}}\n", draft.strip_suffix("}\n").unwrap(), packet("0xF5480200", "0x0100C011"), packet("(s32) (((x & 0xFFF) << 0xC) | ((y & 0xFFF) | 0xF2000000))", "0x0103C03C"));
        assert!(made(&more)[0].contains("__SetTile(G, 2, 1, 1, 1, 0, 0, 3, 0, 0, 1, 1); __TileCmd(G, 0xF2, 1, x, y, 0x3C, 0x3C); }"), "{:?}", made(&more));
        // a corner in smaller units, shifted before its mask
        let fine = draft.replace("(((x * 4) & 0xFFF) << 0xC) | (((y * 4) & 0xFFF) |", "(((x >> 3) & 0xFFC) << 0xC) | (((y * 4) & 0xFFF) |").replace("((x + (w & 0xFFFF) - 1) * 4) & 0xFFF", "((x >> 5) + w) * 4");
        assert!(made(&fine)[0].contains(">> 3, x >> 5, y, "), "{:?}", made(&fine));
        // another rounding is another step: it stays as the draft has it
        assert!(made(&draft.replace("0x7FF; }\n", "0x7FE; }\n").replace("b + 0x7FF", "b + 0x7FE")).iter().all(|t| !t.contains("__TILE_DXT(w")));
    }

    #[test]
    fn arms_joined_at_a_tail_become_a_macro_a_path() {
        let source = r"void *f(void *g, s32 size, s32 fmt, s32 img, s32 w, s32 h) {
    void *a;
    void *b;
    s32 c;
    s32 v;
    a = g + 8;
    if ((size & 0xFF) != 1) {
        if ((size & 0xFF) != 2) {
            return g;
        }
        *(s32 *) ((s8 *) g + 0) = ((fmt & 7) << 0x15) | (((((s16) w) - 1) & 0xFFF) | 0xFD100000);
        c = 0xF5100000;
        goto tail;
    }
    *(s32 *) ((s8 *) g + 0) = ((fmt & 7) << 0x15) | (((((s16) w) - 1) & 0xFFF) | 0xFD080000);
    c = 0xF5080000;
tail:
    b = a + 8;
    v = (((h << 0x10) >> 0xE) - 4) & 0xFFF;
    *(s32 *) ((s8 *) g + 4) = img;
    *(s32 *) ((s8 *) b + 0) = 0xE6000000;
    *(s32 *) ((s8 *) a + 0) = c;
    *(s32 *) ((s8 *) a + 4) = 0x07000000;
    *(s32 *) ((s8 *) b + 4) = 0;
    *(s32 *) ((s8 *) b + 8) = 0xF4000000;
    *(s32 *) ((s8 *) b + 0xC) = (((((s16) w - 1) * 4) & 0xFFF) << 0xC) | (v | 0x07000000);
    *(s32 *) ((s8 *) b + 0x10) = 0xE7000000;
    *(s32 *) ((s8 *) b + 0x14) = 0;
    *(s32 *) ((s8 *) b + 0x18) = c;
    *(s32 *) ((s8 *) b + 0x1C) = 0;
    *(s32 *) ((s8 *) b + 0x20) = 0xF2000000;
    *(s32 *) ((s8 *) b + 0x24) = ((((s16) w - 1) * 4) & 0xFFF) << 0xC | v;
    return b + 0x28;
}
";
        let found = variants(&cs(source), &cs("f"), &[]);
        assert_eq!(found.len(), 2);
        let text = |k: usize| found[k].1.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        let load = |z: i64| format!("case {z}: __LoadTextureTile(g, img, fmt, {z}, {z}, w, 0, 0, w - 1, h - 1, 0, 0, 0, 0, 0, 0, 0); break;");
        assert!(text(0).contains(&format!("void *f(void *g, u8 size, s32 fmt, s32 img, s16 w, s16 h) {{ switch (size) {{ {} {} }} return g; }}", load(1), load(2))), "{}", text(0));
        assert!(text(1).contains("s32 h) { switch (size & 0xFF) {"), "{}", text(1));
        // a word nobody wrote
        assert!(variants(&cs(&source.replace("    *(s32 *) ((s8 *) b + 0x14) = 0;\n", "")), &cs("f"), &[]).is_empty());
    }
}
