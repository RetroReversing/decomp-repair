//! native_setup_call_zeros.py: restore literal call arguments once a native float setup carries the saved zero.
//! `variants(source, name, rows, header='', max_bytes=65536)`; `rows` are `(mark, target, candidate)` triples.
//! Complete for every argument (nothing here raises in Python); `dispatch` answers `ni` only for a malformed wire form.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, View, IDENT};
use super::natural_pointer_spill::{word_float, MUTATION};
use super::operand_lifetime_repairs::{escaped, visible};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span, Edit};
use std::collections::{BTreeMap, HashSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Row = (Text, Text, Text);

const FAMILY: &str = "native_setup_call_zeros";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn tx(s: &str) -> Text {
    s.chars().collect()
}

/// `pattern.fullmatch(text)` as capture strings (empty for a group that did not take part).
fn fm(pattern: &str, text: &[char]) -> Option<Vec<String>> {
    let m = re(&format!(r"(?:{pattern})\Z")).match_at(text, 0)?;
    Some((0..m.len() / 2).map(|k| match (m[2 * k], m[2 * k + 1]) { (Some(a), Some(b)) => st(&text[a..b]), _ => String::new() }).collect())
}

/// `_witnesses(rows)`: (callee, saved register) pairs seen exactly twice.
fn witnesses(rows: &[Row]) -> Vec<(String, String)> {
    let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    for i in 0..rows.len().saturating_sub(1) {
        let (target, candidate) = (&rows[i].1, &rows[i].2);
        if target != candidate {
            continue;
        }
        let Some(call) = fm(&format!(r"jal ({IDENT})"), target) else { continue };
        if st(&rows[i + 1].1) != "move $a1, $zero" {
            continue;
        }
        if let Some(carrier) = fm(r"move \$a1, (\$(?:s[0-7]|fp))", &rows[i + 1].2) {
            *counts.entry((call[1].clone(), carrier[1].clone())).or_insert(0) += 1;
        }
    }
    counts.into_iter().filter(|(_, c)| *c == 2).map(|(k, _)| k).collect()
}

/// `_phase_end(part, opening)`.
fn phase_end(part: &View, opening: usize) -> Option<usize> {
    let clean = &part.clean;
    let end = close(clean, opening, '{', '}').filter(|e| *e != 0)?;
    if re(r"\bgoto\s*\*").search(part.body(), 0).is_some() {
        return None;
    }
    let body = slice(clean, opening, end);
    let outside: Text = [slice(clean, part.opening, opening), slice(clean, end, part.end)].concat();
    let goto = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let label = re(&format!(r"\b({IDENT})\s*:(?!:)"));
    let gotos: HashSet<Text> = goto.find_all(&outside).iter().map(|m| group(&outside, m, 1).to_vec()).collect();
    let labels: HashSet<Text> = label.find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    if gotos.intersection(&labels).next().is_some() {
        return None;
    }
    let switches: HashSet<usize> = re(r"\bswitch\s*\([^;{}]+\)\s*\{").find_all(body).iter().map(|h| opening + h[1].unwrap() - 1).collect();
    for hit in re(r"\b(?:default|case\s+[^:;{}]+)\s*:").find_all(body) {
        if !block_path(part, opening + hit[0].unwrap()).iter().any(|b| switches.contains(b)) {
            return None;
        }
    }
    Some(end)
}

/// `_private_zero_uses(part, word, init, end, param, macros, zero)`.
fn private_zero_uses(part: &View, word: &Caps, init: &Caps, end: usize, param: &[char], macros: &HashSet<Text>, zero: &str) -> bool {
    let clean = &part.clean;
    let (owner, bits, number) = (st(group(clean, word, 5)), st(group(clean, word, 2)), st(group(clean, word, 4)));
    let raw = format!(r"{owner}\s*\.\s*{bits}");
    let shift = format!(r"\(\s*{raw}\s*>>\s*16\s*\)\s*<<\s*16");
    let zero_write = re(&format!(r"\s*\.\s*{bits}\s*=\s*(?:{zero}|0|{shift})\s*;"));
    let scalar_read = re(&format!(r"\s*\.\s*(?:{bits}|{number})\b(?!\s*(?:\)\s*)*{MUTATION})"));
    if escaped(part.body(), &tx(&owner)) || escaped(part.body(), param) {
        return false;
    }
    let (ws, we) = span(word, 0);
    let (is, ie) = span(init, 0);
    let ident = re(IDENT);
    let tail = re(r"(?:\+\+|--)\s*\(*\s*$");
    for u in finditer(&re(&format!(r"\b{owner}\b")), clean, part.opening + 1, part.end) {
        let (start, finish) = span(&u, 0);
        if (ws <= start && start < we) || (is <= start && start < ie) {
            continue;
        }
        if !(ie <= start && start < end) {
            return false;
        }
        let line_start = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let before = slice(clean, line_start, start);
        let after = slice(clean, finish, end);
        let first_line = after.split(|&c| c == '\n').next().unwrap_or(&[]);
        let line: Text = [before, &tx(&owner)[..], first_line].concat();
        if ident.find_all(&line).iter().any(|m| macros.contains(group(&line, m, 0))) || tail.search(before, 0).is_some() {
            return false;
        }
        if zero_write.match_at(after, 0).is_none() && scalar_read.match_at(after, 0).is_none() {
            return false;
        }
    }
    true
}

/// `variants(source, name, rows, header='', max_bytes=65536)`.
pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char], max_bytes: i64) -> Vec<(String, Text)> {
    let wit = witnesses(rows);
    if wit.is_empty() {
        return vec![];
    }
    let Some((part, context)) = visible(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let macros: HashSet<Text> = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let signature = slice(clean, clean[..part.opening].iter().rposition(|&c| c == '}').map_or(0, |p| p + 1), part.opening);
    for m in re(r"\btypedef\s+([^;{}]+?)\s+u32\s*;").find_all(&context) {
        let words: Vec<String> = group(&context, &m, 1).split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).map(st).collect();
        if words.join(" ") != "unsigned int" {
            return vec![];
        }
    }
    let reads = re_m(&format!(
        r"^[ \t]*({IDENT})\(\s*({IDENT})\s*,\s*(\(\s*(s32|int)\s*\)\s*({IDENT})\s*\.\s*({IDENT}))\s*\)\s*;"
    ));
    let all_reads = finditer(&reads, clean, part.opening + 1, part.end);
    for (callee, carrier) in &wit {
        let sites: Vec<&Caps> = all_reads.iter().filter(|h| st(group(clean, h, 1)) == *callee).collect();
        if sites.len() != 2 {
            continue;
        }
        let g = |i: usize, k: usize| group(clean, sites[i], k);
        let (arg, owner, bits, kind) = (g(0, 2).to_vec(), g(0, 5).to_vec(), g(0, 6).to_vec(), g(0, 4).to_vec());
        let prototype = format!(r"\b{callee}\s*\(\s*void\s*\*\s*(?:{IDENT}\s*)?,\s*{}(?:\s+{IDENT})?\s*\)\s*;", st(&kind));
        let argn = st(&arg);
        let blocked = [tx(callee), arg.clone(), owner.clone(), bits.clone(), kind.clone()].iter().any(|x| macros.contains(x))
            || sites.iter().any(|h| group(clean, h, 5) != owner.as_slice() || group(clean, h, 6) != bits.as_slice() || group(clean, h, 2) != arg.as_slice() || group(clean, h, 4) != kind.as_slice());
        if blocked
            || re(&prototype).search(&context, 0).is_none()
            || re(&format!(r"[(,]\s*void\s*\*\s*{argn}\s*[,)]")).search(signature, 0).is_none()
            || re(&format!(r"\b{IDENT}\s+\**\s*{argn}\s*[,;=\[]")).search(part.body(), 0).is_some()
        {
            continue;
        }
        let (ownn, bitn) = (st(&owner), st(&bits));
        let first_start = span(sites[0], 0).0;
        let words: Vec<Caps> = finditer(&word_float(), clean, part.opening + 1, first_start)
            .into_iter()
            .filter(|w| group(clean, w, 5) == owner.as_slice() && group(clean, w, 2) == bits.as_slice())
            .collect();
        if words.len() != 1 || block_path(&part, span(&words[0], 0).0) != vec![part.opening] {
            continue;
        }
        let word = &words[0];
        let wtype = st(group(clean, word, 1));
        let typ = if wtype == "u32" { wtype.clone() } else { r"unsigned\s+int".to_string() };
        if [group(clean, word, 1), group(clean, word, 4), group(clean, word, 3)].iter().any(|x| macros.contains(*x)) {
            continue;
        }
        let zero = format!(r"\(\s*{typ}\s*\)\s*{argn}\s*&\s*~\s*\(\s*{typ}\s*\)\s*{argn}\b");
        let initial = re_m(&format!(r"^[ \t]*{ownn}\s*\.\s*{bitn}\s*=\s*{zero}\s*;\s*\{{"));
        let inits = finditer(&initial, clean, span(word, 0).1, first_start);
        let wanted = format!("move {carrier}, $zero");
        if inits.len() != 1 || !rows.iter().any(|(_, a, b)| st(a) == wanted && st(b) == wanted) {
            continue;
        }
        let init = &inits[0];
        let (init_start, init_end) = span(init, 0);
        let mut previous: Text = rstrip(slice(clean, part.opening, init_start)).to_vec();
        let label = re(&format!(r"\b{IDENT}\s*:$"));
        while let Some(l) = label.search(&previous, 0) {
            previous = rstrip(&previous[..l[0].unwrap()]).to_vec();
        }
        if !matches!(previous.last(), Some('{' | '}' | ';')) {
            continue;
        }
        let Some(end) = phase_end(&part, init_end - 1) else { continue };
        if span(sites[1], 0).1 > end || !private_zero_uses(&part, word, init, end, &arg, &macros, &zero) {
            continue;
        }
        let raw = format!(r"{ownn}\s*\.\s*{bitn}");
        let setup_copy = re(&format!(
            r"{raw}\s*=\s*\(\s*{raw}\s*>>\s*16\s*\)\s*<<\s*16\s*;\s*{IDENT}\s*=\s*{ownn}\s*\.\s*{}\s*;",
            st(group(clean, word, 4))
        ));
        if setup_copy.search(slice(clean, init_end, first_start), 0).is_none() {
            continue;
        }
        let edits: Vec<Edit> = sites.iter().map(|h| (span(h, 3).0, span(h, 3).1, tx("0"))).collect();
        let trial = edit(source, &edits);
        let bytes: usize = trial.iter().map(|c| c.len_utf8()).sum();
        if (bytes as i64) <= max_bytes {
            return vec![(FAMILY.to_string(), trial)];
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "native_setup_call_zeros.variants" => {
            if a.len() < 3 || a.len() > 5 || a.iter().any(|x| *x == "none") {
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
            let header = a.get(3).map_or(vec![], |h| text(h));
            let max = a.get(4).map_or(65536, |m| int(m) as i64);
            Some(list(&variants(&text(a[0]), &text(a[1]), &rows, &header, max), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
