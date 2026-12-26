//! Rust-only repair: the results of one call made in several cases of a `switch`, held in one local.
//!
//! ```text
//! switch (mode) {                          switch (mode) {
//! case 3:                                  case 3:
//!     var_s0 = elapsed(slot);                  var_s0 = elapsed(slot);
//!     ..                                       ..
//! case 4:                          ->      case 4:
//!     temp_v0 = elapsed(slot);                 var_s0 = elapsed(slot);
//!     t = (f64) temp_v0;                       t = (f64) var_s0;
//! ```
//!
//! m2c gives each call's result a local of its own. The source has one, `elapsed = getElapsed(slot);` in each case, and
//! a local that waits over a call in one case is in its saved register in all of them: the target has `move $s0, $v0`
//! in the short case too. Only locals that live in one case each and are set there first, so nothing reads the other's
//! value. Case: a mode update of an N64 racing game, KMC GCC 2.7.2 -O2 -g, 110 -> 0. The families that merge disjoint
//! locals (disjoint_scalar_merge, disjoint_local_merge) read no function with a `switch`.
//!
//! A JSON rule cannot say it: that a local is mentioned in one case only, set before it is read there, is a question
//! about the whole function, and every mention is renamed.
use super::c_tree::*;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "case_call_result_one_local",
    families: &["case_call_result_one_local"],
    needs: &["source", "name", "header"],
    order: 176,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "case_call_result_one_local";
const LIMIT: usize = 6;

fn mentions(body: &[S], name: &str) -> usize {
    let mut n = 0;
    each_expr(body, &mut |e| walk(e, &mut |x| n += matches!(x, E::Id(i) if i == name) as usize));
    n
}

/// The arms of a `switch`, label to label.
fn arms(body: &[S]) -> Vec<&[S]> {
    let starts: Vec<usize> = (0..body.len()).filter(|&k| matches!(body[k], S::Case(_) | S::Default)).collect();
    starts.iter().enumerate().map(|(n, &k)| &body[k..starts.get(n + 1).copied().unwrap_or(body.len())]).collect()
}

/// `N = f(..);` in the arm's own statements, before anything there mentions N.
fn first_set(arm: &[S], name: &str) -> Option<String> {
    let at = arm.iter().position(|s| mentions(std::slice::from_ref(s), name) > 0)?;
    match &arm[at] {
        S::Expr(E::Asg("=", to, v)) if matches!(&**to, E::Id(i) if i == name) && matches!(**v, E::Call(..)) && !uses(v, name) => Some(show(v)),
        _ => None,
    }
}

/// For each switch, the locals one call gives in different arms.
fn groups(body: &[S], locals: &[Var], whole: &[S], out: &mut Vec<Vec<String>>) {
    for s in body {
        if let S::Switch(_, inner) = s {
            let mut found: Vec<(String, String, usize, String)> = vec![];
            for (k, arm) in arms(inner).into_iter().enumerate() {
                let mut entered = false;
                each(arm, &mut |s| entered |= matches!(s, S::Label(_)));
                if entered {
                    continue;
                }
                for v in locals {
                    if mentions(arm, &v.name) == mentions(whole, &v.name) {
                        if let Some(call) = first_set(arm, &v.name) {
                            found.push((call, v.ty.declare(""), k, v.name.clone()));
                        }
                    }
                }
            }
            while let Some((call, ty, k, name)) = found.first().cloned() {
                let mut group = vec![name];
                let mut arms = BTreeSet::from([k]);
                for (c, t, k, n) in &found[1..] {
                    if *c == call && *t == ty && arms.insert(*k) {
                        group.push(n.clone());
                    }
                }
                found.retain(|f| f.0 != call || f.1 != ty);
                if group.len() > 1 {
                    out.push(group);
                }
            }
        }
        for b in bodies(s) {
            groups(b, locals, whole, out);
        }
    }
}

fn merged(body: &[S], group: &[String]) -> Vec<S> {
    let mut body = body.to_vec();
    for gone in &group[1..] {
        for s in body.iter_mut() {
            if let S::Decl(vars) = s {
                vars.retain(|v| v.name != *gone);
            }
        }
        map_body(&mut body, &mut |e| subst(e, gone, &id(&group[0])));
    }
    body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    body
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(&'static str, Text)> {
    let name: String = name.iter().collect();
    let Some(part) = super::integer_repair_support::view(source, &cs(&name)) else { return vec![] };
    if !part.clean[part.opening..part.end].iter().collect::<String>().contains("switch") {
        return vec![];
    }
    let Some((_, func)) = read(source, header, &name) else { return vec![] };
    let mut locals: Vec<Var> = vec![];
    let mut inner = BTreeSet::new();
    for s in &func.body {
        if let S::Decl(vars) = s {
            locals.extend(vars.iter().filter(|v| v.init.is_none() && v.storage.is_empty()).cloned());
        }
        for b in bodies(s) {
            each(b, &mut |s| {
                if let S::Decl(vars) = s {
                    inner.extend(vars.iter().map(|v| v.name.clone()));
                }
            });
        }
    }
    let mut pointed = BTreeSet::new();
    each_expr(&func.body, &mut |e| {
        walk(e, &mut |x| {
            if let E::Un("&", v) = x {
                if let E::Id(n) = &**v {
                    pointed.insert(n.clone());
                }
            }
        })
    });
    locals.retain(|v| !inner.contains(&v.name) && !pointed.contains(&v.name));
    let mut found = vec![];
    groups(&func.body, &locals, &func.body, &mut found);
    let mut tries: Vec<Vec<String>> = found.clone();
    for g in found.iter().filter(|g| g.len() > 2) {
        for a in 0..g.len() {
            for b in a + 1..g.len() {
                tries.push(vec![g[a].clone(), g[b].clone()]);
            }
        }
    }
    tries.truncate(LIMIT);
    tries
        .iter()
        .map(|g| {
            let mut t: String = source[..part.opening].iter().collect();
            t.push_str("{\n");
            print(&merged(&func.body, g), 1, &mut t);
            t.push('}');
            t.extend(&source[func.end..]);
            (FAMILY, cs(&t))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_call_result_one_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    const TWO: &str = "s32 left(s32);\nvoid g(s32);\nvoid f(s32 mode) {\n    s32 a;\n    s32 b;\n\n    switch (mode) {\n    case 1:\n        a = left(0);\n        g(1);\n        g(a);\n        break;\n    case 2:\n        b = left(0);\n        g(b);\n        break;\n    }\n}\n";

    #[test]
    fn two_cases_hold_the_call_in_one_local() {
        let out = run(TWO);
        assert_eq!(out.len(), 1);
        assert!(!out[0].contains("s32 b;") && out[0].contains("    case 2:\n        a = left(0);\n        g(a);\n"), "{}", out[0]);
    }

    #[test]
    fn a_local_that_lives_elsewhere_or_differs_is_left_alone() {
        // read behind the switch, another call, another type, read before it is set, its address taken
        assert!(run(&TWO.replace("    }\n}\n", "    }\n    g(b);\n}\n")).is_empty());
        assert!(run(&TWO.replace("b = left(0)", "b = left(1)")).is_empty());
        assert!(run(&TWO.replace("s32 b;", "s16 b;")).is_empty());
        assert!(run(&TWO.replace("        b = left(0);", "        g(b);\n        b = left(0);")).is_empty());
        assert!(run(&TWO.replace("        g(b);", "        g((s32) &b);")).is_empty());
    }
}
