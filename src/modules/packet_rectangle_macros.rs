//! Display-list packets that draw rectangles, written as the SDK's macros with the edges read out of the words.
//!
//! - A fill (0xF6) becomes `gDPFillRectangle`'s four edges. Which of them are kept in locals decides the registers of a drawer of several
//!   bands, and nothing can say that while an edge is `((y & 0x3FF) * 4) | 0xF677C000`: `shared_edge_locals` reads the macro's arguments,
//!   and gets each child of this family to work on, as the edges written in place are often worse than the draft.
//! - A clipped texture rectangle (0xE4, 0xE1, 0xF1) becomes `gSPScisTextureRectangle`. m2c shows each `MAX((s16) x, 0)` as
//!   `x & (~(s16) x >> 31)`, halves of it above a loop, and the texture's start corrected in an `if` ladder. The corners come from the first packet, the steps from
//!   the last, and the start from the one way through the ladder on which no corner is negative. The macro tests the second corner as wide
//!   as it is; a ladder without that test had an unsigned one.
//!
//! Every local a word reads is replaced by its value (`packet_run_tile_load` follows them); a second child names the locals again that hold a
//! division, which no compiler moves out of a loop, or something read from memory.
//!
//! Why no rule: the fields' values stand in locals set in other statements, and the ladder has to be followed.
//! Cases (KMC GCC 2.7.2 -O2): a view-border drawer of three fills, 163 instructions, and an image strip drawer of 624.
use super::c_tree::*;
use super::integer_repair_support::view;
use super::packet_run_tile_load::{alike, bare, flat, own_bound, self_read, shifted, Env, Fields, Packet, Values, DEFINES};
use super::slot_cursor_packets::{as_fields, assigned, effects, sets, unread};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "packet_rectangle_macros";
const FILL: &str = "__FillRectangle";
const CLIPPED: &str = "__ClippedRectangle";
/// How many ways through a texture start's ladder are followed, and how many statements may stand between the packets.
const WAYS: usize = 32;
const BETWEEN: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 59,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FILL_MACRO: &str = r"#define __FillRectangle(x0, y0, x1, y1) \
    __PKT(@G@, __SH(0xF6, 24, 8) | __SH(x1, 14, 10) | __SH(y1, 2, 10), __SH(x0, 14, 10) | __SH(y0, 2, 10))
";
const CLIPPED_MACRO: &str = r"#define __RECT_MAX(a, b) ((a) > (b) ? (a) : (b))
#define __RECT_MIN(a, b) ((a) < (b) ? (a) : (b))
#define __RECT_CUT(p, d) (((s16) (d) < 0) ? __RECT_MAX(((s16) (p) * (s16) (d)) >> 7, 0) : __RECT_MIN(((s16) (p) * (s16) (d)) >> 7, 0))
#define __ClippedRectangle(xl, yl, xh, yh, tile, s, t, dsdx, dtdy) { \
    __PKT(@G@, __SH(0xE4, 24, 8) | __SH(__RECT_MAX((s16) (xh), 0), 12, 12) | __SH(__RECT_MAX((s16) (yh), 0), 0, 12), \
        __SH(tile, 24, 3) | __SH(__RECT_MAX((s16) (xl), 0), 12, 12) | __SH(__RECT_MAX((s16) (yl), 0), 0, 12)) \
    __PKT(@G@, __SH(0xE1, 24, 8), __SH((s) - (((s16) (xl) < 0) ? __RECT_CUT(xl, dsdx) : 0), 16, 16) | __SH((t) - (((yl) < 0) ? __RECT_CUT(yl, dtdy) : 0), 0, 16)) \
    __PKT(@G@, __SH(0xF1, 24, 8), __SH(dsdx, 16, 16) | __SH(dtdy, 0, 16)) }
";

/// The value of an edge's field of 10 bits at `at`, whichever side of its mask the draft scales it on.
fn edge(f: &Fields, at: i64, u: &Unit) -> Option<E> {
    let mut found = f.values.iter().filter_map(|(k, v)| {
        let (inner, by) = shifted(v, u);
        if *k == at { Some(v.clone()) } else { (k + by == at).then_some(inner) }
    });
    match (found.next(), found.next()) {
        (Some(e), None) => Some(e),
        (None, _) => Some(num(f.constant >> at & 0x3FF)),
        _ => None,
    }
}

fn command(p: &Packet, u: &Unit) -> i64 {
    Fields::of(&p.w0, u).constant >> 24 & 0xFF
}

