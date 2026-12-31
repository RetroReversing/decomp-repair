//! component_statement_groups: vector statements the scheduler took apart, whole again.
//!
//! ```text
//! t = b->x;                               r->mid.x = a->x + b->x * k;
//! r->dir.x = b->x - a->x;                 r->mid.y = a->y + b->y * k;
//! u = t * k;                              r->mid.z = a->z + b->z * k;
//! r->mid.y = a->y + b->y * k;      ->     r->dir.x = b->x - a->x;
//! r->dir.z = b->z - a->z;                 r->dir.y = b->y - a->y;
//! r->mid.x = a->x + u;                    r->dir.z = b->z - a->z;
//! ...
//! ```
//!
//! A source works on vectors a statement a component, `v.x = ..; v.y = ..; v.z = ..;`. The compiler's scheduler mixes
//! the statements of several vectors, and a draft written from the target (m2c's) has them in that order, with the
//! values held in temporaries. Which stores belong together is still in the text: they go to one record, a member
//! apart, and their values are the same expression over the members of other vectors. This reads each straight run of
//! float statements, puts the temporaries back into the expressions that use them (or reads the member that holds the
//! value by then), and writes every vector's statements together, keeping what reads after what it reads. What the text
//! cannot say is which vector came first, so the children differ in that: the order of the first stores, of the last
//! stores, of the members, and for a few vectors every order.
//!
//! Members count as apart when their names say so (`.x .y .z`, `m4 unk8 field_C`, `[1]`, `spNN`, `*(f32 *)(p + 8)`).
//! Two differently named bases are taken not to overlap: the judge has the last word.
use super::c_tree::{asg, bin, each, each_expr, kids, map_kids, print, read, show, walk, Func, Var, E, S};
use super::integer_repair_support::edit;
use super::pattern_repairs::{finditer, re, span};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "component_statement_groups";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 97,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// A place in memory as its text says it: the record it is in and how far into it.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
struct Place {
    base: String,
    at: i64,
}

fn hex(t: &str) -> Option<i64> {
    let digits = t.trim_start_matches('_');
    (!digits.is_empty() && digits.len() < 5).then(|| i64::from_str_radix(digits, 16).ok()).flatten()
}

/// How far into its record a member is, by its name.
fn offset(name: &str) -> Option<i64> {
    match name {
        "x" => return Some(0),
        "y" => return Some(4),
        "z" => return Some(8),
        _ => {}
    }
    ["field", "unk", "m", "f"].iter().find_map(|p| hex(name.strip_prefix(p)?))
}

/// The record a pointer expression names, however it is cast: `*(f32 *)((u8 *)p + 8)`, `p->unk8` and `p[2]` are one.
fn record(e: &E) -> String {
    match e {
        E::Cast(_, p) => record(p),
        e => format!("{}->", show(e)),
    }
}

fn place(e: &E, frame: &BTreeSet<String>) -> Option<Place> {
    match e {
        E::Mem(a, m, arrow) => match offset(m) {
            Some(at) => Some(Place { base: if *arrow { record(a) } else { format!("{}.", show(a)) }, at }),
            None => Some(Place { base: show(e), at: 0 }),
        },
        E::Index(a, b) => match &**b {
            E::Num(v, _) => Some(Place { base: record(a), at: v * 4 }),
            _ => Some(Place { base: show(e), at: 0 }),
        },
        E::Un("*", a) => {
            let inner = match &**a {
                E::Cast(_, p) => p,
                p => p,
            };
            match inner {
                E::Bin("+", b, k) => match &**k {
                    E::Num(v, _) => Some(Place { base: record(b), at: *v }),
                    _ => Some(Place { base: show(e), at: 0 }),
                },
                p => Some(Place { base: record(p), at: 0 }),
            }
        }
        E::Id(n) if frame.contains(n) => Some(Place { base: "sp".into(), at: hex(n.strip_prefix("sp")?)? }),
        // a global float
        E::Id(n) if n.starts_with("D_") => Some(Place { base: n.clone(), at: 0 }),
        _ => None,
    }
}

/// `sp1C`: a slot m2c named.
fn slot(n: &str) -> bool {
    n.strip_prefix("sp").and_then(hex).is_some()
}

/// One statement of a run: a place or a local gets a value; `a = b = v;` writes its later targets too.
#[derive(Clone)]
struct Item {
    to: E,
    value: E,
    /// The place it writes, none for a local.
    place: Option<Place>,
    /// The targets left of `to`, the outermost last.
    chain: Vec<(E, Place)>,
}

fn pure(e: &E) -> bool {
    let mut good = true;
    walk(e, &mut |x| match x {
        E::Call(f, _) => good &= matches!(&**f, E::Id(n) if matches!(n.as_str(), "sqrtf" | "fabsf" | "sqrt" | "builtin__fabsf" | "builtin__sqrtf")),
        E::Asg(..) | E::Post(..) | E::Comma(..) | E::Init(_) | E::Str(_) => good = false,
        E::Un("++" | "--", _) => good = false,
        _ => {}
    });
    good
}

struct Names {
    /// Every other scalar local nothing takes the address of: set in a run, it stays a statement.
    others: BTreeSet<String>,
    /// Float locals nothing takes the address of.
    floats: BTreeSet<String>,
    /// Those with a slot's name, stored like memory.
    frame: BTreeSet<String>,
}

