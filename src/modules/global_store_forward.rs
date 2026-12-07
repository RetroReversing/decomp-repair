//! global_store_forward.py: a temporary stored to a global and read back, written as the global itself.
//! Python iterates a `set` of temporaries when dropping their declarations; the removals are independent (each counts the
//! lines naming its own temporary), so insertion order is used here.
use super::csource::{blank, find, sub_with};
use super::wave3_m_util::{fullmatch, grp, join};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "global_store_forward";
const FAMILY_UNSIGNED: &str = "global_store_forward_unsigned";
const ID: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn re(p: &str, flags: u32) -> Regex { rx(&[&cs(p)], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn fm(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(p)], 0, t) }
fn has(p: &str, t: &[char], flags: u32) -> bool { re(p, flags).search(t, 0).is_some() }

fn signed(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "s8" => "u8", "char" => "unsigned char", "s16" => "u16", "signed char" => "unsigned char", "short" => "unsigned short",
        _ => return None,
    })
}

/// `_body(source, name)`: (opening, end, clean).
fn body(source: &[char], name: &[char]) -> Option<(usize, usize, Text)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let mut depth = 0i64;
    for i in opening..span.1.min(clean.len()) {
        depth += (clean[i] == '{') as i64 - (clean[i] == '}') as i64;
        if depth == 0 { return Some((opening, i + 1, clean)); }
    }
    None
}

struct Opt { local: Text, glob: Text, first: usize, store: usize, stop: usize }

fn forwards(lines: &[Text], globals: &[Text]) -> Vec<Opt> {
    let mut found = vec![];
    let joined: Text = lines.iter().enumerate().flat_map(|(i, l)| { let mut v = l.clone(); if i + 1 < lines.len() { v.push('\n'); } v }).collect();
    for (t_line, text) in lines.iter().enumerate() {
        let Some(m) = fm(&format!(r"\s*({ID})\s*=\s*([^;]+);\s*"), text) else { continue };
        let (local, expr) = (grp(text, &m, 1).unwrap().to_vec(), grp(text, &m, 2).unwrap().to_vec());
        if globals.contains(&local) { continue; }
        let l = st(&local);
        if has(r"[+\-*/&|^]=|\+\+|--", text, 0)
            || has(&format!(r"(?:^|[(,=;{{!~?:]|\breturn)\s*&\s*{l}\b"), &joined, MULTILINE) { continue; }
        let w1 = re(&format!(r"(?<![\w.>])\s*{l}\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)"), 0);
        let w2 = re(&format!(r"(?:\+\+|--)\s*{l}\b|\b{l}\s*(?:\+\+|--)"), 0);
        let writes: Vec<usize> = lines.iter().enumerate().filter(|(_, o)| w1.search(o, 0).is_some() || w2.search(o, 0).is_some()).map(|(i, _)| i).collect();
        if writes.is_empty() || writes[0] != t_line { continue; }
        let stop = if writes.len() > 1 { writes[1] } else { lines.len() };
        if stop < lines.len() {
            match fm(&format!(r"\s*{l}\s*=\s*([^;]+);\s*"), &lines[stop]) {
                Some(o) if !has(&format!(r"\b{l}\b"), grp(&lines[stop], &o, 1).unwrap(), 0) => {}
                _ => continue,
            }
        }
        let store_re = format!(r"\s*({ID})\s*=\s*{l}\s*;\s*");
        let stores: Vec<(usize, Text)> = lines.iter().enumerate().filter(|(i, _)| t_line < *i && *i < stop)
            .filter_map(|(i, o)| fm(&store_re, o).map(|s| (i, grp(o, &s, 1).unwrap().to_vec())))
            .filter(|(_, g)| globals.contains(g)).collect();
        if stores.len() != 1 { continue; }
        let (store, glob) = stores[0].clone();
        let g = st(&glob);
        // The value may read the global itself (`t = D + 1; D = t; if (t >= 5)`, a wrapping counter) as long as nothing
        // between the two lines reads it: written as `D = D + 1;` the read still comes before the store. Case: an N64
        // IDO 7.1 counter bump, 10 -> 0 once forwarded and m2c's `(unsigned long long)` cast dropped.
        let mention = format!(r"\b{g}\b");
        if has(&mention, &expr, 0) && lines[t_line + 1..store].iter().any(|l| has(&mention, l, 0)) { continue; }
        let between: Text = lines[t_line + 1..store].iter().enumerate().flat_map(|(i, l)| { let mut v = l.clone(); if i + 1 < store - t_line - 1 { v.push('\n'); } v }).collect();
        if has(&format!(r"\b{g}\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)"), &between, 0) { continue; }
        found.push(Opt { local, glob, first: t_line, store, stop });
    }
    found
}

