//! Rust-only repair: every 4x4 matrix of the frame that m2c shows as loose slots, in one child.
//!
//! ```text
//! f32 sp10; f32 sp50; f32 sp90[3]; f32 spA0[3]; f32 spB0[3];      f32 sp10[4][4]; f32 sp50[4][4]; f32 sp90[4][4];
//! identity(sp90); sp90[1] = a; spA0[2] = b;                   ->  identity(sp90); sp90[0][1] = a; sp90[1][2] = b;
//! multiply(sp90, &sp50, &sp10);                                   multiply(sp90, sp50, sp10);
//! ```
//!
//! m2c declares what it sees of a slot: a scalar when only its address is passed, short rows when their words are set. The
//! name says where the slot is. A slot whose address goes to a call is a matrix when 0x40 bytes fit before the next such slot, or before
//! the registers the target's prologue saves, and one of the two is exactly where the matrix ends for two of them at least. Slots
//! inside it are its elements. All at once: with one matrix short the frame is still wrong and the step scores no better.
//!
//! Children: `[4][4]` with a matrix's first call on its own (`identity(m);`) through an inline forwarder, `[4][4]`, `[16]`. The forwarder
//! is `frame_matrix_first_call_inline_forwarder`'s, whose step pays only once the matrices are declared and theirs only with it.
//!
//! On a 320-instruction Nintendo 64 shard drawer (KMC GCC 2.7.2 `-O2 -mips3`) with five of them, no family sized the slots. Written so, the
//! search goes on where it stood still: 2834 -> 1853, the matrices alone 3106.
//!
//! Why no rule: the end of a slot is the next passed one's name less its own, over any number of slots, with the frame's end from the
//! prologue; a rule's sites compare no two names' numbers.
use super::c_tree::*;
use super::draft_tree::*;
use super::RustRepairMeta;
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 57,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_matrices_from_slots";
const SIZE: i64 = 0x40;
type Text = Vec<char>;

/// Where m2c's `sp1A0` is, from the stack pointer.
fn slot(name: &str) -> Option<i64> {
    let digits = name.strip_prefix("sp")?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c))).then(|| i64::from_str_radix(digits, 16).ok())?
}

/// Where the locals end: the lowest register the prologue saves.
fn locals_end(asm: &str) -> Option<i64> {
    let mut end: Option<i64> = None;
    let mut framed = false;
    for line in asm.lines().take(60) {
        let mut words = line.split_whitespace().skip_while(|w| !matches!(*w, "addiu" | "sw" | "sd" | "sdc1"));
        let Some(op) = words.next() else { continue };
        let rest: Vec<&str> = words.map(|w| w.trim_end_matches(',')).collect();
        if op == "addiu" {
            framed |= rest.starts_with(&["$sp", "$sp"]);
            continue;
        }
        let [register, place] = rest[..] else { continue };
        let kept = register == "$ra" || register == "$fp" || register.starts_with("$s") || register.strip_prefix("$f").and_then(|n| n.parse::<u32>().ok()).map_or(false, |n| n >= 20);
        let at = place.strip_suffix("($sp)").and_then(number);
        if let (true, true, Some(at)) = (framed, kept, at) {
            end = Some(end.map_or(at, |e| e.min(at)));
        }
    }
    end
}

