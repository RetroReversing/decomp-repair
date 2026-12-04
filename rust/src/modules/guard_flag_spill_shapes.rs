//! guard_flag_spill_shapes.py: four shapes that decide a collision sweep's guards, spill slots and float temporaries
//! (a float read moved above struct copies, a flag shared by guards, `u16` counters, merged float temporaries).
//! Complete. `KeyError`/`IndexError`/`StopIteration` of a step (which the Python catches, dropping the step) cannot
//! arise from the Rust's guarded lookups; the one place it could (`_name`) drops the step as the Python does.
use super::cs;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave3_m_util::{rstrip, strip};
use std::collections::BTreeMap;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const READ_FIRST: &str = "scalar_read_before_copy";
const FLAG_SHARE: &str = "guard_flag_share";
const COUNTER: &str = "u16_counter_above_guard";
const FLOAT_MERGE: &str = "float_temp_merge";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// One `_DECL` match: the whole line, the type span and the name.
#[derive(Clone)]
struct Decl {
    start: usize,
    end: usize,
    ty: (usize, usize),
    name: Text,
}

fn decls(part: &View) -> Vec<Decl> {
    let rx = re_m(&format!(
        r"^[ \t]*(?:register\s+)?((?:unsigned\s+|signed\s+)?(?:[su](?:8|16|32)|int|short|char|f32|float)\s*\**)\s*({IDENT})\s*;[ \t]*\n"
    ));
    let mut out: Vec<Decl> = vec![];
    for m in finditer(&rx, &part.clean, part.opening, part.end) {
        let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), ty: span(&m, 1), name: group(&part.clean, &m, 2).to_vec() };
        match out.iter().position(|x| x.name == d.name) {
            Some(i) => out[i] = d,
            None => out.push(d),
        }
    }
    out
}

fn lookup<'a>(ds: &'a [Decl], name: &[char]) -> Option<&'a Decl> {
    ds.iter().find(|d| d.name == name)
}

fn ty_text(part: &View, d: &Decl) -> Text {
    part.clean[d.ty.0..d.ty.1].to_vec()
}

