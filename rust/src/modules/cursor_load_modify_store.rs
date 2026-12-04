//! cursor_load_modify_store.py: a global cursor stepped as `p = G++;` across an intervening store, written as a read
//! before it and a step and write-back after. Complete; `variants` answers `ni` where Python raises.
use super::arm_block_support::statements;
use super::hand_found_support::{blocks, calls_in, declare, declaring, fresh, instructions, mentions_of, simple, store_target, LOADS, STORES};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, lstrip, re, re_m};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "cursor_load_modify_store";
const LIMIT: usize = 4;
const MAX_HOIST: usize = 2;

fn esc(n: &[char]) -> String {
    escape(n).iter().collect()
}

fn reloc_symbol(operand: &[char]) -> Option<Text> {
    let r = re(&format!(r"%lo\(\s*({IDENT})\s*(?:\+\s*((?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*))?[^)]*\)\((\$\w+)\)"));
    r.search(operand, 0).map(|m| group(operand, &m, 1).to_vec())
}

/// `evidence(asm)`: the globals the target loads, stores something else past, and stores back to, in that order.
pub fn evidence(asm: &[char]) -> Vec<Text> {
    let ops = instructions(asm);
    let mut found: Vec<Text> = vec![];
    let mut loaded: Vec<(Text, usize)> = vec![];
    for (index, (op, args)) in ops.iter().enumerate() {
        if args.len() != 2 { continue; }
        let op: String = op.iter().collect();
        let hit = reloc_symbol(&args[1]);
        if LOADS.contains(&op.as_str()) {
            if let Some(h) = &hit {
                if !loaded.iter().any(|l| &l.0 == h) { loaded.push((h.clone(), index)); }
            }
        }
        if STORES.contains(&op.as_str()) {
            let Some(symbol) = hit else { continue };
            let Some(l) = loaded.iter().find(|l| l.0 == symbol) else { continue };
            let between = &ops[l.1 + 1..index];
            let other = between.iter().any(|(o, a)| {
                let o: String = o.iter().collect();
                STORES.contains(&o.as_str()) && a.len() == 2 && reloc_symbol(&a[1]).as_ref() != Some(&symbol)
            });
            if other && !found.contains(&symbol) { found.push(symbol); }
        }
    }
    found
}

fn plain_store(text: &[char], g: &[char]) -> bool {
    if !simple(text) || !calls_in(text, &[cs("M2C_FIELD"), cs("sizeof")]).is_empty() || !mentions_of(text, g).is_empty() {
        return false;
    }
    let Some(stored) = store_target(text) else { return false };
    fullmatch(&[&cs(IDENT)], 0, &stored.0).is_some() || lstrip(&stored.0).starts_with(&cs("M2C_FIELD("))
}

fn blank_header(header: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < header.len() {
        if header[i] == '/' && header.get(i + 1) == Some(&'*') {
            if let Some(j) = (i + 2..header.len().saturating_sub(1)).find(|&j| header[j] == '*' && header[j + 1] == '/') {
                out.push(' ');
                i = j + 2;
                continue;
            }
        }
        if header[i] == '/' && header.get(i + 1) == Some(&'/') {
            out.push(' ');
            while i < header.len() && header[i] != '\n' { i += 1; }
            continue;
        }
        out.push(header[i]);
        i += 1;
    }
    out
}

fn line_indent(source: &[char], at: usize) -> Text {
    let start = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `variants(source, name, header='', arch='mips', asm='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    if arch != cs("mips").as_slice() { return Some(vec![]); }
    let wanted = evidence(asm);
    let part = if !wanted.is_empty() { view(source, name) } else { None };
    let Some(part) = part else { return Some(vec![]) };
    let clean = &part.clean;
    let ident = re(IDENT);
    let mut taken: Vec<Text> = vec![];
    for t in [source, header] {
        for m in ident.find_all(t) { taken.push(group(t, &m, 0).to_vec()); }
    }
    let mut children: Vec<Text> = vec![];
    for (lo, hi) in blocks(&part)? {
        let spans = statements(clean, lo as isize, hi as isize)?;
        for (index, &(start, end)) in spans.iter().enumerate() {
            let piece = strip(&clean[start..end]);
            let Some(hit) = fullmatch(&[&cs(&format!(r"({IDENT})\s*=\s*({IDENT})\s*\+\+\s*;"))], 0, piece) else { continue };
            let (p, g) = (group(piece, &hit, 1).to_vec(), group(piece, &hit, 2).to_vec());
            if !wanted.contains(&g) || p == g { continue; }
            let mut hay = clean[..part.opening].to_vec();
            hay.push('\n');
            hay.extend(blank_header(header));
            let decl_re = re_m(&format!(r"^[ \t]*extern\s+([^;()]+?)\s*\b{}\s*;", esc(&g)));
            let Some(declared) = decl_re.search(&hay, 0) else { continue };
            let ty = group(&hay, &declared, 1).to_vec();
            if ty.iter().any(|&c| c == '[' || c == ']') { continue; }
            let q = fresh(&g, &taken, &cs("q"));
            let declaration = declare(source, &part, &[declaring(&ty, &q)])?;
            for count in 1..=MAX_HOIST {
                if index < count { break; }
                let above = &spans[index - count..index];
                if !above.iter().all(|&(a, b)| plain_store(&clean[a..b], &g)) { break; }
                let first = spans[index - count].0;
                let indent = line_indent(source, first);
                let here = line_indent(source, start);
                let mut text = p.clone();
                text.extend(cs(" = "));
                text.extend_from_slice(&q);
                text.extend(cs("++;\n"));
                text.extend_from_slice(&here);
                text.extend_from_slice(&g);
                text.extend(cs(" = "));
                text.extend_from_slice(&q);
                text.push(';');
                let mut pre = q.clone();
                pre.extend(cs(" = "));
                pre.extend_from_slice(&g);
                pre.extend(cs(";\n"));
                pre.extend_from_slice(&indent);
                let t = edit(source, &[declaration.clone(), (first, first, pre), (start, end, text)]);
                if !children.contains(&t) { children.push(t); }
            }
        }
    }
    Some(children.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_load_modify_store.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
