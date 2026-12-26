//! linked_record_globals: one record type for the pointers that walk one list.
//!
//! ```text
//! extern Rec_A *D_A;                                  typedef struct LinkedRecord {
//! extern Rec_B *D_B;                                      u16 unk0; ..
//! ..                                                      struct LinkedRecord *unk10;
//! temp = (Rec_temp *) D_A->unk14;            ->           struct LinkedRecord *unk14;
//! D_B = (void *) D_A;                                 } LinkedRecord;
//! D_A = (void *) temp;                                ..
//! if ((void *) temp != NULL) {                        D_B = D_A;
//!     temp->unk10 = 0;                                D_A = D_A->unk14;
//! }                                                   if (D_A != NULL) {
//!                                                         D_A->unk10 = NULL;
//! ```
//!
//! `typed_record_loops` gives every pointer a record of its own, with only the members that pointer reads. Pointers that are
//! assigned to each other, to a member or from one point at the same thing: their records become one, whose link members
//! point at it. A local that only holds such a pointer on its way (`temp`) is then read from where it went, as the source had it.
//!
//! Why no rule: which records are one follows from every assignment of the function together.
use super::c_tree::{bodies, bodies_mut, each_expr, id, map_kids, own, read, rewritten, uses, walk, Func, Record, Ty, Unit, E, S};
use super::loop_tree::{pure, writes};
use super::typed_record_loops::{forms, Options};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "linked_record_globals";
const MOST: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 191,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn bare(mut e: &E) -> &E {
    while let E::Cast(t, a) = e {
        if t.ptr == 0 {
            break;
        }
        e = a;
    }
    e
}

struct Seen<'a> {
    unit: &'a Unit,
    vars: BTreeMap<String, Ty>,
}

impl Seen<'_> {
    fn ty(&self, n: &str) -> Option<&Ty> {
        self.vars.get(n).or_else(|| self.unit.globals.get(n))
    }
    /// The record a pointer variable points at.
    fn record(&self, n: &str) -> Option<String> {
        let t = self.ty(n).filter(|t| t.ptr == 1 && t.dims.is_empty() && t.func.is_none())?;
        self.unit.records.contains_key(&t.base).then(|| t.base.clone())
    }
    /// What an expression's pointer is called among the classes: its record, a member of one, or a `void *` variable.
    fn node(&self, e: &E) -> Option<String> {
        match bare(e) {
            E::Id(n) => match self.record(n) {
                Some(r) => Some(r),
                None => self.ty(n).filter(|t| t.ptr == 1 && t.dims.is_empty() && t.base == "void").map(|_| format!("var {n}")),
            },
            E::Mem(p, m, true) => match bare(p) {
                E::Id(n) => {
                    let r = self.record(n)?;
                    self.unit.records[&r].members.iter().find(|x| x.name == *m && x.ty.ptr == 1 && x.ty.dims.is_empty()).map(|x| format!("at {r} {}", x.at))
                }
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Default)]
struct Sets(BTreeMap<String, String>);

impl Sets {
    fn top(&self, n: &str) -> String {
        let mut n = n.to_string();
        while let Some(up) = self.0.get(&n) {
            n = up.clone();
        }
        n
    }
    fn join(&mut self, a: &str, b: &str) -> bool {
        let (a, b) = (self.top(a), self.top(b));
        if a != b {
            self.0.insert(a.clone(), b.clone());
        }
        a != b
    }
}

/// The members of all the records, by offset, or `None` when two disagree about a place.
fn merged(unit: &Unit, records: &[String], linked: &BTreeSet<i64>, name: &str) -> Option<(String, BTreeSet<i64>)> {
    let mut all: BTreeMap<i64, (i64, Ty, String)> = BTreeMap::new();
    let mut size = 0;
    for r in records {
        let Record { members, size: whole, .. } = &unit.records[r];
        size = size.max(*whole);
        for m in members.iter().filter(|m| !m.name.starts_with("pad")) {
            let z = unit.size(&m.ty)?;
            let e = all.entry(m.at).or_insert((z, m.ty.clone(), m.name.clone()));
            if e.0 != z || e.2 != m.name || e.1.is_float() != m.ty.is_float() {
                return None;
            }
            // one reads it `lhu`, another only stores it
            if m.ty.ptr > e.1.ptr || m.ty.ptr == 0 && e.1.ptr == 0 && m.ty.base.starts_with('u') {
                e.1 = m.ty.clone();
            }
        }
    }
    let mut out = format!("typedef struct {name} {{\n");
    let mut at = 0;
    for (k, (z, ty, member)) in &all {
        if *k < at {
            return None;
        }
        if *k > at {
            out.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", k - at));
        }
        let ty = if linked.contains(k) { Ty { base: format!("struct {name}"), ptr: 1, ..Ty::default() } } else { ty.clone() };
        out.push_str(&format!("    {};\n", ty.declare(member)));
        at = k + z;
    }
    if at < size {
        out.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", size - at));
    }
    let pointers = all.iter().filter(|(k, v)| v.1.ptr > 0 || linked.contains(k)).map(|(k, _)| *k).collect();
    Some((out + &format!("}} {name};\n"), pointers))
}

/// Calls that change no memory the function knows.
fn quiet(e: &E) -> bool {
    matches!(e, E::Id(n) if matches!(n.as_str(), "sqrt" | "sqrtf" | "fabs" | "fabsf" | "sin" | "cos" | "sinf" | "cosf" | "abs"))
}

/// Reads of a local as the place its value is in.
struct Way<'a> {
    name: &'a str,
    /// Where the value is now, or `None` once that may have changed.
    at: Option<E>,
    lost: bool,
}

