//! Record types worked out from every access a `c_tree` function makes: symbols a stride apart less than one element are
//! members of one record, coefficients of an address are nested arrays. For `typed_record_loops`.
use super::c_tree::*;
use super::loop_types::*;
use std::collections::{BTreeMap, BTreeSet};

/// One access: `base + sum(coef * index) + c` read or written as `ty`; `None` when only the address is used.
#[derive(Clone, Debug)]
pub struct Access {
    pub base: E,
    pub rest: Lin,
    pub ty: Option<Ty>,
    /// For each term of `rest`, the first value past its index's range when known.
    pub trips: Vec<Option<i64>>,
    /// Only stored to: the target's `sb` doesn't say whether the byte is signed.
    pub stored: bool,
    /// How far from `c` the first pass is when the counters start above zero: 12 for `t[i]` of 12 bytes and `i = 9; i != 0`.
    pub first: i64,
}

/// A base whose accesses are written through a type of its own.
#[derive(Clone, Debug)]
pub struct Typed {
    /// The name the accesses are written on, and its type (an array for a symbol, a pointer for a pointer).
    pub name: String,
    pub ty: Ty,
    /// What to add to an address counted from the old base.
    pub shift: i64,
    /// The base is read from memory: a cast of it is the pointer.
    pub loaded: bool,
}

#[derive(Default)]
pub struct Layout {
    /// By the text of the base expression.
    pub typed: BTreeMap<String, Typed>,
    /// The records made, in the order to declare them, with their text.
    pub records: Vec<(String, String)>,
    /// Symbols to declare: name, type. And the symbols that are gone.
    pub externs: Vec<(String, Ty)>,
    pub merged: BTreeSet<String>,
}

/// The base of an address and what is left. `counters` are never bases.
pub fn split(l: &Lin, cx: &Cx, counters: &BTreeSet<String>) -> Option<(E, Lin)> {
    let mut found: Vec<usize> = vec![];
    for (k, (a, c)) in l.t.iter().enumerate() {
        if *c == 1 && matches!(a, E::Un("&", x) if matches!(**x, E::Id(_))) {
            found.push(k);
        }
    }
    if found.is_empty() {
        for (k, (a, c)) in l.t.iter().enumerate() {
            if *c == 1 && cx.ty(a).map_or(false, |t| t.ptr > 0) {
                found.push(k);
            }
        }
    }
    if found.is_empty() {
        // an address read from memory as an integer
        for (k, (a, c)) in l.t.iter().enumerate() {
            if *c == 1 && matches!(a, E::Un("*", _) | E::Index(..) | E::Mem(..)) && cx.ty(a).map_or(false, |t| matches!(t.base.as_str(), "s32" | "u32")) {
                found.push(k);
            }
        }
    }
    if found.is_empty() {
        for (k, (a, c)) in l.t.iter().enumerate() {
            if *c == 1 && matches!(a, E::Id(n) if !counters.contains(n)) && l.t.iter().filter(|t| t.1 == 1).count() == 1 {
                found.push(k);
            }
        }
    }
    let [k] = found[..] else { return None };
    let mut rest = l.clone();
    let (base, _) = rest.t.remove(k);
    Some((base, rest))
}

/// What accesses through one base are filed under: its text, for an address read from memory with any index.
pub fn key(base: &E, cx: &Cx) -> String {
    if matches!(base, E::Un("*", _) | E::Index(..) | E::Mem(..)) {
        let mut global = false;
        walk(base, &mut |e| global |= matches!(e, E::Id(n) if !cx.is_local(n)));
        if let (true, Some((l, _))) = (global, cx.address(base)) {
            let mut t: Vec<String> = l.t.iter().map(|(a, k)| format!("{}{k}", if matches!(a, E::Un("&", _)) { show(a) } else { "?".into() })).collect();
            t.sort();
            return format!("*{} {}", t.join(" "), l.c);
        }
    }
    show(base)
}

/// Where m2c's `sp1C` is in the frame.
pub fn stack_offset(n: &str) -> Option<i64> {
    let h = n.strip_prefix("sp")?;
    (!h.is_empty() && h.len() < 5 && h.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())).then(|| i64::from_str_radix(h, 16).ok()).flatten()
}

pub fn address_of_name(n: &str) -> Option<i64> {
    let h = n.strip_prefix("D_")?;
    let h = h.split('_').next()?;
    (h.len() == 8).then(|| i64::from_str_radix(h, 16).ok()).flatten()
}

#[derive(Clone, Debug)]
struct Acc {
    /// Lowest offset the access reaches.
    low: i64,
    c: i64,
    /// Coefficients (sizes), largest first, with the passes of the index when known.
    k: Vec<(i64, Option<i64>)>,
    ty: Option<Ty>,
    stored: bool,
}

pub struct Maker<'a> {
    /// Symbols the target reads by their own address: not a member at a distance from another.
    pub named: BTreeSet<String>,
    /// A symbol read at several constant offsets is one record.
    pub whole: bool,
    /// How long a row is in a symbol that is only filled with constants, from [`rows`].
    pub rows: BTreeMap<String, i64>,
    /// Halfwords the target reads through a register for each place of the row stay one table: `T[i * 6 + 1]`.
    pub table: bool,
    pub cx: &'a mut Cx,
    pub out: Layout,
    pub taken: BTreeSet<String>,
    left: usize,
    made: usize,
}

fn type_rank(t: &Ty) -> i32 {
    // among equal counts: signed words and pointers read best
    match t.base.as_str() {
        _ if t.ptr > 0 => 0,
        "f32" => 1,
        "s32" | "s16" | "u8" => 2,
        _ => 3,
    }
}

impl<'a> Maker<'a> {
    pub fn new(cx: &'a mut Cx, taken: BTreeSet<String>) -> Self {
        Maker { named: BTreeSet::new(), whole: false, rows: BTreeMap::new(), table: false, cx, out: Layout::default(), taken, left: 4000, made: 0 }
    }

    fn acc(a: &Access, shift: i64) -> Acc {
        let mut low = a.rest.c + shift;
        let mut k = vec![];
        for ((_, c), trip) in a.rest.t.iter().zip(&a.trips) {
            let trip = *trip;
            if *c < 0 {
                if let Some(t) = trip {
                    low += c * (t - 1);
                }
            }
            k.push((c.abs(), trip));
        }
        k.sort_by_key(|x| -x.0);
        k.dedup_by_key(|x| x.0);
        Acc { low, c: a.rest.c + shift, k, ty: a.ty.clone(), stored: a.stored }
    }

    fn size(&self, t: &Ty) -> i64 {
        self.cx.unit.size(t).unwrap_or(0)
    }

