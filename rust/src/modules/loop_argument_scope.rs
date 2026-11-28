//! loop_argument_scope.py: statements of an innermost loop in blocks of their own, with some arguments held in locals
//! of the block.
//!
//! `variants(source, name, header='')` mirrors the Python module over `&[char]` code-point slices. Total on valid
//! string inputs; returns `None` (`"ni"`) only when wire arguments are missing or `"none"`.
use super::c_scan::normal;
use super::call_global_stage::plain_calls;
use super::csource::{find, rfind_char, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{lstrip, re, slice, slice_from, Edit};
use super::wave10_p_util::{fm, gn, gno};
use super::cs;
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
type HeldItem = (usize, usize, Text, Text);
type ScopedItem = (usize, usize, Vec<HeldItem>);

const FAMILY: &str = "loop_argument_scope";
const LIMIT: usize = 6;
const TYPE_PAT: &str = r"(?:(?:unsigned|signed)\s+)?(?!return\b|goto\b|else\b|volatile\b|extern\b|typedef\b)[A-Za-z_]\w*";

fn extern_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\bextern\s+(?P<type>{TYPE_PAT})(?P<stars>[\s*]+)(?P<name>{IDENT})\s*;"
        ))
    })
}

fn declared_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"(?<![\w.>])(?P<type>{TYPE_PAT})(?:\s+|\s*\*[\s*]*)(?P<name>{IDENT})\s*(?=[;=,)])"
        ))
    })
}

fn shift_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        fm(
            &format!(r"\s*(?P<name>{IDENT})\s*(?:<<|>>)\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*"),
            0,
        )
    })
}

fn loop_head_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:(?P<head>while|for)\s*\(|do\s*\{)"))
}

fn brace_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}

fn ident_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}

fn written_assign_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"({IDENT})\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])?=(?!=))")))
}

fn written_pre_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?:\+\+|--)\s*({IDENT})")))
}

