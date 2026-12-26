//! Rust-only repair: frame arrays m2c reaches as displacements off another local's address, declared and used by name.
//!
//! ```text
//! s32 sp10;                                        s32 sp10;
//!                                                  u16 sp20[64];
//! init(&sp10);                                     u16 spA0[64];
//! p = &sp10;                                       init(&sp10);
//! if (M2C_FIELD(((s32 *)((u8 *)&sp10 + i * 2)),    p = spA0;
//!         u16 *, 0x10) == x) { ..            ->    if (sp20[i] == x) { ..
//! M2C_FIELD(p, s16 *, 0x90) = x;                   *p = x;
//! p += 2;                                          p += 1;
//! ```
//!
//! GCC keeps one register for the address of the frame's first object and reaches the later ones by displacement, so
//! m2c shows every access off the first local and never declares the arrays: the frame comes out too small. Each distinct
//! displacement is an array, which ends at the next one, at the next declared home or at the saved registers.
//!
//! Children: the pointers kept (`*p = x; p += 1;`), and, where a counter steps with a pointer in every run of
//! statements, the counter's subscripts in its place (`spA0[n] = x; n += 1;`).
//!
//! Faithfulness: every use of a pointer taken from the scalar's address must be an access at one displacement of one
//! width, a step by whole elements, or a copy to another such pointer; anything else, no child.
//!
//! Case: an N64 audio thread (KMC GCC 2.7.2 -O2) with two `u16[64]` lists after its message.
//!
//! Rule capability considered: `{=hex(..)}` names a slot, but a rule cannot find an array's end from the other
//! displacements and homes, follow a pointer's copies, or compare the steps of two locals run by run.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_arrays_past_a_scalar",
    families: &["frame_arrays_past_a_scalar", "frame_arrays_past_a_scalar_by_counter"],
    needs: &["source", "name", "asm"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Span = (usize, usize);

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn width(ty: &str) -> Option<i64> {
    match ty {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        "f64" => Some(8),
        _ => None,
    }
}

/// The lowest frame offset a callee-saved register is stored at.
fn save_area(asm: &[char]) -> Option<i64> {
    let asm = text(asm);
    finditer(&re(r"(?m)\b(?:sw|sd|sdc1|swc1)\s+\$(?:ra|s\d|fp|fs\d)\s*,\s*(?P<k>0x[0-9A-Fa-f]+|\d+)\(\$sp\)"), &cs(&asm), 0, asm.chars().count())
        .iter()
        .filter_map(|m| number(&text(group(&cs(&asm), m, 1))))
        .min()
}

struct Array {
    ty: String,
    unsigned: bool,
}

/// One pointer family: every local copied from the scalar's address, with its uses.
struct Walk {
    at: i64,
    names: BTreeSet<String>,
    accesses: Vec<(Span, String)>,
    /// `(span, target, source, elements)`: `target = source + elements`.
    steps: Vec<(Span, String, String, i64)>,
    starts: Vec<(Span, String)>,
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for (family, counters) in [("frame_arrays_past_a_scalar", false), ("frame_arrays_past_a_scalar_by_counter", true)] {
        if let Some(child) = build(source, name, asm, counters) {
            if !out.iter().any(|o| o.1 == child) {
                out.push((cs(family), child));
            }
        }
    }
    out
}

fn build(source: &[char], name: &[char], asm: &[char], counters: bool) -> Option<Text> {
    let part = view(source, name)?;
    let (start, end) = (part.opening + 1, part.end);
    let clean = &part.clean;
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    let mut homes: BTreeMap<i64, Span> = BTreeMap::new();
    for m in all(&format!(r"(?m)^[ \t]*{IDENT}(?: \**|[ \t]+)sp(?P<o>[0-9A-F]+)(?:\[[^;]*\])?;[ \t]*\n")) {
        homes.insert(i64::from_str_radix(&text(group(clean, &m, 1)), 16).ok()?, (m[0]?, m[1]?));
    }
    let mut arrays: BTreeMap<i64, Array> = BTreeMap::new();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut note = |at: i64, ty: &str| -> bool {
        let unsigned = ty.starts_with('u');
        match arrays.get_mut(&at) {
            Some(a) if width(&a.ty) != width(ty) => false,
            Some(a) => {
                if unsigned && !a.unsigned {
                    *a = Array { ty: ty.to_string(), unsigned };
                }
                true
            }
            None => {
                arrays.insert(at, Array { ty: ty.to_string(), unsigned });
                true
            }
        }
    };
    // By index: `M2C_FIELD((&spNN + i * w), T *, K)`, through whatever byte casts.
    let cast = r"(?:\([su](?:8|32) \*\)\s*)?";
    for m in all(&format!(
        r"M2C_FIELD\(\(?{cast}\({cast}&sp(?P<x>[0-9A-F]+) \+ \(?(?P<i>{IDENT}) \* (?P<w>\d+)\)?\)\)?, (?P<t>[suf]\d+) \*, (?P<k>0x[0-9A-Fa-f]+|\d+)\)"
    )) {
        let g = |k: usize| text(group(clean, &m, k));
        let at = i64::from_str_radix(&g(1), 16).ok()? + number(&g(5))?;
        if width(&g(4)) != number(&g(3)) || !note(at, &g(4)) {
            return None;
        }
        edits.push((m[0]?, m[1]?, cs(&format!("sp{at:X}[{}]", g(2)))));
    }
    // Through pointers that start at the scalar's address.
    let mut walks: Vec<Walk> = vec![];
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for m in all(&format!(r"(?m)^[ \t]*(?P<p>{IDENT}) = &sp(?P<x>[0-9A-F]+);")) {
        let p = text(group(clean, &m, 1));
        if seen.contains(&p) {
            continue;
        }
        let x = i64::from_str_radix(&text(group(clean, &m, 2)), 16).ok()?;
        if let Some(walk) = follow(clean, (start, end), &p, x) {
            seen.extend(walk.names.iter().cloned());
            if !walk.accesses.iter().all(|a| note(walk.at, &a.1)) {
                return None;
            }
            walks.push(walk);
        }
    }
    if arrays.is_empty() || arrays.keys().any(|at| homes.contains_key(at)) {
        return None;
    }
    // Where each ends, eight-aligned as the frame's objects are.
    let save = save_area(asm);
    let mut decls: BTreeMap<usize, String> = BTreeMap::new();
    for (&at, a) in &arrays {
        let next = homes.range(at + 1..).next().map(|h| *h.0);
        let other = arrays.range(at + 1..).next().map(|h| *h.0);
        let stop = [next, other, save].into_iter().flatten().filter(|&s| s > at).min()? / 8 * 8;
        let count = (stop - at) / width(&a.ty)?;
        if !(2..=0x1000).contains(&count) {
            return None;
        }
        let place = homes.range(..at).next_back()?.1 .1;
        decls.entry(place).or_default().push_str(&format!("    {} sp{at:X}[{count}];\n", a.ty));
    }
    for (place, lines) in decls {
        edits.push((place, place, cs(&lines)));
    }
    let mut any_counter = false;
    for walk in &walks {
        let ty = &arrays[&walk.at].ty;
        let counted = if counters { by_counter(clean, (start, end), walk) } else { None };
        any_counter |= counted.is_some();
        match counted {
            Some(more) => {
                edits.extend(more);
                for n in &walk.names {
                    let d = finditer(&re(&format!(r"(?m)^[ \t]*{IDENT} \**\s*{n};[ \t]*\n")), clean, start, end).into_iter().next()?;
                    edits.push((d[0]?, d[1]?, vec![]));
                }
            }
            None => {
                for (span, p) in &walk.starts {
                    edits.push((span.0, span.1, cs(&format!("{p} = sp{:X};", walk.at))));
                }
                for (span, _) in &walk.accesses {
                    let p = re(&format!(r"\(({IDENT})")).search(slice(clean, span.0, span.1), 0)?;
                    let p = text(group(slice(clean, span.0, span.1), &p, 1));
                    edits.push((span.0, span.1, cs(&format!("*{p}"))));
                }
                for (span, to, from, n) in &walk.steps {
                    let line = if to == from { format!("{to} += {n};") } else if *n == 0 { format!("{to} = {from};") } else { format!("{to} = {from} + {n};") };
                    edits.push((span.0, span.1, cs(&line)));
                }
                for n in &walk.names {
                    let d = finditer(&re(&format!(r"(?m)^[ \t]*{IDENT} \**\s*{n};")), clean, start, end).into_iter().next()?;
                    edits.push((d[0]?, d[1]?, cs(&format!("    {ty} *{n};"))));
                }
            }
        }
    }
    if counters && !any_counter {
        return None;
    }
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    let out = edit(source, &edits);
    (out != source).then_some(out)
}

/// Every use of `first` and of the locals copied from it, or nothing when one is not understood.
fn follow(clean: &[char], (start, end): Span, first: &str, x: i64) -> Option<Walk> {
    let mut names: BTreeSet<String> = BTreeSet::from([first.to_string()]);
    let cast = r"(?:\([su]8 \*\)\s*)?";
    let copy = |n: &str| re(&format!(r"\b(?P<t>{IDENT}) = {cast}{n}(?: \+ (?P<s>0x[0-9A-Fa-f]+|\d+))?;"));
    loop {
        let mut more = names.clone();
        for n in &names {
            for m in finditer(&copy(n), clean, start, end) {
                more.insert(text(group(clean, &m, 1)));
            }
        }
        if more == names {
            break;
        }
        names = more;
    }
    let mut walk = Walk { at: 0, names: names.clone(), accesses: vec![], steps: vec![], starts: vec![] };
    let mut offsets = BTreeSet::new();
    let mut bytes: Vec<(Span, String, String, i64)> = vec![];
    let mut known: Vec<Span> = vec![];
    for n in &names {
        for m in finditer(&re(&format!(r"M2C_FIELD\({n}, (?P<t>[suf]\d+) \*, (?P<k>0x[0-9A-Fa-f]+|\d+)\)")), clean, start, end) {
            offsets.insert(number(&text(group(clean, &m, 2)))?);
            walk.accesses.push(((m[0]?, m[1]?), text(group(clean, &m, 1))));
        }
        for m in finditer(&copy(n), clean, start, end) {
            let s = if m[4].is_some() { number(&text(group(clean, &m, 2)))? } else { 0 };
            bytes.push(((m[0]?, m[1]?), text(group(clean, &m, 1)), n.clone(), s));
        }
        for m in finditer(&re(&format!(r"\b{n} \+= (?P<s>0x[0-9A-Fa-f]+|\d+);")), clean, start, end) {
            bytes.push(((m[0]?, m[1]?), n.clone(), n.clone(), number(&text(group(clean, &m, 1)))?));
        }
        for m in finditer(&re(&format!(r"\b{n} = &sp{x:X};")), clean, start, end) {
            walk.starts.push(((m[0]?, m[1]?), n.clone()));
        }
        let d = finditer(&re(&format!(r"(?m)^[ \t]*{IDENT} \**\s*{n};")), clean, start, end).into_iter().next()?;
        known.push((d[0]?, d[1]?));
    }
    let [at] = offsets.iter().copied().collect::<Vec<_>>()[..] else { return None };
    let w = width(&walk.accesses.first()?.1)?;
    if walk.accesses.iter().any(|a| width(&a.1) != Some(w)) || bytes.iter().any(|b| b.3 % w != 0) || bytes.is_empty() {
        return None;
    }
    walk.at = x + at;
    walk.steps = bytes.into_iter().map(|(s, t, f, b)| (s, t, f, b / w)).collect();
    known.extend(walk.accesses.iter().map(|a| a.0));
    known.extend(walk.steps.iter().map(|a| a.0));
    known.extend(walk.starts.iter().map(|a| a.0));
    for n in &names {
        for u in finditer(&re(&format!(r"\b{n}\b")), clean, start, end) {
            if !known.iter().any(|k| k.0 <= u[0].unwrap_or(0) && u[0].unwrap_or(0) < k.1) {
                return None;
            }
        }
    }
    Some(walk)
}

/// The pointer's accesses as subscripts of a counter that starts at 0 beside it and steps by as many elements in every run.
fn by_counter(clean: &[char], (start, end): Span, walk: &Walk) -> Option<Vec<(usize, usize, Text)>> {
    let [(begin, _)] = walk.starts[..] else { return None };
    // the runs: maximal stretches of simple statements
    let mut runs: Vec<Span> = vec![];
    let mut from = begin.1;
    for m in finditer(&re(r"[{}]|(?m)^\w+:|\b(?:goto|break|continue|return)\b[^;]*;"), clean, begin.1, end) {
        runs.push((from, m[0]?));
        from = m[1]?;
    }
    let inside = |p: usize, r: Span| r.0 <= p && p < r.1;
    for c in finditer(&re(&format!(r"(?m)^[ \t]*(?P<c>{IDENT}) = 0;")), clean, start, begin.0) {
        let c = text(group(clean, &c, 1));
        let ups = finditer(&re(&format!(r"(?m)^[ \t]*{c} \+= (?P<n>\d+);[ \t]*\n")), clean, begin.1, end);
        let ups: Vec<(Span, i64)> = ups.iter().filter_map(|m| Some(((m[0]?, m[1]?), number(&text(group(clean, m, 1)))?))).collect();
        // set only to 0 before the start, and stepped only by those lines after it
        let sets = finditer(&re(&format!(r"\b{c}\s*(?:=(?!=)|\+\+|--|[-+*/&|^]=)|(?:\+\+|--)\s*{c}\b|(?&)\s*{c}\b")), clean, begin.1, end);
        if ups.is_empty() || sets.len() != ups.len() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![(begin.0, begin.1, vec![])];
        let mut good = true;
        for &run in &runs {
            let mine: Vec<&(Span, i64)> = ups.iter().filter(|u| inside(u.0 .0, run)).collect();
            let mut steps: Vec<&(Span, String, String, i64)> = walk.steps.iter().filter(|s| inside(s.0 .0, run)).collect();
            steps.sort_by_key(|s| s.0 .0);
            let total: i64 = steps.iter().map(|s| s.3).sum();
            let reads = finditer(&re(&format!(r"\b{c}\b")), clean, run.0, run.1).len();
            if mine.iter().map(|u| u.1).sum::<i64>() != total || (total != 0 && reads != mine.len()) {
                good = false;
                break;
            }
            for u in &mine {
                edits.push((u.0 .0, u.0 .1, vec![]));
            }
            for (k, s) in steps.iter().enumerate() {
                let line = if k + 1 == steps.len() && total != 0 { format!("{c} += {total};") } else { String::new() };
                edits.push((s.0 .0, s.0 .1, cs(&line)));
            }
            for (span, _) in walk.accesses.iter().filter(|a| inside(a.0 .0, run)) {
                let n: i64 = steps.iter().filter(|s| s.0 .0 < span.0).map(|s| s.3).sum();
                let sub = if n == 0 { c.clone() } else { format!("{c} + {n}") };
                edits.push((span.0, span.1, cs(&format!("sp{:X}[{sub}]", walk.at))));
            }
        }
        if good {
            return Some(edits);
        }
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function, asm] = a else {
        return None;
    };
    match name {
        "frame_arrays_past_a_scalar.variants" => Some(list(&variants(&arg(source), &arg(function), &arg(asm)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void f(void) {
    s32 sp10;
    s32 sp38;
    s32 *p;
    void *t;
    s32 n;
    s32 i;

    init(&sp10, &sp38);
    n = 0;
    p = &sp10;
    do {
        if (more()) {
            n += 2;
            M2C_FIELD(p, s16 *, 0x10) = 1;
            t = (s8 *) p + 2;
            M2C_FIELD(t, u16 *, 0x10) = 2;
            p = t + 2;
        }
    } while (again());
    for (i = 0; i < n; i++) {
        use(M2C_FIELD(((s32 *)((u8 *)&sp10 + i * 2)), u16 *, 0x10), M2C_FIELD((&sp10 + (i * 2)), u16 *, 8));
    }
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs("sw $ra, 0x44($sp)\n")).iter().map(|c| c.1.iter().collect()).collect()
    }

    #[test]
    fn arrays_end_at_the_next_and_pointers_step_by_elements() {
        let out = children(DRAFT);
        assert_eq!(out.len(), 2);
        let c = &out[0];
        assert!(c.contains("    s32 sp10;\n    u16 sp18[4];\n    u16 sp20[12];\n    s32 sp38;\n    u16 *p;\n    u16 *t;\n"), "{c}");
        assert!(c.contains("p = sp20;") && c.contains("*p = 1;\n            t = p + 1;\n            *t = 2;\n            p = t + 1;"), "{c}");
        assert!(c.contains("use(sp20[i], sp18[i]);"), "{c}");
    }

    #[test]
    fn a_counter_in_step_subscripts() {
        let c = &children(DRAFT)[1];
        assert!(c.contains("sp20[n] = 1;") && c.contains("sp20[n + 1] = 2;") && c.contains("n += 2;"), "{c}");
        assert!(!c.contains("*p") && !c.contains("t ="), "{c}");
        // A counter that steps by another number is not the pointer's.
        assert_eq!(children(&DRAFT.replace("n += 2;", "n += 1;")).len(), 1);
    }

    #[test]
    fn nothing_where_a_pointer_escapes() {
        assert!(!children(&DRAFT.replace("t = (s8 *) p + 2;", "t = (s8 *) p + 2; keep(p);")).iter().any(|c| c.contains("*p = 1")));
    }
}