/// The items a statement stands for: `a = b = v;` is two.
fn items(s: &S, names: &Names) -> Option<Vec<Item>> {
    let S::Expr(e) = s else { return None };
    let mut out = vec![];
    let mut at = e;
    let mut targets = vec![];
    loop {
        match at {
            E::Asg("=", a, b) => {
                targets.push((**a).clone());
                at = b;
            }
            E::Asg(op, a, b) if targets.is_empty() => {
                let op = ["+", "-", "*", "/"].into_iter().find(|o| format!("{o}=") == *op)?;
                targets.push((**a).clone());
                let value = bin(op, (**a).clone(), (**b).clone());
                if !pure(b) || !pure(a) {
                    return None;
                }
                return Some(vec![Item { place: target(a, names)?, to: (**a).clone(), value, chain: vec![] }]);
            }
            _ => break,
        }
    }
    if targets.is_empty() || !pure(at) {
        return None;
    }
    for t in targets.iter().rev() {
        if !pure(t) {
            return None;
        }
        let to = target(t, names)?;
        match (out.last_mut(), to) {
            (Some(Item { place: Some(_), chain, .. }), Some(p)) => chain.push((t.clone(), p)),
            // `m = (x = v);` stores what the local got
            (Some(Item { place: None, to: E::Id(n), .. }), to) => {
                let value = E::Id(n.clone());
                out.push(Item { place: to, to: t.clone(), value, chain: vec![] });
            }
            (_, to) => out.push(Item { place: to, to: t.clone(), value: at.clone(), chain: vec![] }),
        }
    }
    Some(out)
}

fn target(e: &E, names: &Names) -> Option<Option<Place>> {
    if let E::Id(n) = e {
        if names.others.contains(n) || names.floats.contains(n) && !names.frame.contains(n) {
            return Some(None);
        }
    }
    place(e, &names.frame).map(Some)
}

/// The places a value reads, outermost first; and the locals.
fn reads(e: &E, names: &Names, places: &mut Vec<Place>, locals: &mut BTreeSet<String>) {
    if let Some(p) = place(e, &names.frame) {
        places.push(p);
    }
    if let E::Id(n) = e {
        locals.insert(n.clone());
    }
    for k in kids(e) {
        reads(k, names, places, locals);
    }
}

/// Whether writing one place changes what reading the other gives.
fn meets(a: &Place, b: &Place) -> bool {
    a == b
}

/// Whether two of the run's records are one by the function's own text: a pointer set from the other, or from inside
/// it. Their members may then be the same memory, and the order the draft has is the only one known to be right.
fn shared(run: &[Item], names: &Names, text: &str) -> bool {
    let mut roots = BTreeSet::new();
    for i in run {
        let mut places = vec![];
        reads(&i.value, names, &mut places, &mut BTreeSet::new());
        places.extend(i.place.clone());
        places.extend(i.chain.iter().map(|c| c.1.clone()));
        // (a global named alone is the variable itself, not something reached through it)
        for p in places.iter().filter(|p| p.base.ends_with("->") || p.base.ends_with('.')) {
            let root: String = p.base.chars().skip_while(|c| !c.is_ascii_alphabetic() && *c != '_').take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if !root.is_empty() && root != "sp" {
                roots.insert(root);
            }
        }
    }
    let text: Vec<char> = text.chars().collect();
    let cast = r"(?:\([^()]*\*[^()]*\)\s*)*\(*\s*";
    roots.iter().any(|a| {
        roots.iter().any(|b| {
            // `a = &b->m` is inside b; `a = b->m` is a pointer b holds, not b
            a != b && [format!(r"(?&)\s*{b}\b"), format!(r"{b}\b(?!\s*(?:->|\.|\[))")].iter().any(|of| re(&format!(r"(?<![\w.>]){a}\s*=(?!=)\s*{cast}{of}")).search(&text, 0).is_some())
        })
    })
}

/// The value with every known local replaced.
fn filled(e: E, env: &BTreeMap<String, E>) -> E {
    match e {
        E::Id(n) => env.get(&n).cloned().unwrap_or(E::Id(n)),
        // the address of a member is no read of it, but a pointer in it may be known
        e => map_kids(e, &mut |k| filled(k, env)),
    }
}

/// The shape of a value: its text with the members it reads left open.
fn shape(e: &E, names: &Names) -> String {
    match place(e, &names.frame) {
        Some(p) => format!("{}#", p.base),
        None => match e {
            E::Bin(op, a, b) => format!("({}{op}{})", shape(a, names), shape(b, names)),
            E::Un(op, a) => format!("{op}({})", shape(a, names)),
            E::Cast(t, a) => format!("[{}]{}", t.base, shape(a, names)),
            E::Call(f, args) => format!("{}({})", show(f), args.iter().map(|a| shape(a, names)).collect::<Vec<_>>().join(",")),
            _ => show(e),
        },
    }
}

/// The shape with the operands of every sum and product in one order.
fn loose(e: &E, names: &Names) -> String {
    match e {
        E::Bin(op @ ("+" | "*"), a, b) if place(e, &names.frame).is_none() => {
            let (a, b) = (loose(a, names), loose(b, names));
            if a <= b { format!("({a}{op}{b})") } else { format!("({b}{op}{a})") }
        }
        E::Bin(op, a, b) => format!("({}{op}{})", loose(a, names), loose(b, names)),
        E::Cast(t, a) if place(e, &names.frame).is_none() => format!("[{}]{}", t.base, loose(a, names)),
        _ => shape(e, names),
    }
}

/// The value with its operands in the order `model` has them.
fn like(e: &E, model: &E, names: &Names) -> E {
    match (e, model) {
        (E::Bin(op, a, b), E::Bin(other, c, d)) if op == other => {
            let turned = matches!(*op, "+" | "*") && loose(a, names) != loose(c, names) && loose(a, names) == loose(d, names);
            let (a, b) = if turned { (b, a) } else { (a, b) };
            E::Bin(op, Box::new(like(a, c, names)), Box::new(like(b, d, names)))
        }
        (E::Cast(t, a), E::Cast(_, c)) => E::Cast(t.clone(), Box::new(like(a, c, names))),
        _ => e.clone(),
    }
}

