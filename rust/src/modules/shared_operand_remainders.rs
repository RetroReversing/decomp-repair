//! shared_operand_remainders.py: remainders/quotients of one variable by different constants, named in fresh locals.
//!
//! Domain: a numeric literal `K` that Python's `int(K, 0)` rejects (a decimal with a leading zero such as `08`) or that exceeds
//! 128 bits answers `ni` (keep the Python). Unicode digits (`\d` matches them in Python) are outside the generators' domain.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::scan::py_isspace;

const FAMILY: &str = "shared_operand_remainders";
const ID: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"0[xX][0-9A-Fa-f]+|\d+";
const SIGNED: [&str; 8] = ["s32", "int", "signed", "s16", "s8", "short", "char", "long"];
const UNSIGNED: [&str; 4] = ["u32", "unsigned", "u16", "u8"];
const LIMIT: usize = 8;

fn words(t: &[char]) -> Vec<String> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect()).collect()
}

/// `_type(text, var)`: `s32`/`u32` or None.
fn type_of(text: &[char], var: &[char]) -> Option<&'static str> {
    let w: Vec<&str> = SIGNED.iter().chain(UNSIGNED.iter()).copied().collect();
    let w = w.join("|");
    let pat = rx(&[
        &cs(&format!(r"\b((?:(?:extern|static|volatile|const|register)\s+)*)((?:{w})(?:\s+(?:{w}))*)\s+(?:{ID}\s*(?:\[[^\]]*\])?\s*(?:=[^,;]*)?,\s*)*")),
        var, &cs(r"\s*[;,=)]"),
    ], 0);
    let hit = pat.search(text, 0)?;
    let (q, ty) = (grp(text, &hit, 1).unwrap(), grp(text, &hit, 2).unwrap());
    if find_sub(q, &cs("volatile"), 0).is_some() { return None; }
    let tw = words(ty);
    let uns = tw.iter().any(|x| UNSIGNED.contains(&x.as_str())) && !tw.iter().any(|x| x == "signed");
    Some(if uns { "u32" } else { "s32" })
}

struct Item { start: usize, op_var: Vec<char>, res: Vec<char>, op_start: usize, op_end: usize, op: char, k: Vec<char> }

fn groups(clean: &[char], lo: usize, hi: usize) -> Vec<Vec<Item>> {
    let statement = rx(&[&cs(&format!(r"(?<=[;{{}}])(\s*)({ID})\s*=\s*([^;{{}}=]+);"))], 0);
    let operation = rx(&[&cs(&format!(r"\(\s*({ID})\s*([%/])\s*({NUMBER})\s*\)"))], 0);
    let (mut runs, mut run, mut last_end): (Vec<Vec<Item>>, Vec<Item>, Option<usize>) = (vec![], vec![], None);
    for hit in finditer(&statement, clean, lo, hi) {
        let expr = grp(clean, &hit, 3).unwrap();
        let ops = operation.find_all(expr);
        let base = hit[6].unwrap();
        let res = grp(clean, &hit, 2).unwrap();
        let ok = ops.len() == 1 && res != grp(expr, &ops[0], 1).unwrap();
        let adjacent = last_end.is_some_and(|le| strip(&clean[le..hit[0].unwrap()]).is_empty());
        if !ok {
            if run.len() > 1 { runs.push(std::mem::take(&mut run)); }
            run = vec![];
            last_end = hit[1];
            continue;
        }
        let o = &ops[0];
        let op_var = grp(expr, o, 1).unwrap().to_vec();
        let item = Item {
            start: hit[4].unwrap(), op_var: op_var.clone(), res: res.to_vec(), op_start: base + o[0].unwrap(), op_end: base + o[1].unwrap(),
            op: grp(expr, o, 2).unwrap()[0], k: grp(expr, o, 3).unwrap().to_vec(),
        };
        if !run.is_empty() && adjacent && run[0].op_var == op_var && run.iter().all(|r| r.res != op_var) {
            run.push(item);
        } else {
            if run.len() > 1 { runs.push(std::mem::take(&mut run)); }
            run = vec![item];
        }
        last_end = hit[1];
    }
    if run.len() > 1 { runs.push(run); }
    runs
}

fn fresh(text: &[char], stem: &str, taken: &mut Vec<Vec<char>>) -> Vec<char> {
    let (mut name, mut n) = (stem.to_string(), 1);
    loop {
        let nm = cs(&name);
        let used = rx(&[&cs(r"\b"), &nm, &cs(r"\b")], 0).search(text, 0).is_some();
        if !(used || taken.contains(&nm)) { taken.push(nm.clone()); return nm; }
        n += 1;
        name = format!("{stem}_{n}");
    }
}

/// `int(k, 0)`: `Err(())` when out of the stated domain.
fn value(k: &[char]) -> Result<u128, ()> {
    match int0(k) { Ok(Some(v)) => Ok(v), _ => Err(()) }
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Some(vec![]) };
    let mut out: Vec<Vec<char>> = vec![];
    for run in groups(&clean, opening + 1, sp.1).into_iter().take(LIMIT) {
        let var = run[0].op_var.clone();
        let mut ops: Vec<(char, u128)> = vec![];
        for r in &run {
            let p = (r.op, value(&r.k).ok()?);
            if !ops.contains(&p) { ops.push(p); }
        }
        if ops.len() < 2 { continue; }
        let kind = type_of(&clean[sp.0..sp.1], &var)
            .or_else(|| type_of(&blank(&source[..sp.0]), &var))
            .or_else(|| type_of(header, &var));
        let Some(kind) = kind else { continue };
        let mut taken = vec![];
        let mut names = vec![];
        for r in &run {
            let stem = format!("{}{}", if r.op == '%' { "rem" } else { "quo" }, value(&r.k).ok()?);
            names.push(fresh(source, &stem, &mut taken));
        }
        let before = &clean[..run[0].start];
        let indent = match before.iter().rposition(|&c| c == '\n') { Some(p) => &before[p + 1..], None => before };
        let sets: Vec<Vec<char>> = names.iter().zip(&run).map(|(n, r)| join(&[n, &cs(" = "), &var, &cs(&format!(" {} ", r.op)), &r.k, &cs(";")])).collect();
        let mut body = source.to_vec();
        let mut pairs: Vec<(&Item, &Vec<char>)> = run.iter().zip(&names).collect();
        pairs.sort_by(|a, b| b.0.op_start.cmp(&a.0.op_start));
        for (r, n) in pairs {
            body = join(&[&body[..r.op_start], n, &body[r.op_end..]]);
        }
        let decl_at = opening + 1;
        let mut decls: Vec<char> = vec![];
        for n in &names { decls.extend(join(&[&cs("\n    "), &cs(kind), &cs(" "), n, &cs(";")])); }
        let rev: Vec<Vec<char>> = sets.iter().rev().cloned().collect();
        let sep = join(&[&cs("\n"), indent]);
        for order in [&sets, &rev] {
            let joined: Vec<char> = order.join(sep.as_slice());
            let child = join(&[&body[..run[0].start], &joined, &cs("\n"), indent, &body[run[0].start..]]);
            let child = join(&[&child[..decl_at], &decls, &child[decl_at..]]);
            if child != source { out.push(child); }
        }
    }
    let mut unique: Vec<Vec<char>> = vec![];
    for s in out { if !unique.contains(&s) { unique.push(s); } }
    Some(unique.into_iter().map(|s| (cs(FAMILY), s)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_operand_remainders.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
