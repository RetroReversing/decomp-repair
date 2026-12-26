//! const_table_row_address: a table's row whose address the draft put together from integers, read as subscripts of a
//! `const` table, the members staged in locals back in the calls that take them.
//!
//! ```text
//! extern char T[];                                    extern const Row T[];
//! base = T; k = i * 0x6C; row = (Row *) (k + base);
//! r = f(row->a, row->b);                         ->   r = f(T[i].a, T[i].b);
//! a = row->a; b = row->c; p->x = r; r = g(a, b);      p->x = r; r = g(T[i].a, T[i].c);
//! ```
//!
//! The target loads the arguments of the next call before it stores the last call's result, so a search puts the loads
//! above the store by hand, in locals. GCC does it itself for an object declared const (RTX_UNCHANGING_P), and only when
//! the read names the object: a pointer loses it. So the const, the subscripts and the inlined locals are one child; the
//! record is padded to the stride of the address, or `T[i]` would multiply by something else.
//! Case: SN GCC 2.8.1 -O2, a 41-instruction weapon loader: 120 -> 0; const and subscripts without the inlining 902,
//! without the const 1635. The rule `row_pointer_reads_const_table_subscripts` does `row = &T[i];` with nothing staged.
//!
//! A row read through several partial records, `((Rec_a *) t)->m4 .. ((Rec_b *) u)->mC` with `t` and `u` the same row, gets
//! one record made of all the members read.
use super::c_tree::{bodies, bodies_mut, each, each_expr, fold, id, map_body, map_kids, read, rewritten, subst, walk, Ty, Unit, Var, E, S};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "const_table_row_address";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The values each local is set to; a local that is stepped or has its address taken counts as set twice.
fn sets(body: &[S]) -> BTreeMap<String, Vec<Option<E>>> {
    let mut out: BTreeMap<String, Vec<Option<E>>> = BTreeMap::new();
    let mut put = |n: &str, e: Option<E>| out.entry(n.to_string()).or_default().push(e);
    each(body, &mut |s| {
        if let S::Decl(v) = s {
            for v in v {
                if let Some(e) = &v.init {
                    put(&v.name, Some(e.clone()));
                }
            }
        }
    });
    each_expr(body, &mut |e| match e {
        E::Asg(op, a, b) => {
            if let E::Id(n) = &**a {
                put(n, (*op == "=").then(|| (**b).clone()));
                if *op != "=" {
                    put(n, None);
                }
            }
        }
        E::Un("&" | "++" | "--", a) | E::Post(_, a) => {
            if let E::Id(n) = &**a {
                put(n, None);
                put(n, None);
            }
        }
        _ => {}
    });
    out
}

struct Row {
    local: String,
    ty: String,
    table: String,
    index: E,
    stride: i64,
    /// The locals the address went through.
    carriers: Vec<String>,
}

/// A term of an address with the locals set once replaced by what they hold, and the casts between words dropped.
fn open(e: &E, once: &BTreeMap<String, E>, through: &mut Vec<String>, depth: usize) -> E {
    match e {
        E::Id(n) if depth < 6 => match once.get(n) {
            Some(v) => {
                through.push(n.clone());
                open(v, once, through, depth + 1)
            }
            None => e.clone(),
        },
        E::Cast(t, a) if t.ptr > 0 || matches!(t.base.as_str(), "s32" | "u32" | "int") => open(a, once, through, depth),
        E::Bin("+", a, b) => E::Bin("+", Box::new(open(a, once, through, depth)), Box::new(open(b, once, through, depth))),
        E::Bin("*", a, b) => E::Bin("*", Box::new(open(a, once, through, depth)), b.clone()),
        e => e.clone(),
    }
}

