//! offset_record_globals: globals reached at constant byte offsets, and the scalars that lie inside them, as records with members.
//!
//! ```text
//! extern s32 state;                                     typedef struct { f64 m0; f64 m8; .. s32 m94; } OffsetRecord0;
//! extern char D_8008C190[]; extern s16 D_8008C1A0;      extern OffsetRecord0 state;
//!                                                       ..
//! base = &state;
//! *(f64 *) ((s8 *) base + 0) = ..;                ->    state.m0 = ..;
//! D_8008C1A0 = x;                                       D_8008C190.m10 = x;
//! { char *p = (char *) &D_8008C190;
//!   *(s16 *) (p + 0x12) = y; draw(p); }                 D_8008C190.m12 = y; draw((char *) &D_8008C190);
//! ```
//!
//! A load off a held pointer keeps that pointer in a register over the whole function, and GCC orders a scalar's store against
//! a pointer's differently from a record member's. The accesses change only together: a global with half of them typed scores
//! worse. A base the project renamed has its address from the instruction words of the target's
//! listing.
//!
//! Children: every such global at once, then each alone. Only globals the source itself declares, once.
//!
//! Why no rule: the record is made from every access of a global in the function, through locals and other symbols' addresses.
use super::c_tree::{bodies_mut, cast, id, map_body, map_kids, own, show, un, Ty, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "offset_record_globals";
/// How far from its base a scalar still counts as inside the record.
const REACH: i64 = 0x100;
const ALONE: usize = 6;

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
type Members = BTreeMap<i64, Ty>;

fn global_address(e: &E, d: &Draft) -> bool {
    let mut e = e;
    while let E::Cast(_, a) = e {
        e = a;
    }
    match e {
        E::Un("&", g) => matches!(&**g, E::Id(n) if d.cx.unit.globals.contains_key(n) && !d.cx.is_local(n)),
        E::Id(n) => !d.cx.is_local(n) && d.cx.unit.globals.get(n).is_some_and(|t| !t.dims.is_empty()),
        _ => false,
    }
}

fn swap(e: E, n: &str, by: &E) -> E {
    match e {
        E::Id(ref x) if x == n => by.clone(),
        e => map_kids(e, &mut |k| swap(k, n, by)),
    }
}

fn count(list: &[S], n: &str) -> usize {
    let mut k = 0;
    super::c_tree::each_expr(list, &mut |e| k += matches!(e, E::Id(x) if x == n) as usize);
    k
}

/// `n = &G;` taken out and `&G` read for `n`, when every other mention of `n` stands behind it in the same list.
fn forwarded(list: &mut Vec<S>, n: &str, ty: &Ty, all: usize, d: &Draft) -> bool {
    for k in 0..list.len() {
        if let S::Expr(E::Asg("=", a, v)) = &list[k] {
            if **a == id(n) {
                if !global_address(v, d) || count(&list[k + 1..], n) + 1 != all || list[k + 1..].iter().any(|s| matches!(s, S::Label(_))) && list[..k].iter().any(|s| matches!(s, S::Label(_))) {
                    return false;
                }
                let by = cast(ty.clone(), (**v).clone());
                list.remove(k);
                let mut rest = list.split_off(k);
                map_body(&mut rest, &mut |e| swap(e, n, &by));
                list.append(&mut rest);
                return true;
            }
        }
        if bodies_mut(&mut list[k]).into_iter().any(|b| forwarded(b, n, ty, all, d)) {
            // the block was there for the address: without it, its stores stand beside the ones around it, as the
            // passes that order neighbouring stores need them
            if matches!(&list[k], S::Block(b) if !b.iter().any(|s| matches!(s, S::Decl(_) | S::Raw(_)))) {
                if let S::Block(inner) = list.remove(k) {
                    list.splice(k..k, inner);
                }
            }
            return true;
        }
    }
    false
}

/// A local that only ever holds one global's address is that address.
fn held_once(d: &mut Draft) {
    let mut sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut bad: BTreeSet<String> = d.func.params.iter().map(|p| p.name.clone()).collect();
    super::c_tree::each_expr(&d.body, &mut |e| match e {
        E::Asg(op, a, _) => if let E::Id(n) = &**a {
            *sets.entry(n.clone()).or_default() += 1;
            if *op != "=" {
                bad.insert(n.clone());
            }
        },
        E::Un("&" | "++" | "--", a) | E::Post(_, a) => if let E::Id(n) = &**a {
            bad.insert(n.clone());
        },
        _ => {}
    });
    for (n, _) in sets.into_iter().filter(|(n, k)| *k == 1 && !bad.contains(n)) {
        let Some(ty) = d.cx.vars.get(&n).cloned() else { continue };
        let mut body = std::mem::take(&mut d.body);
        let all = count(&body, &n);
        forwarded(&mut body, &n, &ty, all, d);
        d.body = body;
    }
}

/// `G` and the offset of a place inside it.
fn place(e: &E, d: &Draft) -> Option<(String, i64, Ty)> {
    if matches!(e, E::Cast(..)) {
        return None;
    }
    let (l, ty) = d.cx.address(e)?;
    let [(E::Un("&", g), 1)] = &l.t[..] else { return None };
    let E::Id(n) = &**g else { return None };
    let ty = d.cx.unit.plain(&ty);
    let scalar = ty.dims.is_empty() && !d.cx.is_local(n) && d.cx.unit.record(&ty).is_none() && d.cx.unit.size(&ty).is_some();
    scalar.then(|| (n.clone(), l.c, ty))
}

fn places(e: &E, d: &Draft, out: &mut Vec<(String, i64, Ty)>) {
    if let Some(p) = place(e, d) {
        out.push(p);
        return;
    }
    super::c_tree::kids(e).into_iter().for_each(|k| places(k, d, out));
}

fn named_address(n: &str) -> Option<i64> {
    let at = n.rfind('_')? + 1;
    (n.len() - at == 8 && n[at..].starts_with('8')).then(|| i64::from_str_radix(&n[at..], 16).ok())?
}

/// Where the listing's symbols are, from the instruction words beside them: `/* 27C64 80027C64 3C028009 */ lui $v0, %hi(panel)` and
/// `/* .. 2450ED80 */ addiu $s0, $v0, %lo(panel)` put `panel` at 0x8008ED80 whatever it is called.
fn listed(asm: &str) -> BTreeMap<String, i64> {
    let (mut high, mut low): (BTreeMap<&str, i64>, BTreeMap<&str, i64>) = Default::default();
    for line in asm.lines() {
        let Some((note, code)) = line.trim_start().strip_prefix("/*").and_then(|l| l.split_once("*/")) else { continue };
        let Some(word) = note.split_whitespace().last().filter(|w| w.len() == 8).and_then(|w| i64::from_str_radix(w, 16).ok()) else { continue };
        for (kind, to) in [("%hi(", &mut high), ("%lo(", &mut low)] {
            if let Some(n) = code.split_once(kind).and_then(|x| x.1.split_once(')')).map(|x| x.0).filter(|n| !n.contains(['+', '-', ' '])) {
                to.insert(n, word & 0xFFFF);
            }
        }
    }
    high.into_iter().filter_map(|(n, h)| low.get(n).map(|l| (n.to_string(), (h << 16) + if *l >= 0x8000 { l - 0x10000 } else { *l }))).collect()
}

struct Found {
    members: Members,
    /// Scalars that are members here: their names and offsets.
    inside: BTreeMap<String, i64>,
}

fn found(d: &Draft, asm: &str, given: &dyn Fn(&str) -> bool) -> BTreeMap<String, Found> {
    let mut all = vec![];
    let mut mentions: BTreeSet<String> = BTreeSet::new();
    super::c_tree::each(&d.body, &mut |s| own(s).into_iter().for_each(|e| places(e, d, &mut all)));
    super::c_tree::each_expr(&d.body, &mut |e| if let E::Id(n) = e {
        if !d.cx.is_local(n) && d.cx.unit.globals.contains_key(n) {
            mentions.insert(n.clone());
        }
    });
    // an object whose address the function takes is its own, however near it lies (`p = &rows;` for the array behind the record)
    let mut taken: BTreeSet<String> = BTreeSet::new();
    super::c_tree::each_expr(&d.body, &mut |e| if let E::Un("&", g) = e {
        if let E::Id(n) = &**g {
            taken.insert(n.clone());
        }
    });
    let is_scalar = |n: &str| !taken.contains(n) && all.iter().any(|p| p.0 == n) && all.iter().all(|p| p.0 != n || p.1 == 0) && d.cx.unit.globals[n].dims.is_empty();
    let mut at: BTreeMap<String, i64> = mentions.iter().filter_map(|n| Some((n.clone(), named_address(n)?))).collect();
    for (n, a) in listed(asm) {
        if mentions.contains(&n) {
            at.entry(n).or_insert(a);
        }
    }
    let mut out: BTreeMap<String, Found> = BTreeMap::new();
    let base = |n: &str| given(n) && !is_scalar(n);
    let mut wrong = BTreeSet::new();
    for (n, k, ty) in &all {
        let (to, off, inside) = if base(n) {
            (n.clone(), *k, false)
        } else {
            let Some(a) = at.get(n).filter(|_| is_scalar(n)) else { continue };
            // the nearest base below it
            let Some((b, v)) = at.iter().filter(|(b, v)| base(b) && **v < *a && *a - **v < REACH).max_by_key(|x| *x.1) else { continue };
            (b.clone(), a - v, true)
        };
        let f = out.entry(to.clone()).or_insert_with(|| Found { members: Members::new(), inside: BTreeMap::new() });
        if off < 0 || f.members.insert(off, ty.clone()).is_some_and(|was| show_type(&was) != show_type(ty)) {
            wrong.insert(to);
        } else if inside {
            f.inside.insert(n.clone(), off);
        }
    }
    out.retain(|n, f| {
        let mut end = 0;
        let apart = f.members.iter().all(|(k, t)| {
            let size = d.cx.unit.size(t).unwrap_or(1);
            let fits = *k >= end && k % size == 0;
            end = k + size;
            fits
        });
        apart && !wrong.contains(n) && f.members.keys().any(|k| *k > 0)
    });
    out
}

fn show_type(t: &Ty) -> String {
    t.declare("x")
}

/// Every place of the globals in `take` as its member, and what is left of their names as an address of the old type.
fn typed(e: E, d: &Draft, take: &BTreeMap<&String, &Found>) -> E {
    let member = |g: &str, k: i64| E::Mem(Box::new(id(g)), format!("m{k:X}"), false);
    if let Some((n, k, _)) = place(&e, d) {
        if take.contains_key(&n) {
            return member(&n, k);
        }
        if let Some((g, f)) = take.iter().find(|(_, f)| f.inside.contains_key(&n)) {
            return member(g, f.inside[&n]);
        }
    }
    let old = |n: &str| {
        let mut t = d.cx.unit.globals[n].clone();
        t.quals.clear();
        if t.dims.is_empty() { t.pointer() } else { Ty { dims: vec![], ..t }.pointer() }
    };
    match e {
        E::Un("&", g) if matches!(&*g, E::Id(n) if take.contains_key(n)) => cast(old(&show(&g)), E::Un("&", g)),
        E::Id(n) if take.contains_key(&n) => cast(old(&n), un("&", id(&n))),
        e => map_kids(e, &mut |k| typed(k, d, take)),
    }
}

/// Where the source declares `n`, when it does so once and names it nowhere else above the function.
fn declared(above: &str, n: &str) -> Option<(usize, usize)> {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let at: Vec<usize> = above.match_indices(n).map(|m| m.0).filter(|&k| !word(above[..k].chars().last()) && !word(above[k + n.len()..].chars().next())).collect();
    let [at] = at[..] else { return None };
    let from = above[..at].rfind(['\n', ';']).map_or(0, |k| k + 1);
    let to = at + above[at..].find(';')? + 1;
    let line = &above[from..to];
    (line.trim_start().starts_with("extern ") && !line.contains([',', '(', '{', '\n'])).then_some((from, to))
}

fn child(source: &[char], d: &mut Draft, above: &str, take: &BTreeMap<&String, &Found>) -> Option<Text> {
    let mut body = d.body.clone();
    map_body(&mut body, &mut |e| typed(e, d, take));
    let mut records = vec![];
    for (i, (n, f)) in take.iter().enumerate() {
        let mut t = "typedef struct {\n".to_string();
        let mut end = 0;
        for (k, ty) in &f.members {
            let size = d.cx.unit.size(ty)?;
            // what the compiler would pad itself needs no filler
            if (end + size - 1) / size * size < *k {
                t.push_str(&format!("    u8 pad{end:X}[0x{:X}];\n", k - end));
            }
            t.push_str(&format!("    {};\n", ty.declare(&format!("m{k:X}"))));
            end = k + size;
        }
        records.push(format!("{t}}} OffsetRecord{i};\nextern OffsetRecord{i} {n};"));
    }
    let (was, held) = (std::mem::replace(&mut d.body, body), d.above.clone());
    d.above.extend(records);
    let made: String = render(source, d).into_iter().collect();
    d.body = was;
    d.above = held;
    let mut cuts: Vec<(usize, usize)> = take.keys().filter_map(|n| declared(above, n)).collect();
    cuts.sort();
    let mut out = String::new();
    let mut from = 0;
    for (a, b) in cuts {
        out.push_str(&made[from..a]);
        from = b;
    }
    out.push_str(&made[from..]);
    Some(cs(&out))
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (n, listing): (String, String) = (name.iter().collect(), asm.iter().collect());
    let Some(mut d) = load_plain(source, header, &n) else { return vec![] };
    let above: String = source[..d.func.start].iter().collect();
    if above.contains("OffsetRecord") {
        return vec![];
    }
    held_once(&mut d);
    let all = found(&d, &listing, &|g| declared(&above, g).is_some());
    let mut out: Vec<(Text, Text)> = vec![];
    let whole: BTreeMap<&String, &Found> = all.iter().collect();
    let mut sets = vec![whole];
    if all.len() > 1 {
        sets.extend(all.iter().take(ALONE).map(|x| BTreeMap::from([x])));
    }
    for take in sets.iter().filter(|t| !t.is_empty()) {
        if let Some(made) = child(source, &mut d, &above, take) {
            if made != source && !out.iter().any(|o| o.1 == made) {
                out.push((cs(FAMILY), made));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "offset_record_globals.variants" {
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

    const DRAFT: &str = "extern s32 state;\nextern char D_80002000[];\nextern s16 D_80002010;\nextern s32 other;\nvoid draw();\nvoid step(s32 arg0) {\n    s32 *base;\n    f64 t;\n\n    base = &state;\n    if (*(s32 *) ((s8 *) base + 0x14) != 0) {\n        t = *(f64 *) ((s8 *) base + 0) + *(f64 *) ((s8 *) base + 8);\n        *(f64 *) ((s8 *) base + 0) = t;\n    }\n    D_80002010 = arg0;\n    { char *p = (char *) &D_80002000; *(s16 *) (p + 0x12) = other; draw((s32) p); }\n}\n";

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("step"), &[], &cs(asm)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn a_held_address_and_a_scalar_inside_are_members() {
        let out = all(DRAFT, "");
        assert_eq!(out.len(), 3);
        let one = &out[0];
        assert!(one.contains("    f64 m0;\n    f64 m8;\n    u8 pad10[0x4];\n    s32 m14;\n}"), "{one}");
        assert!(one.contains("    if (state.m14 != 0) {\n        t = state.m0 + state.m8;\n        state.m0 = t;\n"), "{one}");
        assert!(one.contains("D_80002000.m10 = arg0;") && one.contains("D_80002000.m12 = other;"), "{one}");
        assert!(one.contains("&D_80002000)") && !one.contains("base") && !one.contains("extern s32 state;") && !one.contains("extern char D_80002000[]"), "{one}");
        assert!(one.contains("extern s32 other;"), "{one}");
        // the block that only held the address is gone with it
        assert!(one.contains("D_80002000.m10 = arg0;\n    D_80002000.m12 = other;\n    draw("), "{one}");
        // alone, the other global stays as it was
        assert!(out.iter().any(|o| o.contains("state.m0 = t") && o.contains("extern char D_80002000[]")), "{out:?}");
    }

    #[test]
    fn a_renamed_base_has_its_address_from_the_listing() {
        let named = DRAFT.replace("D_80002000", "panel");
        let asm = "/* 0 80001000 3C048000 */  lui $a0, %hi(panel)\n/* 4 80001004 24842000 */  addiu $a0, $a0, %lo(panel)\n";
        assert!(all(&named, asm)[0].contains("panel.m10 = arg0;"));
        assert!(all(&named, "")[0].contains("D_80002010 = arg0;"));
    }

    #[test]
    fn a_neighbour_whose_address_is_taken_is_no_member() {
        let text = DRAFT.replace("extern s16 D_80002010;", "extern s16 D_80002010;\nextern s16 D_80002020;").replace("    D_80002010 = arg0;", "    D_80002010 = arg0;\n    draw(&D_80002020);");
        let one = all(&text, "").remove(0);
        assert!(one.contains("draw(&D_80002020);") && one.contains("D_80002000.m10 = arg0;") && !one.contains("m20"), "{one}");
    }

    #[test]
    fn a_reassigned_pointer_mixed_types_and_a_header_global_stay() {
        assert!(!all(&DRAFT.replace("    D_80002010 = arg0;", "    base = &other;\n    D_80002010 = arg0;"), "").iter().any(|o| o.contains("state.m")));
        assert!(!all(&DRAFT.replace("*(f64 *) ((s8 *) base + 0) = t;", "*(s32 *) ((s8 *) base + 0) = t;"), "").iter().any(|o| o.contains("state.m")));
        let body = DRAFT.replace("extern s32 state;\n", "");
        let out = variants(&cs(&body), &cs("step"), &cs("extern s32 state;\n"), &[]);
        assert!(!out.iter().any(|o| o.1.iter().collect::<String>().contains("state.m")));
    }
}