/// Each matrix's start, and the name of its slot.
fn matrices(d: &Draft, asm: &str) -> BTreeMap<i64, String> {
    let slots: BTreeMap<String, (i64, &Var)> = d.locals.iter().filter_map(|v| Some((v.name.clone(), (slot(&v.name)?, v)))).collect();
    let mut passed: BTreeSet<i64> = BTreeSet::new();
    each_expr(&d.body, &mut |e| {
        if let E::Call(_, args) = e {
            for a in args {
                let mut a = a;
                while let E::Cast(t, b) = a {
                    if t.ptr == 0 {
                        break;
                    }
                    a = b;
                }
                let (name, by_name) = match a {
                    E::Un("&", s) => (&**s, false),
                    a => (a, true),
                };
                if let E::Id(n) = name {
                    if let Some((at, v)) = slots.get(n) {
                        if !by_name || !v.ty.dims.is_empty() {
                            passed.insert(*at);
                        }
                    }
                }
            }
        }
    });
    let end = locals_end(asm);
    let float = |v: &Var| v.ty.ptr == 0 && v.ty.func.is_none() && v.ty.dims.len() < 2 && matches!(v.ty.base.as_str(), "f32" | "float" | "M2C_UNK" | "M2C_UNK32");
    let mut out = BTreeMap::new();
    let mut exact = 0;
    for (name, (at, v)) in &slots {
        if !passed.contains(at) || !float(v) || v.init.is_some() {
            continue;
        }
        let next = passed.range(at + 1..).next().copied().or(end);
        let inside = slots.values().filter(|(o, _)| *o > *at && *o < at + SIZE);
        // up to 4 bytes to line the saved registers up
        let fits = next.map_or(false, |n| n >= at + SIZE);
        if fits && inside.into_iter().all(|(o, v)| float(v) && v.ty.base != "M2C_UNK" && v.init.is_none() && (o - at) % 4 == 0) {
            exact += next.map_or(false, |n| n < at + SIZE + 8) as usize;
            out.insert(*at, name.clone());
        }
    }
    if exact < 2 {
        out.clear();
    }
    out
}

fn rows(d: &Draft, source: &[char], found: &BTreeMap<i64, String>, flat: bool, forward: bool) -> Option<Text> {
    let element = |at: i64, k: i64| -> Option<E> {
        let (start, name) = found.range(..=at).next_back()?;
        let k = (at - start) / 4 + k;
        let index = |a: E, k: i64| E::Index(a.into(), num(k).into());
        (0..16).contains(&k).then(|| if flat { index(id(name), k) } else { index(index(id(name), k / 4), k % 4) })
    };
    let arrays: BTreeSet<&String> = d.locals.iter().filter(|v| !v.ty.dims.is_empty()).map(|v| &v.name).collect();
    let inside = |n: &str| slot(n).filter(|at| found.range(..=*at).next_back().map_or(false, |(s, _)| at - s < SIZE) && d.locals.iter().any(|v| v.name == n));
    let mut wrong = false;
    let mut body = d.body.clone();
    fn go(e: E, f: &mut dyn FnMut(&E) -> Option<E>) -> E {
        match f(&e) {
            Some(e) => e,
            None => map_kids(e, &mut |k| go(k, f)),
        }
    }
    map_body(&mut body, &mut |e| {
        go(e, &mut |e| match e {
            E::Un("&", a) => match &**a {
                E::Id(n) if found.values().any(|m| m == n) && !arrays.contains(n) => Some(id(n)),
                _ => None,
            },
            E::Index(a, k) => match (&**a, &**k) {
                (E::Id(n), E::Num(k, _)) if arrays.contains(n) => inside(n).map(|at| element(at, *k).unwrap_or_else(|| {
                    wrong = true;
                    e.clone()
                })),
                (E::Id(n), _) if inside(n).is_some() => {
                    wrong = true;
                    None
                }
                _ => None,
            },
            E::Id(n) => {
                let at = inside(n)?;
                if arrays.contains(n) {
                    // the matrix by its name; another row's address
                    if found.values().any(|m| m == n) { None } else { element(at, 0).map(|e| un("&", e)) }
                } else {
                    element(at, 0)
                }
            }
            _ => None,
        })
    });
    if wrong {
        return None;
    }
    let mut d = Draft { cx: super::loop_types::Cx { unit: d.cx.unit.clone(), vars: d.cx.vars.clone(), func_params: d.cx.func_params.clone(), little: d.cx.little }, func: d.func.clone(), locals: d.locals.clone(), body, externs: vec![], above: vec![] };
    d.locals.retain(|v| inside_of(found, &v.name).map_or(true, |m| m == v.name));
    for v in &mut d.locals {
        if found.values().any(|m| *m == v.name) {
            v.ty = Ty { dims: if flat { vec![16] } else { vec![4, 4] }, ..Ty::of("f32") };
        }
    }
    if forward && !first_call_forwarded(&mut d, found) {
        return None;
    }
    Some(render(source, &d))
}

