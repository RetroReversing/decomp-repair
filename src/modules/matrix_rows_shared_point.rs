//! matrix_rows_shared_point: points taken through a matrix, each read once into one x, y, z that all of them share.
//!
//! ```text
//! t = a->x;                                                  x = a->x;
//! y0 = t * m[1][0] + a->y * m[1][1] + a->z * m[1][2];        y = a->y;
//! y0 *= k;                                                   z = a->z;
//! x1 = b->x * m[0][0] + b->y * m[0][1] + b->z * m[0][2];     x0 = x * m[0][0] + y * m[0][1] + z * m[0][2];
//! x0 = a->x * m[0][0] + a->y * m[0][1] + a->z * m[0][2];  -> y0 = x * m[1][0] + y * m[1][1] + z * m[1][2];
//! y1 = (b->x * m[1][0] + ..) * k;                            y0 *= k;
//! do { dx = x1 - x0; } while (0);                            x = b->x;
//! dy = y1 - y0;                                              ..
//! dx = dx * n * w;                                           x = x1 - x0;
//!                                                            y = y1 - y0;
//!                                                            x *= n; x *= w;
//! ```
//!
//! A draft reads every component where a row uses it and has the rows in the order the scheduler left them. When the
//! target keeps a component in one register through all the rows, and that register then holds the next point's, and the
//! difference of the two, the source had one set of locals. Read in place, each load is a value of its own that cse keeps
//! only while nothing in between could change memory. The rows go back together by point, in the matrix's order. The first
//! child is that; the second gives the differences the same locals, the third steps their products too.
//!
//! No JSON rule: the rows come in any order and number, and have to be collected by point and sorted by row.
use super::c_tree::*;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "matrix_rows_shared_point";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// `v = P.x * a + P.y * b + P.z * c + rest;`, times `scale` when it has one.
struct Row {
    to: String,
    point: E,
    by: [E; 3],
    rest: Vec<E>,
    scale: Option<E>,
}

fn plain(e: &E) -> bool {
    let mut good = true;
    walk(e, &mut |x| good &= !matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _) | E::Comma(..) | E::Init(_) | E::Tern(..)));
    good
}

fn terms(e: &E, out: &mut Vec<E>) {
    match e {
        E::Bin("+", a, b) => {
            terms(a, out);
            terms(b, out);
        }
        e => out.push(e.clone()),
    }
}

/// The point a value is a component of, and which.
fn component(e: &E) -> Option<(E, usize)> {
    let E::Mem(p, m, arrow) = e else { return None };
    let k = ["x", "y", "z"].iter().position(|n| n == m)?;
    // `p->x` and `p.x` are both the point `p`: written back the same way
    Some((E::Mem(p.clone(), String::new(), *arrow), k))
}

fn row(to: &str, e: &E) -> Option<Row> {
    if !plain(e) {
        return None;
    }
    let mut all = vec![];
    terms(e, &mut all);
    if all.len() < 3 {
        // the whole sum scaled
        if let E::Bin("*", a, k) = e {
            let mut r = row(to, a)?;
            if r.scale.is_none() {
                r.scale = Some((**k).clone());
                return Some(r);
            }
        }
        return None;
    }
    let (mut point, mut by, mut rest) = (None, [None, None, None], vec![]);
    for t in all {
        let found = match &t {
            E::Bin("*", a, b) => component(a).map(|c| (c, (**b).clone())).or_else(|| component(b).map(|c| (c, (**a).clone()))),
            _ => None,
        };
        match found {
            Some(((p, k), f)) if by[k].is_none() && point.as_ref().map_or(true, |q| *q == p) => {
                point = Some(p);
                by[k] = Some(f);
            }
            _ => rest.push(t),
        }
    }
    let [Some(a), Some(b), Some(c)] = by else { return None };
    Some(Row { to: to.to_string(), point: point?, by: [a, b, c], rest, scale: None })
}

fn count(b: &[S], n: &str) -> usize {
    let mut c = 0;
    each_expr(b, &mut |e| c += matches!(e, E::Id(m) if m == n) as usize);
    c
}

