//! sequential_cursor_split.py: one cursor variable walked by several guarded `do` loops gets a fresh local per walk after
//! the first. Complete for every argument.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{grp, span, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "sequential_cursor_split";
const MAX_CHILDREN: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn walks(clean: &[char], part: &View) -> Vec<(Text, usize, usize)> {
    let start_re = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=\s*[^;{{}}]+;\s*if\s*\(\s*\1\s*(?:!=\s*(?:NULL|0)\s*)?\)\s*\{{"
    ));
    let do_re = re(r"\bdo\s*\{");
    let mut found = vec![];
    for hit in finditer(&start_re, clean, part.opening + 1, part.end) {
        let Some(shut) = close(clean, hit[1].unwrap() - 1, '{', '}') else { continue };
        let inside = slice(clean, hit[1].unwrap(), shut - 1);
        let var = grp(clean, &hit, 1).unwrap();
        let v = esc(var);
        if do_re.search(inside, 0).is_none()
            || re(&format!(r"(?<![\w.>]){v}\s*=\s*[^;]*{v}\b[^;]*;")).search(inside, 0).is_none()
        {
            continue;
        }
        found.push((var.to_vec(), hit[0].unwrap(), shut));
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let all = walks(clean, &part);
    let mut out = vec![];
    let mut vars: Vec<Text> = vec![];
    for w in &all {
        if !vars.contains(&w.0) {
            vars.push(w.0.clone());
        }
    }
    for var in vars {
        let mut mine: Vec<&(Text, usize, usize)> = all.iter().filter(|w| w.0 == var).collect();
        if mine.len() < 2 {
            continue;
        }
        let v = esc(&var);
        let mention = re(&format!(r"(?<![\w.>]){v}\b"));
        let base = part.opening + 1;
        let mut outside: Text = slice(clean, base, part.end).to_vec();
        mine.sort_by_key(|w| std::cmp::Reverse(w.1));
        for w in &mine {
            let (a, b) = (w.1 - base, w.2 - base);
            let mut next: Text = outside[..a.min(outside.len())].to_vec();
            next.extend(std::iter::repeat(' ').take(w.2 - w.1));
            next.extend_from_slice(slice_from(&outside, b));
            outside = next;
        }
        mine.sort_by_key(|w| w.1);
        let region = slice(clean, base, part.end);
        let Some(d) = re_m(&format!(r"^([ \t]*)((?:\w+[ \t]+)+\**[ \t]*){v}[ \t]*;[ \t]*\n")).search(region, 0) else { continue };
        let (ds, de) = (d[0].unwrap(), d[1].unwrap());
        let mut rest: Text = slice(&outside, 0, ds).to_vec();
        rest.extend_from_slice(slice_from(&outside, de));
        if mention.search(&rest, 0).is_some() {
            continue;
        }
        let (lead, ty) = (grp(region, &d, 1).unwrap(), grp(region, &d, 2).unwrap());
        for (k, w) in mine[1..].iter().enumerate() {
            let number = k + 2;
            let (start, end) = (w.1, w.2);
            let mk = |n: usize| {
                let mut f = var.clone();
                f.extend(cs(&format!("_{n}")));
                f
            };
            let mut n = number;
            let mut fresh = mk(n);
            while re(&format!(r"\b{}\b", esc(&fresh))).search(clean, 0).is_some() {
                n += 1;
                fresh = mk(n);
            }
            let renamed = sub(&mention, &fresh, slice(source, start, end), 0);
            let at = base + de;
            let mut line: Text = lead.to_vec();
            line.extend_from_slice(ty);
            line.extend_from_slice(&fresh);
            line.extend(cs(";\n"));
            let edits: Vec<Edit> = vec![(start, end, renamed), (at, at, line)];
            out.push((cs(FAMILY), edit(source, &edits)));
            if out.len() >= MAX_CHILDREN {
                return out;
            }
        }
    }
    let _ = (span, re_m);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sequential_cursor_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
