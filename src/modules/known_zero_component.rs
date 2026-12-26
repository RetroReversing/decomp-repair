//! known_zero_component: a float member just set to zero and then added or subtracted, written as the zero it is.
//!
//! ```text
//! cur.y = 0.0f;                    cur.y = 0.0f;
//! cur.z = r * c;             ->    cur.z = r * c;
//! top.y = cur.y + h;               top.y = h;
//! bot.y = cur.y - h;               bot.y = -h;
//! ```
//!
//! Without `-ffast-math` GCC keeps `0.0f + h` (minus zero plus zero is zero), so a sum with a member it knows to be zero
//! compiles to an `add.s` with a zero register. Where the target has a `mov.s` or a `neg.s` the source had no sum: the
//! game's macro or author wrote the height itself. This is a difference of spelling the draft made, not of what is
//! computed for any height that isn't minus zero.
//!
//! One child, every such sum at once, and with several zero members one child each. The member's last store before the
//! use must be the literal, in the same run of statements, with nothing between that could change it: no store to it or
//! through a pointer, no call that is given its address, no label. Only locals (records and arrays of the frame).
//! Case: a 528-instruction N64 ribbon of quads (SN GCC 2.8.1 -O2): 4281 -> 0, four sums in two blocks.
use super::c_tree::{bodies, bodies_mut, each, each_expr, map_body, map_kids, own, print, read, walk, Func, E, S};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "known_zero_component";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 98,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn zero(e: &E) -> bool {
    match e {
        E::Flt(t) => t.trim_end_matches(['f', 'F']).parse::<f64>() == Ok(0.0),
        _ => false,
    }
}

/// The local a place without a pointer belongs to: `v.y`, `v[1]`, `m.row[2].x`.
fn root(e: &E) -> Option<&str> {
    match e {
        E::Id(n) => Some(n),
        E::Mem(a, _, false) => root(a),
        E::Index(a, k) if matches!(&**k, E::Num(..)) => root(a),
        _ => None,
    }
}

/// The places known to be zero after an expression; a sum with one of them is written without it.
struct Known {
    places: Vec<E>,
    /// The locals it is about.
    locals: BTreeSet<String>,
    /// Locals a pointer could reach (`&v`, or an array passed on).
    reached: BTreeSet<String>,
    only: Option<E>,
    done: Vec<E>,
}

impl Known {
    fn is(&mut self, e: &E) -> bool {
        let hit = self.places.contains(e) && root(e).is_some_and(|n| self.locals.contains(n)) && self.only.as_ref().map_or(true, |o| o == e);
        if hit && !self.done.contains(e) {
            self.done.push(e.clone());
        }
        hit
    }

    fn folded(&mut self, e: E) -> E {
        let e = map_kids(e, &mut |k| self.folded(k));
        match e {
            E::Bin("+", a, b) if self.is(&a) => *b,
            E::Bin("+", a, b) if self.is(&b) => *a,
            E::Bin("-", a, b) if self.is(&b) => *a,
            E::Bin("-", a, b) if self.is(&a) => E::Un("-", b),
            e => e,
        }
    }

    /// What an expression that ran leaves unknown.
    fn after(&mut self, e: &E) {
        let mut out: Vec<E> = vec![];
        let mut wild = false;
        walk(e, &mut |x| match x {
            E::Asg(_, to, _) | E::Post(_, to) | E::Un("++" | "--", to) => match root(to) {
                Some(_) => out.push((**to).clone()),
                None => wild = true,
            },
            E::Call(..) => wild = true,
            _ => {}
        });
        let reached = &self.reached;
        self.places.retain(|p| {
            let name = root(p).unwrap_or_default();
            // a store to the place, to a whole it is part of, or to a part of it
            let mut hit = false;
            for to in &out {
                walk(p, &mut |x| hit |= x == to);
                walk(to, &mut |x| hit |= x == p);
            }
            !hit && !(wild && reached.contains(name))
        });
        if let E::Asg("=", to, value) = e {
            if zero(value) && root(to).is_some() && !matches!(**to, E::Id(_)) {
                self.places.push((**to).clone());
            }
        }
    }

    fn list(&mut self, list: &mut Vec<S>) {
        for s in list.iter_mut() {
            match s {
                S::Expr(_) => {
                    let mut one = vec![std::mem::replace(s, S::Break)];
                    map_body(&mut one, &mut |e| match e {
                        // the place stored to is no sum
                        E::Asg(op, to, value) => E::Asg(op, to, Box::new(self.folded(*value))),
                        e => self.folded(e),
                    });
                    *s = one.pop().unwrap();
                    let S::Expr(e) = &*s else { unreachable!() };
                    let e = e.clone();
                    self.after(&e);
                }
                S::Decl(vars) => {
                    let vals: Vec<E> = vars.iter().filter_map(|v| v.init.clone()).collect();
                    vals.iter().for_each(|e| self.after(e));
                }
                S::Label(_) | S::Case(_) | S::Default => self.places.clear(),
                s => {
                    // a block starts with what is known where it stands, a loop with nothing; after either nothing is
                    // taken from inside, and what it wrote is forgotten
                    let heads: Vec<E> = own(s).into_iter().cloned().collect();
                    heads.iter().for_each(|e| self.after(e));
                    let whole = std::slice::from_ref(&*s).to_vec();
                    let plain = matches!(s, S::If(..) | S::Block(_));
                    let before = self.places.clone();
                    for b in bodies_mut(s) {
                        self.places = if plain { before.clone() } else { vec![] };
                        self.list(b);
                    }
                    self.places = before;
                    let mut inside = vec![];
                    each_expr(&whole, &mut |e| inside.push(e.clone()));
                    let kept = self.places.clone();
                    for e in &inside {
                        if matches!(e, E::Asg(..) | E::Post(..) | E::Un(..) | E::Call(..)) {
                            self.after(e);
                        }
                    }
                    self.places.retain(|p| kept.contains(p));
                    let mut jumps = false;
                    each(&whole, &mut |s| jumps |= matches!(s, S::Label(_)));
                    if jumps {
                        self.places.clear();
                    }
                }
            }
        }
    }
}

