//! mips_search.py: bounded MIPS search clues; displayed rows never authorize register or branch rewrites.
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeMap;

const BRANCHES: [&str; 20] = [
    "j", "b", "beq", "bne", "beqz", "bnez", "bgtz", "blez", "bltz", "bgez", "beql", "bnel", "bgtzl", "blezl", "bltzl", "bgezl", "bc1t", "bc1f", "bc1tl", "bc1fl",
];
const SLOT_EXTRA: [&str; 3] = ["jr", "jal", "jalr"];

type Row = (Vec<char>, Vec<char>, Vec<char>);

pub struct Search {
    pub register_chains: Vec<Vec<String>>,
    pub branch_target: bool,
    pub delay_slot: bool,
    pub return_copy_rotation: Vec<String>,
}

fn reg_re() -> Regex {
    rx(&[&cs(r"\$[A-Za-z0-9]+\b")], 0)
}

fn is_gpr(r: &str) -> bool {
    let b = r.as_bytes();
    if b.len() != 3 || b[0] != b'$' {
        return false;
    }
    let n = b[2];
    match b[1] {
        b'v' => n == b'0' || n == b'1',
        b'a' => (b'0'..=b'3').contains(&n),
        b't' => n.is_ascii_digit(),
        b's' => (b'0'..=b'7').contains(&n),
        _ => false,
    }
}

fn tokens(t: &[char]) -> Vec<&[char]> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if py_isspace(t[i]) {
            i += 1;
            continue;
        }
        let s = i;
        while i < t.len() && !py_isspace(t[i]) {
            i += 1;
        }
        out.push(&t[s..i]);
    }
    out
}

fn opcode(t: &[char]) -> String {
    tokens(t).first().map_or(String::new(), |x| x.iter().collect())
}

fn last_operand(t: &[char]) -> Vec<Vec<char>> {
    let tail = match t.iter().rposition(|&c| c == ',') {
        Some(p) => &t[p + 1..],
        None => t,
    };
    tokens(tail).last().map(|x| x.to_vec()).into_iter().collect()
}

fn findall_regs(re: &Regex, t: &[char]) -> Vec<String> {
    re.find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect()
}