/// `identity(m);`, the first use of a matrix that later calls take too, through a `static inline` of one line: the parameter is a
/// pseudo of its own, so GCC makes the address again for the other calls and not once in a saved register.
fn first_call_forwarded(d: &mut Draft, found: &BTreeMap<i64, String>) -> bool {
    let mut calls: Vec<String> = vec![];
    for m in found.values() {
        let mut uses_so_far = 0;
        let mut first = None;
        each(&d.body, &mut |s| {
            for e in own(s) {
                if uses(e, m) {
                    if let (0, S::Expr(E::Call(g, args))) = (uses_so_far, s) {
                        if let (E::Id(g), [E::Id(n)]) = (&**g, &args[..]) {
                            first = (n == m).then(|| g.clone());
                        }
                    }
                    uses_so_far += 1;
                }
            }
        });
        if let (Some(g), true) = (first, uses_so_far > 1) {
            if !calls.contains(&g) && !d.cx.unit.globals.contains_key(&format!("{g}_frame")) {
                calls.push(g);
            }
        }
    }
    for g in &calls {
        let own = format!("{g}_frame");
        d.above.push(format!("static inline void {own}(void *m) {{ {g}(m); }}\n"));
        map_body(&mut d.body, &mut |e| match e {
            E::Call(f, args) if *f == id(g) && args.len() == 1 && matches!(&args[0], E::Id(n) if found.values().any(|m| m == n)) => E::Call(id(&own).into(), args),
            e => e,
        });
    }
    !calls.is_empty()
}

/// The matrix a slot is in.
fn inside_of(found: &BTreeMap<i64, String>, n: &str) -> Option<String> {
    let at = slot(n)?;
    found.range(..=at).next_back().filter(|(s, _)| at - *s < SIZE).map(|(_, m)| m.clone())
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let asm: String = asm.iter().collect();
    let Some(d) = load_up_to(source, header, &name, 30000) else { return vec![] };
    let found = matrices(&d, &asm);
    if found.is_empty() {
        return vec![];
    }
    [(false, true), (false, false), (true, false)].iter().filter_map(|(flat, forward)| rows(&d, source, &found, *flat, *forward)).map(|t| (super::cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_matrices_from_slots.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "addiu $sp, $sp, -0xF0\nsw $ra, 0xD4($sp)\nsw $s0, 0xD0($sp)\n";

    fn children(locals: &str, body: &str) -> Vec<String> {
        let source = format!("typedef signed int s32;\ntypedef float f32;\ntypedef s32 M2C_UNK;\nvoid clear(void *);\nvoid mul(void *, void *, void *);\nvoid f(f32 a) {{\n{locals}\n{body}\n}}\n");
        let text = |t: &str| t.chars().collect::<Text>();
        variants(&text(&source), &text("f"), &[], &text(ASM)).into_iter().map(|(_, t)| t.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn slots_are_the_elements_of_the_matrix_they_are_in() {
        let found = children("f32 sp10; f32 sp50[3]; f32 sp60[3]; f32 sp84; M2C_UNK sp90; s32 k;", "k = 1; clear(sp50); sp50[2] = a; sp60[1] = -a; sp84 = 1.0f; mul(sp50, &sp10, &sp90); clear(&sp10);");
        assert_eq!(found.len(), 3);
        assert!(found[1].contains("clear(sp50); sp50[0][2] = a; sp50[1][1] = -a; sp50[3][1] = 1.0f; mul(sp50, sp10, sp90);"), "{}", found[1]);
        assert!(found[1].contains("f32 sp90[4][4];") && !found[1].contains("sp60"), "{}", found[1]);
        assert!(found[0].contains("static inline void clear_frame(void *m) { clear(m); }") && found[0].contains("clear_frame(sp50); sp50[0][2] = a;"), "{}", found[0]);
        assert!(found[2].contains("sp50[5] = -a;"), "{}", found[2]);
    }

    #[test]
    fn slots_that_no_matrix_fits_stay() {
        // 0x30 bytes apart
        assert!(children("f32 sp10; f32 sp40; f32 sp90;", "clear(&sp10); clear(&sp40); mul(&sp10, &sp40, &sp90); sp90 = a;").is_empty());
        // an integer inside, and only one exact end
        assert!(children("f32 sp10; s32 sp20; f32 sp50;", "clear(&sp10); sp20 = 1; clear(&sp50);").is_empty());
        // an element past the row m2c declared, at a variable
        assert!(children("f32 sp50[3]; f32 sp90; s32 k;", "clear(sp50); clear(&sp90); sp50[k] = a;").is_empty());
    }
}