impl Way<'_> {
    fn expr(&mut self, e: E) -> E {
        if e == id(self.name) {
            return match &self.at {
                Some(v) => v.clone(),
                None => {
                    self.lost = true;
                    e
                }
            };
        }
        map_kids(e, &mut |k| self.expr(k))
    }

    fn change(&mut self, s: &S) {
        let Some(at) = &self.at else { return };
        let (names, _) = writes(std::slice::from_ref(s));
        let mut hit = names.iter().any(|n| uses(at, n));
        let mut members = BTreeSet::new();
        walk(at, &mut |e| if let E::Mem(_, m, _) = e {
            members.insert(m.clone());
        });
        each_expr(std::slice::from_ref(s), &mut |e| match e {
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) => match bare(a) {
                E::Mem(_, m, _) => hit |= members.contains(m),
                E::Id(_) => {}
                _ => hit |= !members.is_empty(),
            },
            E::Call(f, _) => hit |= !quiet(f),
            _ => {}
        });
        if hit {
            self.at = None;
        }
    }

    fn list(&mut self, body: &mut Vec<S>) {
        for s in body.iter_mut() {
            match s {
                S::Expr(e) => {
                    let whole = std::mem::replace(e, id("_"));
                    *e = match whole {
                        E::Asg("=", a, b) => {
                            let kept = *bare(&b) == id(self.name);
                            let b = self.expr(*b);
                            let a = if *a == id(self.name) { *a } else { self.expr(*a) };
                            let new = E::Asg("=", Box::new(a.clone()), Box::new(b));
                            self.change(&S::Expr(new.clone()));
                            // `P = t;`: from here on the value is in P
                            if kept && !self.lost && matches!(bare(&a), E::Id(_) | E::Mem(..)) {
                                self.at = Some(a);
                            }
                            new
                        }
                        e => {
                            let e = self.expr(e);
                            self.change(&S::Expr(e.clone()));
                            e
                        }
                    };
                }
                S::If(c, a, b) => {
                    *c = self.expr(std::mem::replace(c, id("_")));
                    let at = self.at.clone();
                    let mut ends = vec![];
                    for arm in [a, b] {
                        self.at = at.clone();
                        self.list(arm);
                        if !super::loop_tree::ends(arm) {
                            ends.push(self.at.clone());
                        }
                    }
                    self.at = if ends.windows(2).all(|w| w[0] == w[1]) { ends.into_iter().next().flatten() } else { None };
                }
                S::Return(Some(e)) => *e = self.expr(std::mem::replace(e, id("_"))),
                s => {
                    let mut read = false;
                    super::c_tree::each(std::slice::from_ref(s), &mut |s| own(s).into_iter().for_each(|e| read |= uses(e, self.name)));
                    self.change(s);
                    self.lost |= read && self.at.is_none();
                    if let (true, Some(at)) = (read, self.at.clone()) {
                        let mut one = vec![s.clone()];
                        super::c_tree::map_body(&mut one, &mut |e| super::c_tree::subst(e, self.name, &at));
                        *s = one.remove(0);
                    }
                }
            }
        }
    }
}

