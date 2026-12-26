//! Reads and stores at a byte offset of `row * SIZE` from one or several address-named symbols, `*(s32 *) ((u8 *) D_X + o)`
//! with `o = frame * 0x70`, as the arrays the game declared: symbols less than one row apart are the members of one record,
//! `T[frame].unk10`, and a symbol whose rows are as wide as what is read is a plain array, `T[frame]`.
//!
//! m2c writes one `extern char D_X[]` for each member's address and shares the row's offset in a local. Subscripts give the
//! compiler the row's address to work out at each statement, with the offset as cse's own pseudo, so its registers and the
//! order of the address constants are others. All tables of the function change in one child: a half-typed one keeps the
//! shared offsets alive and scores worse than either.
//!
//! What each offset holds is followed through the statements (it may be set again for another row), as are pointers to one
//! element (`p = o + (u8 *) &D_X; .. *p`). `indexed_symbol_records` and `cast_offset_records` do one table whose offsets
//! are written out or set once, over the text.
//!
//! Case: KMC GCC 2.7.2 -O2, a 176-instruction N64 task set-up, 21 symbols of one 0x70-byte record and six word tables:
//! 13386 -> 2425 -> 0 with `indexed_store_element_record`, from the match written with byte offsets.
use super::c_tree::{bodies_mut, each, each_expr, id, map_kids, read, rewritten, walk, Ty, Unit, Var, E, S};
use super::loop_tree::pure;
use super::{cs, scaffolded_loops_plain, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "symbol_columns_record_array";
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
type Env = BTreeMap<String, E>;

/// `symbol + offset + row * stride`, any part of it absent.
#[derive(Clone, Default)]
struct Place {
    symbol: Option<String>,
    offset: i64,
    row: Option<(E, i64)>,
}

/// What one table is written as: the symbol its rows start at, where in a row this symbol stands, and its members.
#[derive(Clone)]
struct Column {
    base: String,
    at: i64,
    stride: i64,
}

#[derive(Default)]
struct Plan {
    columns: BTreeMap<String, Column>,
    /// By the base symbol: the members, or a plain array's one.
    members: BTreeMap<String, BTreeMap<i64, Ty>>,
}

struct Use {
    symbol: String,
    offset: i64,
    stride: i64,
    ty: Option<Ty>,
}

struct Walker<'a> {
    unit: &'a Unit,
    locals: BTreeMap<String, Ty>,
    plan: Option<&'a Plan>,
    uses: Vec<Use>,
}

fn assigned(body: &[S], locals: &BTreeMap<String, Ty>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    each_expr(body, &mut |e| if let Some(n) = target(e, locals) { out.insert(n); });
    out
}

