//! dead_stack_clear_array.py: a run of `sh $zero, N($sp)` stores the target interleaves with its other stores, written as
//! a local array. Complete except where Python's `int(x, 0)` raises (a decimal offset with a leading zero, or one beyond
//! 128 bits): `None` (keep the Python).
use super::csource::{splitlines, strip};
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{grp, int0, rfind_ch};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "dead_stack_clear_array";
const BLOCK_FAMILY: &str = "dead_stack_clear_block";
const LIMIT: usize = 16;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn width(op: &str) -> Option<(i128, &'static str)> {
    match op {
        "sb" => Some((1, "s8")),
        "sh" => Some((2, "s16")),
        "sw" => Some((4, "s32")),
        _ => None,
    }
}

/// One entry of the zero-store run: `(op, offset, index of the next store through another base)`.
pub type Run = Vec<(String, i128, Option<usize>)>;

/// `clears(asm)`. `Err(())`: Python raises. `Ok(None)`: Python's `None`.
pub fn clears(asm: &[char]) -> Result<Option<(String, Run)>, ()> {
    let insn = re(r"^(?:/\*.*?\*/\s*)?([a-z][a-z0-9.]*)\s+([^#\n]*?)\s*$");
    let store = re(&format!(r"^\$(\w+)\s*,\s*(-?{NUMBER}|%lo\([^)]*\))\(\$(\w+)\)$"));
    let ops = ["sb", "sh", "sw", "sd", "swc1", "sdc1", "swl", "swr", "sdl", "sdr", "swc2", "sdc2"];
    let mut stores: Vec<(String, String, i128, String)> = vec![];
    let mut last_call: isize = -1;
    for line in splitlines(asm) {
        let text = strip(line);
        let Some(hit) = insn.match_at(text, 0) else { continue };
        let op: String = grp(text, &hit, 1).unwrap().iter().collect();
        let args = grp(text, &hit, 2).unwrap();
        if op == "jal" || op == "jalr" {
            last_call = stores.len() as isize;
        }
        if !ops.contains(&op.as_str()) {
            continue;
        }
        let Some(f) = store.match_at(args, 0) else { continue };
        let off = grp(args, &f, 2).unwrap();
        let value: i128 = if off[0] == '%' {
            0
        } else {
            let (neg, digits) = if off[0] == '-' { (true, &off[1..]) } else { (false, off) };
            let v = int0(digits).map_err(|_| ())?.ok_or(())? as i128;
            if neg { -v } else { v }
        };
        stores.push((op, grp(args, &f, 1).unwrap().iter().collect(), value, grp(args, &f, 3).unwrap().iter().collect()));
    }
    let mut seen = 0usize;
    let mut numbered: Vec<(String, String, i128, Option<usize>)> = vec![];
    for (op, src, off, base) in stores {
        if base == "sp" {
            numbered.push((op, src, off, None));
        } else {
            numbered.push((op, src, off, Some(seen)));
            seen += 1;
        }
    }
    let tail: &[_] = if last_call >= 0 { &numbered[(last_call as usize + 1).min(numbered.len())..] } else { &numbered[..] };
    let mut run: Run = vec![];
    for (position, (op, src, off, order)) in tail.iter().enumerate() {
        if order.is_some() || width(op).is_none() || src != "zero" {
            continue;
        }
        let following = tail[position + 1..].iter().find_map(|t| t.3);
        run.push((op.clone(), *off, following));
    }
    let ops_seen: BTreeSet<&String> = run.iter().map(|r| &r.0).collect();
    if run.len() < 2 || ops_seen.len() != 1 {
        return Ok(None);
    }
    let op = run[0].0.clone();
    let step = width(&op).unwrap().0;
    let mut offsets: Vec<i128> = run.iter().map(|r| r.1).collect();
    offsets.sort();
    if run.len() > LIMIT || offsets.windows(2).any(|w| w[1] - w[0] != step) {
        return Ok(None);
    }
    Ok(Some((op, run)))
}

