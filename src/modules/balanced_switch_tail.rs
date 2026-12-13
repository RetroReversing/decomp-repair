//! balanced_switch_tail.py: pair short measured instruction gains and losses before a later jump table.
//! Public Python-named function: `variants(source, name, rows, *, header='')`; `rows` are `(mark, left, right)` triples.
//! `None` (ni) where Python raises (`int(text, 0)` of a leading-zero shift or store offset, `integer` of a literal past
//! 128 bits, no `{` after the guard).
use super::csource::{strip, sub};
use super::goto_structure_repairs::Arena;
use super::integer_repair_support::{edit, integer, locals_for, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{in_scope, typed_locals, visible};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, slice_from, span};
use super::wave3_m_util::int0;
use super::escape;
use crate::scan::py_isspace;
use std::collections::HashSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Row = (Text, Text, Text);
type Edit = (usize, usize, Text);

const FAMILY: &str = "balanced_switch_tail_layout";
const JOIN: &str = "repair_shared_case_tail";
const REG: &str = r"\$\w+";
const WORD: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const FLOAT: &str = r"(?:\d+(?:\.\d*)?|\.\d+)[fF]";
const LABEL: &str = r"^[ \t]*(?:case\s+([^:]+?)\s*|default\s*):";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn tx(s: &str) -> Text {
    s.chars().collect()
}

fn fm(pattern: &str, text: &str) -> Option<Vec<String>> {
    let t = tx(text);
    let m = re(&format!(r"(?:{pattern})\Z")).match_at(&t, 0)?;
    Some((0..m.len() / 2).map(|k| match (m[2 * k], m[2 * k + 1]) { (Some(a), Some(b)) => st(&t[a..b]), _ => String::new() }).collect())
}

fn int_base0(t: &str) -> R<i128> {
    match int0(&tx(t)) {
        Ok(Some(v)) => i128::try_from(v).map_err(|_| ()),
        _ => Err(()),
    }
}
fn integer_s(t: &str) -> R<i128> {
    integer(&tx(t)).ok_or(())
}

