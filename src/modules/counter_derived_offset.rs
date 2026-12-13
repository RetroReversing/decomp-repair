//! counter_derived_offset.py: a byte offset stepped beside a loop counter, written off the counter. `variants` is `None`
//! (`ni`) where Python's `int(text, 0)` raises (a decimal step with a leading zero) or the step exceeds 128 bits.
use super::integer_repair_support::{edit, view, View, NUMBER};
use super::line_scan::lines;
use super::pattern_repairs::{close, close_paren, group, re, re_m, slice, slice_from, span, Edit};
use super::wave3_m_util::{finditer, fullmatch, int0, sub};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "counter_derived_offset";
const UNWRAPPED: &str = "counter_derived_offset_unwrapped";
const ID: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
    let t = &t[..b];
    let a = t.iter().take_while(|&&c| py_isspace(c)).count();
    &t[a..]
}

fn text_of(s: &str) -> Text {
    cs(s)
}

/// `int(k.rstrip('uUlL'), 0)`; `Err` where Python raises or the value is beyond 128 bits.
fn literal(k: &[char]) -> Result<u128, ()> {
    let mut n = k.len();
    while n > 0 && matches!(k[n - 1], 'u' | 'U' | 'l' | 'L') {
        n -= 1;
    }
    match int0(&k[..n]) {
        Ok(Some(v)) => Ok(v),
        _ => Err(()),
    }
}

/// `_step(text, counter, offset)`; outer `Err`: ni.
fn step(t: &[char], counter: &[char], offset: &[char]) -> Result<Option<u128>, ()> {
    let parts: Vec<&[char]> = t.split(|&c| c == ',').map(strip).collect();
    if parts.len() != 2 {
        return Ok(None);
    }
    let c: String = counter.iter().collect();
    let one: Vec<Text> = [format!("{c}++"), format!("++{c}"), format!("{c} += 1"), format!("{c} = {c} + 1")].iter().map(|s| cs(s)).collect();
    let found: Vec<&&[char]> = parts.iter().filter(|p| one.iter().any(|o| o.as_slice() == **p)).collect();
    let other: Vec<&&[char]> = parts.iter().filter(|p| !one.iter().any(|o| o.as_slice() == **p)).collect();
    if found.len() != 1 || other.len() != 1 {
        return Ok(None);
    }
    let pat = [cs(&format!(r"{}\s*\+=\s*(", esc(offset))), cs(NUMBER), cs(")")];
    let pat: Vec<&[char]> = pat.iter().map(|p| p.as_slice()).collect();
    match fullmatch(&pat, 0, other[0]) {
        None => Ok(None),
        Some(m) => literal(group(other[0], &m, 1)).map(Some),
    }
}

fn unwrapped(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let mut edits: Vec<Edit> = vec![];
    let region = slice(&part.clean, part.opening + 1, part.end);
    let tail_re = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let bad = re(r"\b(?:break|continue|goto|case|default|do)\b|\b\w+\s*:(?!:)");
    for w in re(r"\bdo\s*\{").find_all(region) {
        let (ws, we) = span(&w, 0);
        let start = part.opening + 1 + ws;
        let brace = part.opening + 1 + we - 1;
        let end = close(&part.clean, brace, '{', '}');
        let tail = end.and_then(|e| tail_re.match_at(slice_from(&part.clean, e), 0));
        let inner: &[char] = match end {
            Some(e) => slice(&part.clean, part.opening + 1 + we, e - 1),
            None => &[],
        };
        let Some(tail) = tail else { continue };
        if bad.search(inner, 0).is_some() {
            continue;
        }
        let e = end.unwrap();
        edits.push((start, part.opening + 1 + we, vec![]));
        edits.push((e - 1, e + tail[1].unwrap(), vec![]));
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

fn int32(t: &[char]) -> Option<&'static str> {
    let s: String = t.iter().collect();
    match s.as_str() {
        "s32" | "int" | "signed int" | "M2C_UNK" | "M2C_UNK32" => Some("s32"),
        "u32" | "unsigned int" | "unsigned" => Some("u32"),
        _ => None,
    }
}

fn type_of(clean: &[char], ident: &[char]) -> Option<&'static str> {
    let m = re_m(&format!(r"^[ \t]*((?:unsigned|signed)\s+int|unsigned|\w+)[ \t]+{}[ \t]*;", esc(ident))).search(clean, 0)?;
    int32(group(clean, &m, 1))
}

fn assigned(t: &[char], ident: &[char]) -> bool {
    let v = esc(ident);
    re(&format!(r"(?<![\w.>]){v}\s*(?:=(?!=)|[-+*/|&^%]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{v}\b|(?&)\s*{v}\b")).search(t, 0).is_some()
}