fn fill(p: &Packet, u: &Unit) -> Option<Vec<E>> {
    let (w0, w1) = (Fields::of(&p.w0, u), Fields::of(&p.w1, u));
    let known = |f: &Fields| f.values.iter().all(|(k, v)| [2, 14].contains(k) || [2, 14].contains(&(k + shifted(v, u).1)));
    if w0.constant & 0xFF00_0003 != 0xF600_0000 || w1.constant & 0xFF00_0003 != 0 || !known(&w0) || !known(&w1) {
        return None;
    }
    Some(vec![edge(&w1, 14, u)?, edge(&w1, 2, u)?, edge(&w0, 14, u)?, edge(&w0, 2, u)?])
}

/// `x` of `MAX((s16) x, 0)` as `x & (~(s16) x >> 31)`.
fn floored(e: &E, u: &Unit) -> Option<E> {
    if let Some(v) = fold(e, u) {
        return Some(num(v));
    }
    let E::Bin("&", a, b) = bare(e) else { return None };
    if fold(b, u) == Some(0xFFC) || fold(b, u) == Some(0xFFF) {
        return floored(a, u);
    }
    for (x, sign) in [(a, b), (b, a)] {
        if let E::Bin(">>", inner, n) = bare(sign) {
            if let (E::Un("~", y), Some(31)) = (bare(inner), fold(n, u)) {
                if narrow(y) == narrow(x) {
                    return Some(bare(x).clone());
                }
            }
        }
    }
    None
}

/// A value's text whatever width it is read at.
fn narrow(e: &E) -> String {
    match e {
        E::Cast(t, a) if t.ptr == 0 => narrow(a),
        e => alike(e),
    }
}

/// What a condition says of a corner: `Some(true)` when it holds for a negative one.
fn negative(c: &E, corner: &E, u: &Unit) -> Option<bool> {
    match c {
        E::Un("!", a) => negative(a, corner, u).map(|n| !n),
        E::Bin(op @ ("<" | ">="), a, k) if fold(k, u) == Some(0) && narrow(a) == narrow(corner) => Some(*op == "<"),
        // the sign of `y << 2` read as a bit of `y`
        E::Bin("&", a, m) => {
            let (inner, by) = shifted(corner, u);
            (narrow(a) == narrow(&inner) && fold(m, u)? & 0xFFFF_FFFF == 1 << (31 - by)).then_some(true)
        }
        E::Cast(_, a) => negative(a, corner, u),
        _ => None,
    }
}

/// The start's word on one way through the ladder, and what the conditions on it said.
type Way = (Vec<(E, bool)>, E);

struct Pass<'a> {
    values: Values<'a>,
    cursor: Option<E>,
    made: usize,
    clipped: usize,
    /// What the ladders that went had set.
    gone: BTreeSet<String>,
}

