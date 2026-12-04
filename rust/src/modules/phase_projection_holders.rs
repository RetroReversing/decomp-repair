//! phase_projection_holders.py: reuse dead float holders when an earlier projection keeps zero live.
//! Complete for every argument except where `Flow` nests beyond the Rust port's depth limit, a literal exceeds 128 bits in
//! `integer`, or Python would index a flow without an entry: those answer `ni`.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, integer, Decl, View, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use super::cs;
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Rows = [(Text, Text, Text)];

const FAMILY: &str = "phase_projection_holders";
const DEFERRED: &str = "phase_projection_holders_deferred_init";
const FREG: &str = r"\$f\d+";
const WORD: &str = r"\$[a-z][a-z0-9]*";

fn st(t: &[char]) -> String { t.iter().collect() }
fn fm(p: &str) -> Regex { re(&format!(r"(?:{p})\Z")) }
fn txt(t: &[char], c: &Caps, k: usize) -> Text { group(t, c, k).to_vec() }
fn count(pattern: &str, t: &[char]) -> usize { re(pattern).find_all(t).len() }
fn macros_of(context: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect()
}
fn utf8_len(t: &[char]) -> usize { t.iter().map(|c| c.len_utf8()).sum() }
fn control() -> Regex { re_m(&format!(r"^[ \t]*(?!(?:case|default)\b){IDENT}\s*:(?!:)|\bgoto\b")) }
fn find_nl(t: &[char], from: usize) -> usize { t.iter().skip(from).position(|c| *c == '\n').map_or(0, |p| from + p + 1) }

type Witness = (Text, Text, Text, Text, i128);

/// `_witnesses(rows)`: (callee, callee, callee, last callee before the first zero, load offset); `None` where `integer` raises.
fn witnesses(rows: &Rows) -> Option<BTreeSet<Witness>> {
    let linked: Vec<(&Text, &Text)> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| (&r.1, &r.2)).collect();
    let lw = fm(&format!(r"lwc1 ({FREG}), ({NUMBER})(\({WORD}\))"));
    let jal = fm(&format!(r"jal ({IDENT})"));
    let movs = fm(&format!(r"mov\.s ({FREG}), \$f0"));
    let mtc = fm(&format!(r"mtc1 {WORD}, \$f16"));
    let zero_re = fm(&format!(r"mtc1 \$zero, ({FREG})"));
    let mut out = BTreeSet::new();
    for pos in 0..linked.len() {
        let (expected, actual) = linked[pos];
        let (Some(load), Some(other)) = (lw.match_at(expected, 0), lw.match_at(actual, 0)) else { continue };
        let (l1, o1) = (txt(expected, &load, 1), txt(actual, &other, 1));
        if l1 == o1 || txt(expected, &load, 2) != txt(actual, &other, 2) || txt(expected, &load, 3) != txt(actual, &other, 3) { continue }
        let region = &linked[(pos + 1).min(linked.len())..(pos + 67).min(linked.len())];
        let calls: Vec<(usize, Text)> = region.iter().enumerate().filter(|(_, (a, b))| a == b)
            .filter_map(|(i, (a, _))| jal.match_at(a, 0).map(|m| (i + pos + 1, txt(a, &m, 1)))).collect();
        if calls.len() < 4 { continue }
        let want_a = cs(&format!("mul.s $f0, {}, $f0", st(&l1)));
        let want_b = cs(&format!("mul.s $f0, {}, $f0", st(&o1)));
        let projections = region[..region.len().min(45)].iter().filter(|(a, b)| **a == want_a && **b == want_b).count();
        let want_move = cs(&format!("mov.s {}, $f0", st(&o1)));
        let capture = region[..region.len().min(55)].iter().find_map(|(a, b)| if a != b && **b == want_move { movs.match_at(a, 0).map(|m| txt(a, &m, 1)) } else { None });
        let Some(capture) = capture else { continue };
        if projections != 2 { continue }
        let want_zero = cs(&format!("mtc1 $zero, {}", st(&capture)));
        if !region[..region.len().min(45)].iter().any(|(a, b)| mtc.match_at(a, 0).is_some() && **b == want_zero) { continue }
        let gain_re = fm(&format!(r"mul\.s {FREG}, {FREG}, {}", st(&super::escape(&capture))));
        let gain = linked[pos.saturating_sub(100)..pos].iter().any(|(a, b)| a == b && gain_re.match_at(a, 0).is_some());
        if !gain { continue }
        let store_re = fm(&format!(r"swc1 {}, (.+\(\$sp\))", st(&super::escape(&capture))));
        let mut zeros: Vec<(usize, Text, Text)> = vec![];
        for i in pos + 45..(pos + 130).min(linked.len()) {
            let (a, b) = linked[i];
            let (Some(zero), Some(store)) = (zero_re.match_at(a, 0), store_re.match_at(b, 0)) else { continue };
            if i + 1 < linked.len() {
                let (z, s) = (txt(a, &zero, 1), txt(b, &store, 1));
                if *linked[i + 1].0 == cs("nop") && *linked[i + 1].1 == cs(&format!("lwc1 {}, {}", st(&z), st(&s))) { zeros.push((i, z, s)); }
            }
        }
        if zeros.len() == 2 && zeros[0].1 != cs("$f0") && zeros[1].1 == cs("$f0") && zeros[0].2 == zeros[1].2 && zeros[1].0 - zeros[0].0 < 65 {
            let before: Vec<&Text> = calls.iter().filter(|(i, _)| *i < zeros[0].0).map(|(_, c)| c).collect();
            if before.len() >= 4 {
                out.insert((before[0].clone(), before[1].clone(), before[2].clone(), before[before.len() - 1].clone(), integer(&txt(expected, &load, 2))?));
            }
        }
    }
    Some(out)
}