fn read_first(source: &[char], part: &View) -> Out {
    let clean = &part.clean;
    let mut out: Out = vec![];
    let copy = r"\*\(\([^;]*\*\) ([^;()]+)\) = \*\(\([^;]*\*\) ([^;()]+)\);";
    let read_re = re_m(&format!(r"^([ \t]*)({IDENT}) = ([A-Za-z_][\w.]*)\[(\d+)\];[ \t]*\n"));
    let copy_re = re_m(&format!(r"^[ \t]*{copy}[ \t]*\n"));
    for read in finditer(&read_re, clean, 0, part.end) {
        let (rs, rend) = (read[0].unwrap(), read[1].unwrap());
        if rs < part.opening {
            continue;
        }
        let vector = group(clean, &read, 3).to_vec();
        let lo = part.opening.max(rs.saturating_sub(600));
        let above = slice(clean, lo, rs);
        let copies = finditer(&copy_re, above, 0, above.len());
        if copies.is_empty()
            || !copies.iter().any(|c| {
                let t = &above[c[0].unwrap()..c[1].unwrap()];
                t.windows(vector.len()).any(|w| w == vector.as_slice())
            })
        {
            continue;
        }
        let first = rs - above.len() + copies[0][0].unwrap();
        let between = slice(clean, first, rs);
        let assign = re(&format!(r"(?<![\w.]){}\s*(?:\[[^\]]*\])?\s*=[^=]", st(&super::escape(&vector))));
        if assign.search(between, 0).is_some() {
            continue;
        }
        let line = source[rs..rend].to_vec();
        out.push((READ_FIRST.to_string(), edit(source, &[(rs, rend, vec![]), (first, first, line)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

/// `_counters`: the edits and the unique counter names.
fn counters(part: &View, ds: &[Decl]) -> (Vec<Edit>, Vec<Text>) {
    let clean = &part.clean;
    let (mut edits, mut names): (Vec<Edit>, Vec<Text>) = (vec![], vec![]);
    let inside = re_m(&format!(r"^([ \t]*)if \(({IDENT}) < ([^;{{}}]*)\)\s*\{{\s*\n[ \t]*({IDENT}) = 0;[ \t]*\n"));
    for hit in finditer(&inside, clean, part.opening, part.end) {
        let counter = group(clean, &hit, 4).to_vec();
        let ok = match lookup(ds, &counter) {
            Some(d) => {
                let t = ty_text(part, d);
                ["s32", "int", "u16"].iter().any(|x| strip(&t) == cs(x).as_slice())
            }
            None => false,
        };
        if counter == group(clean, &hit, 2) || !ok {
            continue;
        }
        let hs = hit[0].unwrap();
        let zero_re = re_m(&format!(r"^[ \t]*{} = 0;[ \t]*\n", st(&counter)));
        let zero = zero_re.search(slice(clean, hs, hit[1].unwrap()), 0).unwrap();
        edits.push((hs + zero[0].unwrap(), hs + zero[1].unwrap(), vec![]));
        let mut add = group(clean, &hit, 1).to_vec();
        add.extend(&counter);
        add.extend(cs(" = 0;\n"));
        edits.push((hs, hs, add));
        names.push(counter);
    }
    let above = re_m(&format!(r"^[ \t]*\{{?\s*({IDENT}) = 0;\s*\}}?\s*\n[ \t]*if \(({IDENT}) < "));
    for hit in finditer(&above, clean, part.opening, part.end) {
        let counter = group(clean, &hit, 1).to_vec();
        if counter != group(clean, &hit, 2) {
            if let Some(d) = lookup(ds, &counter) {
                let t = ty_text(part, d);
                if ["s32", "int"].iter().any(|x| strip(&t) == cs(x).as_slice()) {
                    names.push(counter);
                }
            }
        }
    }
    let mut unique: Vec<Text> = vec![];
    for n in names {
        if !unique.contains(&n) {
            unique.push(n);
        }
    }
    for counter in &unique {
        let d = lookup(ds, counter).unwrap();
        let t = ty_text(part, d);
        if strip(&t) != cs("u16").as_slice() {
            edits.push((d.ty.0, d.ty.0 + rstrip(&t).len(), cs("u16")));
        }
    }
    (edits, unique)
}

fn counter_step(source: &[char], part: &View) -> Out {
    let ds = decls(part);
    let (edits, _) = counters(part, &ds);
    if edits.is_empty() {
        vec![]
    } else {
        vec![(COUNTER.to_string(), edit(source, &edits))]
    }
}

/// `_name(source, part)`: the last `IDENT (` before the body, `None` where Python's `[-1]` raises.
fn func_name(source: &[char], part: &View) -> Option<Text> {
    let rx = re(&format!(r"({IDENT})\s*\("));
    let found = rx.find_all(slice(source, 0, part.opening));
    found.last().map(|m| source[m[2].unwrap()..m[3].unwrap()].to_vec())
}

fn flag_share(source: &[char], part: &View) -> Option<Out> {
    let clean = &part.clean;
    let mut out: Out = vec![];
    let region = slice(clean, part.opening, part.end);
    let flag_re = re(&format!(r"\b({IDENT}) = (?:{IDENT}|[^;]*->v) & (\d+);"));
    for flag in flag_re.find_all(region) {
        let name = group(region, &flag, 1).to_vec();
        let mask = st(group(region, &flag, 2));
        let start = part.opening + flag[1].unwrap();
        let test_re = re(&format!(r"if \(\((\([^;{{}}]*\)->v) & {mask}\) (!= 0|< )"));
        let tests = test_re.find_all(slice(clean, start, part.end));
        let tail = slice(clean, start, part.end);
        let Some(first) = tests.iter().find(|t| group(tail, t, 2) == cs("!= 0").as_slice()) else { continue };
        let expr = group(tail, first, 1).to_vec();
        let at = start + first[0].unwrap();
        let before = &source[..at];
        let indent = re(r"[ \t]*$").search(before, 0).map(|m| before[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap_or_default();
        let (g1s, g1e) = span(first, 1);
        let mut add = name.clone();
        add.extend(cs(" = "));
        add.extend(&source[start + g1s..start + g1e]);
        add.extend(cs(&format!(" & {mask};\n")));
        add.extend(&indent);
        let mut edits: Vec<Edit> = vec![(at, at, add)];
        for t in tests.iter().filter(|t| group(tail, t, 1) == expr.as_slice()) {
            let mut r = cs("if (");
            r.extend(&name);
            r.push(' ');
            r.extend(group(tail, t, 2));
            edits.push((start + t[0].unwrap(), start + t[1].unwrap(), r));
        }
        let child = edit(source, &edits);
        out.push((FLAG_SHARE.to_string(), child.clone()));
        let fname = func_name(source, part)?;
        if let Some(later) = view(&child, &fname) {
            let (cedits, _) = counters(&later, &decls(&later));
            if !cedits.is_empty() {
                out.push((FLAG_SHARE.to_string(), edit(&child, &cedits)));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

fn float_merge(source: &[char], part: &View) -> Out {
    let clean = &part.clean;
    let ds = decls(part);
    let reg_re = re(r"temp_(f[a-z]+\d+)(?:_\d+)?\Z");
    let mut groups: BTreeMap<Text, Vec<Text>> = BTreeMap::new();
    for d in &ds {
        if let Some(m) = reg_re.match_at(&d.name, 0) {
            let t = ty_text(part, d);
            if ["f32", "float"].iter().any(|x| strip(&t) == cs(x).as_slice()) {
                groups.entry(d.name[m[2].unwrap()..m[3].unwrap()].to_vec()).or_default().push(d.name.clone());
            }
        }
    }
    let mut out: Out = vec![];
    for (_reg, names) in &groups {
        if names.len() < 2 {
            continue;
        }
        let survivor = names.iter().min_by_key(|n| n.len()).unwrap().clone();
        let sv = st(&survivor);
        let mut edits: Vec<Edit> = vec![];
        for name in names {
            if *name == survivor {
                continue;
            }
            let d = lookup(&ds, name).unwrap();
            edits.push((d.start, d.end, vec![]));
            let use_re = re(&format!(r"(?<![\w.>]){}\b", st(name)));
            for u in use_re.find_all(slice(clean, 0, part.end)) {
                let us = u[0].unwrap();
                if us > part.opening && !(d.start <= us && us < d.end) {
                    edits.push((us, u[1].unwrap(), survivor.clone()));
                }
            }
        }
        let region = slice(clean, part.opening, part.end);
        let sites_re = re(&format!(r"\b{sv} = ({IDENT}) - {IDENT};"));
        let sites: Vec<Text> = sites_re.find_all(region).iter().map(|m| group(region, m, 1).to_vec()).collect();
        let child = edit(source, &edits);
        out.push((FLOAT_MERGE.to_string(), child.clone()));
        if let Some(site) = sites.first() {
            let back = re_m(&format!(
                r"^([ \t]*)({IDENT}) = {} - \2;\s*\n((?:[ \t]*{IDENT} = \2 \* [^;]*;\s*\n){{1,3}})",
                st(&super::escape(site))
            ));
            let mut text = child.clone();
            let hits = back.find_all(&child);
            for hit in hits.iter().rev() {
                let var = group(&child, hit, 2).to_vec();
                let needle = cs(&format!("= {} *", st(&var)));
                let repl = cs(&format!("= {sv} *"));
                let body_src = group(&child, hit, 3);
                let mut body: Text = vec![];
                let mut i = 0;
                while i < body_src.len() {
                    if body_src[i..].starts_with(&needle) {
                        body.extend(&repl);
                        i += needle.len();
                    } else {
                        body.push(body_src[i]);
                        i += 1;
                    }
                }
                let mut next = text[..hit[0].unwrap()].to_vec();
                next.extend(group(&child, hit, 1));
                next.extend(&survivor);
                next.extend(cs(" = "));
                next.extend(site);
                next.extend(cs(" - "));
                next.extend(&var);
                next.extend(cs(";\n"));
                next.extend(body);
                next.extend(&text[hit[1].unwrap()..]);
                text = next;
            }
            if text != child {
                out.push((FLOAT_MERGE.to_string(), text));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out = vec![];
    out.extend(read_first(source, &part));
    if let Some(f) = flag_share(source, &part) {
        out.extend(f);
    }
    out.extend(counter_step(source, &part));
    out.extend(float_merge(source, &part));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_flag_spill_shapes.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
