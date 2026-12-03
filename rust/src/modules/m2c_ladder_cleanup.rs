//! m2c_ladder_cleanup.py: m2c's character-table ladder written back (goto-into-case arm, lockstep byte cursor, switch
//! fallback default, masked range bounds, and the combined child). `variants` answers `None` (`ni`) where Python raises: a
//! decimal literal with a leading zero in a masked range (`int(text, 0)` rejects it) or a non-ASCII digit.
use super::branch_polarity_repairs::negate_any;
use super::csource::sub;
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, span};
use super::wave3_m_util::strip;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const GOTO_CASE: &str = "goto_case_else_arm";
const CURSOR: &str = "lockstep_byte_cursor_index";
const FALLBACK: &str = "switch_fallback_default";
const BOUNDS: &str = "masked_range_bounds";
const COMBINED: &str = "m2c_ladder_combined";

const SIMPLE: &str = r"[^{}:?]*?;";
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn esc(x: &[char]) -> String {
    s(&escape(x))
}

fn tokens(x: &[char]) -> Vec<Text> {
    x.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
}

fn sp(clean: &[char], at: usize) -> usize {
    if at > clean.len() {
        return at;
    }
    re(r"\s*").match_at(clean, at).map_or(at, |m| m[1].unwrap())
}

fn starts(clean: &[char], at: usize, c: char) -> bool {
    clean.get(at) == Some(&c)
}

fn unsafe_words(x: &[char]) -> bool {
    re(r"\b(?:goto|break|continue|return|case|default)\b").search(x, 0).is_some()
}

fn if_chain_end(clean: &[char], mut at: usize) -> Option<usize> {
    loop {
        let head = re(r"if\s*\(").match_at(clean, at)?;
        let condition = close_paren(clean, head[1].unwrap() - 1)?;
        let block = sp(clean, condition);
        if !starts(clean, block, '{') {
            return None;
        }
        let end = close(clean, block, '{', '}')?;
        let Some(other) = re(r"\s*else\b\s*").match_at(clean, end) else { return Some(end) };
        at = other[1].unwrap();
        if starts(clean, at, '{') {
            return close(clean, at, '{', '}');
        }
    }
}

/// `_switches(clean, start, end)`: (keyword start, opening brace, index after the closing brace).
fn switches(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    for hit in finditer(&re(r"\bswitch\s*\("), clean, start, end) {
        let Some(condition) = close_paren(clean, hit[1].unwrap() - 1) else { continue };
        let brace = sp(clean, condition);
        if starts(clean, brace, '{') {
            if let Some(after) = close(clean, brace, '{', '}') {
                out.push((hit[0].unwrap(), brace, after));
            }
        }
    }
    out
}

fn only_leaves(clean: &[char], mut at: usize, end: usize) -> bool {
    while at < end {
        at = sp(clean, at);
        if at >= end {
            break;
        }
        if clean[at] == '}' {
            at += 1;
            continue;
        }
        let Some(other) = re(r"else\b\s*").match_at(clean, at) else { return false };
        at = other[1].unwrap();
        let next = if starts(clean, at, '{') { close(clean, at, '{', '}') } else { if_chain_end(clean, at) };
        match next {
            Some(n) if n != 0 => at = n,
            _ => return false,
        }
    }
    true
}

fn goto_case(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    for head in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let Some(condition) = close_paren(clean, head[1].unwrap() - 1) else { continue };
        let Some(jump) = re(&format!(r"\s*\{{\s*goto\s+({IDENT})\s*;\s*\}}")).match_at(clean, condition) else { continue };
        let label = s(group(clean, &jump, 1));
        if re(&format!(r"\bgoto\s+{label}\b")).find_all(slice(clean, part.opening, part.end)).len() != 1 {
            continue;
        }
        let rest = sp(clean, jump[1].unwrap());
        let Some(rest_end) = if_chain_end(clean, rest).filter(|&e| e != 0) else { continue };
        let pat = re(&format!(r"\bcase\s+[^:;{{}}]+:\s*({label}\s*:)({SIMPLE}*?)\s*\bbreak\s*;"));
        let hay = &clean[..rest_end.min(clean.len())];
        let Some(target) = pat.search(hay, rest) else { continue };
        let run = group(clean, &target, 2);
        if unsafe_words(run) || strip(run).is_empty() {
            continue;
        }
        let tstart = target[0].unwrap();
        let owners: Vec<_> = switches(clean, rest, rest_end).into_iter().filter(|w| w.1 < tstart && tstart < w.2).collect();
        let Some(owner) = owners.iter().max_by_key(|w| w.1) else { continue };
        if !only_leaves(clean, owner.2, rest_end) {
            continue;
        }
        let (r0, r1) = span(&target, 2);
        let mut arm = t(" { ");
        arm.extend_from_slice(strip(&source[r0..r1]));
        arm.extend(t(" } else "));
        let (l0, l1) = span(&target, 1);
        return Some(edit(source, &[(condition, rest, arm), (l0, l1, vec![])]));
    }
    None
}

