//! goto_arm_tail_copied: an arm that jumps into the next `else if`'s arm, with the tail it jumps to written out in it.
//!
//! ```text
//! if (A) { S; goto L; }                     if (A) { S; TAIL' }
//! SETUP;                                    else {
//! if (B) { T; L: TAIL }              ->         SETUP;
//! else { E }                                    if (B) { T; TAIL } else { E }
//! REST                                      }
//!                                           REST
//! ```
//!
//! Two arms of a source that end alike are merged by the compiler's cross jumping, so the target has the tail once and
//! m2c writes a `goto` into the arm that kept it. Written once the tail is one block, and nothing the first arm holds in
//! a register reaches it; written twice each copy is allocated with its own arm and merged again afterwards. For that
//! the two copies must not share their temporaries, or they get other registers and no longer merge: a local the tail
//! sets before it reads it, and nothing reads afterwards, gets a name of its own in the copy. A local that only ever
//! holds zero is also offered as the literal, which the copy's registers may need in the same child.
//! Jumps at the end of nested arms count too, as long as no path of the arm runs out of it.
//!
//! Case: a 222-instruction N64 conversion of angles to a quaternion (KMC GCC 2.7.2 -O2): 10 -> 0, where the literal
//! alone is 652, the copy with shared temporaries 285 and the copy with its own 10.
use super::c_tree::{bodies, bodies_mut, each, each_expr, map_body, print, read, subst, Func, Var, E, S};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "goto_arm_tail_copied";
const LIMIT: usize = 9;
/// The most statements a copied tail may hold.
const TAIL: usize = 120;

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

fn count(body: &[S], label: &str) -> usize {
    let mut n = 0;
    each(body, &mut |s| n += usize::from(matches!(s, S::Goto(l) if l == label)));
    n
}

/// The labels an arm jumps to where it ends; none when a path runs out of its end.
fn ends(arm: &[S], out: &mut Vec<String>) -> bool {
    match arm.last() {
        Some(S::Goto(l)) => {
            out.push(l.clone());
            true
        }
        Some(S::If(_, a, b)) => ends(a, out) && ends(b, out),
        Some(S::Block(b)) => ends(b, out),
        Some(S::Return(_)) => true,
        _ => false,
    }
}

/// The arm with each jump at its end replaced by the statements it leads to.
fn joined(arm: &mut Vec<S>, label: &str, tail: &[S]) {
    match arm.last_mut() {
        Some(S::Goto(l)) if l == label => {
            arm.pop();
            arm.extend(tail.iter().cloned());
        }
        Some(S::If(_, a, b)) => {
            joined(a, label, tail);
            joined(b, label, tail);
        }
        Some(S::Block(b)) => joined(b, label, tail),
        _ => {}
    }
}

fn mentioned(body: &[S], name: &str) -> bool {
    let mut hit = false;
    each_expr(body, &mut |e| hit |= matches!(e, E::Id(n) if n == name));
    hit
}

/// The locals a tail sets before it reads them, on the way every path takes.
fn own(tail: &[S], locals: &BTreeSet<String>) -> Vec<String> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out = vec![];
    for s in tail {
        let set = match s {
            S::Expr(E::Asg("=", to, v)) => match &**to {
                E::Id(n) if locals.contains(n) && !seen.contains(n) && !mentioned(&[S::Expr((**v).clone())], n) => Some(n.clone()),
                _ => None,
            },
            _ => None,
        };
        each_expr(std::slice::from_ref(s), &mut |e| {
            if let E::Id(n) = e {
                seen.insert(n.clone());
            }
        });
        out.extend(set);
    }
    out
}

/// Every place the shape stands, as the path of its list and the index of the first `if`.
fn sites(body: &[S], path: &mut Vec<(usize, usize)>, out: &mut Vec<(Vec<(usize, usize)>, usize)>) {
    for (k, s) in body.iter().enumerate() {
        if matches!(s, S::If(..)) {
            out.push((path.clone(), k));
        }
        for (n, b) in bodies(s).into_iter().enumerate() {
            path.push((k, n));
            sites(b, path, out);
            path.pop();
        }
    }
}

fn list_at<'a>(body: &'a mut Vec<S>, path: &[(usize, usize)]) -> &'a mut Vec<S> {
    let mut at = body;
    for (k, n) in path {
        at = bodies_mut(&mut at[*k]).into_iter().nth(*n).unwrap();
    }
    at
}

struct Made {
    body: Vec<S>,
    fresh: Vec<Var>,
}