/// `_staged_zero(part, slot, start, value, probe)`: the fallback and test matches.
fn staged_zero(part: &View, slot: &Caps, start: usize, value: &[char], probe: &[char]) -> Option<(Caps, Caps)> {
    let clean = &part.clean;
    let field = format!(r"{}\s*\.\s*{}", st(&txt(clean, slot, 2)), st(&txt(clean, slot, 1)));
    let assignment = format!(r"{field}\s*=\s*0\.0[fF]\s*;");
    let test = re_m(&format!(r"^[ \t]*{assignment}[ \t]*\n[ \t]*if\s*\(\s*!\(\s*{}\s*>\s*({field})\s*\)\s*\)", st(value)));
    let fallback = re_m(&format!(r"^[ \t]*{assignment}[ \t]*\n[ \t]*({IDENT})\s*=\s*({field})\s*;"));
    let head = finditer(&fallback, clean, start, part.end.min(start + 1400));
    let tail = finditer(&test, clean, start, part.end.min(start + 3800));
    if head.len() != 1 || tail.len() != 1 || head[0][1].unwrap() >= tail[0][0].unwrap() { return None }
    let before = slice(clean, start, head[0][0].unwrap());
    re(&format!(r"\bif\s*\(\s*{}\(", st(probe))).search(before, 0)?;
    Some((head[0].clone(), tail[0].clone()))
}

fn float_decl() -> Regex { re_m(&format!(r"^[ \t]*(?:f32|float)\s+({IDENT})\s*;")) }

