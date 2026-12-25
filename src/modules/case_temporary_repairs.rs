//! case_temporary_repairs.py: which cases of a big switch share a temporary: split one local per case, or merge locals
//! that never meet. Complete.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const SPLIT: &str = "case_temporary_split";
const MERGE: &str = "case_temporary_merge";
const LIMIT: usize = 24;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

pub fn mentions(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.])(?<!->){}\b", esc(name)))
}

/// `pattern.search(text, pos, endpos)`.
fn search_range(r: &Regex, t: &[char], a: usize, b: usize) -> Option<Vec<Option<usize>>> {
    if a > b || a > t.len() {
        return None;
    }
    r.search_from(&t[..b.min(t.len())], a, false)
}

pub fn depth_at(clean: &[char], start: usize, pos: usize) -> i64 {
    let text = slice(clean, start, pos);
    text.iter().filter(|&&c| c == '{').count() as i64 - text.iter().filter(|&&c| c == '}').count() as i64
}

pub fn switches(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for m in re(r"\bswitch\s*\(").find_all(slice(clean, opening, end)) {
        let at = opening + m[1].unwrap() - 1;
        let Some(stop) = close(clean, at, '(', ')') else { continue };
        if stop == 0 {
            continue;
        }
        let Some(brace) = (stop..clean.len()).find(|&i| clean[i] == '{') else { continue };
        if !strip(slice(clean, stop, brace)).is_empty() {
            continue;
        }
        if let Some(finish) = close(clean, brace, '{', '}') {
            if finish != 0 {
                out.push((brace, finish));
            }
        }
    }
    out
}

pub struct Group {
    pub label: Text,
    pub start: usize,
    pub end: usize,
}

pub fn groups(clean: &[char], body: (usize, usize), nested: &[(usize, usize)]) -> Option<Vec<Group>> {
    let (start, finish) = body;
    let goto_label = re_m(r"^[ \t]*(?!(?:case|default)\b)([A-Za-z_]\w*)[ \t]*:(?!:)");
    for m in finditer(&goto_label, clean, start + 1, finish) {
        let s = m[0].unwrap();
        if !nested.iter().any(|&(a, b)| a < s && s < b) {
            return None;
        }
    }
    let label = re_m(r"^[ \t]*(?:case\b[^:;{}\n]*|default)[ \t]*:(?!:)");
    let mut labels = vec![];
    for m in finditer(&label, clean, start + 1, finish) {
        let s = m[0].unwrap();
        if nested.iter().any(|&(a, b)| a < s && s < b) {
            continue;
        }
        if depth_at(clean, start + 1, s) != 0 {
            return None;
        }
        labels.push(m);
    }
    let mut out = vec![];
    for (k, m) in labels.iter().enumerate() {
        let stop = if k + 1 < labels.len() { labels[k + 1][0].unwrap() } else { finish };
        let mut text = strip(slice(clean, m[0].unwrap(), m[1].unwrap())).to_vec();
        while text.last() == Some(&':') {
            text.pop();
        }
        out.push(Group { label: strip(&text).to_vec(), start: m[1].unwrap(), end: stop });
    }
    Some(out)
}

pub fn eligible(clean: &[char], name: &[char], spans: &[(usize, usize)], outside: &[(usize, usize)]) -> Option<Vec<usize>> {
    eligible_at(clean, name, spans, outside, false)
}

/// `eligible`, and with `nested` also a local whose first mention in a case is an assignment inside an `if` arm or a
/// loop of that case (`if (m) { a = t[i]; } else { a = u[i]; }`): its first use there is still a write.
fn eligible_at(clean: &[char], name: &[char], spans: &[(usize, usize)], outside: &[(usize, usize)], nested: bool) -> Option<Vec<usize>> {
    let pattern = mentions(name);
    if outside.iter().any(|&(a, b)| search_range(&pattern, clean, a, b).is_some()) {
        return None;
    }
    if re(&format!(r"(?&)\s*{}\b", esc(name))).search(clean, 0).is_some() {
        return None;
    }
    let assign_re = re(r"\s*=(?!=)");
    let mut used = vec![];
    for (k, &(a, b)) in spans.iter().enumerate() {
        let Some(first) = search_range(&pattern, clean, a, b) else { continue };
        let (fs, fe) = (first[0].unwrap(), first[1].unwrap());
        let before = super::pattern_repairs::rstrip(slice(clean, a, fs));
        if (!before.is_empty() && !";{}:".contains(*before.last().unwrap())) || (!nested && depth_at(clean, a, fs) != 0) {
            return None;
        }
        let statement_end = (fe..clean.len()).find(|&i| clean[i] == ';');
        let limit = statement_end.unwrap_or(b);
        let Some(assign) = assign_re.match_at(slice(clean, fe, limit), 0) else { return None };
        let Some(se) = statement_end else { return None };
        if search_range(&pattern, clean, fe + assign[1].unwrap(), se).is_some() {
            return None;
        }
        used.push(k);
    }
    if used.is_empty() { None } else { Some(used) }
}

