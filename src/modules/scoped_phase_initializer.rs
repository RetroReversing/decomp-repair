//! scoped_phase_initializer.py: give a phase-local float initializer its own scope before a setup call, and the
//! shared-setup-zero variant. Complete for every argument; where Python's `integer` raises (a literal beyond 128 bits)
//! the answer is `ni`.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, integer, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, visible};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use super::cs;
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Rows = [(Text, Text, Text)];

const FAMILY: &str = "scoped_float_phase_initializer";
const SHARED_ZERO: &str = "shared_setup_reset";

fn st(t: &[char]) -> String { t.iter().collect() }
fn fm(p: &str) -> Regex { re(&format!(r"(?:{p})\Z")) }
fn txt(t: &[char], c: &Caps, k: usize) -> Text { group(t, c, k).to_vec() }
fn count(pattern: &str, t: &[char]) -> usize { re(pattern).find_all(t).len() }
fn idents(t: &[char]) -> BTreeSet<Text> { re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect() }
fn macros_of(context: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect()
}
fn utf8_len(t: &[char]) -> usize { t.iter().map(|c| c.len_utf8()).sum() }
fn label_re() -> Regex { re_m(&format!(r"^([ \t]*)(?!default\b)({IDENT})\s*:(?!:)")) }
fn goto_re() -> Regex { re(&format!(r"\bgoto\s+({IDENT})\s*;")) }
fn partition_bytes(t: &[char]) -> &[char] {
    let needle = cs(" [bytes ");
    match t.windows(needle.len()).position(|w| w == needle.as_slice()) { Some(p) => &t[..p], None => t }
}
fn is_ws(c: char) -> bool { crate::scan::py_isspace(c) }

/// `_witnesses(rows)`: (callee, flag symbol, byte offset); `None` where `integer` raises.
fn witnesses(rows: &Rows) -> Option<BTreeSet<(Text, Text, i128)>> {
    let (flag_re, call_re) = (fm(&format!(r"lbu \$v0, %lo\(({IDENT})\)\(\$v0\)")), fm(&format!(r"jal ({IDENT})")));
    let byte_re = fm(&format!(r"lbu \$v0, ({NUMBER})\((\$\w+)\)"));
    let move_re = fm(r"move \$s[0-7], \$zero");
    let linked: Vec<(&Text, &Text, usize)> = rows.iter().enumerate().filter(|(_, r)| !r.1.is_empty()).map(|(i, r)| (&r.1, &r.2, i)).collect();
    let mut out = BTreeSet::new();
    if linked.len() < 4 { return Some(out) }
    for index in 0..linked.len() - 3 {
        let (target, candidate, _) = linked[index];
        let Some(load) = byte_re.match_at(target, 0) else { continue };
        if target != candidate { continue }
        let (expected, actual, branch_index) = linked[index + 1];
        let addiu = cs("addiu $v0, $v0, -1");
        let mut store = cs("sb $v0, ");
        store.extend(group(target, &load, 1));
        store.push('(');
        store.extend(group(target, &load, 2));
        store.push(')');
        if expected == actual || !expected.starts_with(&cs("beqz $v0, ")) || partition_bytes(expected) != partition_bytes(actual)
            || *linked[index + 2].0 != addiu || *linked[index + 2].1 != addiu
            || *linked[index + 3].0 != store || *linked[index + 3].1 != store { continue }
        let stop = linked[index + 2].2;
        let extra: Vec<&Text> = rows[(branch_index + 1).min(rows.len())..stop.min(rows.len())].iter().map(|r| &r.2).filter(|l| !l.is_empty()).collect();
        if extra.len() != 1 || move_re.match_at(extra[0], 0).is_none() { continue }
        let lo = std::cmp::max(5, index as isize - 22) as usize;
        let hi = index as isize - 6;
        let mut i = lo;
        while (i as isize) < hi {
            let (a, b, _) = linked[i];
            if let Some(flag) = flag_re.match_at(a, 0) {
                if a == b {
                    let calls: Vec<Text> = linked[i - 5..i].iter().filter(|(op, actual_op, _)| op == actual_op).filter_map(|(op, _, _)| call_re.match_at(op, 0).map(|m| txt(op, &m, 1))).collect();
                    let conditional = linked[i + 1..(i + 4).min(linked.len())].iter().filter(|(op, _, _)| op.starts_with(&cs("beqz $v0, "))).count();
                    if calls.len() == 1 && conditional == 1 {
                        out.insert((calls[0].clone(), txt(a, &flag, 1), integer(&txt(target, &load, 1))?));
                    }
                }
            }
            i += 1;
        }
    }
    Some(out)
}