/// Python `str.split()` joined: whitespace removed.
fn squeeze(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn ends_statement(clean: &[char], from: usize, to: usize) -> bool {
    matches!(rstrip(slice(clean, from, to)).last(), Some(';') | Some('{') | Some('}') | Some(':'))
}

fn defined_constant_mode(part: &View, name: &[char], step: i128) -> R<bool> {
    let n = st(name);
    let body = part.body();
    let found: Vec<Text> = re(&format!(r"\b{n}\s*=\s*([^;]+);")).find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    if found.is_empty() {
        return Ok(false);
    }
    let number = re(&format!(r"(?:{NUMBER})\Z"));
    for value in &found {
        let v = strip(value);
        if number.match_at(v, 0).is_none() {
            return Ok(false);
        }
        if integer(v).ok_or(())? * step > 32767 {
            return Ok(false);
        }
    }
    Ok(re(&format!(r"(?&)\s*\(*\s*{n}\b|\b{n}\s*(?:\+\+|--|[-+*/%&|^]=)|(?:\+\+|--)\s*{n}\b")).search(body, 0).is_none())
}

fn deferred_index(part: &View, target: &[(bool, String)], prior: &[(bool, String)], locals: &[(Text, Text)]) -> R<Vec<Edit>> {
    let clean = &part.clean;
    let shift = format!(r"sll ({REG}), ({REG}), ({WORD})");
    let mut wanted: Vec<i128> = vec![];
    for pos in 1..target.len() {
        let Some(first) = fm(&shift, &target[pos].1) else { continue };
        let amount = int_base0(&first[3])?;
        if !(0 < amount && amount < 6) || !target[pos - 1].1.starts_with("bnez ") {
            continue;
        }
        let tail = &target[(pos + 1).min(target.len())..(pos + 16).min(target.len())];
        for k in 0..tail.len().saturating_sub(1) {
            let (branch, (flag, line)) = (&tail[k].1, &tail[k + 1]);
            if *flag && *line == target[pos].1 && branch.starts_with("bc1f ") {
                if prior.iter().any(|(changed, text)| {
                    *changed && fm(&shift, text).map_or(false, |old| old[2] == first[2] && old[3] == first[3] && old[1] != first[1])
                }) {
                    wanted.push(1i128 << amount);
                }
                break;
            }
        }
    }
    let scale = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*(({IDENT})\s*\*\s*({NUMBER}))\s*;[ \t]*\n\1if\s*\(([^;\n{{}}]+?)\|\|\s*\(\(\s*\2\s*=\s*\3\s*,\s*"
    ));
    // groups: 1 indent, 2 index, 3 scale, 4 mode, 5 width, 6 left
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&scale, clean, part.opening + 1, part.end) {
        let (mode, index, step) = (group(clean, &m, 4), group(clean, &m, 2), integer(group(clean, &m, 5)).ok_or(())?);
        let kind = |n: &[char]| locals.iter().find(|(k, _)| k == n).map(|(_, t)| st(t));
        if !wanted.contains(&step) || mode == index || [mode, index].iter().any(|n| !matches!(kind(n).as_deref(), Some("s32") | Some("int"))) {
            continue;
        }
        if !ends_statement(clean, part.opening + 1, span(&m, 0).0) {
            continue;
        }
        let opening = span(&m, 6).0 - 1;
        let end = close(clean, opening, '(', ')');
        let block = end.and_then(|e| re(r"\s*\{").match_at(slice_from(clean, e), 0));
        let (Some(end), Some(block)) = (end, block) else { continue };
        if !defined_constant_mode(part, mode, step)? {
            continue;
        }
        let brace = end + block[1].unwrap() - 1;
        let Some(stop) = close(clean, brace, '{', '}') else { continue };
        let usage = re(&format!(r"\b{}\b", st(index)));
        if usage.find_all(part.body()).len() != 4 || usage.find_all(slice(clean, brace, stop)).len() != 1 {
            continue;
        }
        let body = slice(clean, brace, stop);
        if re(r"\b(?:case|default|goto|asm|__asm__)\b").search(body, 0).is_some() || re_m(r"^[ \t]*\w+:").search(body, 0).is_some() {
            continue;
        }
        let scale_text = group(clean, &m, 3);
        let assignment = format!("{} = {};", st(index), st(scale_text));
        let guard = slice(&part.source, span(&m, 6).0, span(&m, 0).1);
        let cleaned = sub(&re(&format!(r"\(\(\s*{}\s*=\s*{}\s*,\s*$", st(index), st(&escape(scale_text)))), guard, &tx("(("));
        if cleaned == guard || re(r"/[*/]|#").search(slice(&part.source, span(&m, 0).0, span(&m, 0).1), 0).is_some() {
            continue;
        }
        let indent = st(group(clean, &m, 1));
        let text = format!("{indent}if ({}{}\n{indent}  {assignment}", st(&cleaned), st(slice(&part.source, span(&m, 0).1, brace + 1)));
        edits.push((span(&m, 0).0, brace + 1, tx(&text)));
    }
    Ok(edits)
}

fn constant_args(window: &[&str]) -> R<(Option<i128>, Option<i128>)> {
    let (mut a1, mut a2) = (None, None);
    for line in window {
        if let Some(m) = fm(&format!(r"addiu \$(a[12]), \$zero, ({WORD})"), line) {
            let v = integer_s(&m[2])?;
            if m[1] == "a1" { a1 = Some(v) } else { a2 = Some(v) }
        } else if let Some(m) = fm(r"move \$(a[12]), \$zero", line) {
            if m[1] == "a1" { a1 = Some(0) } else { a2 = Some(0) }
        }
    }
    Ok((a1, a2))
}

type SeedKey = (String, Option<i128>, Option<i128>);

fn saved_result_sites(part: &View, target: &[(bool, String)]) -> R<Vec<Edit>> {
    let clean = &part.clean;
    let float_reg = r"(\$f(?:2[02468]|30))";
    let mut call_keys: Vec<SeedKey> = vec![];
    for (i, (_, line)) in target.iter().enumerate() {
        let Some(call) = fm(&format!(r"jal ({IDENT})"), line) else { continue };
        let tail = &target[(i + 2).min(target.len())..(i + 9).min(target.len())];
        let mv = tail.iter().enumerate().find_map(|(k, (flag, op))| fm(&format!(r"mov\.s {float_reg}, \$f0"), op).map(|m| (k, m[1].clone(), *flag)));
        let Some(mv) = mv else { continue };
        let ok = tail[mv.0 + 1..].iter().any(|(flag, op)| {
            fm(&format!(r"mov\.s {float_reg}, {float_reg}"), op).map_or(false, |m| m[2] == mv.1 && m[1] != m[2] && (mv.2 || *flag))
        });
        if !ok {
            continue;
        }
        let window: Vec<&str> = target[i.saturating_sub(4)..(i + 2).min(target.len())].iter().map(|t| t.1.as_str()).collect();
        let (a1, a2) = constant_args(&window)?;
        let key = (call[1].clone(), a1, a2);
        if !call_keys.contains(&key) {
            call_keys.push(key);
        }
    }
    let floats = typed_locals(part, r"(?:f32|float)");
    let seed = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*(({IDENT})\(\s*{IDENT}\s*,\s*({NUMBER})\s*,\s*({NUMBER})\s*\))\s*;\n\1((?:var|temp)_fs[0-5](?:_\d+)?)\s*=\s*((?:\(\s*\2\s*\*\s*\2\s*\)\s*\*\s*{FLOAT}|\2\s*\*\s*(?:{FLOAT}|\2)))\s*;"
    ));
    // groups: 1 indent, 2 input, 3 call, 4 callee, 5 a, 6 b, 7 acc, 8 product
    let mut out: Vec<Edit> = vec![];
    for m in finditer(&seed, clean, part.opening + 1, part.end) {
        let (src, acc) = (group(clean, &m, 2).to_vec(), group(clean, &m, 7).to_vec());
        let key: SeedKey = (st(group(clean, &m, 4)), Some(integer(group(clean, &m, 5)).ok_or(())?), Some(integer(group(clean, &m, 6)).ok_or(())?));
        if !call_keys.contains(&key) || src == acc {
            continue;
        }
        let mut bad = false;
        for var in [&src, &acc] {
            match floats.iter().find(|(k, _)| k == var) {
                Some((_, (_, at))) if in_scope(part, *at, span(&m, 0).0) => {}
                _ => bad = true,
            }
        }
        if bad {
            continue;
        }
        let (s, a) = (st(&src), st(&acc));
        if re(&format!(r"(?&)\s*\(*\s*(?:{s}|{a})\b")).search(part.body(), 0).is_some() {
            continue;
        }
        if !ends_statement(clean, part.opening + 1, span(&m, 0).0) || re(r"/[*/]|#").search(slice(&part.source, span(&m, 0).0, span(&m, 0).1), 0).is_some() {
            continue;
        }
        let product = sub(&re(&format!(r"\b{s}\b")), group(clean, &m, 8), &acc);
        let pad = st(group(clean, &m, 1));
        let text = format!("{pad}{a} = {};\n{pad}{s} = {a};\n{pad}{a} = {};", st(group(clean, &m, 3)), st(&product));
        out.push((span(&m, 0).0, span(&m, 0).1, tx(&text)));
    }
    Ok(out)
}