fn printed(source: &[char], func: &Func, body: &[S]) -> Text {
    let mut text = String::new();
    print(body, 1, &mut text);
    let opening = (func.start..func.end).find(|&k| source[k] == '{').unwrap_or(func.start);
    let mut out = source[..=opening].to_vec();
    out.push('\n');
    out.extend(text.chars());
    out.push('}');
    out.extend_from_slice(&source[func.end..]);
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((_, func)) = read(source, header, &name) else { return vec![] };
    let mut locals: BTreeSet<String> = BTreeSet::new();
    let mut raw = false;
    let mut spare: BTreeSet<String> = BTreeSet::new();
    each(&func.body, &mut |s| match s {
        S::Raw(_) => raw = true,
        S::Decl(v) => {
            for v in v {
                // a volatile place is read again, a second local of the name is another place
                let odd = v.ty.quals.contains("volatile") || v.storage == "static" || v.ty.ptr > 0;
                if odd || !locals.insert(v.name.clone()) {
                    spare.insert(v.name.clone());
                }
            }
        }
        _ => {}
    });
    if raw {
        return vec![];
    }
    // an address taken, or an array named by itself, is a way to reach the local
    let bare = |e: &E| if let E::Id(n) = e { Some(n.clone()) } else { None };
    let mut reached: BTreeSet<String> = BTreeSet::new();
    each_expr(&func.body, &mut |e| match e {
        E::Un("&", a) => reached.extend(root(a).map(str::to_string)),
        E::Call(_, args) => reached.extend(args.iter().filter_map(root).map(str::to_string)),
        E::Asg(_, _, b) | E::Cast(_, b) => reached.extend(bare(b)),
        E::Bin(_, a, b) => reached.extend(bare(a).into_iter().chain(bare(b))),
        _ => {}
    });
    let locals: BTreeSet<String> = locals.difference(&spare).cloned().collect();
    let made = |only: Option<E>| {
        let mut known = Known { places: vec![], locals: locals.clone(), reached: reached.clone(), only, done: vec![] };
        let mut body = func.body.clone();
        known.list(&mut body);
        (body, known.done)
    };
    let (body, done) = made(None);
    if done.is_empty() {
        return vec![];
    }
    let mut out = vec![(cs(FAMILY), printed(source, &func, &body))];
    if done.len() > 1 {
        for place in done.iter().take(LIMIT - 1) {
            out.push((cs(FAMILY), printed(source, &func, &made(Some(place.clone())).0)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "known_zero_component.variants" {
        return None;
    }
    if a.len() < 2 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    const QUAD: &str = "typedef struct { f32 x, y, z; } V;\nvoid f(f32 h, f32 r) {\n    V a;\n    V b;\n    V c;\n\n    a.x = r;\n    a.y = 0.0f;\n    b.x = a.x + h;\n    b.y = a.y + h;\n    c.y = a.y - h * r;\n    g(&b, &c);\n    c.y = h - a.y;\n    g(&b, &c);\n}\n";

    #[test]
    fn sums_with_a_member_just_set_to_zero() {
        let out = all(QUAD);
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("b.x = a.x + h;\n    b.y = h;\n    c.y = -(h * r);"), "{}", out[0]);
        // the calls are given other vectors
        assert!(out[0].contains("c.y = h;\n    g(&b, &c);\n}"), "{}", out[0]);
    }

    #[test]
    fn a_member_that_may_have_changed_is_read() {
        assert!(all(&QUAD.replace("    b.x = a.x + h;", "    a.y += r;")).is_empty());
        assert!(all(&QUAD.replace("    b.x = a.x + h;", "    if (h > r) {\n        a = b;\n    }")).is_empty());
        assert!(all(&QUAD.replace("    b.x = a.x + h;", "    g(&a, &b);")).is_empty());
        assert!(all(&QUAD.replace("    a.y = 0.0f;", "    if (h > r) {\n        a.y = 0.0f;\n    }")).is_empty());
        // reached by a pointer from the first call on
        let out = all(&QUAD.replace("g(&b, &c);\n    c.y", "g(&a, &c);\n    c.y"));
        assert!(out[0].contains("b.y = h;") && out[0].contains("c.y = h - a.y;"), "{}", out[0]);
    }
}
