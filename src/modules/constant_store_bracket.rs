//! constant_store_bracket.py: runs of `global = literal;` stores, with a repeated literal's duplicate dropped and one-shot stores
//! moved inside its span. Complete; a literal Python's `int(text, 0)` rejects (`010`) or that overflows 128 bits is handed back ("ni").
use super::cs;
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::paired_statement_moves::{analysis, declared, render, Stmt};
use super::pattern_repairs::{group, re};
use super::wave24a_util::{fullmatch, st};
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "constant_store_bracket";
const DROP_FAMILY: &str = "duplicate_constant_store_drop";
const LIMIT: usize = 160;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Val {
    Int(u128),
    Name(String),
}

#[derive(Clone, PartialEq, Debug)]
struct Entry {
    at: usize,
    sym: String,
    val: Val,
}

/// `_value(text)`.
fn value(text: &[char]) -> Result<Val, ()> {
    if fullmatch(IDENT, text).is_some() {
        return Ok(Val::Name(st(text)));
    }
    let mut v = text;
    while let Some(&c) = v.last() {
        if matches!(c, 'u' | 'U' | 'l' | 'L') {
            v = &v[..v.len() - 1];
        } else {
            break;
        }
    }
    let (digits, base) = if v.len() > 1 && v[0] == '0' && (v[1] == 'x' || v[1] == 'X') {
        (&v[2..], 16)
    } else if v.len() > 1 && v[0] == '0' {
        return if v.iter().all(|&c| c == '0') { Ok(Val::Int(0)) } else { Err(()) };
    } else {
        (v, 10)
    };
    let mut n: u128 = 0;
    for &c in digits {
        let d = c.to_digit(base).ok_or(())? as u128;
        n = n.checked_mul(base as u128).and_then(|x| x.checked_add(d)).ok_or(())?;
    }
    Ok(Val::Int(n))
}

fn window(source: &[char], run: &[Stmt], locals: &std::collections::BTreeSet<String>) -> Result<Vec<Vec<Entry>>, ()> {
    let store = format!(r"({IDENT})\s*=\s*({NUMBER}|{IDENT})\s*;");
    let (mut blocks, mut current): (Vec<Vec<Entry>>, Vec<Entry>) = (vec![], vec![]);
    for (at, stmt) in run.iter().enumerate() {
        let text = strip(&source[stmt.start..stmt.end]);
        let hit = fullmatch(&store, text);
        let ok = match &hit {
            Some(h) => {
                let (sym, rhs) = (st(group(text, h, 1)), group(text, h, 2));
                let only = stmt.global_writes.len() == 1 && stmt.global_writes.contains(&sym);
                if !stmt.unknown && !stmt.calls && !stmt.writes_local && only && !locals.contains(&sym) && (fullmatch(IDENT, rhs).is_none() || locals.contains(&st(rhs))) {
                    current.push(Entry { at, sym, val: value(rhs)? });
                    true
                } else {
                    false
                }
            }
            None => false,
        };
        if !ok {
            if current.len() > 1 {
                blocks.push(std::mem::take(&mut current));
            }
            current = vec![];
        }
    }
    if current.len() > 1 {
        blocks.push(current);
    }
    Ok(blocks)
}

fn dropped(block: &[Entry]) -> Vec<usize> {
    let mut seen: BTreeMap<&str, (usize, &Val)> = BTreeMap::new();
    let mut drops = vec![];
    for e in block {
        if let Some(&(at, v)) = seen.get(e.sym.as_str()) {
            if *v == e.val {
                drops.push(at);
            }
        }
        seen.insert(&e.sym, (e.at, &e.val));
    }
    drops
}

fn splice(source: &[char], run: &[Stmt], order: &[usize]) -> Text {
    let (start, end, text) = render(source, run, order);
    edit(source, &[(start, end, text)])
}

fn permutations(items: &[Entry]) -> Vec<Vec<Entry>> {
    fn go(items: &[Entry], used: &mut Vec<bool>, cur: &mut Vec<Entry>, out: &mut Vec<Vec<Entry>>) {
        if cur.len() == items.len() {
            out.push(cur.clone());
            return;
        }
        for i in 0..items.len() {
            if !used[i] {
                used[i] = true;
                cur.push(items[i].clone());
                go(items, used, cur, out);
                cur.pop();
                used[i] = false;
            }
        }
    }
    let mut out = vec![];
    go(items, &mut vec![false; items.len()], &mut vec![], &mut out);
    out
}

