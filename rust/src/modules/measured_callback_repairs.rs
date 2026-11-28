//! measured_callback_repairs.py: a candidate-local no-argument callback when the target omits record setup.
//! `rows` are the `(mark, target, candidate)` triples of the Python. `None` from `variants` = Python would raise
//! (an offset `integer` cannot read, or one beyond `i128`): keep the Python.
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::pattern_repairs::{finditer, re};
use super::cs;
use crate::pyre::Regex;

const FAMILY: &str = "measured_callback_without_record";
const REG: &str = r"\$\w+";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const OBJECT: &str = r"void\s*\*";
const CALLBACK: &str = r"void\s*\(\s*\*";
type S = Vec<char>;
type M = Vec<Option<usize>>;

fn full(p: &str) -> Regex {
    re(&format!(r"(?:{p})\Z"))
}
fn g(t: &[char], m: &M, k: usize) -> Option<S> {
    Some(t[m[2 * k]?..m[2 * k + 1]?].to_vec())
}
fn gu(t: &[char], m: &M, k: usize) -> S {
    g(t, m, k).unwrap()
}

/// `field_offsets(rows)`: `Err` when Python raises, `Ok(None)` when it returns None.
fn field_offsets(rows: &[(S, S, S)]) -> Result<Option<(i128, i128)>, ()> {
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].0 != [' ']).collect();
    if changed.len() != 3 {
        return Ok(None);
    }
    let (i, j, k) = (changed[0], changed[1], changed[2]);
    if j != i + 1 || k != i + 3 || i < 2 || i + 7 >= rows.len() || changed.iter().any(|&x| rows[x].0 != ['r']) {
        return Ok(None);
    }
    let target: Vec<&S> = rows.iter().map(|r| &r.1).collect();
    let candidate: Vec<&S> = rows.iter().map(|r| &r.2).collect();
    let load = full(&format!(r"lw\s+({REG}),\s*({NUMBER})?\(({REG})\)"));
    let branch = full(&format!(r"beqz\s+({REG}),\s*(\S+)"));
    let argument = re(r"\$a[0-3]\b");
    let argument_full = full(r"\$a[0-3]\b");
    let (record, old_record) = (load.search(target[i], 0), load.search(candidate[i], 0));
    let (guard, old_guard) = (branch.search(target[j], 0), branch.search(candidate[j], 0));
    let (callback, old_callback) = (load.search(target[k], 0), load.search(candidate[k], 0));
    let (Some(record), Some(old_record), Some(guard), Some(old_guard), Some(callback), Some(old_callback)) =
        (record, old_record, guard, old_guard, callback, old_callback)
    else {
        return Ok(None);
    };
    let (tr, or_) = (target[i], candidate[i]);
    let (tg, og) = (target[j], candidate[j]);
    let (tc, oc) = (target[k], candidate[k]);
    let rec1 = gu(tr, &record, 1);
    if gu(or_, &old_record, 1) != cs("$a0")
        || argument_full.search(&rec1, 0).is_some()
        || g(tr, &record, 2) != g(or_, &old_record, 2)
        || gu(tr, &record, 3) != gu(or_, &old_record, 3)
        || gu(tg, &guard, 1) != rec1
        || gu(tg, &guard, 2) != gu(og, &old_guard, 2)
        || gu(og, &old_guard, 1) != gu(or_, &old_record, 1)
        || gu(tc, &callback, 1) != gu(oc, &old_callback, 1)
        || g(tc, &callback, 2) != g(oc, &old_callback, 2)
        || gu(tc, &callback, 3) != rec1
        || gu(oc, &old_callback, 3) != gu(or_, &old_record, 1)
    {
        return Ok(None);
    }
    let cb1 = gu(tc, &callback, 1);
    let Some(check) = branch.search(target[k + 1], 0) else { return Ok(None) };
    let mut jalr = cs("jalr ");
    jalr.extend(&cb1);
    let tail = [cs("nop"), jalr, cs("nop")];
    if gu(target[k + 1], &check, 1) != cb1
        || (0..3).any(|x| *target[k + 2 + x] != tail[x])
        || (0..4).any(|x| target[k + 1 + x] != candidate[k + 1 + x])
    {
        return Ok(None);
    }
    let jal = full(&format!(r"jal\s+{IDENT}"));
    let lowest = (i as isize - 9).max(-1);
    let mut prior = None;
    let mut p = i as isize - 2;
    while p > lowest {
        if jal.search(target[p as usize], 0).is_some() {
            prior = Some(p as usize);
            break;
        }
        p -= 1;
    }
    let Some(prior) = prior else { return Ok(None) };
    if target[prior] != candidate[prior] {
        return Ok(None);
    }
    if (prior + 1..k + 5).any(|x| argument.search(target[x], 0).is_some()) {
        return Ok(None);
    }
    let a = g(tr, &record, 2).filter(|x| !x.is_empty()).unwrap_or(cs("0"));
    let b = g(tc, &callback, 2).filter(|x| !x.is_empty()).unwrap_or(cs("0"));
    match (integer(&a), integer(&b)) {
        (Some(x), Some(y)) => Ok(Some((x, y))),
        _ => Err(()),
    }
}