/// The rewrite at one `if`; `renamed`: the copy's temporaries get names of their own.
fn written(body: &[S], path: &[(usize, usize)], at: usize, vars: &[Var], renamed: bool, taken: &BTreeSet<String>) -> Option<Made> {
    let mut out = body.to_vec();
    let list = list_at(&mut out, path);
    let S::If(test, then, other) = list[at].clone() else { return None };
    // the arm that jumps, and the one that goes on
    let (mut labels, mut unused) = (vec![], vec![]);
    let first = ends(&then, &mut labels);
    let second = ends(&other, &mut unused);
    let (mut jumps, goes, turned) = match (first, second) {
        (true, false) => (then, other, false),
        (false, true) => {
            labels = unused;
            (other, then, true)
        }
        _ => return None,
    };
    labels.sort();
    labels.dedup();
    let [label] = &labels[..] else { return None };
    // the arm with the label, further on in the same list
    let (to, arm) = (at + 1..list.len()).find_map(|k| match &list[k] {
        S::If(_, a, b) => [a, b].into_iter().position(|x| x.iter().any(|s| matches!(s, S::Label(l) if l == label))).map(|n| (k, n)),
        _ => None,
    })?;
    if list[at + 1..to].iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default | S::Decl(_))) {
        return None;
    }
    let holds = bodies(&list[to]).into_iter().nth(arm)?.clone();
    let from = holds.iter().position(|s| matches!(s, S::Label(l) if l == label))?;
    let mut tail = holds[from + 1..].to_vec();
    let mut good = true;
    let mut size = 0;
    each(&tail, &mut |s| {
        good &= !matches!(s, S::Label(_) | S::Decl(_));
        size += 1;
    });
    if !good || size == 0 || size > TAIL || count(&jumps, label) != count(body, label) {
        return None;
    }
    let mut fresh = vec![];
    if renamed {
        let rest = &list[to + 1..];
        let looped = {
            let mut l = body;
            path.iter().any(|(k, n)| {
                let s = &l[*k];
                l = bodies(s).into_iter().nth(*n).unwrap();
                matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..))
            })
        };
        let names: BTreeSet<String> = vars.iter().map(|v| v.name.clone()).collect();
        // what stands below the lists around the site
        let mut below = rest.to_vec();
        let mut l = body;
        for (k, n) in path {
            below.extend(l[k + 1..].iter().cloned());
            l = bodies(&l[*k]).into_iter().nth(*n).unwrap();
        }
        for n in own(&tail, &names) {
            let mut outside = body.to_vec();
            if looped {
                let there = list_at(&mut outside, path);
                bodies_mut(&mut there[to]).into_iter().nth(arm)?.truncate(from);
            }
            if mentioned(&below, &n) || looped && mentioned(&outside, &n) {
                continue;
            }
            let mut new = format!("{n}_c");
            while taken.contains(&new) || fresh.iter().any(|v: &Var| v.name == new) {
                new.push('c');
            }
            let mut v = vars.iter().find(|v| v.name == n)?.clone();
            v.name = new.clone();
            v.init = None;
            fresh.push(v);
            map_body(&mut tail, &mut |e| subst(e, &n, &E::Id(new.clone())));
        }
        if fresh.is_empty() {
            return None;
        }
    }
    joined(&mut jumps, label, &tail);
    let mut last = list[to].clone();
    bodies_mut(&mut last).into_iter().nth(arm)?.retain(|s| !matches!(s, S::Label(l) if l == label));
    let mut going = goes;
    going.extend(list[at + 1..to].iter().cloned());
    going.push(last);
    let whole = if turned { S::If(test, going, jumps) } else { S::If(test, jumps, going) };
    list.splice(at..=to, [whole]);
    Some(Made { body: out, fresh })
}

fn zero(e: &E) -> bool {
    match e {
        E::Num(v, _) => *v == 0,
        E::Flt(t) => t.trim_end_matches(['f', 'F']).parse::<f64>() == Ok(0.0),
        E::Cast(_, a) => zero(a),
        _ => false,
    }
}

/// The body with every local that only ever holds zero as the literal; none when there is none.
fn literal_zero(body: &[S], vars: &[Var]) -> Option<Vec<S>> {
    let mut out = body.to_vec();
    let mut any = false;
    for v in vars.iter().filter(|v| v.ty.ptr == 0 && v.ty.dims.is_empty() && !v.ty.quals.contains("volatile") && v.storage != "static") {
        let mut sets: Vec<E> = v.init.iter().cloned().collect();
        let mut changed = false;
        each_expr(body, &mut |e| match e {
            E::Asg(op, a, b) if matches!(&**a, E::Id(n) if *n == v.name) => {
                sets.push((**b).clone());
                changed |= *op != "=";
            }
            E::Un("&" | "++" | "--", a) | E::Post(_, a) if matches!(&**a, E::Id(n) if *n == v.name) => changed = true,
            _ => {}
        });
        let [value] = &sets[..] else { continue };
        if changed || !zero(value) || matches!(value, E::Cast(..)) {
            continue;
        }
        fn without(b: &mut Vec<S>, name: &str) {
            b.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(n) if n == name)));
            for s in b.iter_mut() {
                if let S::Decl(vars) = s {
                    vars.retain(|v| v.name != name);
                }
                bodies_mut(s).into_iter().for_each(|b| without(b, name));
            }
            b.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
        }
        without(&mut out, &v.name);
        map_body(&mut out, &mut |e| subst(e, &v.name, value));
        any = true;
    }
    any.then_some(out)
}