fn rows(body: &[S], unit: &Unit, params: &[Var]) -> Vec<Row> {
    let mut vars: Vec<Var> = vec![];
    each(body, &mut |s| {
        if let S::Decl(v) = s {
            vars.extend(v.iter().cloned());
        }
    });
    let set = sets(body);
    let local = |n: &str| vars.iter().chain(params).filter(|v| v.name == n).count();
    let once: BTreeMap<String, E> = vars
        .iter()
        .filter(|v| local(&v.name) == 1 && v.storage.is_empty())
        .filter_map(|v| match &set.get(&v.name)?[..] {
            [Some(e)] => Some((v.name.clone(), e.clone())),
            _ => None,
        })
        .collect();
    let mut out = vec![];
    for v in &vars {
        let Some(value) = once.get(&v.name) else { continue };
        if v.ty.ptr != 1 || !v.ty.dims.is_empty() || unit.record(&unit.plain(&Ty { ptr: 0, ..v.ty.clone() })).is_none() {
            continue;
        }
        let mut carriers = vec![];
        let E::Bin("+", a, b) = open(value, &once, &mut carriers, 0) else { continue };
        let is_table = |e: &E| matches!(e, E::Id(n) if local(n) == 0 && unit.globals.get(n).is_some_and(|t| t.dims.len() == 1 && t.ptr == 0));
        let (table, scaled) = if is_table(&a) { (a, b) } else { (b, a) };
        let (E::Id(table), E::Bin("*", index, k)) = (&*table, &*scaled) else { continue };
        let Some(stride) = fold(k, unit) else { continue };
        if !is_table(&id(table)) {
            continue;
        }
        // the index reads only what never changes
        let mut still = true;
        walk(index, &mut |e| match e {
            E::Id(n) => still &= local(n) == 1 && (params.iter().any(|p| p.name == *n) && !set.contains_key(n) || once.contains_key(n)),
            E::Num(..) | E::Bin(..) | E::Cast(..) => {}
            _ => still = false,
        });
        // the row is only read, member by member
        let (mut all, mut read, mut written) = (0, 0, false);
        each_expr(body, &mut |e| match e {
            E::Id(n) if *n == v.name => all += 1,
            E::Mem(a, _, true) if **a == id(&v.name) => read += 1,
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("&" | "++" | "--", a) => written |= matches!(&**a, E::Mem(a, _, true) if **a == id(&v.name)),
            _ => {}
        });
        // its own assignment names it once
        let inits = usize::from(v.init.is_none());
        if still && !written && read > 1 && all == read + inits {
            out.push(Row { local: v.name.clone(), ty: v.ty.base.clone(), table: table.clone(), index: (**index).clone(), stride, carriers });
        }
    }
    out
}

/// `{ u8 *bp = T; t = bp + i * K; }` as `t = T + i * K;`: a block that only names a value for itself.
fn unblocked(list: &mut Vec<S>) {
    let mut k = 0;
    while k < list.len() {
        for b in bodies_mut(&mut list[k]) {
            unblocked(b);
        }
        let S::Block(inner) = &list[k] else {
            k += 1;
            continue;
        };
        let Some(S::Decl(vars)) = inner.first() else {
            k += 1;
            continue;
        };
        let mut rest = inner[1..].to_vec();
        let set = sets(&rest);
        let good = vars.iter().all(|v| v.init.as_ref().is_some_and(super::loop_tree::pure) && !set.contains_key(&v.name))
            && !rest.iter().any(|s| matches!(s, S::Decl(_) | S::Label(_)));
        if !good {
            k += 1;
            continue;
        }
        for v in vars {
            let value = v.init.clone().unwrap_or_else(|| id(&v.name));
            map_body(&mut rest, &mut |e| subst(e, &v.name, &value));
        }
        let len = rest.len();
        list.splice(k..=k, rest);
        k += len;
    }
}

/// A row as partial records read it: the locals that hold its address, and each member read with its type.
struct View {
    table: String,
    index: E,
    stride: i64,
    locals: Vec<String>,
    carriers: Vec<String>,
    members: BTreeMap<i64, Ty>,
}

/// The record a pointer cast in front of a local reads it as.
fn viewed(e: &E) -> Option<(&Ty, &str)> {
    match e {
        E::Cast(t, a) if t.ptr == 1 => match &**a {
            E::Id(n) => Some((t, n)),
            _ => None,
        },
        _ => None,
    }
}

