//! flag_start_above_guard: a local's constant start, the first statement of a guarded block, set above the guard.
//!
//! ```text
//! if (p->type != 0) { s32 found = 1; ...    ->    s32 found; ...
//!                                                 found = 1; if (p->type != 0) { ...
//! ```
//!
//! The target sets the constant in the delay slot of the guard's own branch (`beqz $v0, NEXT; li $a1, 1`). With the
//! start inside the block it belongs to the next branch's basic block: the guard becomes `beql` with something else in
//! its slot. A start that came with a helper's body (`static_helper_opened`) is where this shows, the helper having
//! `found = 1` of its own. Case: SN GCC 2.8.1 -O2, a predicate opened at its one call: 660 -> 660 opened -> 0.
use super::c_tree::{asg, bodies_mut, each, each_expr, id, read, rewritten, uses, Ty, Unit, Var, E, S};
use super::loop_tree::pure;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "flag_start_above_guard";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 128,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The constants the target sets in the slot of a test against zero.
fn slots(asm: &str) -> Vec<i64> {
    let code: Vec<Vec<&str>> = asm
        .lines()
        .map(|l| l.rsplit("*/").next().unwrap_or("").split([' ', '\t', ',']).filter(|w| !w.is_empty()).collect::<Vec<_>>())
        .filter(|w| !w.is_empty())
        .collect();
    let value = |t: &str| {
        let (sign, t) = t.strip_prefix('-').map_or((1, t), |t| (-1, t));
        t.strip_prefix("0x").map_or(t.parse().ok(), |h| i64::from_str_radix(h, 16).ok()).map(|v: i64| v * sign)
    };
    code.windows(2)
        .filter(|w| matches!(w[0][0], "beqz" | "bnez" | "beq" | "bne" | "blez" | "bgtz" | "bltz" | "bgez"))
        .filter_map(|w| match &w[1][..] {
            ["addiu" | "ori", _, "$zero" | "$0", k] | ["li", _, k] => value(k),
            ["move", _, "$zero" | "$0"] | ["addu" | "or", _, "$zero" | "$0", "$zero" | "$0"] => Some(0),
            _ => None,
        })
        .collect()
}

/// A start taken out of its block: the local, its type when the block declared it, and the constant.
struct Start {
    name: String,
    ty: Option<Ty>,
    value: E,
}

/// The block's first statement when it starts a local at a constant, taken out of it.
fn take(list: &mut Vec<S>, unit: &Unit) -> Option<Start> {
    let mut k = 0;
    while k < list.len() {
        match &mut list[k] {
            S::Decl(vars) => {
                let plain = |v: &Var| unit.plain(&v.ty).dims.is_empty() && v.storage.is_empty() && !v.ty.quals.contains("volatile");
                if let Some(at) = vars.iter().position(|v| matches!(v.init, Some(E::Num(..))) && plain(v)) {
                    let v = vars.remove(at);
                    if vars.is_empty() {
                        list.remove(k);
                    }
                    return Some(Start { name: v.name, ty: Some(v.ty), value: v.init? });
                }
                if !vars.iter().all(|v| v.init.as_ref().map_or(true, pure)) {
                    return None;
                }
                k += 1;
            }
            S::Block(inner) => return take(inner, unit),
            S::Expr(E::Asg("=", a, b)) if matches!((&**a, &**b), (E::Id(_), E::Num(..))) => {
                let (E::Id(name), value) = (&**a, (**b).clone()) else { return None };
                let name = name.clone();
                list.remove(k);
                return Some(Start { name, ty: None, value });
            }
            _ => return None,
        }
    }
    None
}

/// The constants the draft itself sets among the statements right above a test: each accounts for one slot.
fn above(list: &[S], out: &mut Vec<i64>) {
    let mut held: Vec<i64> = vec![];
    for s in list {
        let mut s = s.clone();
        match &s {
            S::Expr(E::Asg("=", a, b)) => match (&**a, &**b) {
                (E::Id(_), E::Num(v, _)) => held.push(*v),
                _ => held.clear(),
            },
            S::Decl(vars) => held.extend(vars.iter().filter_map(|v| if let Some(E::Num(v, _)) = v.init { Some(v) } else { None })),
            S::If(..) | S::While(..) | S::For(..) => out.append(&mut held),
            _ => held.clear(),
        }
        for b in bodies_mut(&mut s) {
            above(b, out);
        }
    }
}

fn named(body: &[S], name: &str) -> usize {
    let mut n = 0;
    each_expr(body, &mut |e| n += usize::from(matches!(e, E::Id(m) if m == name)));
    n
}