pub fn rename(source: &[char], clean: &[char], spans: &[(usize, usize)], old: &[char], new: &[char]) -> Text {
    let pattern = mentions(old);
    let mut edits: Vec<(usize, usize)> = vec![];
    for &(a, b) in spans {
        for m in finditer(&pattern, clean, a, b) {
            edits.push((m[0].unwrap(), m[1].unwrap()));
        }
    }
    edits.sort();
    let mut source = source.to_vec();
    for &(a, b) in edits.iter().rev() {
        let mut out = slice(&source, 0, a).to_vec();
        out.extend_from_slice(new);
        out.extend_from_slice(super::pattern_repairs::slice_from(&source, b));
        source = out;
    }
    source
}

pub fn fresh(var: &[char], label: &[char], k: usize, taken: &BTreeSet<Text>) -> Text {
    let stripped = {
        let m = re(r"^case\b").search(label, 0);
        match m {
            Some(m) => label[m[1].unwrap()..].to_vec(),
            None => label.to_vec(),
        }
    };
    let joined = super::csource::sub(&re(r"\W+"), strip(&stripped), &cs("_"));
    let t: Text = {
        let mut s = joined.as_slice();
        while s.first() == Some(&'_') {
            s = &s[1..];
        }
        while s.last() == Some(&'_') {
            s = &s[..s.len() - 1];
        }
        s.to_vec()
    };
    let mut name = var.to_vec();
    name.push('_');
    if t.is_empty() {
        name.extend(cs(&k.to_string()));
    } else {
        name.extend(t);
    }
    while taken.contains(&name) {
        name.push('_');
    }
    name
}

fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

