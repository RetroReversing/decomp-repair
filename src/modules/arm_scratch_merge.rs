//! arm_scratch_merge.py: one local per value the game kept in one place (scratch locals folded into the local that
//! takes over, and a scratch reused in several arms given one name per arm). Complete for every argument.
use super::csource::{sl, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::re;
use super::wave3_m_util::{find_ch, grp, rfind_ch, span};
use super::{cs, rx};
use crate::pyre::{DOTALL, MULTILINE};

type Text = Vec<char>;
type Decls = Vec<(String, (usize, usize, String))>;

const NARROW: [&str; 4] = ["u8", "s8", "u16", "s16"];

fn st(t: &[char]) -> String { t.iter().collect() }

fn get<'a>(d: &'a Decls, k: &str) -> Option<&'a (usize, usize, String)> { d.iter().find(|(n, _)| n == k).map(|(_, v)| v) }

/// `_declarations(part)`: a dict, so a repeated name keeps its first position and takes the last value.
fn declarations(part: &View) -> Decls {
    let pat = rx(&[&cs(&format!(
        r"^([ \t]*)((?:unsigned\s+(?:char|short|int)|unsigned|signed\s+(?:char|short|int)|[su](?:8|16|32)|int|char|short)\s+)({IDENT})[ \t]*;[ \t]*\n"
    ))], MULTILINE);
    let t = &part.clean[..part.end.min(part.clean.len())];
    let mut out: Decls = vec![];
    let (mut pos, mut adv) = (part.opening, false);
    while let Some(m) = pat.search_from(t, pos, adv) {
        let (s, e) = span(&m, 0);
        adv = e == s;
        pos = e;
        let name = st(grp(t, &m, 3).unwrap());
        let val = (s, e, st(strip(grp(t, &m, 2).unwrap())));
        match out.iter_mut().find(|(n, _)| *n == name) { Some(slot) => slot.1 = val, None => out.push((name, val)) }
    }
    out
}

fn locals_ok(part: &View, names: &[&str]) -> bool {
    let body = sl(&part.clean, part.opening, part.end);
    !names.iter().any(|n| re(&format!(r"(?&)\s*{n}\b")).search(body, 0).is_some())
}

fn top_statements(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, lo);
    for index in lo..hi {
        match clean[index] {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth -= 1,
            ';' if depth == 0 => { out.push((start, index + 1)); start = index + 1; }
            _ => {}
        }
    }
    out
}

fn innermost_block(blocks: &[(usize, usize)], first: usize, last: usize) -> Option<(usize, usize)> {
    let mut found: Option<(usize, usize)> = None;
    for &(lo, hi) in blocks {
        if lo < first && last < hi && found.map_or(true, |f| lo > f.0) { found = Some((lo, hi)); }
    }
    found
}

fn arm_blocks(part: &View) -> Vec<(usize, usize)> {
    let (mut out, mut stack) = (vec![], vec![]);
    let mut index = part.opening + 1;
    while index + 1 < part.end {
        match part.clean[index] {
            '{' => stack.push(index),
            '}' => { if let Some(o) = stack.pop() { out.push((o, index)); } }
            _ => {}
        }
        index += 1;
    }
    out.sort();
    out
}

fn word(name: &str) -> crate::pyre::Regex { re(&format!(r"(?<![\w.>]){name}\b")) }

/// `code` without the `else` arms of the blocks it is already inside: what runs after its first character.
fn onward(code: &[char]) -> Text {
    let mut out = vec![];
    let (mut at, mut depth) = (0, 0i64);
    let other = re(r"\s*else\b[^{;]*\{");
    while at < code.len() {
        out.push(code[at]);
        match code[at] {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            '}' => {
                while let Some(m) = other.match_at(sl(code, at + 1, code.len()), 0) {
                    let mut k = at + 1 + span(&m, 0).1;
                    let mut inside = 1;
                    while k < code.len() && inside > 0 {
                        inside += match code[k] { '{' => 1, '}' => -1, _ => 0 };
                        k += 1;
                    }
                    at = k - 1;
                }
            }
            _ => {}
        }
        at += 1;
    }
    out
}