fn views(body: &[S], unit: &Unit, params: &[Var]) -> Vec<View> {
    let mut vars: Vec<Var> = vec![];
    each(body, &mut |s| {
        if let S::Decl(v) = s {
            vars.extend(v.iter().cloned());
        }
    });
    let set = sets(body);
    let local = |n: &str| vars.iter().chain(params).filter(|v| v.name == n).count();
    let once: BTreeMap<String, E> = vars
        .iter()
        .filter(|v| local(&v.name) == 1 && v.storage.is_empty())
        .filter_map(|v| match &set.get(&v.name)?[..] {
            [Some(e)] => Some((v.name.clone(), e.clone())),
            _ => None,
        })
        .collect();
    let mut out: Vec<View> = vec![];
    for (name, value) in &once {
        let mut carriers = vec![];
        let E::Bin("+", a, b) = open(value, &once, &mut carriers, 0) else { continue };
        let is_table = |e: &E| matches!(e, E::Id(n) if local(n) == 0 && unit.globals.get(n).is_some_and(|t| t.dims.len() == 1 && t.ptr == 0));
        let (table, scaled) = if is_table(&a) { (a, b) } else { (b, a) };
        let (E::Id(table), E::Bin("*", index, k)) = (&*table, &*scaled) else { continue };
        let Some(stride) = fold(k, unit).filter(|_| is_table(&id(table))) else { continue };
        let mut still = true;
        walk(index, &mut |e| match e {
            E::Id(n) => still &= local(n) == 1 && (params.iter().any(|p| p.name == *n) && !set.contains_key(n) || once.contains_key(n)),
            E::Num(..) | E::Bin(..) | E::Cast(..) => {}
            _ => still = false,
        });
        // only members of the records it is cast to, read
        let (mut all, mut read, mut good) = (0, 0, still);
        let mut members: BTreeMap<i64, Ty> = BTreeMap::new();
        each_expr(body, &mut |e| match e {
            E::Id(n) if n == name => all += 1,
            E::Mem(a, m, true) => {
                let Some((t, _)) = viewed(a).filter(|v| v.1 == name) else { return };
                read += 1;
                let record = unit.record(&unit.plain(&Ty { ptr: 0, ..t.clone() }));
                let Some(member) = record.and_then(|r| r.members.iter().find(|x| x.name == *m)) else {
                    good = false;
                    return;
                };
                good &= members.get(&member.at).is_none_or(|t| *t == member.ty);
                members.insert(member.at, member.ty.clone());
            }
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("&" | "++" | "--", a) => {
                good &= !matches!(&**a, E::Mem(a, _, true) if viewed(a).is_some_and(|v| v.1 == name));
            }
            _ => {}
        });
        let inits = usize::from(!vars.iter().any(|v| v.name == *name && v.init.is_some()));
        if !good || read == 0 || all != read + inits {
            continue;
        }
        match out.iter_mut().find(|v| v.table == *table && v.stride == stride && v.index == **index) {
            Some(v) if members.iter().all(|(at, t)| v.members.get(at).is_none_or(|u| u == t)) => {
                v.locals.push(name.clone());
                v.carriers.extend(carriers);
                v.members.extend(members);
            }
            Some(_) => {}
            None => out.push(View { table: table.clone(), index: (**index).clone(), stride, locals: vec![name.clone()], carriers, members }),
        }
    }
    out
}

/// One record of the members with the holes filled, as a type of its own; none when two overlap.
fn one_record(view: &View, unit: &Unit, name: &str) -> Option<String> {
    let mut text = String::from("typedef struct {\n");
    let mut at = 0;
    for (from, ty) in &view.members {
        let size = unit.size(&unit.plain(ty))?;
        if *from < at {
            return None;
        }
        if *from > at {
            text.push_str(&format!("    char pad{at:X}[{}];\n", from - at));
        }
        text.push_str(&format!("    {};\n", ty.declare(&format!("unk{from:X}"))));
        at = from + size;
    }
    if at > view.stride {
        return None;
    }
    if at < view.stride {
        text.push_str(&format!("    char pad{at:X}[{}];\n", view.stride - at));
    }
    text.push_str(&format!("}} {name};\n"));
    Some(text)
}