impl Pass<'_> {
    /// The ladder with its packet's block opened: `__start` is set to the packet's second word.
    fn opened(&self, body: &[S]) -> Option<Vec<S>> {
        let mut out = vec![];
        for s in body {
            match s {
                S::If(c, a, b) => out.push(S::If(c.clone(), self.opened(a)?, self.opened(b)?)),
                S::Block(b) => {
                    for s in &b[2.min(b.len())..] {
                        match s {
                            S::Expr(E::Asg("=", a, v)) => match &**a {
                                E::Mem(_, m, true) if m == "w0" && fold(v, self.values.unit)? & 0xFFFF_FFFF == 0xE100_0000 => {}
                                E::Mem(_, m, true) if m == "w1" => out.push(asg(id("__start"), (**v).clone())),
                                E::Id(_) => out.push(s.clone()),
                                _ => return None,
                            },
                            S::If(..) => out.push(s.clone()),
                            _ => return None,
                        }
                    }
                }
                s => out.push(s.clone()),
            }
        }
        Some(out)
    }
    /// Every way through the opened ladder, with the locals' values followed.
    fn ways(&self, body: &[S], mut env: Env, said: &mut Vec<(E, bool)>, mut word: Option<E>, out: &mut Vec<Way>) -> Option<()> {
        for (k, s) in body.iter().enumerate() {
            if let S::If(c, a, b) = s {
                let c = self.values.known(&env, c);
                if effects(&c) {
                    return None;
                }
                for (arm, holds) in [(a, true), (b, false)] {
                    said.push((c.clone(), holds));
                    self.ways(&[arm.as_slice(), &body[k + 1..]].concat(), env.clone(), said, word.clone(), out)?;
                    said.pop();
                }
                return Some(());
            }
            match sets(s)? {
                ("__start", _) if word.is_some() => return None,
                ("__start", v) => word = Some(self.values.known(&env, v)),
                (n, v) => self.values.set(&mut env, n, v),
            }
        }
        out.push((said.clone(), word?));
        (out.len() <= WAYS).then_some(())
    }

    /// The three packets of a clipped rectangle that begin at `body[0]`: how many statements they take, and the statements for them.
    fn rectangle(&self, body: &[S], env: &mut Env) -> Option<(usize, Vec<S>, E, BTreeSet<String>)> {
        let u = self.values.unit;
        let mut after = env.clone();
        let mut late = vec![];
        let first = self.values.packet(&mut after, &body[0], Some(&mut late))?;
        let (w0, w1) = (Fields::of(&first.w0, u), Fields::of(&first.w1, u));
        if w0.constant >> 24 & 0xFF != 0xE4 || !late.is_empty() {
            return None;
        }
        let corner = |f: &Fields, at: i64| floored(&f.get(at, 12)?, u);
        let [xl, yl, xh, yh] = [corner(&w1, 12)?, corner(&w1, 0)?, corner(&w0, 12)?, corner(&w0, 0)?];
        let tile = w1.get(24, 3)?;
        let mut kept: Vec<S> = inside(&body[0]);
        // the last packet, and what stands before it
        let last = body.iter().enumerate().skip(2).take(BETWEEN).find(|(_, s)| {
            let mut none = Env::new();
            self.values.packet(&mut none, s, Some(&mut vec![])).is_some_and(|p| command(&p, u) == 0xF1)
        })?.0;
        let holds_packet = |s: &S| {
            let mut y = false;
            each_expr(std::slice::from_ref(s), &mut |e| y |= matches!(e, E::Mem(_, m, true) if m == "w1"));
            y
        };
        let mut ladder = vec![];
        let mut gone = BTreeSet::new();
        for s in &body[1..last] {
            if holds_packet(s) || matches!(s, S::If(..)) {
                gone.extend(assigned(s));
                ladder.push(s.clone());
            } else if let Some((n, v)) = sets(s).filter(|(n, v)| self.values.locals.contains(*n) && !effects(v)) {
                self.values.set(&mut after, n, v);
                kept.push(s.clone());
                ladder.push(s.clone());
            } else {
                for n in assigned(s) {
                    after.remove(&n);
                    after.retain(|_, e| !uses(e, &n));
                }
                late.push(s.clone());
            }
        }
        let end = self.values.packet(&mut after, &body[last], Some(&mut late))?;
        kept.extend(inside(&body[last]).into_iter().filter(|s| sets(s).is_some()));
        if end.cursor != first.cursor {
            return None;
        }
        let steps = Fields::of(&end.w1, u);
        let [dsdx, dtdy] = [steps.get(16, 16)?, steps.get(0, 16)?];
        let mut ways = vec![];
        self.ways(&self.opened(&ladder)?, env.clone(), &mut vec![], None, &mut ways)?;
        let tested = |c: &E, corner: &E| negative(c, corner, u);
        let sign = |way: &Way, corner: &E| way.0.iter().find_map(|(c, held)| tested(c, corner).map(|n| n == *held));
        let axis = |corner: &E| ways.iter().any(|w| sign(w, corner).is_some());
        if !axis(&xl) && !axis(&yl) {
            return None;
        }
        let plain = ways.iter().find(|w| sign(w, &xl) != Some(true) && sign(w, &yl) != Some(true))?;
        let word = Fields::of(&plain.1, u);
        let [s, t] = [word.get(16, 16)?, word.get(0, 16)?];
        let yl = if axis(&yl) || fold(&yl, u).is_some() { yl } else { E::Cast(Ty::of("u32"), Box::new(yl)) };
        let args: Vec<E> = [xl, yl, xh, yh, tile, s, t, dsdx, dtdy].into_iter().map(|e| self.values.named(e, &after)).collect();
        // the ladder's own locals go with it, and what changed on the way must not be read by the macro
        let moved: BTreeSet<String> = late.iter().flat_map(assigned).collect();
        if args.iter().any(|a| moved.iter().chain(&gone).any(|n| uses(a, n))) {
            return None;
        }
        let mut out = kept;
        out.push(S::Expr(E::Call(Box::new(id(CLIPPED)), args)));
        out.extend(late);
        *env = after;
        Some((last + 1, out, first.cursor, gone))
    }

    fn one_cursor(&mut self, c: &E) -> bool {
        *self.cursor.get_or_insert_with(|| c.clone()) == *c
    }

    fn list(&mut self, body: Vec<S>, env: &mut Env) -> Vec<S> {
        let mut out: Vec<S> = vec![];
        let mut at = 0;
        while at < body.len() {
            let mut s = body[at].clone();
            at += 1;
            if let Some((n, v)) = sets(&s) {
                if self.values.locals.contains(n) && !effects(v) {
                    self.values.set(env, n, v);
                    out.push(s);
                    continue;
                }
            }
            if let Some((took, with, cursor, gone)) = self.rectangle(&body[at - 1..], env) {
                if self.one_cursor(&cursor) {
                    out.extend(with);
                    at += took - 1;
                    self.made += 1;
                    self.clipped += 1;
                    self.gone.extend(gone.into_iter().filter(|n| self.values.locals.contains(n)));
                    continue;
                }
            }
            if let Some(p) = self.values.packet(env, &s, None) {
                match fill(&p, self.values.unit).filter(|_| self.one_cursor(&p.cursor)) {
                    Some(args) => {
                        out.extend(inside(&s));
                        out.push(S::Expr(E::Call(Box::new(id(FILL)), args)));
                        self.made += 1;
                    }
                    None => out.push(s),
                }
                continue;
            }
            let mut inner = Pass { values: Values { ..self.values }, cursor: self.cursor.take(), made: 0, clipped: 0, gone: BTreeSet::new() };
            self.values.past(env, &mut s, &mut |b, env| inner.list(b, env));
            self.cursor = inner.cursor;
            self.made += inner.made;
            self.clipped += inner.clipped;
            self.gone.extend(inner.gone);
            out.push(s);
        }
        out
    }
}