fn mentions(body: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(body, &mut |e| k += (*e == id(n)) as usize);
    k
}

/// Takes the local `n`, set once, out of the list that sets it.
fn through(body: &mut Vec<S>, n: &str) -> bool {
    let at = body.iter().position(|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(n)));
    let Some(k) = at else {
        for s in body.iter_mut() {
            let test = if let S::Do(b, c) = s { Some((b.clone(), c.clone())) } else { None };
            if let Some((mut b, c)) = test {
                // `do { t = P->next; P = t; } while (t != NULL);`
                b.push(S::Expr(c));
                if through(&mut b, n) {
                    let Some(S::Expr(c)) = b.pop() else { return false };
                    *s = S::Do(b, c);
                    return true;
                }
                continue;
            }
            if bodies_mut(s).into_iter().any(|b| through(b, n)) {
                return true;
            }
        }
        return false;
    };
    let S::Expr(E::Asg(_, _, value)) = body[k].clone() else { return false };
    let mut rest = body[k + 1..].to_vec();
    let reads = mentions(&rest, n);
    if pure(&value) {
        let mut way = Way { name: n, at: Some(bare(&value).clone()), lost: false };
        way.list(&mut rest);
        if way.lost || mentions(&rest, n) > 0 || reads == 0 {
            return false;
        }
        body.truncate(k);
        body.extend(rest);
        return true;
    }
    // `t = f(); P = t;`
    let Some(S::Expr(E::Asg("=", p, v))) = rest.first() else { return false };
    if *bare(v) != id(n) || uses(p, n) || !pure(p) {
        return false;
    }
    let p = (**p).clone();
    let mut later = rest.split_off(1);
    let mut way = Way { name: n, at: Some(p.clone()), lost: false };
    way.list(&mut later);
    if way.lost || mentions(&later, n) > 0 {
        return false;
    }
    body.truncate(k);
    body.push(S::Expr(E::Asg("=", Box::new(p), value)));
    body.extend(later);
    true
}

/// Casts of a link to another pointer type, and stores of zero to one.
fn plain(e: E, group: &[String], links: &dyn Fn(&E) -> bool) -> E {
    let e = map_kids(e, &mut |k| plain(k, group, links));
    let zero = |e: &E| matches!(bare(e), E::Num(0, _));
    match e {
        E::Cast(t, a) if t.ptr > 0 && (links(bare(&a)) || t.ptr == 1 && group.contains(&t.base) && matches!(bare(&a), E::Call(..))) => bare(&a).clone(),
        E::Asg("=", a, b) => {
            // `*(s32 *) &p->unk10 = 0`
            let a = match &*a {
                E::Un("*", p) if zero(&b) => match bare(p) {
                    E::Un("&", m) if links(m) => m.clone(),
                    _ => a,
                },
                _ => a,
            };
            let b = if links(&a) && zero(&b) { Box::new(id("NULL")) } else { b };
            E::Asg("=", a, b)
        }
        e => e,
    }
}

fn declared(body: &mut Vec<S>, to: &dyn Fn(&str, &Ty) -> Option<Ty>) {
    for s in body.iter_mut() {
        if let S::Decl(v) = s {
            for v in v.iter_mut() {
                if let Some(t) = to(&v.name, &v.ty) {
                    v.ty = t;
                }
            }
        }
        bodies_mut(s).into_iter().for_each(|b| declared(b, to));
    }
}

fn locals(body: &[S], out: &mut BTreeMap<String, Ty>) {
    for s in body {
        if let S::Decl(v) = s {
            out.extend(v.iter().filter(|v| v.storage.is_empty() && v.init.is_none()).map(|v| (v.name.clone(), v.ty.clone())));
        }
        bodies(s).into_iter().for_each(|b| locals(b, out));
    }
}

