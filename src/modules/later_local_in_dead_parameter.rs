//! later_local_in_dead_parameter: a local first used after a parameter's last use is that parameter.
//!
//! ```text
//! head(p, q->next);                      head(p, q->next);
//! if (q->count == 32) {            ->    if (q->count == 32) {
//!     tail = q->list;                        p = q->list;
//!     while (tail->next) tail = ..;          while (p->next) p = ..;
//! ```
//!
//! GCC keeps the walk in the register the parameter arrived in; a local of its own gets another. Both have one type, the
//! parameter is named nowhere at or after the local's first mention (in the order written, with no loop around both and no
//! jump back past one), neither has its address taken, and the local is written before it is read. So no value the function
//! still needs is lost.
//!
//! Why no rule: a rule's site cannot ask where else in the function two names stand.
use super::c_tree::{bodies, each_expr, kids, map_body, own, subst, E, S};
use super::draft_tree::{load_plain, render};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "later_local_in_dead_parameter";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 193,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// Where each statement naming something stands, and the loops around it.
#[derive(Default)]
struct Order {
    at: usize,
    loops: Vec<usize>,
    /// Statement number, its loops, whether its first mention writes the name before reading it.
    local: Vec<(usize, Vec<usize>, bool)>,
    parameter: Vec<(usize, Vec<usize>)>,
    labels: Vec<(String, usize)>,
    jumps: Vec<(String, usize)>,
}

fn names(e: &E, n: &str) -> bool {
    matches!(e, E::Id(x) if x == n) || kids(e).into_iter().any(|k| names(k, n))
}

impl Order {
    fn walk(&mut self, body: &[S], p: &str, v: &str) {
        for s in body {
            self.at += 1;
            let here = self.at;
            let looped = matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..));
            if looped {
                self.loops.push(here);
            }
            match s {
                S::Label(l) => self.labels.push((l.clone(), here)),
                S::Goto(l) => self.jumps.push((l.clone(), here)),
                _ => {}
            }
            let writes = matches!(s, S::Expr(E::Asg("=", a, value)) if matches!(&**a, E::Id(x) if x == v) && !names(value, v));
            if own(s).into_iter().any(|e| names(e, v)) {
                self.local.push((here, self.loops.clone(), writes));
            }
            if own(s).into_iter().any(|e| names(e, p)) {
                self.parameter.push((here, self.loops.clone()));
            }
            for b in bodies(s) {
                self.walk(b, p, v);
            }
            if looped {
                self.loops.pop();
            }
        }
    }

    fn apart(&self) -> bool {
        let (Some(first), Some(last)) = (self.local.first(), self.parameter.iter().map(|x| x.0).max()) else { return false };
        // the write that opens the local's life may still read the parameter
        if !first.2 || last > first.0 {
            return false;
        }
        if self.parameter.iter().any(|x| x.1.iter().any(|l| self.local.iter().any(|y| y.1.contains(l)))) {
            return false;
        }
        // a jump back to before the parameter's last use would read it again
        self.jumps.iter().all(|(l, from)| self.labels.iter().all(|(m, to)| l != m || to > from || *to > last))
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let n: String = name.iter().collect();
    let Some(mut d) = load_plain(source, header, &n) else { return vec![] };
    let mut taken = vec![];
    each_expr(&d.body, &mut |e| {
        if let E::Un("&", x) = e {
            if let E::Id(n) = &**x {
                taken.push(n.clone());
            }
        }
    });
    let params = d.func.params.clone();
    let locals = d.locals.clone();
    let mut out: Vec<(Text, Text)> = vec![];
    for p in &params {
        for v in &locals {
            if out.len() >= LIMIT || v.ty != p.ty || v.init.is_some() || !v.storage.is_empty() || !v.ty.dims.is_empty() {
                continue;
            }
            if v.ty.ptr == 0 && d.cx.unit.size(&v.ty) != Some(4) || v.ty.is_float() || taken.contains(&v.name) || taken.contains(&p.name) {
                continue;
            }
            let mut order = Order::default();
            order.walk(&d.body, &p.name, &v.name);
            if !order.apart() {
                continue;
            }
            let (body, kept) = (d.body.clone(), d.locals.clone());
            let to = E::Id(p.name.clone());
            map_body(&mut d.body, &mut |e| subst(e, &v.name, &to));
            d.locals.retain(|x| x.name != v.name);
            out.push((cs(FAMILY), render(source, &d)));
            d.body = body;
            d.locals = kept;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "later_local_in_dead_parameter.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void step(s32 *p, s32 *q) {\n    s32 *tail;\n\n    *p = *q;\n    if (*q == 32) {\n        tail = (s32 *) q[1];\n        while (*tail != 0) {\n            tail = (s32 *) *tail;\n        }\n        *tail = 0;\n    }\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("step"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn a_dead_parameter_takes_the_local() {
        let out = all(DRAFT);
        assert!(out.iter().any(|o| o.contains("p = (s32 *) q[1];") && !o.contains("tail")), "{out:?}");
    }

    #[test]
    fn a_parameter_read_later_or_in_the_loop_stays() {
        let later = DRAFT.replace("        *tail = 0;\n", "        *tail = *p;\n");
        assert!(!all(&later).iter().any(|o| o.contains("p = (s32 *)")));
        let looped = DRAFT.replace("tail = (s32 *) *tail;", "*p = 1;\n            tail = (s32 *) *tail;");
        assert!(!all(&looped).iter().any(|o| o.contains("p = (s32 *)")));
    }
}