/// The run with its temporaries put back. `homes`: a temporary stored to a member is that member from then on.
/// `outside` are the locals something else reads.
fn folded(run: &[Item], names: &Names, outside: &BTreeSet<String>, homes: bool) -> Option<Vec<Item>> {
    let mut keep: BTreeSet<String> = names.others.clone();
    'again: loop {
        let mut env: BTreeMap<String, E> = BTreeMap::new();
        let mut from: BTreeMap<String, Vec<Place>> = BTreeMap::new();
        let mut out: Vec<Item> = vec![];
        let mut stored: BTreeMap<String, usize> = BTreeMap::new();
        for item in run {
            // what this statement reads has to be what the temporaries held
            let value = filled(item.value.clone(), &env);
            let to = match &item.to {
                E::Id(_) => item.to.clone(),
                e => filled(e.clone(), &env),
            };
            match (&item.place, &item.to) {
                (None, E::Id(n)) => {
                    if keep.contains(n) {
                        // a temporary that was made with its old value
                        let at = run.iter().position(|i| std::ptr::eq(i, item)).unwrap_or(0);
                        let old = env.iter().find(|(t, v)| {
                            let (mut made, mut later) = (false, outside.contains(*t));
                            walk(v, &mut |x| made |= matches!(x, E::Id(m) if m == n));
                            run[at + 1..].iter().for_each(|i| walk(&i.value, &mut |x| later |= matches!(x, E::Id(m) if m == *t)));
                            made && later
                        });
                        if let Some((t, _)) = old {
                            keep.insert(t.clone());
                            continue 'again;
                        }
                        out.push(Item { to, value, place: None, chain: vec![] });
                        continue;
                    }
                    let (mut places, mut locals) = (vec![], BTreeSet::new());
                    reads(&value, names, &mut places, &mut locals);
                    // a local read with its value from before the run, and set in it: it stays, so what was made with the
                    // old value is told from what is made with the new one
                    let before: Vec<String> = locals.into_iter().filter(|l| names.floats.contains(l) && !keep.contains(l) && run.iter().any(|i| i.place.is_none() && matches!(&i.to, E::Id(m) if m == l))).collect();
                    if !before.is_empty() {
                        keep.extend(before);
                        continue 'again;
                    }
                    env.insert(n.clone(), value);
                    stored.remove(n);
                    from.insert(n.clone(), places);
                }
                (Some(first), _) => {
                    let mut changed = vec![first.clone()];
                    changed.extend(item.chain.iter().map(|c| c.1.clone()));
                    // a temporary whose value reads this place stops being that value here
                    let stale: Vec<String> = from.iter().filter(|(_, ps)| ps.iter().any(|q| changed.iter().any(|p| meets(p, q)))).map(|(n, _)| n.clone()).collect();
                    for n in stale {
                        let mut later = false;
                        let at = run.iter().position(|i| std::ptr::eq(i, item)).unwrap_or(0);
                        for i in &run[at + 1..] {
                            let mut hit = false;
                            walk(&i.value, &mut |x| hit |= matches!(x, E::Id(m) if *m == n));
                            if hit {
                                later = true;
                                break;
                            }
                            if i.place.is_none() && matches!(&i.to, E::Id(m) if *m == n) {
                                break;
                            }
                        }
                        let here = matches!(&item.value, E::Id(m) if *m == n);
                        let ends = outside.contains(&n) && !run[at + 1..].iter().any(|i| i.place.is_none() && matches!(&i.to, E::Id(m) if *m == n));
                        if (later || ends) && !(here && homes) {
                            keep.insert(n);
                            continue 'again;
                        }
                        env.remove(&n);
                        from.remove(&n);
                    }
                    // the same temporary stored once more is the same statement
                    if let E::Id(n) = &item.value {
                        if let Some(&at) = stored.get(n) {
                            let above: &Item = &out[at];
                            let mut one = above.clone();
                            one.chain.push((to.clone(), first.clone()));
                            let still = !out[at + 1..].iter().any(|i| bound(&one, i, names) && !bound(above, i, names));
                            if still && env.contains_key(n) {
                                out[at] = one;
                                continue;
                            }
                        }
                        if env.contains_key(n) {
                            stored.insert(n.clone(), out.len());
                        }
                    }
                    if let (E::Id(n), true) = (&item.value, homes) {
                        let plain = matches!(env.get(n), Some(E::Flt(_) | E::Num(..)));
                        if names.floats.contains(n) && !keep.contains(n) && !plain && run.iter().any(|i| i.place.is_none() && matches!(&i.to, E::Id(m) if m == n)) {
                            env.insert(n.clone(), to.clone());
                            from.insert(n.clone(), vec![first.clone()]);
                        }
                    }
                    out.push(Item { to, value, place: item.place.clone(), chain: item.chain.clone() });
                }
                _ => return None,
            }
        }
        for (n, v) in &env {
            if outside.contains(n) {
                out.push(Item { to: E::Id(n.clone()), value: v.clone(), place: None, chain: vec![] });
            }
        }
        // temporaries put into each other can grow without end
        let mut size = 0;
        for i in &out {
            walk(&i.value, &mut |_| size += 1);
        }
        return (size < 3000).then_some(out);
    }
}

/// Every chain with its targets in one order, the lowest member outermost or innermost: the order a draft gives them is
/// the one their stores were scheduled in.
fn chained(run: &mut [Item], outermost: bool) {
    for i in run.iter_mut().filter(|i| !i.chain.is_empty()) {
        let Some(first) = i.place.take() else { continue };
        let mut all = std::mem::take(&mut i.chain);
        all.push((i.to.clone(), first));
        all.sort_by(|a, b| a.1.cmp(&b.1));
        if outermost {
            all.reverse();
        }
        let (to, at) = all.remove(0);
        i.to = to;
        i.place = Some(at);
        i.chain = all;
    }
}