/// `_holds_reusable(...)`; `Err(())` where Python raises (or the flow is too deep).
fn holds_reusable(part: &View, sample: &Caps, pair: &Caps, init: &Caps, held: &[char], gain: &[char], old_read: (usize, usize)) -> Result<bool, ()> {
    let clean = &part.clean;
    let mut filler = vec!['0'];
    filler.resize(old_read.1 - old_read.0, ' ');
    let revised = edit(clean, &[(old_read.0, old_read.1, filler)]);
    let mut proof = part.clone();
    proof.clean = revised.clone();
    let (x, value) = (txt(clean, pair, 1), txt(clean, pair, 8));
    let names: BTreeSet<Text> = [held.to_vec(), gain.to_vec(), x, value.clone()].into_iter().collect();
    let declarations: Vec<Caps> = finditer(&float_decl(), &revised, part.opening + 1, part.end).into_iter().filter(|m| names.contains(group(&revised, m, 1))).collect();
    let found: BTreeSet<Text> = declarations.iter().map(|m| txt(&revised, m, 1)).collect();
    if found != names || declarations.len() != names.len() { return Ok(false) }
    let decls: Vec<Decl> = declarations.iter().map(|m| Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (m[0].unwrap(), m[0].unwrap()), name_span: span(m, 1) }).collect();
    let flow = match Flow::build(proof, &decls) { Ok(Some(f)) => f, Ok(None) => return Ok(false), Err(_) => return Err(()) };
    let index_at = |pos: usize| flow.nodes.iter().position(|n| n.start <= pos && pos < n.end);
    let (Some(capture), Some(first), Some(projection)) = (index_at(pair[2 * 8].unwrap()), index_at(init[1].unwrap() - 1), index_at(pair[2].unwrap())) else { return Ok(false) };
    let capture = &flow.nodes[capture];
    if !flow.dead(held, sample[2].unwrap()) || capture.live.contains(gain) || capture.successors.iter().any(|i| flow.nodes[*i].live.contains(&value)) { return Ok(false) }
    let (target, blocker) = (projection, first);
    let mut pending = vec![flow.entry.ok_or(())?];
    let mut seen: BTreeSet<usize> = [blocker].into_iter().collect();
    while let Some(index) = pending.pop() {
        if seen.contains(&index) { continue }
        if index == target { return Ok(false) }
        seen.insert(index);
        pending.extend(flow.nodes[index].successors.iter().filter(|s| !seen.contains(s)).copied());
    }
    Ok(true)
}

/// `_first_initializer(part, pair, locals_by_name)`.
fn first_initializer(part: &View, pair: &Caps, locals: &[(Text, (Text, usize))]) -> Option<Caps> {
    let clean = &part.clean;
    let x = txt(clean, pair, 1);
    let matches = re_m(&format!(r"^[ \t]*{}\s*=\s*0\.0[fF]\s*;", st(&x))).find_all(slice(clean, 0, pair[0].unwrap()));
    if matches.len() != 1 { return None }
    let start = &matches[0];
    let prefix = block_path(part, start[0].unwrap());
    if !in_scope(part, local(locals, &x)?.1, start[0].unwrap()) { return None }
    let here = block_path(part, pair[0].unwrap());
    if here.len() < prefix.len() || here[..prefix.len()] != prefix[..] { return None }
    let segment = slice(clean, start[1].unwrap(), pair[0].unwrap());
    if re(&format!(r"\b{}\b", st(&x))).search(segment, 0).is_some() || control().search(segment, 0).is_some() || count(r"\bswitch\s*\(", segment) != 1 { return None }
    Some(start.clone())
}

/// `_deferred_initializer(part, init)`.
fn deferred_initializer(part: &View, init: &Caps) -> Option<usize> {
    let clean = &part.clean;
    let stop = find_nl(clean, init[1].unwrap());
    if stop == 0 { return None }
    let guard = re(&format!(r"[ \t]*if\s*\(\s*{IDENT}\s*!=\s*0\s*\)\s*\{{")).match_at(slice(clean, stop, clean.len()), 0)?;
    let end = close(clean, stop + guard[1].unwrap() - 1, '{', '}')?;
    if end == 0 || control().search(slice(clean, stop, end), 0).is_some() || re(r"\s*else\b").match_at(slice(clean, end, clean.len()), 0).is_some() { return None }
    if clean.get(end) == Some(&'\n') { Some(end + 1) } else { None }
}

