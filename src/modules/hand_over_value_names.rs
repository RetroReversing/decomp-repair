//! One name per value where a value changes names at each drop. m2c names a value afresh every time it is stepped and
//! takes another value's old name for the next, so two values swap names at each hand-over: a bit reader's
//! `var_s1_2 = var_s1 - 5; var_s1 = var_s2 >> 5;` is the source's `b >>= 5; k -= 5;`, and the compiler keeps each
//! value in one saved register only when it has one name.
//!
//! A hand-over is two adjacent steps by the same amount, a shift and an add or subtract, at the function's top level
//! (a one-shot `do { } while (0)` around them does not count). Each name is followed through the text: a plain
//! top-level assignment starts a new value, a hand-over passes it on, and the name it was taken from must not be read
//! again before it is set. Every part of a value then gets one of its own names, one no other value ever uses.
//!
//! Case: gzip's inflate_dynamic under SN GCC 2.8.1 (505 instructions, 140 -> 0).
//!
//! Why not a JSON rule: the same name is one value in one region and another value in the next, so the text written
//! for it depends on what reaches that place. A rule's template writes the same thing wherever its regex matched.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::RustRepairMeta;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "hand_over_value_names",
    families: &["hand_over_value_names"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "hand_over_value_names";
const STEP: &str = r"\b([A-Za-z_]\w*)\s*(?:=\s*([A-Za-z_]\w*)\s*(>>|<<|-|\+)|(>>|<<|-|\+)=)\s*(\w+)\s*;";

struct Step {
    at: (usize, usize),
    to: String,
    from: String,
    op: String,
    amount: String,
}

impl Step {
    fn shifts(&self) -> bool {
        self.op == ">>" || self.op == "<<"
    }
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn steps(clean: &[char], lo: usize, hi: usize) -> Vec<Step> {
    finditer(&re(STEP), clean, lo, hi)
        .into_iter()
        .filter_map(|m| {
            let group = |i: usize| Some(string(&clean[m[2 * i]?..m[2 * i + 1]?]));
            let (at, to) = ((m[0]?, m[1]?), group(1)?);
            // `x.f -= 4` and `p->f -= 4` step a member, not a local.
            let before: String = string(&clean[lo..at.0]).trim_end().chars().rev().take(2).collect();
            if before.starts_with('.') || before == ">-" {
                return None;
            }
            Some(Step { at, from: group(2).unwrap_or_else(|| to.clone()), op: group(3).or_else(|| group(4))?, amount: group(5)?, to })
        })
        .collect()
}

/// The brace depth of every position of the body, one-shot `do { } while (0)` braces not counted: 1 is the top level.
fn depths(clean: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let mut one_shot = BTreeSet::new();
    let mut open = vec![];
    for i in lo..hi {
        if clean[i] == '{' {
            open.push(i);
        } else if clean[i] == '}' {
            let Some(o) = open.pop() else { continue };
            let head = string(&clean[lo..o]);
            if head.trim_end().ends_with("do") && re(r"\s*while\s*\(\s*0\s*\)").match_at(clean, i + 1).is_some() {
                one_shot.insert(o);
                one_shot.insert(i);
            }
        }
    }
    let mut depth = 0usize;
    (lo..hi)
        .map(|i| {
            if !one_shot.contains(&i) {
                if clean[i] == '{' {
                    depth += 1;
                } else if clean[i] == '}' {
                    depth = depth.saturating_sub(1);
                }
            }
            depth
        })
        .collect()
}

fn root(parent: &[usize], mut i: usize) -> usize {
    while parent[i] != i {
        i = parent[i];
    }
    i
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, lo, hi) = (&part.clean, part.opening, part.end);
    if source.len() > 128000 || re(r"\bgoto\b").search(slice(clean, lo, hi), 0).is_some() {
        return vec![];
    }
    let all = steps(clean, lo, hi);
    let depth = depths(clean, lo, hi);
    let mut pairs = vec![];
    let mut i = 0;
    while i + 1 < all.len() {
        let (a, b) = (&all[i], &all[i + 1]);
        if a.amount == b.amount
            && a.shifts() != b.shifts()
            && depth[a.at.0 - lo] == 1
            && depth[b.at.0 - lo] == 1
            && clean[a.at.1..b.at.0].iter().all(|c| c.is_whitespace())
        {
            pairs.push(i);
            i += 2;
        } else {
            i += 1;
        }
    }
    if !pairs.iter().any(|&p| all[p].to != all[p].from || all[p + 1].to != all[p + 1].from) {
        return vec![];
    }
    let names: BTreeSet<String> = pairs.iter().flat_map(|&p| [&all[p], &all[p + 1]]).flat_map(|s| [s.to.clone(), s.from.clone()]).collect();

    // Each name is a plain local of the body, declared once, never address-taken.
    let mut declared: BTreeMap<&str, (String, usize)> = BTreeMap::new();
    for n in &names {
        let line = re(&format!(r"(?m)(?:\A|[;{{}}])\s*((?:(?:unsigned|signed)\s+)?(?:char|short|int|long|[su]\d+))\s+({n})\s*;"));
        let found = finditer(&line, clean, lo, hi);
        if found.len() != 1 || re(&format!(r"(?:[(,=;{{}}?:]\s*|\breturn\s+)&\s*{n}\b")).search(slice(clean, lo, hi), 0).is_some() {
            return vec![];
        }
        let m = &found[0];
        let kind = string(&clean[m[2].unwrap()..m[3].unwrap()]).split_whitespace().collect::<Vec<_>>().join(" ");
        declared.insert(n, (kind, m[4].unwrap()));
    }

    // Every occurrence of those names, in order, given to a value.
    let mut uses = vec![];
    for n in &names {
        for m in finditer(&re(&format!(r"\b{n}\b")), clean, lo, hi) {
            let (at, end) = (m[0].unwrap(), m[1].unwrap());
            let before: String = string(&clean[lo..at]).trim_end().chars().rev().take(2).collect();
            if at != declared[n.as_str()].1 && !before.starts_with('.') && before != ">-" {
                uses.push((at, end, n.as_str()));
            }
        }
    }
    uses.sort();
    let handed: BTreeMap<usize, &Step> = pairs.iter().flat_map(|&p| [&all[p], &all[p + 1]]).map(|s| (s.at.0, s)).collect();
    // parent: the values' union-find; current: the value a name holds, None once it has been handed on.
    let mut parent: Vec<usize> = vec![];
    let mut current: BTreeMap<&str, Option<usize>> = BTreeMap::new();
    let mut owner: Vec<(usize, usize, &str, usize)> = vec![];
    let mut touched = BTreeSet::new();
    let fresh = |parent: &mut Vec<usize>| {
        parent.push(parent.len());
        parent.len() - 1
    };
    let mut skip_until = lo;
    for &(at, end, n) in &uses {
        if at < skip_until {
            continue;
        }
        if let Some(step) = handed.get(&at) {
            // `to = from op amount;` or `to op= amount;`: the value of `from` goes to `to`.
            let value = match current.get(step.from.as_str()) {
                Some(Some(v)) => *v,
                Some(None) => return vec![],
                None => fresh(&mut parent),
            };
            let value = root(&parent, value);
            touched.insert(value);
            // The occurrences inside the step are all rewritten with it.
            skip_until = step.at.1;
            owner.push((step.at.0, step.at.1, "", value));
            if step.to != step.from {
                // `from` must really be an occurrence of the statement, and it is dead from here.
                for &(a, e, m) in uses.iter().filter(|u| u.0 > at && u.0 < step.at.1) {
                    owner.push((a, e, m, value));
                }
                current.insert(names.get(&step.from).unwrap().as_str(), None);
            }
            owner.push((at, end, n, value));
            current.insert(names.get(&step.to).unwrap().as_str(), Some(value));
            continue;
        }
        let head = string(&clean[lo..at]);
        let head = head.trim_end();
        let statement = head.ends_with(';') || head.ends_with('{') || head.ends_with('}');
        let sets = statement && re(r"\s*=[^=]").match_at(clean, end).is_some() && {
            let stop = (end..hi).find(|&i| clean[i] == ';').unwrap_or(hi);
            re(&format!(r"\b{n}\b")).search(slice(clean, end, stop), 0).is_none()
        };
        let value = match current.get(n) {
            _ if sets && depth[at - lo] == 1 => fresh(&mut parent),
            Some(Some(v)) => root(&parent, *v),
            Some(None) if sets => fresh(&mut parent),
            Some(None) => return vec![],
            None => fresh(&mut parent),
        };
        current.insert(n, Some(value));
        owner.push((at, end, n, value));
    }

    // The names each handed value goes by, and the values each name ever holds.
    let mut goes_by: BTreeMap<usize, Vec<(usize, &str)>> = BTreeMap::new();
    let mut holds: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for &(at, _, n, v) in &owner {
        if !n.is_empty() {
            let v = root(&parent, v);
            goes_by.entry(v).or_default().push((at, n));
            holds.entry(n).or_default().insert(v);
        }
    }
    goes_by.retain(|v, _| touched.contains(v));
    for list in goes_by.values_mut() {
        list.sort();
        let kinds: BTreeSet<&str> = list.iter().map(|(_, n)| declared[n].0.as_str()).collect();
        if kinds.len() != 1 {
            return vec![];
        }
    }
    // A hand-over between two parts of one value would not be two values at all.
    for &p in &pairs {
        let of = |s: &Step| owner.iter().find(|o| o.0 == s.at.0 && o.2.is_empty()).map(|o| root(&parent, o.3));
        if of(&all[p]) == of(&all[p + 1]) {
            return vec![];
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    // The last name a value took is usually the source's; the first is the other reading of the declaration order.
    for latest in [true, false] {
        let mut chosen: BTreeMap<usize, &str> = BTreeMap::new();
        for (v, list) in &goes_by {
            let mine = |n: &&str| holds[*n].len() == 1;
            let found = if latest { list.iter().rev().map(|u| u.1).find(mine) } else { list.iter().map(|u| u.1).find(mine) };
            let Some(found) = found else { return vec![] };
            chosen.insert(*v, found);
        }
        let mut edits: Vec<Edit> = vec![];
        for &p in &pairs {
            let (a, b) = (&all[p], &all[p + 1]);
            let line = |s: &Step| {
                let v = owner.iter().find(|o| o.0 == s.at.0 && o.2.is_empty()).map(|o| root(&parent, o.3)).unwrap();
                format!("{} {}= {};", chosen[&v], s.op, s.amount)
            };
            let (first, second) = if a.shifts() { (a, b) } else { (b, a) };
            edits.push((a.at.0, b.at.1, format!("{} {}", line(first), line(second)).chars().collect()));
        }
        for &(at, end, n, v) in &owner {
            let v = root(&parent, v);
            if n.is_empty() || pairs.iter().any(|&p| at >= all[p].at.0 && at < all[p + 1].at.1) {
                continue;
            }
            if let Some(&new) = chosen.get(&v) {
                if new != n {
                    edits.push((at, end, new.chars().collect()));
                }
            }
        }
        edits.sort_by_key(|e| e.0);
        let new = edit(source, &edits);
        let item = (FAMILY.to_string(), new);
        if item.1 != source && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let chars = |t: &str| s(&t.chars().collect::<Vec<_>>());
    match name {
        "hand_over_value_names.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[chars(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "u32 f(void) {\n    u32 var_s1;\n    u32 var_s1_2;\n    u32 var_s2;\n    u32 b;\n    u32 k;\n\n    var_s1 = D_count;\n    var_s2 = D_buf;\n    while (var_s1 < 5U) {\n        var_s2 |= next() << var_s1;\n        var_s1 += 8;\n    }\n    a = var_s2 & 0x1F;\n    do { var_s1_2 = var_s1 - 5; var_s1 = var_s2 >> 5; } while (0);\n    while (var_s1_2 < 5U) {\n        var_s1 |= next() << var_s1_2;\n        var_s1_2 += 8;\n    }\n    c = var_s1 & 0x1F;\n    do { var_s1 >>= 5; var_s1_2 -= 5; } while (0);\n    d = var_s1 & 0xF;\n    do { b = var_s1 >> 4; k = var_s1_2 - 4; } while (0);\n    D_count = k;\n    return b;\n}\n";

    fn run(source: &str) -> Vec<String> {
        let chars = |t: &str| t.chars().collect::<Vec<_>>();
        variants(&chars(source), &chars("f")).iter().map(|(_, t)| string(t)).collect()
    }

    #[test]
    fn two_values_that_swap_names_get_one_name_each() {
        let out = run(BODY);
        assert_eq!(out.len(), 2);
        for wanted in [
            "k = D_count;\n    b = D_buf;",
            "while (k < 5U) {\n        b |= next() << k;\n        k += 8;",
            "do { b >>= 5; k -= 5; } while (0);\n    while (k < 5U) {\n        b |= next() << k;",
            "c = b & 0x1F;\n    do { b >>= 5; k -= 5; } while (0);",
            "d = b & 0xF;\n    do { b >>= 4; k -= 4; } while (0);\n    D_count = k;\n    return b;",
        ] {
            assert!(out[0].contains(wanted), "{wanted}\n{}", out[0]);
        }
        assert!(out[1].contains("var_s1_2 = D_count;\n    var_s2 = D_buf;"), "{}", out[1]);
    }

    #[test]
    fn a_name_read_after_it_was_handed_on_declines() {
        assert!(run(&BODY.replace("D_count = k;", "D_count = k + var_s1_2;")).is_empty());
        // The same names kept in place are no hand-over.
        assert!(run("u32 f(void) {\n    u32 b;\n    u32 k;\n    b = x;\n    k = y;\n    b >>= 5;\n    k -= 5;\n    return b + k;\n}\n").is_empty());
    }
}