/// `variants(source, name, rows)`.
pub fn variants(source: &[char], name: &[char], rows: &[(S, S, S)]) -> Option<Vec<(S, S)>> {
    let offsets = match field_offsets(rows) {
        Err(()) => return None,
        Ok(None) => return Some(vec![]),
        Ok(Some(o)) => o,
    };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let declarations = re(&format!(r"{CALLBACK}\s*({IDENT})\s*\)\s*\(\s*({OBJECT})\s*\)\s*;"));
    let clean = &part.clean;
    let cut = &clean[..part.end.min(clean.len())];
    for decl in finditer(&declarations, clean, part.opening + 1, part.end) {
        let callback = gu(clean, &decl, 1);
        let cbs: String = callback.iter().collect();
        if finditer(&re(&format!(r"\b{cbs}\b")), part.body(), 0, usize::MAX).len() != 4 {
            continue;
        }
        let assignment = re(&format!(
            r"\b{cbs}\s*=\s*M2C_FIELD\s*\(\s*({IDENT})\s*,\s*{CALLBACK}\s*\*\s*\)\s*\(\s*({OBJECT})\s*\)\s*,\s*({NUMBER})\s*\)\s*;"
        ));
        let Some(site) = assignment.search(cut, decl[1].unwrap()) else { continue };
        let Some(site_offset) = integer(&gu(clean, &site, 3)) else { return None };
        if site_offset != offsets.1 {
            continue;
        }
        let record = gu(clean, &site, 1);
        let rs: String = record.iter().collect();
        let condition = re(&format!(r"\s*if\s*\(\s*{cbs}\s*!=\s*NULL\s*\)\s*{cbs}\s*\(\s*({rs})\s*\)\s*;"));
        let call = condition.match_at(cut, site[1].unwrap());
        let record_load = re(&format!(r"\b{rs}\s*=\s*M2C_FIELD\s*\(\s*{IDENT}\s*,\s*void\s*\*\s*\*\s*,\s*({NUMBER})\s*\)\s*;"));
        let loads = finditer(&record_load, clean, decl[1].unwrap(), site[0].unwrap());
        let Some(call) = call else { continue };
        if loads.len() != 1 {
            continue;
        }
        let Some(load_value) = integer(&gu(clean, &loads[0], 1)) else { return None };
        if load_value != offsets.0 {
            continue;
        }
        let patches = vec![
            (decl[4].unwrap(), decl[5].unwrap(), cs("void")),
            (site[4].unwrap(), site[5].unwrap(), cs("void")),
            (call[2].unwrap(), call[3].unwrap(), vec![]),
        ];
        let slash = re(r"/[*/]");
        if patches.iter().any(|(a, b, _)| slash.search(&source[*a..(*b).min(source.len())], 0).is_some()) {
            continue;
        }
        return Some(vec![(cs(FAMILY), edit(source, &patches))]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_callback_repairs.variants" => {
            let rows: Vec<(S, S, S)> = items(a[2])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &rows) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}