    /// Whether two accesses can't be elements of one array: a pointer, a float or another size.
    fn unlike(&self, a: &Option<Ty>, b: &Option<Ty>) -> bool {
        let (Some(a), Some(b)) = (a, b) else { return false };
        (a.ptr > 0) != (b.ptr > 0) || a.is_float() != b.is_float() || self.size(a) != self.size(b)
    }

    /// A record made to copy bytes: nothing but an array of them.
    fn is_bytes(&self, t: &Ty) -> bool {
        t.ptr == 0 && t.dims.is_empty() && self.cx.unit.record(t).map_or(false, |r| r.members.len() == 1 && self.cx.unit.size(&Ty { dims: vec![], ..r.members[0].ty.clone() }) == Some(1))
    }

    /// The type that most accesses of one place use.
    fn scalar(&self, v: &[&Acc]) -> Option<Ty> {
        let mut n: Vec<(usize, Ty)> = vec![];
        let read = v.iter().any(|a| a.ty.is_some() && !a.stored);
        for a in v {
            let Some(t) = &a.ty else { continue };
            let mut t = t.clone();
            t.quals.clear();
            if !read && t == Ty::of("s8") {
                t.base = "u8".into();
            }
            match n.iter_mut().find(|x| x.1 == t) {
                Some(x) => x.0 += 1,
                None => n.push((1, t)),
            }
        }
        n.sort_by_key(|(k, t)| (-self.size(t), -(*k as i64), type_rank(t)));
        n.first().map(|x| x.1.clone())
    }

    /// The type of `extent` bytes accessed by `accs` (offsets from its start). `None`: they don't fit one layout.
    fn build(&mut self, accs: &[Acc], extent: Option<i64>, name: &str) -> Option<Ty> {
        self.left = self.left.checked_sub(accs.len())?;
        let mut accs = accs.to_vec();
        // the address of a row that starts on a member of its own isn't a row there: the row's members say where
        let own: Vec<_> = accs.iter().filter(|a| a.ty.is_some() && a.k.is_empty()).map(|a| a.low).collect();
        // nor is it one when the rows read are all further on, past a member of its own: `p = (u8 *) &D + i * 12` of
        // `{ u8 pad[0x16]; s16 n; s32 m; Row rows[5]; }`, read at `p + 0x1C`
        let rows: Vec<_> = accs.iter().filter(|a| a.ty.is_some()).filter_map(|a| Some((a.low, a.k.first()?.0))).collect();
        let past = |a: &Acc, k: &(i64, Option<i64>)| {
            let first = rows.iter().filter(|r| r.1 == k.0).map(|r| r.0).min();
            first.map_or(false, |f| f >= a.low + k.0 && own.iter().any(|x| (a.low..f).contains(x)))
        };
        accs.retain(|a| a.ty.is_some() || !a.k.first().map_or(false, |k| own.iter().any(|x| (a.low..a.low + k.0).contains(x)) || past(a, k)));
        // bytes copied as one (`*(Bytes8 *) &t[i] = ...`) over members read on their own: the members say what is there
        let whole = accs.clone();
        for a in accs.iter_mut().filter(|a| a.ty.as_ref().map_or(false, |t| self.is_bytes(t))) {
            let z = a.ty.as_ref().map_or(0, |t| self.size(t));
            if whole.iter().any(|b| b.k == a.k && (a.low..a.low + z).contains(&b.low) && b.ty.as_ref().map_or(false, |t| !self.is_bytes(t))) {
                a.ty = None;
            }
        }
        // a word m2c couldn't type, with a half or a byte of its own inside it, is no word
        let all = accs.clone();
        for a in accs.iter_mut().filter(|a| a.ty.as_ref().map_or(false, |t| t.base == "M2C_UNK" && t.ptr == 0)) {
            let inside = all.iter().filter(|b| b.low > a.low && b.low < a.low + 4 && b.ty.is_some() && b.k.is_empty()).map(|b| b.low - a.low).min();
            if let Some(n) = inside {
                a.ty = Some(Ty::of(if n == 2 { "u16" } else { "u8" }));
            }
        }
        accs.sort_by_key(|a| (a.low, -a.k.first().map_or(0, |k| k.0)));
        let end = |s: &Self, a: &Acc| a.low + a.ty.as_ref().map_or(1, |t| s.size(t));
        if accs.iter().any(|a| a.low < 0 || extent.map_or(false, |x| end(self, a) > x)) {
            return None;
        }
        let mut members: Vec<Member> = vec![];
        let mut at = 0;
        let mut k = 0;
        while k < accs.len() {
            let a = accs[k].clone();
            if a.low < at {
                k += 1; // inside the member before: read through a cast, or as an element of its array
                continue;
            }
            let (ty, len) = if let Some(&(s, trip)) = a.k.first() {
                // m[i][i]: the stride is a row and one element more, and the rows end where the next member starts
                let next = accs[k..].iter().filter(|b| b.low > a.low && b.k.first().map(|x| x.0) != Some(s)).map(|b| b.low).min().or(extent);
                let mut s = s;
                if let (Some(n), Some(next), Some(t)) = (trip, next, &a.ty) {
                    let (room, z) = (next - a.low, self.size(t));
                    if n > 1 && z > 0 && a.k.len() == 1 && room % n == 0 && s == room / n + z {
                        s -= z;
                        for b in accs.iter_mut() {
                            if b.low == a.low && b.k.len() == 1 && b.k[0].0 == s + z {
                                b.k = vec![(s, trip), (z, trip)];
                            }
                        }
                    }
                }
                // an array of s-byte elements
                let fits = |b: &Acc| b.k.first().map(|x| x.0) == Some(s) && b.low < a.low + s;
                let mut group: Vec<Acc> = accs[k..].iter().filter(|b| fits(b)).cloned().collect();
                let trip = group.iter().filter_map(|b| b.k[0].1).max();
                for b in group.iter_mut() {
                    b.k.remove(0);
                    b.low -= a.low;
                    b.c -= a.low;
                }
                // t[i] and t[i + 1] are one array while nothing says how long it is
                let more = |b: &Acc| trip.is_none() && b.k.len() == a.k.len() && b.k.iter().zip(&a.k).all(|(x, y)| x.0 == y.0) && b.ty == a.ty && a.ty.as_ref().map(|t| self.size(t)) == a.k.last().map(|k| k.0) && (b.low - a.low) % s == 0;
                let next = accs[k..].iter().filter(|b| b.low >= a.low + s && !fits(b) && !more(b)).map(|b| b.low).min();
                let room = extent.map(|x| (x - a.low) / s);
                let until = next.map(|n| (n - a.low) / s);
                let n = trip.or(until).or(room).unwrap_or(1).max(1);
                let n = room.map_or(n, |r| n.min(r));
                if n < 1 {
                    return None;
                }
                // a row copied whole, `*(Vec *) &t[0] = v;`, says what the rows are
                let copied = accs[k..].iter().filter(|b| b.k.is_empty() && b.low < a.low + n * s && (b.low - a.low) % s == 0).find_map(|b| {
                    let ty = b.ty.clone().filter(|t| t.ptr == 0 && t.dims.is_empty() && self.size(t) == s && !self.is_bytes(t))?;
                    let r = self.cx.unit.record(&ty)?;
                    let known = |g: &Acc| g.k.is_empty() && g.ty.as_ref().map_or(true, |t| r.members.iter().any(|m| m.at == g.low && self.size(&m.ty) == self.size(t) && m.ty.is_float() == t.is_float()));
                    group.iter().all(known).then_some(ty)
                });
                let mut t = match copied {
                    Some(t) => t,
                    None => self.build(&group, Some(s), &format!("{name}_{:X}", a.low))?,
                };
                t.dims.insert(0, n);
                (t, n * s)
            } else {
                let same: Vec<&Acc> = accs[k..].iter().filter(|b| b.low == a.low && b.k.is_empty()).collect();
                let t = self.scalar(&same);
                // only its address is used, for a call: bytes up to the next member
                let to = || accs[k..].iter().filter(|b| b.low > a.low).map(|b| b.low).min().or(extent).filter(|n| a.low > 0 && (a.low % 4 == 0 || a.low == at) && n - a.low >= 4);
                let t = t.or_else(|| Some(Ty { dims: vec![to()? - a.low], ..Ty::of("u8") }));
                let Some(t) = t else {
                    k += 1;
                    continue;
                };
                if !t.dims.is_empty() {
                    at = a.low + t.dims[0];
                    members.push(Member { name: format!("unk{:X}", a.low), ty: t, at: a.low });
                    k += 1;
                    continue;
                }
                let z = self.size(&t);
                if z == 0 || a.low % z.min(4) != 0 {
                    k += 1;
                    continue;
                }
                (t, z)
            };
            members.push(Member { name: format!("unk{:X}", a.low), ty, at: a.low });
            at = a.low + len;
            k += 1;
        }
        if members.is_empty() {
            // only addresses: bytes
            let n = extent?;
            return Some(Ty { dims: vec![n], ..Ty::of("u8") });
        }
        if members.len() == 1 && members[0].at == 0 && Some(self.size(&members[0].ty)) == extent {
            return Some(members[0].ty.clone());
        }
        let align = members.iter().map(|m| {
            let mut t = m.ty.clone();
            t.dims.clear();
            if t.ptr > 0 { 4 } else { self.cx.unit.records.get(&t.base).map_or(self.size(&t), |r| r.align) }
        }).max().unwrap_or(1).max(1);
        let used = at;
        let size = extent.unwrap_or((used + align - 1) / align * align);
        if size % align != 0 {
            return None;
        }
        let mut n = name.to_string();
        while self.taken.contains(&n) {
            n.push('_');
        }
        self.taken.insert(n.clone());
        let mut text = String::from("typedef struct {\n");
        let mut at = 0;
        let pad = |at: i64, to: i64, text: &mut String| {
            if to > at {
                text.push_str(&format!("    u8 pad{at:X}[{}];\n", show(&num(to - at))));
            }
        };
        for m in &members {
            pad(at, m.at, &mut text);
            text.push_str(&format!("    {};\n", m.ty.declare(&m.name)));
            at = m.at + self.size(&m.ty);
        }
        if size > (at + align - 1) / align * align || size > at && align == 1 {
            pad(at, size, &mut text);
        }
        text.push_str(&format!("}} {n};"));
        self.out.records.push((n.clone(), text));
        self.cx.unit.records.insert(n.clone(), Record { members, size, align });
        self.cx.unit.typedefs.insert(n.clone(), Ty::of(&n));
        Some(Ty::of(&n))
    }