/// The name an expression sets or steps, or the local whose address it gives away.
fn target(e: &E, locals: &BTreeMap<String, Ty>) -> Option<String> {
    match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("&" | "++" | "--", a) => match &**a {
            E::Id(n) => (locals.contains_key(n) || !matches!(e, E::Un("&", _))).then(|| n.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn kill(env: &mut Env, names: &BTreeSet<String>) {
    env.retain(|n, value| {
        let mut keep = !names.contains(n);
        walk(value, &mut |e| if let E::Id(m) = e { keep &= !names.contains(m) });
        keep
    });
}

impl Walker<'_> {
    fn global(&self, n: &str) -> Option<&Ty> {
        self.unit.globals.get(n).filter(|_| !self.locals.contains_key(n))
    }

    /// The pointer type of an address expression, where it is written.
    fn pointer(&self, e: &E) -> Option<Ty> {
        match e {
            E::Cast(t, _) => (t.ptr > 0).then(|| t.clone()),
            E::Id(n) => match self.locals.get(n) {
                Some(t) => (t.ptr > 0 && t.dims.is_empty()).then(|| t.clone()),
                None => self.global(n).filter(|t| t.dims.len() == 1).map(|t| Ty { ptr: t.ptr + 1, dims: vec![], ..t.clone() }),
            },
            E::Un("&", a) => match &**a {
                E::Id(n) => self.global(n).map(|t| if t.dims.is_empty() { Ty { ptr: t.ptr + 1, ..t.clone() } } else { Ty { ptr: 1, ..Ty::of("u8") } }),
                _ => None,
            },
            E::Bin("+", a, b) => self.pointer(a).or_else(|| self.pointer(b)),
            _ => None,
        }
    }

    /// The bytes one step of a pointer is; 1 for a plain number.
    fn step(&self, e: &E) -> Option<i64> {
        let Some(t) = self.pointer(e) else { return Some(1) };
        if t.ptr == 0 {
            return None;
        }
        let to = Ty { ptr: t.ptr - 1, quals: String::new(), ..t };
        if to.ptr == 0 && to.base == "void" { Some(1) } else { self.unit.size(&self.unit.plain(&to)) }
    }

    fn place(&self, e: &E, env: &Env) -> Option<Place> {
        match e {
            E::Num(v, _) => Some(Place { offset: *v, ..Place::default() }),
            E::Cast(t, a) if t.ptr > 0 || matches!(t.base.as_str(), "s32" | "u32" | "int" | "unsigned int") => self.place(a, env),
            E::Un("&", a) => match &**a {
                E::Id(n) if self.global(n).is_some() => Some(Place { symbol: Some(n.clone()), ..Place::default() }),
                _ => None,
            },
            E::Id(n) => match env.get(n) {
                Some(value) => self.place(value, env),
                None => self.global(n).filter(|t| !t.dims.is_empty()).map(|_| Place { symbol: Some(n.clone()), ..Place::default() }),
            },
            E::Bin("+", a, b) => {
                let (pa, pb) = (self.pointer(a).is_some(), self.pointer(b).is_some());
                let scale = |p: Place, k: i64| Place { offset: p.offset * k, row: p.row.map(|(e, s)| (e, s * k)), ..p };
                let left = scale(self.place(a, env)?, if pb && !pa { self.step(b)? } else { 1 });
                let right = scale(self.place(b, env)?, if pa && !pb { self.step(a)? } else { 1 });
                if left.symbol.is_some() && right.symbol.is_some() || left.row.is_some() && right.row.is_some() {
                    return None;
                }
                Some(Place { symbol: left.symbol.or(right.symbol), offset: left.offset + right.offset, row: left.row.or(right.row) })
            }
            E::Bin(op @ ("*" | "<<"), a, b) => {
                let constant = |e: &E| self.place(e, env).filter(|p| p.symbol.is_none() && p.row.is_none()).map(|p| p.offset);
                let (index, k) = match (constant(a), constant(b)) {
                    (None, Some(k)) => (a, k),
                    (Some(k), None) if *op == "*" => (b, k),
                    _ => return None,
                };
                let k = if *op == "*" { k } else { 1i64.checked_shl(u32::try_from(k).ok()?)? };
                let mut plain = pure(index) && (1..=0x10000).contains(&k);
                walk(index, &mut |e| plain &= matches!(e, E::Id(_) | E::Num(..) | E::Cast(..) | E::Bin(..)));
                plain.then(|| Place { row: Some(((**index).clone(), k)), ..Place::default() })
            }
            _ => None,
        }
    }

    fn table(&self, e: &E, env: &Env) -> Option<(String, i64, E, i64)> {
        let p = self.place(e, env)?;
        let (row, stride) = p.row?;
        Some((p.symbol?, p.offset, row, stride))
    }

    /// The element's member an access is, and its type.
    fn element(&self, symbol: &str, offset: i64, row: E, whole: bool) -> Option<(E, Option<Ty>)> {
        let plan = self.plan?;
        let c = plan.columns.get(symbol)?;
        let members = plan.members.get(&c.base)?;
        let element = E::Index(Box::new(id(&c.base)), Box::new(row));
        let at = c.at + offset;
        if is_array(members, c.stride, self.unit) {
            return (at == 0).then(|| (element, members.get(&0).cloned()));
        }
        // an address without a type is the row's
        match members.get(&at).filter(|_| !whole || at > 0) {
            Some(t) => Some((E::Mem(Box::new(element), format!("unk{at:X}"), false), Some(t.clone()))),
            None => (at == 0).then_some((element, None)),
        }
    }

    /// An expression with its accesses rewritten; `stored` for one that is set, which takes no cast.
    fn expr(&mut self, e: E, env: &Env, stored: bool) -> E {
        if let E::Un("*", p) = &e {
            let ty = self.pointer(p).filter(|t| t.ptr >= 1).map(|t| Ty { ptr: t.ptr - 1, ..t });
            if let (Some(ty), Some((symbol, offset, row, stride))) = (ty.filter(|t| t.base != "void" || t.ptr > 0), self.table(p, env)) {
                if self.plan.is_none() {
                    self.uses.push(Use { symbol, offset, stride, ty: Some(ty) });
                } else if let Some((place, Some(is))) = self.element(&symbol, offset, row, false) {
                    let same = self.unit.plain(&is) == self.unit.plain(&ty);
                    return if same || stored { place } else { E::Cast(Ty { quals: String::new(), ..ty }, Box::new(place)) };
                }
                return e;
            }
        }
        if matches!(e, E::Bin("+", ..) | E::Cast(..)) {
            if let Some((symbol, offset, row, stride)) = self.table(&e, env) {
                // the address itself: a pointer cast says what stands there
                let ty = match &e {
                    E::Cast(t, _) if t.ptr == 1 && !matches!(t.base.as_str(), "void" | "u8" | "s8" | "char") => Some(Ty { ptr: 0, ..t.clone() }),
                    _ => None,
                };
                let whole = ty.is_none();
                if self.plan.is_none() {
                    self.uses.push(Use { symbol, offset, stride, ty });
                } else if let Some((place, _)) = self.element(&symbol, offset, row, whole) {
                    let address = E::Un("&", Box::new(place));
                    return match e {
                        E::Cast(t, _) => E::Cast(t, Box::new(address)),
                        _ => address,
                    };
                }
                return e;
            }
        }
        match e {
            E::Asg(op, a, b) => {
                let a = self.expr(*a, env, true);
                E::Asg(op, Box::new(a), Box::new(self.expr(*b, env, false)))
            }
            E::Post(op, a) => E::Post(op, Box::new(self.expr(*a, env, true))),
            E::Un(op @ ("&" | "++" | "--"), a) => E::Un(op, Box::new(self.expr(*a, env, true))),
            e => map_kids(e, &mut |k| self.expr(k, env, false)),
        }
    }

    /// One statement's expression, and what it leaves the locals holding.
    fn full(&mut self, e: &mut E, env: &mut Env) {
        let mut names = BTreeSet::new();
        walk(e, &mut |e| names.extend(target(e, &self.locals)));
        let whole = match &*e {
            E::Asg("=", a, value) => match &**a {
                E::Id(n) if self.locals.contains_key(n) => Some((n.clone(), (**value).clone())),
                _ => None,
            },
            _ => None,
        };
        let inner = match &whole {
            Some((_, value)) => {
                let mut inner = BTreeSet::new();
                walk(value, &mut |e| inner.extend(target(e, &self.locals)));
                inner
            }
            None => names.clone(),
        };
        kill(env, &inner);
        // held in full, so that a later change of a local it is made of does not lose it
        let held = whole.filter(|(_, v)| inner.is_empty() && self.place(v, env).is_some()).map(|(n, v)| (n, opened(&v, env)));
        let old = std::mem::replace(e, E::Num(0, String::new()));
        *e = self.expr(old, env, false);
        kill(env, &names);
        if let Some((n, value)) = held {
            let mut own = false;
            walk(&value, &mut |e| own |= *e == id(&n));
            if !own {
                env.insert(n, value);
            }
        }
    }

    fn list(&mut self, list: &mut [S], env: &mut Env, entry: &Env) {
        for s in list {
            match s {
                S::Expr(e) | S::Return(Some(e)) => self.full(e, env),
                S::Decl(vars) => {
                    for v in vars {
                        if let Some(value) = v.init.take() {
                            let mut set = E::Asg("=", Box::new(id(&v.name)), Box::new(value));
                            self.full(&mut set, env);
                            if let E::Asg(_, _, value) = set {
                                v.init = Some(*value);
                            }
                        }
                    }
                }
                S::If(c, a, b) => {
                    self.full(c, env);
                    let mut other = env.clone();
                    self.list(a, env, entry);
                    self.list(b, &mut other, entry);
                    env.retain(|n, v| other.get(n) == Some(v));
                }
                S::Block(b) => self.list(b, env, entry),
                S::Do(b, c) if matches!(c, E::Num(0, _)) => {
                    self.list(b, env, entry);
                    let mut left = false;
                    each(b, &mut |s| left |= matches!(s, S::Break | S::Continue));
                    if left {
                        kill(env, &assigned(b, &self.locals));
                    }
                }
                S::Loop(b) | S::While(_, b) | S::Do(b, _) | S::For(_, _, _, b) | S::Switch(_, b) if b.is_empty() => {}
                S::Loop(b) => self.looped(b, &mut [], &mut [], env),
                S::While(c, b) => self.looped(b, &mut [c], &mut [], env),
                S::Do(b, c) => self.looped(b, &mut [], &mut [c], env),
                S::For(a, c, d, b) => {
                    if let Some(a) = a {
                        self.full(a, env);
                    }
                    let mut before: Vec<&mut E> = c.iter_mut().collect();
                    let mut after: Vec<&mut E> = d.iter_mut().collect();
                    self.looped(b, &mut before, &mut after, env);
                }
                S::Switch(c, b) => {
                    self.full(c, env);
                    let mut start = env.clone();
                    kill(&mut start, &assigned(b, &self.locals));
                    self.list(b, &mut start.clone(), &start);
                    *env = start;
                }
                S::Case(_) | S::Default => *env = entry.clone(),
                S::Label(_) => env.clear(),
                _ => {}
            }
        }
    }

    fn looped(&mut self, body: &mut [S], before: &mut [&mut E], after: &mut [&mut E], env: &mut Env) {
        let mut names = assigned(body, &self.locals);
        for e in before.iter().chain(after.iter()) {
            walk(e, &mut |e| names.extend(target(e, &self.locals)));
        }
        kill(env, &names);
        let start = env.clone();
        for e in before {
            self.full(e, env);
        }
        let mut inner = env.clone();
        self.list(body, &mut inner, &start);
        kill(&mut inner, &names);
        for e in after {
            self.full(e, &mut inner);
        }
        *env = start;
    }
}

/// An expression with the locals known to hold a value replaced by it.
fn opened(e: &E, env: &Env) -> E {
    match e {
        E::Id(n) if env.contains_key(n) => env[n].clone(),
        e => map_kids(e.clone(), &mut |k| opened(&k, env)),
    }
}

fn is_array(members: &BTreeMap<i64, Ty>, stride: i64, unit: &Unit) -> bool {
    members.len() == 1 && members.get(&0).is_some_and(|t| unit.size(&unit.plain(t)) == Some(stride))
}

/// The address a symbol's name ends in.
fn address(symbol: &str) -> Option<i64> {
    let hex = symbol.rsplit('_').next().filter(|h| h.len() == 8)?;
    i64::from_str_radix(hex, 16).ok()
}

/// The tables the uses make: rows of one size whose symbols are less than a row apart are one.
fn planned(uses: &[Use], bad: &BTreeSet<String>, unit: &Unit) -> Plan {
    let mut strides: BTreeMap<&str, BTreeSet<i64>> = BTreeMap::new();
    for u in uses {
        strides.entry(&u.symbol).or_default().insert(u.stride);
    }
    let mut symbols: Vec<(i64, i64, &str)> = strides
        .iter()
        .filter(|(n, k)| k.len() == 1 && !bad.contains(**n))
        .filter_map(|(n, k)| Some((*k.first()?, address(n).unwrap_or(-1), *n)))
        .collect();
    symbols.sort();
    let mut plan = Plan::default();
    let mut base: Option<(i64, i64, &str)> = None;
    for (stride, at, n) in symbols {
        let start = base.filter(|b| b.0 == stride && at >= 0 && b.1 >= 0 && at < b.1 + stride).unwrap_or((stride, at, n));
        base = Some(start);
        plan.columns.insert(n.into(), Column { base: start.2.into(), at: at - start.1, stride });
        plan.members.entry(start.2.into()).or_default();
    }
    let mut broken: BTreeSet<String> = BTreeSet::new();
    for typed in [true, false] {
        for u in uses {
            let Some(c) = plan.columns.get(&u.symbol) else { continue };
            let at = c.at + u.offset;
            let members = plan.members.entry(c.base.clone()).or_default();
            let good = match u.ty.as_ref().filter(|_| typed) {
                _ if !(0..c.stride).contains(&at) => false,
                None => typed || at == 0 || members.contains_key(&at),
                Some(t) => match (unit.size(&unit.plain(t)), members.get(&at)) {
                    (Some(_), None) => {
                        members.insert(at, t.clone());
                        true
                    }
                    // one member read both ways is the signed one
                    (Some(size), Some(old)) if unit.size(&unit.plain(old)) == Some(size) => {
                        if old.base.starts_with('u') && t.base.starts_with('s') && t.ptr == 0 && old.ptr == 0 {
                            members.insert(at, t.clone());
                        }
                        true
                    }
                    _ => false,
                },
            };
            if !good {
                broken.insert(c.base.clone());
            }
        }
    }
    for (n, members) in &plan.members {
        let stride = plan.columns[n].stride;
        let mut end = 0;
        for (at, t) in members {
            let size = unit.size(&unit.plain(t)).unwrap_or(0);
            if *at < end || at + size > stride || at % size.clamp(1, 4) != 0 {
                broken.insert(n.clone());
            }
            end = at + size;
        }
        if members.is_empty() {
            broken.insert(n.clone());
        }
    }
    plan.columns.retain(|_, c| !broken.contains(&c.base));
    plan.members.retain(|n, _| !broken.contains(n));
    plan
}

/// The declarations of one table.
fn declared(base: &str, members: &BTreeMap<i64, Ty>, stride: i64, unit: &Unit) -> String {
    if is_array(members, stride, unit) {
        return format!("extern {};\n", members[&0].declare(&format!("{base}[]")));
    }
    let mut text = String::from("typedef struct {\n");
    let mut end = 0;
    for (at, t) in members {
        if *at > end {
            text.push_str(&format!("    char pad{end:X}[0x{:X}];\n", at - end));
        }
        text.push_str(&format!("    {};\n", t.declare(&format!("unk{at:X}"))));
        end = at + unit.size(&unit.plain(t)).unwrap_or(0);
    }
    if end < stride {
        text.push_str(&format!("    char pad{end:X}[0x{:X}];\n", stride - end));
    }
    text.push_str(&format!("}} Row_{base};\nextern Row_{base} {base}[];\n"));
    text
}

fn reads(body: &[S]) -> BTreeMap<String, i64> {
    let mut out: BTreeMap<String, i64> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Id(n) => *out.entry(n.clone()).or_default() += 1,
        E::Asg("=", a, _) => {
            if let E::Id(n) = &**a {
                *out.entry(n.clone()).or_default() += -1;
            }
        }
        _ => {}
    });
    out
}

