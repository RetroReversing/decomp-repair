//! trailing_return_fallthrough.py: fall through to a function's trailing default constant return instead of repeating it
//! in inner arms. Complete (Python raising on `int('010', 0)` answers `ni`).
use super::arm_block_support::{brace_pairs, indentation, line_start, statements};
use super::integer_repair_support::{edit, plain_repair_view, IDENT};
use super::pattern_repairs::{re, re_m, slice, slice_from};
use super::wave13_c_util::*;
use super::wave3_m_util::{lstrip, rstrip, strip};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "trailing_default_return_fallthrough";
const INT_LIT: &str = r"-?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

type Pairs = Vec<(usize, usize)>;
type Edit = (usize, usize, Text);

fn pget(pairs: &Pairs, open: usize) -> Option<usize> { pairs.iter().find(|p| p.0 == open).map(|p| p.1) }
fn s(t: &[char], a: usize, b: usize) -> &[char] { slice(t, a, b) }

fn int_val(lit: &[char]) -> R<i128> {
    let end = lit.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1);
    let text = &lit[..end];
    if text.first() == Some(&'-') { return Ok(-num(lstrip(&text[1..]))?); }
    num(text)
}

/// `_strip_outer_parens(expr, clean_expr)`.
fn strip_outer(expr: &[char], clean_expr: &[char]) -> (Text, Text) {
    let (mut e, mut c) = (strip(expr).to_vec(), strip(clean_expr).to_vec());
    while c.len() >= 2 && c[0] == '(' && c[c.len() - 1] == ')' {
        let mut depth = 0i64;
        let mut wrapped = true;
        for (i, &ch) in c.iter().enumerate() {
            depth += (ch == '(') as i64 - (ch == ')') as i64;
            if depth == 0 && i < c.len() - 1 { wrapped = false; break; }
        }
        if !wrapped { break; }
        e = strip(slice(&e, 1, e.len().saturating_sub(1))).to_vec();
        c = strip(&c[1..c.len() - 1]).to_vec();
    }
    (e, c)
}

fn return_lit(clean_stmt: &[char]) -> Option<Text> {
    let m = re(r"^\s*return\b").match_at(clean_stmt, 0)?;
    let trimmed = rstrip(clean_stmt);
    if trimmed.last() != Some(&';') { return None; }
    let inner = s(clean_stmt, m[1].unwrap(), trimmed.len() - 1);
    let (_, mut stripped) = strip_outer(inner, inner);
    if re(r"^-\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*$").match_at(&stripped, 0).is_some() {
        let mut t = cs("-");
        t.extend_from_slice(lstrip(&stripped[1..]));
        stripped = t;
    }
    if full(INT_LIT, &stripped).is_some() { Some(stripped) } else { None }
}