    /// The outer stride of accesses to one base: the largest coefficient, when what is constant about them fits in it.
    fn stride(accs: &[Acc]) -> Option<i64> {
        let s = accs.iter().filter_map(|a| a.k.first().map(|k| k.0)).max()?;
        let with: Vec<&Acc> = accs.iter().filter(|a| a.k.first().map(|k| k.0) == Some(s)).collect();
        if accs.iter().any(|a| !a.k.is_empty() && a.k[0].0 != s) {
            return None;
        }
        let low = with.iter().map(|a| a.low).min()?;
        let high = with.iter().map(|a| a.low).max()?;
        // t[i] and t[i + 1], and t[i - 1] with them
        let first = if (-s..0).contains(&low) { 0 } else { low };
        let next = || with.iter().all(|a| (first..first + s).contains(&a.low) || a.low < first + 2 * s && with.iter().any(|b| b.low == first + (a.low - first).rem_euclid(s)));
        (high - low < s || next()).then_some(s)
    }

    /// `*(&sp10 + i * 4)` and `*(&sp10 + i * 4 + 0x10)`, two arrays in one local m2c knew no type of: the element.
    fn spread(&self, accs: &[Acc]) -> Option<i64> {
        let s = accs.iter().find_map(|a| a.k.first())?.0;
        let one = |a: &Acc| a.k.len() == 1 && a.k[0].0 == s && a.k[0].1.is_some() && a.low >= 0 && a.low % s == 0 && a.ty.as_ref().map_or(true, |t| self.size(t) == s);
        accs.iter().all(one).then_some(s)
    }

