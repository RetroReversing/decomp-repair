//! conditional_store_arms_repairs.py: a value picked into a temporary only to be stored once, written as the stores it came from.
//! `variants` answers `None` (ni) when `local_flow` nests deeper than the port follows (`TooDeep`: Python may still answer).
use super::csource::{blank, find, sub};
use super::goto_structure_repairs::Arena;
use super::integer_repair_support::Decl;
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, group, lstrip, re, rstrip, slice};
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::pyre::DOTALL;

type Text = Vec<char>;
const FAMILY: &str = "conditional_store_arms";
const RUN_FAMILY: &str = "conditional_store_run_arms";
const KEEP_FAMILY: &str = "conditional_store_arms_keep_goto";
const TESTED_FAMILY: &str = "conditional_store_tested_arms";
const IDENT: &str = r"[A-Za-z_]\w*";
const MAX_SITES: usize = 16;
const RUN_LIMITS: [usize; 3] = [2, 3, 6];
const STORED_LITERAL: &str = r"(?:\(\s*[A-Za-z_]\w*\s*\**\s*\)\s*)*\(?\s*-?(?:0[xX][0-9A-Fa-f]+|\d+(?:\.\d*f?)?)[uUlL]*\s*\)?";
const CAST: &str = r"\(\s*(?:unsigned\s+|signed\s+)?(?:[su](?:8|16|32)|f32|char|short|int|long|float|void)\s*\**\s*\)";

fn strip_(t: &[char]) -> &[char] { lstrip(rstrip(t)) }
fn s(t: &[char]) -> String { t.iter().collect() }

fn narrow_of(declared: &str) -> Option<&'static str> {
    Some(match declared {
        "u8" => "u8", "s8" => "s8", "char" => "s8", "u16" => "u16", "s16" => "s16", "short" => "s16",
        "unsigned char" => "u8", "signed char" => "s8", "unsigned short" => "u16",
        _ => return None,
    })
}

fn full(pat: &str, t: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(pat)], DOTALL, t) }

struct Func { clean: Text, arena: Arena, root: usize }

/// `_function(source, name)`: the blanked text and the parsed body.
fn function(source: &[char], name: &[char]) -> Option<Func> {
    let span_ = find(source, name)?;
    let clean = blank(source);
    let opening = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    let mut arena = Arena { sts: vec![], lists: vec![] };
    let root = arena.parse(&clean, opening + 1, end - 1).ok()?;
    Some(Func { clean, arena, root })
}

fn inline_goto_once(source: &[char], name: &[char]) -> Option<Text> {
    let f = function(source, name)?;
    let a = &f.arena;
    let mut order = vec![];
    a.blocks(f.root, &mut order);
    let body = a.lists[f.root].clone();
    for lid in order {
        let block = &a.lists[lid];
        for w in block.windows(2) {
            let (first, second) = (&a.sts[w[0]], &a.sts[w[1]]);
            if first.kind != "if" || second.kind != "if" || first.other.is_some() { continue; }
            let then = first.then.as_ref().unwrap();
            if !then.block { continue; }
            let then_stmts = &a.lists[then.list];
            let Some(&jump_id) = then_stmts.last() else { continue };
            let jump = &a.sts[jump_id];
            if jump.kind != "goto" { continue; }
            let label = jump.target.clone();
            if a.gotos(&body, label.as_deref()).len() != 1 { continue; }
            for arm in [&second.then, &second.other] {
                let Some(arm) = arm else { continue };
                if !arm.block { continue; }
                let stmts = &a.lists[arm.list];
                let Some(at) = stmts.iter().position(|&x| a.sts[x].kind == "label" && a.sts[x].name == label) else { continue };
                let run = &stmts[at + 1..];
                if run.is_empty() || run.iter().any(|&x| a.sts[x].kind != "simple") { continue; }
                let mut tail: Text = vec![];
                for (i, &x) in run.iter().enumerate() {
                    if i > 0 { tail.push(' '); }
                    tail.extend_from_slice(slice(source, a.sts[x].start, a.sts[x].end));
                }
                let lab = &a.sts[stmts[at]];
                let mut text = source[..lab.start].to_vec();
                text.extend_from_slice(&source[lab.end..]);
                let mut out = text[..jump.start].to_vec();
                out.extend_from_slice(&tail);
                out.extend_from_slice(slice(&text, jump.end, then.close));
                out.extend(" else ".chars());
                out.extend_from_slice(lstrip(&text[then.close.min(text.len())..]));
                return Some(out);
            }
        }
    }
    None
}