/// Whether `a` can hold `b` as well: between `b`'s first and last use, `a` is only given `b` itself while `b` keeps its
/// value from then on, or a value computed from `b` after which `b` is not read again.
fn holds(part: &View, blocks: &[(usize, usize)], b: &str, a: &str, first: usize, last: usize) -> bool {
    let clean = &part.clean;
    word(a).find_all(sl(clean, first, last)).iter().map(|m| first + span(m, 0).0).all(|at| {
        let Some(stop) = find_ch(clean, ';', at, clean.len()) else { return false };
        let statement = sl(clean, at, stop);
        let Some(set) = re(&format!(r"{a}\s*=(?!=)")).match_at(statement, 0) else { return false };
        let value = &statement[span(&set, 0).1..];
        if st(value).trim() == b {
            // a copy: the two are one value as long as `b` is not given another
            let changed = re(&format!(r"(?<![\w.>]){b}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{b}\b"));
            return changed.search(sl(clean, stop, part.end), 0).is_none();
        }
        if word(a).search(value, 0).is_some() {
            return false;
        }
        let looped = blocks.iter().any(|&(lo, hi)| {
            lo < at && at < hi && !(lo < first && first < hi)
                && re(r"(?:\bdo|\b(?:while|for)\s*\(.*\))\s*$").search(sl(clean, part.opening, lo), 0).is_some()
        });
        !looped && word(b).search(&onward(sl(clean, stop, part.end)), 0).is_none()
    })
}

fn merge_pairs(part: &View) -> Vec<(String, String)> {
    let decls = declarations(part);
    let blocks = arm_blocks(part);
    let clean = &part.clean;
    let mut pairs = vec![];
    // the stretches each local already holds another in
    let mut taken: Vec<(String, usize, usize)> = vec![];
    let free = |taken: &[(String, usize, usize)], a: &str, first: usize, last: usize| !taken.iter().any(|t| t.0 == a && t.1 <= last && first <= t.2);
    for (b, (_d0, d1, kind)) in &decls {
        if !NARROW.contains(&kind.as_str()) || !locals_ok(part, &[b]) { continue; }
        let tail = sl(clean, *d1, part.end).to_vec();
        let refs: Vec<usize> = word(b).find_all(&tail).iter().map(|m| d1 + span(m, 0).0).collect();
        if refs.len() < 2 { continue; }
        let (first, last) = (refs[0], refs[refs.len() - 1]);
        let copy = re(&format!(r"\b{IDENT}\s*:(?!:)|\bgoto\b")).search(sl(clean, first, last), 0).is_some();
        let rf = |c: char| rfind_ch(clean, c, 0, last).map_or(-1i64, |p| p as i64);
        let begin = (rf(';').max(rf('{')).max(rf('}')) + 1) as usize;
        let end = find_ch(clean, ';', last, clean.len());
        let region = end.map(|e| sl(clean, begin, e).to_vec());
        let head = region.as_ref().and_then(|r| rx(&[&cs(&format!(r"\s*({IDENT})\s*=(?!=)\s*(.*)"))], DOTALL).match_at(r, 0).map(|m| (m, r)));
        if let Some((h, r)) = &head {
            let h1 = st(grp(r, h, 1).unwrap());
            if h1 != *b && get(&decls, &h1).is_some() && locals_ok(part, &[&h1]) && word(b).search(grp(r, h, 2).unwrap(), 0).is_some() {
                if holds(part, &blocks, b, &h1, first, last) && free(&taken, &h1, first, last) {
                    taken.push((h1.clone(), first, last));
                    pairs.push((b.clone(), h1));
                }
                continue;
            }
        }
        if copy { continue; }
        let Some(block) = innermost_block(&blocks, first, last) else { continue };
        for (start, stop) in top_statements(clean, block.0 + 1, block.1) {
            if start <= last { continue; }
            let seg = sl(clean, start, stop);
            if let Some(a) = re(&format!(r"\s*({IDENT})\s*=(?!=)")).match_at(seg, 0) {
                let a1 = st(grp(seg, &a, 1).unwrap());
                if a1 != *b && get(&decls, &a1).is_some() && locals_ok(part, &[&a1]) && word(&a1).search(sl(clean, block.0, start), 0).is_none()
                    && word(&a1).search(&seg[span(&a, 0).1..], 0).is_none() && free(&taken, &a1, first, last)
                {
                    taken.push((a1.clone(), first, last));
                    pairs.push((b.clone(), a1));
                }
            }
            break;
        }
    }
    pairs
}