/// One-pass fences opened.
fn opened(b: Vec<S>) -> Vec<S> {
    let mut out = vec![];
    for s in b {
        match s {
            S::Do(inner, E::Num(0, _)) if inner.iter().all(|s| matches!(s, S::Expr(_))) => out.extend(inner),
            s => out.push(s),
        }
    }
    out
}

/// The rows from `b[at]` on, and where they end.
fn rows(b: &[S], at: usize, all: &[S], floats: &BTreeSet<String>) -> Option<(Vec<Row>, usize)> {
    let mut found: Vec<Row> = vec![];
    let mut held: Vec<(String, E, usize)> = vec![];
    let mut end = at;
    for (k, s) in b.iter().enumerate().skip(at) {
        let S::Expr(E::Asg(op, to, v)) = s else { break };
        let E::Id(n) = &**to else { break };
        if !floats.contains(n) || found.iter().any(|r| r.to != *n && uses(v, &r.to)) || found.iter().any(|r| r.to == *n && uses(v, n)) && *op != "=" {
            break;
        }
        // a step of a row's result is its scale
        if let Some(r) = found.iter_mut().find(|r| r.to == *n) {
            let by = match (*op, &**v) {
                ("*=", k) => Some(k.clone()),
                ("=", E::Bin("*", a, k)) if **a == id(n) && !uses(k, n) => Some((**k).clone()),
                _ => None,
            };
            let Some(by) = by.filter(|k| r.scale.is_none() && plain(k)) else { break };
            r.scale = Some(by);
            end = k + 1;
            continue;
        }
        if *op != "=" {
            break;
        }
        // a component held in a local for the rows alone
        if component(v).is_some() && held.iter().all(|h| h.0 != *n) {
            held.push((n.clone(), (**v).clone(), 0));
            continue;
        }
        let mut value = (**v).clone();
        for h in held.iter_mut() {
            h.2 += count(std::slice::from_ref(s), &h.0);
            value = subst(value, &h.0, &h.1);
        }
        let Some(r) = row(n, &value) else { break };
        found.push(r);
        end = k + 1;
    }
    // a held component read anywhere else has to stay
    let gone = held.iter().all(|(n, _, reads)| *reads > 0 && count(all, n) == reads + 1);
    let clash = found.iter().any(|r| found.iter().any(|q| uses(&r.point, &q.to) || r.by.iter().chain(&r.rest).chain(&r.scale).any(|e| uses(e, &q.to))));
    (found.len() > 1 && gone && !clash).then_some((found, end))
}

struct Found {
    /// The three locals, in x, y, z.
    names: [String; 3],
    /// Locals whose value the shared ones take over.
    gone: Vec<(String, usize)>,
    done: bool,
}

fn written(found: &[Row], names: &[String; 3]) -> Vec<S> {
    let mut points: Vec<&E> = vec![];
    for r in found {
        if !points.contains(&&r.point) {
            points.push(&r.point);
        }
    }
    let mut out = vec![];
    for p in points {
        let E::Mem(base, _, arrow) = p else { continue };
        for (n, m) in names.iter().zip(["x", "y", "z"]) {
            out.push(asg(id(n), E::Mem(base.clone(), m.to_string(), *arrow)));
        }
        let mut mine: Vec<&Row> = found.iter().filter(|r| r.point == *p).collect();
        mine.sort_by_key(|r| show(&r.by[0]));
        for r in &mine {
            let mut sum = bin("*", id(&names[0]), r.by[0].clone());
            for k in 1..3 {
                sum = bin("+", sum, bin("*", id(&names[k]), r.by[k].clone()));
            }
            for e in &r.rest {
                sum = bin("+", sum, e.clone());
            }
            out.push(asg(id(&r.to), sum));
        }
        for r in mine {
            if let Some(k) = &r.scale {
                out.push(S::Expr(E::Asg("*=", Box::new(id(&r.to)), Box::new(k.clone()))));
            }
        }
    }
    out
}