/// `_declared(clean, part, name)`: the declared type text of `name` (whitespace dropped).
fn declared(clean: &[char], name: &[char]) -> Option<Text> {
    let pat = format!(
        r"(?:[(,]\s*|(?:^|[;{{}}])\s*)((?:(?:unsigned|signed|const)\s+)?{IDENT}(?:\s*\*+\s*|\s+)){}\s*(?=[,);=\[])",
        esc(name)
    );
    let hit = re(&pat).search(clean, 0)?;
    Some(group(clean, &hit, 1).iter().copied().filter(|&c| !py_isspace(c)).collect())
}

fn count(pattern: &str, body: &[char]) -> usize {
    re(pattern).find_all(body).len()
}

fn cursor(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let body: Text = slice(clean, part.opening, part.end).to_vec();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut used: Vec<Text> = vec![];
    for step in re(&format!(r"(?<![\w.>])({IDENT})\s*\+=\s*1\s*;")).find_all(&body) {
        let v = group(&body, &step, 1).to_vec();
        let Some(kind) = declared(clean, &v) else { continue };
        if kind.last() != Some(&'*') || used.contains(&v) {
            continue;
        }
        let vs = s(&v);
        let inits = re(&format!(r"(?<![\w.>*]){vs}\s*=\s*({IDENT})\s*;")).find_all(&body);
        if inits.len() != 1 {
            continue;
        }
        let base = group(&body, &inits[0], 1).to_vec();
        if declared(clean, &base) != Some(kind.clone()) {
            continue;
        }
        let b = s(&base);
        if re(&format!(r"(?<![\w.>]){b}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)|(?:\+\+|--|(?<![&\w)\]])&)\s*{b}\b")).search(&body, 0).is_some() {
            continue;
        }
        let (s0, _) = span(&step, 0);
        let run = re(&format!(r"(?:\b{IDENT}\s*\+=\s*1\s*;\s*)+")).find_all(&body).into_iter().find(|r| r[0].unwrap() <= s0 && s0 < r[1].unwrap());
        let Some(run) = run else { continue };
        let run_text = group(&body, &run, 0).to_vec();
        let mut counter: Option<Text> = None;
        for m in re(&format!(r"\b({IDENT})\s*\+=\s*1")).find_all(&run_text) {
            let other = group(&run_text, &m, 1).to_vec();
            let Some(other_kind) = declared(clean, &other) else { continue };
            let o = s(&other);
            if other != v
                && !other_kind.contains(&'*')
                && count(&format!(r"(?<![\w.>]){o}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)"), &body) == 2
                && re(&format!(r"(?<![\w.>]){o}\s*=\s*0\s*;")).search(&body, 0).is_some()
            {
                counter = Some(other);
                break;
            }
        }
        let Some(counter) = counter else { continue };
        let mut loops: Vec<(usize, usize)> = vec![];
        for d in re(r"\bdo\s*\{").find_all(&body) {
            let a = d[1].unwrap() - 1;
            if let Some(e) = close(&body, a, '{', '}') {
                if e != 0 && a < run[0].unwrap() && run[0].unwrap() < e {
                    loops.push((a, e));
                }
            }
        }
        let Some(&(opening, _)) = loops.iter().max() else { continue };
        let c = s(&counter);
        let zero = re(&format!(r"(?<![\w.>]){c}\s*=\s*0\s*;")).search(&body, 0).unwrap()[0].unwrap();
        let mut reads = re(&format!(r"\*\s*{vs}\b(?!\s*[\[(.]|\s*->)")).find_all(&body);
        let lead = re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*$"));
        reads.retain(|r| lead.search(&body[..r[0].unwrap()], 0).is_none());
        let declaration = re_m(&format!(r"^[ \t]*(?:(?:unsigned|signed|const)\s+)?{IDENT}\s*\*+\s*{vs}\s*;[ \t]*\n")).search(&body, 0);
        let Some(declaration) = declaration else { continue };
        if reads.is_empty() || zero > opening {
            continue;
        }
        let run_start = run[0].unwrap();
        if reads.iter().any(|r| !(opening < r[0].unwrap() && r[0].unwrap() < run_start)) {
            continue;
        }
        if count(&format!(r"(?<![\w.>]){vs}\b"), &body) != reads.len() + 3 {
            continue;
        }
        used.push(v.clone());
        let offset = part.opening;
        edits.push((offset + declaration[0].unwrap(), offset + declaration[1].unwrap(), vec![]));
        for spot in [&inits[0], &step] {
            edits.push((offset + spot[0].unwrap(), offset + spot[1].unwrap(), vec![]));
        }
        for r in &reads {
            let mut rep = base.clone();
            rep.push('[');
            rep.extend_from_slice(&counter);
            rep.push(']');
            edits.push((offset + r[0].unwrap(), offset + r[1].unwrap(), rep));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let text = edit(source, &edits);
    Some(sub(&re_m(r"^[ \t]+\n(?=[ \t]*\S)"), &text, &[]))
}

fn fallbacks(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    for head in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let Some(condition) = close_paren(clean, head[1].unwrap() - 1) else { continue };
        let block = sp(clean, condition);
        if !starts(clean, block, '{') {
            continue;
        }
        let Some(then_end) = close(clean, block, '{', '}') else { continue };
        let other_re = re(&format!(r"\s*else\s*\{{({SIMPLE}(?:\s*{SIMPLE})*)\s*\}}"));
        let Some(other) = other_re.match_at(clean, then_end) else { continue };
        let osrc = group(clean, &other, 1);
        if unsafe_words(osrc) {
            continue;
        }
        let last: Vec<_> = switches(clean, block, then_end).into_iter().filter(|w| strip(slice(clean, w.2, then_end.saturating_sub(1))).is_empty()).collect();
        let Some(&(_, brace, after)) = last.first() else { continue };
        let region = slice(clean, brace, after);
        let own = re(r"\bdefault\s*:([^{}]*?)\bbreak\s*;\s*\}$").search(region, 0);
        if re(r"\bdefault\s*:").search(region, 0).is_some() {
            match &own {
                Some(o) if tokens(group(region, o, 1)) == tokens(osrc) => {}
                _ => continue,
            }
        }
        if re(&format!(r"(?:^|[;{{}}])\s*(?:{IDENT}\s+)+\**\s*{IDENT}\s*(?:=|;|\[)")).search(osrc, 0).is_some() {
            continue;
        }
        let (o0, o1) = span(&other, 1);
        let statements = strip(&source[o0..o1]).to_vec();
        if own.is_none() && re(r"(?:\bbreak|\breturn\b[^;{}]*|\bcontinue)\s*;\s*$").search(slice(clean, brace, after - 1), 0).is_none() {
            continue;
        }
        let added_text: Text = if own.is_some() {
            vec![]
        } else {
            let mut a = t("default: ");
            a.extend_from_slice(&statements);
            a.extend(t(" break; "));
            a
        };
        let added = (after - 1, after - 1, added_text.clone());
        let mut results: Vec<Text> = if own.is_some() { vec![] } else { vec![edit(source, &[added.clone()])] };
        let hs = head[1].unwrap();
        if let Some(inverted) = negate_any(slice(source, hs, condition - 1)) {
            let edited = edit(source, &[added]);
            let then = slice(&edited, block, then_end + added_text.len()).to_vec();
            let mut r = source[..hs].to_vec();
            r.extend_from_slice(&inverted);
            r.extend(t(") { "));
            r.extend_from_slice(&statements);
            r.extend(t(" } else "));
            r.extend_from_slice(&then);
            r.extend_from_slice(slice(source, other[1].unwrap(), source.len()));
            results.push(r);
        }
        return results;
    }
    vec![]
}

/// `int(text, 0)` of NUMBER text, saturating huge values.
fn int0(x: &[char]) -> R<i128> {
    if x.iter().any(|c| !c.is_ascii()) {
        return Err(());
    }
    let txt = s(x);
    let hex = txt.len() >= 2 && (txt.starts_with("0x") || txt.starts_with("0X"));
    let digits = if hex { &txt[2..] } else { &txt[..] };
    if !hex && digits.len() > 1 && digits.starts_with('0') && digits.chars().any(|c| c != '0') {
        return Err(());
    }
    Ok(i128::from_str_radix(digits, if hex { 16 } else { 10 }).unwrap_or(i128::MAX / 4))
}

fn bounds(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let clean = &part.clean;
    let pat = re(&format!(
        r"\(\s*u32\s*\)\s*\(\s*(?:\(\s*({IDENT})\s*-\s*({NUMBER})\s*\)\s*&\s*0[xX][Ff][Ff]|({IDENT})\s*-\s*({NUMBER}))\s*\)\s*<\s*({NUMBER})[uU]?"
    ));
    let mut edits = vec![];
    for hit in finditer(&pat, clean, part.opening + 1, part.end) {
        let (var, written) = match hit[2] {
            Some(_) => (group(clean, &hit, 1), group(clean, &hit, 2)),
            None => (group(clean, &hit, 3), group(clean, &hit, 4)),
        };
        let dk = declared(clean, var);
        if dk != Some(t("u8")) && dk != Some(t("unsignedchar")) {
            continue;
        }
        let low = int0(written)?;
        let spn = int0(group(clean, &hit, 5))?;
        if low < 1 || spn < 2 || low + spn > 256 {
            continue;
        }
        let hexed = written.len() >= 2 && written[0] == '0' && (written[1] == 'x' || written[1] == 'X');
        let top = low + spn - 1;
        let number = if hexed { format!("0x{top:X}") } else { top.to_string() };
        let mut text = s(var).to_string() + " >= " + &s(written) + " && " + &s(var) + " <= " + &number;
        let (h0, h1) = (hit[0].unwrap(), hit[1].unwrap());
        let before = rstrip(&clean[..h0]);
        let after = super::pattern_repairs::lstrip(&clean[h1..]);
        if !(before.ends_with(&['(']) && after.starts_with(&[')'])) {
            text = format!("({text})");
        }
        edits.push((h0, h1, t(&text)));
    }
    Ok(if edits.is_empty() { None } else { Some(edit(source, &edits)) })
}

/// `variants(source, name)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut results: Vec<(String, Text)> = vec![];
    let steps: [(&str, fn(&[char], &[char]) -> R<Option<Text>>); 3] = [
        (GOTO_CASE, |a, b| Ok(goto_case(a, b))),
        (CURSOR, |a, b| Ok(cursor(a, b))),
        (BOUNDS, bounds),
    ];
    for (family, step) in steps.iter() {
        if let Some(child) = step(source, name).ok()? {
            if !child.is_empty() && child != source {
                results.push((family.to_string(), child));
            }
        }
    }
    for child in fallbacks(source, name) {
        results.push((FALLBACK.to_string(), child));
    }
    let mut current = source.to_vec();
    let mut applied = 0;
    let all: [fn(&[char], &[char]) -> R<Option<Text>>; 4] = [
        |a, b| Ok(goto_case(a, b)),
        |a, b| Ok(cursor(a, b)),
        bounds,
        |a, b| Ok(fallbacks(a, b).pop()),
    ];
    for step in all.iter() {
        if let Some(child) = step(&current, name).ok()? {
            if !child.is_empty() {
                current = child;
                applied += 1;
            }
        }
    }
    if applied > 1 {
        results.insert(0, (COMBINED.to_string(), current));
    }
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "m2c_ladder_cleanup.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, x)| tuple(&[fs(&t(f)), fs(x)])),
        }),
        _ => None,
    }
}
