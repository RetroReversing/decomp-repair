//! join_store_split_repairs.py: a global updated through a shared temporary, stored back directly on each arm.
//! Fully ported (never `None`).
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn s(t: &[char]) -> String { t.iter().collect() }
fn g<'a>(t: &'a [char], c: &Caps, n: usize) -> Option<&'a [char]> { csource::grp(t, c, n) }
fn gs(t: &[char], c: &Caps, n: usize) -> String { g(t, c, n).map(s).unwrap_or_default() }

fn locals(body: &[char]) -> Vec<Text> {
    let mut names: Vec<Text> = vec![];
    let decl = re(r"^[ \t]*(?:register\s+)?(?:(?:unsigned|signed|long|short|const|volatile|struct|union|enum)\s+)*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?\s+([^;(){}=]*(?:=[^;]*)?);", MULTILINE);
    let name = re(r"\s*\**\s*(\w+)", 0);
    for d in decl.find_all(body) {
        let group = g(body, &d, 1).unwrap();
        for part in group.split(|&c| c == ',') {
            if let Some(m) = name.match_at(part, 0) {
                let n = part[m[2].unwrap()..m[3].unwrap()].to_vec();
                if !names.contains(&n) { names.push(n); }
            }
        }
    }
    names
}

fn block_end(clean: &[char], at: usize) -> usize {
    let mut depth = 0;
    for i in at..clean.len() {
        if clean[i] == '{' { depth += 1 }
        else if clean[i] == '}' {
            if depth == 0 { return i; }
            depth -= 1;
        }
    }
    clean.len()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((start, end)) = csource::find(source, name) else { return vec![] };
    let body = &source[start..end];
    let clean_full = csource::blank(source);
    let clean = &clean_full[start..end];
    let declared = locals(body);
    let store_rx = re(r"^([ \t]*(?:\w+:\s*)?)(\w+) = (\w+);[ \t]*$", MULTILINE);
    for store in store_rx.find_all(clean) {
        let (target, temp) = (g(clean, &store, 2).unwrap(), g(clean, &store, 3).unwrap());
        if !declared.iter().any(|d| d == temp) || declared.iter().any(|d| d == target) || temp == target { continue; }
        let (t, tg) = (s(temp), s(target));
        let before = &clean[..store[0].unwrap()];
        let feeds_all = re(&format!(r"^([ \t]*)({t}) = ([^;\n]*\b{tg}\b[^;\n]*);(?:[ \t]*\n?[ \t]*{t} ([-+|&^]|<<|>>)= ([^;\n]+);)?"), MULTILINE).find_all(before);
        let pairs = re(&format!(r"^([ \t]*)({t}) = ({tg});\s*{t} ([-+|&^]|<<|>>)= ([^;\n]+);"), MULTILINE).find_all(before);
        let spans: Vec<usize> = pairs.iter().map(|m| m[0].unwrap()).collect();
        let feeds: Vec<&Caps> = feeds_all.iter().filter(|m| spans.contains(&m[0].unwrap()) || m[8].is_none()).collect();
        if feeds.len() < 2 { continue; }
        // The temporary's value goes to the global alone: nothing else reads it, and nothing between an arm and the store
        // reads the global or calls something that might.
        let held = |at: usize| feeds.iter().any(|f| f[0].unwrap() <= at && at < f[1].unwrap());
        let declaration = re(&format!(r"(?:^|[;{{}}])\s*(?!(?:return|goto)\b)[A-Za-z_][\w ]*?[\s*]+{t}\s*;"), MULTILINE);
        let declared_at: Vec<(usize, usize)> = declaration.find_all(before).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        let read_elsewhere = re(&format!(r"\b{t}\b"), 0).find_all(before).iter().any(|m| {
            let at = m[0].unwrap();
            !held(at) && !declared_at.iter().any(|&(a, b)| a <= at && at < b)
        });
        let from = feeds.iter().map(|f| f[0].unwrap()).min().unwrap_or(0);
        let watched = re(&format!(r"\b{tg}\b|\b(?!(?:if|while|switch|sizeof)\b)[A-Za-z_]\w*\s*\("), 0);
        if read_elsewhere || watched.find_all(before).iter().any(|m| m[0].unwrap() >= from && !held(m[0].unwrap())) {
            continue;
        }
        let send = store[1].unwrap();
        let mut stop = block_end(clean, send);
        let ends = re(r"\b(?:case|default|break|return)\b", 0).search(csource::sl(clean, send, stop), 0);
        if let Some(e) = ends { stop = send + e[0].unwrap(); }
        // past the `return` or `break` too: `return g(t);` reads it
        if re(&format!(r"\b{t}\b"), 0).search(&clean[send..], 0).is_some() { continue; }
        let label = re(r"(\w+):\s*$", 0).search(g(clean, &store, 1).unwrap(), 0).map(|m| gs(g(clean, &store, 1).unwrap(), &m, 1));
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for m in &feeds {
            let (ind, expr) = (gs(clean, m, 1), gs(clean, m, 3));
            let text = if m[8].is_some() {
                format!("{ind}{tg} = {expr} {} {};", gs(clean, m, 4), gs(clean, m, 5))
            } else {
                format!("{ind}{tg} = {expr};")
            };
            edits.push((m[0].unwrap(), m[1].unwrap(), cs(&text)));
        }
        let lead = g(clean, &store, 1).unwrap();
        edits.push((store[0].unwrap(), send, if csource::strip(lead).is_empty() { vec![] } else { join(&[lead, &cs(";")]) }));
        if let Some(label) = &label {
            let tail = csource::sub(&re(r"^[ \t]*\w+:[ \t]*\n?", MULTILINE), &strip_nl(csource::sl(body, send, stop)), &[]);
            let rest = &clean[send..];
            let pat = re(&format!(r"^([ \t]*)if \(([^\n]*)\) \{{\s*{t} = ([^;\n]*\b{tg}\b[^;\n]*);\s*\}} else \{{\s*goto (\w+);\s*\}}\s*goto {label};"), MULTILINE);
            for m in pat.find_all(rest) {
                let target_label = gs(rest, &m, 4);
                let tester = re(&format!(r"{target_label}:\s*$"), 0);
                let Some(feed) = feeds.iter().find(|f| tester.search(&clean[..f[0].unwrap()], 0).is_some()) else { continue };
                let other = if feed[8].is_some() { format!("{} {} {}", gs(clean, feed, 3), gs(clean, feed, 4), gs(clean, feed, 5)) } else { gs(clean, feed, 3) };
                let ind = gs(rest, &m, 1);
                let text = format!("{ind}if ({}) {{\n{ind}    {tg} = {};\n{ind}}} else {{\n{ind}    {tg} = {other};\n{ind}}}\n", gs(rest, &m, 2), gs(rest, &m, 3));
                edits.push((send + m[0].unwrap(), send + m[1].unwrap(), join(&[&cs(&text), &tail])));
            }
        }
        edits.sort_by(|a, b| b.cmp(a));
        let mut out = body.to_vec();
        for (lo, hi, text) in edits { out = join(&[&out[..lo], &text, &out[hi..]]); }
        let result = join(&[&source[..start], &out, &source[end..]]);
        if result != source { return vec![(cs("join_store_split"), result)]; }
    }
    vec![]
}

fn strip_nl(t: &[char]) -> Text {
    let a = t.iter().position(|&c| c != '\n').unwrap_or(t.len());
    let b = t.iter().rposition(|&c| c != '\n').map_or(a, |p| p + 1);
    t[a..b].to_vec()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_store_split_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_temporary_read_after_it_is_set_stays() {
        let src = "void f(s32 a) {\n    s32 v;\n    if (a) {\n        v = D >> 1;\n    } else {\n        v = D * 2;\n    }\n    D = v;\n}\n";
        assert_eq!(variants(&cs(src), &cs("f")).len(), 1);
        let returned = src.replace("    D = v;\n", "    D = v;\n    return g(v);\n");
        assert!(variants(&cs(&returned), &cs("f")).is_empty());
        for extra in ["        if (!(v & 4)) {\n            g();\n        }\n", "        g();\n"] {
            let changed = src.replace("        v = D >> 1;\n", &format!("        v = D >> 1;\n{extra}"));
            assert!(variants(&cs(&changed), &cs("f")).is_empty(), "{extra}");
        }
    }
}
