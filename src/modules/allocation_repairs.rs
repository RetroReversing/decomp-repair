//! allocation_repairs.py: bounded lifetime, spill-order and byte-fill scheduling hypotheses. `ni` where Python's `int`
//! would take a literal beyond 128 bits (stack offsets and `sp<hex>` names).
use super::allocator_call_guards::declarations as guard_declarations;
use super::call_lifetime_repairs::block_path;
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, locals_for, refs, split_args, view, Decl, View, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::pointer_pair_repairs::context;
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Out = Vec<(String, Text)>;

const FAMILIES: [&str; 5] = ["spill_declaration_order", "pointer_argument_alias", "byte_fill_constant", "allocation_schedule_bridge", "allocation_initialization_order"];
const LIMIT: usize = 24;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
    let t = &t[..b];
    let a = t.iter().take_while(|&&c| py_isspace(c)).count();
    &t[a..]
}

fn lstrip_len(t: &[char]) -> usize {
    t.len() - t.iter().take_while(|&&c| py_isspace(c)).count()
}

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn join2(a: &[char], sep: &str, b: &[char]) -> Text {
    let mut o = a.to_vec();
    o.extend(cs(sep));
    o.extend_from_slice(b);
    o
}

fn contains(hay: &[char], needle: &str) -> bool {
    let n = cs(needle);
    hay.windows(n.len()).any(|w| w == &n[..])
}

fn ends_in(prefix: &[char]) -> bool {
    prefix.is_empty() || ";{}".contains(*prefix.last().unwrap())
}