/// `_scope_end(part, start, after)`: the label match closing the scope, as its captures.
fn scope_end(part: &View, start: usize, after: usize) -> Option<Caps> {
    let clean = &part.clean;
    let path = block_path(part, start);
    let goto = goto_re();
    let external: BTreeSet<Text> = finditer(&goto, clean, part.opening + 1, start).iter().map(|m| txt(clean, m, 1)).collect();
    let label = label_re();
    for end in finditer(&label, clean, after, part.end) {
        let stop = end[0].unwrap();
        if !external.contains(&txt(clean, &end, 2)) || block_path(part, stop) != path { continue }
        let body = slice(clean, start, stop);
        let labels: BTreeSet<Text> = label.find_all(body).iter().map(|m| txt(body, m, 2)).collect();
        let later: BTreeSet<Text> = finditer(&goto, clean, stop, part.end).iter().map(|m| txt(clean, m, 1)).collect();
        if external.intersection(&labels).next().is_some() || labels.intersection(&later).next().is_some()
            || re(&format!(r"\bgoto\s+{IDENT}\s*;\s*$")).search(body, 0).is_none() { return None }
        let switches: BTreeSet<usize> = re(r"\bswitch\s*\([^;{}]+\)\s*\{").find_all(body).iter().map(|h| start + h[1].unwrap() - 1).collect();
        for case in re(r"\b(?:default|case\s+[^:;{}]+)\s*:").find_all(body) {
            if !block_path(part, start + case[0].unwrap()).iter().any(|p| switches.contains(p)) { return None }
        }
        return Some(end);
    }
    None
}

/// `variants(source, name, rows, *, header='', max_bytes=65536)`; `None` where the Python raises.
pub fn variants(source: &[char], name: &[char], rows: &Rows, header: &[char], max_bytes: i128) -> Option<Vec<(String, Text)>> {
    let w = witnesses(rows)?;
    if w.is_empty() { return Some(vec![]) }
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let macros = macros_of(&context);
    let clean = &part.clean;
    if macros.contains(&cs("f32")) || macros.contains(&cs("u8")) || re_m(r"^\s*#\s*pragma\s+STDC\s+FENV_ACCESS\s+ON").search(&context, 0).is_some()
        || re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(&context).iter().any(|m| {
            let words: Vec<String> = group(&context, m, 1).split(|c| is_ws(*c)).filter(|x| !x.is_empty()).map(st).collect();
            words.join(" ") != "float"
        }) { return Some(vec![]) }
    let head_re = re_m(&format!(
        r"^[ \t]*{IDENT}\s*\.\s*{IDENT}\s*=\s*0\.0[fF]\s*;[ \t]*\n[ \t]*{IDENT}\s*=\s*0\.0[fF]\s*;[ \t]*\n(([ \t]*){IDENT}\s*=\s*{IDENT}\s*\.\s*{IDENT}\s*;[ \t]*\n)[ \t]*({IDENT})\([^;{{}}\n]+\)\s*;[ \t]*\n[ \t]*{IDENT}\s*=\s*0\.0[fF]\s*;[ \t]*\n[ \t]*if\s*\(\s*({IDENT})\s*!=\s*0\s*\)\s*\{{"
    ));
    let after_re = re(&format!(
        r"([ \t]*\n[ \t]*({IDENT})\s*=\s*(0\.0[fF])\s*;[ \t]*\n)[ \t]*{IDENT}\s*=\s*\*\(\(u8\s*\*\)\s*\(\(\(char\s*\*\)\s*{IDENT}\)\s*\+\s*({NUMBER})\)\s*\)\s*;"
    ));
    let mut trials: Vec<(String, Text)> = vec![];
    for head in finditer(&head_re, clean, part.opening + 1, part.end) {
        let Some(guard_end) = close(clean, head[1].unwrap() - 1, '{', '}') else { continue };
        let Some(phase) = after_re.match_at(clean, guard_end) else { continue };
        let key = (txt(clean, &head, 3), txt(clean, &head, 4), integer(group(clean, &phase, 4))?);
        if !w.contains(&key) { continue }
        let local = txt(clean, &phase, 2);
        let insert = head[2].unwrap();
        let Some(stop) = scope_end(&part, insert, phase[1].unwrap()) else { continue };
        if escaped(part.body(), &local) { continue }
        let seen = idents(slice(clean, head[0].unwrap(), phase[1].unwrap()));
        if seen.intersection(&macros).next().is_some() { continue }
        let n = st(&local);
        let words = re(&format!(r"\b{n}\b"));
        let before = slice(clean, part.opening + 1, insert);
        let decl_re = re_m(&format!(r"^[ \t]*(f32|float)\s+{n}\s*;[ \t]*\n"));
        let declarations = decl_re.find_all(before);
        let (stop_start, phase_end) = (stop[0].unwrap(), phase[1].unwrap());
        if declarations.len() != 1 || finditer(&words, clean, part.opening + 1, insert).len() != 1
            || words.search(slice(clean, 0, part.end), stop_start).is_some() || words.search(slice(clean, 0, phase[0].unwrap()), insert).is_some() { continue }
        if words.search(slice(clean, 0, stop_start), phase_end).is_none() { continue }
        let declaration = &declarations[0];
        let pad = txt(clean, &head, 2);
        let original = (part.opening + 1 + declaration[0].unwrap(), part.opening + 1 + declaration[1].unwrap());
        let init = span(&phase, 1);
        let first_line = group(clean, &phase, 1).iter().position(|c| *c == '\n').map_or(init.1 - init.0, |p| p);
        let init_start = init.0 + first_line + 1;
        let mut open = pad.clone();
        open.extend(cs("{\n"));
        open.extend(&pad);
        open.extend(group(before, declaration, 1));
        open.extend(cs(&format!(" {n} = ")));
        open.extend(group(clean, &phase, 3));
        open.extend(cs(";\n"));
        let mut shut = txt(clean, &stop, 1);
        shut.extend(cs("}\n"));
        let trial = edit(source, &[(original.0, original.1, vec![]), (init_start, init.1, vec![]), (insert, insert, open), (stop_start, stop_start, shut)]);
        if (utf8_len(&trial) as i128) <= max_bytes { trials.push((FAMILY.to_string(), trial)); }
    }
    Some(if trials.len() == 1 { trials } else { vec![] })
}

