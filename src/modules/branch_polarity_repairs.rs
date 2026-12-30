//! branch_polarity_repairs.py: the other polarity of a branch the compiler lays out by the way the C is written. Complete.
use super::cs;
use super::csource::{blank, find, strip, sub};
use super::call_result_join_copy::statement_end;
use super::goto_structure_repairs::Arena;
use super::pattern_repairs::{close, close_paren, group, negate, re, re_m};
use super::wave24a_util::fullmatch;
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "branch_polarity";
const CHAIN_LIMIT: usize = 8;
const LIMIT: usize = 12;
const IDENT: &str = r"[A-Za-z_]\w*";

fn ch(s: &str) -> Text {
    s.chars().collect()
}

fn starts(t: &[char], p: &str) -> bool {
    t.iter().copied().take(p.chars().count()).eq(p.chars())
}

/// Whether the condition's top-level operator orders its two sides (`<`, `<=`, `>`, `>=`).
pub fn orders(condition: &[char]) -> bool {
    let mut depth = 0i64;
    for m in re(r"[()]|->|<<|>>|<=|>=|<|>").find_all(condition) {
        match condition[m[0].unwrap()..m[1].unwrap()].iter().collect::<String>().as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            "<" | "<=" | ">" | ">=" if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// `negate_any(condition)`: inverted, `None` for a condition with a side effect or a call. An ordered comparison is
/// written `!(a < b)`: `a >= b` is not its inverse when one side is a float that is not a number, and for integers the
/// compiler reads both alike.
pub fn negate_any(condition: &[char]) -> Option<Text> {
    let text = strip(condition);
    let plain = sub(&re(r"\b(?:sizeof|M2C_\w+)\s*\("), text, &['(']);
    if re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b{IDENT}\s*\(")).search(&plain, 0).is_some() {
        return None;
    }
    if text.first() == Some(&'!') {
        let inner = strip(&text[1..]);
        if inner.first() == Some(&'(') && close_paren(inner, 0) == Some(inner.len()) {
            return Some(strip(&inner[1..inner.len() - 1]).to_vec());
        }
        if fullmatch(r"\w+|\*?\(*\w+(?:->\w+|\[\w+\]|\.\w+)*\)*", inner).is_some() {
            return Some(inner.to_vec());
        }
    }
    if let Some(f) = negate(text) {
        if !f.is_empty() && !orders(text) {
            return Some(f);
        }
    }
    let mut out = ch("!(");
    out.extend_from_slice(text);
    out.push(')');
    Some(out)
}

fn block_end(clean: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in at..clean.len() {
        if clean[pos] == '{' {
            depth += 1;
        } else if clean[pos] == '}' {
            if depth == 0 {
                return Some(pos);
            }
            depth -= 1;
        }
    }
    None
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn pad_of(source: &[char], at: usize) -> Text {
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    vec![' '; at - line]
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn repeated_flag_variants(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(String, Text)> {
    let mut arena = Arena::empty();
    let Ok(list) = arena.parse(clean, opening + 1, end - 1) else { return vec![] };
    let ids = arena.lists[list].clone();
    let bit = re(r"(?<!&)&(?!&)\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\b");
    let mut order: Vec<Text> = vec![];
    let mut groups: HashMap<Text, Vec<(usize, super::goto_structure_repairs::Part, super::goto_structure_repairs::Part, usize, usize, Text)>> = HashMap::new();
    for (s, _) in arena.walked(&ids) {
        let st = &arena.sts[s];
        if st.kind != "if" {
            continue;
        }
        let (Some(then), Some(other)) = (st.then.clone(), st.other.clone()) else { continue };
        if !then.block {
            continue;
        }
        let (start, stop) = st.cond.unwrap();
        let cond = strip(&clean[start..stop]);
        if !starts(cond, "!(") || bit.search(cond, 0).is_none() {
            continue;
        }
        if source[start..stop] != clean[start..stop] {
            continue;
        }
        let Some(flipped) = negate_any(cond) else { continue };
        if flipped.is_empty() || flipped[0] == '!' {
            continue;
        }
        let key = squash(cond);
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push((s, then, other, start, stop, flipped));
    }
    let mut proposals = vec![];
    for key in order {
        let sites = &groups[&key];
        if sites.len() < 2 || sites.windows(2).any(|w| arena.sts[w[0].0].end > arena.sts[w[1].0].start) {
            continue;
        }
        let mut text = source.to_vec();
        for (s, then, other, start, stop, flipped) in sites.iter().rev() {
            let st = &arena.sts[*s];
            let mut arm = source[other.open..other.close].to_vec();
            if !other.block {
                let pad = pad_of(source, st.start);
                let mut a = ch("{\n");
                a.extend_from_slice(&pad);
                a.extend(ch("  "));
                a.extend_from_slice(&arm);
                a.push('\n');
                a.extend_from_slice(&pad);
                a.push('}');
                arm = a;
            }
            let swap = cat(&[flipped, &source[*stop..then.open], &arm, &source[then.close..other.open], &source[then.open..then.close]]);
            text = cat(&[&text[..*start], &swap, &text[st.end..]]);
        }
        proposals.push((FAMILY.to_string(), text));
    }
    proposals
}

fn shape(text: &[char]) -> Text {
    let a = sub(&re(r"\b\d\w*"), text, &['0']);
    let b = sub(&re(&format!(r"\b{IDENT}\b")), &a, &['x']);
    squash(&b)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    if clean[opening..end].contains(&'#') {
        return vec![];
    }
    let mut result = repeated_flag_variants(source, &clean, opening, end);
    let mut tails: Vec<(usize, usize, Text, Text)> = vec![];
    let mut chains: Vec<(String, Text)> = vec![];
    let mut add = |result: &mut Vec<(String, Text)>, text: Text| {
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((FAMILY.to_string(), text));
        }
    };
    let arm_re = re(r"\s*\{");
    let else_re = re(r"\s*else\s*\{");
    let chain_re = re(r"\s*else\b\s*(?=if\b)");
    let goto_re = re(&format!(r"\bgoto\s+({IDENT})\s*;\s*\}}$"));
    let labels = re_m(&format!(r"^[ \t]*{IDENT}:|\bcase\b|\bdefault\b"));
    let decls = re_m(r"^[ \t]*(?:u8|s8|u16|s16|s32|u32|f32|int|char|void)\b[^;()]*;");
    let cache_hit = re(&format!(r"^\s*(?:\(&({IDENT})\)|({IDENT}))\s*\[\s*{IDENT}\s*\]\s*!=\s*0\s*$"));
    for hit in re(r"\bif\s*\(").find_all(&clean[opening..end]) {
        let start = opening + hit[0].unwrap();
        let paren = opening + hit[1].unwrap() - 1;
        let Some(cond_end) = close_paren(&clean, paren).filter(|&c| c != 0) else { continue };
        let cond = &source[paren + 1..cond_end - 1];
        let Some(arm) = arm_re.match_at(&clean, cond_end) else { continue };
        let a = arm[1].unwrap() - 1;
        let Some(b) = close(&clean, a, '{', '}').filter(|&c| c != 0) else { continue };
        let other = else_re.match_at(&clean, b);
        let Some(flipped) = negate_any(cond) else { continue };
        if let Some(o) = other {
            let c = o[1].unwrap() - 1;
            let Some(d) = close(&clean, c, '{', '}').filter(|&d| d != 0) else { continue };
            if let Some(hit) = cache_hit.search(cond, 0) {
                let flag_index = if hit[2].is_some() { 1 } else { 2 };
                let flag: String = group(cond, &hit, flag_index).iter().collect();
                let publish = re(&format!(r"\b{flag}\b[^;\n]*\]\s*=\s*1\s*;"));
                let hit_body = &clean[a + 1..b - 1];
                if hit_body.iter().filter(|&&ch| ch == ';').count() == 1
                    && !hit_body.contains(&'{')
                    && publish.search(&clean[c + 1..d - 1], 0).is_some()
                {
                    let swap = cat(&[
                        &flipped, &source[cond_end - 1..a], &source[c..d], &source[b..c], &source[a..b],
                    ]);
                    tails.push((paren + 1, d, swap, ch(&format!("cache:{flag}"))));
                }
            }
            if negate(cond).map_or(false, |n| !n.is_empty()) {
                continue;
            }
            let text = cat(&[&source[..paren + 1], &flipped, &source[cond_end - 1..a], &source[c..d], &source[b..c], &source[a..b], &source[d..]]);
            add(&mut result, text);
            continue;
        }
        if let Some(chained) = chain_re.match_at(&clean, b) {
            let cs_ = chained[1].unwrap();
            if let Some(stop) = statement_end(&clean, cs_, end).filter(|&s| s != 0) {
                let indent = pad_of(source, start);
                let swap = cat(&[
                    &source[..paren + 1], &flipped, &source[cond_end - 1..a], &ch("{\n"), &indent, &ch("    "), &source[cs_..stop],
                    &ch("\n"), &indent, &ch("} else "), &source[a..b], &source[stop..],
                ]);
                chains.push((FAMILY.to_string(), swap));
            }
        }
        let then = &clean[a..b];
        if goto_re.search(then, 0).is_none() {
            continue;
        }
        let Some(tail_end) = block_end(&clean, b).filter(|&t| t != 0) else { continue };
        let rest = &clean[b..tail_end];
        if strip(rest).is_empty() || labels.search(rest, 0).is_some() || decls.search(rest, 0).is_some() {
            continue;
        }
        let indent = pad_of(source, start);
        let swap = cat(&[&flipped, &source[cond_end - 1..a], &ch("{"), &source[b..tail_end], &ch("}\n"), &indent, &ch("else "), &source[a..b]]);
        tails.push((paren + 1, tail_end, swap.clone(), shape(&clean[paren..tail_end])));
        add(&mut result, cat(&[&source[..paren + 1], &swap, &source[tail_end..]]));
    }
    let mut order: Vec<Text> = vec![];
    let mut groups: HashMap<Text, Vec<&(usize, usize, Text, Text)>> = HashMap::new();
    for t in &tails {
        if !groups.contains_key(&t.3) {
            order.push(t.3.clone());
        }
        groups.entry(t.3.clone()).or_default().push(t);
    }
    let mut combined: Vec<(String, Text)> = vec![];
    for key in order {
        let group = &groups[&key];
        if group.len() < 2 || group.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }
        let mut text = source.to_vec();
        for (begin, finish, swap, _) in group.iter().rev() {
            text = cat(&[&text[..*begin], swap, &text[*finish..]]);
        }
        if text != source && !combined.iter().any(|(_, t)| *t == text) {
            combined.push((FAMILY.to_string(), text));
        }
    }
    combined.extend(result);
    combined.truncate(LIMIT);
    chains.truncate(CHAIN_LIMIT);
    combined.extend(chains);
    combined
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_polarity_repairs.negate_any" => {
            let r = negate_any(&text(a[0]));
            Some(opt(r, |t| s(&t)))
        }
        "branch_polarity_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod repeated_cache_tests {
    use super::*;

    #[test]
    fn swaps_repeated_cache_miss_arms_together() {
        let source = cs(concat!(
            "void f(int i, int j) {\n",
            "if ((&valid)[i] != 0) {\n",
            "    x = cache[i];\n",
            "} else {\n",
            "    x = project(i);\n",
            "    cache[i] = x;\n",
            "    (&valid)[i] = 1;\n",
            "}\n",
            "if (valid[j] != 0) {\n",
            "    y = cache[j];\n",
            "} else {\n",
            "    y = project(j);\n",
            "    cache[j] = y;\n",
            "    valid[j] = 1;\n",
            "}\n",
            "}\n",
        ));
        let result = variants(&source, &cs("f"));
        assert!(result.iter().any(|(_, text)| {
            let text: String = text.iter().collect();
            text.contains("(&valid)[i] == 0") && text.contains("valid[j] == 0")
        }));
    }
}