/// The guard at `*left` (counted over the whole body) with its block's start set above it.
fn moved(list: &mut Vec<S>, left: &mut usize, unit: &Unit, whole: &[S]) -> Option<Start> {
    for k in 0..list.len() {
        if let S::If(test, then, other) = &list[k] {
            if *left == 0 {
                let (test, mut then, other) = (test.clone(), then.clone(), other.clone());
                let before = then.clone();
                let start = take(&mut then, unit)?;
                // read nowhere the guard decides about
                let only = start.ty.is_some() || named(&before, &start.name) == named(whole, &start.name);
                if uses(&test, &start.name) || !other.is_empty() || !only {
                    return None;
                }
                list[k] = S::If(test, then, other);
                list.insert(k, asg(id(&start.name), start.value.clone()));
                return Some(start);
            }
            *left -= 1;
        }
        for b in bodies_mut(&mut list[k]) {
            if let Some(s) = moved(b, left, unit, whole) {
                return Some(s);
            }
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &str) -> Vec<(Text, Text)> {
    let values = slots(asm);
    if values.is_empty() {
        return vec![];
    }
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut guards = 0;
    let mut raw = false;
    let mut declared: Vec<String> = func.params.iter().map(|p| p.name.clone()).collect();
    each(&func.body, &mut |s| match s {
        S::If(..) => guards += 1,
        S::Raw(_) => raw = true,
        S::Decl(v) => declared.extend(v.iter().map(|v| v.name.clone())),
        _ => {}
    });
    if raw {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for n in 0..guards {
        let mut body = func.body.clone();
        let mut left = n;
        let Some(start) = moved(&mut body, &mut left, &unit, &func.body) else { continue };
        let E::Num(value, _) = start.value else { continue };
        // every start above a test in the child has a slot of its own in the target
        let mut placed = vec![];
        above(&body, &mut placed);
        let times = |list: &[i64]| list.iter().filter(|v| **v == value).count();
        if times(&placed) > times(&values) || !values.contains(&value) {
            continue;
        }
        // a global set above the guard is written on the path that never wrote it
        if start.ty.is_none() && (!declared.contains(&start.name) || unit.globals.contains_key(&start.name)) {
            continue;
        }
        if let Some(ty) = start.ty {
            // the block's own local, now the function's: another of its name would hide it or be hidden
            if declared.iter().filter(|d| **d == start.name).count() != 1 || unit.globals.contains_key(&start.name) {
                continue;
            }
            let first = body.iter().take_while(|s| matches!(s, S::Decl(_))).count();
            body.insert(first, S::Decl(vec![Var { ty, name: start.name, init: None, storage: String::new() }]));
        }
        let text = rewritten(source, &unit, &func, &body);
        if !out.iter().any(|o| o.1 == text) {
            out.push((cs(FAMILY), text));
        }
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "flag_start_above_guard.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let asm: String = text(a[3]).into_iter().collect();
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &asm);
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "/* 0 1 2 */  beqz  $v0, .L1\n/* 0 1 2 */   addiu $a1, $zero, 0x1\n";
    const SOURCE: &str = "void f(s32 *p) {\n    s32 r;\n\n    if (p[0] != 0) {\n        { s32 *q = p; s32 found = 1; s32 i;\n        if (q[1] != 2) { found = 0; }\n        r = found; }\n        g(r);\n    }\n}\n";

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], asm).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn an_opened_helpers_start_goes_above_the_guard() {
        let out = all(SOURCE, ASM);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    s32 r;\n    s32 found;\n    found = 1;\n    if (p[0] != 0) {\n"), "{}", out[0]);
        assert!(out[0].contains("s32 *q = p;") && !out[0].contains("found = 1;\n        }"), "{}", out[0]);
    }

    #[test]
    fn a_local_of_the_function_only_when_the_guard_does_not_decide_about_it() {
        let plain = "void f(s32 *p) {\n    s32 n;\n\n    if (p[0] != 0) {\n        n = 1;\n        g(n);\n    }\n}\n";
        assert!(all(plain, ASM)[0].contains("    n = 1;\n    if (p[0] != 0) {\n        g(n);"));
        assert!(all(&plain.replace("    }\n}", "    }\n    h(n);\n}"), ASM).is_empty());
        assert!(all(&plain.replace("p[0]", "n"), ASM).is_empty());
        assert!(all(plain, &ASM.replace("0x1", "0x2")).is_empty());
        // the slot's constant is one the draft sets above another test
        assert!(all(&plain.replace("    if (p[0]", "    m = 1;\n    if (p[2]) { h(m); }\n    if (p[0]").replace("s32 n;", "s32 n, m;"), ASM).is_empty());
    }
}
