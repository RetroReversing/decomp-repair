//! Rust-only repair: an `s16` loop counter that m2c wrote as three words, the counter, its copy shifted up and the next
//! value, put back as the one variable it was.
//!
//! ```text
//! int c; s32 v; int n;                          s16 c;
//! c = 0;                                        c = 0;
//! v = 0 << 0x10;                                do {
//! do {                                              p = c * 8 + base;
//!     p = (v >> 0xD) + base;              ->        ..
//!     ..                                            c += 1;
//!     n = c + 1;                                } while (c < 4);
//!     c = n;
//!     v = c << 0x10;
//! } while (n < 4);
//! ```
//!
//! GCC for MIPS extends a narrow counter at each use (`sll 16; sra 16`, or one `sra` by less when it is scaled), keeps the
//! counter itself unextended, and m2c names each register. The retype alone, or reading the shadow through alone, makes
//! the code worse: the parts only pay off in one child. With jumps m2c sets the next value on several paths; every set is
//! the same step, so the one at the loop's end stands for them. `m2c_shifted_counter_shadow` (a rule) reads a shadow
//! shifted back by 16 through and nothing else.
//!
//! When `pure_ladder_one_condition` folds a ladder in the same function, its fold with this on top is a child too: m2c
//! shares the shifts between the counter and the ladder's paths, and each alone is a step up.
use std::collections::BTreeSet;

