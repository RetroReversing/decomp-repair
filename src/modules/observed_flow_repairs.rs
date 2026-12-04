//! observed_flow_repairs.py: preserve the tests and reads while changing a small loop's source layout. Complete;
//! `None` (`ni`) only where `integer()` of a literal does not fit an `i128` (keep the Python).
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, integer, locals_for, plain_repair_view, refs, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice};
use super::pointer_pair_repairs::declarations;
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FIRST_READ: &str = "staged_table_entry_read";
const SENTINEL: &str = "sentinel_test_loop";
const GUARD_INIT: &str = "guard_delay_slot_initializer";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `prefix and prefix[-1] not in ';{}'`
fn bad_prefix(clean: &[char], from: usize, to: usize) -> bool {
    match rstrip(slice(clean, from, to)).last() {
        Some(c) => !";{}".contains(*c),
        None => false,
    }
}

/// `first_read(source, name, header)`.
pub fn first_read(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = plain_repair_view(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let types: BTreeMap<Text, Text> = declarations(&part, false).iter().map(|d| (d.name(&part).to_vec(), d.type_(&part).to_vec())).collect();
    let setup = re(&format!(
        r"({IDENT})\s*=(?!=)\s*&?{IDENT}\s*;\s*({IDENT})\s*=(?!=)\s*&?{IDENT}\s*;\s*if\s*\(\s*(\*\s*\1)(?=\s*(?:(?:!=|==)\s*(?:0|NULL)\s*)?\))"
    ));
    let mut options = vec![];
    for hit in finditer(&setup, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let (first, second) = (group(clean, &hit, 1), group(clean, &hit, 2));
        if first == second || !types.contains_key(first) || !types.contains_key(second) {
            continue;
        }
        if block_path(&part, hit[0].unwrap()) != vec![part.opening] {
            continue;
        }
        if !matches!(rstrip(slice(clean, part.opening + 1, hit[0].unwrap())).last(), None | Some(';')) {
            continue;
        }
        let pos = hit[0].unwrap() + clean[hit[0].unwrap()..hit[1].unwrap()].iter().position(|&c| c == ';').unwrap() + 1;
        let token = fresh(source, header, "repair_first_entry");
        let ty = rstrip(&types[first]);
        let entry_type = rstrip(&ty[..ty.len() - 1]);
        let mut text = cs("\n    ");
        text.extend_from_slice(entry_type);
        text.extend(cs(&format!(" {token};")));
        let mut second_edit = cs(&format!(" {token} = *"));
        second_edit.extend_from_slice(first);
        second_edit.push(';');
        options.push((
            FIRST_READ.to_string(),
            edit(source, &[(part.opening + 1, part.opening + 1, text), (pos, pos, second_edit), (hit[6].unwrap(), hit[7].unwrap(), cs(&token))]),
        ));
        if options.len() == 2 {
            break;
        }
    }
    options
}

/// `sentinel_loop(source, name, header, values)`.
pub fn sentinel_loop(source: &[char], name: &[char], header: &[char], values: &BTreeSet<i128>) -> Option<Vec<(String, Text)>> {
    let Some(part) = plain_repair_view(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let opening = re(&format!(r"({IDENT})\s*=\s*\*\s*({IDENT})\s*;\s*if\s*\(\s*\1\s*!=\s*({NUMBER})\s*\)\s*\{{\s*do\s*\{{"));
    let scalars: BTreeSet<Text> = locals_for(&part).iter().map(|d| d.name(&part).to_vec()).collect();
    let pointers: BTreeSet<Text> = declarations(&part, false).iter().map(|d| d.name(&part).to_vec()).collect();
    let mut options = vec![];
    for hit in finditer(&opening, clean, part.opening + 1, part.end.saturating_sub(1)) {
        if bad_prefix(clean, part.opening + 1, hit[0].unwrap()) {
            continue;
        }
        let (value, ptr, literal) = (group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 3));
        if !scalars.contains(value) || !pointers.contains(ptr) || !values.contains(&integer(literal)?) {
            continue;
        }
        let Some(end) = close(clean, hit[1].unwrap() - 1, '{', '}') else { continue };
        let v = super::escape(value).iter().collect::<String>();
        let p = super::escape(ptr).iter().collect::<String>();
        let tail_re = re(&format!(r"\s*while\s*\(\s*{v}\s*!=\s*({NUMBER})\s*\)\s*;\s*\}}(?!\s*else\b)"));
        let tail = tail_re.match_at(slice(clean, end, part.end), 0);
        let region = slice(clean, hit[1].unwrap(), end.saturating_sub(1));
        let load = re(&format!(r"\b{v}\s*=\s*\*\s*{p}\s*;\s*$")).search(region, 0);
        let (Some(tail), Some(load)) = (tail, load) else { continue };
        let tail_text = slice(clean, end, part.end);
        if integer(group(tail_text, &tail, 1))? != integer(literal)? {
            continue;
        }
        let mut expect = block_path(&part, hit[1].unwrap() - 1);
        expect.push(hit[1].unwrap() - 1);
        if block_path(&part, hit[1].unwrap() + load[0].unwrap()) != expect {
            continue;
        }
        let body = slice(source, hit[1].unwrap(), hit[1].unwrap() + load[0].unwrap());
        if re(r"\b(?:continue|switch|case)\b|\w\s*:").search(slice(clean, hit[1].unwrap(), hit[1].unwrap() + load[0].unwrap()), 0).is_some() {
            continue;
        }
        let mut repl = cs(&format!("while (({} = *{}) != {}) {{", st(value), st(ptr), st(literal)));
        repl.extend_from_slice(body);
        repl.push('}');
        options.push((SENTINEL.to_string(), edit(source, &[(hit[0].unwrap(), end + tail[1].unwrap(), repl)])));
        if options.len() == 2 {
            break;
        }
    }
    Some(options)
}

/// `guarded_initializer(source, name, header, values)`.
pub fn guarded_initializer(source: &[char], name: &[char], header: &[char], values: &BTreeSet<i128>) -> Option<Vec<(String, Text)>> {
    let Some(part) = plain_repair_view(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let locals: BTreeMap<Text, _> = locals_for(&part).into_iter().map(|d| (d.name(&part).to_vec(), d)).collect();
    let mut options = vec![];
    let init_re = re(&format!(r"\s*\{{\s*({IDENT})\s*=(?!=)\s*({NUMBER})\s*;(?=\s*(?:for|while|do)\b)"));
    for hit in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end.saturating_sub(1)) {
        if bad_prefix(clean, part.opening + 1, hit[0].unwrap()) {
            continue;
        }
        let condition_end = close_paren(clean, hit[1].unwrap() - 1);
        let tail = match condition_end {
            Some(c) if c != 0 => slice(clean, c, part.end),
            _ => continue,
        };
        let condition_end = condition_end.unwrap();
        let Some(init) = init_re.match_at(tail, 0) else { continue };
        if !values.contains(&integer(group(tail, &init, 2))?) {
            continue;
        }
        let counter = group(tail, &init, 1).to_vec();
        let brace = condition_end + clean[condition_end..].iter().position(|&c| c == '{').unwrap();
        let end = close(clean, brace, '{', '}');
        let decl = locals.get(&counter);
        let (Some(end), Some(decl)) = (end, decl) else { continue };
        if decl.end > hit[0].unwrap() {
            continue;
        }
        if block_path(&part, decl.start) != block_path(&part, hit[0].unwrap()) {
            continue;
        }
        if refs(&part, decl).iter().any(|&(s, _)| !(brace < s && s < end)) {
            continue;
        }
        let start = condition_end + init[2].unwrap();
        let stop = condition_end + init[1].unwrap();
        let mut ins = slice(source, start, stop).to_vec();
        ins.push(' ');
        options.push((GUARD_INIT.to_string(), edit(source, &[(hit[0].unwrap(), hit[0].unwrap(), ins), (start, stop, vec![])])));
        if options.len() == 2 {
            break;
        }
    }
    Some(options)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |r: Vec<(String, Text)>| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    let values = |x: &str| -> BTreeSet<i128> { items(x).iter().map(|v| v.parse().unwrap()).collect() };
    match name {
        "observed_flow_repairs.first_read" => Some(out(first_read(&text(a[0]), &text(a[1]), &text(a[2])))),
        "observed_flow_repairs.sentinel_loop" => Some(sentinel_loop(&text(a[0]), &text(a[1]), &text(a[2]), &values(a[3])).map_or("ni".to_string(), out)),
        "observed_flow_repairs.guarded_initializer" => Some(guarded_initializer(&text(a[0]), &text(a[1]), &text(a[2]), &values(a[3])).map_or("ni".to_string(), out)),
        _ => None,
    }
}