/// The boxes among the vectors: two whose values differ in one sign, `lo.c = p.c - r` and `hi.c = p.c + r`, with the
/// components of both together.
fn boxes(run: &[Item], groups: &[Vec<usize>], names: &Names) -> Option<Vec<Vec<usize>>> {
    let text = |g: &Vec<usize>| shape(&run[g[0]].value, names);
    let mut out: Vec<Vec<usize>> = vec![];
    let mut used = vec![false; groups.len()];
    for a in 0..groups.len() {
        if used[a] {
            continue;
        }
        used[a] = true;
        let twin = (0..groups.len()).find(|&b| !used[b] && groups[b].len() == groups[a].len() && groups[a].len() == 3 && {
            let (x, y) = (text(&groups[a]), text(&groups[b]));
            x != y && x.replace('+', "-") == y.replace('+', "-")
        });
        match twin {
            Some(b) => {
                used[b] = true;
                let (lo, hi) = if run[groups[a][0]].place <= run[groups[b][0]].place { (a, b) } else { (b, a) };
                out.push(groups[lo].iter().zip(&groups[hi]).flat_map(|(x, y)| [*x, *y]).collect());
            }
            None => out.push(groups[a].clone()),
        }
    }
    (out.len() < groups.len()).then_some(out)
}

/// Whether `b` has to stay below `a`.
fn bound(a: &Item, b: &Item, names: &Names) -> bool {
    let writes = |i: &Item| -> (Vec<Place>, Option<String>) {
        let local = if let (None, E::Id(n)) = (&i.place, &i.to) { Some(n.clone()) } else { None };
        (i.place.iter().chain(i.chain.iter().map(|c| &c.1)).cloned().collect(), local)
    };
    let sees = |i: &Item, w: &(Vec<Place>, Option<String>)| {
        let (mut places, mut locals) = (vec![], BTreeSet::new());
        reads(&i.value, names, &mut places, &mut locals);
        for k in std::iter::once(&i.to).chain(i.chain.iter().map(|c| &c.0)).flat_map(kids) {
            reads(k, names, &mut places, &mut locals);
        }
        w.0.iter().any(|p| places.iter().any(|q| meets(p, q))) || w.1.as_ref().is_some_and(|n| locals.contains(n))
    };
    let (wa, wb) = (writes(a), writes(b));
    let same = wa.1.is_some() && wa.1 == wb.1 || wa.0.iter().any(|p| wb.0.contains(p));
    same || sees(b, &wa) || sees(a, &wb)
}

/// The vectors of a run: the indexes of their statements, a component each.
fn vectors(run: &[Item], names: &Names) -> Vec<Vec<usize>> {
    let mut kinds: BTreeMap<(String, usize, String), Vec<(i64, usize)>> = BTreeMap::new();
    let mut nth: BTreeMap<Place, usize> = BTreeMap::new();
    // the locals of a vector have a name a component
    let set: BTreeSet<&String> = run.iter().filter(|i| i.place.is_none()).filter_map(|i| if let E::Id(n) = &i.to { Some(n) } else { None }).filter(|n| names.floats.contains(*n)).collect();
    fn hidden(e: E, set: &BTreeSet<&String>) -> E {
        match e {
            E::Id(n) if set.contains(&n) => E::Id("~".into()),
            e => map_kids(e, &mut |k| hidden(k, set)),
        }
    }
    let mut locals: BTreeMap<String, Vec<(i64, usize)>> = BTreeMap::new();
    for (k, i) in run.iter().enumerate() {
        let value = hidden(i.value.clone(), &set);
        let Some(p) = &i.place else {
            let mut places = vec![];
            reads(&i.value, names, &mut places, &mut BTreeSet::new());
            if let (E::Id(n), Some(p)) = (&i.to, places.first()) {
                if names.floats.contains(n) {
                    locals.entry(loose(&value, names)).or_default().push((p.at, k));
                }
            }
            continue;
        };
        let n = nth.entry(p.clone()).or_insert(0);
        kinds.entry((p.base.clone(), *n, format!("{} {}", i.chain.iter().map(|c| c.1.base.as_str()).collect::<Vec<_>>().join(" "), loose(&value, names)))).or_default().push((p.at, k));
        *n += 1;
    }
    let mut out = vec![];
    for mut list in locals.into_values().filter(|l| l.len() == 3) {
        list.sort();
        let step = list[1].0 - list[0].0;
        if (step == 4 || step == 8) && list[2].0 - list[1].0 == step {
            out.push(list.iter().map(|x| x.1).collect::<Vec<usize>>());
        }
    }
    for mut list in kinds.into_values() {
        list.sort();
        let mut at = 0;
        while at + 1 < list.len() {
            let step = list[at + 1].0 - list[at].0;
            let mut end = at + 1;
            if step == 4 || step == 8 {
                while end < list.len() && end - at < 3 && list[end].0 - list[end - 1].0 == step {
                    end += 1;
                }
            }
            // two members are a vector of two only when the run stores no neighbour of theirs
            let alone = |at: i64| !run.iter().any(|i| i.place.iter().any(|p| p.base == run[list[0].1].place.as_ref().unwrap().base && p.at == at));
            if end - at == 3 || end - at == 2 && alone(list[at].0 - step) && alone(list[end - 1].0 + step) {
                out.push(list[at..end].iter().map(|x| x.1).collect());
            }
            at = end;
        }
    }
    out.sort();
    out
}

/// The run's items as an order of its vectors and other statements; none when they wait for each other.
fn ordered(run: &[Item], groups: &[Vec<usize>], rank: &[usize], names: &Names) -> Option<Vec<usize>> {
    let mut nodes: Vec<(usize, Vec<usize>)> = groups.iter().zip(rank).map(|(g, r)| (*r, g.clone())).collect();
    for k in 0..run.len() {
        if !groups.iter().any(|g| g.contains(&k)) {
            nodes.push((k, vec![k]));
        }
    }
    nodes.sort();
    let after = |x: &Vec<usize>, y: &Vec<usize>| x.iter().any(|&b| y.iter().any(|&a| a < b && bound(&run[a], &run[b], names)));
    // what a vector reads has to be read before a later component of its own changes it
    for g in groups {
        for (n, &a) in g.iter().enumerate() {
            if g[n + 1..].iter().any(|&b| bound(&run[a.min(b)], &run[a.max(b)], names)) {
                return None;
            }
        }
    }
    let waits: Vec<Vec<usize>> = nodes.iter().enumerate().map(|(i, x)| (0..nodes.len()).filter(|&j| j != i && after(&x.1, &nodes[j].1)).collect()).collect();
    let mut done = vec![false; nodes.len()];
    let mut out = vec![];
    for _ in 0..nodes.len() {
        let next = (0..nodes.len()).find(|&i| !done[i] && waits[i].iter().all(|&j| done[j]))?;
        done[next] = true;
        out.extend(nodes[next].1.iter().copied());
    }
    Some(out)
}

