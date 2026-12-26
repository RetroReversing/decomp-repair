//! loop_bound_copied_under_guard: a counted `for` whose bound is copied between its guard and the loop.
//!
//! ```text
//! count = 0;                                j = 0;
//! for (j = 0; j < n; j++, count += 4) {     count = 0;
//!     BODY                                  if (n != 0) {
//! }                                  ->         bound = n;
//!                                               do {
//!                                                   BODY
//!                                                   j++; count += 4;
//!                                               } while (j < bound);
//!                                           }
//! ```
//!
//! In the target the guard tests `n` itself, the loop's preheader has `move $rB, $rN`, and the test at the end compares
//! with `$rB`. GCC's cse gives a copy the name of its source everywhere in the block that sets it and through a
//! one-armed `if` after it, so a copy made above the guard, in the body or in the test is gone again; between the guard
//! and the loop's label it stays, because the label starts a new block.
//!
//! Children: the loop in place, and with the counter's start above the constants set just before it. Only a bound that
//! is a plain local or parameter the loop doesn't write, and a body without `continue`. Case: a 244-instruction N64
//! ribbon drawer (SN GCC 2.8.1 -O2): 265 -> 0 with the start moved, 160 without.
use super::c_tree::{asg, bin, bodies, bodies_mut, each, each_expr, id, print, read, Func, Ty, Var, E, S};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "loop_bound_copied_under_guard";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 98,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn sites(body: &[S], path: &mut Vec<(usize, usize)>, out: &mut Vec<(Vec<(usize, usize)>, usize)>) {
    for (k, s) in body.iter().enumerate() {
        if matches!(s, S::For(Some(_), Some(_), Some(_), _)) {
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

/// The steps of a `for` header as statements.
fn steps(e: &E, out: &mut Vec<S>) {
    match e {
        E::Comma(a, b) => {
            steps(a, out);
            steps(b, out);
        }
        e => out.push(S::Expr(e.clone())),
    }
}

/// A `continue` of this loop, not of one inside it.
fn continues(body: &[S]) -> bool {
    body.iter().any(|s| match s {
        S::Continue => true,
        S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) => false,
        s => bodies(s).into_iter().any(|b| continues(b)),
    })
}

fn constant(s: &S) -> bool {
    matches!(s, S::Expr(E::Asg("=", a, b)) if matches!(&**a, E::Id(_)) && matches!(&**b, E::Num(..) | E::Flt(_)))
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    // the copy in the preheader
    let asm: String = asm.iter().collect();
    if !asm.is_empty() && !asm.contains("move") && !asm.contains("addu") {
        return vec![];
    }
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut vars: Vec<Var> = func.params.clone();
    let mut raw = false;
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter().cloned()),
        S::Raw(_) => raw = true,
        _ => {}
    });
    if raw {
        return vec![];
    }
    let mut taken: BTreeSet<String> = vars.iter().map(|v| v.name.clone()).collect();
    each_expr(&func.body, &mut |e| {
        if let E::Id(n) = e {
            taken.insert(n.clone());
        }
    });
    let mut bound = "bound".to_string();
    while taken.contains(&bound) {
        bound.push('_');
    }
    let mut found = vec![];
    sites(&func.body, &mut vec![], &mut found);
    let mut out = vec![];
    for (path, at) in found {
        let mut body = func.body.clone();
        let list = list_at(&mut body, &path);
        let S::For(Some(start), Some(E::Bin("<", counter, limit)), Some(step), inner) = list[at].clone() else { continue };
        let (E::Id(counter), E::Id(limit)) = (&*counter, &*limit) else { continue };
        let starts = |e: &E| matches!(e, E::Asg("=", a, b) if matches!(&**a, E::Id(n) if n == counter) && matches!(&**b, E::Num(0, _)));
        // a local of the function: one name, one declaration
        let mut kinds = vars.iter().filter(|v| v.name == *limit);
        let (Some(var), None) = (kinds.next(), kinds.next()) else { continue };
        let kind = unit.plain(&var.ty);
        if !starts(&start) || kind.ptr > 0 || !kind.dims.is_empty() || kind.is_float() || continues(&inner) {
            continue;
        }
        let mut written = false;
        each_expr(&func.body, &mut |e| written |= matches!(e, E::Un("&", a) if matches!(&**a, E::Id(n) if n == limit)));
        let mut touched = |e: &E| {
            if let E::Asg(_, a, _) | E::Un("++" | "--", a) | E::Post(_, a) = e {
                written |= matches!(&**a, E::Id(n) if n == limit);
            }
        };
        each_expr(&inner, &mut touched);
        super::c_tree::walk(&step, &mut touched);
        if written {
            continue;
        }
        let unsigned = matches!(kind.base.as_str(), "u32" | "u16" | "u8" | "unsigned int" | "unsigned" | "unsigned char" | "unsigned short");
        let guard = bin(if unsigned { "!=" } else { ">" }, id(limit), E::Num(0, "0".into()));
        let mut inside = inner.clone();
        steps(&step, &mut inside);
        let whole = S::If(guard, vec![asg(id(&bound), id(limit)), S::Do(inside, bin("<", id(counter), id(&bound)))], vec![]);
        // the constants set above the loop, with nothing but plain assignments between
        let plain = |s: &S| {
            let mut good = matches!(s, S::Expr(E::Asg(..)));
            super::c_tree::own(s).into_iter().for_each(|e| super::c_tree::walk(e, &mut |x| good &= !matches!(x, E::Call(..)) && !matches!(x, E::Id(n) if n == counter)));
            good
        };
        let mut places: Vec<usize> = (0..at).rev().take_while(|&k| plain(&list[k])).filter(|&k| constant(&list[k])).take(3).collect();
        places.push(at);
        for place in places {
            let mut body = func.body.clone();
            let list = list_at(&mut body, &path);
            list[at] = whole.clone();
            list.insert(place, S::Expr(start.clone()));
            let lead = body.iter().take_while(|s| matches!(s, S::Decl(_))).count();
            let ty = Ty { quals: String::new(), ..var.ty.clone() };
            body.insert(lead, S::Decl(vec![Var { ty, name: bound.clone(), init: None, storage: String::new() }]));
            out.push((cs(FAMILY), printed(source, &func, &body)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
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

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "loop_bound_copied_under_guard.variants" {
        return None;
    }
    if a.len() < 2 {
        return Some("ni".into());
    }
    let more = |k: usize| text(a.get(k).copied().unwrap_or(""));
    let v = variants(&text(a[0]), &text(a[1]), &more(2), &more(3));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    const RIBBON: &str = "void f(u32 n, s32 *p) {\n    u32 j;\n    u32 count;\n\n    g(p);\n    count = 0;\n    for (j = 0; j < n; j++, count += 4) {\n        if (p[j]) {\n            h(count);\n        }\n    }\n}\n";

    #[test]
    fn the_copy_stands_between_the_guard_and_the_loop() {
        let out = all(RIBBON);
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[0].contains("    g(p);\n    j = 0;\n    count = 0;\n    if (n != 0) {\n        bound = n;\n        do {\n            if (p[j]) {\n                h(count);\n            }\n            j++;\n            count += 4;\n        } while (j < bound);\n    }\n}"), "{}", out[0]);
        assert!(out[0].contains("    u32 bound;\n") && out[1].contains("    count = 0;\n    j = 0;\n    if (n != 0)"));
        assert!(all(&RIBBON.replace("u32 n", "s32 n"))[0].contains("if (n > 0) {"));
    }

    #[test]
    fn a_written_bound_or_a_continue_is_left() {
        assert!(all(&RIBBON.replace("h(count);", "n--;")).is_empty());
        assert!(all(&RIBBON.replace("h(count);", "continue;")).is_empty());
    }
}