/// `declaration_orders(source, name, header='')`: candidate sources.
pub fn declaration_orders(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some((part, pointers, _)) = context(source, name, header, false) else { return vec![] };
    let mut ds: Vec<Decl> = pointers;
    ds.extend(locals_for(&part));
    ds.sort_by_key(|d| d.start);
    let mut groups: Vec<Vec<Decl>> = vec![];
    for d in ds {
        if block_path(&part, d.start) != vec![part.opening] {
            continue;
        }
        let gap_blank = groups.last().is_some_and(|g| strip(slice(&part.clean, g.last().unwrap().end, d.start)).is_empty());
        if gap_blank {
            groups.last_mut().unwrap().push(d);
        } else {
            groups.push(vec![d]);
        }
    }
    let mut out: Vec<Text> = vec![];
    for group in &groups {
        let starred = |d: &Decl| d.type_(&part).contains(&'*');
        if !(2..=12).contains(&group.len()) || !group.iter().any(starred) {
            continue;
        }
        for (di, _) in group.iter().enumerate().filter(|(_, d)| starred(d)).take(3) {
            for position in [0, group.len() - 1] {
                let mut order: Vec<usize> = (0..group.len()).filter(|&x| x != di).collect();
                order.insert(position, di);
                let edits: Vec<Edit> = group.iter().zip(&order).map(|(a, &b)| (a.start, a.end, slice(source, group[b].start, group[b].end).to_vec())).collect();
                let candidate = edit(source, &edits);
                if candidate != source && !out.contains(&candidate) {
                    out.push(candidate);
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out.truncate(6);
    out
}

fn macros_of(source: &[char], header: &[char]) -> BTreeSet<Text> {
    let both = join2(source, "\n", header);
    re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(&both).iter().map(|m| group(&both, m, 1).to_vec()).collect()
}

/// `int(text, 16 if text.startswith('0x') else 10)` of the stack-offset spellings the stores use.
fn offset_value(t: &[char]) -> R<i128> {
    let s: String = t.iter().collect();
    match s.strip_prefix("0x") {
        Some(h) => i128::from_str_radix(h, 16).map_err(|_| ()),
        None => s.parse::<i128>().map_err(|_| ()),
    }
}

fn hex_after(t: &[char], skip: usize) -> R<i128> {
    let s: String = t[skip..].iter().collect();
    i128::from_str_radix(&s, 16).map_err(|_| ())
}

fn asm_guard(part: &View, with_hash: bool) -> bool {
    let p = if with_hash { r"\b(?:asm|__asm|__asm__)\b|(?m:^[ \t]*#)" } else { r"\b(?:asm|__asm|__asm__)\b" };
    re(p).search(part.body(), 0).is_some()
}

/// `measured_slot_orders(source, name, rows, header='')`; `rows` are `(marker, target, candidate)`.
pub fn measured_slot_orders(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char]) -> R<Out> {
    let store = [cs(r"sw (\$\w+), (0x[0-9a-f]+|[0-9]+)\(\$sp\)")];
    let store = [store[0].as_slice()];
    let mut slots: BTreeSet<(Text, i128, i128)> = BTreeSet::new();
    for (marker, target, candidate) in rows {
        if marker != &['s'] {
            continue;
        }
        let (l, r) = (fullmatch(&store, 0, target), fullmatch(&store, 0, candidate));
        if let (Some(l), Some(r)) = (l, r) {
            if group(target, &l, 1) == group(candidate, &r, 1) {
                let a = offset_value(group(target, &l, 2))?;
                let b = offset_value(group(candidate, &r, 2))?;
                if a != b {
                    slots.insert((group(target, &l, 1).to_vec(), a, b));
                }
            }
        }
    }
    let pairs: BTreeSet<(i128, i128)> = slots.iter().filter(|(reg, a, b)| a < b && slots.contains(&(reg.clone(), *b, *a))).map(|(_, a, b)| (*a, *b)).collect();
    if pairs.is_empty() {
        return Ok(vec![]);
    }
    let named = |offset: i128| rx(&[&cs(&format!(r"\bsp{offset:X}\b"))], IGNORECASE);
    if !pairs.iter().any(|&(a, b)| [a, b].iter().any(|&o| named(o).search(source, 0).is_some())) {
        return Ok(spill_local_orders(source, name, header, 60));
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if asm_guard(&part, true) {
        return Ok(vec![]);
    }
    let mut declarations: BTreeMap<i128, Option<(usize, usize)>> = BTreeMap::new();
    let macros = macros_of(source, header);
    let mut begin = part.opening + 1;
    let slot = [cs(r"(?:(?:s32|u32|int|unsigned int)\s+|void\s*\*\s*)(sp[0-9a-fA-F]+)\s*;")];
    let slot = [slot[0].as_slice()];
    for end in declaration_ends(&part) {
        let clean = slice(&part.clean, begin, end);
        let start = end - lstrip_len(clean);
        if let Some(hit) = fullmatch(&slot, 0, slice(&part.clean, start, end)) {
            let word = group(slice(&part.clean, start, end), &hit, 1).to_vec();
            if !macros.contains(&word) && slice(source, start, end) == slice(&part.clean, start, end) {
                let offset = hex_after(&word, 2)?;
                let v = if declarations.contains_key(&offset) { None } else { Some((start, end)) };
                declarations.insert(offset, v);
            }
        }
        begin = end;
    }
    let mut out: Out = vec![];
    for &(a, b) in &pairs {
        if let (Some(Some(f)), Some(Some(s))) = (declarations.get(&a), declarations.get(&b)) {
            let edits: Vec<Edit> = vec![(f.0, f.1, slice(source, s.0, s.1).to_vec()), (s.0, s.1, slice(source, f.0, f.1).to_vec())];
            out.push((FAMILIES[0].to_string(), edit(source, &edits)));
            if out.len() == 6 {
                break;
            }
        }
    }
    Ok(out)
}

/// `spill_local_orders(source, name, header='', limit=60)`.
pub fn spill_local_orders(source: &[char], name: &[char], header: &[char], limit: usize) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    if asm_guard(&part, true) {
        return vec![];
    }
    let macros = macros_of(source, header);
    let mut begin = part.opening + 1;
    let mut found: Vec<(usize, usize, Text)> = vec![];
    let word = [cs(&format!(r"(?:(?:s32|u32|int|unsigned int|s16|u16|short|unsigned short)\s+|(?!return\b){IDENT}\s*\*+\s*)({IDENT})\s*;"))];
    let word = [word[0].as_slice()];
    for end in declaration_ends(&part) {
        let start = end - lstrip_len(slice(&part.clean, begin, end));
        if let Some(hit) = fullmatch(&word, 0, slice(&part.clean, start, end)) {
            let n = group(slice(&part.clean, start, end), &hit, 1).to_vec();
            if slice(source, start, end) == slice(&part.clean, start, end) && !macros.contains(&n) {
                found.push((start, end, n));
            }
        }
        begin = end;
    }
    let body = slice(&part.clean, begin, part.end);
    let lp = re(r"\b(?:for|while|do)\b").search(body, 0);
    let mut early: BTreeSet<Text> = BTreeSet::new();
    if let Some(lp) = &lp {
        for (_, _, local) in &found {
            if re(&format!(r"\b{}\s*=(?!=)", esc(local))).search(&body[..lp[0].unwrap()], 0).is_some() {
                early.insert(local.clone());
            }
        }
    }
    let mut order: Vec<(usize, usize)> = vec![];
    for i in 0..found.len() {
        for j in i + 1..found.len() {
            order.push((i, j));
        }
    }
    let key = |p: &(usize, usize)| -> (i64, usize, usize) {
        let n = [p.0, p.1].iter().filter(|&&k| early.contains(&found[k].2)).count() as i64;
        (-n, p.1 - p.0, p.0)
    };
    order.sort_by_key(key);
    order
        .iter()
        .take(limit)
        .map(|&(i, j)| {
            let (fi, fj) = (&found[i], &found[j]);
            let edits: Vec<Edit> = vec![(fi.0, fi.1, slice(source, fj.0, fj.1).to_vec()), (fj.0, fj.1, slice(source, fi.0, fi.1).to_vec())];
            (FAMILIES[0].to_string(), edit(source, &edits))
        })
        .collect()
}

/// `measured_array_orders(source, name, rows, header='')`.
pub fn measured_array_orders(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char]) -> R<Out> {
    let word = [cs(r"(lw|sw|lwc1|swc1) (\$\w+), (0x[0-9a-f]+|[0-9]+)\(\$sp\)")];
    let word = [word[0].as_slice()];
    let mut offsets: BTreeMap<i128, BTreeSet<i128>> = BTreeMap::new();
    for (marker, target, candidate) in rows {
        if marker != &['s'] && marker != &['i'] {
            continue;
        }
        let (Some(l), Some(r)) = (fullmatch(&word, 0, target), fullmatch(&word, 0, candidate)) else { continue };
        if group(target, &l, 1) != group(candidate, &r, 1) {
            continue;
        }
        let a = offset_value(group(target, &l, 3))?;
        let b = offset_value(group(candidate, &r, 3))?;
        if a != b {
            offsets.entry(a - b).or_default().insert(a);
        }
    }
    if !offsets.values().any(|w| w.len() >= 4) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if asm_guard(&part, false) {
        return Ok(vec![]);
    }
    let macros = macros_of(source, header);
    let mut begin = part.opening + 1;
    let mut previous: Option<(usize, usize, i128, i128)> = None;
    let mut out: Out = vec![];
    let array = [cs(r"(?:(?:f32|float|s32|u32|int|unsigned int)\s+)(sp[0-9a-fA-F]+)\s*\[\s*([2-9]|[1-9][0-9])\s*\]\s*;")];
    let array = [array[0].as_slice()];
    for end in declaration_ends(&part) {
        let start = end - lstrip_len(slice(&part.clean, begin, end));
        let text = slice(source, start, end);
        let current = fullmatch(&array, 0, text);
        let hit = current.filter(|_| !idents(text).iter().any(|w| macros.contains(w)));
        if let Some(c) = hit {
            let base = hex_after(group(text, &c, 1), 2)?;
            let length: i128 = group(text, &c, 2).iter().collect::<String>().parse().map_err(|_| ())?;
            if let Some(p) = previous {
                if p.2 == length && (p.3 - base).abs() >= 4 * length {
                    let required: BTreeSet<i128> = [base, base + 4, p.3, p.3 + 4].into_iter().collect();
                    if offsets.values().any(|ch| required.is_subset(ch)) {
                        let edits: Vec<Edit> = vec![(p.0, p.1, text.to_vec()), (start, end, slice(source, p.0, p.1).to_vec())];
                        out.push((FAMILIES[0].to_string(), edit(source, &edits)));
                        if out.len() == 4 {
                            break;
                        }
                    }
                }
            }
            previous = Some((start, end, length, base));
        } else {
            previous = None;
        }
        begin = end;
    }
    Ok(out)
}

/// `pointer_aliases(source, name, header='')`.
pub fn pointer_aliases(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some((part, pointers, macros)) = context(source, name, header, false) else { return vec![] };
    let fresh = cs("__repair_argument_pointer");
    let both = join2(source, "", header);
    if both.windows(fresh.len()).any(|w| w == &fresh[..]) || re(r"\b(?:goto|case|default)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let known = |w: &[char]| macros.iter().any(|m| m.0 == w);
    let mut out: Vec<Text> = vec![];
    let write_after = re(r"\s*(?:=(?!=)|[+\-*/%&|^]=|\+\+|--)");
    let step_before = re(r"(?:\+\+|--)\s*$");
    for decl in &pointers {
        let var = decl.name(&part).to_vec();
        let hits = refs(&part, decl);
        let writes: Vec<(usize, usize)> = hits
            .into_iter()
            .filter(|&(s, e)| write_after.match_at(slice_from(clean, e), 0).is_some() || step_before.search(slice(clean, 0, s), 0).is_some())
            .collect();
        if writes.len() != 1 {
            continue;
        }
        let assignment = writes[0];
        let alias = re(&format!(r"\s*=\s*&\s*{IDENT}(?:\s*\.\s*{IDENT})*\s*;"));
        let Some(m) = alias.match_at(slice_from(clean, assignment.1), 0) else { continue };
        if block_path(&part, assignment.0) != vec![part.opening] {
            continue;
        }
        if !ends_in(rstrip(slice(clean, part.opening + 1, assignment.0))) {
            continue;
        }
        let initialized = assignment.1 + m[1].unwrap();
        let mut uses: Vec<Edit> = vec![];
        let body = part.body();
        for call in finditer(&re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*\(")), body, 0, body.len()) {
            let callee = group(body, &call, 1);
            if known(callee) || ["if", "for", "while", "switch", "sizeof"].iter().any(|k| cs(k) == callee) {
                continue;
            }
            let start = part.opening + 1 + call[0].unwrap();
            let opening = part.opening + call[1].unwrap();
            let Some(end) = close_paren(clean, opening) else { continue };
            if start < initialized || re(r"\s*;").match_at(slice_from(clean, end), 0).is_none() {
                continue;
            }
            for (a, b) in split_args(slice(clean, opening + 1, end - 1)) {
                let (left, right) = (opening + 1 + a, opening + 1 + b);
                if strip(slice(clean, left, right)) == &var[..] {
                    uses.push((left, right, fresh.clone()));
                }
            }
        }
        if uses.len() < 2 {
            continue;
        }
        let mut decl_text = cs("\n");
        decl_text.extend_from_slice(decl.type_(&part));
        decl_text.push(' ');
        decl_text.extend_from_slice(&fresh);
        decl_text.push(';');
        let mut init_text = cs("\n");
        init_text.extend_from_slice(&fresh);
        init_text.extend(cs(" = "));
        init_text.extend_from_slice(&var);
        init_text.push(';');
        let mut edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, decl_text), (initialized, initialized, init_text)];
        edits.extend(uses);
        out.push(edit(source, &edits));
        if out.len() == 3 {
            break;
        }
    }
    out
}

/// `byte_constants(source, name, header='')`.
pub fn byte_constants(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some((part, _, macros)) = context(source, name, header, false) else { return vec![] };
    let fresh = cs("__repair_fill_one");
    let both = join2(source, "", header);
    if both.windows(fresh.len()).any(|w| w == &fresh[..]) {
        return vec![];
    }
    let body = part.body();
    let clean = &part.clean;
    let pointers: BTreeSet<Text> = re(&format!(r"\b(?:s8|u8|char|signed\s+char|unsigned\s+char)\s*\*\s*({IDENT})\s*;"))
        .find_all(body)
        .iter()
        .map(|m| group(body, m, 1).to_vec())
        .collect();
    let mut out: Vec<Text> = vec![];
    let pattern = re(&format!(r"\bdo\s*\{{\s*\*\s*\(\s*({IDENT})\s*\+\+\s*\)\s*=\s*1\s*;\s*\}}\s*while\s*\("));
    for hit in finditer(&pattern, body, 0, body.len()) {
        let var = group(body, &hit, 1).to_vec();
        if !pointers.contains(&var) || macros.iter().any(|m| m.0 == var) {
            continue;
        }
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + hit[1].unwrap();
        let Some(end) = close_paren(clean, opening) else { continue };
        let Some(suffix) = re(r"\s*;").match_at(slice_from(clean, end), 0) else { continue };
        let end = end + suffix[1].unwrap();
        let lp = slice(source, start, end);
        let mut repl = cs("= ");
        repl.extend_from_slice(&fresh);
        repl.push(';');
        let lp = sub(&re(r"=\s*1\s*;"), &repl, lp, 1);
        for typ in ["signed char", "unsigned char"] {
            let mut r = cs(&format!("{{ {typ} "));
            r.extend_from_slice(&fresh);
            r.extend(cs(" = 1; "));
            r.extend_from_slice(&lp);
            r.extend(cs(" }"));
            out.push(edit(source, &[(start, end, r)]));
        }
        if out.len() >= 4 {
            break;
        }
    }
    out
}

/// `initialization_orders(source, name, header='')`.
pub fn initialization_orders(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let mut declared: HashMap<Text, Decl> = HashMap::new();
    for d in guard_declarations(&part).into_iter().chain(locals_for(&part)) {
        declared.insert(d.name(&part).to_vec(), d);
    }
    let both = join2(source, "\n", header);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&both).iter().map(|m| group(&both, m, 1).to_vec()).collect();
    let body = part.body();
    let arrays: BTreeSet<Text> = re(&format!(r"\b(?:char|[su](?:8|16|32)|int)\s+({IDENT})\s*\[\s*{NUMBER}\s*\]"))
        .find_all(body)
        .iter()
        .map(|m| group(body, m, 1).to_vec())
        .collect();
    let array_atom = if arrays.is_empty() { r"(?!)".to_string() } else { arrays.iter().map(|a| esc(a)).collect::<Vec<_>>().join("|") };
    let atom = format!(r"(?:{NUMBER}|(?&)\s*{IDENT}(?:\s*\.\s*{IDENT})*|{array_atom})");
    let hits = finditer(&re(&format!(r"\b({IDENT})\s*=\s*({atom})\s*;")), body, 0, body.len());
    let clean = &part.clean;
    let o = part.opening + 1;
    let mut out: Vec<Text> = vec![];
    let ident_words = |t: &[char]| idents(t);
    for w in hits.windows(2) {
        let (left, right) = (&w[0], &w[1]);
        if !strip(slice(body, left[1].unwrap(), right[0].unwrap())).is_empty() {
            continue;
        }
        let (start, mid, end) = (o + left[0].unwrap(), o + right[0].unwrap(), o + right[1].unwrap());
        let (a, b) = (group(body, left, 1).to_vec(), group(body, right, 1).to_vec());
        if !ends_in(rstrip(slice(clean, o, start))) {
            continue;
        }
        if a == b || !declared.contains_key(&a) || !declared.contains_key(&b) {
            continue;
        }
        if declared[&a].end > start || declared[&b].end > start {
            continue;
        }
        let mut rhs = group(body, left, 2).to_vec();
        rhs.push(' ');
        rhs.extend_from_slice(group(body, right, 2));
        if ident_words(&rhs).contains(&a) || ident_words(&rhs).contains(&b) {
            continue;
        }
        let mut whole = group(body, left, 0).to_vec();
        whole.push(' ');
        whole.extend_from_slice(group(body, right, 0));
        if ident_words(&whole).iter().any(|x| macros.contains(x)) {
            continue;
        }
        let left_end = o + left[1].unwrap();
        let edits: Vec<Edit> = vec![(start, left_end, slice(source, mid, end).to_vec()), (mid, end, slice(source, start, left_end).to_vec())];
        out.push(edit(source, &edits));
    }
    let mut groups: Vec<Vec<&Vec<Option<usize>>>> = vec![];
    for hit in &hits {
        let join = groups.last().is_some_and(|g| strip(slice(body, g.last().unwrap()[1].unwrap(), hit[0].unwrap())).is_empty());
        if join {
            groups.last_mut().unwrap().push(hit);
        } else {
            groups.push(vec![hit]);
        }
    }
    let mut clustered: Vec<Text> = vec![];
    for mut group_hits in groups {
        if group_hits.len() > 4 {
            let score = |items: &[&Vec<Option<usize>>]| -> usize {
                items
                    .iter()
                    .filter(|h| {
                        let t = group(body, h, 2);
                        let l = &t[t.iter().take_while(|&&c| py_isspace(c)).count()..];
                        l.first() == Some(&'&') || arrays.contains(strip(t))
                    })
                    .count()
            };
            let mut best = 0;
            let mut best_score = score(&group_hits[0..4]);
            for i in 1..group_hits.len() - 3 {
                let sc = score(&group_hits[i..i + 4]);
                if sc > best_score {
                    best = i;
                    best_score = sc;
                }
            }
            group_hits = group_hits[best..best + 4].to_vec();
        }
        if !(3..=4).contains(&group_hits.len()) {
            continue;
        }
        let start = o + group_hits[0][0].unwrap();
        let names: Vec<Text> = group_hits.iter().map(|h| group(body, h, 1).to_vec()).collect();
        let uniq: BTreeSet<&Text> = names.iter().collect();
        if !ends_in(rstrip(slice(clean, o, start))) || uniq.len() != names.len() {
            continue;
        }
        if names.iter().any(|v| !declared.contains_key(v) || declared[v].end > start) {
            continue;
        }
        let mut rhs: Text = vec![];
        let mut whole: Text = vec![];
        for (k, h) in group_hits.iter().enumerate() {
            if k > 0 {
                rhs.push(' ');
                whole.push(' ');
            }
            rhs.extend_from_slice(group(body, h, 2));
            whole.extend_from_slice(group(body, h, 0));
        }
        let rw = idents(&rhs);
        if names.iter().any(|n| rw.contains(n)) {
            continue;
        }
        if idents(&whole).iter().any(|x| macros.contains(x)) {
            continue;
        }
        let n = group_hits.len();
        let mut perm: Vec<usize> = (0..n).collect();
        loop {
            if !next_permutation(&mut perm) {
                break;
            }
            let edits: Vec<Edit> = (0..n)
                .map(|k| {
                    let (a, b) = (group_hits[k], group_hits[perm[k]]);
                    (o + a[0].unwrap(), o + a[1].unwrap(), slice(source, o + b[0].unwrap(), o + b[1].unwrap()).to_vec())
                })
                .collect();
            clustered.push(edit(source, &edits));
        }
        break;
    }
    let mut merged: Vec<Text> = vec![];
    let tail: Vec<Text> = out[out.len().saturating_sub(6)..].to_vec();
    for t in clustered.into_iter().chain(tail) {
        if !merged.contains(&t) {
            merged.push(t);
        }
    }
    merged.truncate(24);
    merged
}

fn next_permutation(p: &mut [usize]) -> bool {
    let n = p.len();
    if n < 2 {
        return false;
    }
    let mut i = n - 1;
    while i > 0 && p[i - 1] >= p[i] {
        i -= 1;
    }
    if i == 0 {
        return false;
    }
    let mut j = n - 1;
    while p[j] <= p[i - 1] {
        j -= 1;
    }
    p.swap(i - 1, j);
    p[i..].reverse();
    true
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Out {
    let tag = |f: &str, v: Vec<Text>| -> Out { v.into_iter().map(|s| (f.to_string(), s)).collect() };
    let pools: Vec<Out> = vec![
        tag(FAMILIES[0], declaration_orders(source, name, header)),
        tag(FAMILIES[1], pointer_aliases(source, name, header)),
        tag(FAMILIES[2], byte_constants(source, name, header)),
        tag(FAMILIES[4], initialization_orders(source, name, header)),
    ];
    let width = pools.iter().map(|p| p.len()).max().unwrap_or(0);
    let mut singles: Out = vec![];
    for i in 0..width {
        for p in &pools {
            if let Some(item) = p.get(i) {
                singles.push(item.clone());
            }
        }
    }
    let mut result = singles.clone();
    for (_, parent) in singles.iter().take(4) {
        for child in declaration_orders(parent, name, header).into_iter().take(2) {
            result.push((FAMILIES[3].to_string(), child));
        }
    }
    let mut dedup: Out = vec![];
    for r in result {
        if !dedup.contains(&r) {
            dedup.push(r);
        }
    }
    dedup.truncate(LIMIT);
    dedup
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let rows = |x: &str| -> Vec<(Text, Text, Text)> {
        items(x)
            .iter()
            .map(|r| {
                let p = items(r);
                (text(p[0]), text(p[1]), text(p[2]))
            })
            .collect()
    };
    let tagged = |r: Out| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    let plain = |r: Vec<Text>| list(&r, |t| s(t));
    let ni = || "ni".to_string();
    match name {
        "allocation_repairs.declaration_orders" => Some(plain(declaration_orders(&text(a[0]), &text(a[1]), &text(a[2])))),
        "allocation_repairs.measured_slot_orders" => Some(measured_slot_orders(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3])).map_or_else(|_| ni(), tagged)),
        "allocation_repairs.spill_local_orders" => Some(tagged(spill_local_orders(&text(a[0]), &text(a[1]), &text(a[2]), int(a[3]).max(0) as usize))),
        "allocation_repairs.measured_array_orders" => Some(measured_array_orders(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3])).map_or_else(|_| ni(), tagged)),
        "allocation_repairs.pointer_aliases" => Some(plain(pointer_aliases(&text(a[0]), &text(a[1]), &text(a[2])))),
        "allocation_repairs.byte_constants" => Some(plain(byte_constants(&text(a[0]), &text(a[1]), &text(a[2])))),
        "allocation_repairs.initialization_orders" => Some(plain(initialization_orders(&text(a[0]), &text(a[1]), &text(a[2])))),
        "allocation_repairs.variants" => Some(tagged(variants(&text(a[0]), &text(a[1]), &text(a[2])))),
        _ => None,
    }
}
