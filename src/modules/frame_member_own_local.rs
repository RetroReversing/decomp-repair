//! A member of a frame record that a stretch of the function uses as a plain temporary, as a local of its own.
//!
//! ```c
//! struct { s32 x; s32 y; s32 z; } at;           struct { s32 x; s32 y; s32 z; } at;
//! ..                                            s32 at_z;
//! at.z = q->z - view.z;                         ..
//! place(&at, q);                                at.z = q->z - view.z;
//! ..                                      ->    place(&at, q);
//! do {                                          do {
//!     at.z = p->scale;                              at_z = p->scale;
//!     if (at.z != 0x1000) { shade(at.z); }          if (at_z != 0x1000) { shade(at_z); }
//! } while (..);                                 } while (..);
//! ```
//!
//! A search looks for a place to keep a value in and takes a member of a record that is there already. In the record the
//! value is stored and read again from the frame; the target has it in a register. A stretch is what follows an
//! assignment to the member in its statement list, when the record is not used whole there and the member is assigned
//! nowhere above it in the list. Every other use of the member, and of the record whole, has an assignment to the member
//! above it in its own list or in one around it, so none can see the stretch's value.
//!
//! `reused_temp_own_local` does this for a scalar. No JSON rule: a pattern doesn't see that every other use is assigned
//! first. Measured on a 669-instruction N64 drawing routine (KMC GCC 2.7.2 -O2): 1759 -> 1559.
use super::c_tree::*;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_member_own_local",
    families: &["frame_member_own_local"],
    needs: &["source", "name", "header"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 24;

/// `at.z`, or `at[2]`.
fn part(e: &E) -> Option<&str> {
    match e {
        E::Mem(a, _, false) => match &**a {
            E::Id(n) => Some(n),
            _ => None,
        },
        E::Index(a, k) => match (&**a, &**k) {
            (E::Id(n), E::Num(..)) => Some(n),
            _ => None,
        },
        _ => None,
    }
}

/// Whether `e` uses `member`, or its record some other way than by another member.
#[derive(Default, Clone, Copy)]
struct Use {
    member: bool,
    whole: bool,
}

fn used(e: &E, member: &E, record: &str, out: &mut Use) {
    if e == member {
        out.member = true;
    } else if part(e) == Some(record) {
    } else if let E::Un("&", a) = e {
        // `&at.z` reaches the rest of the record too
        out.whole |= part(a) == Some(record) || matches!(&**a, E::Id(n) if n == record);
        kids(a).into_iter().for_each(|k| used(k, member, record, out));
    } else if matches!(e, E::Id(n) if n == record) {
        out.whole = true;
    } else {
        kids(e).into_iter().for_each(|k| used(k, member, record, out));
    }
}

fn uses_in(s: &S, member: &E, record: &str) -> Use {
    let mut out = Use::default();
    each(std::slice::from_ref(s), &mut |s| own(s).into_iter().for_each(|e| used(e, member, record, &mut out)));
    out
}

/// `member = value;` with a value that doesn't read it.
fn sets(s: &S, member: &E, record: &str) -> bool {
    matches!(s, S::Expr(E::Asg("=", to, value)) if **to == *member && {
        let mut u = Use::default();
        used(value, member, record, &mut u);
        !u.member && !u.whole
    })
}

/// Whether every use in `body` has an assignment above it, in its list or in one around it (`covered`), that the
/// stretch's own doesn't come after. `skip`: the stretch's list and where it starts there.
fn assigned_first(body: &[S], member: &E, record: &str, skip: (*const S, usize), mut covered: bool) -> bool {
    for (i, s) in body.iter().enumerate() {
        if std::ptr::eq(body.as_ptr(), skip.0) && i == skip.1 {
            return true;
        }
        if sets(s, member, record) {
            covered = true;
            continue;
        }
        if holds(s, skip.0) {
            // what the stretch leaves is read after it, and in a loop by the next pass
            covered &= matches!(s, S::If(..) | S::Block(_));
            if bodies(s).into_iter().any(|b| !assigned_first(b, member, record, skip, covered)) {
                return false;
            }
            covered = false;
        }
        if !covered {
            let mut u = Use::default();
            own(s).into_iter().for_each(|e| used(e, member, record, &mut u));
            if u.member || u.whole || !holds(s, skip.0) && bodies(s).into_iter().any(|b| !assigned_first(b, member, record, skip, false)) {
                return false;
            }
        }
    }
    true
}

fn holds(s: &S, list: *const S) -> bool {
    bodies(s).into_iter().any(|b| std::ptr::eq(b.as_ptr(), list) || b.iter().any(|s| holds(s, list)))
}

/// How often `body` uses the member, in the text's order: before the statement at `skip`, and from there to its list's end.
fn count(body: &[S], member: &E, skip: (*const S, usize), inside: bool, out: &mut (usize, usize, usize)) {
    let mut inside = inside;
    for (i, s) in body.iter().enumerate() {
        let start = std::ptr::eq(body.as_ptr(), skip.0) && i == skip.1;
        inside |= start;
        let mut here = 0;
        own(s).into_iter().for_each(|e| walk(e, &mut |x| here += usize::from(x == member)));
        let mut add = |out: &mut (usize, usize, usize)| {
            if inside {
                out.1 += here;
            } else if out.1 == 0 {
                out.0 += here;
            } else {
                out.2 += here;
            }
        };
        // `do { } while (cond);` has its condition last
        let last = matches!(s, S::Do(..));
        if !last {
            add(out);
        }
        bodies(s).into_iter().for_each(|b| count(b, member, skip, inside, out));
        if last {
            add(out);
        }
    }
}

type Path = Vec<(usize, usize)>;

/// (the way to the list, the assignment's place in it, the member, its type)
fn stretches(root: &[S], body: &[S], path: &mut Path, records: &BTreeMap<String, Ty>, unit: &Unit, out: &mut Vec<(Path, usize, E, Ty)>) {
    for (i, s) in body.iter().enumerate() {
        if let S::Expr(E::Asg("=", to, _)) = s {
            if let Some((record, ty)) = part(to).and_then(|n| records.get(n).map(|t| (n, t))) {
                let ty = match &**to {
                    E::Mem(_, m, _) => unit.record(ty).and_then(|r| r.members.iter().find(|x| x.name == *m)).map(|m| unit.plain(&m.ty)),
                    _ => ty.inner().map(|t| unit.plain(&t)),
                };
                let below = body[i + 1..].iter().map(|s| uses_in(s, to, record)).fold(Use::default(), |a, b| Use { member: a.member || b.member, whole: a.whole || b.whole });
                let above = body[..i].iter().any(|s| {
                    let u = uses_in(s, to, record);
                    u.member || u.whole
                });
                if let Some(ty) = ty.filter(|t| t.dims.is_empty() && unit.record(t).is_none() && t.quals.is_empty()) {
                    if sets(s, to, record) && below.member && !below.whole && !above && assigned_first(root, to, record, (body.as_ptr(), i), false) {
                        out.push((path.clone(), i, (**to).clone(), ty));
                    }
                }
            }
        }
        for (b, block) in bodies(s).into_iter().enumerate() {
            path.push((i, b));
            stretches(root, block, path, records, unit, out);
            path.pop();
        }
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut records = BTreeMap::new();
    let mut names: BTreeSet<String> = func.params.iter().map(|p| p.name.clone()).collect();
    let mut jumps = false;
    each(&func.body, &mut |s| match s {
        S::Decl(v) => {
            for v in v {
                let seen = !names.insert(v.name.clone());
                let whole = unit.plain(&v.ty);
                if seen {
                    records.remove(&v.name);
                } else if v.storage.is_empty() && v.init.is_none() && !whole.quals.contains("volatile") && whole.ptr == 0 && (whole.dims.len() == 1 || unit.record(&whole).is_some()) {
                    records.insert(v.name.clone(), whole);
                }
            }
        }
        S::Label(_) | S::Goto(_) => jumps = true,
        _ => {}
    });
    if jumps || records.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, &cs(&name)) else { return vec![] };
    let mut found = vec![];
    stretches(&func.body, &func.body, &mut vec![], &records, &unit, &mut found);
    let mut out = vec![];
    for (path, at, member, ty) in found.into_iter().take(LIMIT) {
        let base: String = show(&member).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>().trim_end_matches('_').to_string();
        let Some(local) = std::iter::once(base.clone()).chain((2..9).map(|n| format!("{base}_{n}"))).find(|n| !names.contains(n) && !unit.globals.contains_key(n)) else { continue };
        let mut list = &func.body;
        for &(s, b) in &path {
            list = bodies(&list[s])[b];
        }
        let mut uses = (0, 0, 0);
        count(&func.body, &member, (list.as_ptr(), at), false, &mut uses);
        // the same uses in the text, which keeps everything else as it is written
        let spelled = match &member {
            E::Mem(a, m, _) => format!(r"(?<![\w.>]){}\s*\.\s*{m}(?!\w)", show(a)),
            E::Index(a, k) => format!(r"(?<![\w.>]){}\s*\[\s*{}\s*\]", show(a), show(k)),
            _ => continue,
        };
        let spans = re(&spelled).find_all(&part.clean[part.opening..part.end]);
        if spans.len() != uses.0 + uses.1 + uses.2 {
            continue;
        }
        let mut edits: Vec<Edit> = spans[uses.0..uses.0 + uses.1].iter().map(|m| (part.opening + m[0].unwrap(), part.opening + m[1].unwrap(), cs(&local))).collect();
        edits.push((part.opening + 1, part.opening + 1, cs(&format!("\n    {};", ty.declare(&local)))));
        out.push((cs("frame_member_own_local"), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_member_own_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
typedef struct { s32 scale; void *next; } Node;
void place(void *, Node *);
void shade(s32);
void f(Node *p, Node *q) {
    struct { s32 x; s32 y; s32 z; } at;
    at.x = q->scale;
    at.y = q->scale;
    at.z = q->scale;
    place(&at, q);
    do {
        at.z = p->scale;
        if (at.z != 0x1000) {
            shade(at.z);
        }
        p = p->next;
    } while (p != 0);
}
";

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_member_a_loop_uses_as_a_temporary_is_a_local() {
        let out = made(FILE);
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("s32 at_z;") && out[0].contains("at.z = q->scale;\n    place(&at, q);"), "{}", out[0]);
        assert!(out[0].contains("at_z = p->scale;\n        if (at_z != 0x1000) {\n            shade(at_z);"), "{}", out[0]);
    }

    #[test]
    fn a_member_the_record_carries_on_stays() {
        // the record is passed on in the loop, or after it with what the loop left in it
        assert!(made(&FILE.replace("shade(at.z);", "place(&at, p);")).is_empty());
        assert!(made(&FILE.replace("while (p != 0);", "while (p != 0);\n    place(&at, q);")).is_empty());
        assert!(made(&FILE.replace("while (p != 0);", "while (p != 0);\n    shade(at.z);")).is_empty());
        // passed on at the top of the next pass, with what this one left
        assert!(made(&FILE.replace("do {", "do {\n        place(&at, p);\n        if (p->scale) {").replace("p = p->next;", "}\n        p = p->next;")).is_empty());
        // read in the next pass before it is set
        assert!(made(&FILE.replace("        at.z = p->scale;", "        shade(at.z);\n        at.z = p->scale;")).is_empty());
    }
}