/// `_line(source, start, end)`.
fn line_span(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let head = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let tail = source[end.min(source.len())..].iter().position(|&c| c == '\n').map_or(source.len(), |p| end + p + 1);
    if strip(slice(source, head, start)).is_empty() && strip(slice(source, end, tail)).is_empty() {
        (head, tail)
    } else {
        (start, end)
    }
}

fn m2c_loops(source: &[char], part: &View) -> Result<Vec<(String, Text)>, ()> {
    let clean = &part.clean;
    let mut out = vec![];
    let pats = [
        (re(&format!(r"({ID})\s*\+=\s*1\s*;\s*({ID})\s*\+=\s*({NUMBER})\s*;\s*\}}\s*while\s*\(")), (1usize, 2usize, 3usize)),
        (re(&format!(r"({ID})\s*\+=\s*({NUMBER})\s*;\s*({ID})\s*\+=\s*1\s*;\s*\}}\s*while\s*\(")), (3, 1, 2)),
    ];
    let mut hits: Vec<(Vec<Option<usize>>, (usize, usize, usize))> = vec![];
    for (p, g) in &pats {
        for h in finditer(p, clean, part.opening, part.end) {
            hits.push((h, *g));
        }
    }
    let at_end = re(r"\bdo\s*$");
    let leave = re_m(r"\b(?:continue|goto|case|default)\b|^\s*\w+\s*:(?!:)");
    let jumps = re_m(r"\b(?:goto|while|for|return|break|continue)\b|^\s*\w+\s*:(?!:)");
    for (steps, (gi, go, gk)) in hits {
        let (ms, me) = span(&steps, 0);
        let counter = group(clean, &steps, gi).to_vec();
        let offset = group(clean, &steps, go).to_vec();
        let k = literal(group(clean, &steps, gk))?;
        if counter == offset || !(0 < k && k <= 0x10000) {
            continue;
        }
        let mtext = &clean[ms..me];
        let mut at = ms + mtext.iter().rposition(|&c| c == '}').unwrap();
        let mut depth: i64 = 0;
        while at > part.opening {
            match clean[at] {
                '}' => depth += 1,
                '{' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                break;
            }
            at -= 1;
        }
        let Some(doh) = at_end.search(slice(clean, part.opening, at), 0) else { continue };
        if depth != 0 {
            continue;
        }
        let loop_start = part.opening + doh[0].unwrap();
        let (body_start, body_end) = (at + 1, ms);
        let region = slice(clean, part.opening, part.end);
        let ct = type_of(region, &counter);
        let ot = type_of(region, &offset);
        let (Some(ct), Some(ot)) = (ct, ot) else { continue };
        let inner = slice(clean, body_start, body_end);
        let mention = format!(r"(?<![\w.>]){}\b", esc(&offset));
        let mre = re(&mention);
        let reads: Vec<usize> = mre.find_all(inner).iter().map(|m| body_start + m[0].unwrap()).collect();
        if reads.is_empty() || assigned(inner, &offset) || assigned(inner, &counter) || leave.search(inner, 0).is_some() {
            continue;
        }
        let Some(cond_end) = close_paren(clean, me - 1) else { continue };
        let _ = cond_end;
        if mre.search(slice(clean, me, part.end), 0).is_some() {
            continue;
        }
        let before = slice(clean, part.opening + 1, loop_start);
        let mut inits: Vec<(Text, (usize, usize))> = vec![];
        for ident in [&counter, &offset] {
            let found = re(&format!(r"(?<![\w.>]){}\s*=\s*0\s*;", esc(ident))).find_all(before);
            let Some(last) = found.last() else { break };
            inits.push((ident.clone(), span(last, 0)));
        }
        if inits.len() != 2 {
            continue;
        }
        let first = inits.iter().map(|(_, s)| s.0).min().unwrap();
        let between = slice_from(before, first);
        if jumps.search(between, 0).is_some() {
            continue;
        }
        if inits.iter().any(|(ident, s)| assigned(slice_from(before, s.1), ident)) {
            continue;
        }
        let off_init = inits[1].1;
        let declaration = re_m(&format!(r"^[ \t]*(?:(?:un)?signed\s+)?\w+[ \t]+{}[ \t]*;", esc(&offset)));
        let stripped = sub(&declaration, &[], slice(before, 0, off_init.0), 0);
        if mre.search(&stripped, 0).is_some() {
            continue;
        }
        let (mut depth, mut low) = (0i64, 0i64);
        for &ch in between {
            if ch == '{' { depth += 1 } else if ch == '}' { depth -= 1 }
            low = low.min(depth);
        }
        if low < 0 {
            continue;
        }
        let init = line_span(source, part.opening + 1 + off_init.0, part.opening + 1 + off_init.1);
        let step_at = span(&steps, go).0;
        let semi = clean[step_at..].iter().position(|&c| c == ';').unwrap();
        let stp = line_span(source, step_at, step_at + semi + 1);
        let c: String = counter.iter().collect();
        let mut spellings: Vec<String> = vec![];
        if k & (k - 1) == 0 {
            spellings.push(format!("({c} << {})", 127 - k.leading_zeros()));
        }
        spellings.push(format!("({c} * {k})"));
        for mut spelling in spellings {
            if ct != ot {
                spelling = format!("(({ot}) {spelling})");
            }
            let sp = cs(&spelling);
            let mut edits: Vec<Edit> = vec![(init.0, init.1, vec![]), (stp.0, stp.1, vec![])];
            for &at in &reads {
                edits.push((at, at + offset.len(), sp.clone()));
            }
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    Ok(out)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = lines(&part, source);
    let mut out = m2c_loops(source, &part).ok()?;
    let for_pat = [cs(&format!(r"([ \t]*)for[ \t]*\([ \t]*({ID})[ \t]*=[ \t]*0[ \t]*;([^;{{}}]*);[ \t]*([^;{{}}]*)\)[ \t]*"))];
    let for_pat = [for_pat[0].as_slice()];
    let decl_pat = [cs(&format!(r"[ \t]*(?:s32|u32|int|unsigned int|u16|s16)[ \t]+({ID})[ \t]*=[ \t]*0[ \t]*;[ \t]*"))];
    let decl_pat = [decl_pat[0].as_slice()];
    for index in 1..body.len() {
        let Some(lp) = fullmatch(&for_pat, 0, body[index].stripped()) else { continue };
        let Some(dc) = fullmatch(&decl_pat, 0, body[index - 1].stripped()) else { continue };
        if index + 1 >= body.len() || body[index + 1].stripped() != text_of("{").as_slice() {
            continue;
        }
        let ls = body[index].stripped();
        let (indent, counter, cond, stp) = (group(ls, &lp, 1), group(ls, &lp, 2), group(ls, &lp, 3), group(ls, &lp, 4));
        let offset = group(body[index - 1].stripped(), &dc, 1);
        let Ok(k) = step(stp, counter, offset) else { return None };
        let Some(k) = k.filter(|&k| k != 0) else { continue };
        if counter == offset {
            continue;
        }
        let brace = body[index + 1].start + body[index + 1].text.iter().position(|&c| c == '{').unwrap();
        let Some(stop) = close(&part.clean, brace, '{', '}') else { continue };
        let inner = slice(&part.clean, body[index + 1].end, stop - 1);
        let mut rest = slice(&part.clean, part.opening, body[index - 1].start).to_vec();
        rest.extend_from_slice(slice(&part.clean, stop, part.end));
        let mention = format!(r"(?<![\w.>]){}\b", esc(offset));
        let mre = re(&mention);
        if mre.search(&rest, 0).is_some()
            || re(&format!(r"{mention}\s*(?:=(?!=)|[-+*/|&^]=|\+\+|--)")).search(inner, 0).is_some()
            || re(&format!(r"(?&)\s*{}\b", esc(offset))).search(inner, 0).is_some()
        {
            continue;
        }
        let cv = esc(counter);
        if re(&format!(r"(?<![\w.>]){cv}\b\s*(?:=(?!=)|[-+*/|&^]=|\+\+|--)")).search(inner, 0).is_some()
            || re(&format!(r"(?:\+\+|--)\s*{cv}\b|(?&)\s*{cv}\b")).search(inner, 0).is_some()
        {
            continue;
        }
        if mre.search(inner, 0).is_none() {
            continue;
        }
        let c: String = counter.iter().collect();
        let mut spellings: Vec<String> = vec![];
        if k & (k - 1) == 0 {
            spellings.push(format!("({c} << {})", 127 - k.leading_zeros()));
        }
        spellings.push(format!("({c} * {k})"));
        for spelling in spellings {
            let sp = cs(&spelling);
            let mut header: Text = indent.to_vec();
            header.extend(cs("for ("));
            header.extend_from_slice(counter);
            header.extend(cs(" = 0;"));
            header.extend_from_slice(cond);
            header.extend(cs("; "));
            header.extend_from_slice(counter);
            header.extend(cs("++)\n"));
            let mut edits: Vec<Edit> = vec![(body[index - 1].start, body[index - 1].end, vec![]), (body[index].start, body[index].end, header)];
            for m in mre.find_all(inner) {
                let at = body[index + 1].end + m[0].unwrap();
                edits.push((at, at + offset.len(), sp.clone()));
            }
            let child = edit(source, &edits);
            let un = unwrapped(&child, name);
            out.push((FAMILY.to_string(), child));
            if let Some(u) = un {
                out.push((UNWRAPPED.to_string(), u));
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_derived_offset.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