    /// `*(&sp10 + i * 4)`: `sp10` is an array, and `sp14` and `sp18` after it are its elements.
    fn stack_array(&mut self, name: &str, s: i64, by: &BTreeMap<String, Vec<&Access>>) {
        // `u8 sp20[16]` that only words are read from and stored to: `s32 sp20[4]`
        if let Some(Ty { dims, .. }) = self.cx.vars.get(name).filter(|t| t.dims.len() == 1 && t.inner().and_then(|t| self.cx.unit.size(&t)) == Some(1)) {
            let accs: Vec<Acc> = by[&format!("&{name}")].iter().map(|a| Self::acc(a, 0)).collect();
            let whole = |a: &Acc| a.low >= 0 && a.low % s == 0 && a.k.iter().all(|k| k.0 % s == 0) && a.ty.as_ref().map_or(true, |t| self.size(t) == s && self.cx.unit.record(t).is_none());
            if s > 1 && dims[0] % s == 0 && accs.iter().all(whole) {
                if let Some(t) = self.scalar(&accs.iter().collect::<Vec<_>>()) {
                    let ty = Ty { dims: vec![dims[0] / s], ..t };
                    self.out.typed.insert(format!("&{name}"), Typed { name: name.to_string(), ty, shift: 0, loaded: false });
                    self.out.merged.insert(name.to_string());
                }
            } else if s > 4 && accs.iter().any(|a| a.ty.is_some()) && accs.iter().all(|a| a.low >= 0 && a.ty.as_ref().map_or(true, |t| self.size(t) > 1)) {
                // `u8 sp10[904]` filled as rows of 36 bytes: 25 of them, and what rounds the frame up
                let n = dims[0] / s;
                if n < 1 || (n * s + 7) / 8 * 8 < dims[0] {
                    return;
                }
                let mut accs = accs;
                for a in accs.iter_mut() {
                    let whole = a.low.div_euclid(s);
                    a.low -= whole * s;
                    a.c -= whole * s;
                    if a.k.first().map(|k| k.0) == Some(s) {
                        a.k.remove(0);
                    }
                }
                let Some(mut t) = self.build(&accs, Some(s), &format!("Rec_{name}")) else { return };
                t.dims.insert(0, n);
                self.out.typed.insert(format!("&{name}"), Typed { name: name.to_string(), ty: t, shift: 0, loaded: false });
                self.out.merged.insert(name.to_string());
            }
            return;
        }
        let Some(at) = stack_offset(name) else { return };
        if self.out.typed.contains_key(&format!("&{name}")) || self.cx.vars.get(name).map_or(true, |t| !t.dims.is_empty() || self.cx.unit.record(t).is_some()) {
            return;
        }
        let mut accs: Vec<Acc> = by[&format!("&{name}")].iter().map(|a| Self::acc(a, 0)).collect();
        let others: Vec<(String, i64)> = self.cx.vars.iter().filter_map(|(n, t)| Some((n.clone(), stack_offset(n)?, t.dims.is_empty()))).filter(|x| x.1 > at).map(|x| (x.0, x.1)).collect();
        let trip = accs.iter().filter_map(|a| a.k.first().and_then(|k| k.1)).max();
        let trip = match self.spread(&accs) {
            Some(_) if Self::stride(&accs).is_none() => accs.iter().filter_map(|a| Some(a.low / s + a.k.first()?.1?)).max(),
            _ => trip,
        };
        // as far as the counter goes, else to the next local it can't cover
        let Some(n) = trip.or_else(|| others.iter().map(|o| (o.1 - at) / s).min()) else { return };
        if !(1..=256).contains(&n) || accs.iter().any(|a| a.low < 0) {
            return;
        }
        let mut group = vec![(name.to_string(), 0)];
        for (o, x) in others {
            if x < at + n * s {
                if self.cx.vars[&o].dims.is_empty() {
                    group.push((o, x - at));
                } else {
                    return;
                }
            }
        }
        for (o, off) in &group[1..] {
            for a in by.get(&format!("&{o}")).into_iter().flatten() {
                accs.push(Self::acc(a, *off));
            }
            accs.push(Acc { low: *off, c: *off, k: vec![], ty: Some(self.cx.vars[o].clone()), stored: false });
        }
        accs.push(Acc { low: 0, c: 0, k: vec![], ty: Some(self.cx.vars[name].clone()), stored: false });
        for a in accs.iter_mut() {
            let whole = a.low.div_euclid(s);
            a.low -= whole * s;
            a.c -= whole * s;
            if a.k.first().map(|k| k.0) == Some(s) {
                a.k.remove(0);
            }
        }
        let Some(mut t) = self.build(&accs, Some(s), &format!("Rec_{name}")) else { return };
        t.dims.insert(0, n);
        for (o, off) in group {
            self.out.typed.insert(format!("&{o}"), Typed { name: name.to_string(), ty: t.clone(), shift: off, loaded: false });
            self.out.merged.insert(o);
        }
    }

    /// The address of a row, `D_B + i * s + 0x24` where the target adds 0x24 to D_B's own address: what is at D_B is an
    /// array of rows, `T m[4][3]`, and that is `m[3]`. A member at 0x24 is one symbol for GCC, a row is added. The row's
    /// own elements, read by symbols of their own, say how wide it is. Returns those arrays as accesses.
    fn rows(&self, group: &[(String, i64)], by: &BTreeMap<String, Vec<&Access>>, accs: &[Acc], s: i64) -> Vec<Acc> {
        let mut out: Vec<Acc> = vec![];
        if s == 0 {
            return out;
        }
        for (n, off) in group {
            for a in &by[&format!("&{n}")] {
                let c = a.rest.c;
                if a.ty.is_some() || c <= 0 || c >= s || a.rest.t.iter().any(|t| t.1 != s) || a.rest.t.len() != 1 {
                    continue;
                }
                let within = |b: &Acc, from: i64, to: i64| (from..to).contains(&(b.low - off).rem_euclid(s));
                let at = |x: i64| accs.iter().find(|b| b.ty.is_some() && b.k.len() == 1 && within(b, x, x + 1)).and_then(|b| b.ty.clone());
                let Some(t) = at(c).filter(|t| t.ptr == 0) else { continue };
                let z = self.size(&t);
                let wide = (1..=4).take_while(|j| z > 0 && (*j == 1 || at(c + (j - 1) * z).as_ref() == Some(&t))).last().unwrap_or(1);
                let Some(w) = (2..=wide).rev().map(|j| j * z).find(|w| c % w == 0) else { continue };
                let end = c + w;
                // anything else in there is a member of its own
                let other = accs.iter().any(|b| b.ty.is_some() && within(b, 0, end) && (b.ty.as_ref() != Some(&t) || b.k.len() != 1));
                if other || off + end > s && group[0].1 == 0 || out.iter().any(|b| b.low == *off) {
                    continue;
                }
                let trip = a.trips.first().copied().flatten();
                out.push(Acc { low: *off, c: *off, k: vec![(s, trip), (w, Some(end / w)), (z, Some(w / z))], ty: Some(t), stored: true });
            }
        }
        out
    }

    /// The type a symbol is declared with, when that is a record of the source's own (`extern Group gGroups[2];`) and
    /// every access is one of its members: there is nothing to work out.
    fn declared(&self, name: &str, accs: &[&Access]) -> Option<Ty> {
        let ty = self.cx.unit.plain(self.cx.unit.globals.get(name)?);
        let one = Ty { dims: vec![], ..ty.clone() };
        if ty.ptr > 0 || ty.func.is_some() || self.is_bytes(&one) || self.cx.unit.record(&one).map_or(true, |r| r.members.len() < 2) {
            return None;
        }
        let member = |a: &&Access| match &a.ty {
            None => navigate(self.cx, id(name), &ty, &a.rest, None, &|e| e.clone()).is_some(),
            Some(t) => match navigate(self.cx, id(name), &ty, &a.rest, Some((t, Use::Both)), &|e| e.clone()) {
                Some(E::Un("*", _) | E::Cast(..)) | None => false,
                Some(_) => true,
            },
        };
        accs.iter().all(member).then_some(ty)
    }

