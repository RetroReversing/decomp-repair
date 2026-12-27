//! Rust-only repair: the one scratch double of a vector routine, from m2c's local per value.
//!
//! ```text
//! i = (s32) ((n->x * u.x + n->y * u.y + n->z * u.z + K) * L);        d = n->x * u.x + n->y * u.y + n->z * u.z;
//! ..                                                                  i = (s32) ((d + K) * L);
//! s = q * A; v.x = s * n->x; v.y = s * n->y; v.z = s * n->z;    ->    ..
//! t = q * B; v.x = t * n->x; v.y = t * n->y; v.z = t * n->z;          d = q * A; v.x = d * n->x; ..
//!                                                                     d = q * B; v.x = d * n->x; ..
//! ```
//!
//! The source's `DOT(a, b)` and `SCALE(v, a, d)` macros go through one `d`. As one pseudo of several webs GCC gives it another register than
//! it gives short-lived ones, and a dot product used in a longer expression is summed there. m2c names each web by itself and folds
//! the dot product into its reader.
//!
//! A web is the local's whole life: one assignment and its reads, below it in the same list, with no other web between. A dot product is
//! named where it is part of a longer expression that is assigned to a local.
//!
//! Why no rule: naming a dot product alone does not move the score, nor does joining two factors; the webs have to be found over the
//! whole function and joined in one child, and a rule has no notion of a web's end.
use super::c_tree::*;
use super::draft_tree::*;
use super::loop_tree::{addressed, pure};
use super::RustRepairMeta;
use std::collections::{BTreeMap, BTreeSet};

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

const FAMILY: &str = "scratch_double_webs";
type Text = Vec<char>;

/// The vector and the member of `v.x`, `p->x`.
fn part<'a>(e: &'a E, c: &str) -> Option<(&'a E, bool)> {
    match e {
        E::Mem(v, m, arrow) if m == c => Some((v, *arrow)),
        _ => None,
    }
}

/// `a.x * b.x + a.y * b.y + a.z * b.z`; a zero may stand for a product of zeros.
fn dot(e: &E) -> bool {
    let E::Bin("+", xy, z) = e else { return false };
    let E::Bin("+", x, y) = &**xy else { return false };
    let owners = |e: &E, c: &str| -> Option<(E, E)> {
        let E::Bin("*", a, b) = e else { return None };
        Some((part(a, c)?.0.clone(), part(b, c)?.0.clone()))
    };
    let zero = |e: &E| matches!(e, E::Flt(t) if t.trim_end_matches('f').parse() == Ok(0.0));
    let (Some(x), Some(z)) = (owners(x, "x"), owners(z, "z")) else { return false };
    x == z && (zero(y) || owners(y, "y").map_or(false, |y| y == x))
}

struct Webs<'a> {
    name: &'a str,
    /// f64 locals assigned once whose address is not taken, with their reads.
    single: &'a BTreeMap<String, usize>,
    dots: usize,
    joined: BTreeSet<String>,
}

impl Webs<'_> {
    fn list(&mut self, body: &mut Vec<S>, factors: bool) {
        for s in body.iter_mut() {
            bodies_mut(s).into_iter().for_each(|b| self.list(b, factors));
        }
        let mut k = 0;
        while k < body.len() {
            if let S::Expr(E::Asg("=", a, v)) = &mut body[k] {
                let mut found = vec![];
                walk(v, &mut |e| if dot(e) { found.push(e.clone()) });
                if matches!(**a, E::Id(_)) && pure(v) && found.len() == 1 && !dot(v) {
                    let d = found.pop().unwrap();
                    **v = put((**v).clone(), &d, &id(self.name));
                    body.insert(k, asg(id(self.name), d));
                    self.dots += 1;
                    k += 1;
                }
            }
            k += 1;
        }
        if !factors {
            return;
        }
        for k in 0..body.len() {
            let S::Expr(E::Asg("=", a, v)) = &body[k] else { continue };
            let E::Id(n) = &**a else { continue };
            // a dot product by itself is the scratch double's whatever reads it
            let whole = dot(v);
            let Some(reads) = self.single.get(n).copied().filter(|r| *r >= 2 || whole) else { continue };
            let n = n.clone();
            if !pure(v) || uses(v, &n) {
                continue;
            }
            // `v.x = n * a.x;` or `v.x += n * a.x;`: what the name is read for
            let scales = |s: &S| matches!(s, S::Expr(E::Asg(_, to, v)) if ["x", "y", "z"].iter().any(|c| part(to, c).is_some()
                && matches!(&**v, E::Bin("*", f, by) if **f == id(&n) && part(by, c).is_some() || **by == id(&n) && part(f, c).is_some())));
            let named = |s: &S, n: &str| {
                let mut any = 0;
                each_expr(std::slice::from_ref(s), &mut |e| any += matches!(e, E::Id(x) if x == n) as usize);
                any
            };
            let Some(last) = body.iter().rposition(|s| named(s, &n) > 0) else { continue };
            let inside = &body[k + 1..=last.max(k)];
            if !whole && inside.iter().filter(|s| scales(s)).count() != reads || inside.iter().any(|s| named(s, self.name) > 0 || matches!(s, S::Label(_) | S::Goto(_))) {
                continue;
            }
            let own = id(self.name);
            for s in &mut body[k..=last] {
                let mut one = vec![std::mem::replace(s, S::Break)];
                map_body(&mut one, &mut |e| subst(e, &n, &own));
                *s = one.pop().unwrap();
            }
            self.joined.insert(n);
        }
    }
}