/// `_assignment(clean, source, stmt, var)`: (variable, value) of a plain `variable = value;` statement.
fn assignment(clean: &[char], source: &[char], a: &Arena, stmt: usize, var: Option<&[char]>) -> Option<(Text, Text)> {
    let st = &a.sts[stmt];
    if st.kind != "simple" { return None; }
    let seg = slice(clean, st.start, st.end);
    let hit = full(&format!(r"\s*({IDENT})\s*=(?!=)\s*([^;]+);"), seg)?;
    let v = group(seg, &hit, 1);
    if let Some(var) = var { if !var.is_empty() && v != var { return None; } }
    Some((v.to_vec(), strip_(&source[st.start + hit[4].unwrap()..st.start + hit[5].unwrap()]).to_vec()))
}

fn pure(expr: &[char]) -> bool {
    let b = blank(expr);
    let b = sub(&re(r"\bM2C_FIELD\s*\("), &b, &cs("("));
    let plain = sub(&re(CAST), &b, &cs(" "));
    if re(r"\+\+|--|(?<![=!<>])=(?!=)|<<=|>>=").search(&plain, 0).is_some() { return false; }
    re(r"[\w\])]\s*\(").search(&plain, 0).is_none()
}

fn uses(expr: &[char], var: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){}\b", s(var))).search(&blank(expr), 0).is_some()
}

fn dead_after(flow: &Flow, variable: &[char], pos: usize) -> bool {
    match flow.at(pos) { Some(n) => n.successors.iter().all(|&x| !flow.nodes[x].live.contains(variable)), None => false }
}

fn is_store_lhs(lhs: &[char]) -> bool {
    lhs.starts_with(&cs("*")) || lhs.starts_with(&cs("(*")) || re(r"[\[.]|->").search(lhs, 0).is_some()
}

fn run_after(clean: &[char], source: &[char], a: &Arena, block: &[usize], at: usize, var: &[char]) -> Vec<usize> {
    let mut run = vec![];
    let hi = (at + 1 + 6).min(block.len());
    for &id in &block[(at + 1).min(block.len())..hi] {
        let st = &a.sts[id];
        if st.kind != "simple" { break; }
        let seg = slice(clean, st.start, st.end);
        let Some(hit) = full(r"\s*([^;={}]+?)\s*(?<![-+*/%&|^<>!])=(?!=)\s*([^;={}]+);", seg) else { break };
        let lhs = strip_(&source[st.start + hit[2].unwrap()..st.start + hit[3].unwrap()]);
        let value = strip_(&source[st.start + hit[4].unwrap()..st.start + hit[5].unwrap()]);
        let stored = lhs.starts_with(&cs("*")) || lhs.starts_with(&cs("(*")) || re(r"\bM2C_FIELD\s*\(").match_at(lhs, 0).is_some() || re(r"[\[.]|->").search(lhs, 0).is_some();
        if !stored || !pure(lhs) || uses(lhs, var) || full(STORED_LITERAL, value).is_none() { break; }
        run.push(id);
    }
    run
}

fn byte_store(source: &[char], lhs: &[char], narrow: &str) -> bool {
    let Some(hit) = full(&format!(r"\*\s*({IDENT})"), lhs) else { return false };
    let width = |w: &str| match w { "u8" | "s8" | "char" => 1, _ => 2 };
    let name = s(group(lhs, &hit, 1));
    let b = blank(source);
    match re(&format!(r"\b(u8|s8|u16|s16|char|short)\s*\*\s*{name}\b")).search(&b, 0) {
        Some(d) => width(&s(group(&b, &d, 1))) <= width(narrow),
        None => false,
    }
}

type Site = (usize, usize, Text);
/// run length, end, replacement with the run written in both arms.
type RunInfo = (usize, usize, Text);

fn local_named<'a>(flow: &'a Flow, name: &[char]) -> Option<&'a Decl> {
    flow.locals.iter().find(|d| d.name(&flow.part) == name)
}