    /// Types for every symbol and pointer in `accesses` that is worth one.
    pub fn solve(&mut self, accesses: &[Access], addresses: &BTreeMap<String, i64>, constant_bases: bool, stepped: &BTreeMap<String, Option<i64>>) {
        // symbols, with the stride of each
        let mut by: BTreeMap<String, Vec<&Access>> = BTreeMap::new();
        for a in accesses {
            by.entry(key(&a.base, self.cx)).or_default().push(a);
        }
        let mut symbols: Vec<(String, Option<i64>, i64)> = vec![];
        let mut plain: Vec<String> = vec![];
        let mut locals: Vec<(String, i64)> = vec![];
        // symbols without an index
        let mut single: Vec<(String, i64)> = vec![];
        for (n, v) in &by {
            let accs: Vec<Acc> = v.iter().map(|a| Self::acc(a, 0)).collect();
            let s = Self::stride(&accs);
            if let Some(name) = n.strip_prefix('&') {
                if self.cx.is_local(name) {
                    if let Some(s) = s.or_else(|| self.spread(&accs)) {
                        locals.push((name.to_string(), s));
                    }
                    continue;
                }
                // rows that start past a member no row has are an array inside one record
                let inside = |s: i64| {
                    let read = |a: &&Acc| a.ty.is_some();
                    let rows: BTreeSet<i64> = accs.iter().filter(read).filter(|a| !a.k.is_empty()).map(|a| a.low).collect();
                    let first = rows.first().copied().unwrap_or(0);
                    first >= s && accs.iter().filter(read).any(|a| a.k.is_empty() && (0..first).contains(&a.low) && !rows.iter().any(|r| (r - a.low) % s == 0))
                };
                match s {
                    Some(s) if inside(s) => symbols.push((name.into(), addresses.get(name).copied(), 0)),
                    Some(s) => symbols.push((name.into(), addresses.get(name).copied(), s)),
                    None if accs.iter().any(|a| !a.k.is_empty()) => symbols.push((name.into(), addresses.get(name).copied(), 0)),
                    None if self.whole && !self.cx.unit.given.contains_key(name) && accs.iter().any(|a| a.low > 0) && accs.iter().all(|a| a.low >= 0) => symbols.push((name.into(), addresses.get(name).copied(), 0)),
                    None => {
                        if let Some(at) = addresses.get(name).filter(|_| !self.named.contains(name)) {
                            single.push((name.to_string(), *at));
                        }
                    }
                }
            } else {
                plain.push(n.clone());
            }
        }
        for (n, s) in locals {
            self.stack_array(&n, s, &by);
        }
        symbols.sort_by_key(|s| (s.2, s.1, s.0.clone()));
        let mut k = 0;
        while k < symbols.len() {
            let (first, at, s) = symbols[k].clone();
            let lowest = |n: &str| by[&format!("&{n}")].iter().map(|a| Self::acc(a, 0)).filter(|a| s == 0 || !a.k.is_empty()).map(|a| a.low).min().unwrap_or(0);
            // the neighbours within one element
            let mut group = vec![(first.clone(), 0)];
            let mut j = k + 1;
            if let (Some(at), true) = (at, s > 0) {
                // (`&D_80010004 - 4`: the record starts below its lowest symbol)
                let offsets: Vec<i64> = by[&format!("&{first}")].iter().map(|a| Self::acc(a, 0)).filter(|a| !a.k.is_empty()).map(|a| a.low).collect();
                let below = lowest(&first);
                let start = if (1 - s..0).contains(&below) && offsets.iter().all(|x| x - below < s) { at + below } else { at + below.div_euclid(s) * s };
                while j < symbols.len() && symbols[j].2 == s && symbols[j].1.map_or(false, |b| b + lowest(&symbols[j].0) < start + s) {
                    group.push((symbols[j].0.clone(), symbols[j].1.unwrap() - at));
                    j += 1;
                }
            }
            k = j;
            if let Some(ty) = self.declared(&first, &by[&format!("&{first}")]).filter(|_| group.len() == 1) {
                self.out.typed.insert(format!("&{first}"), Typed { name: first, ty, shift: 0, loaded: false });
                continue;
            }
            // a symbol inside the rows the loops go over is a member of one of them
            if let (Some(at), true) = (at, s > 0) {
                let trip = group.iter().flat_map(|g| &by[&format!("&{}", g.0)]).map(|a| Self::acc(a, 0)).filter_map(|a| a.k.first().filter(|k| k.0 == s).and_then(|k| k.1)).max();
                let start = at + lowest(&first).div_euclid(s) * s;
                let members: BTreeSet<i64> = group.iter().flat_map(|g| by[&format!("&{}", g.0)].iter().map(|a| Self::acc(a, g.1))).filter(|a| a.ty.is_some()).map(|a| (at + a.low - start).rem_euclid(s)).collect();
                if let Some(n) = trip {
                    group.extend(single.iter().filter(|x| (start..start + n * s).contains(&x.1) && members.contains(&(x.1 - start).rem_euclid(s))).map(|x| (x.0.clone(), x.1 - at)));
                }
            }
            let mut accs = vec![];
            for (n, off) in &group {
                for a in &by[&format!("&{n}")] {
                    accs.push(Self::acc(a, *off));
                }
            }
            accs.extend(self.rows(&group, &by, &accs, s));
            // `for (i = 1..) D_B[i - 1]` with D_B four bytes into the record reaches back over what is before D_B: the
            // array starts at its own symbol when something of another kind is stored there
            if s > 0 {
                let mut x = 0;
                for (n, off) in &group {
                    for _ in &by[&format!("&{n}")] {
                        let a = &accs[x];
                        let inner = a.k.iter().any(|k| k.0 != s);
                        if inner && a.low < *off && accs.iter().any(|b| !b.k.iter().any(|k| k.0 != s) && (a.low..*off).contains(&b.low) && self.unlike(&a.ty, &b.ty)) {
                            accs[x].low = *off;
                        }
                        x += 1;
                    }
                }
            }
            let mut low = accs.iter().map(|a| a.low).min().unwrap_or(0).min(0);
            if s > 0 && low < 0 {
                // an index that starts below: whole elements down stay with this symbol
                let strided = accs.iter().filter(|a| !a.k.is_empty()).map(|a| a.low).min().unwrap_or(0);
                low = if strided >= 0 { 0 } else { strided };
                if low < -s {
                    continue;
                }
            }
            // a symbol for a byte in the middle of a record: the record starts at a word
            if let Some(at) = at {
                let odd = |d: i64| accs.iter().any(|a| a.ty.as_ref().map_or(false, |t| (a.low - low + d) % self.size(t).clamp(1, 4) != 0));
                if odd(0) && !odd((at + low).rem_euclid(4)) {
                    low -= (at + low).rem_euclid(4);
                }
            }
            let mut name = first.clone();
            if low < 0 {
                let Some(at) = at else { continue };
                name = addresses.iter().find(|x| *x.1 == at + low).map_or(format!("D_{:08X}", at + low), |x| x.0.clone());
            }
            for a in accs.iter_mut() {
                a.low -= low;
                a.c -= low;
            }
            let rec = format!("Rec_{name}");
            let halves = |a: &Acc| a.low % 2 == 0 && a.k.iter().all(|k| k.0 % 2 == 0) && a.ty.as_ref().map_or(false, |t| t.ptr == 0 && self.size(t) == 2);
            let places: BTreeSet<i64> = accs.iter().map(|a| a.low).collect();
            let ty = if self.table && s > 2 && places.len() > 2 && accs.iter().all(halves) {
                Ty { dims: vec![-1], ..Ty::of(if accs.iter().all(|a| a.ty.as_ref().map_or(false, |t| t.base == "s16")) { "s16" } else { "u16" }) }
            } else if s > 0 {
                for a in accs.iter_mut() {
                    let whole = a.low.div_euclid(s);
                    a.low -= whole * s;
                    a.c -= whole * s;
                    if a.k.first().map(|k| k.0) == Some(s) {
                        a.k.remove(0);
                    }
                }
                let Some(mut t) = self.build(&accs, Some(s), &rec) else { continue };
                t.dims.insert(0, -1);
                t
            } else {
                // a table filled row by row: `t.unk0[2].unk4 = 7;`
                if let Some(z) = self.rows.get(&first).copied().filter(|_| low == 0) {
                    let n = accs.iter().map(|a| a.low / z + 1).max().unwrap_or(1);
                    for a in accs.iter_mut().filter(|a| a.k.is_empty()) {
                        a.low %= z;
                        a.c %= z;
                        a.k.push((z, Some(n)));
                    }
                }
                let Some(t) = self.build(&accs, None, &rec) else { continue };
                t
            };
            for (n, off) in &group {
                self.out.typed.insert(format!("&{n}"), Typed { name: name.clone(), ty: ty.clone(), shift: off - low, loaded: false });
                self.out.merged.insert(n.clone());
            }
            self.out.externs.push((name, ty));
        }
        for n in plain {
            let v = &by[&n];
            let loaded = !matches!(v[0].base, E::Id(_));
            let name = &match &v[0].base {
                E::Id(name) => name.clone(),
                _ => {
                    self.made += 1;
                    format!("item{}", self.made)
                }
            };
            // two numbers added, `total = *p + n;`, and nothing read there: no address
            let number = loaded && self.cx.ty(&v[0].base).map_or(false, |t| t.ptr == 0);
            if number && v.iter().all(|a| a.ty.is_none() && a.rest.t.iter().all(|t| t.1.abs() == 1)) {
                continue;
            }
            let step = match stepped.get(name) {
                Some(None) => continue,
                Some(Some(s)) => Some(s.abs()),
                None => None,
            };
            let mut accs: Vec<Acc> = v.iter().map(|a| Self::acc(a, 0)).collect();
            if let Some(z) = step {
                accs.retain(|a| a.ty.is_some() || (0..z).contains(&a.low)); // the step itself
            }
            let strided = accs.iter().any(|a| !a.k.is_empty());
            if !strided && !constant_bases && step.is_none() {
                continue;
            }
            // `t[i - 1]` beside `t[i]`, with `i` never zero, starts where `t` does and not a row before it
            let lows: BTreeSet<i64> = v.iter().map(|a| Self::acc(a, 0).low).collect();
            if step.is_none() {
                for (a, x) in accs.iter_mut().zip(v) {
                    if x.first > 0 && lows.contains(&(a.low + x.first)) {
                        a.low += x.first;
                    }
                }
            }
            let mut header = false;
            // a pointer to a record already, with everything read through it
            if let Some(t) = self.cx.vars.get(name).filter(|t| t.ptr == 1 && t.dims.is_empty()).cloned().filter(|t| self.cx.unit.record(&t.inner().unwrap()).is_some()) {
                let size = self.size(&t.inner().unwrap());
                let whole = step.map_or(true, |s| size > 0 && s % size == 0) && accs.iter().all(|a| a.k.first().map_or(true, |k| size > 0 && k.0 % size == 0 || k.0 < size));
                // arrays behind the last member it declares, of rows that aren't made of this record: it is longer than that
                let odd = |a: &Acc| a.low >= size && a.k.iter().any(|k| k.0 > size && k.0 % size != 0);
                let past = step.is_none() && size > 0 && accs.iter().any(odd) && accs.iter().all(|a| a.k.is_empty() || a.low >= size) && self.cx.is_local(name);
                let whole = whole && !past;
                if whole {
                    self.out.typed.insert(n.clone(), Typed { name: name.clone(), ty: t, shift: 0, loaded: false });
                }
                if whole || !past {
                    continue;
                }
                header = true;
            }
            // arrays that all start past one element are members of what is pointed to
            let inside = accs.iter().filter(|a| !a.k.is_empty()).map(|a| a.low).min();
            // so are rows behind members of its own, which a row that starts at the pointer would cut in two: `{ s32 n; Row
            // rows[3]; }` read at 0x8 to 0x20 with rows of 0x18
            let end = accs.iter().filter(|a| !a.k.is_empty()).map(|a| a.low + a.ty.as_ref().map_or(1, |t| self.size(t))).max().unwrap_or(0);
            let behind = |s: i64| inside.map_or(false, |l| end > s && end <= l + s && accs.iter().any(|a| a.k.is_empty() && a.ty.is_some()) && accs.iter().all(|a| !a.k.is_empty() || a.ty.is_none() || a.low < l));
            let s = Self::stride(&accs).filter(|s| inside.map_or(false, |l| l < *s) && !behind(*s) && !header);
            // rows that go over the end of an element counted from the pointer are counted from their own first member
            let over = |s: &i64| {
                let end = accs.iter().map(|a| a.low + a.ty.as_ref().map_or(1, |t| self.size(t))).max().unwrap_or(0);
                accs.iter().all(|a| !a.k.is_empty()) && inside.map_or(false, |l| l > 0 && end > *s && end - l <= *s)
            };
            let s = s.filter(|s| !self.whole || !over(s));
            let low = accs.iter().map(|a| a.low).min().unwrap_or(0);
            // `p[i]` and `p[n - 1]` of a pointer that already has the type they are read as
            if let Some(to) = self.cx.vars.get(name).filter(|t| t.ptr == 1 && t.dims.is_empty() && t.base != "void" && step.is_none() && strided).and_then(|t| t.inner()) {
                let z = self.size(&to);
                let one = |a: &Acc| a.low % z == 0 && a.k.iter().all(|k| k.0 % z == 0) && (a.k.is_empty() || a.k.iter().any(|k| k.0.abs() == z)) && a.ty.as_ref().map_or(true, |t| self.size(t) == z && !t.is_float() == !to.is_float());
                if z > 0 && self.cx.unit.record(&to).is_none() && accs.iter().all(one) {
                    self.out.typed.insert(n.clone(), Typed { name: name.clone(), ty: to.pointer(), shift: 0, loaded: false });
                    continue;
                }
            }
            // `p[i - 1]` beside `p[i]`: the row before has the members of the row
            let before = |s: i64| low >= -s && accs.iter().filter(|a| a.low < 0).all(|a| !a.k.is_empty() && accs.iter().any(|b| b.k == a.k && b.low == a.low + s));
            if low < 0 && !s.map_or(false, |s| step.is_none() && before(s)) {
                continue;
            }
            let s = match step {
                Some(z) if strided || accs.iter().any(|a| a.low + a.ty.as_ref().map_or(1, |t| self.size(t)) > z) => continue,
                Some(z) => Some(z),
                None => s,
            };
            // `*out = i;`, all there is of it: no record of one member. GCC 2.x lets a store to a member pass the read of a
            // global, and the plain store holds it back
            if let (false, None, false, Some(to)) = (loaded, step, strided, accs.first().and_then(|a| a.ty.clone())) {
                if accs.iter().all(|a| a.low == 0 && a.ty.as_ref() == Some(&to)) && self.cx.unit.record(&to).is_none() {
                    if self.cx.vars.get(name).map_or(false, |t| t.ptr == 1 && t.base == "void") {
                        self.out.typed.insert(n.clone(), Typed { name: name.clone(), ty: to.pointer(), shift: 0, loaded: false });
                    }
                    continue;
                }
            }
            // rows only handed to calls, from a parameter m2c took for a number: words
            let unread = !loaded && accs.iter().all(|a| a.ty.is_none()) && self.cx.vars.get(name).map_or(false, |t| t.ptr == 0);
            let s = if unread { accs.iter().flat_map(|a| a.k.iter().map(|k| k.0)).min() } else { s };
            let rec = format!("Rec_{name}");
            if let Some(s) = s {
                for a in accs.iter_mut() {
                    let whole = a.low.div_euclid(s);
                    a.low -= whole * s;
                    a.c -= whole * s;
                    if a.k.first().map(|k| k.0) == Some(s) {
                        a.k.remove(0);
                    }
                }
            }
            let made = match s {
                Some(z) if unread => {
                    let ty = Ty { dims: vec![z / 4], ..Ty::of("s32") };
                    let mut n = rec.clone();
                    while self.taken.contains(&n) {
                        n.push('_');
                    }
                    self.taken.insert(n.clone());
                    self.out.records.push((n.clone(), format!("typedef struct {{\n    {};\n}} {n};", ty.declare("unk0"))));
                    self.cx.unit.records.insert(n.clone(), Record { members: vec![Member { name: "unk0".into(), ty, at: 0 }], size: z, align: 4 });
                    self.cx.unit.typedefs.insert(n.clone(), Ty::of(&n));
                    Some(Ty::of(&n))
                }
                _ => self.build(&accs, s, &rec),
            };
            let Some(mut t) = made else { continue };
            // (a sum that is only a value, `x->pos + x->step`, reads no row)
            if let (true, true, Some(z)) = (loaded && accs.iter().any(|a| a.ty.is_some()), !t.dims.is_empty(), s) {
                // rows behind a pointer read from memory: a record of one row
                let mut n = format!("{rec}_row");
                while self.taken.contains(&n) {
                    n.push('_');
                }
                self.taken.insert(n.clone());
                self.out.records.push((n.clone(), format!("typedef struct {{\n    {};\n}} {n};", t.declare("unk0"))));
                self.cx.unit.records.insert(n.clone(), Record { members: vec![Member { name: "unk0".into(), ty: t.clone(), at: 0 }], size: z, align: z.min(4) });
                self.cx.unit.typedefs.insert(n.clone(), Ty::of(&n));
                t = Ty::of(&n);
            }
            if !t.dims.is_empty() {
                // a pointer to rows: `T (*p)[4]` isn't in the subset, so it stays as it is
                continue;
            }
            if loaded {
                self.out.typed.insert(n.clone(), Typed { name: name.clone(), ty: t.pointer(), shift: 0, loaded });
                continue;
            }
            if !self.cx.is_local(name) {
                // a pointer variable of the game: declared again
                if self.cx.name_type(name).map_or(true, |t| t.ptr != 1 || !t.dims.is_empty()) {
                    continue;
                }
                self.out.externs.push((name.clone(), t.pointer()));
                self.out.merged.insert(name.clone());
            }
            self.out.typed.insert(n.clone(), Typed { name: name.clone(), ty: t.pointer(), shift: 0, loaded: false });
        }
    }
}

