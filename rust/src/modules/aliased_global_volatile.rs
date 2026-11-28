//! aliased_global_volatile.py: a global counter or flag reached through a pointer or `*&` spelling: read by name and declared `volatile`.
//!
//! `variants(source, name)` mirrors the Python module over `&[char]` code-point slices. Total on valid string inputs;
//! `"ni"` is returned only when wire arguments are missing or `"none"`.
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close, re, re_m, Edit};
use super::wave10_p_util::{gn, gspan};
use super::wave3_m_util::find_ch;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;

const FAMILY: &str = "aliased_global_volatile";
const LIMIT: usize = 4;
const SCALAR: &str = r"(?:(?:unsigned|signed)\s+)?(?:u8|s8|u16|s16|u32|s32|int|short|char|long)(?:\s+(?:int|long|short|char))?";
const BINDS_TIGHTER: &str = r"(?!\s*(?:\[|\(|\.|->|\+\+|--))";

fn extern_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re_m(&format!(
            r"^[ \t]*extern\s+(?P<type>{SCALAR})\s+(?P<g>[A-Za-z_]\w*)\s*;"
        ))
    })
}

fn body_guard_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^[ \t]*#|\b(?:asm|__asm__)\b"))
}

fn wrapped_left_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<=[;{}])\s*(\()\s*$"))
}

fn wrapped_right_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\)"))
}

fn split_ws(t: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut cur = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn aliases(
    clean: &[char],
    opening: usize,
    end: usize,
    kind: &[char],
    glob: &[char],
) -> Vec<((usize, usize), (usize, usize), Vec<(usize, usize)>)> {
    let words: Vec<String> = split_ws(kind)
        .into_iter()
        .map(|w| escape(&w).into_iter().collect())
        .collect();
    let words_pat = words.join(r"\s+");
    let esc_g: String = escape(glob).into_iter().collect();
    let decl_re = re_m(&format!(
        r"^[ \t]*{words_pat}\s*\*\s*(?P<p>[A-Za-z_]\w*)\s*;[ \t]*\n?"
    ));
    let mut out = vec![];
    let prefix = &clean[..end];
    let body = &clean[opening..end];
    for decl in decl_re.find_all(prefix) {
        let decl_start = decl[0].unwrap();
        let decl_end = decl[1].unwrap();
        if decl_start < opening {
            continue;
        }
        let pointer = gn(prefix, &decl, &decl_re, "p");
        let esc_p: String = escape(&pointer).into_iter().collect();
        let sets = re_m(&format!(
            r"^[ \t]*{esc_p}\s*=\s*&\s*{esc_g}\s*;[ \t]*\n?"
        ))
        .find_all(prefix);
        if sets.len() != 1 {
            continue;
        }
        let derefs: Vec<(usize, usize)> = re(&format!(r"\*\s*\b{esc_p}\b{BINDS_TIGHTER}"))
            .find_all(body)
            .into_iter()
            .map(|m| (opening + m[0].unwrap(), opening + m[1].unwrap()))
            .filter(|&(a, _)| !(decl_start <= a && a < decl_end))
            .collect();
        let uses = re(&format!(r"(?<![\w.>])\b{esc_p}\b")).find_all(body).len();
        if !derefs.is_empty() && uses == derefs.len() + 2 {
            out.push((
                (decl_start, decl_end),
                (sets[0][0].unwrap(), sets[0][1].unwrap()),
                derefs,
            ));
        }
    }
    out
}

fn named(clean: &[char], spans: &[(usize, usize)], glob: &[char]) -> Vec<Edit> {
    let wl = wrapped_left_rx();
    let wr = wrapped_right_rx();
    let mut edits = vec![];
    for &(mut start, mut finish) in spans {
        if let (Some(l), Some(r)) = (wl.search(&clean[..start], 0), wr.match_at(&clean[finish..], 0)) {
            start = l[2].unwrap();
            finish += r[1].unwrap();
        }
        edits.push((start, finish, glob.to_vec()));
    }
    edits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span_.0, span_.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 || body_guard_rx().search(&clean[opening..end], 0).is_some() {
        return vec![];
    }
    let body = &clean[opening..end];
    let ext_re = extern_rx();
    let mut result = vec![];
    for decl in ext_re.find_all(&clean[..span_.0]) {
        let glob = gn(&clean, &decl, &ext_re, "g");
        let kind = gn(&clean, &decl, &ext_re, "type");
        let type_start = gspan(&decl, &ext_re, "type").unwrap().0;
        let esc_g: String = escape(&glob).into_iter().collect();
        if re_m(&format!(r"^[ \t]*#\s*define[^\n]*\b{esc_g}\b"))
            .search(&clean, 0)
            .is_some()
        {
            continue;
        }
        let mut spans: Vec<(usize, usize)> = vec![];
        let mut edits: Vec<Edit> = vec![];
        let mut taken: Vec<(usize, usize)> = vec![];
        for (declared, assigned, derefs) in aliases(&clean, opening, end, &kind, &glob) {
            edits.push((declared.0, declared.1, vec![]));
            edits.push((assigned.0, assigned.1, vec![]));
            spans.extend(derefs);
            taken.push(assigned);
        }
        for m in re(&format!(
            r"\*\s*(?:\(\s*&\s*{esc_g}\s*\)|&\s*{esc_g}\b){BINDS_TIGHTER}"
        ))
        .find_all(body)
        {
            spans.push((opening + m[0].unwrap(), opening + m[1].unwrap()));
        }
        if spans.is_empty() {
            continue;
        }
        let mut covered = spans.clone();
        covered.extend_from_slice(&taken);
        let escaped = re(&format!(r"(?<!&)&\s*{esc_g}\b"))
            .find_all(body)
            .into_iter()
            .any(|m| {
                let pos = opening + m[0].unwrap();
                !covered.iter().any(|&(a, b)| a <= pos && pos < b)
            });
        let shadowed = re_m(&format!(r"^[ \t]*{SCALAR}\s*\**\s*{esc_g}\b"))
            .search(body, 0)
            .is_some();
        let accesses = spans.len()
            + re(&format!(r"(?<![\w.>&])\b{esc_g}\b(?!\s*\[)"))
                .find_all(body)
                .len();
        if escaped || shadowed || accesses < 2 {
            continue;
        }
        edits.extend(named(&clean, &spans, &glob));
        edits.push((type_start, type_start, cs("volatile ")));
        result.push((FAMILY.to_string(), edit(source, &edits)));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "aliased_global_volatile.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".to_string());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
