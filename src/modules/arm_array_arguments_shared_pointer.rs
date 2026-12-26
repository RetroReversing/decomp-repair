//! arm_array_arguments_shared_pointer: two arrays that the arms of an if pass at the same place, through one pointer
//! local that both arms set.
//!
//! ```text
//! if (c) { f(&d, &in, M); } else { fill(&local); g(&d, &in, local.rot); }
//!   ->
//! f32 (*matrix)[3];
//! if (c) { matrix = M; f(&d, &in, matrix); } else { fill(&local); matrix = local.rot; g(&d, &in, matrix); }
//! ```
//!
//! For transforms the compiler puts inline. Given the array itself, the scheduler knows what a load reads, a symbol or
//! the frame, sees that it misses the results being stored and moves all of them up. A pointer set in both arms has no
//! one base, so each row is computed and stored before the next is loaded, as the target does. The assignment stands
//! right before its call: a call above it fills the array. Case: SN GCC 2.8.1 -O2, a 3x3 transform in both arms:
//! 7375 -> 0; set before the call that fills the matrix, 320.
use super::c_tree::{asg, bodies_mut, each, id, read, rewritten, Ty, E, S};
use super::loop_types::Cx;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "arm_array_arguments_shared_pointer";
const LIMIT: usize = 6;
const LOCAL: &str = "shared_matrix";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 132,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The array type an argument has before it decays, when it is a place by name.
fn array(e: &E, cx: &Cx) -> Option<Ty> {
    let named = match e {
        E::Id(_) => true,
        E::Mem(..) | E::Index(..) => true,
        _ => false,
    };
    let t = cx.ty(e)?;
    (named && !t.dims.is_empty() && t.func.is_none()).then_some(t)
}

/// `T (*name)[n];` for a pointer to an element of `t`.
fn pointer(t: &Ty, name: &str) -> String {
    let rest: String = t.dims[1..].iter().map(|d| format!("[{d}]")).collect();
    let element = Ty { dims: vec![], ..t.clone() };
    if rest.is_empty() {
        format!("{};", Ty { ptr: element.ptr + 1, ..element }.declare(name))
    } else {
        format!("{}{rest};", element.declare(&format!("(*{name})")))
    }
}

/// The call statements of an arm, those in its own list only.
fn calls(list: &[S]) -> Vec<(usize, Vec<E>)> {
    let call = |e: &E| match e {
        E::Call(_, args) => Some(args.clone()),
        E::Asg("=", _, b) => if let E::Call(_, args) = &**b { Some(args.clone()) } else { None },
        _ => None,
    };
    list.iter().enumerate().filter_map(|(k, s)| if let S::Expr(e) = s { Some((k, call(e)?)) } else { None }).collect()
}

fn put(s: &mut S, at: usize, by: &E) {
    if let S::Expr(e) = s {
        let call = match e {
            E::Asg(_, _, b) => &mut **b,
            e => e,
        };
        if let E::Call(_, args) = call {
            args[at] = by.clone();
        }
    }
}

struct Site {
    /// Which `if` of the function, counted as the walk below meets them.
    which: usize,
    then: usize,
    other: usize,
    argument: usize,
    ty: Ty,
}

fn sites(body: &[S], cx: &Cx) -> Vec<Site> {
    let mut out = vec![];
    let mut which = 0;
    each(body, &mut |s| {
        let S::If(_, then, other) = s else { return };
        which += 1;
        for (a, first) in calls(then) {
            for (b, second) in calls(other) {
                if first.len() != second.len() {
                    continue;
                }
                for k in 0..first.len() {
                    let (Some(t), Some(u)) = (array(&first[k], cx), array(&second[k], cx)) else { continue };
                    let bare = |t: &Ty| (t.base.clone(), t.ptr, t.dims[1..].to_vec());
                    if first[k] != second[k] && bare(&t) == bare(&u) {
                        out.push(Site { which, then: a, other: b, argument: k, ty: t });
                    }
                }
            }
        }
    });
    out
}

/// The `which`th if, in the order `each` meets them.
fn nth<'a>(list: &'a mut [S], left: &mut usize) -> Option<&'a mut S> {
    for s in list.iter_mut() {
        if matches!(s, S::If(..)) {
            *left -= 1;
            if *left == 0 {
                return Some(s);
            }
        }
        for b in bodies_mut(s) {
            if let Some(found) = nth(b, left) {
                return Some(found);
            }
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut vars: BTreeMap<String, Ty> = func.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    let mut raw = false;
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter().map(|v| (v.name.clone(), v.ty.clone()))),
        S::Raw(_) => raw = true,
        _ => {}
    });
    if raw || vars.contains_key(LOCAL) || unit.globals.contains_key(LOCAL) {
        return vec![];
    }
    let cx = Cx { unit, vars, func_params: func.params.iter().map(|p| p.name.clone()).collect(), little: false };
    let mut out = vec![];
    for site in sites(&func.body, &cx).into_iter().take(LIMIT) {
        let mut body = func.body.clone();
        let mut left = site.which;
        let Some(S::If(_, then, other)) = nth(&mut body, &mut left) else { continue };
        for (list, at) in [(then, site.then), (other, site.other)] {
            let value = calls(list).into_iter().find(|c| c.0 == at).map(|c| c.1[site.argument].clone());
            let Some(value) = value else { continue };
            put(&mut list[at], site.argument, &id(LOCAL));
            list.insert(at, asg(id(LOCAL), value));
        }
        let first = body.iter().take_while(|s| matches!(s, S::Decl(_))).count();
        body.insert(first, S::Raw(pointer(&site.ty, LOCAL)));
        out.push((cs(FAMILY), rewritten(source, &cx.unit, &func, &body)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "arm_array_arguments_shared_pointer.variants" {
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

    const TURN: &str = "typedef struct { f32 rot[3][3]; f32 at[3]; } M43;\nextern f32 G[3][3];\nvoid f(s32 c, f32 *in) {\n    f32 d[3];\n    M43 local;\n\n    if (c != 0) {\n        turn(d, in, G);\n    } else {\n        fill(&local);\n        turn2(d, in, local.rot);\n    }\n    g(d);\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn both_arms_set_the_pointer_before_their_call() {
        let out = all(TURN);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    f32 (*shared_matrix)[3];\n"), "{}", out[0]);
        assert!(out[0].contains("        shared_matrix = G;\n        turn(d, in, shared_matrix);\n"), "{}", out[0]);
        assert!(out[0].contains("        fill(&local);\n        shared_matrix = local.rot;\n        turn2(d, in, shared_matrix);\n"), "{}", out[0]);
    }

    #[test]
    fn a_plain_array_gives_a_plain_pointer_and_other_types_nothing() {
        let out = all(&TURN.replace("turn2(d, in, local.rot)", "turn2(local.at, in, G)"));
        assert!(out.len() == 1 && out[0].contains("    f32 *shared_matrix;\n") && out[0].contains("shared_matrix = local.at;"), "{:?}", out);
        assert!(all(&TURN.replace("local.rot", "local.at")).is_empty());
        assert!(all(&TURN.replace("local.rot", "G")).is_empty());
    }
}