/// `str.replace(old, new, 1)`.
fn replace_first(text: &[char], old: &str, new: &str) -> Text {
    let o = cs(old);
    if o.is_empty() { return [cs(new), text.to_vec()].concat(); }
    match (0..text.len().saturating_sub(o.len() - 1)).find(|&i| text[i..].starts_with(&o)) {
        Some(i) => [text[..i].to_vec(), cs(new), text[i + o.len()..].to_vec()].concat(),
        None => text.to_vec(),
    }
}

fn merge(source: &[char], part: &View, pairs: &[(String, String)], retype: &str) -> Option<Text> {
    let decls = declarations(part);
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut renames: Vec<(String, String)> = vec![];
    for (b, a) in pairs { if !renames.iter().any(|(k, _)| k == b) { renames.push((b.clone(), a.clone())); } }
    if renames.is_empty() { return None; }
    for (b, a) in &renames {
        let (d0, d1, kind) = get(&decls, b).unwrap().clone();
        edits.push((d0, d1, vec![]));
        let tail = sl(&part.clean, d1, part.end).to_vec();
        for m in word(b).find_all(&tail) { edits.push((d1 + span(&m, 0).0, d1 + span(&m, 0).1, cs(a))); }
        let (a0, a1, akind) = get(&decls, a).unwrap().clone();
        if retype == "narrow" || (retype == "signed" && ["s32", "int", "signed int"].contains(&akind.as_str())) {
            edits.push((a0, a1, replace_first(sl(source, a0, a1), &akind, &kind)));
        }
    }
    Some(edit(source, &edits))
}

