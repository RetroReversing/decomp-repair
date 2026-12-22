//! repeated_run_helper.py: a statement run written out more than once, written once as a `static inline` helper that each
//! place calls. `variants(source, name)` answers `Err(())` (`ni`) where the Python raises (a returned literal `int()`
//! cannot read, such as `-007`).
use super::csource::{find, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, Edit};
use super::switch_arm_return_helpers::{declared, parameters, Entry};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "repeated_run_helper";
const RUNS: usize = 3;
const ORDERED: usize = 3;
const MIN_TEXT: usize = 60;
const WRITE: &str = r"\s*(?:=(?!=)|\+=|-=|\*=|/=|%=|&=|\|=|\^=|<<=|>>=|\+\+|--)";
const SCALAR: &str = r"(?:(?:const|volatile|register|unsigned|signed)\s+)*(?:u8|s8|u16|s16|u32|s32|u64|s64|f32|f64|char|short|int|long|float|double|unsigned|signed)(?:\s+(?:int|char|short|long))*\s*(?:\*[\s*]*)?$";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn skip(text: &[char], mut i: usize) -> usize {
    while i < text.len() && py_isspace(text[i]) {
        i += 1;
    }
    i
}
fn scalar(kind: &[char]) -> bool {
    re(SCALAR).match_at(kind, 0).is_some()
}

fn statement(text: &[char], i: usize, limit: usize) -> Option<usize> {
    if i >= limit {
        return None;
    }
    if text[i] == '{' {
        return close(text, i, '{', '}');
    }
    let word_re = re(r"(if|for|while|switch|do)\b");
    if let Some(word) = word_re.match_at(text, i) {
        let w = st(group(text, &word, 1));
        if w == "do" {
            let body = statement(text, skip(text, word[1].unwrap()), limit)?;
            let tail = re(r"\s*while\s*").match_at(text, body)?;
            let after = close(text, tail[1].unwrap(), '(', ')')?;
            let done = re(r"\s*;").match_at(text, after)?;
            return Some(done[1].unwrap());
        }
        let paren = skip(text, word[1].unwrap());
        if text.get(paren) != Some(&'(') {
            return None;
        }
        let after = close(text, paren, '(', ')')?;
        let mut end = statement(text, skip(text, after), limit);
        if let (Some(e), "if") = (end, w.as_str()) {
            if let Some(other) = re(r"\s*else\b").match_at(text, e) {
                end = statement(text, skip(text, other[1].unwrap()), limit);
            }
        }
        return end;
    }
    let mut depth = 0i64;
    let r = re(r"[(\[{)\]};]");
    for hit in finditer(&r, text, i, limit) {
        let c = text[hit[0].unwrap()];
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
        } else if depth == 0 {
            return hit[1];
        }
    }
    None
}

pub fn blocks(text: &[char], opening: usize, end: usize) -> Vec<Vec<(usize, usize)>> {
    let mut found = vec![];
    let tail = re(r"[=,]\s*$");
    for (k, &c) in slice(text, opening, end).iter().enumerate() {
        if c != '{' {
            continue;
        }
        let brace = opening + k;
        let Some(stop) = close(text, brace, '{', '}') else { continue };
        if tail.search(slice(text, opening, brace), 0).is_some() {
            continue;
        }
        let mut rows = vec![];
        let mut i = skip(text, brace + 1);
        while i + 1 < stop {
            let Some(after) = statement(text, i, stop - 1) else { break };
            rows.push((i, after));
            i = skip(text, after);
        }
        found.push(rows);
    }
    found
}

/// `_returns(text)`: `Ok(None)` when no `return`, `Ok(Some(true))` when each cannot be zero, else `Ok(Some(false))`.
fn returns(text: &[char]) -> R<Option<bool>> {
    let hits = re(r"\breturn\b\s*(?P<value>[^;]*);").find_all(text);
    if hits.is_empty() {
        return Ok(None);
    }
    let literal = cs(r"\(?\s*(-?\s*(?:0x[0-9A-Fa-f]+|\d+))\s*\)?");
    for hit in &hits {
        let value = strip(group(text, hit, 1));
        if let Some(l) = fullmatch(&[&literal], 0, value) {
            let digits: Text = group(value, &l, 1).iter().copied().filter(|&c| c != ' ').collect();
            let (neg, body) = if digits.first() == Some(&'-') { (true, &digits[1..]) } else { (false, &digits[..]) };
            let nonzero = match int0(body) {
                Err(()) => return Err(()),
                Ok(Some(v)) => v != 0 || neg && false,
                Ok(None) => true,
            };
            if nonzero {
                continue;
            }
        }
        if fullmatch(&[&cs(IDENT)], 0, value).is_none() {
            return Ok(Some(false));
        }
        let w = esc(value);
        let guard = re(&format!(r"\bif\s*\(\s*(?:{w}|{w}\s*!=\s*0|\(\s*{w}\s*=(?!=)[^{{}}]*\)\s*!=\s*0)\s*\)\s*{{?\s*$"));
        if guard.search(slice(text, 0, hit[0].unwrap()), 0).is_none() {
            return Ok(Some(false));
        }
    }
    Ok(Some(true))
}