fn put(e: E, what: &E, by: &E) -> E {
    if e == *what {
        return by.clone();
    }
    map_kids(e, &mut |k| put(k, what, by))
}

fn child(source: &[char], header: &[char], name: &str, factors: bool) -> Option<Text> {
    let mut d = load_up_to(source, header, name, 30000)?;
    let keep = addressed(&d.body);
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    each_expr(&d.body, &mut |e| match e {
        E::Asg(op, a, _) => if let E::Id(n) = &**a {
            counts.entry(n.clone()).or_default().0 += if *op == "=" { 1 } else { 9 };
        },
        E::Id(n) => counts.entry(n.clone()).or_default().1 += 1,
        _ => {}
    });
    let single = d.locals.iter().filter(|v| d.cx.unit.plain(&v.ty) == Ty::of("f64") && v.init.is_none() && !keep.contains(&v.name)).filter_map(|v| {
        let (sets, named) = counts.get(&v.name)?;
        (*sets == 1).then(|| (v.name.clone(), named - 1))
    }).collect();
    let taken: BTreeSet<String> = lex(source)?.into_iter().chain(lex(header)?).filter_map(|t| if let T::Id(n) = t.0 { Some(n) } else { None }).collect();
    let own = std::iter::once("dot".to_string()).chain((2..).map(|k| format!("dot{k}"))).find(|n| !taken.contains(n))?;
    let mut w = Webs { name: &own, single: &single, dots: 0, joined: BTreeSet::new() };
    let mut body = std::mem::take(&mut d.body);
    w.list(&mut body, factors);
    if w.dots == 0 && w.joined.len() < 2 || factors && w.joined.is_empty() {
        return None;
    }
    let joined = w.joined;
    d.locals.retain(|v| !joined.contains(&v.name));
    d.locals.push(Var { ty: Ty::of("f64"), name: own, init: None, storage: String::new() });
    d.body = body;
    Some(render(source, &d))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    [true, false].iter().filter_map(|f| child(source, header, &name, *f)).map(|t| (super::cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scratch_double_webs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(body: &str) -> Vec<String> {
        let source = format!("typedef int s32; typedef double f64;\ntypedef struct {{ f64 x; f64 y; f64 z; }} V;\nvoid use(V *);\nvoid f(V *n, V *u, f64 q) {{\n{body}\n}}\n");
        variants(&source.chars().collect::<Vec<_>>(), &['f'], &[]).into_iter().map(|(_, t)| t.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    const DOT: &str = "V v; s32 i; f64 s; f64 t;\ni = (s32) ((n->x * u->x + n->y * u->y + n->z * u->z + 1.0) * 16.0);\n";

    #[test]
    fn dot_products_and_factors_share_one_double() {
        let t = children(&format!("{DOT}s = q * 2.0; v.x = s * n->x; v.y = s * n->y; v.z = s * n->z; use(&v); t = q * 3.0; u->x += v.x; v.x = t * n->x; v.y = t * n->y; v.z = t * n->z; use(&v); u->x = i;"));
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[0].contains("dot = n->x * u->x + n->y * u->y + n->z * u->z; i = (s32) ((dot + 1.0) * 16.0); dot = q * 2.0; v.x = dot * n->x;"), "{}", t[0]);
        assert!(t[0].contains("dot = q * 3.0; u->x += v.x; v.x = dot * n->x;") && !t[0].contains("f64 s;"), "{}", t[0]);
        assert!(t[1].contains("i = (s32) ((dot + 1.0) * 16.0); s = q * 2.0;"), "{}", t[1]);
    }

    #[test]
    fn webs_that_overlap_stay_apart() {
        let t = children(&format!("{DOT}s = q * 2.0; t = q * 3.0; v.x = s * n->x; v.y = s * n->y; u->x = t * n->x; u->y = t * n->y; use(&v); u->z = i;"));
        assert!(t[0].contains("dot = q * 2.0; t = q * 3.0; v.x = dot * n->x; v.y = dot * n->y; u->x = t * n->x;"), "{}", t[0]);
    }

    #[test]
    fn a_factor_read_for_something_else_stays() {
        let t = children(&format!("{DOT}s = q * 2.0; v.x = s * n->x; v.y = s * n->y; use(&v); u->z = s; u->x = i;"));
        assert_eq!(t.len(), 1, "{t:?}");
        let t = children(&format!("{DOT}s = q * 2.0; v.x = 1.0; v.x += s * n->x; v.y -= s * n->y; use(&v); u->x = i;"));
        assert!(t[0].contains("dot = q * 2.0; v.x = 1.0; v.x += dot * n->x; v.y -= dot * n->y;"), "{}", t[0]);
        let t = children(&format!("{DOT}s = n->x * n->x + n->y * n->y + n->z * n->z; if (s < 1.0) u->y = q / s; u->x = i;"));
        assert!(t[0].contains("dot = n->x * n->x + n->y * n->y + n->z * n->z; if (dot < 1.0) u->y = q / dot;") || t[0].contains("if (dot < 1.0) { u->y = q / dot; }"), "{}", t[0]);
        // no dot product of two vectors
        assert!(children("s32 i; i = (s32) (n->x * u->x + n->y * u->z + n->z * u->z + 1.0); u->x = i;").is_empty());
    }
}