/// Every order worth a try, by the place each vector takes.
fn ranks(groups: &[Vec<usize>], run: &[Item]) -> Vec<Vec<usize>> {
    let first: Vec<usize> = groups.iter().map(|g| *g.iter().min().unwrap()).collect();
    let mut out = vec![first.clone(), groups.iter().map(|g| *g.iter().max().unwrap()).collect()];
    let mut seats = first.clone();
    seats.sort();
    let seated = |order: &[usize]| {
        let mut r = vec![0; groups.len()];
        for (seat, &g) in order.iter().enumerate() {
            r[g] = seats[seat];
        }
        r
    };
    let mut by_member: Vec<usize> = (0..groups.len()).collect();
    by_member.sort_by_key(|&g| run[groups[g][0]].place.clone());
    out.push(seated(&by_member));
    if (2..=4).contains(&groups.len()) {
        let mut orders: Vec<Vec<usize>> = vec![vec![]];
        for _ in 0..groups.len() {
            orders = orders.iter().flat_map(|o| (0..groups.len()).filter(|g| !o.contains(g)).map(|g| [o.clone(), vec![g]].concat()).collect::<Vec<_>>()).collect();
        }
        out.extend(orders.iter().map(|o| seated(o)));
    }
    out
}

fn written(i: &Item) -> S {
    // `v.x = v.x + e` is the update
    if let E::Bin(op @ ("+" | "-" | "*" | "/"), a, b) = &i.value {
        if i.chain.is_empty() && show(a) == show(&i.to) {
            let op = match *op {
                "+" => "+=",
                "-" => "-=",
                "*" => "*=",
                _ => "/=",
            };
            return S::Expr(E::Asg(op, Box::new(i.to.clone()), b.clone()));
        }
    }
    let mut value = E::Asg("=", Box::new(i.to.clone()), Box::new(i.value.clone()));
    for (to, _) in &i.chain {
        value = E::Asg("=", Box::new(to.clone()), Box::new(value));
    }
    S::Expr(value)
}

/// One list's statements with fences and plain blocks opened.
fn opened(body: Vec<S>) -> Vec<S> {
    let mut out = vec![];
    for s in body {
        match s {
            S::Block(b) => out.extend(opened(b)),
            S::Do(b, E::Num(0, t)) => {
                let mut leaves = false;
                each(&b, &mut |x| leaves |= matches!(x, S::Break | S::Continue));
                if leaves {
                    out.push(S::Do(opened(b), E::Num(0, t)));
                } else {
                    out.extend(opened(b));
                }
            }
            S::If(E::Num(0, t), a, b) => {
                let mut entered = false;
                each(&a, &mut |x| entered |= matches!(x, S::Label(_) | S::Case(_) | S::Default));
                match entered {
                    true => out.push(S::If(E::Num(0, t), opened(a), opened(b))),
                    false => out.extend(opened(b)),
                }
            }
            S::If(c, a, b) => out.push(S::If(c, opened(a), opened(b))),
            S::Loop(b) => out.push(S::Loop(opened(b))),
            S::While(c, b) => out.push(S::While(c, opened(b))),
            S::Do(b, c) => out.push(S::Do(opened(b), c)),
            S::For(a, c, n, b) => out.push(S::For(a, c, n, opened(b))),
            S::Switch(c, b) => out.push(S::Switch(c, opened(b))),
            s => out.push(s),
        }
    }
    out
}

/// A local set once, after a run, to the element of a frame array the run stored, read from that element everywhere: the
/// array is the variable, the local only the register the draft saw it in. None when there is no such local.
fn read_back(body: &[S], arrays: &BTreeSet<String>, names: &Names) -> Option<Vec<S>> {
    let mut sets: BTreeMap<String, (usize, E)> = BTreeMap::new();
    let mut stores: BTreeMap<String, usize> = BTreeMap::new();
    let mut lists: Vec<&[S]> = vec![body];
    each(body, &mut |s| lists.extend(super::c_tree::bodies(s).into_iter().map(|b| b.as_slice())));
    each_expr(body, &mut |e| {
        if let E::Asg(op, a, v) = e {
            match &**a {
                E::Id(n) if names.floats.contains(n) => {
                    let set = sets.entry(n.clone()).or_insert((0, (**v).clone()));
                    set.0 += 1 + usize::from(*op != "=");
                }
                to => *stores.entry(show(to)).or_insert(0) += 1,
            }
        }
    });
    let mut out = body.to_vec();
    let mut any = false;
    for (n, (times, value)) in sets {
        let E::Index(a, k) = &value else { continue };
        if times != 1 || !matches!((&**a, &**k), (E::Id(x), E::Num(..)) if arrays.contains(x)) {
            continue;
        }
        // every store of the element stands above the copy, in its list
        let text = show(&value);
        let line = asg(E::Id(n.clone()), value.clone());
        let Some(list) = lists.iter().find(|l| l.contains(&line)) else { continue };
        let above = list.iter().take_while(|s| **s != line).filter(|s| matches!(s, S::Expr(E::Asg(_, to, _)) if show(to) == text)).count();
        if Some(&above) != stores.get(&text) {
            continue;
        }
        fn without(b: &mut Vec<S>, line: &S) {
            b.retain(|s| s != line);
            b.iter_mut().for_each(|s| super::c_tree::bodies_mut(s).into_iter().for_each(|b| without(b, line)));
        }
        without(&mut out, &line);
        super::c_tree::map_body(&mut out, &mut |e| super::c_tree::subst(e, &n, &value));
        any = true;
    }
    any.then_some(out)
}