fn sub_regs(re: &Regex, t: &[char]) -> Vec<char> {
    let mut out = vec![];
    let mut last = 0;
    for m in re.find_all(t) {
        out.extend_from_slice(&t[last..m[0].unwrap()]);
        out.extend("$reg".chars());
        last = m[1].unwrap();
    }
    out.extend_from_slice(&t[last..]);
    out
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

/// `read(rows)`; `rows` are `[marker, left, right]` rows of strings (any other shape reads as empty, as in Python).
pub fn read(rows: &[Vec<Vec<char>>]) -> Search {
    let empty = Search { register_chains: vec![], branch_target: false, delay_slot: false, return_copy_rotation: vec![] };
    if rows.is_empty() || rows.len() > 16384 || rows.iter().any(|r| r.len() != 3) {
        return empty;
    }
    let rows: Vec<Row> = rows.iter().map(|r| (r[0].clone(), r[1].clone(), r[2].clone())).collect();
    let reg = reg_re();
    if !rows.iter().any(|r| [&r.1, &r.2].iter().any(|t| reg.search(t, 0).is_some() || opcode(t) == "j")) {
        return empty;
    }
    let (mut target, mut slots) = (false, false);
    let space = cs(" ");
    for side in 1..=2 {
        let mut previous = String::new();
        for (marker, left, right) in &rows {
            let text = if side == 1 { left } else { right };
            if text.is_empty() {
                continue;
            }
            if *marker != space {
                let m: String = marker.iter().collect();
                slots |= (BRANCHES.contains(&previous.as_str()) || SLOT_EXTRA.contains(&previous.as_str())) && matches!(m.as_str(), "o" | "<" | ">" | "|");
                if BRANCHES.contains(&opcode(left).as_str()) && BRANCHES.contains(&opcode(right).as_str()) {
                    target |= last_operand(left) != last_operand(right);
                } else if BRANCHES.contains(&opcode(text).as_str()) {
                    target = true;
                }
            }
            previous = opcode(text);
        }
    }
    let mut chains: Vec<Vec<String>> = vec![];
    let mut run: Vec<&Row> = vec![];
    let flush = |run: &Vec<&Row>, chains: &mut Vec<Vec<String>>| {
        if !(2..=16).contains(&run.len()) {
            return;
        }
        let mut edges: BTreeMap<String, String> = BTreeMap::new();
        let mut reverse: BTreeMap<String, String> = BTreeMap::new();
        for (_, left, right) in run.iter().copied() {
            if sub_regs(&reg, left) != sub_regs(&reg, right) {
                return;
            }
            for (a, b) in findall_regs(&reg, left).into_iter().zip(findall_regs(&reg, right)) {
                if a == b {
                    continue;
                }
                if !is_gpr(&a) || !is_gpr(&b) || edges.get(&a).unwrap_or(&b) != &b || reverse.get(&b).unwrap_or(&a) != &a {
                    return;
                }
                edges.insert(a.clone(), b.clone());
                reverse.insert(b, a);
            }
        }
        for start in edges.keys().filter(|k| !reverse.contains_key(*k)) {
            let mut path = vec![start.clone()];
            while edges.contains_key(path.last().unwrap()) && path.len() <= 8 {
                let next = edges[path.last().unwrap()].clone();
                path.push(next);
            }
            if (2..=8).contains(&path.len()) && !edges.contains_key(path.last().unwrap()) && !chains.contains(&path) {
                chains.push(path);
            }
        }
    };
    for row in &rows {
        if row.0 == cs("r") {
            run.push(row);
        } else {
            flush(&run, &mut chains);
            run = vec![];
        }
    }
    flush(&run, &mut chains);
    chains.truncate(4);
    let rotation = return_copy_rotation(&rows.iter().map(|r| vec![r.0.clone(), r.1.clone(), r.2.clone()]).collect::<Vec<_>>()).unwrap_or_default();
    Search { register_chains: chains, branch_target: target, delay_slot: slots, return_copy_rotation: rotation }
}

/// `return_copy_rotation(rows)`. `None`: a row that is not three strings (Python raises or reads it its own way).
pub fn return_copy_rotation(rows: &[Vec<Vec<char>>]) -> Option<Vec<String>> {
    let space = cs(" ");
    let changed: Vec<&Vec<Vec<char>>> = rows.iter().filter(|r| r.len() == 3 && r[0] != space).collect();
    if !(2..=6).contains(&changed.len()) {
        return Some(vec![]);
    }
    let moved: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.len() == 3 && r[0] == cs("o") && (r[1].is_empty() || r[2].is_empty())).map(|(i, _)| i).collect();
    let window: Vec<&Vec<Vec<char>>> = if moved.len() == 2 && moved[1] - moved[0] <= 3 { rows[moved[0]..=moved[1]].iter().collect() } else { changed };
    if window.iter().any(|r| r.len() != 3) {
        return None;
    }
    let left: Vec<Vec<char>> = window.iter().filter(|r| !r[1].is_empty()).map(|r| strip(&r[1]).to_vec()).collect();
    let right: Vec<Vec<char>> = window.iter().filter(|r| !r[2].is_empty()).map(|r| strip(&r[2]).to_vec()).collect();
    let (mut sl, mut sr) = (left.clone(), right.clone());
    sl.sort();
    sr.sort();
    if left.len() != 3 || left == right || sl != sr {
        return Some(vec![]);
    }
    let copy = rx(&[&cs(r"move\s+(\$\w+),\s*\$v0\Z")], 0);
    let load = rx(&[&cs(r"lui\s+(\$\w+),\s*.+\Z")], 0);
    let copies: Vec<Vec<char>> = left.iter().filter_map(|s| copy.match_at(s, 0).map(|m| grp(s, &m, 1).unwrap().to_vec())).collect();
    let loads: Vec<Vec<char>> = left.iter().filter_map(|s| load.match_at(s, 0).map(|m| grp(s, &m, 1).unwrap().to_vec())).collect();
    if copies.len() != 1 || loads.len() != 1 || copies[0] == loads[0] {
        return Some(vec![]);
    }
    let pointer = &loads[0];
    let e = escape(pointer);
    let add = rx(&[&cs(r"addiu\s+"), &e, &cs(r",\s*"), &e, &cs(r",\s*.+\Z")], 0);
    if !left.iter().any(|s| add.match_at(s, 0).is_some()) {
        return Some(vec![]);
    }
    Some(vec![copies[0].iter().collect(), pointer.iter().collect()])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let rows = |x: &str| -> Vec<Vec<Vec<char>>> { items(x).iter().map(|r| items(r).iter().map(|c| text(c)).collect()).collect() };
    let strs = |v: &[String]| list(v, |x| s(&x.chars().collect::<Vec<_>>()));
    match name {
        "mips_search.read" => {
            let r = read(&rows(a[0]));
            let pair = |k: &str, v: String| format!("[{},{}]", s(&cs(k)), v);
            Some(format!(
                "[{},{},{},{}]",
                pair("register_chains", list(&r.register_chains, |c| strs(c))),
                pair("branch_target", b(r.branch_target)),
                pair("delay_slot", b(r.delay_slot)),
                pair("return_copy_rotation", strs(&r.return_copy_rotation))
            ))
        }
        "mips_search.return_copy_rotation" => Some(return_copy_rotation(&rows(a[0])).map_or("ni".into(), |r| strs(&r))),
        _ => None,
    }
}