/// The length of the rows of each symbol that is filled with constants, three rows or more: the places left out repeat, or
/// one column has the same value in all of them while others don't.
pub fn rows(body: &[S], cx: &Cx) -> BTreeMap<String, i64> {
    let mut set: BTreeMap<String, Vec<(i64, i64, i64)>> = BTreeMap::new();
    let mut other: BTreeSet<String> = BTreeSet::new();
    each_expr(body, &mut |e| {
        let (place, value) = match e {
            E::Asg("=", a, v) => (&**a, if let E::Num(v, _) = &**v { Some(*v) } else { None }),
            _ => return,
        };
        let Some((l, t)) = cx.address(place) else { return };
        if let [(E::Un("&", g), 1)] = &l.t[..] {
            match (value, cx.unit.size(&t)) {
                (Some(v), Some(z)) if l.c >= 0 => set.entry(show(g)).or_default().push((l.c, z, v)),
                _ => _ = other.insert(show(g)),
            }
        }
    });
    let mut out = BTreeMap::new();
    for (n, mut v) in set {
        v.sort();
        v.dedup_by_key(|x| x.0);
        let Some(last) = v.last() else { continue };
        let end = last.0 + last.1;
        if other.contains(&n) || v.len() < 6 || v[0].0 != 0 {
            continue;
        }
        let gaps = v.windows(2).any(|w| w[1].0 > w[0].0 + w[0].1);
        let wide = v.iter().map(|x| x.1).max().unwrap_or(1);
        let good = (2..=64).map(|z| z * wide).find(|z| {
            let rows = (end + z - 1) / z;
            if rows < 3 || end <= z * (rows - 1) {
                return false;
            }
            let row = |r: i64| v.iter().filter(move |x| x.0 / z == r).map(move |x| (x.0 % z, x.1)).collect::<Vec<_>>();
            if v.iter().any(|x| x.0 % z + x.1 > *z) || (1..rows).any(|r| row(r) != row(0)) {
                return false;
            }
            let column = |at: i64| v.iter().filter(move |x| x.0 % z == at).map(|x| x.2).collect::<BTreeSet<_>>().len();
            let same = row(0).iter().filter(|c| column(c.0) == 1).count();
            gaps || same > 0 && same < row(0).len()
        });
        if let Some(z) = good {
            out.insert(n, z);
        }
    }
    out
}