fn loop_bodies(clean: &[char], opening: usize, end: usize, at: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for hit in re(r"\b(?:for|while|do)\b").find_all(slice(clean, opening, end)) {
        let start = opening + hit[0].unwrap();
        if let Some(stop) = statement(clean, start, end) {
            if start < at && at < stop {
                out.push((start, stop));
            }
        }
    }
    out
}

fn dead_after(clean: &[char], opening: usize, end: usize, word: &[char], places: &[(usize, usize)]) -> bool {
    let w = esc(word);
    let region = slice(clean, opening, end);
    if re(&format!(r"(?&)\s*{w}\b")).search(region, 0).is_some() {
        return false;
    }
    let mention = re(&format!(r"(?<![\w.>]){w}\b"));
    let outside: Vec<(usize, usize)> = mention
        .find_all(region)
        .iter()
        .map(|h| (opening + h[0].unwrap(), opening + h[1].unwrap()))
        .filter(|&(a, _)| !places.iter().any(|&(pa, pb)| pa <= a && a < pb))
        .collect();
    let declared_re = re(&format!(r"\b{w}\s*;"));
    let assign = re(r"\s*=(?!=)");
    for &(start, stop) in places {
        let Some(first) = mention.search(slice(clean, start, stop), 0) else { return false };
        if assign.match_at(clean, start + first[1].unwrap()).is_none() {
            return false;
        }
        let mut later: Vec<(usize, usize)> = outside.iter().filter(|&&(a, _)| a >= stop).cloned().collect();
        for (loop_start, _) in loop_bodies(clean, opening, end, start) {
            let more: Vec<(usize, usize)> = outside.iter().filter(|&&(a, _)| loop_start <= a && a < start).cloned().take(1).collect();
            later.extend(more);
        }
        let originals = later.iter().filter(|&&(x, _)| x >= stop).count();
        let mut check: Vec<(usize, usize)> = later.iter().take(1).cloned().collect();
        check.extend(later.iter().skip(originals).cloned());
        for (a, b) in check {
            if !(assign.match_at(clean, b).is_some() || declared_re.match_at(clean, a).is_some()) {
                return false;
            }
        }
    }
    true
}

fn declaration(kind: &str, word: &str) -> String {
    format!("{kind}{}{word}", if kind.ends_with('*') { "" } else { " " })
}
fn pointer(kind: &str) -> String {
    format!("{kind}{}", if kind.ends_with('*') { "*" } else { " *" })
}

fn permutations(items: &[Text]) -> Vec<Vec<Text>> {
    if items.is_empty() {
        return vec![vec![]];
    }
    let mut out = vec![];
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let head = rest.remove(i);
        for mut p in permutations(&rest) {
            p.insert(0, head.clone());
            out.push(p);
        }
    }
    out
}

fn lstrip_len(t: &[char]) -> usize {
    t.iter().take_while(|&&c| py_isspace(c)).count()
}