struct Arm { kind: &'static str, cond: Option<(usize, usize)>, open: usize, close: usize }

fn parse_if_chain(clean: &[char], pairs: &Pairs, lo: usize, hi: usize) -> Option<Vec<Arm>> {
    let mut arms = vec![];
    let mut at = lo;
    let mut first = true;
    while at < hi {
        while at < hi && py_isspace(clean[at]) { at += 1; }
        if at >= hi { break; }
        let kind;
        if first {
            let m = re(r"if\b").match_at(s(clean, at, hi), 0)?;
            at += m[1].unwrap();
            first = false;
            kind = "if";
        } else {
            let m = re(r"else\b").match_at(s(clean, at, hi), 0)?;
            at += m[1].unwrap();
            while at < hi && py_isspace(clean[at]) { at += 1; }
            if let Some(mi) = re(r"if\b").match_at(s(clean, at, hi), 0) { at += mi[1].unwrap(); kind = "elif"; } else { kind = "else"; }
        }
        let mut cond = None;
        if kind == "if" || kind == "elif" {
            while at < hi && py_isspace(clean[at]) { at += 1; }
            if at >= hi || clean[at] != '(' { return None; }
            let c_start = at + 1;
            let mut depth = 0i64;
            while at < hi {
                let ch = clean[at];
                depth += (ch == '(') as i64 - (ch == ')') as i64;
                at += 1;
                if depth == 0 { break; }
            }
            if depth != 0 { return None; }
            cond = Some((c_start, at - 1));
        }
        while at < hi && py_isspace(clean[at]) { at += 1; }
        if at >= hi || clean[at] != '{' { return None; }
        let b_open = at;
        let b_close = pget(pairs, b_open)?;
        if b_close >= hi { return None; }
        arms.push(Arm { kind, cond, open: b_open, close: b_close });
        at = b_close + 1;
        if kind == "else" {
            while at < hi && py_isspace(clean[at]) { at += 1; }
            return if at == hi { Some(arms) } else { None };
        }
    }
    if arms.is_empty() { None } else { Some(arms) }
}

fn always_returns(clean: &[char], pairs: &Pairs, b_open: usize, b_close: usize) -> R<bool> {
    let stmts = statements(clean, b_open as isize + 1, b_close as isize).ok_or(())?;
    let Some(&(last_lo, last_hi)) = stmts.last() else { return Ok(false) };
    let sc = strip(s(clean, last_lo, last_hi));
    if re(r"return\b").match_at(sc, 0).is_some() { return Ok(true); }
    if sc.first() == Some(&'{') && pget(pairs, last_lo) == last_hi.checked_sub(1) { return always_returns(clean, pairs, last_lo, last_hi - 1); }
    if let Some(chain) = parse_if_chain(clean, pairs, last_lo, last_hi) {
        if chain.last().unwrap().kind == "else" {
            for a in &chain { if !always_returns(clean, pairs, a.open, a.close)? { return Ok(false); } }
            return Ok(true);
        }
    }
    Ok(false)
}

fn parse_ternary(source: &[char], clean: &[char], lo: usize, hi: usize, default_val: i128) -> R<Option<(Text, Text)>> {
    let sub_clean = s(clean, lo, hi);
    let Some(m) = re(r"^\s*return\b").match_at(sub_clean, 0) else { return Ok(None) };
    let trimmed = rstrip(sub_clean);
    if trimmed.last() != Some(&';') { return Ok(None); }
    let expr_lo = lo + m[1].unwrap();
    let expr_hi = hi as isize - sub_clean.len() as isize + trimmed.len() as isize - 1;
    let expr_hi = if expr_hi < 0 { 0 } else { expr_hi as usize };
    let (expr_src, expr_clean) = strip_outer(s(source, expr_lo, expr_hi), s(clean, expr_lo, expr_hi));
    let (mut q_pos, mut c_pos): (Option<usize>, Option<usize>) = (None, None);
    let mut depth = 0i64;
    for (i, &ch) in expr_clean.iter().enumerate() {
        if ch == '(' || ch == '[' { depth += 1; }
        else if ch == ')' || ch == ']' { depth -= 1; }
        else if depth == 0 {
            if ch == '?' { if q_pos.is_some() { return Ok(None); } q_pos = Some(i); }
            else if ch == ':' { if q_pos.is_none() || c_pos.is_some() { return Ok(None); } c_pos = Some(i); }
        }
    }
    let (Some(q), Some(c)) = (q_pos, c_pos) else { return Ok(None) };
    let (cond_src, cond_clean) = strip_outer(s(&expr_src, 0, q), s(&expr_clean, 0, q));
    if cond_clean.is_empty() || cond_clean.contains(&'?') { return Ok(None); }
    let (t_src, t_clean) = strip_outer(s(&expr_src, q + 1, c), s(&expr_clean, q + 1, c));
    let (_f_src, f_clean) = strip_outer(slice_from(&expr_src, c + 1), slice_from(&expr_clean, c + 1));
    if !(full(INT_LIT, &t_clean).is_some() && full(INT_LIT, &f_clean).is_some()) { return Ok(None); }
    if int_val(&f_clean)? != default_val || int_val(&t_clean)? == default_val { return Ok(None); }
    Ok(Some((cond_src, t_src)))
}

fn delete_span(source: &[char], lo: usize, hi: usize) -> Edit {
    let ls = line_start(source, lo as isize).unwrap();
    if strip(s(source, ls, lo)).is_empty() {
        let mut end = hi;
        while end < source.len() && (source[end] == ' ' || source[end] == '\t') { end += 1; }
        if end < source.len() && source[end] == '\n' { return (ls, end + 1, vec![]); }
        if end + 1 < source.len() && source[end] == '\r' && source[end + 1] == '\n' { return (ls, end + 2, vec![]); }
    }
    (lo, hi, vec![])
}

fn apply_local(text: &[char], base: usize, edits: &[Edit]) -> Text {
    if edits.is_empty() { return text.to_vec(); }
    let mut ordered = edits.to_vec();
    ordered.sort_by_key(|e| (e.0, e.1));
    let mut parts: Text = vec![];
    let mut cursor = 0;
    for (st, en, rep) in &ordered {
        let (rs, re_) = (st.wrapping_sub(base), en.wrapping_sub(base));
        parts.extend_from_slice(s(text, cursor, rs));
        parts.extend_from_slice(rep);
        cursor = re_;
    }
    parts.extend_from_slice(slice_from(text, cursor));
    parts
}

fn collect(source: &[char], clean: &[char], pairs: &Pairs, b_open: usize, b_close: usize, default_val: i128, is_root: bool) -> R<Vec<Edit>> {
    let stmts = statements(clean, b_open as isize + 1, b_close as isize).ok_or(())?;
    if stmts.is_empty() { return Ok(vec![]); }
    let mut edits: Vec<Edit> = vec![];
    let mut work: Vec<(usize, usize)> = if is_root { stmts[..stmts.len() - 1].to_vec() } else { stmts.clone() };
    if !is_root {
        while work.len() >= 2 {
            let (last_lo, last_hi) = work[work.len() - 1];
            match return_lit(s(clean, last_lo, last_hi)) {
                Some(lit) if int_val(&lit)? == default_val => { edits.push(delete_span(source, last_lo, last_hi)); work.pop(); }
                _ => break,
            }
        }
    }
    if work.is_empty() { return Ok(edits); }
    let (last_lo, last_hi) = work[work.len() - 1];
    if !is_root {
        let nondef = return_lit(s(clean, last_lo, last_hi));
        if let Some(lit) = &nondef {
            if int_val(lit)? != default_val && work.len() >= 2 {
                let mut seq: Vec<(usize, usize, (usize, usize), usize, usize)> = vec![];
                let mut idx = work.len() as isize - 2;
                while idx >= 0 {
                    let (s_lo, s_hi) = work[idx as usize];
                    if let Some(chain) = parse_if_chain(clean, pairs, s_lo, s_hi) {
                        if chain.len() == 1 && chain[0].kind == "if" && always_returns(clean, pairs, chain[0].open, chain[0].close)? {
                            seq.push((s_lo, s_hi, chain[0].cond.unwrap(), chain[0].open, chain[0].close));
                            idx -= 1;
                            continue;
                        }
                    }
                    break;
                }
                if !seq.is_empty() {
                    seq.reverse();
                    let mut rewrites: Vec<(Text, Text)> = vec![];
                    let mut any_inner = false;
                    for &(_lo, _hi, cond, ao, ac) in &seq {
                        let inner = collect(source, clean, pairs, ao, ac, default_val, false)?;
                        if !inner.is_empty() { any_inner = true; }
                        let cond_txt = strip(s(source, cond.0, cond.1)).to_vec();
                        let body = apply_local(s(source, ao, ac + 1), ao, &inner);
                        rewrites.push((cond_txt, body));
                    }
                    if any_inner {
                        let ind = indentation(source, seq[0].0 as isize).ok_or(())?;
                        let ret_stmt = strip(s(source, last_lo, last_hi)).to_vec();
                        let mut pieces: Vec<Text> = vec![];
                        for (i, (c, b)) in rewrites.iter().enumerate() {
                            let mut p = if i == 0 { let mut p = ind.clone(); p.extend(cs("if (")); p } else { cs(" else if (") };
                            p.extend_from_slice(c);
                            p.extend(cs(") "));
                            p.extend_from_slice(b);
                            pieces.push(p);
                        }
                        let mut last = cs(" else {\n");
                        last.extend_from_slice(&ind);
                        last.extend(cs("    "));
                        last.extend_from_slice(&ret_stmt);
                        last.push('\n');
                        last.extend_from_slice(&ind);
                        last.push('}');
                        pieces.push(last);
                        let mut span_start = line_start(source, seq[0].0 as isize).unwrap();
                        if !strip(s(source, span_start, seq[0].0)).is_empty() {
                            span_start = seq[0].0;
                            pieces[0] = lstrip(&pieces[0]).to_vec();
                        }
                        edits.push((span_start, last_hi, pieces.concat()));
                        return Ok(edits);
                    }
                }
            }
        }
        if let Some((cond_src, k_src)) = parse_ternary(source, clean, last_lo, last_hi, default_val)? {
            let ind = txt(&indentation(source, last_lo as isize).ok_or(())?);
            let rep = format!("if ({}) {{\n{ind}    return {};\n{ind}}}", txt(&cond_src), txt(&k_src));
            edits.push((last_lo, last_hi, cs(&rep)));
            return Ok(edits);
        }
    }
    if lstrip(s(clean, last_lo, last_hi)).first() == Some(&'{') {
        let open_pos = clean[last_lo..last_hi.min(clean.len())].iter().position(|&c| c == '{').map(|p| last_lo + p);
        if let Some(op) = open_pos {
            if pget(pairs, op) == last_hi.checked_sub(1) {
                edits.extend(collect(source, clean, pairs, op, last_hi - 1, default_val, false)?);
                return Ok(edits);
            }
        }
    }
    if let Some(chain) = parse_if_chain(clean, pairs, last_lo, last_hi) {
        for a in &chain { edits.extend(collect(source, clean, pairs, a.open, a.close, default_val, false)?); }
    }
    Ok(edits)
}

/// `variants(source, name, header='', flags=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> R<Vec<(Text, Text)>> {
    let bad = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];
    if flags.iter().any(|f| bad.iter().any(|b| txt(f).starts_with(b))) { return Ok(vec![]); }
    let Some(part) = plain_repair_view(source, name, header) else { return Ok(vec![]) };
    let disallowed = re_m(&format!(r"\b(?:setjmp|longjmp|__LINE__|__COUNTER__|__builtin_\w*|_Atomic|case|default)\b|(?:^|[=(,{{;:?}}])\s*&&\s*{IDENT}\b|^[ \t]*{IDENT}\s*:(?!:)"));
    if disallowed.search(part.body(), 0).is_some() { return Ok(vec![]); }
    let clean = &part.clean;
    let Some(pairs) = brace_pairs(clean, part.opening as isize, part.end as isize).ok_or(())? else { return Ok(vec![]) };
    let Some(fn_close) = pget(&pairs, part.opening) else { return Ok(vec![]) };
    if !strip(slice(clean, fn_close + 1, part.end)).is_empty() { return Ok(vec![]); }
    let top = statements(clean, part.opening as isize + 1, fn_close as isize).ok_or(())?;
    if top.len() < 2 { return Ok(vec![]); }
    let (ret_lo, ret_hi) = top[top.len() - 1];
    let Some(top_lit) = return_lit(slice(clean, ret_lo, ret_hi)) else { return Ok(vec![]) };
    let default_val = int_val(&top_lit)?;
    let edits = collect(source, clean, &pairs, part.opening, fn_close, default_val, true)?;
    if edits.is_empty() { return Ok(vec![]); }
    let rewritten = edit(source, &edits);
    Ok(if rewritten != source { vec![(cs(FAMILY), rewritten)] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "trailing_return_fallthrough.variants" => {
            let flags: Vec<Text> = items(a[3]).iter().map(|x| text(x)).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags) {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