/// How the place `navigate` finds is used.
#[derive(Clone, Copy, PartialEq)]
pub enum Use {
    Read,
    Write,
    Both,
}

/// The lvalue at `rest` bytes from `place`, whose type is `cur`; with `want`, the member of that type.
/// Without: the outermost thing that starts there.
pub fn navigate(cx: &Cx, place: E, cur: &Ty, rest: &Lin, want: Option<(&Ty, Use)>, index: &dyn Fn(&E) -> E) -> Option<E> {
    let u = &cx.unit;
    let cur = u.plain(cur);
    if rest.t.is_empty() && rest.c == 0 {
        match want {
            None => return Some(place),
            Some((w, _)) if w.base == cur.base && w.ptr == cur.ptr && w.dims == cur.dims => return Some(place),
            _ => {}
        }
    }
    if !cur.dims.is_empty() {
        let inner = cur.inner()?;
        let z = u.size(&inner).filter(|z| *z > 0)?;
        let (mut mine, mut left): (Vec<_>, Vec<_>) = rest.t.iter().cloned().partition(|t| t.1 % z == 0);
        if let ([(a, k)], true) = (&left[..], mine.is_empty() && !inner.dims.is_empty()) {
            // m[i][i]
            if *k > z {
                (mine, left) = (vec![(a.clone(), k / z * z)], vec![(a.clone(), k % z)]);
            }
        }
        // `t[j][i - 1]` starts before its row, not in the row before
        let row = inner.inner().filter(|_| !inner.dims.is_empty()).and_then(|t| u.size(&t)).unwrap_or(0);
        let back = (-row..0).contains(&rest.c) && left.iter().any(|t| t.1 == row);
        let n = if back { 0 } else { rest.c.div_euclid(z) };
        let bound = cur.dims[0];
        if mine.is_empty() && bound >= 0 && !(0..bound).contains(&n) {
            return None;
        }
        let i = Lin { t: mine.iter().map(|(a, k)| (index(a), k / z)).collect(), c: n };
        let next = Lin { t: left, c: rest.c - n * z };
        return navigate(cx, E::Index(Box::new(place), Box::new(i.show())), &inner, &next, want, index);
    }
    if let Some(r) = u.record(&cur) {
        let has = |m: &&Member| m.at <= rest.c && rest.c < m.at + u.size(&m.ty).unwrap_or(0);
        // an index counted down reaches its array from the far end
        // rows of exactly these strides, counted from 1: `r->points[j][i - 1]` is before the member when `i` is 0
        let rows = |m: &&Member| {
            let mut k: Vec<i64> = rest.t.iter().map(|t| t.1).collect();
            k.sort_by_key(|k| -k);
            let mut ty = m.ty.clone();
            let fits = k.iter().all(|k| {
                let one = if ty.dims.is_empty() { None } else { ty.inner() };
                let same = one.as_ref().and_then(|t| u.size(t)) == Some(*k);
                ty = one.unwrap_or(Ty::of("void"));
                same
            });
            fits && k.len() > 1 && (m.at - k[k.len() - 1]..m.at).contains(&rest.c)
        };
        if let (Some(m), false) = (r.members.iter().find(rows), r.members.iter().any(|m| has(&m) && !m.ty.dims.is_empty())) {
            let next = Lin { t: rest.t.clone(), c: rest.c - m.at };
            let place = match place {
                E::Un("*", p) => E::Mem(p, m.name.clone(), true),
                p => E::Mem(Box::new(p), m.name.clone(), false),
            };
            return navigate(cx, place, &m.ty, &next, want, index);
        }
        let mut m = r.members.iter().find(has)?;
        // an index on a member that isn't an array is one of the array after it, counted from 1: `D_B[i - 1]`
        if !rest.t.is_empty() && m.ty.dims.is_empty() && u.record(&m.ty).is_none() {
            m = r.members.iter().find(|a| a.at > m.at && !a.ty.dims.is_empty() && a.ty.inner().and_then(|t| u.size(&t)).map_or(false, |z| z > 0 && rest.t.iter().all(|t| t.1 % z == 0)))?;
        }
        let next = Lin { t: rest.t.clone(), c: rest.c - m.at };
        let place = match place {
            E::Un("*", p) => E::Mem(p, m.name.clone(), true),
            p => E::Mem(Box::new(p), m.name.clone(), false),
        };
        return navigate(cx, place, &m.ty, &next, want, index);
    }
    // a scalar read as another type of its size
    let (w, how) = want?;
    // `lh` at a word's low half is the word cut to a halfword
    let whole = |t: &Ty| t.ptr == 0 && t.dims.is_empty() && !t.is_float() && u.record(t).is_none();
    if let (Some(z), Some(n), true) = (u.size(&cur), u.size(w), rest.t.is_empty() && how == Use::Read && whole(w) && whole(&cur)) {
        if n < z && z <= 4 && !cx.little && rest.c == z - n {
            return Some(cast(w.clone(), place));
        }
    }
    if rest.t.is_empty() && rest.c == 0 && w.dims.is_empty() && u.size(w) == u.size(&cur) && u.record(w).is_none() {
        if !w.is_float() && !cur.is_float() {
            if how == Use::Write {
                return Some(if w.ptr != cur.ptr && cur.ptr > 0 { un("*", cast(w.pointer(), un("&", place))) } else { place });
            }
            if how == Use::Read && u.size(w) == Some(4) {
                return Some(cast(w.clone(), place));
            }
        }
        return Some(un("*", cast(w.pointer(), un("&", place))));
    }
    None
}