/// The labels nothing jumps to, taken out.
fn unlabelled(body: &mut Vec<S>, jumps: &BTreeSet<String>) {
    body.retain(|s| !matches!(s, S::Label(l) if !jumps.contains(l)));
    for s in body {
        for b in super::c_tree::bodies_mut(s) {
            unlabelled(b, jumps);
        }
    }
}

/// The declarations at the top, each with its value set where it stood; none when two share a name.
fn lifted(body: Vec<S>, decls: &mut Vec<Var>) -> Option<Vec<S>> {
    let mut out = vec![];
    for mut s in body {
        if let S::Decl(vars) = s {
            for mut v in vars {
                if decls.iter().any(|d| d.name == v.name) {
                    return None;
                }
                if v.storage != "static" && !v.ty.quals.contains("const") {
                    if v.init.is_some() && !matches!(v.init, Some(E::Init(_))) && v.ty.dims.is_empty() {
                        out.push(asg(E::Id(v.name.clone()), v.init.take()?));
                    }
                }
                decls.push(v);
            }
            continue;
        }
        for b in super::c_tree::bodies_mut(&mut s) {
            *b = lifted(std::mem::take(b), decls)?;
        }
        out.push(s);
    }
    Some(out)
}

/// The paths of the runs: where a list is, and which of its statements.
fn runs(body: &[S], names: &Names, path: &mut Vec<(usize, usize)>, out: &mut Vec<(Vec<(usize, usize)>, usize, usize)>) {
    let mut start = None;
    for k in 0..=body.len() {
        let simple = k < body.len() && items(&body[k], names).is_some();
        match (start, simple) {
            (None, true) => start = Some(k),
            (Some(s), false) => {
                if k - s >= 4 {
                    out.push((path.clone(), s, k));
                }
                start = None;
            }
            _ => {}
        }
        if k < body.len() {
            for (n, b) in super::c_tree::bodies(&body[k]).into_iter().enumerate() {
                path.push((k, n));
                runs(b, names, path, out);
                path.pop();
            }
        }
    }
}

fn list_at<'a>(body: &'a mut Vec<S>, path: &[(usize, usize)]) -> &'a mut Vec<S> {
    let mut at = body;
    for (k, n) in path {
        at = super::c_tree::bodies_mut(&mut at[*k]).into_iter().nth(*n).unwrap();
    }
    at
}

fn mentions(body: &[S], name: &str) -> usize {
    let mut n = 0;
    each_expr(body, &mut |e| walk_count(e, name, &mut n));
    n
}

