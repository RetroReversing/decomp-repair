//! halfword_store_scheduling.py: pair a signed halfword load and its scheduled word store on old MIPS GCC.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::Regex;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";
const FLAG: &str = "-fno-schedule-insns";

fn address(name: &str) -> String {
    format!(r"(?P<{name}>{IDENT})(?:\s*\+\s*{IDENT})?")
}

fn pat(s: &str) -> Regex {
    rx(&[&cs(s)], 0)
}

fn span_of(c: &[Option<usize>], n: usize) -> (usize, usize) {
    (c[2 * n].unwrap(), c[2 * n + 1].unwrap())
}

/// `probes(proj, fn, profile)` with `proj['arch']`, `fn['best_source']`, `fn['name']`, `fn.get('asm')`,
/// `profile['toolchain']` and `profile['flags']` passed apart. Returns [(flags, child)].
pub fn probes(arch: &[char], source: &[char], name: &[char], asm: &[char], toolchain: &[char], flags: &[Text]) -> Vec<(Vec<Text>, Text)> {
    if arch != cs("mips") || toolchain != cs("gcc-2.7.2-kmc") {
        return vec![];
    }
    let span = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    // re.sub(r'/\*[^\n]*?\*/', '', asm)
    let comment = pat(r"/\*[^\n]*?\*/");
    let mut target: Text = vec![];
    let mut at = 0;
    for m in comment.find_all(asm) {
        target.extend_from_slice(&asm[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    target.extend_from_slice(&asm[at..]);
    let t_re = pat(&format!(
        r"\blh\s+(\$\w+),\s*%lo\(({IDENT})\)\(\$\w+\)\s*\n(?:[^\S\n]*(?:addiu|addu|lui)\s+[^\n]+\n){{0,6}}[^\S\n]*sw\s+\1,\s*%lo\(({IDENT})\)\(\$\w+\)"
    ));
    let mut pairs: Vec<(Text, Text)> = vec![];
    for h in t_re.find_all(&target) {
        let (a, b) = span_of(&h, 2);
        let (c, d) = span_of(&h, 3);
        let p = (target[a..b].to_vec(), target[c..d].to_vec());
        if !pairs.contains(&p) {
            pairs.push(p);
        }
    }
    if pairs.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let flag = cs(FLAG);
    let mut new_flags: Vec<Text> = flags.iter().filter(|f| **f != cs("-fschedule-insns") && **f != flag).cloned().collect();
    new_flags.push(flag);
    let load_re = pat(&format!(
        r"\b(?P<value>{IDENT})\s*=\s*\*\s*\(\s*(?P<type>volatile\s+s32)\s*\*\s*\)\s*\(\s*{}\s*\)\s*;",
        address("src")
    ));
    let limited = &clean[..span.1];
    let step = format!(r"(?:\s*{IDENT}\s*(?:\+\+|\+=\s*(?:0[xX][\da-fA-F]+|\d+))\s*;)*");
    let mut result = vec![];
    let (mut pos, mut adv) = (span.0, false);
    while let Some(load) = load_re.search_from(limited, pos, adv) {
        let (ls, le) = span_of(&load, 0);
        adv = le == ls;
        pos = le;
        let (vs, ve) = span_of(&load, 1);
        let value = &clean[vs..ve];
        let (ts, te) = span_of(&load, 2);
        let (ss, se) = span_of(&load, 3);
        let src = &clean[ss..se];
        let value_s: String = value.iter().collect();
        let store_re = pat(&format!(
            r"{step}\s*\*\s*\(\s*(?P<type>s32)\s*\*\s*\)\s*\(\s*{}\s*\)\s*=\s*{value_s}\s*;",
            address("dst")
        ));
        if let Some(store) = store_re.match_at(limited, le) {
            let (st, _) = span_of(&store, 1);
            let (ds, de) = span_of(&store, 2);
            let dst = &clean[ds..de];
            if pairs.iter().any(|(a, b)| a[..] == *src && b[..] == *dst) {
                let between = &clean[le..st];
                let word = pat(&format!(r"\b{value_s}\b"));
                if word.search(between, 0).is_none() {
                    let mut child: Text = source[..ts].to_vec();
                    child.extend(cs("s16"));
                    child.extend_from_slice(&source[te..st]);
                    child.extend(cs("volatile "));
                    child.extend_from_slice(&source[st..]);
                    result.push((new_flags.clone(), child));
                    if result.len() == 2 {
                        break;
                    }
                }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_store_scheduling.probes" => {
            let asm = if a[3] == "none" { vec![] } else { text(a[3]) };
            let flags: Vec<Text> = items(a[5]).iter().map(|f| text(f)).collect();
            let r = probes(&text(a[0]), &text(a[1]), &text(a[2]), &asm, &text(a[4]), &flags);
            Some(list(&r, |(f, c)| tuple(&[tuple(&f.iter().map(|x| s(x)).collect::<Vec<_>>()), s(c)])))
        }
        _ => None,
    }
}