fn joined(source: &[char], header: &[char], name: &str) -> Option<Text> {
    let (unit, func): (Unit, Func) = read(source, header, name)?;
    let mut mine = BTreeMap::new();
    locals(&func.body, &mut mine);
    let mut vars = mine.clone();
    vars.extend(func.params.iter().map(|p| (p.name.clone(), p.ty.clone())));
    let seen = Seen { unit: &unit, vars };
    let mut sets = Sets::default();
    let mut pairs: Vec<(E, E)> = vec![];
    each_expr(&func.body, &mut |e| if let E::Asg("=", a, b) = e {
        pairs.push(((**a).clone(), (**b).clone()));
    });
    for (a, b) in &pairs {
        if let (Some(a), Some(b)) = (seen.node(a), seen.node(b)) {
            sets.join(&a, &b);
        }
    }
    let records: Vec<String> = unit.records.keys().cloned().collect();
    // records of one class have one member at an offset
    for _ in 0..8 {
        let mut any = false;
        for (i, a) in records.iter().enumerate() {
            for b in records[i + 1..].iter().filter(|b| sets.top(a) == sets.top(b)).cloned().collect::<Vec<_>>() {
                for m in &unit.records[a].members {
                    let same = unit.records[&b].members.iter().any(|x| x.at == m.at && x.ty.ptr == 1 && m.ty.ptr == 1);
                    any |= same && sets.join(&format!("at {a} {}", m.at), &format!("at {b} {}", m.at));
                }
            }
        }
        if !any {
            break;
        }
    }
    let mut classes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in &records {
        classes.entry(sets.top(r)).or_default().push(r.clone());
    }
    let start: String = source[..func.start].iter().collect();
    let mut head = start.clone();
    let mut body = func.body.clone();
    let mut done = 0;
    for (top, group) in classes {
        let globals: Vec<(&String, &Ty)> = unit.globals.iter().filter(|(_, t)| t.ptr == 1 && group.contains(&t.base)).collect();
        let mut linked: BTreeSet<i64> = BTreeSet::new();
        for r in &group {
            linked.extend(unit.records[r].members.iter().map(|m| m.at).filter(|at| sets.top(&format!("at {r} {at}")) == top));
        }
        if group.len() < 2 || linked.is_empty() || globals.is_empty() {
            continue;
        }
        let new = if done == 0 { "LinkedRecord".to_string() } else { format!("LinkedRecord{done}") };
        if start.contains(&new) {
            continue;
        }
        let Some((typedef, _)) = merged(&unit, &group, &linked, &new) else { continue };
        let old: Vec<String> = globals.iter().map(|(n, t)| format!("extern {};\n", t.declare(n))).collect();
        // declared in the header, or read by another function of the file: not ours to retype
        if old.iter().any(|o| head.matches(o.as_str()).count() != 1) {
            continue;
        }
        let mut next = head.clone();
        let mut externs = String::new();
        for ((n, _), o) in globals.iter().zip(&old) {
            next = next.replacen(o.as_str(), "", 1);
            externs.push_str(&format!("extern {new} *{n};\n"));
        }
        for r in &group {
            next = without(&next, r);
        }
        let word = |text: &str, w: &str| text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|x| x == w);
        if globals.iter().any(|(n, _)| word(&next, n)) || group.iter().any(|r| word(&next, r)) {
            continue;
        }
        let to = Ty::to(&new);
        let void: BTreeSet<String> = mine.iter().filter(|(n, _)| sets.top(&format!("var {n}")) == top).map(|(n, _)| n.clone()).collect();
        let of = |n: &str| void.contains(n) || seen.record(n).is_some_and(|r| group.contains(&r));
        let link = |e: &E| match e {
            E::Id(n) => of(n),
            E::Mem(p, m, true) => match bare(p) {
                E::Id(n) => seen.record(n).filter(|r| group.contains(r)).and_then(|r| unit.records[&r].members.iter().find(|x| x.name == *m)).is_some_and(|x| linked.contains(&x.at)),
                _ => false,
            },
            _ => false,
        };
        if func.params.iter().any(|p| of(&p.name)) {
            continue;
        }
        super::c_tree::map_body(&mut body, &mut |e| plain(e, &group, &link));
        declared(&mut body, &|n, _| of(n).then(|| to.clone()));
        head = next + &typedef + &externs;
        let mut temps: Vec<&String> = mine.keys().filter(|n| of(n)).collect();
        temps.sort_by_key(|n| std::cmp::Reverse(mentions(&body, n)));
        for n in temps {
            let mut set = 0;
            each_expr(&body, &mut |e| set += matches!(e, E::Asg(_, a, _) if **a == id(n)) as usize);
            if set == 1 && through(&mut body, n) {
                undeclare(&mut body, n);
            }
        }
        done += 1;
    }
    if done == 0 {
        return None;
    }
    let out: String = rewritten(source, &unit, &func, &body).into_iter().collect();
    Some(cs(&(head + out.strip_prefix(start.as_str())?)))
}