fn walk_count(e: &E, name: &str, n: &mut usize) {
    if matches!(e, E::Id(m) if m == name) {
        *n += 1;
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    keeping(source, name, header, &BTreeSet::new())
}

/// The same with the float locals in `keep` staying what they are, statements of their own: a factor that several components share.
pub fn keeping(source: &[char], name: &[char], header: &[char], keep: &BTreeSet<String>) -> Vec<(Text, Text)> {
    // the reader takes no compiler builtins; as plain names the calls are carried along
    let text: String = source.iter().collect();
    if !text.contains("__builtin_") {
        return grouped(source, name, header, keep);
    }
    let out = grouped(&cs(&text.replace("__builtin_", "builtin__")), name, header, keep);
    out.into_iter().map(|(f, t)| (f, cs(&t.iter().collect::<String>().replace("builtin__", "__builtin_")))).collect()
}

fn grouped(source: &[char], name: &[char], header: &[char], keep: &BTreeSet<String>) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut decls = vec![];
    let Some(body) = lifted(func.body.clone(), &mut decls) else { return vec![] };
    let mut raw = false;
    each(&body, &mut |s| raw |= matches!(s, S::Raw(_)));
    if raw {
        return vec![];
    }
    let mut body = opened(body);
    let mut jumps = BTreeSet::new();
    each(&body, &mut |s| {
        if let S::Goto(l) = s {
            jumps.insert(l.clone());
        }
    });
    unlabelled(&mut body, &jumps);
    let mut taken = BTreeSet::new();
    each_expr(&body, &mut |e| {
        if let E::Un("&", a) = e {
            if let E::Id(n) = &**a {
                taken.insert(n.clone());
            }
        }
    });
    let floats: BTreeSet<String> = decls.iter().filter(|v| !keep.contains(&v.name) && unit.plain(&v.ty).is_float() && v.ty.dims.is_empty() && v.ty.ptr == 0 && !v.ty.quals.contains("volatile") && v.storage != "static" && !taken.contains(&v.name)).map(|v| v.name.clone()).collect();
    let frame = floats.iter().filter(|n| slot(n)).cloned().chain(decls.iter().filter(|v| slot(&v.name) && taken.contains(&v.name) && v.ty.dims.is_empty()).map(|v| v.name.clone())).collect();
    let others = decls.iter().filter(|v| v.ty.dims.is_empty() && !floats.contains(&v.name) && !taken.contains(&v.name) && !v.ty.quals.contains("volatile") && v.storage != "static" && (keep.contains(&v.name) || v.ty.ptr > 0 || unit.size(&v.ty).is_some_and(|s| s <= 4) && unit.record(&v.ty).is_none())).map(|v| v.name.clone()).collect();
    let names = Names { floats, frame, others };
    let arrays: BTreeSet<String> = decls.iter().filter(|v| !v.ty.dims.is_empty() && v.ty.ptr == 0 && v.storage != "static").map(|v| v.name.clone()).collect();
    let mut found = vec![];
    runs(&body, &names, &mut vec![], &mut found);
    let mut out: Vec<(Text, Text)> = vec![];
    let before = printed(source, &func, &decls, &body);
    for homes in [true, false] {
        // each run's choices, then every run's nth choice together
        let mut choices: Vec<(usize, Vec<Vec<S>>)> = vec![];
        let mut vector = false;
        for (at, (path, s, e)) in found.iter().enumerate() {
            let mut copy = body.clone();
            let list = list_at(&mut copy, path);
            let run: Vec<Item> = list[*s..*e].iter().filter_map(|x| items(x, &names)).flatten().collect();
            let inner = list[*s..*e].to_vec();
            let in_loop = {
                let mut at = &body;
                let mut hit = false;
                for (k, n) in path {
                    hit |= matches!(at[*k], S::Loop(_) | S::While(..) | S::Do(..) | S::For(..));
                    at = super::c_tree::bodies(&at[*k]).into_iter().nth(*n).unwrap();
                }
                hit
            };
            let outside: BTreeSet<String> = names.floats.iter().filter(|n| {
                let here = mentions(&inner, n);
                here > 0 && mentions(&body, n) > here || in_loop && first_read(&run, n)
            }).cloned().collect();
            if shared(&run, &names, &source.iter().collect::<String>()) {
                continue;
            }
            let Some(run) = folded(&run, &names, &outside, homes) else { continue };
            let mut lists: Vec<Vec<S>> = vec![];
            for outermost in [true, false] {
                let mut run = run.clone();
                chained(&mut run, outermost);
                let mut groups = vectors(&run, &names);
                groups.retain(|g| ordered(&run, std::slice::from_ref(g), &[g[0]], &names).is_some());
                if !groups.iter().any(|g| g.len() == 3) {
                    // no vector here: only its temporaries go, beside a run that has one
                    let list: Vec<S> = run.iter().map(written).collect();
                    if list != inner && !lists.contains(&list) {
                        lists.push(list);
                    }
                    continue;
                }
                vector = true;
                // components spelled with their operands in different orders: all as the last one, or as the first one
                let mixed = |run: &[Item]| groups.iter().any(|g| g.iter().any(|&k| shape(&run[k].value, &names) != shape(&run[g[0]].value, &names)));
                let models: &[usize] = if mixed(&run) { &[1, 0] } else { &[0] };
                for &model in models {
                let mut run = run.clone();
                for g in &groups {
                    let model = run[g[model * (g.len() - 1)]].value.clone();
                    for &k in g {
                        run[k].value = like(&run[k].value, &model, &names);
                    }
                }
                for groups in std::iter::once(groups.clone()).chain(boxes(&run, &groups, &names)) {
                    for rank in ranks(&groups, &run) {
                        let Some(order) = ordered(&run, &groups, &rank, &names) else { continue };
                        let list: Vec<S> = order.iter().map(|&k| written(&run[k])).collect();
                        if !lists.contains(&list) {
                            lists.push(list);
                        }
                    }
                }
                }
                if run.iter().all(|i| i.chain.is_empty()) {
                    break;
                }
            }
            if !lists.is_empty() {
                choices.push((at, lists));
            }
        }
        if !vector {
            continue;
        }
        let most = choices.iter().map(|c| c.1.len()).max().unwrap_or(0);
        let mut emit = |picks: Vec<(usize, &Vec<S>)>| {
            let mut copy = body.clone();
            // from the last run up, so the earlier places hold
            let mut picks = picks;
            picks.sort_by_key(|p| std::cmp::Reverse((found[p.0].0.clone(), found[p.0].1)));
            for (at, list) in picks {
                let (path, s, e) = &found[at];
                let old = list_at(&mut copy, path);
                let grown = list.len() as i64 - (*e - *s) as i64;
                old.splice(*s..*e, list.iter().cloned());
                // keep the later statements of an outer list where their paths say they are
                if grown < 0 {
                    old.extend(std::iter::empty());
                }
            }
            if let Some(copy) = read_back(&copy, &arrays, &names) {
                let text = printed(source, &func, &decls, &copy);
                if !out.iter().any(|o| o.1 == text) {
                    out.push((cs(FAMILY), text));
                }
            }
            let text = printed(source, &func, &decls, &copy);
            if text != before && !out.iter().any(|o| o.1 == text) {
                out.push((cs(FAMILY), text));
            }
        };
        for n in 0..most.min(LIMIT) {
            emit(choices.iter().map(|(at, lists)| (*at, &lists[n.min(lists.len() - 1)])).collect());
        }
        if choices.len() > 1 {
            for (at, lists) in choices.iter().take(6) {
                emit(vec![(*at, &lists[0])]);
            }
        }
    }
    out.truncate(LIMIT * 2);
    out
}

/// Whether a run reads the local before it sets it.
fn first_read(run: &[Item], name: &str) -> bool {
    for i in run {
        let mut hit = false;
        walk(&i.value, &mut |x| hit |= matches!(x, E::Id(m) if m == name));
        if hit {
            return true;
        }
        if i.place.is_none() && matches!(&i.to, E::Id(m) if m == name) {
            return false;
        }
    }
    false
}