/// Rewrites the first run of rows found.
fn list(b: &mut Vec<S>, all: &[S], floats: &BTreeSet<String>, f: &mut Found) {
    let open = opened(b.clone());
    for at in 0..open.len() {
        let Some((found, end)) = rows(&open, at, all, floats) else { continue };
        let mut order: Vec<(String, String)> = found.iter().map(|r| (show(&r.by[0]), r.to.clone())).collect();
        order.sort();
        let mut keys: Vec<&String> = order.iter().map(|o| &o.0).collect();
        keys.dedup();
        let which = |e: &E| match e {
            E::Id(n) => order.iter().find(|o| o.1 == *n).and_then(|o| keys.iter().position(|k| **k == o.0)),
            _ => None,
        };
        // the difference of two points, a component each
        for s in open[end..].iter().take(3) {
            let S::Expr(E::Asg("=", d, v)) = s else { break };
            let (E::Id(d), E::Bin("-", p, q)) = (&**d, &**v) else { break };
            let (Some(p), Some(q)) = (which(p), which(q)) else { break };
            let before = count(&open[..end], d);
            if p != q || p > 2 || !floats.contains(d) || before > 0 || f.gone.iter().any(|g| g.1 == p) {
                break;
            }
            f.gone.push((d.clone(), p));
        }
        let mut new = open[..at].to_vec();
        new.extend(written(&found, &f.names));
        new.extend_from_slice(&open[end..]);
        *b = new;
        f.done = true;
        return;
    }
    for s in b.iter_mut() {
        for x in bodies_mut(s) {
            if !f.done {
                list(x, all, floats, f);
            }
        }
    }
}

/// `x = x * a * b;` as `x *= a; x *= b;`.
fn stepped(b: &mut Vec<S>, names: &[String]) {
    let mut out = vec![];
    for mut s in std::mem::take(b) {
        bodies_mut(&mut s).into_iter().for_each(|x| stepped(x, names));
        if let S::Expr(E::Asg("=", to, v)) = &s {
            if matches!(&**to, E::Id(n) if names.contains(n)) {
                let (mut factors, mut at) = (vec![], &**v);
                while let E::Bin("*", a, k) = at {
                    factors.push((**k).clone());
                    at = a;
                }
                if *at == **to && !factors.is_empty() && factors.iter().all(|k| plain(k) && !names.iter().any(|n| uses(k, n))) {
                    out.extend(factors.into_iter().rev().map(|k| S::Expr(E::Asg("*=", to.clone(), Box::new(k)))));
                    continue;
                }
            }
        }
        out.push(s);
    }
    *b = out;
}