fn loop_bodies(part: &View) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let head_re = loop_head_rx();
    let brace_re = brace_rx();
    let mut found = vec![];
    for hit in head_re.find_all(region) {
        let mut at = part.opening + hit[1].unwrap() - 1;
        if gno(region, &hit, head_re, "head").is_some() {
            let mut depth = 0i64;
            while at < part.end {
                depth += (clean[at] == '(') as i64;
                depth -= (clean[at] == ')') as i64;
                if depth == 0 {
                    break;
                }
                at += 1;
            }
            let Some(brace) = brace_re.match_at(slice_from(clean, at + 1), 0) else {
                continue;
            };
            at = at + 1 + brace[1].unwrap() - 1;
        }
        let mut depth = 0i64;
        let mut close = at;
        while close < part.end {
            depth += (clean[close] == '{') as i64;
            depth -= (clean[close] == '}') as i64;
            if depth == 0 {
                break;
            }
            close += 1;
        }
        found.push((at, close));
    }
    found
        .iter()
        .copied()
        .filter(|&(a, b)| !found.iter().any(|&(c, d)| a < c && d < b))
        .collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let bodies = loop_bodies(&part);
    if bodies.is_empty() {
        return vec![];
    }

    let ext_re = extern_rx();
    let mut externs: Vec<(Text, Text)> = vec![];
    for text in [header, source] {
        for hit in ext_re.find_all(text) {
            let mut raw = gn(text, &hit, ext_re, "type");
            raw.push(' ');
            raw.extend(gn(text, &hit, ext_re, "stars"));
            let kind = normal(&raw);
            let var_name = gn(text, &hit, ext_re, "name");
            match externs.iter_mut().find(|(n, _)| *n == var_name) {
                Some((_, v)) => *v = kind,
                None => externs.push((var_name, kind)),
            }
        }
    }

    let own = find(source, name).unwrap().0;
    let decl_re = declared_rx();
    let decl_region = slice(&part.clean, own, part.end);
    let mut declared: Vec<(Text, Text)> = vec![];
    for hit in decl_re.find_all(decl_region) {
        let var_name = gn(decl_region, &hit, decl_re, "name");
        let kind = normal(&gn(decl_region, &hit, decl_re, "type"));
        match declared.iter_mut().find(|(n, _)| *n == var_name) {
            Some((_, v)) => *v = kind,
            None => declared.push((var_name, kind)),
        }
    }

    let mut both_text = Vec::with_capacity(source.len() + header.len());
    both_text.extend_from_slice(source);
    both_text.extend_from_slice(header);
    let taken: BTreeSet<Text> = ident_rx()
        .find_all(&both_text)
        .into_iter()
        .map(|m| both_text[m[0].unwrap()..m[1].unwrap()].to_vec())
        .collect();

    let w_assign = written_assign_rx();
    let w_pre = written_pre_rx();
    let sh_re = shift_rx();
    let mut statements: Vec<(usize, usize, Vec<HeldItem>, Vec<HeldItem>)> = vec![];
    for (start, end, _, spans) in plain_calls(&part, &[]) {
        if !bodies.iter().any(|&(a, b)| a < start && start < b) {
            continue;
        }
        let arguments: Vec<&[char]> = spans.iter().map(|&(a, b)| slice(&part.clean, a, b)).collect();
        let mut written: BTreeSet<Text> = BTreeSet::new();
        for &arg in &arguments {
            for m in w_assign.find_all(arg) {
                written.insert(arg[m[2].unwrap()..m[3].unwrap()].to_vec());
            }
            for m in w_pre.find_all(arg) {
                written.insert(arg[m[2].unwrap()..m[3].unwrap()].to_vec());
            }
        }
        let mut held_global: Vec<HeldItem> = vec![];
        let mut held_shift: Vec<HeldItem> = vec![];
        for (&(a, b), &arg) in spans.iter().zip(arguments.iter()) {
            let word = strip(arg);
            let shift = sh_re.match_at(arg, 0);
            if let Some((_, ext_kind)) = externs.iter().find(|(n, _)| n.as_slice() == word) {
                if !written.contains(word) && !declared.iter().any(|(n, _)| n.as_slice() == word) {
                    let mut base = word.to_vec();
                    base.extend(cs("_held"));
                    held_global.push((a, b, ext_kind.clone(), base));
                }
            } else if let Some(sh) = shift {
                let sh_name = gn(arg, &sh, sh_re, "name");
                if let Some((_, decl_kind)) = declared.iter().find(|(n, _)| *n == sh_name) {
                    if !written.contains(&sh_name) {
                        let mut base = sh_name;
                        base.extend(cs("_shift"));
                        held_shift.push((a, b, decl_kind.clone(), base));
                    }
                }
            }
        }
        if !held_global.is_empty() || !held_shift.is_empty() {
            statements.push((start, end + 2, held_global, held_shift));
        }
    }
    statements.truncate(LIMIT);

    let scoped = |items: &[ScopedItem]| -> Text {
        let mut changes: Vec<Edit> = vec![];
        let mut used = taken.clone();
        for (start, end, args) in items {
            let first = (rfind_char(source, '\n', *start) + 1) as usize;
            let prefix = slice(source, first, *start);
            let indent: &[char] = if strip(prefix).is_empty() { prefix } else { &[] };
            let mut lines: Text = vec![];
            for (a, b, kind, base) in args {
                let mut fresh = base.clone();
                let mut count = 2usize;
                while used.contains(&fresh) {
                    fresh = base.clone();
                    fresh.extend(cs(&count.to_string()));
                    count += 1;
                }
                used.insert(fresh.clone());
                lines.extend_from_slice(indent);
                lines.extend(cs("    "));
                lines.extend_from_slice(kind);
                if kind.last() != Some(&'*') {
                    lines.push(' ');
                }
                lines.extend_from_slice(&fresh);
                lines.extend(cs(" = "));
                lines.extend_from_slice(strip(slice(source, *a, *b)));
                lines.extend(cs(";\n"));

                let raw_arg = slice(source, *a, *b);
                let lead_len = raw_arg.len() - lstrip(raw_arg).len();
                let mut repl = raw_arg[..lead_len].to_vec();
                repl.extend_from_slice(&fresh);
                changes.push((*a, *b, repl));
            }
            let mut open_ins = cs("{\n");
            open_ins.extend(lines);
            open_ins.extend_from_slice(indent);
            open_ins.extend(cs("    "));
            changes.push((*start, *start, open_ins));
            let mut close_ins = cs("\n");
            close_ins.extend_from_slice(indent);
            close_ins.push('}');
            changes.push((*end, *end, close_ins));
        }
        edit(source, &changes)
    };

    let both = |item: &(usize, usize, Vec<HeldItem>, Vec<HeldItem>)| -> ScopedItem {
        let mut combined = Vec::with_capacity(item.2.len() + item.3.len());
        combined.extend(item.2.iter().cloned());
        combined.extend(item.3.iter().cloned());
        combined.sort_by(|x, y| (x.0, x.1, &x.2, &x.3).cmp(&(y.0, y.1, &y.2, &y.3)));
        (item.0, item.1, combined)
    };

    let mut children: Vec<Text> = vec![];
    if statements.len() > 1 {
        let all_items: Vec<ScopedItem> = statements.iter().map(both).collect();
        children.push(scoped(&all_items));
    }
    if statements.len() > 2 {
        for i in 0..statements.len() {
            for j in i + 1..statements.len() {
                children.push(scoped(&[both(&statements[i]), both(&statements[j])]));
            }
        }
    }
    for item in &statements {
        if !item.2.is_empty() && !item.3.is_empty() {
            children.push(scoped(&[both(item)]));
        }
        if !item.2.is_empty() {
            children.push(scoped(&[(item.0, item.1, item.2.clone())]));
        }
        if !item.3.is_empty() {
            children.push(scoped(&[(item.0, item.1, item.3.clone())]));
        }
    }

    let mut out: Vec<(String, Text)> = vec![];
    for text in children {
        if !text.is_empty() && !out.iter().any(|(_, existing)| existing == &text) {
            out.push((FAMILY.to_string(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_argument_scope.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (a.len() > 2 && a[2] == "none") {
                return Some("ni".to_string());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
