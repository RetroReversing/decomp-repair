//! natural_pointer_spill.py: recover a natural pointer spill when a shared zero changes its register competition.
//! Public Python-named function: `variants(source, name, rows, header='', max_bytes=65536)`; `rows` are
//! `(mark, target, candidate)` triples. Also `zero_phase`, `call_moves`, `WORD_FLOAT`/`POINTER_READ` (the helpers
//! sibling modules import). `None` (ni) where Python raises (`integer` of a literal past 128 bits).
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, integer, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, visible};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, slice_from, span};
use std::collections::{BTreeMap, HashSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Row = (Text, Text, Text);
type Edit = (usize, usize, Text);
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "natural_pointer_spill";
const REG: &str = r"\$[a-z0-9]+";
pub const MUTATION: &str = r"(?:=(?!=)|[+*/%&|^-]=|<<=|>>=|\+\+|--)";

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

fn load(text: &str) -> Option<Vec<String>> {
    fm(&format!(r"lw ({REG}), ({NUMBER})\(({REG})\)"), text)
}
fn store(text: &str) -> Option<Vec<String>> {
    fm(&format!(r"sw ({REG}), ({NUMBER})\(\$sp\)"), text)
}

fn last_in(t: &[char], set: &str) -> bool {
    matches!(rstrip(t).last(), Some(c) if set.contains(*c))
}

/// `_WORD_FLOAT`: groups 1 type, 2 word, 3 float, 4 number, 5 owner.
pub fn word_float() -> crate::pyre::Regex {
    re_m(&format!(r"^[ \t]*union\s*\{{\s*(u32|unsigned\s+int)\s+({IDENT})\s*;\s*(f32|float)\s+({IDENT})\s*;\s*\}}\s*({IDENT})\s*;"))
}

/// `_POINTER_READ`: groups 1 local, 2 param, 3 offset.
pub fn pointer_read() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*\*\(\(void\s*\*\*\)\s*\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*({NUMBER})\)\s*\)\s*;[ \t]*\n"
    ))
}