/// `_shared_zero_witnesses(rows)`: (symbol, callee).
fn shared_witnesses(rows: &Rows) -> BTreeSet<(Text, Text)> {
    let store_re = fm(&format!(r"sw (\$s[0-7]|\$fp), %lo\(({IDENT})\)\((\$\w+)\)"));
    let (call_re, move_re) = (fm(&format!(r"jal ({IDENT})")), fm(r"move (\$s[0-7]|\$fp), (\$s[0-7]|\$fp)"));
    let rival_re = fm(r"move (\$s[0-7]|\$fp), \$zero");
    let mut out = BTreeSet::new();
    for (i, (kind, target, candidate)) in rows.iter().enumerate() {
        if kind.as_slice() == [' '] { continue }
        let Some(store) = store_re.match_at(target, 0) else { continue };
        let want = cs(&format!("sw $zero, %lo({})({})", st(group(target, &store, 2)), st(group(target, &store, 3))));
        if *candidate != want || i + 2 >= rows.len() { continue }
        let (setup, observed) = (&rows[i + 1].1, &rows[i + 1].2);
        let (copy, rival) = (&rows[i + 2].1, &rows[i + 2].2);
        let Some(mv) = move_re.match_at(copy, 0) else { continue };
        let Some(call) = call_re.match_at(setup, 0) else { continue };
        let zeroed = cs(&format!("move {}, $zero", st(group(target, &store, 1))));
        if setup == observed && group(copy, &mv, 2) == group(target, &store, 1) && rival_re.match_at(rival, 0).is_some()
            && rows[i.saturating_sub(6)..i].iter().any(|r| r.1 == zeroed) {
            out.insert((txt(target, &store, 2), txt(setup, &call, 1)));
        }
    }
    out
}