fn brackets(block: &[Entry], dropped: &[usize]) -> Vec<Vec<usize>> {
    let kept: Vec<Entry> = block.iter().filter(|e| !dropped.contains(&e.at)).cloned().collect();
    let mut counts: Vec<(Val, usize)> = vec![];
    for e in &kept {
        match counts.iter_mut().find(|c| c.0 == e.val) {
            Some(c) => c.1 += 1,
            None => counts.push((e.val.clone(), 1)),
        }
    }
    let count_of = |v: &Val| counts.iter().find(|c| &c.0 == v).unwrap().1;
    let mut orders = vec![];
    let shots: Vec<Entry> = kept.iter().filter(|e| matches!(e.val, Val::Int(n) if n != 0) && count_of(&e.val) == 1).cloned().collect();
    let mut values: Vec<u128> = counts.iter().filter_map(|(v, n)| match v {
        Val::Int(i) if *i != 0 && *n > 1 => Some(*i),
        _ => None,
    }).collect();
    values.sort();
    for v in values {
        let places: Vec<usize> = (0..kept.len()).filter(|&i| kept[i].val == Val::Int(v)).collect();
        let (first, last) = (places[0], *places.last().unwrap());
        for size in 1..=shots.len().min(5) {
            for i in 0..=(shots.len() - size) {
                let grp = &shots[i..i + size];
                if grp.iter().any(|e| {
                    let k = kept.iter().position(|x| x == e).unwrap();
                    first < k && k < last
                }) {
                    continue;
                }
                let variants: Vec<Vec<Entry>> = if size > 3 { vec![grp.to_vec()] } else { permutations(grp) };
                for ordered in variants {
                    let rest: Vec<&Entry> = kept.iter().filter(|e| !grp.contains(e)).collect();
                    let idx_of = |e: &Entry| rest.iter().position(|x| *x == e).unwrap();
                    let mut wh = vec![idx_of(&kept[first]) + 1];
                    if last - first > 1 {
                        let w = idx_of(&kept[last]);
                        if !wh.contains(&w) {
                            wh.push(w);
                        }
                    }
                    for index in wh {
                        let mut order: Vec<usize> = rest[..index].iter().map(|e| e.at).collect();
                        order.extend(ordered.iter().map(|e| e.at));
                        order.extend(rest[index..].iter().map(|e| e.at));
                        orders.push(order);
                    }
                }
            }
        }
    }
    orders
}

fn block_children(source: &[char], run: &[Stmt], block: &[Entry]) -> Vec<(&'static str, Text)> {
    let first = block[0].at;
    let outside: Vec<usize> = (0..run.len()).filter(|a| !block.iter().any(|e| e.at == *a)).collect();
    let (prefix, suffix) = outside.split_at(first.min(outside.len()));
    let wrap = |order: &[usize]| -> Vec<usize> { prefix.iter().copied().chain(order.iter().copied()).chain(suffix.iter().copied()).collect() };
    let drops = dropped(block);
    let mut children = vec![];
    if !drops.is_empty() {
        for order in brackets(block, &drops) {
            children.push((FAMILY, splice(source, run, &wrap(&order))));
        }
    }
    for gone in &drops {
        let order: Vec<usize> = (0..run.len()).filter(|a| a != gone).collect();
        children.push((DROP_FAMILY, splice(source, run, &order)));
    }
    for order in brackets(block, &[]) {
        children.push((FAMILY, splice(source, run, &wrap(&order))));
    }
    children
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let runs = analysis(source, name, header)?;
    let part = view(source, name);
    let locals = match &part {
        Some(p) => declared(&p.clean, p.opening, p.end),
        None => Default::default(),
    };
    let (mut found, mut seen): (Vec<(Text, Text)>, Vec<Text>) = (vec![], vec![source.to_vec()]);
    for run in runs.unwrap_or_default() {
        for block in window(source, &run, &locals)? {
            for (family, text) in block_children(source, &run, &block) {
                if !seen.contains(&text) && found.len() < LIMIT {
                    seen.push(text.clone());
                    found.push((cs(family), text));
                }
            }
        }
    }
    Ok(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_store_bracket.variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Ok(v) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