fn indent_at(clean: &[char], at: usize) -> Text {
    let line = rfind_ch(clean, '\n', 0, at).map_or(0, |p| p + 1);
    clean[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn globals(source: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^\s*extern\s+[^;(]*?\b({IDENT})\s*;"))
        .find_all(source)
        .iter()
        .map(|m| source[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect()
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let Some((op, run)) = clears(asm).ok()? else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let mut run = run;
    run.sort_by_key(|r| r.1);
    let kind = width(&op).unwrap().1;
    let clean = &part.clean;
    if re(r"\bsp\b").search(&clean[part.opening..part.end.min(clean.len())], 0).is_some() {
        return Some(vec![]);
    }
    let body_start = part.opening + 1;
    let names = globals(source);
    let statement = re_m(&format!(
        r"^([ \t]*)(\*[^=;\n]*|{IDENT}(?:\s*(?:\[[^\]\n]*\]|->\s*{IDENT}|\.\s*{IDENT}))+|{IDENT})\s*=(?!=)[^;\n]*;[ \t]*$"
    ));
    let marks = re(r"[*\[\].>]");
    let statements: Vec<Vec<Option<usize>>> = finditer(&statement, clean, body_start, part.end)
        .into_iter()
        .filter(|m| {
            let lhs = grp(clean, m, 2).unwrap();
            marks.search(lhs, 0).is_some() || names.contains(strip(lhs))
        })
        .collect();
    let scaffold_re = re_m(&format!(
        r"^([ \t]*)volatile\s+(?:unsigned\s+)?(?:char|short|int|u8|s8|u16|s16|u32|s32)\s+({IDENT})\s*;[ \t]*\n"
    ));
    let region = &clean[body_start..part.end.min(clean.len())];
    let scaffold = finditer(&scaffold_re, clean, body_start, part.end).into_iter().find(|m| {
        let n: String = grp(clean, m, 2).unwrap().iter().collect();
        re(&format!(r"\b{n}\b")).find_all(region).len() == 1
    });
    let mut first = vec![];
    for (_, _, following) in &run {
        match following {
            Some(f) if *f < statements.len() => first.push(statements[*f].clone()),
            _ => return Some(vec![]),
        }
    }
    let declaration = format!("{kind} sp[{}];", run.len());
    let lowest = first.iter().min_by_key(|m| m[0].unwrap()).unwrap().clone();
    let mut children = vec![];
    let starts: BTreeSet<usize> = first.iter().map(|m| m[0].unwrap()).collect();
    for family in [FAMILY, BLOCK_FAMILY] {
        let targets: Vec<Vec<Option<usize>>> = if family == FAMILY { first.clone() } else { vec![lowest.clone(); first.len()] };
        if family == BLOCK_FAMILY && starts.len() == 1 {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        if let Some(sc) = &scaffold {
            let mut t = grp(clean, sc, 1).unwrap().to_vec();
            t.extend(cs(&declaration));
            t.push('\n');
            edits.push((sc[0].unwrap(), sc[1].unwrap(), t));
        } else {
            let ends = declaration_ends(&part);
            let Some(&last) = ends.last() else { return Some(vec![]) };
            let mut t = vec!['\n'];
            t.extend(indent_at(clean, last));
            t.extend(cs(&declaration));
            edits.push((last, last, t));
        }
        let mut before: Vec<(usize, Text)> = vec![];
        for (k, target) in targets.iter().enumerate() {
            let at = target[0].unwrap();
            let mut line = grp(clean, target, 1).unwrap().to_vec();
            line.extend(cs(&format!("sp[{k}] = 0;\n")));
            match before.iter_mut().find(|b| b.0 == at) {
                Some(b) => b.1.extend(line),
                None => before.push((at, line)),
            }
        }
        edits.extend(before.into_iter().map(|(at, t)| (at, at, t)));
        children.push((cs(family), edit(&part.source, &edits)));
    }
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let asm_of = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "dead_stack_clear_array.clears" => {
            let r = clears(&asm_of(a[0])).ok()?;
            Some(opt(r, |(op, run)| {
                let ops = cs(&op);
                tuple(&[s(&ops), list(&run, |(o, off, f)| tuple(&[s(&cs(o)), off.to_string(), opt(*f, |x| x.to_string())]))])
            }))
        }
        "dead_stack_clear_array.variants" => {
            let asm = a.get(2).map_or(vec![], |x| asm_of(x));
            variants(&text(a[0]), &text(a[1]), &asm).map(|v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
