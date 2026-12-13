//! param_loop_carrier.py: a dead parameter reused as the loop's carrier, and the loop body's reload given a local of its
//! own (KMC GCC 2.7.2). Complete; `_scan.enclosing_open` is the pure-Python loop.
use super::integer_repair_support::{edit, locals_for, member_or_goto_before, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, rstrip, slice, Edit};
use super::{cs, escape};
use super::wave3_m_util::fullmatch;

type Text = Vec<char>;

const FAMILY_CARRIER: &str = "param_loop_carrier";
const FAMILY_SPLIT: &str = "redefined_web_split";
const LIMIT: usize = 8;
const WORD: &str = r"(?:u32|s32|int|unsigned(?:\s+int)?|signed(?:\s+int)?)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn is_word(kind: &[char]) -> bool {
    // `re.sub(r'\s+', ' ', kind)` keeps leading and trailing blanks as one space each
    let mut s = vec![];
    let mut prev_space = false;
    for &c in kind {
        if crate::scan::py_isspace(c) {
            if !prev_space {
                s.push(' ');
            }
            prev_space = true;
        } else {
            s.push(c);
            prev_space = false;
        }
    }
    fullmatch(&[&cs(WORD)], 0, &s).is_some_and(|m| m[1] == Some(s.len()))
}

fn parameters(clean: &[char], opening: usize, name: &[char]) -> Vec<(Text, Text)> {
    let head = slice(clean, 0, opening);
    let Some(hit) = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", esc(name))).search(head, 0) else { return vec![] };
    let inner = group(head, &hit, 1);
    let mut found: Vec<(Text, Text)> = vec![];
    let piece_re = cs(&format!(r"\s*({INTEGER})\s+({IDENT})\s*"));
    for piece in inner.split(|&c| c == ',') {
        if let Some(one) = fullmatch(&[&piece_re], 0, piece) {
            let (kind, var) = (group(piece, &one, 1), group(piece, &one, 2));
            if is_word(kind) {
                match found.iter_mut().find(|(n, _)| n == var) {
                    Some(e) => e.1 = kind.to_vec(),
                    None => found.push((var.to_vec(), kind.to_vec())),
                }
            }
        }
    }
    found
}

/// `_words`: `(start, end)` relative to `lo`.
fn words(part: &View, variable: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    re(&format!(r"\b{}\b", esc(variable)))
        .find_all(slice(clean, lo, hi))
        .iter()
        .map(|h| (h[0].unwrap(), h[1].unwrap()))
        .filter(|&(s, e)| {
            !member_or_goto_before(clean, lo + s) && re(r"\s*:(?!:)").match_at(slice(clean, lo + e, lo + e + 3), 0).is_none()
        })
        .collect()
}

fn block_start(clean: &[char], at: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at;
    while i > lo {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn loops(part: &View) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let mut spans = vec![];
    for hit in re(r"\b(?:for|while)\s*\(|\bdo\b").find_all(slice(clean, part.opening + 1, part.end)) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let start = part.opening + 1 + hs;
        let is_do = he - hs == 2 && clean[start] == 'd';
        let mut at;
        if is_do {
            at = part.opening + 1 + he;
        } else {
            match close_paren(clean, part.opening + 1 + he - 1) {
                Some(a) if a != 0 => at = a,
                _ => continue,
            }
        }
        at += re(r"\s*").match_at(slice(clean, at, clean.len()), 0).unwrap()[1].unwrap();
        let stop = if clean.get(at) == Some(&'{') {
            close(clean, at, '{', '}').unwrap_or(0)
        } else {
            (at..clean.len()).find(|&i| clean[i] == ';').map_or(0, |i| i + 1)
        };
        if stop != 0 {
            spans.push((start, stop));
        }
    }
    spans
}

fn backward_goto(clean: &[char]) -> bool {
    let mut labels: Vec<(Text, usize)> = vec![];
    for m in re_m(r"^[ \t]*(?!case\b|default\b)([A-Za-z_]\w*)[ \t]*:(?!:)").find_all(clean) {
        let name = group(clean, &m, 1).to_vec();
        match labels.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = m[0].unwrap(),
            None => labels.push((name, m[0].unwrap())),
        }
    }
    re(r"\bgoto\s+(\w+)").find_all(clean).iter().any(|m| {
        let n = group(clean, m, 1);
        labels.iter().any(|(l, p)| l == n && *p < m[0].unwrap())
    })
}

fn refuses(part: &View) -> bool {
    re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some()
}