/// `_entry_witness(rows, offset)`, feeding each `(target_reg, candidate_reg, slot)` to `each` (which answers `true` to stop).
fn entry_witness(rows: &[Row], offset: i128, each: &mut dyn FnMut(&str, &str, &str) -> R<bool>) -> R<bool> {
    for index in 0..rows.len().min(60) {
        let (Some(expected), Some(actual)) = (load(&st(&rows[index].1)), load(&st(&rows[index].2))) else { continue };
        if expected[2] != actual[2] || expected[3] != actual[3] || expected[3] == "$sp" || integer(&tx(&expected[2])).ok_or(())? != offset || expected[1] == actual[1] {
            continue;
        }
        for r in &rows[(index + 1).min(rows.len())..(index + 9).min(rows.len())] {
            let (Some(es), Some(as_)) = (store(&st(&r.1)), store(&st(&r.2))) else { continue };
            if es[2] == as_[2] && es[1] == expected[1] && as_[1] == actual[1] && each(&expected[1], &actual[1], &es[2])? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// `_spill_reload_witness(rows, offset)`.
fn spill_reload_witness(rows: &[Row], offset: i128) -> R<bool> {
    entry_witness(rows, offset, &mut |target_reg, candidate_reg, slot| {
        let reload = format!("lw {target_reg}, {slot}($sp)");
        let mut instances = 0;
        for index in 0..rows.len() {
            let Some(actual) = load(&st(&rows[index].2)) else { continue };
            if st(&rows[index].1) != reload || actual[2] != slot || actual[3] != "$sp" || actual[1] == target_reg {
                continue;
            }
            for r in &rows[(index + 1).min(rows.len())..(index + 4).min(rows.len())] {
                let (Some(a), Some(b)) = (load(&st(&r.1)), load(&st(&r.2))) else { continue };
                if a[1] == b[1] && a[2] == b[2] && a[3] == target_reg && b[3] == actual[1] && actual[1] == b[1] {
                    instances += 1;
                    break;
                }
            }
        }
        Ok(instances >= 2 && candidate_reg != target_reg)
    })
}

/// `_pointer_edits(part, read, macros)`: `(frame, fields), edits`.
fn pointer_edits(part: &View, read: &Caps, macros: &HashSet<Text>) -> Option<((Text, Text), Vec<Edit>)> {
    let clean = &part.clean;
    let (local, param) = (group(clean, read, 1), group(clean, read, 2));
    let (l, p) = (st(local), st(param));
    let read_start = span(read, 0).0;
    let sig_from = clean[..part.opening.min(clean.len())].iter().rposition(|&c| c == '}').map_or(0, |i| i + 1);
    let signature = slice(clean, sig_from, part.opening);
    let before = slice(clean, part.opening, read_start);
    let mut block = block_path(part, read_start);
    if block != [part.opening] {
        block.clear();
        return None;
    }
    if re(r"\bgoto\b").search(before, 0).is_some()
        || re(&format!(r"[(,]\s*void\s*\*\s*{p}\s*[,)]")).search(signature, 0).is_none()
        || re_m(&format!(r"^[ \t]*void\s*\*\s*{l}\s*;")).search(before, 0).is_none()
        || re(&format!(r"\b{l}\b")).find_all(part.body()).len() != 3
        || [local.to_vec(), param.to_vec(), tx("char"), tx("u32")].iter().any(|w| macros.contains(w))
    {
        return None;
    }
    let tail_re = re_m(&format!(r"^[ \t]*(?:u32|unsigned\s+int)\s+({IDENT})\s*;[ \t]*\n[ \t]*void\s*\*\s*({IDENT})\s*;[ \t]*\n(?=\s*$)"));
    for start in finditer(&re(r"\bstruct\s*\{"), clean, part.opening + 1, read_start) {
        let (s0, s1) = span(&start, 0);
        let prefix = slice(clean, part.opening, s0);
        if block_path(part, s0) != [part.opening] || !last_in(prefix, "{};") {
            continue;
        }
        let Some(end) = close(clean, s1 - 1, '{', '}') else { continue };
        if end >= read_start {
            continue;
        }
        let owner = re(&format!(r"\s*({IDENT})\s*;")).match_at(slice(clean, end, read_start), 0);
        let tail = tail_re.search(slice(clean, 0, end - 1), s1);
        let (Some(owner), Some(tail)) = (owner, tail) else { continue };
        let frame = group(slice(clean, end, read_start), &owner, 1).to_vec();
        let (pad, field) = (group(clean, &tail, 1).to_vec(), group(clean, &tail, 2).to_vec());
        if [&frame, &field, &pad].iter().any(|w| macros.contains(*w)) || re(&format!(r"\b{}\b", st(&pad))).search(slice(clean, end, part.end), 0).is_some() {
            continue;
        }
        let member = format!(r"\b{}\s*\.\s*{}\b", st(&frame), st(&field));
        let assign = re_m(&format!(r"^[ \t]*{member}\s*=\s*{l}\s*;[ \t]*\n"));
        let writes = finditer(&assign, clean, span(read, 0).1, part.end);
        let region = slice(clean, end, part.end);
        let occurrences = re(&format!(r"\b{}\b", st(&frame))).find_all(region);
        if writes.len() != 1 || block_path(part, span(&writes[0], 0).0) != [part.opening] {
            continue;
        }
        let between = slice(clean, span(read, 0).1, span(&writes[0], 0).0);
        if re(r"[{}]|\bgoto\b").search(between, 0).is_some()
            || occurrences.iter().skip(1).any(|hit| re(r"\s*\.").match_at(slice(clean, end + hit[1].unwrap(), part.end), 0).is_none())
        {
            continue;
        }
        let body_slice = slice(clean, part.opening + 1, part.end);
        let uses = re(&member).find_all(body_slice);
        if !(4..=12).contains(&uses.len()) {
            continue;
        }
        let start_pos = part.opening + 1;
        let copy = span(&writes[0], 0);
        if uses.iter().any(|u| start_pos + u[0].unwrap() < copy.0) {
            continue;
        }
        if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{member}")).search(part.body(), 0).is_some()
            || re(&format!(r"{member}\s*(?:\)\s*)*{MUTATION}|(?:\+\+|--)\s*\(*\s*{member}")).search(slice(clean, copy.1, part.end), 0).is_some()
        {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(span(&tail, 0).0, span(&tail, 0).1, vec![]), (copy.0, copy.1, vec![])];
        for u in &uses {
            if start_pos + u[0].unwrap() >= copy.1 {
                edits.push((start_pos + u[0].unwrap(), start_pos + u[1].unwrap(), local.to_vec()));
            }
        }
        return Some(((frame, slice(clean, s1, span(&tail, 0).0).to_vec()), edits));
    }
    None
}

/// `_zero_phase(part, word, param, *, shared=False)`: `(init_end, opening, stop)`.
pub fn zero_phase(part: &View, word: &Caps, param: &[char], shared: bool) -> Option<(usize, usize, usize)> {
    let clean = &part.clean;
    let (wtype, bits, number, owner) = (st(group(clean, word, 1)), st(group(clean, word, 2)), st(group(clean, word, 4)), st(group(clean, word, 5)));
    let p = st(param);
    let (ws, we) = span(word, 0);
    if !last_in(slice(clean, part.opening, ws), "{};") {
        return None;
    }
    if re(&format!(r"\b{IDENT}\s+\**\s*{p}\s*[,;=\[]")).search(part.body(), 0).is_some() {
        return None;
    }
    let field = format!(r"{owner}\s*\.\s*{bits}");
    let value = format!(r"\({wtype}\)\s*{p}\s*&\s*~\s*\({wtype}\)\s*{p}");
    let initial = re_m(&format!(r"^[ \t]*{field}\s*=\s*{value}\s*;"));
    let matches = finditer(&initial, clean, we, part.end);
    if matches.len() != 1 {
        return None;
    }
    let init = span(&matches[0], 0);
    let reset = if shared { format!(r"(?:0\.0[fF]|{owner}\s*\.\s*{number})") } else { r"0\.0[fF]".to_string() };
    let opened = re(&format!(r"\s*(?:{IDENT}(?:\s*\.\s*{IDENT})?\s*=\s*{reset}\s*;\s*){{0,3}}\{{")).match_at(slice(clean, init.1, part.end), 0)?;
    let opening = init.1 + opened[1].unwrap() - 1;
    let stop = close(clean, opening, '{', '}')?;
    let region = slice(clean, opening, stop);
    let outside: Text = [slice(clean, part.opening + 1, opening), slice(clean, stop, part.end)].concat();
    let goto = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let label = re(&format!(r"\b({IDENT})\s*:(?!:)"));
    let gotos: HashSet<Text> = goto.find_all(&outside).iter().map(|m| group(&outside, m, 1).to_vec()).collect();
    let labels: HashSet<Text> = label.find_all(region).iter().map(|m| group(region, m, 1).to_vec()).collect();
    if gotos.intersection(&labels).next().is_some() || re(r"\bgoto\s*\*").search(part.body(), 0).is_some() {
        return None;
    }
    let switches: HashSet<usize> = re(r"\bswitch\s*\([^;{}]+\)\s*\{").find_all(region).iter().map(|h| opening + h[1].unwrap() - 1).collect();
    for hit in re(r"\b(?:default|case\s+[^:;{}]+)\s*:").find_all(region) {
        if !block_path(part, opening + hit[0].unwrap()).iter().any(|b| switches.contains(b)) {
            return None;
        }
    }
    if escaped(part.body(), owner.chars().collect::<Vec<_>>().as_slice()) || escaped(part.body(), param) {
        return None;
    }
    for u in finditer(&re(&format!(r"\b{owner}\b")), clean, part.opening + 1, part.end) {
        let (us, ue) = span(&u, 0);
        if (ws <= us && us < we) || (init.0 <= us && us < init.1) {
            continue;
        }
        if shared && init.1 <= us && us < opening {
            continue;
        }
        if !(opening < us && us < stop) {
            return None;
        }
        let suffix = slice(clean, ue, stop);
        if re(&format!(r"\s*\.\s*{bits}\s*=\s*0\s*;")).match_at(suffix, 0).is_some() {
            continue;
        }
        if shared
            && re(&format!(r"\s*\.\s*{bits}\b(?=\s*\))(?!\s*(?:\)\s*)*{MUTATION})")).match_at(suffix, 0).is_some()
            && re(r"\(\s*(?:s32|int)\s*\)\s*$").search(slice(clean, opening, us), 0).is_some()
        {
            continue;
        }
        if re(&format!(r"\s*\.\s*{number}\b(?!\s*(?:\)\s*)*{MUTATION})")).match_at(suffix, 0).is_none()
            || re(r"(?:\+\+|--)\s*\(*\s*$").search(slice(clean, opening, us), 0).is_some()
        {
            return None;
        }
    }
    Some((init.1, opening, stop))
}

/// `_call_moves(rows, target_move, candidate_move)`: callee -> count.
pub fn call_moves(rows: &[Row], target_move: &str, candidate_move: &str) -> BTreeMap<String, usize> {
    let mut matched: BTreeMap<String, usize> = BTreeMap::new();
    let n = rows.len();
    for i in 0..n.saturating_sub(1) {
        let (target, candidate) = (&rows[i].1, &rows[i].2);
        if target != candidate {
            continue;
        }
        let Some(call) = fm(&format!(r"jal ({IDENT})"), &st(target)) else { continue };
        let mut before: Vec<&Row> = vec![];
        for row in rows[i.saturating_sub(6)..i].iter().rev() {
            if fm(&format!(r"jal ({IDENT})"), &st(&row.1)).is_some() {
                break;
            }
            before.push(row);
        }
        before.push(&rows[i + 1]);
        if before.iter().any(|row| st(&row.1) == target_move && st(&row.2) == candidate_move) {
            *matched.entry(call[1].clone()).or_insert(0) += 1;
        }
    }
    matched
}

fn first_reset(part: &View, word: &Caps, frame: &(Text, Text), init_end: usize, opening: usize, rows: &[Row], macros: &HashSet<Text>) -> Option<Edit> {
    let clean = &part.clean;
    let (owner, fields) = frame;
    let region = slice(clean, init_end, opening);
    let first = re(&format!(r"\s*{}\s*\.\s*({IDENT})\s*=\s*(0\.0[fF])\s*;", st(owner))).match_at(region, 0)?;
    let field = group(region, &first, 1);
    if macros.contains(field) {
        return None;
    }
    if re_m(&format!(r"^[ \t]*(?:volatile\s+)?{}\s+{}\s*;", st(group(clean, word, 3)), st(field))).search(fields, 0).is_none() {
        return None;
    }
    for index in 0..rows.len().saturating_sub(1) {
        let Some(mv) = fm(r"move (\$s[0-7]|\$fp), \$zero", &st(&rows[index].1)) else { continue };
        for r in &rows[index + 1..(index + 5).min(rows.len())] {
            let (Some(expected), Some(actual)) = (store(&st(&r.1)), store(&st(&r.2))) else { continue };
            if expected[1] == mv[1] && actual[1] == "$zero" && actual[2] == expected[2] {
                let (zs, ze) = span(&first, 2);
                return Some((init_end + zs, init_end + ze, tx(&format!("{}.{}", st(group(clean, word, 5)), st(group(clean, word, 4))))));
            }
        }
    }
    None
}

fn zero_calls(part: &View, context: &[char], word: &Caps, param: &[char], frame: &(Text, Text), rows: &[Row], macros: &HashSet<Text>) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let Some((init_end, opening, stop)) = zero_phase(part, word, param, false) else { return vec![] };
    if (1..=5).any(|k| macros.contains(group(clean, word, k))) {
        return vec![];
    }
    let matched = call_moves(rows, "move $a1, $zero", "move $a1, $zero");
    let region = slice(clean, opening, stop);
    let call_re = re_m(&format!(r"^[ \t]*({IDENT})\(\s*{}\s*,\s*(0)\s*\)\s*;", st(param)));
    let mut by_call: Vec<(Text, Vec<Caps>)> = vec![];
    for hit in call_re.find_all(region) {
        let callee = group(region, &hit, 1).to_vec();
        match by_call.iter_mut().find(|(k, _)| *k == callee) {
            Some((_, v)) => v.push(hit),
            None => by_call.push((callee, vec![hit])),
        }
    }
    let mut result: Vec<Vec<Edit>> = vec![];
    for (callee, calls) in &by_call {
        let count = matched.get(&st(callee)).copied().unwrap_or(0);
        if macros.contains(callee) || !(4 <= calls.len() && calls.len() <= 8.min(count)) {
            continue;
        }
        let c = st(callee);
        let kind_re = re(&format!(r"\b{c}\s*\(\s*void\s*\*\s*(?:{IDENT}\s*)?,\s*(s32|int)(?:\s+{IDENT})?\s*\)\s*;"));
        let mut kinds: Vec<Text> = vec![];
        for m in kind_re.find_all(context) {
            let k = group(context, &m, 1).to_vec();
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
        if kinds.len() != 1 || macros.contains(&kinds[0]) {
            continue;
        }
        let replacement = tx(&format!("({}) {}.{}", st(&kinds[0]), st(group(clean, word, 5)), st(group(clean, word, 2))));
        let changes: Vec<Edit> = calls.iter().map(|call| (opening + span(call, 2).0, opening + span(call, 2).1, replacement.clone())).collect();
        result.push(changes.clone());
        if let Some(reset) = first_reset(part, word, frame, init_end, opening, rows, macros) {
            let mut with = changes;
            with.push(reset);
            result.push(with);
        }
    }
    result
}

fn run(source: &[char], name: &[char], rows: &[Row], header: &[char], max_bytes: i64) -> R<Vec<(String, Text)>> {
    if rows.is_empty() || !rows.iter().take(60).any(|r| r.1 != r.2 && r.1.starts_with(&['l', 'w', ' '])) {
        return Ok(vec![]);
    }
    let Some((part, context)) = visible(source, name, header) else { return Ok(vec![]) };
    let clean = &part.clean;
    let macros: HashSet<Text> = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    for read in finditer(&pointer_read(), clean, part.opening + 1, part.end) {
        let offset = integer(group(clean, &read, 3)).ok_or(())?;
        if !spill_reload_witness(rows, offset)? {
            continue;
        }
        let Some((frame, edits)) = pointer_edits(&part, &read, &macros) else { continue };
        let mut result: Vec<(String, Text)> = vec![];
        for word in finditer(&word_float(), clean, part.opening + 1, part.end) {
            for calls in zero_calls(&part, &context, &word, group(clean, &read, 2), &frame, rows, &macros) {
                let mut all = edits.clone();
                all.extend(calls);
                let trial = edit(source, &all);
                let bytes: usize = trial.iter().map(|c| c.len_utf8()).sum();
                if (bytes as i64) <= max_bytes {
                    result.push((FAMILY.to_string(), trial));
                }
            }
        }
        result.truncate(4);
        return Ok(result);
    }
    Ok(vec![])
}

/// `variants(source, name, rows, header='', max_bytes=65536)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char], max_bytes: i64) -> Option<Vec<(String, Text)>> {
    run(source, name, rows, header, max_bytes).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "natural_pointer_spill.variants" => {
            if a.len() != 5 || a.iter().any(|x| *x == "none") {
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
            Some(variants(&text(a[0]), &text(a[1]), &rows, &text(a[3]), int(a[4]) as i64).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))))
        }
        _ => None,
    }
}