fn sites(source: &[char], name: &[char], flow: &Option<Flow>, mut runs: Option<&mut Vec<(usize, RunInfo)>>) -> Vec<Site> {
    let Some(f) = function(source, name) else { return vec![] };
    let Some(flow) = flow else { return vec![] };
    let a = &f.arena;
    let clean = &f.clean;
    let mut found: Vec<Site> = vec![];
    let mut order = vec![];
    a.blocks(f.root, &mut order);
    for lid in order {
        let block = &a.lists[lid];
        for (k, &store_id) in block.iter().enumerate() {
            let store = &a.sts[store_id];
            if store.kind != "simple" || k == 0 { continue; }
            let seg = slice(clean, store.start, store.end);
            let Some(hit) = full(&format!(r"\s*([^;={{}}]+?)\s*=(?!=)\s*({IDENT})\s*;"), seg) else { continue };
            let var = group(seg, &hit, 2).to_vec();
            let lhs = strip_(&source[store.start + hit[2].unwrap()..store.start + hit[3].unwrap()]).to_vec();
            let Some(declared) = local_named(flow, &var) else { continue };
            if lhs == var || uses(&lhs, &var) || !pure(&lhs) { continue; }
            if !is_store_lhs(&lhs) && flow.locals.iter().any(|d| d.name(&flow.part) == &lhs[..]) { continue; }
            let (mut condition, mut other): (Option<Text>, Option<Text>) = (None, None);
            let previous = &a.sts[block[k - 1]];
            let mut first = k - 1;
            if previous.kind == "if" && previous.other.is_none() && k >= 2 {
                let inner = &a.lists[previous.then.as_ref().unwrap().list];
                let chosen = if inner.len() == 1 { assignment(clean, source, a, inner[0], Some(&var)) } else { None };
                let Some(chosen) = chosen else { continue };
                let c = previous.cond.unwrap();
                condition = Some(strip_(slice(source, c.0, c.1)).to_vec());
                other = Some(chosen.1);
                first = k - 2;
            }
            let Some(default) = assignment(clean, source, a, block[first], Some(&var)) else { continue };
            let mut value = default.1;
            if uses(&value, &var) || !pure(&value) { continue; }
            if let (Some(c), Some(o)) = (&condition, &other) {
                if uses(c, &var) || uses(o, &var) || !pure(c) || !pure(o) { continue; }
            }
            if !dead_after(flow, &var, store.start) { continue; }
            let dtype: Vec<String> = s(declared.type_(&flow.part)).split_whitespace().map(|x| x.to_string()).collect();
            if let Some(narrow) = narrow_of(&dtype.join(" ")) {
                if !byte_store(source, &lhs, narrow) {
                    value = cs(&format!("({narrow}) ({})", s(&value)));
                    other = other.map(|o| cs(&format!("({narrow}) ({})", s(&o))));
                }
            }
            let first_start = a.sts[block[first]].start;
            let text: Text = match (&condition, &other) {
                (Some(c), Some(o)) => {
                    let t = cs(&format!("if ({}) {{ {} = {}; }} else {{ {} = {}; }}", s(c), s(&lhs), s(o), s(&lhs), s(&value)));
                    if let Some(runs) = runs.as_deref_mut() {
                        let run = run_after(clean, source, a, block, k, &var);
                        if !run.is_empty() {
                            let tail: Vec<String> = run.iter().map(|&x| s(strip_(slice(source, a.sts[x].start, a.sts[x].end)))).collect();
                            let tail = tail.join(" ");
                            let rep = cs(&format!("if ({}) {{ {} = {}; {tail} }} else {{ {} = {}; {tail} }}", s(c), s(&lhs), s(o), s(&lhs), s(&value)));
                            let last_end = a.sts[*run.last().unwrap()].end;
                            runs.push((first_start, (run.len(), last_end, rep)));
                        }
                    }
                    t
                }
                _ => cs(&format!("{} = {};", s(&lhs), s(&value))),
            };
            found.push((first_start, store.end, text));
            if found.len() >= MAX_SITES { return found; }
        }
    }
    found
}

fn tested_sites(source: &[char], name: &[char], flow: &Option<Flow>) -> Vec<Site> {
    let Some(f) = function(source, name) else { return vec![] };
    let Some(flow) = flow else { return vec![] };
    let a = &f.arena;
    let clean = &f.clean;
    let mut found: Vec<Site> = vec![];
    let mut order = vec![];
    a.blocks(f.root, &mut order);
    for lid in order {
        let block = &a.lists[lid];
        for w in block.windows(2) {
            let (test, store) = (&a.sts[w[0]], &a.sts[w[1]]);
            if store.kind != "simple" || test.kind != "if" || test.other.is_some() { continue; }
            let seg = slice(clean, store.start, store.end);
            let Some(hit) = full(&format!(r"\s*([^;={{}}]+?)\s*=(?!=)\s*((?:\(\s*[A-Za-z_][\w ]*\**\s*\)\s*)?)({IDENT})\s*;"), seg) else { continue };
            let var = group(seg, &hit, 3).to_vec();
            let cast = group(seg, &hit, 2).to_vec();
            let lhs = strip_(&source[store.start + hit[2].unwrap()..store.start + hit[3].unwrap()]).to_vec();
            let Some(declared) = local_named(flow, &var) else { continue };
            if uses(&lhs, &var) || !pure(&lhs) { continue; }
            if !is_store_lhs(&lhs) && flow.locals.iter().any(|d| d.name(&flow.part) == &lhs[..]) { continue; }
            let inner = &a.lists[test.then.as_ref().unwrap().list];
            let chosen = if inner.len() == 1 { assignment(clean, source, a, inner[0], Some(&var)) } else { None };
            let c = test.cond.unwrap();
            let condition = strip_(slice(source, c.0, c.1)).to_vec();
            let Some(chosen) = chosen else { continue };
            if !uses(&condition, &var) || !pure(&condition) { continue; }
            let mut other = chosen.1;
            if uses(&other, &var) || !pure(&other) || !dead_after(flow, &var, store.start) { continue; }
            let dtype: Vec<String> = s(declared.type_(&flow.part)).split_whitespace().map(|x| x.to_string()).collect();
            if let Some(narrow) = narrow_of(&dtype.join(" ")) {
                if cast.is_empty() && full(r"0|[1-9]\d?|0x[0-7]?[0-9A-Fa-f]", &other).is_none() {
                    other = cs(&format!("({narrow}) ({})", s(&other)));
                }
            }
            if !cast.is_empty() && full(r"\w+", &other).is_none() { other = cs(&format!("({})", s(&other))); }
            let text = cs(&format!("if ({}) {{ {} = {}{}; }} else {{ {} = {}{}; }}", s(&condition), s(&lhs), s(&cast), s(&other), s(&lhs), s(&cast), s(&var)));
            found.push((test.start, store.end, text));
            if found.len() >= MAX_SITES { return found; }
        }
    }
    found
}