fn stores(rows: &[&str]) -> R<Vec<i128>> {
    let mut out: Vec<i128> = vec![];
    for op in rows {
        if let Some(m) = fm(&format!(r"(?:sw|sb) ({REG}), ({WORD})\(({REG})\)"), op) {
            let v = int_base0(&m[2])?;
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    Ok(out)
}

fn tail_witness(target: &[(bool, String)], prior: &[(bool, String)], prefix_callee: &str, shared_callee: &str, offsets: &[i128]) -> R<bool> {
    for (pos, (_, op)) in target.iter().enumerate() {
        if *op != format!("jal {shared_callee}") || pos < 8 {
            continue;
        }
        let window = &target[pos - 8..(pos + 2).min(target.len())];
        let ops: Vec<&str> = window.iter().map(|w| w.1.as_str()).collect();
        let got = stores(&ops)?;
        if offsets.iter().all(|o| got.contains(o))
            && window.iter().any(|(_, line)| *line == format!("jal {prefix_callee}"))
            && window.iter().any(|(flag, line)| *flag && line.starts_with("j "))
        {
            let old: Vec<&str> = prior.iter().filter(|p| p.0).map(|p| p.1.as_str()).collect();
            let old_stores = stores(&old)?;
            if offsets.iter().all(|o| old_stores.contains(o)) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn depth(t: &[char], start: usize, at: usize) -> i64 {
    slice(t, start, at).iter().map(|&c| (c == '{') as i64 - (c == '}') as i64).sum()
}

fn shared_tail(part: &View, target: &[(bool, String)], prior: &[(bool, String)]) -> R<Vec<Vec<Edit>>> {
    let clean = &part.clean;
    let number = re(&format!(r"(?:{NUMBER})\Z"));
    let slot = re(&format!(r"\+\s*({NUMBER})\s*\)"));
    let label_re = re_m(LABEL);
    let mut rewrites: Vec<Vec<Edit>> = vec![];
    for switch in finditer(&re(r"\bswitch\s*\("), clean, part.opening + 1, part.end) {
        let after = close(clean, span(&switch, 0).1 - 1, '(', ')');
        let brace = after.and_then(|a| re(r"\s*\{").match_at(slice_from(clean, a), 0));
        let (Some(after), Some(brace)) = (after, brace) else { continue };
        let start = after + brace[1].unwrap();
        let Some(end) = close(clean, start - 1, '{', '}') else { continue };
        let labels: Vec<Vec<Option<usize>>> = finditer(&label_re, clean, start, end - 1).into_iter().filter(|m| depth(clean, start, span(m, 0).0) == 0).collect();
        let mut boundaries: Vec<usize> = labels.iter().map(|m| span(m, 0).0).collect();
        boundaries.push(end - 1);
        for index in 0..labels.len().saturating_sub(1) {
            let (first, second) = (&labels[index], &labels[index + 1]);
            let numeric = |m: &Vec<Option<usize>>| m[2].is_some() && span(m, 1).0 < span(m, 1).1 && number.match_at(group(clean, m, 1), 0).is_some();
            if !(numeric(first) && numeric(second)) {
                continue;
            }
            let mut arena = Arena::empty();
            let Ok(a_list) = arena.parse(clean, span(first, 0).1, span(second, 0).0) else { continue };
            let Ok(b_list) = arena.parse(clean, span(second, 0).1, boundaries[index + 2]) else { continue };
            let a: Vec<(usize, usize)> = arena.lists[a_list].iter().map(|&s| (arena.sts[s].start, arena.sts[s].end)).collect();
            let b: Vec<(usize, usize)> = arena.lists[b_list].iter().map(|&s| (arena.sts[s].start, arena.sts[s].end)).collect();
            if a.len() < 5 || b.len() != 5 || [&a, &b].iter().any(|x| strip(slice(clean, x[x.len() - 1].0, x[x.len() - 1].1)) != tx("break;").as_slice()) {
                continue;
            }
            let (suffix, earlier) = (&b[1..], &a[a.len() - 4..]);
            if !earlier.iter().zip(suffix.iter()).all(|(x, y)| squeeze(slice(clean, x.0, x.1)) == squeeze(slice(clean, y.0, y.1))) {
                continue;
            }
            let prefix = slice(clean, b[0].0, b[0].1);
            let shared = slice(clean, suffix[2].0, suffix[2].1);
            let prefix_call = re(&format!(r"(?:({IDENT})\([^;{{}}]+\);)\Z")).match_at(prefix, 0);
            let shared_call = re(&format!(r"if\s*\(\s*({IDENT})\(")).match_at(shared, 0);
            let mut offsets: Vec<i128> = vec![];
            for x in &suffix[..2] {
                if let Some(m) = slot.search(slice(clean, x.0, x.1), 0) {
                    let v = integer(group(slice(clean, x.0, x.1), &m, 1)).ok_or(())?;
                    if !offsets.contains(&v) {
                        offsets.push(v);
                    }
                }
            }
            let (Some(prefix_call), Some(shared_call)) = (prefix_call, shared_call) else { continue };
            if offsets.len() != 2 || !tail_witness(target, prior, &st(group(prefix, &prefix_call, 1)), &st(group(shared, &shared_call, 1)), &offsets)? {
                continue;
            }
            let chunks: Text = [slice(&part.source, span(first, 0).1, span(second, 0).0), slice(&part.source, span(second, 0).1, b[4].1)].concat();
            if re(r#"/[*/]|["'#]|\bgoto\b"#).search(&chunks, 0).is_some() || re_m(r"^[ \t]*\w+\s*:").search(&chunks, 0).is_some() {
                continue;
            }
            let line = part.source[..suffix[0].0.min(part.source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let pad = slice(&part.source, line, suffix[0].0);
            if pad.is_empty() || !pad.iter().all(|&c| py_isspace(c)) {
                continue;
            }
            rewrites.push(vec![
                (earlier[0].0, earlier[earlier.len() - 1].1, tx(&format!("goto {JOIN};"))),
                (suffix[0].0, suffix[0].0, tx(&format!("{JOIN}:\n{}", st(pad)))),
            ]);
        }
    }
    Ok(rewrites)
}

fn run(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some((part, context)) = visible(source, name, header) else { return Ok(vec![]) };
    if re(&format!(r"\b{JOIN}\b|\b(?:asm|__asm__|setjmp|longjmp)\b")).search(&part.clean, 0).is_some() {
        return Ok(vec![]);
    }
    let target: Vec<(bool, String)> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| (r.0 != [' '], st(&r.1))).collect();
    let prior: Vec<(bool, String)> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| (r.0 != [' '], st(&r.2))).collect();
    let locals: Vec<(Text, Text)> = locals_for(&part).iter().map(|d| (d.name(&part).to_vec(), d.type_(&part).to_vec())).collect();
    let tails = shared_tail(&part, &target, &prior)?;
    let loads = deferred_index(&part, &target, &prior, &locals)?;
    let seeds = saved_result_sites(&part, &target)?;
    if tails.len() != 1 || loads.len() != 1 || seeds.len() != 3 {
        return Ok(vec![]);
    }
    let mut edits = tails[0].clone();
    edits.extend(loads);
    edits.extend(seeds);
    let macros: HashSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let ident = re(IDENT);
    let mut touched: HashSet<Text> = HashSet::new();
    for (s, e, replacement) in &edits {
        let mut text: Text = slice(source, *s, *e).to_vec();
        text.extend_from_slice(replacement);
        for w in ident.find_all(&text) {
            touched.insert(text[w[0].unwrap()..w[1].unwrap()].to_vec());
        }
    }
    if macros.iter().any(|w| touched.contains(w)) || re(r"\btypedef\b[^;\n]*\bvolatile\b[^;\n]*\b(?:s32|f32)\s*;").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    Ok(vec![(FAMILY.to_string(), edit(source, &edits))])
}

/// `variants(source, name, rows, *, header='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name, rows, header).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "balanced_switch_tail.variants" => {
            if a.len() != 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let mut rows: Vec<Row> = vec![];
            for r in items(a[2]) {
                let p = items(r);
                if p.len() != 3 {
                    return Some("ni".into());
                }
                rows.push((text(p[0]), text(p[1]), text(p[2])));
            }
            Some(variants(&text(a[0]), &text(a[1]), &rows, &text(a[3])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))))
        }
        _ => None,
    }
}