/// The source with the function's body as given, locals nothing names left out.
fn printed(source: &[char], func: &Func, decls: &[Var], body: &[S]) -> Text {
    let mut used = BTreeSet::new();
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            used.insert(n.clone());
        }
    });
    // `#define sp ((char *) sp_buf - 0x10)`: the array is named by the macro alone
    for m in finditer(&super::pattern_repairs::re_m(r"^[ \t]*#[ \t]*define[^\n]*"), source, 0, source.len()) {
        let (from, to) = span(&m, 0);
        used.extend(finditer(&re(r"[A-Za-z_]\w*"), source, from, to).iter().map(|w| source[span(w, 0).0..span(w, 0).1].iter().collect::<String>()));
    }
    let kept: Vec<Var> = decls.iter().filter(|v| used.contains(&v.name)).cloned().collect();
    let mut text = String::new();
    if !kept.is_empty() {
        print(&[S::Decl(kept)], 1, &mut text);
        text.push('\n');
    }
    print(body, 1, &mut text);
    let opening = (func.start..func.end).find(|&k| source[k] == '{').unwrap_or(func.start);
    // a `volatile` a search put on a record's float member keeps its statements where they were
    let volatile = finditer(&re(r"\bvolatile (?=(?:f32|f64|float|double) \w+;)"), source, 0, opening);
    let mut out = edit(&source[..=opening], &volatile.iter().map(|m| (span(m, 0).0, span(m, 0).1, vec![])).collect::<Vec<_>>());
    out.push('\n');
    out.extend(text.chars());
    out.push('}');
    out.extend_from_slice(&source[func.end..]);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "component_statement_groups.variants" {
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

    const TWO: &str = "typedef struct { f32 x, y, z; } V;\ntypedef struct { V a; V b; V mid; V dir; f32 k; } R;\nvoid f(R *r) {\n    f32 t;\n    f32 u;\n\n    t = r->b.x;\n    r->dir.x = t - r->a.x;\n    u = t * 0.5f;\n    r->mid.y = r->a.y + r->b.y * 0.5f;\n    r->dir.z = r->b.z - r->a.z;\n    r->mid.x = r->a.x + u;\n    r->dir.y = r->b.y - r->a.y;\n    r->mid.z = r->a.z + r->b.z * 0.5f;\n    g(r);\n}\n";

    #[test]
    fn an_array_only_a_macro_names_keeps_its_declaration() {
        let source = format!("#define sp ((char *) sp_buf - 0x10)\n{}", TWO.replacen("    f32 t;\n", "    char sp_buf[16];\n    f32 t;\n", 1).replace("g(r);", "g(sp + 0x10);"));
        let out = all(&source);
        assert!(!out.is_empty() && out.iter().all(|t| t.contains("char sp_buf[16];") && !t.contains("f32 t;")), "{out:#?}");
    }

    #[test]
    fn two_vectors_come_back_whole_in_either_order() {
        let out = all(TWO);
        let mid = "    r->mid.x = r->a.x + r->b.x * 0.5f;\n    r->mid.y = r->a.y + r->b.y * 0.5f;\n    r->mid.z = r->a.z + r->b.z * 0.5f;\n";
        let dir = "    r->dir.x = r->b.x - r->a.x;\n    r->dir.y = r->b.y - r->a.y;\n    r->dir.z = r->b.z - r->a.z;\n";
        assert!(out.iter().any(|t| t.contains(&format!("{mid}{dir}    g(r);"))), "{out:#?}");
        assert!(out.iter().any(|t| t.contains(&format!("{dir}{mid}    g(r);"))), "{out:#?}");
        assert!(out.iter().all(|t| !t.contains("f32 t;")));
    }

    #[test]
    fn a_vector_stays_below_what_it_reads() {
        let out = all(&TWO.replace("r->a.x + u", "r->dir.x + u").replace("r->a.y + r->b.y", "r->dir.y + r->b.y").replace("r->a.z + r->b.z", "r->dir.z + r->b.z"));
        // mid.y was computed before dir.y was stored: the draft says so, and a group would change it
        assert!(out.iter().all(|t| t.find("r->mid.y =").unwrap() < t.find("r->dir.y =").unwrap()), "{out:#?}");
    }

    #[test]
    fn records_that_share_memory_keep_their_order() {
        let source = |set: &str| TWO.replacen("    f32 t;\n", &format!("    f32 t;\n    V *s;\n{set}"), 1).replace("r->dir.", "s->");
        assert!(!all(&source("    s = q;\n")).is_empty());
        assert!(all(&source("    s = &r->mid;\n")).is_empty());
        assert!(!all(&TWO.replace("g(r);", "D_1 = r;\n    g(r);")).is_empty());
    }

    #[test]
    fn a_temporary_read_later_is_set_after_the_run() {
        let out = all(&TWO.replace("g(r);", "h(t);"));
        assert!(!out.is_empty() && out.iter().all(|t| t.contains("    t = r->b.x;\n")), "{out:#?}");
    }

    #[test]
    fn a_value_stored_twice_is_one_chain_and_boxes_go_component_by_component() {
        let source = "typedef struct { f32 m0; f32 m4; f32 m8; f32 mC; volatile f32 m10; f32 m14; f32 m18; f32 m1C; f32 m20; f32 m24; f32 m28; f32 m2C; } R;\ntypedef struct { f32 x, y, z; } V;\nvoid f(R *r, V *p, f32 k) {\n    f32 t;\n    f32 u;\n    f32 w;\n    t = p->x;\n    r->m0 = t;\n    r->mC = t;\n    u = p->y;\n    r->m10 = u;\n    r->m4 = u;\n    w = p->z;\n    r->m8 = w;\n    r->m14 = w;\n    r->m18 = p->x - k;\n    r->m24 = p->x + k;\n    r->m1C = p->y - k;\n    r->m20 = p->z - k;\n    r->m28 = p->y + k;\n    r->m2C = p->z + k;\n}\n";
        let out = all(source);
        assert!(out.iter().all(|t| !t.contains("volatile")));
        assert!(out.iter().any(|t| t.contains("    r->m0 = r->mC = p->x;\n    r->m4 = r->m10 = p->y;\n    r->m8 = r->m14 = p->z;\n    r->m18 = p->x - k;\n    r->m24 = p->x + k;\n    r->m1C = p->y - k;\n    r->m28 = p->y + k;\n")), "{out:#?}");
    }

    #[test]
    fn a_copy_kept_after_the_run_is_read_from_the_frame_vector() {
        let source = "typedef struct { f32 x, y, z; } V;\nvoid f(V *p, V *q) {\n    f32 v[3];\n    f32 t;\n    f32 u;\n    t = p->x + q->x;\n    u = p->y + q->y;\n    v[0] = t;\n    v[2] = p->z + q->z;\n    v[1] = u;\n    if (t < u) {\n        g(v);\n    }\n}\n";
        let out = all(source);
        assert!(out.iter().any(|t| t.contains("    v[0] = p->x + q->x;\n    v[1] = p->y + q->y;\n    v[2] = p->z + q->z;\n    if (v[0] < v[1]) {") && !t.contains("f32 t;")), "{out:#?}");
    }
}