fn merges(source: &[char], name: &[char]) -> Vec<(Text, Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if backward_goto(&part.clean) || refuses(&part) {
        return vec![];
    }
    let clean = &part.clean;
    let params = parameters(clean, part.opening, name);
    let loops = loops(&part);
    let mut result = vec![];
    for decl in locals_for(&part) {
        let (local, kind) = (decl.name(&part).to_vec(), decl.type_(&part).to_vec());
        if !is_word(&kind) || params.iter().any(|(n, _)| *n == local) {
            continue;
        }
        let mine: Vec<(usize, usize)> = re(&format!(r"\b{}\b", esc(&local)))
            .find_all(clean)
            .iter()
            .map(|h| (h[0].unwrap(), h[1].unwrap()))
            .filter(|&(s, _)| part.opening < s && s < part.end && !(decl.start <= s && s < decl.end) && !member_or_goto_before(clean, s))
            .collect();
        let Some(&first) = mine.first() else { continue };
        if re(r"\s*=(?!=)").match_at(slice(clean, first.1, first.1 + 3), 0).is_none() {
            continue;
        }
        for (param, _) in &params {
            if re(&format!(r"(?&)\s*{}\b", esc(param))).search(part.body(), 0).is_some() {
                continue;
            }
            let theirs = words(&part, param, part.opening + 1, part.end);
            let Some(&lastw) = theirs.last() else { continue };
            if lastw.0 + part.opening + 1 >= first.0 {
                continue;
            }
            let last: Vec<usize> = theirs.iter().map(|h| part.opening + 1 + h.0).collect();
            if loops.iter().any(|&(a, b)| last.iter().any(|&p| a <= p && p < b && mine.iter().any(|m| a <= m.0 && m.0 < b))) {
                continue;
            }
            let mut changes: Vec<Edit> = mine.iter().map(|m| (m.0, m.1, param.clone())).collect();
            changes.push((decl.start, decl.end, vec![]));
            result.push((param.clone(), local.clone(), edit(source, &changes)));
        }
    }
    result
}

fn last_not_in(t: &[char]) -> bool {
    // `t.rstrip()[-1:] not in ';{}'` (an empty tail is `in`)
    matches!(rstrip(t).last(), Some(c) if !";{}".contains(*c))
}

fn splits(source: &[char], name: &[char], only: Option<&[char]>) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    if backward_goto(&part.clean) || refuses(&part) {
        return vec![];
    }
    let clean = &part.clean;
    let mut kinds = parameters(clean, part.opening, name);
    for d in locals_for(&part) {
        if is_word(d.type_(&part)) {
            let (n, k) = (d.name(&part).to_vec(), d.type_(&part).to_vec());
            match kinds.iter_mut().find(|(x, _)| *x == n) {
                Some(e) => e.1 = k,
                None => kinds.push((n, k)),
            }
        }
    }
    let loops = loops(&part);
    let jumps = re_m(r"\b(?:goto|break|continue|return|switch|case|default)\b|^[ \t]*(?!case\b|default\b)[A-Za-z_]\w*[ \t]*:(?!:)");
    let write = re(r"\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)");
    let mut result = vec![];
    for (variable, kind) in &kinds {
        if only.is_some_and(|o| !o.is_empty() && o != &variable[..]) {
            continue;
        }
        if re(&format!(r"(?&)\s*{}\b", esc(variable))).search(part.body(), 0).is_some() {
            continue;
        }
        let mut fresh = cs("__repair_web_");
        fresh.extend(variable);
        if source.windows(fresh.len()).any(|w| w == &fresh[..]) {
            continue;
        }
        let word = re(&format!(r"\b{}\b", esc(variable)));
        let pattern = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;{{}}]+);", esc(variable)));
        for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            if word.search(group(clean, &hit, 1), 0).is_some() {
                continue;
            }
            if last_not_in(&clean[..hs]) {
                continue;
            }
            let Some(opening) = block_start(clean, hs, part.opening) else { continue };
            if opening == part.opening {
                continue;
            }
            let stop = match close(clean, opening, '{', '}') {
                Some(s) if s != 0 => s,
                _ => continue,
            };
            let later = words(&part, variable, he, stop);
            if later.is_empty()
                || later.iter().any(|&(s, e)| {
                    write.match_at(slice(clean, he + e, he + e + 4), 0).is_some() || {
                        let p = rstrip(&clean[..he + s]);
                        p.ends_with(&['+', '+']) || p.ends_with(&['-', '-'])
                    }
                })
            {
                continue;
            }
            if jumps.search(slice(clean, he, stop), 0).is_some() {
                continue;
            }
            let after = words(&part, variable, stop, part.end);
            let Some(&a0) = after.first() else { continue };
            let nxt = stop + a0.0;
            let Some(redef) = pattern.match_at(clean, nxt) else { continue };
            if word.search(group(clean, &redef, 1), 0).is_some() || last_not_in(&clean[..nxt]) || jumps.search(slice(clean, stop, nxt), 0).is_some() {
                continue;
            }
            if let Some(above) = block_start(clean, nxt, part.opening) {
                if above != part.opening && above > opening {
                    continue;
                }
            }
            if loops.iter().any(|&(a, b)| a <= hs && hs < b && !(a <= nxt && nxt < b)) {
                continue;
            }
            let mut changes: Vec<Edit> = vec![(hs, hs + variable.len(), fresh.clone())];
            for &(s, e) in &later {
                changes.push((he + s, he + e, fresh.clone()));
            }
            let mut decl = cs("\n");
            decl.extend(kind);
            decl.push(' ');
            decl.extend(&fresh);
            decl.extend(cs(";\n"));
            changes.push((opening + 1, opening + 1, decl));
            result.push(edit(source, &changes));
            break;
        }
    }
    let _ = lstrip as fn(&[char]) -> &[char];
    result
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    for (param, _local, merged) in merges(source, name) {
        for t in splits(&merged, name, Some(&param)) {
            result.push((FAMILY_CARRIER.to_string(), t));
        }
        result.push((FAMILY_CARRIER.to_string(), merged));
    }
    for t in splits(source, name, None) {
        result.push((FAMILY_SPLIT.to_string(), t));
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for r in result {
        if !uniq.contains(&r) {
            uniq.push(r);
        }
    }
    uniq.truncate(LIMIT);
    uniq
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_loop_carrier.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
