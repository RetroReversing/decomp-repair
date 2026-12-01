//! carried_store_arms_repairs.py: a store m2c made once after an if/else, from a variable each arm set last, written in each arm.
//! Complete for every argument; `None` ("keep the Python") only for a literal in a non-ASCII digit spelling.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "carried_store_arms";
const IDENT: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn range(kind: &str) -> Option<(i128, i128)> {
    Some(match kind {
        "u8" | "unsigned char" => (0, 0xFF),
        "s8" | "signed char" => (-0x80, 0x7F),
        "u16" | "unsigned short" => (0, 0xFFFF),
        "s16" | "short" => (-0x8000, 0x7FFF),
        "u32" => (0, 0xFFFF_FFFF),
        "s32" | "int" => (-0x8000_0000, 0x7FFF_FFFF),
        _ => return None,
    })
}

/// `_literal_held(text, kind)`; `Err` for a literal Python's `int` reads but ASCII does not.
fn literal_held(text: &[char], kind: &[char]) -> Result<bool, ()> {
    let Some(hit) = fullmatch(&[&cs(r"(-?)(0[xX][0-9a-fA-F]+|[1-9]\d*|0)")], 0, text) else { return Ok(false) };
    let k: String = kind.iter().collect();
    let Some((low, high)) = range(&k) else { return Ok(false) };
    let digits: String = group(text, &hit, 2).iter().collect();
    if !digits.is_ascii() { return Err(()); }
    let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(h) => u128::from_str_radix(h, 16),
        None => digits.parse::<u128>(),
    };
    let Ok(value) = value else { return Ok(false) }; // beyond 128 bits: outside every range
    if value > i128::MAX as u128 { return Ok(false); }
    let value = if group(text, &hit, 1).is_empty() { value as i128 } else { -(value as i128) };
    Ok(low <= value && value <= high)
}

fn opening_brace(text: &[char], closing: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in (0..=closing).rev() {
        depth += (text[pos] == '}') as i64 - (text[pos] == '{') as i64;
        if depth == 0 { return Some(pos); }
    }
    None
}

fn words(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() { out.push(' '); }
        out.extend_from_slice(w);
    }
    out
}

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }

struct Last { start: usize, end: usize, vs: usize, ve: usize, indent: Text }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let body = &clean[opening..end];
    let store_re = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<lhs>[^;={{}}\n]+?)\s*=(?!=)\s*(?P<var>{IDENT})\s*;[ \t]*\n"));
    let (g_lhs, g_var) = (store_re.names["lhs"], store_re.names["var"]);
    let mut result: Vec<(String, Text)> = vec![];
    for store in finditer(&store_re, body, 0, body.len()) {
        let var = group(body, &store, g_var).to_vec();
        let lhs = strip(group(body, &store, g_lhs)).to_vec();
        let v = esc(&var);
        let word = re(&format!(r"\b{v}\b"));
        if var == lhs || word.search(&lhs, 0).is_some() { continue; }
        let at = opening + store.get(0).copied().flatten().unwrap();
        let before = rstrip(&clean[..at]);
        if before.last() != Some(&'}') { continue; }
        let else_close = before.len();
        let Some(else_open) = opening_brace(&clean, else_close - 1) else { continue };
        let else_re = re(r"\belse\s*$");
        let Some(kw) = else_re.search(&clean[..else_open], 0) else { continue };
        let else_kw = kw[0].unwrap();
        let if_close = rstrip(&clean[..else_kw]).len();
        if if_close == 0 || clean[if_close - 1] != '}' { continue; }
        let Some(if_open) = opening_brace(&clean, if_close - 1) else { continue };
        let arms = [(if_open + 1, if_close - 1), (else_open + 1, else_close - 1)];
        let last_re = re_m(&format!(r"^([ \t]*){v}\s*=(?!=)\s*([^;]+);\s*$"));
        let mut lasts: Vec<Last> = vec![];
        let mut ok = true;
        for (a, b) in arms {
            let arm = slice(&clean, a, b);
            let Some(l) = last_re.search(arm, 0) else { ok = false; break };
            if !strip(&arm[l[1].unwrap()..]).is_empty() { ok = false; break; }
            let (s2, e2) = span(&l, 2);
            let semi = arm[e2..].iter().position(|&c| c == ';').map(|p| e2 + p + 1).unwrap_or(0);
            lasts.push(Last { start: a + l[0].unwrap(), end: a + semi, vs: a + s2, ve: a + e2, indent: group(arm, &l, 1).to_vec() });
        }
        if !ok || lasts.is_empty() { continue; }
        // the variable appears nowhere else in the function (its declaration aside)
        let follow = re(&format!(r"(?P<indent>[ \t]*)(?P<lhs>[^;={{}}\n]+?)\s*=(?!=)\s*{v}\s*;[ \t]*\n"));
        let mut run: Vec<(Caps, usize)> = vec![(store.clone(), g_lhs)];
        loop {
            let from = run.last().unwrap().0[1].unwrap();
            match follow.match_at(body, from) {
                Some(hit) if re(&format!(r"\b{v}\b")).search(group(body, &hit, follow.names["lhs"]), 0).is_none() => run.push((hit, follow.names["lhs"])),
                _ => break,
            }
        }
        let run_end = opening + run.last().unwrap().0[1].unwrap();
        let mentions: Vec<usize> = re(&format!(r"(?<![\w.>]){v}\b")).find_all(body).iter().map(|m| m[0].unwrap() + opening).collect();
        let declared = re_m(&format!(r"^[ \t]*(?P<kind>[\w ]+?)\s+\**{v}\s*;[ \t]*\n")).search(slice(&clean, opening, if_open), 0);
        let decl_re = re_m(&format!(r"^[ \t]*(?P<kind>[\w ]+?)\s+\**{v}\s*;[ \t]*\n"));
        let decl_span = declared.as_ref().map(|d| (opening + d[0].unwrap(), opening + d[1].unwrap()));
        let inside: Vec<usize> = mentions.iter().copied().filter(|p| lasts.iter().any(|l| l.start <= *p && *p < l.end)).collect();
        let others = mentions.iter().any(|p| !inside.contains(p) && !(at <= *p && *p < run_end) && !decl_span.is_some_and(|(a, b)| a <= *p && *p < b));
        if inside.len() != 2 || others { continue; }
        let targets: Vec<Text> = run.iter().map(|(h, g)| strip(&source[opening + h[2 * g].unwrap()..opening + h[2 * g + 1].unwrap()]).to_vec()).collect();
        let mut edits: Vec<(usize, usize, Text)> = vec![(opening + store[0].unwrap(), run_end, vec![])];
        let mut kept = false;
        let kind = declared.as_ref().map(|d| words(group(slice(&clean, opening, if_open), d, decl_re.names["kind"])));
        for l in &lasts {
            let value = strip(&source[l.vs..l.ve]).to_vec();
            let line = |t: &[char], v: &[char]| -> Text { [t.to_vec(), cs(" = "), v.to_vec(), cs(";")].concat() };
            let lines: Vec<Text> = if targets.len() == 1 {
                vec![line(&targets[0], &value)]
            } else if let Some(k) = kind.as_ref().filter(|k| literal_held(&value, k).unwrap_or(true)) {
                if literal_held(&value, k).is_err() { return None; }
                targets.iter().map(|t| line(t, &value)).collect()
            } else {
                kept = true;
                let mut v = vec![line(&var, &value)];
                v.extend(targets.iter().map(|t| line(t, &var)));
                v
            };
            let mut joined: Text = vec![];
            for (i, ln) in lines.iter().enumerate() {
                if i > 0 { joined.push('\n'); }
                joined.extend_from_slice(&l.indent);
                joined.extend_from_slice(ln);
            }
            edits.push((l.start, l.end, joined));
        }
        if let Some((a, b)) = decl_span { if !kept { edits.push((a, b, vec![])); } }
        edits.sort();
        let mut text = source.to_vec();
        for (a, b, new) in edits.into_iter().rev() {
            let (a2, b2) = (a.min(text.len()), b.min(text.len()));
            let mut out = text[..a2].to_vec();
            out.extend_from_slice(&new);
            out.extend_from_slice(&text[b2..]);
            text = out;
        }
        result.push((FAMILY.to_string(), text));
        if result.len() >= 3 { break; }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "carried_store_arms_repairs.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".into()),
        },
        _ => None,
    }
}