fn split_nl(t: &[char]) -> Vec<Text> {
    let mut out = vec![vec![]];
    for &c in t { if c == '\n' { out.push(vec![]); } else { out.last_mut().unwrap().push(c); } }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((opening, end, clean)) = body(source, name) else { return vec![] };
    let outside = &clean[..opening];
    let mut types: Vec<(Text, Text)> = vec![];
    for m in re(&format!(r"^[ \t]*extern\s+([\w ]+?)\s+({ID})\s*;"), MULTILINE).find_all(outside) {
        let (g, ty) = (grp(outside, &m, 2).unwrap().to_vec(), super::csource::strip(grp(outside, &m, 1).unwrap()).to_vec());
        match types.iter_mut().find(|(k, _)| *k == g) { Some(e) => e.1 = ty, None => types.push((g, ty)) }
    }
    if types.is_empty() { return vec![]; }
    let (head, bod, tail) = (&source[..opening + 1], &source[opening + 1..end - 1], &source[end - 1..]);
    let lines = split_nl(bod);
    let comment = re(r"//.*|/\*.*?\*/", 0);
    let stripped: Vec<Text> = lines.iter().map(|l| {
        let (mut out, mut last) = (vec![], 0);
        for m in comment.find_all(l) { out.extend_from_slice(&l[last..m[0].unwrap()]); last = m[1].unwrap(); }
        out.extend_from_slice(&l[last..]);
        out
    }).collect();
    let names: Vec<Text> = types.iter().map(|(k, _)| k.clone()).collect();
    let options = forwards(&stripped, &names);
    if options.is_empty() { return vec![]; }

    let rewrite = |chosen: &[&Opt], unsigned: bool, narrow: bool| -> Text {
        let mut out: Vec<Option<Text>> = lines.iter().cloned().map(Some).collect();
        let mut decls: Vec<Text> = vec![];
        for o in chosen {
            let l = st(&o.local);
            let rhs = fm(&format!(r"(\s*){l}\s*=\s*([^;]+);\s*"), &stripped[o.first]).unwrap();
            let mut value = st(grp(&stripped[o.first], &rhs, 2).unwrap()).trim_end().to_string();
            if narrow {
                // m2c's 64-bit cast on a value stored to a 32-bit global says nothing the store doesn't
                for wide in ["(unsigned long long)", "(long long)", "(u64)", "(s64)"] {
                    if let Some(rest) = value.strip_prefix(wide) {
                        value = rest.trim_start().to_string();
                        break;
                    }
                }
            }
            out[o.first] = Some(cs(&format!("{}{} = {};", st(grp(&stripped[o.first], &rhs, 1).unwrap()), st(&o.glob), value)));
            out[o.store] = None;
            if !decls.contains(&o.local) { decls.push(o.local.clone()); }
        }
        for i in 0..out.len() {
            let Some(mut line) = out[i].clone() else { continue };
            for o in chosen {
                if o.first < i && i < o.stop {
                    line = sub_with(&re(&format!(r"\b{}\b", st(&o.local)), 0), &line, |_, _| o.glob.clone());
                }
            }
            out[i] = Some(line);
        }
        for local in &decls {
            let l = st(local);
            let w = re(&format!(r"\b{l}\b"), 0);
            let n = out.iter().filter(|x| matches!(x, Some(v) if !v.is_empty() && w.search(v, 0).is_some())).count();
            if n == 1 {
                let decl = format!(r"\s*[\w ]+\s+\*?{l}\s*;\s*");
                out.retain(|x| match x { None => true, Some(v) => fm(&decl, v).is_none() });
            }
        }
        let kept: Vec<Text> = out.into_iter().flatten().collect();
        let mut joined = vec![];
        for (i, k) in kept.iter().enumerate() { if i > 0 { joined.push('\n'); } joined.extend_from_slice(k); }
        let mut text = join(&[head, &joined, tail]);
        if unsigned {
            for o in chosen {
                let kind = &types.iter().rev().find(|(k, _)| *k == o.glob).unwrap().1;
                if let Some(to) = signed(&st(kind)) {
                    let pat = format!(r"^([ \t]*extern\s+){}(\s+{}\s*;)", st(&escape(kind)), st(&o.glob));
                    text = sub_with(&re(&pat, MULTILINE), &text, |t, m| join(&[super::csource::grp(t, m, 1).unwrap_or(&[]), &cs(to), super::csource::grp(t, m, 2).unwrap_or(&[])]));
                }
            }
        }
        text
    };
    // `grp` of csource takes a slice of captures
    let mut result: Vec<(Text, Text)> = vec![];
    let mut groups: Vec<Vec<&Opt>> = options.iter().map(|o| vec![o]).collect();
    if options.len() > 1 { groups.push(options.iter().collect()); }
    for chosen in &groups {
        let base = rewrite(chosen, false, false);
        result.push((cs(FAMILY), base.clone()));
        let widened = rewrite(chosen, true, false);
        if widened != base { result.push((cs(FAMILY_UNSIGNED), widened)); }
        let narrowed = rewrite(chosen, false, true);
        if narrowed != base { result.push((cs(FAMILY), narrowed)); }
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_store_forward.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_counter_that_reads_itself_is_forwarded_and_its_wide_cast_dropped() {
        let src = cs("extern s32 D;\nvoid f(void)\n{\n  s32 t;\n  t = (unsigned long long) (D + 1);\n  D = t;\n  if (t >= 5)\n  {\n    D = 0;\n  }\n}\n");
        let r: Vec<String> = variants(&src, &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        assert!(r.iter().any(|t| t.contains("  D = (D + 1);\n  if (D >= 5)") && !t.contains("s32 t;")), "{r:?}");
    }

    #[test]
    fn a_read_between_keeps_the_temporary() {
        let src = cs("extern s32 D;\nvoid f(void)\n{\n  s32 t;\n  t = D + 1;\n  g(D);\n  D = t;\n  h(t);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
