//! clamp_store_helper.py: a repeated "compute one value from another with branches, then store it" run written as an inline
//! helper, and a two-dimensional pointer table read with a constant column written flat. `variants` answers `Err(())` (`ni`)
//! where the Python would raise or use integers beyond 128 bits (a huge array bound or row number, a non-ASCII digit).
use super::csource::{blank, strip};
use super::pattern_repairs::{close, finditer, group, lstrip, py_int, re, re_m, slice, slice_from};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const HELPER: &str = "clamp_store_helper";
const FLAT: &str = "flat_pair_member";
const BOTH: &str = "clamp_store_helper_flat";
const GROUPS: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPE: &str = r"(?:u8|s8|u16|s16|u32|s32|u64|s64|f32|f64|char|short|int|long|float|double|(?:unsigned|signed)(?: (?:char|short|int|long))?)";
const NUMBERS: &str = r"\b(?:0[xX][0-9A-Fa-f]+|\d+\.?\d*)[uUlLfF]*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn named(r: &Regex, caps: &[Option<usize>], n: &str) -> Option<(usize, usize)> {
    let i = *r.names.get(n)?;
    Some((caps[2 * i]?, caps[2 * i + 1]?))
}
fn lit(t: &[char], p: &str, to: &str) -> Text {
    super::csource::sub(&re(p), t, &cs(to))
}
fn words(t: &[char]) -> BTreeSet<Text> {
    re(&format!(r"\b{IDENT}\b")).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}
fn word_list(t: &[char]) -> Vec<Text> {
    re(&format!(r"\b{IDENT}\b")).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}
