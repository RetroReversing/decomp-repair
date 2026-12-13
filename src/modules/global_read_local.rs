//! global_read_local.py: a global read again after stores through a pointer, held in a local read before the first store.
//! `variants(source, name, header='')` is complete for every argument.
use super::csource::sub;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;

const FAMILY: &str = "global_read_local";
const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_]\w*";
type Text = Vec<char>;

fn store_rx() -> Regex {
    re(&format!(r"^[ \t]*(?:\(\s*\*\s*\(|\*\s*\(*\s*{ID}|{ID}\s*\[[^\]\n]*\])[^=\n;]*?(?<![=!<>])(?:[-+|&^*]|<<|>>)?=(?!=)"))
}
fn member_store_rx() -> Regex {
    re(&format!(r"^[ \t]*[^=;\n]*->\s*{ID}[\s)]*(?:\[[^\]\n]*\])?[\s)]*(?<![=!<>])(?:[-+|&^*]|<<|>>)?=(?!=)"))
}

/// `_globals(text)`: `{name: type}` of the `extern` integer globals, first-seen order, a later type replacing an earlier.
fn globals(text: &[char]) -> Vec<(Text, Text)> {
    let rx = re_m(&format!(
        r"^[ \t]*extern\s+((?:(?:unsigned|signed|const|volatile)\s+)*(?:[su](?:8|16|32)|char|short|int|long))\s+({ID})\s*;"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&rx, text, 0, text.len()) {
        let (kind, name) = (group(text, &m, 1).to_vec(), group(text, &m, 2).to_vec());
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = kind,
            None => out.push((name, kind)),
        }
    }
    out
}

struct Line {
    start: usize,
    stop: usize,
    depth: i64,
    text: Text,
}

fn lines(clean: &[char], opening: usize, end: usize) -> Vec<Line> {
    let (mut out, mut depth, mut at) = (vec![], 0i64, opening + 1);
    for line in slice(clean, opening + 1, end.saturating_sub(1)).split(|&c| c == '\n') {
        out.push(Line { start: at, stop: at + line.len(), depth, text: line.to_vec() });
        depth += line.iter().filter(|&&c| c == '{').count() as i64 - line.iter().filter(|&&c| c == '}').count() as i64;
        at += line.len() + 1;
    }
    out
}

fn simple(text: &[char], call: &Regex) -> bool {
    let t = super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(text));
    !t.is_empty() && t.last() == Some(&';') && !text.contains(&'{') && !text.contains(&'}') && call.search(text, 0).is_none()
}

fn runs<'a>(lines: &'a [Line], call: &Regex) -> Vec<Vec<&'a Line>> {
    let (mut out, mut run): (Vec<Vec<&Line>>, Vec<&Line>) = (vec![], vec![]);
    for item in lines {
        let ok = simple(&item.text, call);
        if ok && (run.is_empty() || run.last().unwrap().depth == item.depth) {
            run.push(item);
            continue;
        }
        if !run.is_empty() {
            out.push(std::mem::take(&mut run));
        }
        run = if ok { vec![item] } else { vec![] };
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

fn assigned_rx(name: &str) -> Regex {
    re(&format!(r"\s*{name}\s*(?:[-+|&^*/%]|<<|>>)?=(?!=)"))
}

fn reads(name: &str, text: &[char]) -> usize {
    let taken = re(&format!(r"(?&)\s*{name}\b")).search(text, 0).is_some();
    if assigned_rx(name).match_at(text, 0).is_some() || taken {
        return 0;
    }
    re(&format!(r"(?<![\w.]){name}\b")).find_all(text).len()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut ctx = header.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(slice(&part.clean, 0, part.opening));
    let names = globals(&ctx);
    if names.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let used: BTreeSet<Text> = re(ID).find_all(slice(&part.clean, part.opening, part.end)).iter().map(|m| slice(&part.clean, part.opening, part.end)[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let (store, member) = (store_rx(), member_store_rx());
    let call = re(&format!(r"\b(?!(?:sizeof|if|while|for|switch|return)\b){ID}\s*\("));
    let all = lines(&part.clean, part.opening, part.end);
    let dedupe = |v: Vec<(Text, Text)>| {
        let mut o: Vec<(Text, Text)> = vec![];
        for x in v {
            if !o.contains(&x) {
                o.push(x);
            }
        }
        o
    };
    for run in runs(&all, &call) {
        let stores: Vec<usize> = (0..run.len()).filter(|&i| store.match_at(&run[i].text, 0).is_some() || member.match_at(&run[i].text, 0).is_some()).collect();
        if stores.is_empty() {
            continue;
        }
        let first = stores[0];
        for (glob, kind) in &names {
            let gs: String = escape(glob).iter().collect();
            let held: Text = cs("held_").into_iter().chain(glob.iter().copied()).collect();
            if !used.contains(glob) || used.contains(&held) {
                continue;
            }
            let amp = re(&format!(r"(?&)\s*{gs}\b"));
            let asg = assigned_rx(&gs);
            if run.iter().any(|item| asg.match_at(&item.text, 0).is_some() || amp.search(&item.text, 0).is_some()) {
                continue;
            }
            let reading: Vec<usize> = (0..run.len()).filter(|&i| reads(&gs, &run[i].text) != 0).collect();
            let after: Vec<usize> = reading.iter().copied().filter(|&i| i > first).collect();
            if after.len() < 2 && !(!reading.is_empty() && reading[0] <= first && reading.len() >= 2 && !after.is_empty()) {
                continue;
            }
            let wh = first.min(reading[0]);
            let local = held;
            let line = run[wh];
            let indent: Text = slice(source, line.start, line.stop).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
            let mut seen: Vec<Vec<usize>> = vec![];
            let mut stops = vec![run.len()];
            stops.extend(stores.iter().rev().copied().filter(|&i| i > first));
            for stop in stops {
                let chosen: Vec<usize> = reading.iter().copied().filter(|&i| wh <= i && i < stop).collect();
                if seen.contains(&chosen) || chosen.iter().filter(|&&i| i > first).count() < 2 {
                    continue;
                }
                seen.push(chosen.clone());
                let mut head = indent.clone();
                head.extend(&local);
                head.extend(cs(" = "));
                head.extend(glob);
                head.extend(cs(";\n"));
                let mut decl = cs("\n    ");
                decl.extend(kind);
                decl.push(' ');
                decl.extend(&local);
                decl.push(';');
                let mut edits = vec![(line.start, line.start, head), (part.opening + 1, part.opening + 1, decl)];
                let word = re(&format!(r"(?<![\w.]){gs}\b"));
                for &i in &chosen {
                    let item = run[i];
                    edits.push((item.start, item.stop, sub(&word, slice(source, item.start, item.stop), &local)));
                }
                out.push((cs(FAMILY), edit(source, &edits)));
                if out.len() >= LIMIT {
                    return dedupe(out);
                }
            }
        }
    }
    dedupe(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_read_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