use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, re, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_counter_carried_web",
    families: &["narrow_counter_carried_web", "ladder_and_narrow_counter"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<u32> {
    match t.strip_prefix("0x").or(t.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// Every place `name` stands in `body`.
fn words(body: &[char], name: &str) -> Vec<(usize, usize)> {
    re(&format!(r"(?<![\w.>]){name}\b")).find_all(body).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

/// The statements `name = value;`: (start, end, value). `None` when it is changed some other way.
fn sets(body: &[char], name: &str, decl: usize) -> Option<Vec<(usize, usize, String)>> {
    let set = re(r"\s*=(?!=)\s*([^;=]*?)\s*;");
    let changed = re(r"\s*(?:<<=|>>=|[-+*/%&|^]=|\+\+|--)");
    let mut out = vec![];
    for (a, b) in words(body, name) {
        if a == decl {
            continue;
        }
        let front = body[..a].iter().rev().find(|c| !c.is_whitespace()).copied();
        if changed.match_at(body, b).is_some() || body[..a].ends_with(&['+', '+']) || body[..a].ends_with(&['-', '-']) {
            return None;
        }
        if let Some(m) = set.match_at(body, b) {
            if !matches!(front, Some(';' | '{' | '}' | ':')) {
                return None;
            }
            out.push((a, m[1]?, st(&body[m[2]?..m[3]?])));
        } else if re(r"\s*=(?!=)").match_at(body, b).is_some() {
            return None;
        }
    }
    Some(out)
}

/// Is a set of the counter within the run of plain statements around `at`?
fn beside(body: &[char], at: usize, end: usize, others: &[(usize, usize, String)]) -> bool {
    others.iter().any(|&(a, b, _)| {
        let gap = if b <= at { slice(body, b, at) } else { slice(body, end, a) };
        gap.len() < 300 && !gap.iter().any(|c| matches!(c, '{' | '}' | ':' | '('))
    })
}

fn web(body: &[char], counter: &str, decls: &[(String, usize, usize, usize)]) -> Option<Vec<Edit>> {
    let decl = |n: &str| decls.iter().find(|d| d.0 == n);
    let me = decl(counter)?;
    let mine = sets(body, counter, me.3)?;
    if mine.len() < 2 {
        return None;
    }
    let others: Vec<&(String, usize, usize, usize)> = decls.iter().filter(|d| d.0 != counter).collect();
    // the next value: every set is the same step from the counter
    let step = re(&format!(r"{counter}\s*\+\s*(\w+)\Z"));
    let next = others.iter().find_map(|d| {
        let all = sets(body, &d.0, d.3)?;
        let by: BTreeSet<String> = all.iter().map(|x| step.match_at(&cs(&x.2), 0).map_or(String::new(), |m| st(&cs(&x.2)[m[2].unwrap()..m[3].unwrap()]))).collect();
        let taken = mine.iter().any(|x| x.2 == d.0);
        (taken && by.len() == 1 && by.iter().all(|x| number(x).is_some())).then(|| (d.0.clone(), by.into_iter().next().unwrap(), all))
    });
    let names = |t: &str| t == counter || next.as_ref().is_some_and(|n| n.0 == t);
    let lifted = |t: &str| {
        let v = cs(t);
        re(r"(\w+)\s*<<\s*(?:0x10|16)\Z").match_at(&v, 0).map(|m| st(&v[m[2].unwrap()..m[3].unwrap()]))
    };
    // the shadows: set only to the counter shifted up, beside a set of the counter
    let mut shadows = vec![];
    for d in &others {
        let Some(all) = sets(body, &d.0, d.3) else { continue };
        let fine = all.iter().any(|x| lifted(&x.2).is_some_and(|t| names(&t)))
            && all.iter().all(|x| lifted(&x.2).is_some_and(|t| names(&t) || (number(&t).is_some() && mine.iter().any(|m| m.2 == t))) && beside(body, x.0, x.1, &mine))
            && mine.iter().all(|m| beside(body, m.0, m.1, &all));
        if fine {
            shadows.push((d.0.clone(), d.3, all));
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let mut drop = |a: usize, b: usize| {
        // the whole line when nothing else is on it; a label keeps a statement
        let front = body[..a].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
        let labelled = body[..a].iter().rev().find(|c| !c.is_whitespace()) == Some(&':');
        let alone = body[front..a].iter().all(|c| c.is_whitespace()) && body.get(b) == Some(&'\n');
        edits.push(if labelled { (a, b, cs(";")) } else if alone { (front, b + 1, vec![]) } else { (a, b, vec![]) });
    };
    let shift = re(r"\s*>>\s*(\w+)");
    let mut uses: Vec<Edit> = vec![];
    let scaled = |k: u32| if k == 16 { counter.to_string() } else { format!("({counter} * {})", if 16 - k > 3 { format!("{:#X}", 1u32 << (16 - k)).replace("0X", "0x") } else { (1u32 << (16 - k)).to_string() }) };
    let inner = |a: usize, b: usize, k: u32| {
        let t = scaled(k);
        if a > 0 && body[a - 1] == '(' && body.get(b) == Some(&')') { t.trim_matches(['(', ')']).to_string() } else { t }
    };
    for (name, at, all) in &shadows {
        for (a, b) in words(body, name) {
            if a == *at || all.iter().any(|x| x.0 == a) {
                continue;
            }
            let m = shift.match_at(body, b)?;
            let k = number(&st(&body[m[2]?..m[3]?])).filter(|k| *k <= 16 && *k > 0)?;
            uses.push((a, m[1]?, cs(&inner(a, m[1]?, k))));
        }
        all.iter().for_each(|x| drop(x.0, x.1));
    }
    // the shift written out: `(c << 0x10) >> k`
    for m in re(&format!(r"\(\s*{counter}\s*<<\s*(?:0x10|16)\s*\)\s*>>\s*(\w+)")).find_all(body) {
        let k = number(&st(&body[m[2]?..m[3]?])).filter(|k| *k <= 16 && *k > 0)?;
        uses.push((m[0]?, m[1]?, cs(&inner(m[0]?, m[1]?, k))));
    }
    if uses.is_empty() {
        return None;
    }
    if let Some((name, by, all)) = &next {
        let at = decl(name)?.3;
        let word = re(r"\bwhile\s*\(");
        for (a, b) in words(body, name) {
            if a == at || all.iter().any(|x| x.0 == a) || shadows.iter().any(|s| s.2.iter().any(|x| x.0 < a && a < x.1)) {
                continue;
            }
            if let Some(m) = mine.iter().find(|m| m.0 < a && a < m.1 && m.2 == *name) {
                uses.push((m.0, m.1, cs(&format!("{counter} += {by};"))));
                continue;
            }
            // read after the loop's end took it over
            let test = word.find_all(body).iter().any(|w| {
                let open = w[1].unwrap() - 1;
                let end = close(body, open, '(', ')').unwrap_or(open);
                open < a && a < end && mine.iter().any(|m| m.2 == *name && m.1 <= open && !slice(body, m.1, w[0].unwrap()).contains(&'{'))
            });
            if !test {
                return None;
            }
            let cast = re(r"\(\s*s16\s*\)\s*\Z").search(slice(body, a.saturating_sub(12), a), 0).map(|m| a.saturating_sub(12) + m[0].unwrap());
            uses.push((cast.unwrap_or(a), b, cs(counter)));
        }
        all.iter().for_each(|x| drop(x.0, x.1));
    }
    edits.push((me.1, me.2, cs("s16 ")));
    edits.extend(uses);
    edits.sort_by_key(|e| (e.0, e.1));
    edits.dedup();
    edits.windows(2).all(|w| w[0].1 <= w[1].0).then_some(edits)
}

fn once(source: &[char], name: &[char], only: Option<usize>) -> Option<Text> {
    let part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}')?;
    let body = slice(&part.clean, part.opening, end);
    if re(r"\b(?:asm|__asm__)\b").search(body, 0).is_some() {
        return None;
    }
    // (name, type start, name start, name start)
    let decl = re(&format!(r"(?<=[;{{}}])\s*((?:s32|int|s16)\s+)({IDENT})\s*;"));
    let mut decls: Vec<(String, usize, usize, usize)> = decl.find_all(body).iter().map(|m| (st(&body[m[4].unwrap()..m[5].unwrap()]), m[2].unwrap(), m[3].unwrap(), m[4].unwrap())).collect();
    let all: Vec<String> = decls.iter().map(|d| d.0.clone()).collect();
    decls.retain(|d| all.iter().filter(|n| **n == d.0).count() == 1 && !address_taken(body, &cs(&d.0)));
    let mut edits: Vec<Edit> = vec![];
    let mut seen = 0;
    for d in &decls {
        let Some(found) = web(body, &d.0, &decls) else { continue };
        seen += 1;
        if only.is_some_and(|k| k + 1 != seen) {
            continue;
        }
        let clash = found.iter().any(|x| edits.iter().any(|y| x.0 < y.1 && y.0 < x.1));
        if !clash {
            edits.extend(found);
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|e| (e.0, e.1));
    let shifted: Vec<Edit> = edits.into_iter().map(|(a, b, t)| (a + part.opening, b + part.opening, t)).collect();
    Some(edit(source, &shifted))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let mut out: Vec<(&'static str, Text)> = vec![];
    if re(r"<<\s*(?:0x10|16)\b").search(source, 0).is_none() {
        return out;
    }
    for (_, folded) in super::pure_ladder_one_condition::variants(source, name).into_iter().take(1) {
        out.extend(once(&folded, name, None).map(|t| ("ladder_and_narrow_counter", t)));
    }
    let all = once(source, name, None);
    out.extend(all.clone().map(|t| ("narrow_counter_carried_web", t)));
    if all.is_some() {
        for k in 0..LIMIT {
            match once(source, name, Some(k)) {
                Some(t) if !out.iter().any(|o| o.1 == t) => out.push(("narrow_counter_carried_web", t)),
                Some(_) => {}
                None => break,
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_counter_carried_web.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<(&'static str, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (f, t.iter().collect())).collect()
    }

    const LOOP: &str = "void g(int);\nvoid f(int base) {\n    int c;\n    int n;\n    s32 v;\n\n    c = 0;\n    v = 0 << 0x10;\n    do {\n        g((v >> 0xD) + base);\n        n = c + 1;\n        if (base == 2) {\n            g(v >> 0x10);\n            n = c + 1;\n        }\n        c = n;\n        v = c << 0x10;\n    } while (n < 4);\n}\n";

    #[test]
    fn the_counter_its_shadow_and_its_next_value_are_one_s16() {
        let out = run(LOOP);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].1,
            "void g(int);\nvoid f(int base) {\n    s16 c;\n    int n;\n    s32 v;\n\n    c = 0;\n    do {\n        g((c * 8) + base);\n        if (base == 2) {\n            g(c);\n        }\n        c += 1;\n    } while (c < 4);\n}\n"
        );
    }

    #[test]
    fn a_shadow_of_something_else_or_a_next_value_read_elsewhere_is_left_alone() {
        assert!(run(&LOOP.replace("v = c << 0x10", "v = base << 0x10")).is_empty());
        assert!(run(&LOOP.replace("g(v >> 0x10);", "g(n);")).is_empty());
        assert!(run(&LOOP.replace("g(v >> 0x10);", "g(v);")).is_empty());
    }

    #[test]
    fn a_ladder_that_shares_the_shift_is_folded_in_the_same_child() {
        let ladder = "        w = c << 0x10;\n        if (A[v >> 0x10] == 0) {\n            x = w >> 0xD;\n            if (B[v >> 0x10] == 0) {\n                if (base != 0) {\n                    w = c << 0x10;\n                    goto block_6;\n                }\n            } else {\n                goto block_7;\n            }\n        } else {\nblock_6:\n            x = w >> 0xD;\nblock_7:\n            g(x + base);\n        }\n";
        let src = LOOP.replace("        g((v >> 0xD) + base);\n", ladder).replace("    s32 v;\n", "    s32 v;\n    s32 w;\n    s32 x;\n");
        let out = run(&src);
        assert_eq!(out[0].0, "ladder_and_narrow_counter");
        assert!(out[0].1.contains("        if (A[c] != 0 || B[c] != 0 || base != 0) {\n            g((c * 8) + base);\n        }\n"), "{}", out[0].1);
        assert_eq!(out[1].0, "narrow_counter_carried_web");
    }
}