fn drop_set(list: &mut Vec<S>, gone: &BTreeSet<String>) {
    list.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(n) if gone.contains(n))));
    for s in list.iter_mut() {
        if let S::Decl(v) = s {
            v.retain(|v| !gone.contains(&v.name));
        }
        for b in bodies_mut(s) {
            drop_set(b, gone);
        }
    }
    list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
}

/// The locals only the old offsets read, dropped.
fn unread(body: &mut Vec<S>, before: &BTreeMap<String, i64>) {
    loop {
        let now = reads(body);
        let mut held: BTreeSet<String> = BTreeSet::new();
        let mut locals: BTreeSet<String> = BTreeSet::new();
        each(body, &mut |s| if let S::Decl(v) = s {
            for v in v {
                locals.insert(v.name.clone());
                if v.init.as_ref().is_some_and(|e| !pure(e)) {
                    held.insert(v.name.clone());
                }
            }
        });
        // an assignment inside another expression, or of a value that does something, stays
        let mut statements: BTreeMap<String, usize> = BTreeMap::new();
        each(body, &mut |s| if let S::Expr(E::Asg("=", a, v)) = s {
            if let E::Id(n) = &**a {
                *statements.entry(n.clone()).or_default() += usize::from(pure(v));
            }
        });
        let mut sets: BTreeMap<String, usize> = BTreeMap::new();
        each_expr(body, &mut |e| if let E::Asg(_, a, _) = e {
            if let E::Id(n) = &**a {
                *sets.entry(n.clone()).or_default() += 1;
            }
        });
        let gone: BTreeSet<String> = locals
            .into_iter()
            .filter(|n| now.get(n).copied().unwrap_or(0) == 0 && before.get(n).copied().unwrap_or(0) > 0)
            .filter(|n| !held.contains(n) && statements.get(n) == sets.get(n))
            .collect();
        if gone.is_empty() {
            return;
        }
        drop_set(body, &gone);
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut vars: Vec<Var> = func.params.clone();
    let mut raw = false;
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter().cloned()),
        S::Raw(_) => raw = true,
        _ => {}
    });
    let locals: BTreeMap<String, Ty> = vars.iter().map(|v| (v.name.clone(), v.ty.clone())).collect();
    if raw || locals.len() != vars.len() {
        return vec![];
    }
    let mut seen = Walker { unit: &unit, locals: locals.clone(), plan: None, uses: vec![] };
    seen.list(&mut func.body.clone(), &mut Env::new(), &Env::new());
    let uses = seen.uses;
    // a table's symbols must be declared here, each once
    let mut bad: BTreeSet<String> = uses
        .iter()
        .map(|u| u.symbol.clone())
        .filter(|n| unit.tops.iter().flat_map(|t| t.vars.iter().map(move |v| (t, v))).filter(|(t, v)| v.name == *n && t.is_extern).count() != 1)
        .collect();
    let before = reads(&func.body);
    loop {
        let plan = planned(&uses, &bad, &unit);
        if plan.columns.is_empty() {
            return vec![];
        }
        let mut body = func.body.clone();
        Walker { unit: &unit, locals: locals.clone(), plan: Some(&plan), uses: vec![] }.list(&mut body, &mut Env::new(), &Env::new());
        unread(&mut body, &before);
        // a symbol still named some other way keeps its declaration, and its table with it
        let (mut named, mut subscripts): (BTreeMap<String, usize>, BTreeMap<String, usize>) = Default::default();
        each_expr(&body, &mut |e| match e {
            E::Id(n) if plan.columns.contains_key(n) => *named.entry(n.clone()).or_default() += 1,
            E::Index(a, _) => {
                if let E::Id(n) = &**a {
                    *subscripts.entry(n.clone()).or_default() += 1;
                }
            }
            _ => {}
        });
        let other: Vec<String> = named.iter().filter(|(n, k)| plan.columns[*n].base != **n || subscripts.get(*n) != Some(k)).map(|x| x.0.clone()).collect();
        if !other.is_empty() {
            bad.extend(other);
            continue;
        }
        // a local typed by reading through a pointer that is gone
        fn retyped(list: &mut [S], locals: &BTreeMap<String, Ty>) {
            for s in list {
                if let S::Decl(vars) = s {
                    for v in vars {
                        let inner: String = v.ty.base.strip_prefix("__typeof__").unwrap_or("").chars().filter(|c| !"() ".contains(*c)).collect();
                        let pointee = inner.strip_prefix('*').and_then(|t| t.strip_suffix("+0")).and_then(|n| locals.get(n));
                        if let Some(t) = pointee.filter(|t| t.ptr == 1) {
                            v.ty.base = if matches!(t.base.as_str(), "s8" | "u8" | "s16" | "u16" | "char") { "s32".into() } else { t.base.clone() };
                        }
                    }
                }
                for b in bodies_mut(s) {
                    retyped(b, locals);
                }
            }
        }
        retyped(&mut body, &locals);
        let mut text = rewritten(source, &unit, &func, &body);
        let new: String = plan.members.iter().map(|(n, m)| declared(n, m, plan.columns[n].stride, &unit)).collect();
        let mut edits = vec![(func.start, func.start, new)];
        for t in unit.tops.iter().filter(|t| t.is_extern && t.vars.iter().any(|v| plan.columns.contains_key(&v.name))) {
            let rest: String =
                t.vars.iter().filter(|v| !plan.columns.contains_key(&v.name)).map(|v| format!("extern {};", v.ty.declare(&v.name))).collect::<Vec<_>>().join(" ");
            edits.push((t.start, t.end, rest));
        }
        edits.sort();
        for (a, b, new) in edits.into_iter().rev() {
            text.splice(a..b, cs(&new));
        }
        // what a search put beside it, weights and literals in locals, holds the registers of the old form: off in the same child
        let name: Text = cs(&name);
        let plain: Vec<Text> = scaffolded_loops_plain::variants(&text, &name, header).into_iter().map(|v| v.1).take(2).collect();
        return std::iter::once(text).chain(plain).map(|t| (cs(FAMILY), t)).collect();
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "symbol_columns_record_array.variants" {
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
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    const DRAFT: &str = "extern s32 frame;\nextern char D_80001000[];\nextern char D_80001004[], D_80001008[];\nextern char D_80002000[];\nextern char D_80003000[];\nvoid f(s32 n) {\n    s32 row;\n    s32 word;\n    s32 *p;\n\n    row = frame * 0x10;\n    word = frame * 4;\n    p = word + (u8 *) &D_80002000;\n    *(s32 *)((u8 *)D_80001000 + row) = *p;\n    *(u16 *)((u8 *)D_80001004 + row) = n;\n    *(s16 *)((u8 *)D_80001008 + row) = 2;\n    row = n * 0x10;\n    g(row + (u8 *) &D_80001000, *(s32 *)((u8 *)D_80003000 + word));\n}\n";

    #[test]
    fn symbols_of_one_row_become_a_record_and_word_tables_arrays() {
        let out = all(DRAFT);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("typedef struct {\n    s32 unk0;\n    u16 unk4;\n    char pad6[0x2];\n    s16 unk8;\n    char padA[0x6];\n} Row_D_80001000;\nextern Row_D_80001000 D_80001000[];\nextern s32 D_80002000[];\nextern s32 D_80003000[];\nvoid f("), "{}", out[0]);
        assert!(out[0].contains("{\n    D_80001000[frame].unk0 = D_80002000[frame];\n    D_80001000[frame].unk4 = n;\n    D_80001000[frame].unk8 = 2;\n    g(&D_80001000[n], D_80003000[frame]);\n}"), "{}", out[0]);
        assert!(!out[0].contains("extern char"), "{}", out[0]);
    }

    #[test]
    fn a_searchs_weights_go_in_a_second_child() {
        let source = DRAFT.replace("    s32 word;\n", "    s32 word;\n    u8 dead = 0;\n    f32 one = 1.0f;\n").replace("    row = n * 0x10;\n", "    dead++;\n    h(one);\n    row = n * 0x10;\n");
        let out = all(&source);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("dead++;") && !out[1].contains("dead") && out[1].contains("h(1.0f);") && out[1].contains("D_80001000[frame].unk4 = n;"), "{}", out[1]);
    }

    #[test]
    fn an_offset_that_may_be_another_rows_stays() {
        // the row may have changed at the join, and in the loop's next pass
        let source = "extern char D_80002000[];\nvoid f(s32 n, s32 m) {\n    s32 o;\n\n    o = n * 4;\n    if (m) {\n        o = m * 4;\n    }\n    g(*(s32 *)((u8 *)D_80002000 + o));\n}\n";
        assert!(all(source).is_empty());
        let source = "extern char D_80002000[];\nvoid f(s32 n, s32 m) {\n    s32 o;\n\n    o = n * 4;\n    while (m--) {\n        n++;\n        g(*(s32 *)((u8 *)D_80002000 + o));\n    }\n}\n";
        assert!(all(source).is_empty());
    }

    #[test]
    fn a_symbol_used_some_other_way_keeps_its_declaration() {
        let source = DRAFT.replace("    row = n * 0x10;\n", "    h(D_80001004, D_80003000);\n    row = n * 0x10;\n");
        let out = all(&source);
        assert!(out[0].contains("extern char D_80001004[];") && out[0].contains("extern char D_80003000[];"), "{}", out[0]);
        assert!(out[0].contains("D_80001000[frame].unk0 = D_80002000[frame];") && out[0].contains("*(u16 *) ((u8 *) D_80001004 + "), "{}", out[0]);
    }

    #[test]
    fn a_member_read_both_ways_is_signed_and_cast() {
        let source = "extern s16 D_80002000;\nextern s16 D_80002002;\nvoid f(s32 n) {\n    s32 o;\n\n    o = n * 6;\n    g(*(u16 *)((u8 *)&D_80002000 + o), *(s16 *)((u8 *)&D_80002000 + n * 6), *(u16 *)((u8 *)&D_80002002 + o));\n}\n";
        let out = all(source);
        assert!(out[0].contains("g((u16) D_80002000[n].unk0, D_80002000[n].unk0, D_80002000[n].unk2);"), "{}", out[0]);
    }
}
