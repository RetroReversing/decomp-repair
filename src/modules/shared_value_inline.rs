//! shared_value_inline.py: every temporary that only holds an index, its scaled form or the element it reads, written
//! out at each read. Complete for every argument.
use super::csource::{blank, find, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "shared_value_inline";
const TYPES: [&str; 6] = ["s32", "u32", "s16", "u16", "s8", "u8"];

fn block_close(clean: &[char], position: usize, end: usize) -> usize {
    let mut depth = 0;
    for at in position..end {
        if clean[at] == '{' { depth += 1; } else if clean[at] == '}' {
            if depth == 0 { return at; }
            depth -= 1;
        }
    }
    end
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn assigned(word: &str, text: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){word}(?:\s*\.\s*{IDENT})?(?:\s*\[[^\]]*\])?\s*(?:=(?!=)|[-+*/|&^]=|<<=|>>=|\+\+|--)|(?:\+\+|--|(?<![\w)\]\s&])\s*&(?!&)|\(\s*&(?!&)|,\s*&(?!&))\s*{word}\b")).search(text, 0).is_some()
}

fn full(pattern: &str, t: &[char]) -> bool { fullmatch(&[&cs(pattern)], 0, t).is_some() }

/// `_one(source, name)`: `source` with the first qualifying local written out.
fn one(source: &[char], name: &[char]) -> Option<Text> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}')?;
    let header = slice(&clean, sp.0, opening);
    let body = slice(&clean, opening, end);
    let mut parameters: Vec<Text> = vec![];
    for m in re(&format!(r"\b(?:s32|u32|int|s16|u16|s8|u8)\s+({IDENT})\s*(?=[,)])")).find_all(header) { parameters.push(group(header, &m, 1).to_vec()); }
    let mut locals: Vec<Text> = vec![];
    for m in re_m(&format!(r"^[ \t]*(?!return\b|goto\b|else\b){IDENT}[ \t]+({IDENT})[ \t]*(?:\[[^\]]*\])?[ \t]*;")).find_all(body) { locals.push(group(body, &m, 1).to_vec()); }
    let decl = re_m(&format!(r"^[ \t]*(?:s32|u32|int)\s+(?P<name>{IDENT})\s*;[ \t]*\n"));
    let dn = decl.names["name"];
    let value_re = re_m_free();
    for declared in finditer(&decl, &clean, opening, end) {
        let local = group(&clean, &declared, dn).to_vec();
        let l: String = local.iter().collect();
        let sets_re = re_m(&format!(r"^[ \t]*{l}\s*=(?!=)\s*(?P<value>[^;{{}}\n]+);[ \t]*\n"));
        let gv = sets_re.names["value"];
        let sets: Vec<Vec<Option<usize>>> = sets_re.find_all(slice(&clean, 0, end)).into_iter().filter(|s| s[0].unwrap() > opening).collect();
        if sets.len() != 1 { continue; }
        let found = &sets[0];
        let (fs, fe) = span(found, 0);
        let value = strip(group(&clean, found, gv));
        if !full(&value_re, value) || re(r"(?:^|[(+\-*&|<>\[])\s*[*&]|[A-Za-z_]\w*\s*\(").search(value, 0).is_some() { continue; }
        let mut words: Vec<Text> = vec![];
        for m in re(&format!(r"(?<![\w.])({IDENT})")).find_all(value) {
            let w = group(value, &m, 1).to_vec();
            if !TYPES.iter().any(|t| cs(t) == w) && !words.contains(&w) { words.push(w); }
        }
        if words.contains(&local) || !words.iter().all(|w| parameters.contains(w) || locals.contains(w)) { continue; }
        let rest = slice(&clean, fe, end);
        let ws: Vec<String> = words.iter().map(|w| w.iter().collect()).collect();
        let before_rest: Text = [slice(&clean, opening, fs), rest].concat();
        if ws.iter().any(|w| assigned(w, rest)) || assigned(&l, &before_rest) { continue; }
        if ws.iter().any(|w| re(&format!(r"(?<![\w.]){w}\.{IDENT}\b(?!\s*\[)")).search(body, 0).is_some()) { continue; }
        let stop = block_close(&clean, fe, end);
        let (ds, de) = span(&declared, 0);
        let mentions: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){}\b", escape(&local).iter().collect::<String>()))
            .find_all(slice(&clean, 0, end)).into_iter().map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(s, _)| s > opening && !(ds <= s && s < de) && !(fs <= s && s < fe)).collect();
        if mentions.is_empty() || mentions.iter().any(|&(s, _)| !(fe <= s && s < stop)) { continue; }
        let (vs, ve) = span(found, gv);
        let mut written: Text = strip(slice(source, vs, ve)).to_vec();
        // the local's type takes part in every comparison and shift; an operand of the other signedness would not give it
        let kind = st(&clean[ds..de]);
        let signed = !kind.trim_start().starts_with("u32");
        let other = words.iter().any(|w| {
            let w: String = w.iter().collect();
            re(&format!(r"\bu32\s+{w}\b")).search(&clean[sp.0..end], 0).is_some() == signed
        });
        if !full(&format!(r"\w+(?:\.{IDENT})?(?:\[[^\[\]]*\])?"), &written) {
            written = [cs("("), written, cs(")")].concat();
        }
        // it matters where the value is compared, divided or shifted down (`< 3U` is unsigned either way)
        let local: String = clean[ds..de].iter().rev().skip_while(|c| !c.is_alphanumeric() && **c != '_').take_while(|c| c.is_alphanumeric() || **c == '_').collect::<Vec<_>>().into_iter().rev().collect();
        let sensitive = st(&clean[sp.0..end]).split([';', '{', '}']).any(|statement| {
            let ops = statement.replace("->", ".").replace("<<", "*");
            ops.contains(['<', '>', '/', '%']) && re(r"\d[uU]\b").search(&cs(&ops), 0).is_none() && re(&format!(r"\b{local}\b")).search(&cs(&ops), 0).is_some()
        });
        if other && sensitive {
            written = [cs(if signed { "((s32) " } else { "((u32) " }), written, cs(")")].concat();
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![(ds, de, vec![]), (fs, fe, vec![])];
        edits.extend(mentions.iter().map(|&(a, b)| (a, b, written.clone())));
        edits.sort();
        let mut text = source.to_vec();
        for (a, b, r) in edits.into_iter().rev() {
            let mut o = slice(&text, 0, a).to_vec();
            o.extend(r);
            o.extend_from_slice(super::pattern_repairs::slice_from(&text, b));
            text = o;
        }
        return Some(text);
    }
    None
}

fn re_m_free() -> String {
    r"(?:[A-Za-z_][\w]*(?:\.[A-Za-z_]\w*)?|0[xX][0-9A-Fa-f]+|\d+|<<|>>|[\s+\-*&|\[\]()])+".to_string()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let (mut text, mut changed) = (source.to_vec(), 0);
    for _ in 0..24 {
        match one(&text, name) { Some(t) => { text = t; changed += 1; } None => break }
    }
    if changed > 1 { vec![(FAMILY.to_string(), text)] } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_value_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unsigned_value_keeps_the_signed_locals_comparison() {
        let src = "void f(u32 arg0) {\n    s32 temp_s0;\n    s32 temp_s1;\n\n    temp_s0 = arg0 >> 0x11;\n    temp_s1 = temp_s0 * 4;\n    if (D_80001000 < temp_s0) {\n        g(temp_s1);\n    }\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(out[0].contains("if (D_80001000 < ((s32) (arg0 >> 0x11))) {"), "{out:?}");
    }
}