/// The statements of a packet's block that are no store of a word.
fn inside(s: &S) -> Vec<S> {
    match s {
        S::Block(b) => b.iter().skip(2).filter(|s| sets(s).is_some() || own_bound(s).is_some()).cloned().collect(),
        _ => vec![],
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    let upper = text.to_uppercase();
    if !text.contains("__pkt->w0") || text.contains(FILL) || text.contains(CLIPPED) || !(upper.contains("0XF6") || upper.contains("0XE1000000")) {
        return vec![];
    }
    let n: String = name.iter().collect();
    let (Some((unit, func)), Some(opening)) = (read(source, header, &n), view(source, name).map(|v| v.opening)) else { return vec![] };
    let mut locals = BTreeSet::new();
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            locals.extend(v.iter().filter(|v| v.ty.dims.is_empty() && v.storage.is_empty() && v.name != "__pkt").map(|v| v.name.clone()));
        }
    });
    let mut out: Vec<(Text, Text)> = vec![];
    for keep in [true, false] {
        let mut pass = Pass { values: Values { unit: &unit, locals: &locals, keep }, cursor: None, made: 0, clipped: 0, gone: BTreeSet::new() };
        let mut body = pass.list(flat(func.body.clone()), &mut Env::new());
        let (Some(cursor), true) = (&pass.cursor, pass.made > 0) else { return vec![] };
        // a local read only by one that goes is dropped in the next round
        loop {
            let before = body.clone();
            self_read(&mut body, &locals);
            unread(&mut body, &locals);
            if body == before {
                break;
            }
        }
        // one of a ladder's locals is still read: its value went with the ladder
        let mut lost = false;
        each_expr(&body, &mut |e| lost |= matches!(e, E::Id(n) if pass.gone.contains(n)));
        if lost {
            return vec![];
        }
        as_fields(&mut body, &text);
        let mut printed = String::new();
        print(&body, 1, &mut printed);
        let mut t: String = source[..func.start].iter().collect();
        if !text.contains("define __PKT(") {
            t.push_str(DEFINES);
        }
        for (called, define) in [(FILL, FILL_MACRO), (CLIPPED, CLIPPED_MACRO)] {
            if printed.contains(&format!("{called}(")) {
                t.push_str(&define.replace("@G@", &show(cursor)));
            }
        }
        t.extend(&source[func.start..opening]);
        t.push_str("{\n");
        t.push_str(&printed);
        t.push('}');
        t.extend(&source[func.end..]);
        let child = cs(&t);
        if out.iter().any(|(_, x)| *x == child) {
            continue;
        }
        if pass.made > pass.clipped {
            out.extend(super::shared_edge_locals::variants(&child, name).into_iter().map(|(_, t)| (cs(FAMILY), t)));
        }
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packet_rectangle_macros.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(a: &str, b: &str) -> String {
        format!("{{ __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); __pkt->w0 = {a}; {b} }}\n")
    }
    fn children(locals: &str, body: &str) -> Vec<String> {
        let source = format!("typedef struct {{ s32 top; s32 y; s32 h; }} View;\ntypedef struct {{ s32 w0; s32 w1; }} __Packet;\nextern void *G;\nvoid f(View *v, s32 x, s32 y, s32 w, u32 dx, u32 dy) {{\n    {locals}\n    {body}}}\n");
        variants(&cs(&source), &cs("f"), &[]).into_iter().map(|(_, t)| t.iter().collect::<String>().split_once("u32 dy) {").unwrap().1.split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn a_fill_gets_its_edges_back_and_bands_share_them() {
        let one = packet("(s32) ((((v->top - 1) & 0x3FF) * 4) | 0xF677C000)", "__pkt->w1 = 0;");
        let two = packet("0xF677C3BC", "__pkt->w1 = (s32) ((t & 0x3FF) * 4);");
        let three = packet("(s32) ((((v->y + v->h - 1) & 0x3FF) * 4) | 0xF677C000)", "__pkt->w1 = (v->top * 4) & 0xFFC;");
        let body = format!("if (v->top != 0) {{ {one} }} t = v->y + v->h; if (t != 0xF0) {{ {two} }} {three}");
        let got = children("s32 t;", &body);
        assert!(got.iter().any(|t| t == "if (v->top != 0) { __FillRectangle(0, 0, 0x1DF, v->top - 1); } if (v->y + v->h != 0xF0) { __FillRectangle(0, v->y + v->h, 0x1DF, 0xEF); } __FillRectangle(0, v->top, 0x1DF, v->y + v->h - 1); }"), "{got:?}");
        assert!(got.iter().any(|t| t.contains("edge_3 = v->top; if (edge_3 != 0) { __FillRectangle(0, 0, 0x1DF, edge_3 - 1); }") && t.contains("edge_3 = 0xF0; if (edge_1 != edge_3) {")), "{got:?}");
        // a bit no edge has
        assert!(children("s32 t;", &packet("(s32) (((v->top & 0x3FF) * 4) | 0xF677C001)", "__pkt->w1 = 0;")).is_empty());
    }

    const CLIP: &str = "k = x * 4; far = ((x + w) * 4) & (~(s16) ((x + w) * 4) >> 0x1F) & 0xFFC; \
        { __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); \
        __pkt->w1 = (s32) ((((x * 4) & ((s32) ~(s16) k >> 0x1F) & 0xFFC) << 0xC) | ((y * 4) & ((s32) ~(s16) (y * 4) >> 0x1F) & 0xFFC)); \
        __pkt->w0 = (s32) ((far << 0xC) | (((v->h * 4) & ((s32) ~(s16) (v->h * 4) >> 0x1F) & 0xFFC) | 0xE4000000)); } \
        if (k < 0) { { __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); __pkt->w0 = 0xE1000000; \
        if ((s16) dx < 0) { a = (k * (s16) dx) >> 7; b = ~a >> 0x1F; } else { a = (k * (s16) dx) >> 7; b = -(a < 1); } __pkt->w1 = (0x20 - (a & b)) << 0x10; } } \
        else { { __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); __pkt->w0 = 0xE1000000; __pkt->w1 = 0x200000; } } \
        n += 8; ";

    #[test]
    fn a_clipped_rectangle_is_read_out_of_its_three_packets() {
        let last = packet("0xF1000000", "n -= 1; __pkt->w1 = (dx << 0x10) | (dy & 0xFFFF);");
        let locals = "s32 k; s32 far; s32 a; s32 b; s32 n;";
        let got = children(locals, &format!("{CLIP}{last} g(n); {}", packet("0xE7000000", "__pkt->w1 = 0;")));
        assert_eq!(got.len(), 1);
        assert!(got[0].starts_with("s32 n; __ClippedRectangle(x * 4, (u32) (y * 4), (x + w) * 4, v->h * 4, 0, 0x20, 0, dx, dy); n += 8; n -= 1; g(n); { __Packet"), "{got:?}");
        // the ladder's local read afterwards, no floor on a corner, another command in between
        assert!(children(locals, &format!("{CLIP}{last} g(a);")).is_empty());
        assert!(children(locals, &format!("{}{last}", CLIP.replace("(~(s16) ((x + w) * 4) >> 0x1F) &", ""))).is_empty());
        assert!(children(locals, &format!("{CLIP}{}{last}", packet("0xE7000000", "__pkt->w1 = 0;"))).is_empty());
    }
}