struct Decl {
    name: Text,
    start: usize,
    end: usize,
    kind: Text,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let mut declarations: Vec<Decl> = vec![];
    let decl_re = re_m(
        r"^([ \t]*)((?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)([A-Za-z_]\w*)[ \t]*;[ \t]*\n",
    );
    for m in finditer(&decl_re, &clean, opening + 1, end) {
        let kind = group(&clean, &m, 2).to_vec();
        if depth_at(&clean, opening + 1, m[0].unwrap()) == 0 && !kind.contains(&'(') {
            let n = group(&clean, &m, 3).to_vec();
            if !declarations.iter().any(|d| d.name == n) {
                declarations.push(Decl { name: n, start: m[0].unwrap(), end: m[1].unwrap(), kind });
            }
        }
    }
    let taken: BTreeSet<Text> = re(r"[A-Za-z_]\w*").find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let sw = switches(&clean, opening, end);
    let mut result: Vec<(String, Text)> = vec![];
    let mut emit = |family: &str, text: Text, result: &mut Vec<(String, Text)>| {
        if text != source && !result.iter().any(|(_, t)| *t == text) && result.len() < 2 * LIMIT {
            result.push((family.to_string(), text));
        }
    };
    for &body in &sw {
        let nested: Vec<(usize, usize)> = sw.iter().copied().filter(|s| body.0 < s.0 && s.1 < body.1).collect();
        let Some(grs) = groups(&clean, body, &nested) else { continue };
        if grs.len() < 2 {
            continue;
        }
        let outside = [(opening, body.0), (body.1, end)];
        let spans: Vec<(usize, usize)> = grs.iter().map(|g| (g.start, g.end)).collect();
        let mut uses: Vec<(usize, Vec<usize>)> = vec![]; // declaration index -> groups
        for (di, decl) in declarations.iter().enumerate() {
            if decl.start > body.0 {
                continue;
            }
            let mut apart: Vec<(usize, usize)> = outside.iter().copied().filter(|&(a, b)| !(a <= decl.start && decl.start < b)).collect();
            for &(a, b) in &outside {
                if a <= decl.start && decl.start < b {
                    apart.push((a, decl.start));
                    apart.push((decl.end, b));
                }
            }
            if let Some(used) = eligible(&clean, &decl.name, &spans, &apart) {
                uses.push((di, used));
            }
        }
        for (di, used) in &uses {
            if used.len() < 2 {
                continue;
            }
            let decl = &declarations[*di];
            let var = &decl.name;
            let line = source[decl.start..decl.end].to_vec();
            let names: Vec<Text> = used.iter().map(|&k| fresh(var, &grs[k].label, k, &taken)).collect();
            let distinct: BTreeSet<&Text> = names.iter().collect();
            if distinct.len() != names.len() {
                continue;
            }
            let name_of = |k: usize| names[used.iter().position(|&u| u == k).unwrap()].clone();
            let mut plans: Vec<(bool, Vec<usize>)> = vec![(true, used.clone())];
            plans.extend(used.iter().map(|&k| (false, vec![k])));
            for (all, chosen) in plans {
                let mut text = source.to_vec();
                let mut created: Vec<Text> = vec![];
                let mut order = chosen.clone();
                order.sort();
                order.reverse();
                for k in order {
                    let c = blank(&text);
                    text = rename(&text, &c, &[(grs[k].start, grs[k].end)], var, &name_of(k));
                    created.push(name_of(k));
                }
                let cut = (0..=line.len().saturating_sub(var.len())).rev().find(|&i| line[i..].starts_with(var)).unwrap();
                let mut new_lines: Text = vec![];
                for n in created.iter().rev() {
                    new_lines.extend_from_slice(&line[..cut]);
                    new_lines.extend_from_slice(n);
                    new_lines.extend_from_slice(&line[cut + var.len()..]);
                }
                let mut out: Text;
                if all {
                    out = slice(&text, 0, decl.start).to_vec();
                    out.extend(new_lines);
                    out.extend_from_slice(super::pattern_repairs::slice_from(&text, decl.end));
                } else {
                    out = slice(&text, 0, decl.end).to_vec();
                    out.extend(new_lines);
                    out.extend_from_slice(super::pattern_repairs::slice_from(&text, decl.end));
                }
                emit(SPLIT, out, &mut result);
            }
        }
        emit(SPLIT, split_all_shared(source, &clean, &declarations, &grs, &outside, body, &taken), &mut result);
        for (i, (fi, fu)) in uses.iter().enumerate() {
            for (si, su) in &uses[i + 1..] {
                if fu.iter().any(|k| su.contains(k)) {
                    continue;
                }
                if squash(&declarations[*fi].kind) != squash(&declarations[*si].kind) {
                    continue;
                }
                let decl = &declarations[*si];
                let sp: Vec<(usize, usize)> = su.iter().map(|&k| (grs[k].start, grs[k].end)).collect();
                let text = rename(source, &clean, &sp, &decl.name, &declarations[*fi].name);
                let mut out = slice(&text, 0, decl.start).to_vec();
                out.extend_from_slice(super::pattern_repairs::slice_from(&text, decl.end));
                emit(MERGE, out, &mut result);
            }
        }
    }
    let mut out: Vec<(String, Text)> = result.iter().filter(|r| r.0 == SPLIT).take(LIMIT).cloned().collect();
    out.extend(result.iter().filter(|r| r.0 == MERGE).take(LIMIT).cloned());
    out
}

/// Every local that two cases or more share, each given a local per case, in ONE child: the counter, the indices and
/// the call results of cases that each hold a loop. SN GCC 2.8.1 `-O2` gives a variable one pseudo for the whole
/// function, so every shared name ties the cases' registers together, and splitting one name at a time passes through
/// worse sources (a 220-instruction N64 switch of three loops: one name 2825 -> 1120, and from there one more is worse).
/// It also takes the names whose first assignment in a case stands inside an `if` arm or a loop of the case, which the
/// one-name children decline. The source itself (no child) when fewer than two names are shared.
fn split_all_shared(source: &[char], clean: &[char], declarations: &[Decl], grs: &[Group], outside: &[(usize, usize); 2], body: (usize, usize), taken: &BTreeSet<Text>) -> Text {
    let spans: Vec<(usize, usize)> = grs.iter().map(|g| (g.start, g.end)).collect();
    let mut taken = taken.clone();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut names = 0;
    for decl in declarations {
        if decl.start > body.0 {
            continue;
        }
        let mut apart: Vec<(usize, usize)> = vec![];
        for &(a, b) in outside {
            if a <= decl.start && decl.start < b {
                apart.push((a, decl.start));
                apart.push((decl.end, b));
            } else {
                apart.push((a, b));
            }
        }
        let Some(used) = eligible_at(clean, &decl.name, &spans, &apart, true) else { continue };
        if used.len() < 2 {
            continue;
        }
        let var = &decl.name;
        let line = &source[decl.start..decl.end];
        let Some(cut) = (0..=line.len().saturating_sub(var.len())).rev().find(|&i| line[i..].starts_with(var)) else { continue };
        let pattern = mentions(var);
        let mut lines: Text = vec![];
        for &k in &used {
            let new = fresh(var, &grs[k].label, k, &taken);
            taken.insert(new.clone());
            for m in finditer(&pattern, clean, grs[k].start, grs[k].end) {
                edits.push((m[0].unwrap(), m[1].unwrap(), new.clone()));
            }
            lines.extend_from_slice(&line[..cut]);
            lines.extend_from_slice(&new);
            lines.extend_from_slice(&line[cut + var.len()..]);
        }
        edits.push((decl.start, decl.end, lines));
        names += 1;
    }
    if names < 2 {
        return source.to_vec();
    }
    edits.sort();
    let mut out = source.to_vec();
    for (a, b, new) in edits.into_iter().rev() {
        out.splice(a..b, new);
    }
    out
}