/// The assignments to the names dropped, with their declarations.
fn drop_all(list: &mut Vec<S>, names: &[String]) {
    list.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(n) if names.contains(n))));
    for s in list.iter_mut() {
        if let S::Decl(v) = s {
            v.retain(|v| !names.contains(&v.name));
        }
        for b in bodies_mut(s) {
            drop_all(b, names);
        }
    }
    list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
}

/// `a = T[i].m; ... g(a, b);` with `a` read once before it is set again, as `g(T[i].m, b);`.
fn inlined(list: &mut Vec<S>, table: &str) {
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            inlined(b, table);
        }
    }
    let count = |s: &S, n: &str| {
        let mut c = 0;
        each_expr(std::slice::from_ref(s), &mut |e| c += usize::from(matches!(e, E::Id(m) if m == n)));
        c
    };
    let sets = |s: &S, n: &str| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(n));
    let mut k = 0;
    while k < list.len() {
        let staged = match &list[k] {
            S::Expr(E::Asg("=", a, b)) => match (&**a, &**b) {
                (E::Id(n), E::Mem(r, _, false)) if matches!(&**r, E::Index(t, _) if **t == id(table)) => Some((n.clone(), (**b).clone())),
                _ => None,
            },
            _ => None,
        };
        let Some((n, value)) = staged else {
            k += 1;
            continue;
        };
        let next = (k + 1..list.len()).find(|&j| count(&list[j], &n) > 0);
        let good = next.is_some_and(|j| {
            let one = matches!(list[j], S::Expr(_)) && count(&list[j], &n) == 1 && !sets(&list[j], &n);
            // dead after: set again first, or never named again
            one && list[j + 1..].iter().find(|s| count(s, &n) > 0).is_none_or(|s| sets(s, &n)) && bodies(&list[j]).is_empty()
        });
        if let (true, Some(j)) = (good, next) {
            let mut one = vec![list[j].clone()];
            map_body(&mut one, &mut |e| subst(e, &n, &value));
            list[j] = one.remove(0);
            list.remove(k);
        } else {
            k += 1;
        }
    }
}