fn keywords() -> BTreeSet<Text> {
    [cs("if"), cs("else")].into_iter().collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_body`: `(clean, line start of the function, its opening brace, the end of its body)`.
fn body_of(source: &[char], name: &[char]) -> Option<(Text, usize, usize, usize)> {
    let clean = blank(source);
    let head = re_m(&format!(r"^[A-Za-z_][\w \t\*]*?\b{}\s*\([^;{{]*\)\s*\{{", esc(name))).search(&clean, 0)?;
    let brace = head[1].unwrap() - 1;
    let end = close(&clean, brace, '{', '}')?;
    Some((clean, head[0].unwrap(), brace, end))
}

fn if_end(clean: &[char], at: usize) -> Option<usize> {
    let mut here = at;
    loop {
        let paren = (here..clean.len()).find(|&i| clean[i] == '(')?;
        let after = close(clean, paren, '(', ')')?;
        let block = re(r"\s*\{").match_at(clean, after)?;
        let end = close(clean, block[1].unwrap() - 1, '{', '}')?;
        let Some(other) = re(r"\s*else\b\s*").match_at(clean, end) else { return Some(end) };
        let o = other[1].unwrap();
        if clean[o..].starts_with(&['i', 'f']) {
            here = o;
            continue;
        }
        if clean.get(o) != Some(&'{') {
            return None;
        }
        return close(clean, o, '{', '}');
    }
}

fn local_of(text: &[char], pattern_tail: &str, name: &[char]) -> Option<Text> {
    let found: Vec<Text> = re_m(&format!(r"^[ \t]*({TYPE}){pattern_tail}")).find_all(text).iter().map(|m| group(text, m, 1).to_vec()).collect();
    let _ = name;
    let set: BTreeSet<&Text> = found.iter().collect();
    if !found.is_empty() && set.len() == 1 { Some(found[0].clone()) } else { None }
}
/// `_local(text, name)`.
fn local(text: &[char], name: &[char]) -> Option<Text> {
    local_of(text, &format!(r"\s+{}\s*;", esc(name)), name)
}
/// `_pointee(text, name)`.
fn pointee(text: &[char], name: &[char]) -> Option<Text> {
    local_of(text, &format!(r"\s*\*\s*{}\s*;", esc(name)), name)
}

fn stored_type(clean: &[char], lv: &[char]) -> Option<Text> {
    let mut bare = lv.to_vec();
    let sub_re = re(r"\[[^\[\]]*\]");
    loop {
        let shorter = super::csource::sub(&sub_re, &bare, &[]);
        if shorter == bare {
            break;
        }
        bare = shorter;
    }
    let deref = bare.first() == Some(&'*');
    let path: Text = strip(if deref { &bare[1..] } else { &bare }).to_vec();
    if super::wave3_m_util::fullmatch(&[&cs(&format!(r"{IDENT}(?:\s*(?:\.|->)\s*{IDENT})*"))], 0, &path).is_none() {
        return None;
    }
    let last = word_list(&path).pop()?;
    let subscripts = lv.iter().filter(|&&c| c == '[').count();
    let r = re(&format!(r"\b({TYPE})(\s*\*\s*|\s+){}((?:\s*\[[^\]\n]*\])*)\s*;", esc(&last)));
    let mut kinds: Vec<Text> = vec![];
    for m in r.find_all(clean) {
        let (kind, star, dims) = (group(clean, &m, 1).to_vec(), group(clean, &m, 2), group(clean, &m, 3));
        let pointer = star.contains(&'*');
        let count = dims.iter().filter(|&&c| c == '[').count();
        if (deref && pointer && count == subscripts) || (!deref && !pointer && count == subscripts) {
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        } else {
            return None;
        }
    }
    if kinds.len() == 1 { kinds.pop() } else { None }
}

fn pure_value(text: &[char], v: &[char], x: &[char]) -> bool {
    let stripped = lit(text, NUMBERS, " ");
    let mut allowed = keywords();
    allowed.insert(v.to_vec());
    allowed.insert(x.to_vec());
    words(&stripped).is_subset(&allowed) && re(r"\+\+|--|&(?!&)").search(text, 0).is_none()
}

fn ladder_reads(ladder: &[char], v: &[char]) -> Option<Text> {
    let stripped = lit(ladder, NUMBERS, " ");
    let mut found = words(&stripped);
    for k in keywords() {
        found.remove(&k);
    }
    found.remove(v);
    if found.len() != 1 {
        return None;
    }
    let x = found.into_iter().next().unwrap();
    if !pure_value(ladder, v, &x) {
        return None;
    }
    let tail = re(&format!(r"(?<![\w.>]){}\s*$", esc(v)));
    for hit in re(r"(?<![=!<>+\-*/%&|^])=(?!=)").find_all(ladder) {
        if tail.search(slice(ladder, 0, hit[0].unwrap()), 0).is_none() {
            return None;
        }
    }
    Some(x)
}

#[derive(Clone)]
struct Run {
    start: usize,
    end: usize,
    indent: Text,
    v: Text,
    x: Text,
    lv: Text,
    source: Option<Text>,
    pointer: Option<(Text, Text)>,
    ladder: Text,
    v_type: Text,
    x_type: Text,
    out_type: Text,
    address: Text,
    value: Text,
}

fn runs_of(source: &[char], clean: &[char], brace: usize, end: usize) -> Vec<Run> {
    let mut found = vec![];
    let mut last = brace;
    let mut candidates: Vec<(usize, usize, Text, Option<Text>)> = vec![];
    let if_re = re_m(r"^(?P<indent>[ \t]*)if\s*\(");
    for hit in finditer(&if_re, clean, brace, end) {
        let (a, b) = named(&if_re, &hit, "indent").unwrap();
        if let Some(stop) = if_end(clean, b) {
            candidates.push((b, stop, clean[a..b].to_vec(), None));
        }
    }
    let ternary = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<v>{IDENT})\s*=(?!=)[^;{{}}]*\?[^;{{}}]*;"));
    for hit in finditer(&ternary, clean, brace, end) {
        let (a, b) = named(&ternary, &hit, "indent").unwrap();
        let (va, vb) = named(&ternary, &hit, "v").unwrap();
        candidates.push((b, hit[1].unwrap(), clean[a..b].to_vec(), Some(clean[va..vb].to_vec())));
    }
    candidates.sort_by_key(|c| c.0);
    let store_re = re(&format!(r"\s*(?P<lv>[^;{{}}=]+?)\s*=(?!=)\s*(?P<v>{IDENT})\s*;"));
    let set_re = re(&format!(r"(?<![\w.>])(?P<name>{IDENT})\s*=(?!=)\s*(?P<value>[^;{{}}]+);\s*$"));
    for (start, stop, indent, ternary_v) in candidates {
        if start < last {
            continue;
        }
        let Some(store) = store_re.match_at(clean, stop) else { continue };
        let is_ternary = ternary_v.is_some();
        let (va, vb) = named(&store_re, &store, "v").unwrap();
        let v = clean[va..vb].to_vec();
        let ladder = slice(clean, start, stop);
        if re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(&v))).search(ladder, 0).is_none() {
            continue;
        }
        if is_ternary && !ladder.starts_with(&v) {
            continue;
        }
        let Some(x) = ladder_reads(ladder, &v) else { continue };
        let (la, lb) = named(&store_re, &store, "lv").unwrap();
        let lv = strip(&source[la..lb]).to_vec();
        let mut begin = start;
        let mut pointer: Option<(Text, Text)> = None;
        let mut source_value: Option<Text> = None;
        for _ in 0..2 {
            let from = brace.max(begin.saturating_sub(400));
            let Some(before) = set_re.search(&clean[..begin], from) else { break };
            let (na, nb) = named(&set_re, &before, "name").unwrap();
            let (xa, xb) = named(&set_re, &before, "value").unwrap();
            let name = source[na..nb].to_vec();
            let value = strip(&source[xa..xb]).to_vec();
            if name == x && source_value.is_none() {
                source_value = Some(value);
            } else if pointer.is_none() && lv == cat(&[&cs("*"), &name]) {
                pointer = Some((name, value));
            } else {
                break;
            }
            begin = na;
        }
        found.push(Run {
            start: begin,
            end: store[1].unwrap(),
            indent,
            v,
            x,
            lv,
            source: source_value,
            pointer,
            ladder: slice(source, start, stop).to_vec(),
            v_type: vec![],
            x_type: vec![],
            out_type: vec![],
            address: vec![],
            value: vec![],
        });
        last = store[1].unwrap();
    }
    found
}

fn address_of(lv: &[char]) -> Text {
    if lv.first() == Some(&'*') {
        strip(&lv[1..]).to_vec()
    } else {
        cat(&[&cs("&"), lv])
    }
}

fn typed(text: &[char], clean: &[char], run: &Run) -> Option<Run> {
    let v_type = local(text, &run.v)?;
    let x_type = local(text, &run.x)?;
    let (out_type, address) = match &run.pointer {
        Some((n, value)) => (pointee(text, n)?, value.clone()),
        None => (stored_type(clean, &run.lv)?, address_of(&run.lv)),
    };
    let value = run.source.clone().unwrap_or_else(|| run.x.clone());
    let mut names: BTreeSet<Text> = [run.v.clone(), run.x.clone()].into_iter().collect();
    if let Some((n, _)) = &run.pointer {
        names.insert(n.clone());
    }
    let second: Text = if run.source.is_some() { value.clone() } else { vec![] };
    for argument in [&address, &second] {
        if re(&format!(r"\b{IDENT}\s*\(")).search(argument, 0).is_some()
            || re(r"\+\+|--").search(argument, 0).is_some()
            || words(argument).iter().any(|w| names.contains(w))
        {
            return None;
        }
    }
    Some(Run { v_type, x_type, out_type, address, value, ..run.clone() })
}

fn only_in_runs(clean: &[char], brace: usize, end: usize, name: &[char], runs: &[Run]) -> bool {
    let declared = re_m(&format!(r"^[ \t]*{TYPE}(?:\s+|\s*\*\s*){}\s*;", esc(name)));
    let mut spans: Vec<(usize, usize)> = runs.iter().map(|r| (r.start, r.end)).collect();
    spans.extend(finditer(&declared, clean, brace, end).iter().map(|m| (m[0].unwrap(), m[1].unwrap())));
    for hit in re(&format!(r"(?<![\w.])(?<!->){}\b", esc(name))).find_all(slice(clean, 0, end)) {
        let s = hit[0].unwrap();
        if s < brace {
            continue;
        }
        if !spans.iter().any(|&(a, b)| a <= s && s < b) {
            return false;
        }
    }
    true
}

type Key = (Text, Text, Text, Text, Text, Text);
fn key_of(run: &Run) -> Key {
    let squashed: Text = run.ladder.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    (squashed, run.v.clone(), run.x.clone(), run.v_type.clone(), run.x_type.clone(), run.out_type.clone())
}

fn helper(name: &[char], number: usize, run: &Run) -> (String, Text) {
    let out = format!("{}_clampStore{}", st(name), if number == 0 { String::new() } else { number.to_string() });
    let ladder = run.ladder.clone();
    let lines: Vec<&[char]> = ladder.split(|&c| c == '\n').collect();
    let mut body_lines: Vec<String> = vec![format!("    {}", st(lines[0]))];
    for line in &lines[1..] {
        let rest: Text = if line.starts_with(&run.indent) { line[run.indent.len()..].to_vec() } else { lstrip(line).to_vec() };
        body_lines.push(format!("    {}", st(&rest)));
    }
    let text = format!(
        "static __inline__ void {out}({} *out, {} {}) {{\n    {} {};\n\n{}\n    *out = {};\n}}\n\n",
        st(&run.out_type), st(&run.x_type), st(&run.x), st(&run.v_type), st(&run.v), body_lines.join("\n"), st(&run.v)
    );
    (out, cs(&text))
}

fn apply_edits(source: &[char], mut edits: Vec<(usize, usize, Text)>) -> Text {
    edits.sort();
    let mut new = source.to_vec();
    for (start, stop, text) in edits.into_iter().rev() {
        new = cat(&[slice(&new, 0, start), &text, slice_from(&new, stop)]);
    }
    new
}

fn apply(source: &[char], name: &[char], at: usize, groups: &[&Vec<Run>]) -> Text {
    let (mut edits, mut helpers): (Vec<(usize, usize, Text)>, Text) = (vec![], vec![]);
    for (number, group) in groups.iter().enumerate() {
        let (out, text) = helper(name, number, &group[0]);
        helpers.extend(text);
        for run in group.iter() {
            edits.push((run.start, run.end, cs(&format!("{out}({}, {});", st(&run.address), st(&run.value)))));
        }
    }
    let new = apply_edits(source, edits);
    let mut names: BTreeSet<Text> = BTreeSet::new();
    for g in groups {
        for r in g.iter() {
            names.insert(r.v.clone());
            names.insert(r.x.clone());
            if let Some((n, _)) = &r.pointer {
                names.insert(n.clone());
            }
        }
    }
    let head = slice(&new, 0, at).to_vec();
    let mut body = slice_from(&new, at).to_vec();
    for local in &names {
        let count = re(&format!(r"(?<![\w.])(?<!->){}\b", esc(local))).find_all(&blank(&body)).len();
        if count == 1 {
            body = super::wave3_m_util::sub(&re_m(&format!(r"^[ \t]*{TYPE}(?:\s+|\s*\*\s*){}\s*;\n", esc(local))), &[], &body, 1);
        }
    }
    cat(&[&head, &helpers, &body])
}

fn helper_children(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((clean, at, brace, end)) = body_of(source, name) else { return vec![] };
    let runs: Vec<Run> = runs_of(source, &clean, brace, end).iter().filter_map(|r| typed(source, &clean, r)).collect();
    let mut groups: Vec<(Key, Vec<Run>)> = vec![];
    for run in &runs {
        let key = key_of(run);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some(g) => g.1.push(run.clone()),
            None => groups.push((key, vec![run.clone()])),
        }
    }
    let mut usable: Vec<&Vec<Run>> = vec![];
    for (_, group) in &groups {
        let mut names: Vec<Text> = vec![group[0].v.clone()];
        if group.iter().any(|r| r.source.is_some()) {
            if !group.iter().all(|r| r.source.is_some()) {
                continue;
            }
            names.push(group[0].x.clone());
        }
        names.extend(group.iter().filter_map(|r| r.pointer.as_ref().map(|p| p.0.clone())));
        if names.iter().all(|l| only_in_runs(&clean, brace, end, l, &runs)) {
            usable.push(group);
        }
    }
    usable.truncate(GROUPS);
    if usable.len() > 1 {
        let mut out: Vec<Text> = usable.iter().map(|g| apply(source, name, at, &[g])).collect();
        out.push(apply(source, name, at, &usable));
        return out;
    }
    if usable.is_empty() { vec![] } else { vec![apply(source, name, at, &usable)] }
}

fn flat(source: &[char]) -> R<Option<Text>> {
    let clean = blank(source);
    let pair = re_m(&format!(
        r"^[ \t]*(?!return\b)(?:{TYPE}|{IDENT})\s*\*\s*(?P<name>{IDENT})\s*\[(?P<a>\d+)\]\s*\[(?P<b>\d+)\]\s*;|\{{\s*(?:{TYPE})\s*\*\s*(?P<name2>{IDENT})\s*\[(?P<a2>\d+)\]\s*\[(?P<b2>\d+)\]\s*;"
    ));
    for declared in pair.find_all(&clean) {
        let (key, suffix) = if named(&pair, &declared, "name").is_some() { ("name", "") } else { ("name2", "2") };
        let (ns, ne) = named(&pair, &declared, key).unwrap();
        let pair_name = clean[ns..ne].to_vec();
        let (as_, ae) = named(&pair, &declared, &format!("a{suffix}")).unwrap();
        let (bs, be) = named(&pair, &declared, &format!("b{suffix}")).unwrap();
        let rows = py_int(&clean[as_..ae], 10).ok_or(())?;
        let columns = py_int(&clean[bs..be], 10).ok_or(())?;
        if columns < 2 {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut bad = false;
        for hit in re(&format!(r"\b{}\b", st(&pair_name))).find_all(&clean) {
            if hit[0].unwrap() == ns {
                continue;
            }
            let first = re(r"\s*\[").match_at(&clean, hit[1].unwrap());
            let stop = first.as_ref().and_then(|f| close(&clean, f[1].unwrap() - 1, '[', ']'));
            let second = stop.and_then(|s| re(r"\s*\[\s*(\d+)\s*\]").match_at(&clean, s));
            let Some(second) = second else {
                bad = true;
                break;
            };
            let column = py_int(group(&clean, &second, 1), 10).ok_or(())?;
            if column >= columns {
                bad = true;
                break;
            }
            let (first, stop) = (first.unwrap(), stop.unwrap());
            let mut row = strip(slice(source, first[1].unwrap(), stop - 1)).to_vec();
            let index: String = if !row.is_empty() && row.iter().all(|c| c.is_ascii_digit()) {
                let n = py_int(&row, 10).ok_or(())?;
                n.checked_mul(columns).and_then(|x| x.checked_add(column)).ok_or(())?.to_string()
            } else {
                if row.iter().any(|c| !c.is_ascii() && c.is_numeric()) {
                    return Err(());
                }
                if super::wave3_m_util::fullmatch(&[&cs(&format!(r"{IDENT}(?:(?:\.|->){IDENT})*"))], 0, &row).is_none() {
                    row = cat(&[&cs("("), &row, &cs(")")]);
                }
                format!("{} * {columns}{}", st(&row), if column != 0 { format!(" + {column}") } else { String::new() })
            };
            edits.push((first[1].unwrap() - 1, second[1].unwrap(), cs(&format!("[{index}]"))));
        }
        if bad || edits.is_empty() {
            continue;
        }
        edits.push((as_ - 1, be + 1, cs(&format!("[{}]", rows.checked_mul(columns).ok_or(())?))));
        return Ok(Some(apply_edits(source, edits)));
    }
    Ok(None)
}

pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = helper_children(source, name).into_iter().map(|c| (HELPER.to_string(), c)).collect();
    if let Some(flat) = flat(source)? {
        let mut both = helper_children(&flat, name);
        if let Some(last) = both.pop() {
            out.push((BOTH.to_string(), last));
        }
        out.push((FLAT.to_string(), flat));
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_store_helper.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