/// `variants(source, name, rows, *, header='', max_bytes=65536)`; `None` where the Python raises.
pub fn variants(source: &[char], name: &[char], rows: &Rows, header: &[char], max_bytes: i128) -> Option<Vec<(String, Text)>> {
    let w = witnesses(rows)?;
    if w.is_empty() { return Some(vec![]) }
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    if re_m(r"^\s*#\s*pragma\s+STDC\s+FENV_ACCESS\s+ON").search(&context, 0).is_some()
        || re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(&context).iter().any(|m| {
            let words: Vec<String> = group(&context, m, 1).split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()).map(st).collect();
            words.join(" ") != "float"
        }) { return Some(vec![]) }
    let slot_re = re_m(r"^[ \t]*volatile\s+float\s+([A-Za-z_]\w*)\s*;\s*\}\s*([A-Za-z_]\w*)\s*;");
    let slots = finditer(&slot_re, clean, part.opening + 1, part.end);
    if slots.len() != 1 || count(&format!(r"\b{}\b", st(&txt(clean, &slots[0], 1))), part.body()) != 5 { return Some(vec![]) }
    let slot = &slots[0];
    let (slot_name, frame) = (txt(clean, slot, 1), txt(clean, slot, 2));
    if re(&format!(r"\b{}\b(?!\s*\.)", st(&frame))).search(slice(clean, 0, part.end), slot[1].unwrap()).is_some() { return Some(vec![]) }
    let macros = macros_of(&context);
    let locals = typed_locals(&part, "(?:f32|float)");
    let sample_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\*\(\(f32\s*\*\)\s*\(\(\(char\s*\*\)\s*{IDENT}\)\s*\+\s*({NUMBER})\)\s*\)\s*;"));
    let pair_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*(=\s*0\.0[fF]\s*\+)\s*\(\s*({IDENT})\s*\*\s*({IDENT})\(([^;{{}}\n]+)\)\s*\)\s*;\s*({IDENT})\s*\+=\s*\(\s*(?:\3)\s*\*\s*({IDENT})\((?:\5)\)\s*\)\s*;\s*\*[^;{{}}\n]+\s*=\s*(?:\3)\s*;\s*({IDENT})\s*=\s*({IDENT})\(\s*(?:\3)\s*\)\s*;"
    ));
    let prev_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\([^;{{}}\n]+\)\s*;\s*({IDENT})\s*=\s*({IDENT})\(\s*(?:\1)\s*\)\s*;"));
    let gain_re = re_m(&format!(r"^[ \t]*{IDENT}\s*=\s*\(\(\s*({IDENT})\s*-\s*({IDENT})\s*\)\s*\*\s*({IDENT})\s*\)\s*\+\s*(?:\2)\s*;"));
    let mut proposals: Vec<(Vec<(usize, usize, Text)>, Caps)> = vec![];
    for pair in finditer(&pair_re, clean, part.opening + 1, part.end) {
        let g = |k: usize| txt(clean, &pair, k);
        let (pair_start, pair_end) = (pair[0].unwrap(), pair[1].unwrap());
        let (axis, x, z, value, abs_) = (g(3), g(1), g(6), g(8), g(9));
        let pair_path = block_path(&part, pair_start);
        let samples: Vec<Caps> = finditer(&sample_re, clean, std::cmp::max(part.opening + 1, pair_start.saturating_sub(900)), pair_start)
            .into_iter().filter(|m| txt(clean, m, 1) == axis && block_path(&part, m[0].unwrap()) == pair_path).collect();
        if samples.len() != 1 { continue }
        let sample = &samples[0];
        let callees = (g(4), g(7), abs_.clone());
        let matching: Vec<&Witness> = w.iter().filter(|t| (&t.0, &t.1, &t.2) == (&callees.0, &callees.1, &callees.2)).collect();
        let probes: BTreeSet<&Text> = if matching.is_empty() { BTreeSet::new() } else {
            let offset = integer(group(clean, sample, 2))?;
            matching.iter().filter(|t| t.4 == offset).map(|t| &t.3).collect()
        };
        if probes.len() != 1 { continue }
        let probe = (*probes.iter().next().unwrap()).clone();
        let sample_start = sample[0].unwrap();
        let prior: Vec<Caps> = finditer(&prev_re, clean, std::cmp::max(part.opening + 1, sample_start.saturating_sub(4200)), sample_start)
            .into_iter().filter(|m| txt(clean, m, 4) == abs_ && block_path(&part, m[0].unwrap()) == pair_path).collect();
        if prior.len() != 1 { continue }
        let (held, magnitude) = (txt(clean, &prior[0], 1), txt(clean, &prior[0], 3));
        let gains: Vec<Caps> = finditer(&gain_re, clean, prior[0][1].unwrap(), sample_start).into_iter().filter(|m| txt(clean, m, 1) == held).collect();
        let Some((fallback, test)) = staged_zero(&part, slot, pair_end, &magnitude, &probe) else { continue };
        if gains.len() != 1 { continue }
        let gain = &gains[0];
        let gain_name = txt(clean, gain, 3);
        let output = txt(clean, &fallback, 1);
        let scope = (sample_start, pair_end);
        let names: BTreeSet<Text> = [axis.clone(), x.clone(), z, value.clone(), gain_name.clone(), held.clone(), magnitude.clone(), output.clone()].into_iter().collect();
        let mut forbidden = names.clone();
        forbidden.extend([slot_name.clone(), frame.clone(), cs("f32"), abs_.clone(), g(4), g(7)]);
        let sorted: Vec<String> = names.iter().map(|n| st(n)).collect();
        if names.len() != 8 || macros.intersection(&forbidden).next().is_some()
            || names.iter().any(|v| match local(&locals, v) { None => true, Some(l) => !in_scope(&part, l.1, sample_start) || escaped(part.body(), v) })
            || re(&format!(r"\b(?:volatile|const)\s+(?:f32|float)\s+[^;]*\b(?:{})\b", sorted.join("|"))).search(part.body(), 0).is_some()
            || count(&format!(r"\b{}\b", st(&axis)), part.body()) != 8
            || control().search(slice(clean, gain[1].unwrap(), test[1].unwrap()), 0).is_some() { continue }
        let use_re = re(&format!(r"\b{}\s*=\s*({})\s*\*\s*\d+\.\d+[fF]\s*;", st(&output), st(&value)));
        let region_start = fallback[1].unwrap();
        let Some(usage) = use_re.search(slice(clean, region_start, test[0].unwrap()), 0) else { continue };
        if re(&format!(r"\b{}\b", st(&gain_name))).search(slice(clean, gain[1].unwrap(), test[1].unwrap()), 0).is_some() { continue }
        let Some(init) = first_initializer(&part, &pair, &locals) else { continue };
        let magnitude_span = (region_start + usage[2].unwrap(), region_start + usage[3].unwrap());
        if !holds_reusable(&part, sample, &pair, &init, &held, &gain_name, magnitude_span).ok()? { continue }
        let axis_re = re(&format!(r"\b{}\b", st(&axis)));
        let in_scope_text = slice(clean, scope.0, scope.1);
        if axis_re.find_all(in_scope_text).len() != 7 { continue }
        let mut changes: Vec<(usize, usize, Text)> = axis_re.find_all(in_scope_text).iter().map(|m| (scope.0 + m[0].unwrap(), scope.0 + m[1].unwrap(), held.clone())).collect();
        let (ss, se) = span(&pair, 2);
        let (vs, ve) = span(&pair, 8);
        changes.push((ss, se, cs("+=")));
        changes.push((vs, ve, gain_name.clone()));
        changes.push((magnitude_span.0, magnitude_span.1, gain_name.clone()));
        for (stage, argument) in [(&fallback, 2usize), (&test, 1usize)] {
            let line = find_nl(clean, stage[0].unwrap());
            changes.push((stage[0].unwrap(), line, vec![]));
            let (a, b) = span(stage, argument);
            changes.push((a, b, cs("0.0f")));
        }
        proposals.push((changes, init));
    }
    if proposals.len() != 1 { return Some(vec![]) }
    let (changes, init) = proposals.remove(0);
    let mut candidates = vec![(FAMILY.to_string(), edit(source, &changes))];
    if let Some(defer) = deferred_initializer(&part, &init) {
        let end = find_nl(clean, init[1].unwrap());
        let mut all = changes.clone();
        all.push((init[0].unwrap(), end, vec![]));
        all.push((defer, defer, slice(source, init[0].unwrap(), end).to_vec()));
        candidates.push((DEFERRED.to_string(), edit(source, &all)));
    }
    Some(candidates.into_iter().filter(|(_, c)| (utf8_len(c) as i128) <= max_bytes).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let rows = |x: &str| -> Vec<(Text, Text, Text)> { items(x).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect() };
    match name {
        "phase_projection_holders.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3]), a[4].parse().unwrap()) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