fn unread(body: &[S], names: impl Iterator<Item = String>) -> Vec<String> {
    let mut named = vec![];
    each_expr(body, &mut |e| if let E::Id(n) = e { named.push(n.clone()) });
    names.filter(|n| !named.contains(n)).collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut raw = false;
    each(&func.body, &mut |s| raw |= matches!(s, S::Raw(_)));
    if raw {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut plain = func.body.clone();
    unblocked(&mut plain);
    for view in views(&plain, &unit, &func.params) {
        let ty = format!("Row_{}", view.table);
        let Some(top) = unit.tops.iter().find(|t| t.is_extern && t.vars.iter().any(|v| v.name == view.table)) else { continue };
        if top.vars.len() != 1 || top.vars[0].ty.quals.contains("const") || unit.typedefs.contains_key(&ty) {
            continue;
        }
        let Some(record) = one_record(&view, &unit, &ty) else { continue };
        let mut body = plain.clone();
        drop_all(&mut body, &view.locals);
        let element = E::Index(Box::new(id(&view.table)), Box::new(view.index.clone()));
        fn at(e: E, view: &View, unit: &Unit, element: &E) -> E {
            match map_kids(e, &mut |k| at(k, view, unit, element)) {
                E::Mem(a, m, true) => {
                    let member = viewed(&a).filter(|v| view.locals.iter().any(|l| l == v.1)).and_then(|(t, _)| {
                        unit.record(&unit.plain(&Ty { ptr: 0, ..t.clone() }))?.members.iter().find(|x| x.name == m)
                    });
                    match member {
                        Some(x) => E::Mem(Box::new(element.clone()), format!("unk{:X}", x.at), false),
                        None => E::Mem(a, m, true),
                    }
                }
                e => e,
            }
        }
        map_body(&mut body, &mut |e| at(e, &view, &unit, &element));
        let mut named = vec![];
        each_expr(&body, &mut |e| if let E::Id(n) = e { named.push(n.clone()) });
        let free: Vec<String> = view.carriers.iter().filter(|c| named.iter().filter(|n| n == c).count() <= 1).cloned().collect();
        drop_all(&mut body, &free);
        let (mut all, mut subscripts) = (0, 0);
        each_expr(&body, &mut |e| match e {
            E::Id(n) if *n == view.table => all += 1,
            E::Index(a, _) if **a == id(&view.table) => subscripts += 1,
            _ => {}
        });
        if all != subscripts {
            continue;
        }
        let mut short = body.clone();
        inlined(&mut short, &view.table);
        for list in [short, body] {
            let mut text = rewritten(source, &unit, &func, &list);
            text.splice(func.start..func.start, cs(&format!("{record}extern const {ty} {}[];\n", view.table)));
            text.splice(top.start..top.end, cs(""));
            if !out.iter().any(|o| o.1 == text) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    for row in rows(&func.body, &unit, &func.params) {
        let Some(top) = unit.tops.iter().find(|t| t.is_extern && t.vars.iter().any(|v| v.name == row.table)) else { continue };
        if top.vars.len() != 1 || top.vars[0].ty.quals.contains("const") {
            continue;
        }
        let Some(size) = unit.size(&unit.plain(&Ty::of(&row.ty))) else { continue };
        let closing = cs(&format!("}} {};", row.ty));
        let ends: Vec<usize> = (0..func.start.saturating_sub(closing.len())).filter(|&k| source[k..].starts_with(&closing)).collect();
        if size > row.stride || size < row.stride && ends.len() != 1 {
            continue;
        }
        let mut body = func.body.clone();
        let element = E::Index(Box::new(id(&row.table)), Box::new(row.index.clone()));
        drop_all(&mut body, std::slice::from_ref(&row.local));
        fn at(e: E, local: &str, element: &E) -> E {
            match map_kids(e, &mut |k| at(k, local, element)) {
                E::Mem(a, m, true) if *a == id(local) => E::Mem(Box::new(element.clone()), m, false),
                e => e,
            }
        }
        map_body(&mut body, &mut |e| at(e, &row.local, &element));
        // the carriers nothing else reads
        for n in &row.carriers {
            let mut reads = 0;
            each_expr(&body, &mut |e| reads += usize::from(matches!(e, E::Id(m) if m == n)));
            if reads <= 1 {
                drop_all(&mut body, std::slice::from_ref(n));
            }
        }
        // the table is named by nothing else: its type changes
        let (mut named, mut subscripts) = (0, 0);
        each_expr(&body, &mut |e| match e {
            E::Id(n) if *n == row.table => named += 1,
            E::Index(a, _) if **a == id(&row.table) => subscripts += 1,
            _ => {}
        });
        if named != subscripts {
            continue;
        }
        let mut short = body.clone();
        inlined(&mut short, &row.table);
        let mut locals = vec![];
        each(&short, &mut |s| if let S::Decl(v) = s { locals.extend(v.iter().map(|v| v.name.clone())) });
        let before = unread(&func.body, locals.iter().cloned());
        let gone: Vec<String> = unread(&short, locals.into_iter()).into_iter().filter(|n| !before.contains(n)).collect();
        drop_all(&mut short, &gone);
        for list in [short, body] {
            let mut text = rewritten(source, &unit, &func, &list);
            // the record may be declared after the table was
            text.splice(func.start..func.start, cs(&format!("extern const {} {}[];\n", row.ty, row.table)));
            let mut edits = vec![(top.start, top.end, String::new())];
            if size < row.stride {
                edits.push((ends[0], ends[0], format!("char pad_end[{}]; ", row.stride - size)));
            }
            edits.sort();
            for (a, b, new) in edits.into_iter().rev() {
                text.splice(a..b, cs(&new));
            }
            if !out.iter().any(|o| o.1 == text) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "const_table_row_address.variants" {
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

    const LOAD: &str = "typedef struct { s32 a; s16 b; s16 c; } Row;\nextern char T[];\nextern s32 *G;\nvoid f(s32 n) {\n    char *base;\n    s32 k;\n    s32 r;\n    Row *row;\n    s32 a;\n    s32 b;\n\n    base = T;\n    k = (n & 0xFF) * 0xC;\n    row = (Row *) (k + base);\n    r = g(row->a, row->b);\n    a = row->a;\n    b = row->c;\n    G[0] = r;\n    r = h(a, b);\n    a = row->a;\n    G[1] = r;\n    h(a, 2);\n}\n";

    #[test]
    fn const_subscripts_with_the_staged_members_in_the_calls() {
        let out = all(LOAD);
        assert!(out[0].contains("s16 c; char pad_end[4]; } Row;\n") && out[0].contains("extern const Row T[];\nvoid f("), "{}", out[0]);
        assert!(out[0].contains("{\n    s32 r;\n    r = g(T[n & 0xFF].a, T[n & 0xFF].b);\n    G[0] = r;\n    r = h(T[n & 0xFF].a, T[n & 0xFF].c);\n    G[1] = r;\n    h(T[n & 0xFF].a, 2);\n}"), "{}", out[0]);
        assert!(out[1].contains("b = T[n & 0xFF].c;\n    G[0] = r;\n    r = h(a, b);"), "{}", out[1]);
    }

    #[test]
    fn a_row_that_is_written_or_moves_gives_nothing() {
        assert!(all(&LOAD.replace("G[1] = r;", "row->a = r;")).is_empty());
        assert!(all(&LOAD.replace("G[1] = r;", "n = r;")).is_empty());
        assert!(all(&LOAD.replace("G[1] = r;", "k2(row);")).is_empty());
        assert!(all(&LOAD.replace("G[1] = r;", "k2(T);")).is_empty());
        assert!(all(&LOAD.replace("0xC", "0x6")).is_empty());
    }

    #[test]
    fn a_member_read_twice_stays_in_its_local() {
        let out = all(&LOAD.replace("h(a, 2)", "h(a, a)"));
        assert!(out[0].contains("a = T[n & 0xFF].a;\n    G[1] = r;\n    h(a, a);"), "{}", out[0]);
    }

    #[test]
    fn a_record_declared_after_the_table() {
        let out = all(&LOAD.replace("extern char T[];\n", "").replace("typedef struct", "extern char T[];\ntypedef struct"));
        assert!(out[0].contains("s16 c; char pad_end[4]; } Row;") && !out[0].contains("extern char T") && out[0].contains("extern const Row T[];\nvoid f("), "{}", out[0]);
    }

    #[test]
    fn partial_views_of_one_row_become_one_record() {
        let source = "typedef struct { char pad0[4]; s32 m4; } Rec_a;\ntypedef struct { s16 m0; char pad2[6]; u8 m8; } Rec_b;\nextern char T[];\nvoid f(s32 n) {\n    void *t;\n    void *u;\n\n    { u8 *bp = T; t = bp + n * 0x10; }\n    g(((Rec_a *) t)->m4);\n    { u8 *bp = T; u = bp + n * 0x10; }\n    g(((Rec_b *) u)->m0, ((Rec_b *) u)->m8);\n}\n";
        let out = all(source);
        assert!(out[0].contains("typedef struct {\n    s16 unk0;\n    char pad2[2];\n    s32 unk4;\n    u8 unk8;\n    char pad9[7];\n} Row_T;\nextern const Row_T T[];\nvoid f(s32 n) {"), "{}", out[0]);
        assert!(out[0].contains("{\n    g(T[n].unk4);\n    g(T[n].unk0, T[n].unk8);\n}"), "{}", out[0]);
        // an s32 over the bytes of another member, and a store
        assert!(all(&source.replace("char pad2[6]; u8 m8", "char pad2[3]; u8 m8")).is_empty());
        assert!(all(&source.replace("g(((Rec_a *) t)->m4);", "((Rec_a *) t)->m4 = 1;")).iter().all(|t| t.contains("((Rec_a *) t)->m4 = 1")));
    }
}
