//! scoped_global_reset.py: the target's ordering for a guarded cluster of global resets.
use super::jutil::*;
use super::scoped_cursor_entry::strip_comments;
use super::{cs, csource, rx};
use crate::pyre::Regex;

const FAMILY: &str = "scoped_global_reset";
const ID: &str = r"[A-Za-z_]\w*";

fn shape() -> Regex {
    let p = format!(
        r"\bif\s*\(\s*{ID}\s*!=\s*0\s*\)\s*{{\s*(?P<first>(?P<a>{ID})\s*=\s*0\s*;)\s*(?P<b>{ID})\s*=\s*0\s*;\s*(?P<c>{ID})\s*=\s*0\s*;\s*{{\s*s32\s+(?P<local1>{ID})\s*=\s*(?P<load1>{ID})\s*;\s*s32\s+(?P<local2>{ID})\s*=\s*(?P<load2>{ID})\s*;\s*{ID}\s*=\s*(?P=local1)\s*;\s*{ID}\s*=\s*(?P=local2)\s*;\s*}}\s*(?P<flag>{ID})\s*=\s*0\s*;\s*{ID}\s*=\s*0\s*;\s*if\s*\(\s*(?P<count>{ID})\s*>\s*0\s*\)"
    );
    rx(&[&cs(&p)], 0)
}

pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if arch != Some(cs("mips").as_slice()) {
        return vec![];
    }
    let Some(span) = csource::find(source, name) else { return vec![] };
    let clean = csource::blank(source);
    let mem = rx(&[&cs(&format!(r"\b(sb|lw|sw)\s+(\$\w+),\s*%lo\(({ID})\)\(\$\w+\)"))], 0);
    let stripped = strip_comments(asm);
    let memory: Vec<[Vec<char>; 3]> = mem
        .find_all(&stripped)
        .iter()
        .map(|m| [group(&stripped, m, 1).unwrap().to_vec(), group(&stripped, m, 2).unwrap().to_vec(), group(&stripped, m, 3).unwrap().to_vec()])
        .collect();
    let re = shape();
    for hit in finditer(&re, &clean, span.0 as isize, span.1) {
        let g = |k: &str| named(&re, &clean, &hit, k).unwrap().to_vec();
        let (first, second, third, flag, count) = (g("a"), g("b"), g("c"), g("flag"), g("count"));
        let mut set = vec![first.clone(), second.clone(), third.clone(), flag.clone(), count.clone()];
        set.sort();
        set.dedup();
        if set.len() != 5 {
            continue;
        }
        let mut declarations: Vec<(Vec<char>, usize)> = vec![];
        for (symbol, kind) in [(&first, "s8|u8"), (&second, "s8|u8"), (&third, "s8|u8"), (&flag, "s32"), (&count, "s32")] {
            let r = rx(&[&cs(r"\bextern\s+(?P<type>"), &cs(kind), &cs(r")\s+"), symbol, &cs(r"\s*;")], 0);
            if let Some(m) = r.search(sl(&clean, 0, span.0), 0) {
                let at = m[2 * r.names["type"]].unwrap();
                declarations.push((symbol.clone(), at));
            }
        }
        if declarations.len() != 5 {
            continue;
        }
        let (load1, load2) = (g("load1"), g("load2"));
        let zero = cs("$zero");
        let (sb, lw, sw) = (cs("sb"), cs("lw"), cs("sw"));
        let ok = (0..memory.len().saturating_sub(8)).any(|i| {
            let seq = &memory[i..i + 9];
            seq[0][0] == sb && seq[0][1] == zero && seq[0][2] == first
                && seq[1][0] == sb && seq[1][1] == zero && seq[1][2] == second
                && seq[2][0] == sb && seq[2][1] == zero
                && seq[3][0] == lw && seq[3][2] == load1
                && seq[4][0] == lw && seq[4][2] == load2
                && seq[5][0] == sw && seq[6][0] == sw
                && seq[7][0] == lw
                && seq[8][0] == sw && seq[8][1] == zero && seq[8][2] == flag
        });
        if !ok {
            continue;
        }
        let (a, b) = named_span(&re, &hit, "first").unwrap();
        let scoped = join(&[&source[..a], &cs("do { "), &source[a..b], &cs(" } while (0);"), &source[b..]]);
        let mut combined = scoped.clone();
        let mut ats: Vec<usize> = [&third, &flag, &count].iter().map(|k| declarations.iter().find(|(s, _)| s == *k).unwrap().1).collect();
        ats.sort();
        ats.reverse();
        for at in ats {
            combined = join(&[&combined[..at], &cs("volatile "), &combined[at..]]);
        }
        return vec![(cs(FAMILY), combined), (cs(FAMILY), scoped)];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "scoped_global_reset.variants" => {
            let arch = opt_text(a[2]);
            Some(variants_out(Some(variants(&text(a[0]), &text(a[1]), arch.as_deref(), &text(a[3])))))
        }
        _ => None,
    }
}