fn printed(source: &[char], func: &Func, body: &[S], fresh: &[Var]) -> Text {
    let mut body = body.to_vec();
    if !fresh.is_empty() {
        let at = body.iter().take_while(|s| matches!(s, S::Decl(_))).count();
        body.insert(at, S::Decl(fresh.to_vec()));
    }
    let mut text = String::new();
    print(&body, 1, &mut text);
    let opening = (func.start..func.end).find(|&k| source[k] == '{').unwrap_or(func.start);
    let mut out = source[..=opening].to_vec();
    out.push('\n');
    out.extend(text.chars());
    out.push('}');
    out.extend_from_slice(&source[func.end..]);
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !source.windows(5).any(|w| w == ['g', 'o', 't', 'o', ' ']) {
        return vec![];
    }
    let name: String = name.iter().collect();
    let Some((_, func)) = read(source, header, &name) else { return vec![] };
    let mut vars: Vec<Var> = vec![];
    let mut raw = false;
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter().cloned()),
        S::Raw(_) => raw = true,
        _ => {}
    });
    let mut taken: BTreeSet<String> = vars.iter().chain(&func.params).map(|v| v.name.clone()).collect();
    each_expr(&func.body, &mut |e| {
        if let E::Id(n) = e {
            taken.insert(n.clone());
        }
    });
    // two locals of one name in different blocks: which one a tail means is not told apart here
    if raw || vars.iter().enumerate().any(|(k, v)| vars[..k].iter().any(|w| w.name == v.name)) {
        return vec![];
    }
    let scalars: Vec<Var> = vars.iter().filter(|v| v.ty.dims.is_empty() && v.storage != "static").cloned().collect();
    let mut found = vec![];
    sites(&func.body, &mut vec![], &mut found);
    let mut out: Vec<(Text, Text)> = vec![];
    for (path, at) in found {
        for renamed in [true, false] {
            let Some(made) = written(&func.body, &path, at, &scalars, renamed, &taken) else { continue };
            if let Some(plain) = literal_zero(&made.body, &vars) {
                out.push((cs(FAMILY), printed(source, &func, &plain, &made.fresh)));
            }
            out.push((cs(FAMILY), printed(source, &func, &made.body, &made.fresh)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "goto_arm_tail_copied.variants" {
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

    const ARMS: &str = "void f(s32 a, s32 b, s32 *p) {\n    s32 zero = 0;\n    s32 t;\n    s32 u;\n\n    if (a > 4) {\n        a = -a;\n        goto block_3;\n    }\n    u = b + 1;\n    if (u > 2) {\n        a = b;\nblock_3:\n        t = g(a);\n        p[0] = t + zero;\n    } else {\n        p[1] = 2;\n    }\n    h(p);\n}\n";

    #[test]
    fn the_tail_is_written_in_both_arms_with_its_own_temporary() {
        let out = all(ARMS);
        assert!(out[0].contains("    if (a > 4) {\n        a = -a;\n        t_c = g(a);\n        p[0] = t_c + 0;\n    } else {\n        u = b + 1;\n        if (u > 2) {\n            a = b;\n            t = g(a);\n            p[0] = t + 0;\n        } else {\n            p[1] = 2;\n        }\n    }\n    h(p);"), "{}", out[0]);
        assert!(out[0].contains("    s32 t_c;\n") && !out[0].contains("zero"));
        assert!(out[1].contains("p[0] = t_c + zero;"));
        assert!(out[3].contains("        p[0] = t + zero;\n    } else {"));
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn a_temporary_read_afterwards_keeps_its_name() {
        let out = all(&ARMS.replace("h(p);", "h(t);"));
        assert!(!out.is_empty() && out.iter().all(|t| !t.contains("t_c")), "{out:#?}");
    }

    #[test]
    fn an_arm_with_a_way_out_or_a_label_used_twice_is_left() {
        assert!(all(&ARMS.replace("        goto block_3;", "        if (b) {\n            goto block_3;\n        }")).is_empty());
        assert!(all(&ARMS.replace("    h(p);", "    if (b) {\n        goto block_3;\n    }")).is_empty());
    }
}