fn undeclare(body: &mut Vec<S>, n: &str) {
    for s in body.iter_mut() {
        if let S::Decl(v) = s {
            v.retain(|v| v.name != n);
        }
        bodies_mut(s).into_iter().for_each(|b| undeclare(b, n));
    }
    body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
}

/// The text without `typedef struct { .. } name;`.
fn without(text: &str, name: &str) -> String {
    let tail = format!("}} {name};\n");
    let Some(end) = text.find(&tail) else { return text.to_string() };
    let Some(from) = text[..end].rfind("typedef struct") else { return text.to_string() };
    if text[from..end].contains('}') {
        return text.to_string();
    }
    format!("{}{}", &text[..from], &text[end + tail.len()..])
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (n, listing): (String, String) = (name.iter().collect(), asm.iter().collect());
    let mut bases = vec![source.to_vec()];
    // pointers without records yet
    if joined(source, header, &n).is_none() {
        let mut raw = false;
        if let Some((_, func)) = read(source, header, &n) {
            each_expr(&func.body, &mut |e| raw |= matches!(e, E::Un("*", p) if matches!(&**p, E::Cast(t, _) if t.ptr > 0)));
        }
        if !raw {
            return vec![];
        }
        let flat = Options { shared: true, flat: true, ..Options::default() };
        bases = forms(source, &n, header, &listing, &[Options { inlined: true, ..flat }, flat]);
    }
    let mut out: Vec<Text> = vec![];
    for base in bases {
        let Some(made) = joined(&base, header, &n) else { continue };
        // the search over such a list is often a jump back to its test: neither half scores better alone
        let whole = super::retry_goto_endless_for::rewrite(&made, header, &n);
        for made in whole.into_iter().chain([made]) {
            if !out.contains(&made) && out.len() < MOST {
                out.push(made);
            }
        }
    }
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "linked_record_globals.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "typedef struct {\n    s16 unk0;\n    u8 pad2[2];\n    s32 *unk4;\n} Rec_D_head;\ntypedef struct {\n    u16 unk0;\n    u8 pad2[6];\n    s32 *unk8;\n} Rec_D_cur;\ntypedef struct {\n    u8 pad0[8];\n    s32 *unk8;\n} Rec_temp;\nextern Rec_D_head *D_head;\nextern Rec_D_cur *D_cur;\nextern s32 D_count;\nvoid pop(void) {\n    Rec_temp *temp;\n\n    temp = (Rec_temp *) D_head->unk4;\n    D_cur = (void *) D_head;\n    D_count += 1;\n    D_head = (void *) temp;\n    if ((void *) temp != NULL) {\n        temp->unk8 = 0;\n    }\n    D_cur->unk0 = 1;\n    D_cur->unk8 = (void *) D_head;\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("pop"), &[], &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn pointers_assigned_to_each_other_share_one_record() {
        let out = all(LIST);
        assert_eq!(out.len(), 1);
        let one = &out[0];
        assert!(one.contains("    u16 unk0;\n    u8 pad2[0x2];\n    struct LinkedRecord *unk4;\n    struct LinkedRecord *unk8;\n} LinkedRecord;"), "{one}");
        assert!(one.contains("extern LinkedRecord *D_head;") && !one.contains("Rec_"), "{one}");
        assert!(one.contains("    D_head = D_head->unk4;\n    if (D_head != NULL) {\n        D_head->unk8 = NULL;\n    }\n"), "{one}");
        assert!(!one.contains("temp") && one.contains("D_cur->unk8 = D_head;"), "{one}");
    }

    #[test]
    fn a_value_that_may_have_changed_stays_in_its_local() {
        let one = all(&LIST.replace("    D_count += 1;\n", "    D_cur->unk8 = 0;\n    D_head->unk4 = 0;\n")).remove(0);
        assert!(one.contains("LinkedRecord *temp;") && one.contains("temp = D_head->unk4;"), "{one}");
    }

    #[test]
    fn records_that_disagree_or_a_global_read_elsewhere_stay() {
        assert!(all(&LIST.replace("    u16 unk0;\n    u8 pad2[6];", "    s32 unk0;\n    u8 pad4[4];")).is_empty());
        assert!(all(&LIST.replace("void pop(void)", "s32 other(void) {\n    return D_cur->unk0;\n}\nvoid pop(void)")).is_empty());
    }
}