fn apply_desc(source: &[char], mut group_: Vec<Site>) -> Text {
    group_.sort();
    group_.reverse();
    let mut text = source.to_vec();
    for (start, end, new) in group_ {
        let mut o = text[..start].to_vec();
        o.extend_from_slice(&new);
        o.extend_from_slice(&text[end.min(text.len())..]);
        text = o;
    }
    text
}

fn tested(source: &[char], name: &[char], flow: &Option<Flow>) -> Vec<(String, Text)> {
    let sites = tested_sites(source, name, flow);
    let mut groups: Vec<Vec<Site>> = sites.iter().map(|x| vec![x.clone()]).collect();
    if sites.len() > 1 { groups.push(sites.clone()); }
    groups.into_iter().map(|g| (TESTED_FAMILY.to_string(), apply_desc(source, g))).collect()
}

fn rewrite(source: &[char], name: &[char], flow: &Option<Flow>) -> Option<Text> {
    let found = sites(source, name, flow, None);
    if found.is_empty() { return None; }
    let mut text = source.to_vec();
    let mut taken = source.len() + 1;
    let mut sorted = found;
    sorted.sort();
    sorted.reverse();
    for (start, end, new) in sorted {
        if end > taken { continue; }
        let mut o = text[..start].to_vec();
        o.extend_from_slice(&new);
        o.extend_from_slice(&text[end..]);
        text = o;
        taken = start;
    }
    Some(text)
}

fn run_arms(source: &[char], name: &[char], flow: &Option<Flow>) -> Vec<(String, Text)> {
    let mut runs: Vec<(usize, RunInfo)> = vec![];
    let found = sites(source, name, flow, Some(&mut runs));
    let mut out: Vec<(String, Text)> = vec![];
    for limit in RUN_LIMITS {
        let (mut text, mut taken, mut used) = (source.to_vec(), source.len() + 1, false);
        let mut sorted = found.clone();
        sorted.sort();
        sorted.reverse();
        for (start, mut end, mut new) in sorted {
            // dict semantics: a later site with the same start overwrote the earlier record
            if let Some((_, r)) = runs.iter().rev().find(|(k, _)| *k == start) {
                if r.0 <= limit { end = r.1; new = r.2.clone(); used = true; }
            }
            if end > taken { continue; }
            let mut o = text[..start].to_vec();
            o.extend_from_slice(&new);
            o.extend_from_slice(&text[end..]);
            text = o;
            taken = start;
        }
        if used && out.iter().all(|(_, seen)| *seen != text) { out.push((RUN_FAMILY.to_string(), text)); }
    }
    out
}

/// `variants(source, name)`; `None` when `local_flow` is nested deeper than the port follows.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result = vec![];
    let mut inlined = source.to_vec();
    for _ in 0..4 {
        match inline_goto_once(&inlined, name) { Some(step) => inlined = step, None => break }
    }
    let flow = analyze_checked(source, name, None, false).ok()?;
    if inlined != source {
        let inflow = analyze_checked(&inlined, name, None, false).ok()?;
        if let Some(text) = rewrite(&inlined, name, &inflow) { if !text.is_empty() { result.push((FAMILY.to_string(), text)); } }
    }
    if let Some(text) = rewrite(source, name, &flow) {
        if !text.is_empty() { result.push(((if inlined != source { KEEP_FAMILY } else { FAMILY }).to_string(), text)); }
    }
    result.extend(tested(source, name, &flow));
    result.extend(run_arms(source, name, &flow));
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "conditional_store_arms_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&cs(f)), super::fmt::s(t)]))))
        }
        _ => None,
    }
}