/// `shared_zero_variants(source, name, rows, header='')`.
pub fn shared_zero_variants(source: &[char], name: &[char], rows: &Rows, header: &[char]) -> Vec<(String, Text)> {
    let w = shared_witnesses(rows);
    if w.is_empty() { return vec![] }
    let Some((part, context)) = visible(source, name, header) else { return vec![] };
    let macros = macros_of(&context);
    let clean = &part.clean;
    let sig_start = clean[..part.opening].iter().rposition(|c| *c == '}').map_or(0, |p| p + 1);
    let signature = &clean[sig_start..part.opening];
    let shared = re_m(&format!(
        r"^[ \t]*({IDENT})\s*\.\s*({IDENT})\s*=\s*\((u32|unsigned\s+int)\)\s*({IDENT})\s*&\s*~\((?:\3)\)\s*(?:\4)\s*;[ \t]*\n[ \t]*{IDENT}\s*\.\s*{IDENT}\s*=\s*((?:\1)\s*\.\s*({IDENT}))\s*;[ \t]*\n[ \t]*({IDENT})\s*=\s*(0\.0[fF])\s*;[ \t]*\n[ \t]*\{{[ \t]*\n[ \t]*(f32|float)\s+{IDENT}\s*=\s*0\.0[fF]\s*;[ \t]*\n([ \t]*({IDENT})\s*=\s*(?:\1)\s*\.\s*(?:\6)\s*;[ \t]*\n)([ \t]*({IDENT})\s*\(\s*(?:\4)\s*\)\s*;[ \t]*\n)[ \t]*{IDENT}\s*=\s*0\.0[fF]\s*;[ \t]*\n[ \t]*if\s*\("
    ));
    for hit in finditer(&shared, clean, part.opening + 1, part.end) {
        let g = |k: usize| txt(clean, &hit, k);
        let (owner, carry, external, kind, word, ty, number, param, setup) = (g(1), g(11), g(7), g(9), g(2), g(3), g(6), g(4), g(13));
        if !w.contains(&(external.clone(), setup)) { continue }
        let seen = idents(group(clean, &hit, 0));
        if seen.intersection(&macros).next().is_some() || escaped(part.body(), &owner) || escaped(part.body(), &carry) || escaped(part.body(), &param) { continue }
        let (o, c, e, k, p) = (st(&owner), st(&carry), st(&external), st(&kind), st(&param));
        if re(&format!(r"[(,]\s*void\s*\*\s*{p}\s*[,)]")).search(signature, 0).is_none()
            || re(&format!(r"\b{IDENT}\s+\**\s*{p}\s*[,;=\[]")).search(part.body(), 0).is_some() { continue }
        let shape = format!(r"^[ \t]*union\s*\{{\s*{}\s+{}\s*;\s*{k}\s+{}\s*;\s*\}}\s*{o}\s*;", st(&ty), st(&word), st(&number));
        let mut declarations: Vec<Caps> = vec![];
        for declaration in [shape, format!(r"^[ \t]*{k}\s+{c}\s*;")] {
            let matches = finditer(&re_m(&declaration), clean, part.opening + 1, hit[0].unwrap());
            if matches.len() == 1 && matches!(rstrip(slice(clean, part.opening, matches[0][0].unwrap())).last(), Some('{' | '}' | ';')) {
                declarations.push(matches[0].clone());
            }
        }
        if declarations.len() != 2 || declarations.iter().any(|d| block_path(&part, d[0].unwrap()) != vec![part.opening])
            || count(&format!(r"\}}\s*{o}\b"), part.body()) != 1
            || count(&format!(r"\b{k}\s+{c}\b"), part.body()) != 1
            || re_m(&format!(r"^[ \t]*extern\s+{k}\s+{e}\s*;")).find_all(&context).len() != 1
            || count(&format!(r"\b{k}\s+{e}\b"), &context) != 1
            || re(&format!(r"\btypedef\s+(?!float\s+f32\b)[^;{{}}]+?\s+{k}\s*;")).search(&context, 0).is_some() { continue }
        let (zs, ze) = span(&hit, 8);
        let (vs, ve) = span(&hit, 5);
        let (cs_, ce) = span(&hit, 10);
        let (as_, ae) = span(&hit, 12);
        let _ = (cs_, ae);
        let mut ordered = slice(source, as_, ae).to_vec();
        ordered.extend_from_slice(slice(source, cs_, ce));
        let trial = edit(source, &[(zs, ze, slice(source, vs, ve).to_vec()), (cs_, ae, ordered)]);
        if utf8_len(&trial) <= 65536 { return vec![(SHARED_ZERO.to_string(), trial)]; }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let rows = |x: &str| -> Vec<(Text, Text, Text)> { items(x).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect() };
    let out = |v: &[(String, Text)]| list(v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "scoped_phase_initializer.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3]), a[4].parse().unwrap()) else { return Some("ni".into()) };
            Some(out(&v))
        }
        "scoped_phase_initializer.shared_zero_variants" => Some(out(&shared_zero_variants(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3])))),
        _ => None,
    }
}