#[allow(dead_code)]
fn _unused(_: Edit) {}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_temporary_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&src.chars().collect::<Vec<_>>(), &"f".chars().collect::<Vec<_>>()).into_iter().filter(|(f, _)| f == SPLIT).map(|(_, t)| t.into_iter().collect()).collect()
    }

    const ROLLS: &str = "void f(M *m) {\n    s32 i;\n    s32 a;\n    s32 r;\n\n    switch (m->mode) {\n    case 1:\n        i = 0;\n        while (i < m->n) {\n            g(i);\n            i++;\n        }\n        break;\n    case 4:\n    case 5:\n        i = 0;\n        while (i < m->n) {\n            if (m->mode == 4) {\n                a = t[i];\n            } else {\n                a = u[i];\n            }\n            if (h(m, a)) {\n                r = k(a);\n                g(r);\n            }\n            i++;\n        }\n        break;\n    case 9:\n        a = u[m->n - 1];\n        i = 0;\n        do {\n            r = k(a + i);\n            i++;\n        } while (r == 0);\n        g(r);\n        break;\n    }\n    done(m);\n}\n";

    #[test]
    fn every_local_the_cases_share_is_split_in_one_child() {
        let out = kids(ROLLS);
        let all: Vec<&String> = out.iter().filter(|c| c.contains("a_5 = t[i_5];") && c.contains("r_9 = k(a_9 + i_9);")).collect();
        assert_eq!(all.len(), 1, "{out:#?}");
        let c = all[0];
        assert!(c.contains("    s32 i_1;\n    s32 i_5;\n    s32 i_9;\n    s32 a_5;\n    s32 a_9;\n    s32 r_5;\n    s32 r_9;\n\n    switch"), "{c}");
        assert!(c.contains("            } else {\n                a_5 = u[i_5];\n            }\n            if (h(m, a_5)) {\n                r_5 = k(a_5);\n                g(r_5);"), "{c}");
        assert!(c.contains("        a_9 = u[m->n - 1];\n        i_9 = 0;") && c.contains("        } while (r_9 == 0);\n        g(r_9);"), "{c}");
        assert!(c.contains("            g(i_1);\n            i_1++;"), "{c}");
        // the one-name children are still there
        assert!(out.iter().any(|c| c.contains("i_5 = 0;") && c.contains("a = t[i_5];")), "{out:#?}");
    }

    #[test]
    fn one_shared_local_or_a_value_read_first_gets_no_combined_child() {
        // only the counter is shared: the one-name children say it already
        let one = ROLLS.replace("        a = u[m->n - 1];\n", "").replace("r = k(a + i);", "g(i);").replace("} while (r == 0);\n        g(r);", "} while (i < 3);");
        assert!(!kids(&one).iter().any(|c| c.contains("a_5")), "{:#?}", kids(&one));
        // a case that reads `a` before writing it keeps `a` whole; the others still split together
        let read = ROLLS.replace("        a = u[m->n - 1];\n", "        g(a);\n");
        let out = kids(&read);
        assert!(!out.iter().any(|c| c.contains("a_5") || c.contains("a_9")), "{out:#?}");
        assert!(out.iter().any(|c| c.contains("r_5 = k(a);") && c.contains("r_9 = k(a + i_9);")), "{out:#?}");
    }
}