#[allow(clippy::too_many_arguments)]
pub fn variants_for(
    source: &[char],
    name: &[char],
    clean: &[char],
    span: (usize, usize),
    part: &View,
    places: &[(usize, usize)],
    params: &[(Text, Text)],
    locals_: &BTreeMap<Text, Vec<Entry>>,
    kind: &str,
) -> R<Vec<Text>> {
    let (start, stop) = places[0];
    let text = slice(clean, start, stop);
    if re(r"\b(?:goto|case|default|static|break|continue)\b").search(text, 0).is_some()
        || re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)")).search(text, 0).is_some()
        || !declared(text).is_empty()
    {
        return Ok(vec![]);
    }
    let status = returns(text)?;
    if status == Some(false) || (status == Some(true) && (kind.is_empty() || kind == "void" || kind.contains('*'))) {
        return Ok(vec![]);
    }
    let param = |w: &Text| params.iter().find(|p| &p.0 == w).map(|p| p.1.clone());
    let mut used: Vec<Text> = vec![];
    for hit in re(&format!(r"(?<![\w.])(?<!->){IDENT}")).find_all(text) {
        let w = group(text, &hit, 0).to_vec();
        if !used.contains(&w) && (param(&w).is_some() || locals_.contains_key(&w)) {
            used.push(w);
        }
    }
    let (mut moved, mut passed): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    let (mut pointers, mut arrays): (BTreeSet<Text>, BTreeSet<Text>) = (BTreeSet::new(), BTreeSet::new());
    let mut returned: Vec<Text> = vec![];
    for m in re(&format!(r"\breturn\s+({IDENT})\s*;")).find_all(text) {
        let w = group(text, &m, 1).to_vec();
        if !returned.contains(&w) {
            returned.push(w);
        }
    }
    let types_of = |w: &Text| -> Option<Text> {
        match param(w) {
            Some(t) if !t.is_empty() => Some(t),
            _ => locals_.get(w).and_then(|e| e.first()).map(|e| e.0.clone()),
        }
    };
    for word in &used {
        let entries = locals_.get(word);
        if let Some(e) = entries {
            if e.len() != 1 || !e[0].3 {
                return Ok(vec![]);
            }
        }
        let Some(type_) = types_of(word) else { return Err(()) };
        let w = esc(word);
        let array = entries.is_some_and(|e| re(&format!(r"[^;=\[(]*?\b{w}\s*\[")).match_at(clean, part.opening + e[0].1).is_some());
        let written = re(&format!(r"(?<![\w.>]){w}\b(?:\s*\[[^\]]*\]|\s*\.\s*{IDENT})*{WRITE}")).search(text, 0).is_some()
            || re(&format!(r"(?:\+\+|--)\s*{w}\b")).search(text, 0).is_some();
        let address = re(&format!(r"(?<![&\w\])])\s*(?&)\s*{w}\b")).search(text, 0).is_some();
        let member = re(&format!(r"(?<![\w.>]){w}\b\s*\.")).search(text, 0).is_some();
        if array {
            if address || re(&format!(r"\bsizeof\s*\(\s*{w}\b")).search(text, 0).is_some() {
                return Ok(vec![]);
            }
            arrays.insert(word.clone());
        } else if entries.is_some() && scalar(&type_) && !address && !member && dead_after(clean, part.opening, part.end, word, places) {
            moved.push(word.clone());
            continue;
        } else if written || address || member || (entries.is_some() && !scalar(&type_) && type_.last() != Some(&'*')) {
            pointers.insert(word.clone());
        }
        passed.push(word.clone());
    }
    if returned.iter().any(|r| !moved.contains(r)) {
        return Ok(vec![]);
    }
    let mut types: HashMap<Text, String> = HashMap::new();
    for w in &used {
        types.insert(w.clone(), st(&types_of(w).ok_or(())?));
    }
    let n_s = st(name);
    let (mut helper, mut n) = (format!("{n_s}_step"), 2);
    while re(&format!(r"\b{helper}\b")).search(source, 0).is_some() {
        helper = format!("{n_s}_step_{n}");
        n += 1;
    }
    let mut body: Text = slice(source, start, stop).to_vec();
    if !pointers.is_empty() {
        let words: Vec<String> = pointers.iter().map(|p| st(p)).collect();
        let r = re(&format!(
            r"(?P<amp>(?<![&\w\])])&\s*)?(?<![\w.])(?<!->)\b(?P<word>{})\b(?P<dot>\s*\.(?!\.))?",
            words.join("|")
        ));
        let (ai, wi, di) = (r.names["amp"], r.names["word"], r.names["dot"]);
        let mut out = vec![];
        let mut at = 0;
        for m in r.find_all(&body) {
            out.extend_from_slice(&body[at..m[0].unwrap()]);
            let word = &body[m[2 * wi].unwrap()..m[2 * wi + 1].unwrap()];
            let (amp, dot) = (m[2 * ai].is_some(), m[2 * di].is_some());
            if amp && !dot {
                out.extend_from_slice(word);
            } else if dot {
                if amp {
                    out.extend_from_slice(&body[m[2 * ai].unwrap()..m[2 * ai + 1].unwrap()]);
                }
                out.extend_from_slice(word);
                out.extend(cs("->"));
            } else {
                out.extend(cs(&format!("(*{})", st(word))));
            }
            at = m[1].unwrap();
        }
        out.extend_from_slice(&body[at..]);
        body = out;
    }
    let lines: Vec<&[char]> = body.split(|&c| c == '\n').collect();
    let indent = lines.iter().skip(1).filter(|l| !strip(l).is_empty()).map(|l| l.len() - l.len().min(l.len()) + lstrip_len(l)).min().unwrap_or(0);
    let mut written_body: Vec<String> = moved.iter().map(|w| format!("  {};", declaration(&types[w], &st(w)))).collect();
    written_body.push(format!("  {}", st(strip(lines[0]))));
    for l in lines.iter().skip(1) {
        written_body.push(if strip(l).is_empty() { String::new() } else { format!("  {}", st(&l[indent.min(l.len())..])) });
    }
    if status == Some(true) {
        written_body.push("  return 0;".to_string());
    }
    let status = status == Some(true);
    let mut result: Option<String> = if returned.len() == 1 { Some(st(&returned[0])) } else { None };
    let mut declare: Vec<Edit> = vec![];
    if status && result.is_none() {
        let r = format!("{n_s}_status");
        declare.push((part.opening + 1, part.opening + 1, cs(&format!("\n    {kind} {r};"))));
        result = Some(r);
    }
    let first: Vec<Text> = params.iter().map(|p| p.0.clone()).filter(|w| passed.contains(w)).collect();
    let mut rest: Vec<Text> = passed.iter().filter(|w| param(w).is_none()).cloned().collect();
    rest.sort_by_key(|w| locals_[w][0].1);
    let arrangements: Vec<Vec<Text>> = if rest.len() <= ORDERED {
        permutations(&rest)
    } else {
        vec![rest.clone(), passed.iter().filter(|w| rest.contains(w)).cloned().collect()]
    };
    let mut orders: Vec<Vec<Text>> = arrangements
        .into_iter()
        .map(|a| {
            let mut o = first.clone();
            o.extend(a);
            o
        })
        .collect();
    orders.push(passed.clone());
    let mut children: Vec<Text> = vec![];
    for order in orders {
        let sig: Vec<String> = order
            .iter()
            .map(|w| {
                let t = &types[w];
                declaration(&if pointers.contains(w) || arrays.contains(w) { pointer(t) } else { t.clone() }, &st(w))
            })
            .collect();
        let signature = if sig.is_empty() { "void".to_string() } else { sig.join(", ") };
        let arguments: Vec<String> = order.iter().map(|w| format!("{}{}", if pointers.contains(w) { "&" } else { "" }, st(w))).collect();
        let definition = format!(
            "static inline {} {helper}({signature})\n{{\n{}\n}}\n\n",
            if status { kind } else { "void" },
            written_body.join("\n")
        );
        let call = format!("{helper}({})", arguments.join(", "));
        let mut edits: Vec<Edit> = vec![(span.0, span.0, cs(&definition))];
        edits.extend(declare.iter().cloned());
        for &(a, b) in places {
            let line = source[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let gap = &source[line..a];
            let pad = if strip(gap).is_empty() { st(gap) } else { String::new() };
            let new = if status {
                let r = result.as_ref().unwrap();
                format!("if (({r} = {call}) != 0) {{\n{pad}    return {r};\n{pad}}}")
            } else {
                format!("{call};")
            };
            edits.push((a, b, cs(&new)));
        }
        for word in &moved {
            let mut kept: Text = slice(clean, part.opening, part.end).to_vec();
            for &(a, b) in places {
                let (x, y) = (a - part.opening, b - part.opening);
                let mut k = kept[..x.min(kept.len())].to_vec();
                k.extend(std::iter::repeat(' ').take(b - a));
                k.extend_from_slice(slice_from(&kept, y));
                kept = k;
            }
            if Some(st(word)) != result && re(&format!(r"\b{}\b", esc(word))).find_all(&kept).len() == 1 {
                let ent = &locals_[word][0];
                let (low, high) = (part.opening + ent.1, part.opening + ent.2);
                let line = source[..low].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let finish: isize = source[high.min(source.len())..].iter().position(|&c| c == '\n').map_or(-1, |p| (p + high) as isize);
                let tail: &[char] = if finish >= 0 { slice(source, high, finish as usize) } else { slice(source, high, source.len().saturating_sub(1)) };
                if strip(slice(source, line, low)).is_empty() && strip(tail).is_empty() {
                    edits.push((line, (finish + 1) as usize, vec![]));
                } else {
                    edits.push((low, high, vec![]));
                }
            }
        }
        let child = edit(source, &edits);
        if !children.contains(&child) {
            children.push(child);
        }
    }
    Ok(children)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let head_re = re(&format!(r"\b{}\s*\(", esc(name)));
    let Some(head) = head_re.search(slice(clean, span.0, part.opening), 0) else { return Ok(vec![]) };
    let prefix: String = slice(clean, span.0, span.0 + head[0].unwrap()).iter().collect::<String>().replace('*', " * ");
    let mut words: Vec<&str> = vec![];
    let mut cur = String::new();
    let mut pieces: Vec<String> = vec![];
    for c in prefix.chars() {
        if py_isspace(c) {
            if !cur.is_empty() {
                pieces.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        pieces.push(cur);
    }
    for p in &pieces {
        if !["static", "inline", "extern"].contains(&p.as_str()) {
            words.push(p);
        }
    }
    let kind = words.join(" ");
    let params = parameters(clean, span.0, part.opening, name);
    let locals_ = declared(slice(clean, part.opening, part.end));
    // `_runs`: the longest repeated runs first, each as its places
    let all_blocks = blocks(clean, part.opening, part.end);
    // Each line without its spaces, as a number: a run is then a slice of its block's numbers, borrowed. Copying the text of every run
    // of every length cost the block's length cubed in memory.
    let mut ids: HashMap<Text, usize> = HashMap::new();
    let mut lengths: Vec<usize> = vec![];
    let keys: Vec<Vec<usize>> = all_blocks
        .iter()
        .map(|rows| {
            rows.iter()
                .map(|&(a, b)| {
                    let line: Text = slice(source, a, b).iter().copied().filter(|&c| !py_isspace(c)).collect();
                    let (length, next) = (line.len(), ids.len());
                    let id = *ids.entry(line).or_insert(next);
                    if id == lengths.len() {
                        lengths.push(length);
                    }
                    id
                })
                .collect()
        })
        .collect();
    let mut index: HashMap<&[usize], usize> = HashMap::new();
    let mut seen: Vec<(usize, Vec<(usize, usize)>)> = vec![]; // (characters, places)
    for (n, rows) in all_blocks.iter().enumerate() {
        for low in 0..rows.len() {
            let mut length = keys[n].get(low).map_or(0, |&id| lengths[id]);
            for high in low + 2..=rows.len() {
                length += lengths[keys[n][high - 1]];
                if length >= MIN_TEXT {
                    let place = (rows[low].0, rows[high - 1].1);
                    match index.get(&keys[n][low..high]) {
                        Some(&i) => seen[i].1.push(place),
                        None => {
                            index.insert(&keys[n][low..high], seen.len());
                            seen.push((length, vec![place]));
                        }
                    }
                }
            }
        }
    }
    let mut ordered: Vec<&(usize, Vec<(usize, usize)>)> = seen.iter().collect();
    ordered.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut chosen: Vec<Vec<(usize, usize)>> = vec![];
    let mut results: Vec<(String, Text)> = vec![];
    let mut offered = 0;
    for (_, places) in ordered {
        let mut sorted = places.clone();
        sorted.sort();
        let mut apart: Vec<(usize, usize)> = vec![];
        for (s, e) in sorted {
            if apart.last().map_or(true, |l| s >= l.1) {
                apart.push((s, e));
            }
        }
        if apart.len() < 2 || chosen.iter().any(|other| apart.iter().all(|&(a, b)| other.iter().any(|&(c, d)| a >= c && b <= d))) {
            continue;
        }
        let made = variants_for(source, name, clean, span, &part, &apart, &params, &locals_, &kind)?;
        chosen.push(apart);
        offered += !made.is_empty() as usize;
        results.extend(made.into_iter().map(|c| (FAMILY.to_string(), c)));
        if offered == RUNS {
            break;
        }
    }
    Ok(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_run_helper.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a long run of repeated lines has about half of lines squared repeated runs: the index borrows each instead of copying its text
    #[test]
    fn a_long_repetitive_body_is_indexed_without_copying_its_runs() {
        let source = format!("void f(S *a, s32 b) {{\n{}}}\n", "    a->y = b + 1;\n    g(a, b, 3);\n".repeat(200));
        let chars = |t: &str| t.chars().collect::<Text>();
        assert!(variants(&chars(&source), &chars("f")).is_ok());
    }
}