fn undeclared(b: &mut Vec<S>, names: &[String]) {
    for s in b.iter_mut() {
        if let S::Decl(v) = s {
            v.retain(|v| !names.contains(&v.name));
        }
        bodies_mut(s).into_iter().for_each(|x| undeclared(x, names));
    }
    b.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut vars: Vec<Var> = vec![];
    let mut raw = false;
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter().cloned()),
        S::Raw(_) => raw = true,
        _ => {}
    });
    let mut addressed = BTreeSet::new();
    each_expr(&func.body, &mut |e| if let E::Un("&", a) = e { if let E::Id(n) = &**a { addressed.insert(n.clone()); } });
    let floats: BTreeSet<String> = vars.iter().filter(|v| {
        v.ty.ptr == 0 && v.ty.dims.is_empty() && v.init.is_none() && v.storage != "static" && !v.ty.quals.contains("volatile") && unit.plain(&v.ty).is_float()
            && !addressed.contains(&v.name) && vars.iter().filter(|w| w.name == v.name).count() == 1
    }).map(|v| v.name.clone()).collect();
    if raw || floats.is_empty() {
        return vec![];
    }
    let taken: BTreeSet<String> = lex(source).unwrap_or_default().into_iter().filter_map(|t| if let T::Id(n) = t.0 { Some(n) } else { None }).collect();
    let names = ["x", "y", "z"].map(|n| {
        let mut made = format!("p{n}");
        while taken.contains(&made) || unit.globals.contains_key(&made) {
            made.push('_');
        }
        made
    });
    let mut f = Found { names: names.clone(), gone: vec![], done: false };
    let mut body = func.body.clone();
    list(&mut body, &func.body, &floats, &mut f);
    if !f.done {
        return vec![];
    }
    let like = vars.iter().find(|v| floats.contains(&v.name)).unwrap().ty.clone();
    let give = |mut body: Vec<S>| {
        // a held component's local is no longer named
        let unread: Vec<String> = floats.iter().filter(|n| count(&func.body, n) > 0 && count(&body, n) == 0).cloned().collect();
        undeclared(&mut body, &unread);
        let head = body.iter().position(|s| !matches!(s, S::Decl(_))).unwrap_or(body.len());
        body.insert(head, S::Decl(names.iter().map(|n| Var { ty: like.clone(), name: n.clone(), init: None, storage: String::new() }).collect()));
        rewritten(source, &unit, &func, &body)
    };
    let mut out: Vec<Text> = vec![give(body.clone())];
    if !f.gone.is_empty() {
        for (d, k) in &f.gone {
            map_body(&mut body, &mut |e| subst(e, d, &id(&names[*k])));
        }
        out.push(give(body.clone()));
        stepped(&mut body, &names);
        out.push(give(body));
        out.dedup();
    }
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "matrix_rows_shared_point.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: &str) -> Vec<String> {
        let source = format!("typedef struct {{ f32 x, y, z; }} V;\nextern f32 M[3][3];\nvoid f(V *a, V *b, f32 k, f32 n) {{\n    f32 t;\n    f32 x0;\n    f32 y0;\n    f32 x1;\n    f32 y1;\n    f32 dx;\n    f32 dy;\n\n{body}}}\n");
        variants(&cs(&source), &cs("f"), &[]).into_iter().map(|c| c.1.into_iter().collect()).collect()
    }

    const ROWS: &str = "    t = a->x;\n    y0 = t * M[1][0] + a->y * M[1][1] + a->z * M[1][2];\n    y0 *= k;\n    x1 = b->x * M[0][0] + b->y * M[0][1] + b->z * M[0][2];\n    x0 = a->x * M[0][0] + a->y * M[0][1] + a->z * M[0][2] + 1.0f;\n    y1 = (b->x * M[1][0] + b->y * M[1][1] + b->z * M[1][2]) * k;\n";

    #[test]
    fn rows_come_together_by_point_and_the_differences_share_the_locals() {
        let out = run(&format!("{ROWS}    do {{\n        dx = x1 - x0;\n    }} while (0);\n    dy = y1 - y0;\n    dx = dx * n * k;\n    g(dx, dy);\n"));
        let a = "    px = a->x;\n    py = a->y;\n    pz = a->z;\n    x0 = px * M[0][0] + py * M[0][1] + pz * M[0][2] + 1.0f;\n    y0 = px * M[1][0] + py * M[1][1] + pz * M[1][2];\n    y0 *= k;\n    px = b->x;\n";
        assert_eq!(out.len(), 3, "{}", out.join("\n---\n"));
        assert!(out[0].contains(a) && out[0].contains("    y1 *= k;\n    dx = x1 - x0;\n    dy = y1 - y0;\n") && !out[0].contains("f32 t;"), "{}", out[0]);
        assert!(out[1].contains("    px = x1 - x0;\n    py = y1 - y0;\n    px = px * n * k;\n    g(px, py);\n") && !out[1].contains("dx"), "{}", out[1]);
        assert!(out[2].contains("    px *= n;\n    px *= k;\n    g(px, py);\n"), "{}", out[2]);
    }

    #[test]
    fn a_component_read_later_or_a_row_that_reads_a_result_stays() {
        // the rows without it may still come together
        assert!(run(&format!("{ROWS}    g(t);\n")).iter().all(|c| c.contains("    t = a->x;\n    y0 = t * M[1][0]") && c.contains("    g(t);\n")));
        assert!(run("    x0 = a->x * M[0][0] + a->y * M[0][1] + a->z * M[0][2];\n    y0 = a->x * x0 + a->y * M[1][1] + a->z * M[1][2];\n").is_empty());
        assert!(run("    x0 = a->x * M[0][0] + a->y * M[0][1] + a->z * M[0][2];\n    g(x0);\n").is_empty());
    }
}