fn split(source: &[char], part: &View) -> Option<Vec<Text>> {
    let decls = declarations(part);
    let blocks = arm_blocks(part);
    let clean = &part.clean;
    let body = sl(clean, part.opening, part.end).to_vec();
    if re(r"\bgoto\b").search(&body, 0).is_some() {
        for label in rx(&[&cs(&format!(r"^[ \t]*({IDENT})[ \t]*:(?!:)"))], MULTILINE).find_all(&body) {
            let at = part.opening + span(&label, 0).0;
            let l = st(grp(&body, &label, 1).unwrap());
            if re(&format!(r"\bgoto\s+{l}\b")).search(sl(clean, at, part.end), 0).is_some() { return None; }
        }
    }
    let mut out = vec![];
    for (s, (d0, d1, _kind)) in &decls {
        if !locals_ok(part, &[s]) { continue; }
        let tail = sl(clean, *d1, part.end).to_vec();
        let positions: Vec<usize> = word(s).find_all(&tail).iter().map(|m| d1 + span(m, 0).0).collect();
        if positions.len() < 4 { continue; }
        let mut arms: Vec<(usize, usize, Vec<usize>)> = vec![];
        for &(lo, hi) in &blocks {
            let inside: Vec<usize> = positions.iter().copied().filter(|&p| lo < p && p < hi).collect();
            if inside.is_empty() || arms.iter().any(|a| lo < a.0 && a.1 < hi) { continue; }
            let first = inside[0];
            if re(&format!(r"{s}\s*=(?!=)[^;]*;")).match_at(sl(clean, first, hi), 0).is_none() { continue; }
            if arms.iter().any(|a| a.0 < lo && hi < a.1) { continue; }
            arms.push((lo, hi, inside));
        }
        let kept: Vec<(usize, usize, Vec<usize>)> = arms.iter().enumerate()
            .filter(|(i, a)| !arms.iter().enumerate().any(|(j, b)| j != *i && b.0 < a.0 && a.1 < b.1)).map(|(_, a)| a.clone()).collect();
        let arms = kept;
        if arms.len() < 2 { continue; }
        let head: Vec<usize> = positions.iter().copied().filter(|&p| !arms.iter().any(|(lo, hi, _)| *lo < p && p < *hi)).collect();
        let first_arm = arms.iter().map(|a| a.0).min().unwrap();
        if head.is_empty() || head.iter().any(|&p| p > first_arm) { continue; }
        let suffixes: Vec<char> = "abcdefghij".chars().collect();
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for (index, (_, _, inside)) in arms.iter().take(suffixes.len()).enumerate() {
            let new = cs(&format!("{s}_{}", suffixes[index]));
            for &p in inside { edits.push((p, p + s.chars().count(), new.clone())); }
        }
        let decl = sl(source, *d0, *d1).to_vec();
        let mut extra: Text = vec![];
        for i in 0..arms.len().min(suffixes.len()) { extra.extend(replace_first(&decl, s, &format!("{s}_{}", suffixes[i]))); }
        edits.push((*d1, *d1, extra));
        out.push(edit(source, &edits));
    }
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out: Vec<(String, Text)> = vec![];
    let pairs = merge_pairs(&part);
    let mut texts: Vec<Text> = vec![];
    if !pairs.is_empty() {
        for retype in ["narrow", "own", "signed"] {
            if let Some(t) = merge(source, &part, &pairs, retype) {
                if !t.is_empty() && !texts.contains(&t) { texts.push(t); }
            }
        }
    }
    for t in &texts { out.push(("scratch_merge".into(), t.clone())); }
    for t in split(source, &part).unwrap_or_default() { out.push(("scratch_arm_split".into(), t)); }
    for base in &texts {
        if let Some(again) = view(base, name) {
            for t in split(base, &again).unwrap_or_default() { out.push(("arm_scratch_merge".into(), t)); }
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for x in out { if !seen.contains(&x) { seen.push(x); } }
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_scratch_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_values_live_at_once_stay_two_locals() {
        let made = |s: &str| variants(&cs(s), &cs("f")).into_iter().filter(|c| c.0 == "scratch_merge").map(|c| c.1.iter().collect::<String>()).collect::<Vec<_>>();
        let both = "void f(s16 *p) {\n    s16 a;\n    s16 b;\n    s32 r;\n    a = p[0];\n    b = p[1];\n    r = a - b;\n    g(r);\n}\n";
        assert!(made(both).iter().all(|c| !c.contains("r - r")), "{:?}", made(both));
        let one = "void f(s16 *p) {\n    s16 a;\n    s32 r;\n    a = p[0];\n    r = a + 1;\n    g(r);\n}\n";
        assert!(made(one).iter().any(|c| c.contains("r = p[0];")), "{:?}", made(one));
    }
    #[test]
    fn a_copy_joins_the_two_and_a_later_read_keeps_them_apart() {
        let merged = |s: &str| variants(&cs(s), &cs("f")).iter().any(|c| c.0 == "scratch_merge");
        let wrapped = "void f(s16 *p) {\n    s16 a;\n    s16 b;\n    b = p[0];\n    a = b;\n    if (b >= 8) {\n        a = b - 16;\n    } else if (b < -8) {\n        a = b + 16;\n    }\n    g(a);\n}\n";
        assert!(merged(wrapped));
        assert!(!merged(&wrapped.replace("g(a);", "g(a + b);")));
        assert!(!merged("void f(s16 *p) {\n    s16 a;\n    s16 b;\n    a = 0;\n    b = p[0];\n    if (p[1]) {\n        a = b - 1;\n    }\n    a = b;\n    b = p[2];\n    g(a, b);\n}\n"));
    }

}
