//! split_multiple_rejoin.py: a constant multiple the compiler built in stages across branches, written back as one multiply
//! (`variants`, `rejoin`), and symbol-address locals assigned in the arm that reads them (`_set_bases` inside `variants`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH`, an integer literal beyond 128 bits or an
//! arithmetic overflow in the multiple evaluation is handed back (`ni`).
use super::integer_repair_support::{view, Decl, View};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, finditer, group, re, rstrip, lstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, int0, strip};
use super::cs;
use crate::pyre::{Regex, MULTILINE};

const IDENT: &str = r"[A-Za-z_]\w*";
const INTEGER: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int|long)";
const FAMILY: &str = "split_multiple_rejoin";
const BASE_FAMILY: &str = "base_set_every_arm";
const BOTH_FAMILY: &str = "split_multiple_rejoin_base_set";

type Row = (usize, usize, Text);
type Pair = (i128, i128);

fn change(name: &[char]) -> String {
    let n = esc(name);
    format!(r"(?:\b{n}\s*(?:=(?!=)|\+=|-=|\*=|/=|%=|&=|\|=|\^=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{n}\b)")
}

struct Tokens {
    tokens: Vec<Text>,
    index: usize,
}

impl Tokens {
    fn take(&mut self, wanted: &[&str]) -> bool {
        if self.index < self.tokens.len() && wanted.iter().any(|w| cs(w) == self.tokens[self.index]) {
            self.index += 1;
            return true;
        }
        false
    }

    fn factor(&mut self, values: &[(Text, i128)]) -> Result<Option<Pair>, Bail> {
        if self.take(&["("]) {
            let v = self.shift(values)?;
            return Ok(if self.take(&[")"]) { v } else { None });
        }
        if self.index >= self.tokens.len() {
            return Ok(None);
        }
        let token = self.tokens[self.index].clone();
        self.index += 1;
        if token[0].is_ascii_digit() {
            return match int0(&token) {
                Err(()) => Ok(None),
                Ok(None) => Err(Bail),
                Ok(Some(v)) => Ok(Some((0, i128::try_from(v).map_err(|_| Bail)?))),
            };
        }
        Ok(values.iter().find(|(k, _)| *k == token).map(|(_, m)| (*m, 0)))
    }

    fn term(&mut self, values: &[(Text, i128)]) -> Result<Option<Pair>, Bail> {
        let mut value = self.factor(values)?;
        while value.is_some() && self.take(&["*"]) {
            let other = self.factor(values)?;
            let (Some(v), Some(o)) = (value, other) else { return Ok(None) };
            if v.0 != 0 && o.0 != 0 {
                return Ok(None);
            }
            let a = v.0.checked_mul(o.1).ok_or(Bail)?.checked_add(o.0.checked_mul(v.1).ok_or(Bail)?).ok_or(Bail)?;
            value = Some((a, v.1.checked_mul(o.1).ok_or(Bail)?));
        }
        Ok(value)
    }

    fn total(&mut self, values: &[(Text, i128)]) -> Result<Option<Pair>, Bail> {
        let mut value = self.term(values)?;
        while value.is_some() && self.take(&["+"]) {
            let other = self.term(values)?;
            let (Some(v), Some(o)) = (value, other) else { return Ok(None) };
            value = Some((v.0.checked_add(o.0).ok_or(Bail)?, v.1.checked_add(o.1).ok_or(Bail)?));
        }
        Ok(value)
    }

    fn shift(&mut self, values: &[(Text, i128)]) -> Result<Option<Pair>, Bail> {
        let mut value = self.total(values)?;
        while value.is_some() && self.take(&["<<"]) {
            let other = self.total(values)?;
            let (Some(v), Some(o)) = (value, other) else { return Ok(None) };
            if o.0 != 0 || !(0 <= o.1 && o.1 < 32) {
                return Ok(None);
            }
            let s = o.1 as u32;
            let sh = |x: i128| -> Result<i128, Bail> { x.checked_mul(1i128 << s).ok_or(Bail) };
            value = Some((sh(v.0)?, sh(v.1)?));
        }
        Ok(value)
    }
}

/// `_evaluate(text, values)`: `(multiple, constant)` or `None`.
fn evaluate(text: &[char], values: &[(Text, i128)]) -> Result<Option<Pair>, Bail> {
    let token = re(&format!(r"\s*(0[xX][0-9a-fA-F]+|[0-9]+|<<|{IDENT}|[()+*])"));
    let limit = rstrip(text).len();
    let (mut tokens, mut position) = (vec![], 0usize);
    while position < limit {
        let Some(m) = token.match_at(text, position) else { return Ok(None) };
        tokens.push(group(text, &m, 1).to_vec());
        position = m[1].unwrap();
    }
    let mut p = Tokens { tokens, index: 0 };
    let result = p.shift(values)?;
    Ok(if p.index == p.tokens.len() { result } else { None })
}

/// `_assignments(part, name)`.
fn assignments(part: &View, name: &[char]) -> Option<Vec<Row>> {
    let body = &part.clean[part.opening..part.end];
    let n = esc(name);
    if re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{n}\b")).search(body, 0).is_some() {
        return None;
    }
    let plain = finditer(&re(&format!(r"(?<=[;{{}}:\n])[ \t]*{n}\s*=(?!=)\s*([^;{{}}]*?)\s*;")), body, 0, body.len());
    if plain.is_empty() || plain.len() != re(&change(name)).find_all(body).len() {
        return None;
    }
    Some(plain.iter().map(|h| (part.opening + h[0].unwrap(), part.opening + h[1].unwrap(), group(body, h, 1).to_vec())).collect())
}

/// `_reached(flow, makes, breaks)`.
fn reached(flow: &Flow, makes: &dyn Fn(&[char]) -> bool, breaks: &dyn Fn(&[char]) -> bool) -> Vec<bool> {
    let (order, predecessors) = flow.reachability();
    let mut inside = vec![false; flow.nodes.len()];
    let mut outside = vec![true; flow.nodes.len()];
    for &i in &order {
        inside[i] = Some(i) != flow.entry;
    }
    let mut changed = true;
    while changed {
        changed = false;
        for &i in &order {
            let entering = Some(i) != flow.entry && predecessors[&i].iter().all(|&p| outside[p]);
            let n = &flow.nodes[i];
            let text = &flow.part.clean[n.start..n.end];
            let leaving = if makes(text) { true } else if breaks(text) { false } else { entering };
            if (entering, leaving) != (inside[i], outside[i]) {
                inside[i] = entering;
                outside[i] = leaving;
                changed = true;
            }
        }
    }
    inside
}

/// `_reads(flow, name)`.
fn reads(flow: &Flow, name: &[char]) -> Vec<usize> {
    let n = esc(name);
    let decl = re(&format!(r"\s*{IDENT}[\s\S]*?\b{n}\s*;\s*$"));
    let paren = re(r"[=(]");
    let lead = re(&format!(r"^\s*{n}\s*=(?!=)"));
    let word = re(&format!(r"(?<![\w.])(?<!->){n}\b"));
    let mut out = vec![];
    for i in flow.reachability().0 {
        let node = &flow.nodes[i];
        let text = &flow.part.clean[node.start..node.end];
        if decl.match_at(text, 0).is_some() && paren.search(text, 0).is_none() {
            continue;
        }
        let text = super::csource::sub(&lead, text, &[]);
        if word.search(&text, 0).is_some() {
            out.push(i);
        }
    }
    out
}

fn make_re(p: &str, flags: u32) -> Regex {
    super::rx(&[&cs(p)], flags)
}

fn decl_of(m: &[Option<usize>]) -> Decl {
    Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) }
}

struct Multiples {
    value: Text,
    fresh: Vec<(Text, i128)>,
    declared: Vec<(Text, Decl)>,
    stated: Vec<(Text, Vec<Row>)>,
}

fn multiples(source: &[char], name: &[char], part: &View) -> Result<Option<Multiples>, Bail> {
    let clean = &part.clean;
    let head = &clean[..part.opening];
    let signature = &head[head.iter().rposition(|&c| c == '(').map_or(0, |p| p + 1)..];
    let decl_re = make_re(&format!(r"^[ \t]*({INTEGER})\s+({IDENT})\s*;[ \t]*\n"), MULTILINE);
    let mut declared: Vec<(Text, Decl)> = vec![];
    for m in finditer(&decl_re, clean, part.opening, part.end) {
        let d = decl_of(&m);
        let n = d.name(part).to_vec();
        match declared.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = d,
            None => declared.push((n, d)),
        }
    }
    let mut parameters: Vec<Text> = vec![];
    for m in re(&format!(r"{INTEGER}\s+({IDENT})")).find_all(signature) {
        let n = group(signature, &m, 1).to_vec();
        if !parameters.contains(&n) {
            parameters.push(n);
        }
    }
    let mut stated: Vec<(Text, Vec<Row>)> = vec![];
    for (n, _) in &declared {
        if let Some(rows) = assignments(part, n) {
            if !rows.is_empty() {
                stated.push((n.clone(), rows));
            }
        }
    }
    let mut candidates: Vec<Text> = declared.iter().map(|d| d.0.clone()).collect();
    for p in &parameters {
        if !candidates.contains(p) {
            candidates.push(p.clone());
        }
    }
    candidates.sort();
    let mut best: Option<(Text, Vec<(Text, i128)>)> = None;
    let region = &clean[part.opening..part.end];
    for value in candidates {
        if re(&format!(r"(?<!&)&(?!&)\s*{}\b", esc(&value))).search(region, 0).is_some() {
            continue;
        }
        let mut known: Vec<(Text, i128)> = vec![(value.clone(), 1)];
        loop {
            let mut found: Vec<(Text, i128)> = vec![];
            for (local, rows) in &stated {
                if known.iter().any(|k| k.0 == *local) {
                    continue;
                }
                let mut results: Vec<Option<Pair>> = vec![];
                for (_, _, text) in rows {
                    let r = evaluate(text, &known)?;
                    if !results.contains(&r) {
                        results.push(r);
                    }
                }
                if results.len() == 1 {
                    if let Some((multiple, constant)) = results[0] {
                        if constant == 0 && multiple > 1 {
                            found.push((local.clone(), multiple));
                        }
                    }
                }
            }
            if found.is_empty() {
                break;
            }
            known.extend(found);
        }
        known.remove(0);
        if !known.is_empty() && best.as_ref().map_or(true, |b| known.len() > b.1.len()) {
            best = Some((value, known));
        }
    }
    let Some((value, known)) = best else { return Ok(None) };
    let decls: Vec<Decl> = known.iter().map(|(n, _)| declared.iter().find(|d| d.0 == *n).unwrap().1.clone()).collect();
    let Some(flow) = analyze_checked(source, name, Some(&decls), true)? else { return Ok(None) };
    let breaker = re(&change(&value));
    let mut fresh: Vec<(Text, i128)> = vec![];
    for (local, multiple) in &known {
        let makes = re(&format!(r"\s*{}\s*=(?!=)", esc(local)));
        let inside = reached(&flow, &|t| makes.match_at(t, 0).is_some(), &|t| breaker.search(t, 0).is_some());
        if reads(&flow, local).iter().all(|&i| inside[i]) {
            fresh.push((local.clone(), *multiple));
        }
    }
    Ok(if fresh.is_empty() { None } else { Some(Multiples { value, fresh, declared, stated }) })
}

fn number(value: i128) -> Text {
    cs(&if value < 16 { value.to_string() } else { format!("0x{value:X}") })
}

fn fold(mut text: Text, value: &[char], markers: &[(Text, i128)]) -> Result<Text, Bail> {
    let mut position = 0usize;
    let mut known: Vec<(Text, i128)> = markers.to_vec();
    known.retain(|k| k.0[..] != *value);
    known.push((value.to_vec(), 1));
    loop {
        let Some(opening) = text.iter().skip(position).position(|&c| c == '(').map(|p| p + position) else { break };
        let Some(end) = close(&text, opening, '(', ')') else { break };
        let g = text[opening..end].to_vec();
        if markers.iter().any(|m| word_re(&m.0).search(&g, 0).is_some()) {
            if let Some(r) = evaluate(&g, &known)? {
                if r.1 == 0 && r.0 > 1 {
                    let folded = [cs("("), value.to_vec(), cs(" * "), number(r.0), cs(")")].concat();
                    text = [text[..opening].to_vec(), folded.clone(), text[end..].to_vec()].concat();
                    position = opening + folded.len();
                    continue;
                }
            }
        }
        position = opening + 1;
    }
    for (marker, multiple) in markers {
        let rep = [cs("("), value.to_vec(), cs(" * "), number(*multiple), cs(")")].concat();
        text = super::csource::sub_with(&word_re(marker), &text, |_, _| rep.clone());
    }
    Ok(text)
}

/// `rejoin(source, name)`.
pub fn rejoin(source: &[char], name: &[char]) -> Result<Option<Text>, Bail> {
    let Some(part) = view(source, name) else { return Ok(None) };
    if source.windows(8).any(|w| w == ['_', '_', 'r', 'e', 'j', 'o', 'i', 'n']) {
        return Ok(None);
    }
    let Some(found) = multiples(source, name, &part)? else { return Ok(None) };
    let mut edits: Vec<Edit> = vec![];
    let mut markers: Vec<(Text, i128)> = vec![];
    let mut fresh = found.fresh.clone();
    fresh.sort();
    let region = &part.clean[part.opening..part.end];
    for (number_, (local, multiple)) in fresh.iter().enumerate() {
        let marker = cs(&format!("__rejoin{number_}"));
        markers.push((marker.clone(), *multiple));
        let decl = &found.declared.iter().find(|d| d.0 == *local).unwrap().1;
        edits.push((decl.start, decl.end, vec![]));
        let mut removed: Vec<(usize, usize)> = vec![];
        for (start, end, _) in &found.stated.iter().find(|s| s.0 == *local).unwrap().1 {
            let (mut start, mut end) = (*start, *end);
            let line = source[..(start + 1).min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            if strip(&source[line..start]).is_empty() && source.get(end) == Some(&'\n') {
                start = line;
                end += 1;
            } else if source.get(start) == Some(&'\n') {
                start += 1;
            }
            let keep = rstrip(&source[..start]).last() == Some(&':');
            removed.push((start, end));
            edits.push((start, end, if keep { cs(";\n") } else { vec![] }));
        }
        for hit in re(&format!(r"(?<![\w.])(?<!->){}\b", esc(local))).find_all(region) {
            let at = part.opening + hit[0].unwrap();
            if (decl.start <= at && at < decl.end) || removed.iter().any(|&(a, b)| a <= at && at < b) {
                continue;
            }
            edits.push((at, at + local.len(), marker.clone()));
        }
    }
    let spans: Vec<(usize, usize)> = edits.iter().filter(|e| !e.2.starts_with(&cs("__rejoin"))).map(|e| (e.0, e.1)).collect();
    let mut edits: Vec<Edit> = edits.into_iter().filter(|e| !e.2.starts_with(&cs("__rejoin")) || !spans.iter().any(|&(x, y)| x <= e.0 && e.0 < y)).collect();
    edits.sort();
    edits.reverse();
    let mut out = source.to_vec();
    for (start, end, replacement) in edits {
        out = [out[..start.min(out.len())].to_vec(), replacement, out[end.min(out.len())..].to_vec()].concat();
    }
    Ok(Some(fold(out, &found.value, &markers)?))
}

fn blocks(clean: &[char], opening: usize, position: usize) -> Vec<usize> {
    let mut stack = vec![];
    for (k, &c) in clean[opening..position].iter().enumerate() {
        if c == '{' {
            stack.push(opening + k);
        } else if c == '}' {
            stack.pop();
        }
    }
    stack
}

fn set_bases(source: &[char], name: &[char], before_statement: bool) -> Result<Option<Text>, Bail> {
    let mut source = source.to_vec();
    let mut changed = false;
    let pointer = make_re(&format!(r"^[ \t]*({IDENT}(?:\s+{IDENT})?)\s*(?:\*\s*)+({IDENT})\s*;[ \t]*\n"), MULTILINE);
    for _ in 0..8 {
        let Some(part) = view(&source, name) else { return Ok(None) };
        let mut placed = false;
        for m in finditer(&pointer, &part.clean, part.opening, part.end) {
            let decl = decl_of(&m);
            let local = decl.name(&part).to_vec();
            let Some(rows) = assignments(&part, &local) else { continue };
            if rows.is_empty() {
                continue;
            }
            let mut forms: Vec<Text> = vec![];
            for (_, _, t) in &rows {
                let f: Text = t.iter().copied().filter(|&c| c != ' ').collect();
                if !forms.contains(&f) {
                    forms.push(f);
                }
            }
            if forms.len() != 1 {
                continue;
            }
            let address = rows[0].2.clone();
            let Some(symbol) = fullmatch(&[&cs(&format!(r"&?\s*({IDENT})"))], 0, &address) else { continue };
            let sym = group(&address, &symbol, 1).to_vec();
            let region = &part.clean[part.opening..part.end];
            if re(&format!(r"[\w)\]][\s*]+{}\s*[;=,)\[]", esc(&sym))).search(region, 0).is_some() {
                continue;
            }
            let Some(flow) = analyze_checked(&source, name, Some(&[decl.clone()]), true)? else { continue };
            let makes = re(&format!(r"\s*{}\s*=(?!=)", esc(&local)));
            let inside = reached(&flow, &|t| makes.match_at(t, 0).is_some(), &|_| false);
            let mut missing: Vec<usize> = reads(&flow, &local).into_iter().filter(|&i| !inside[i]).map(|i| flow.nodes[i].start).collect();
            missing.sort();
            if missing.is_empty() {
                continue;
            }
            let statement = [local.clone(), cs(" = "), address.clone(), cs(";")].concat();
            if before_statement {
                let line = source[..missing[0]].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let text = &part.clean[line..missing[0]];
                let lead = strip(text);
                if ["}", "else", "case", "default", "while", "for"].iter().any(|k| lead.starts_with(&cs(k))) {
                    return Ok(None);
                }
                let indent = &text[..text.len() - lstrip(text).len()];
                source = [source[..line].to_vec(), indent.to_vec(), statement, cs("\n"), source[line..].to_vec()].concat();
            } else {
                let stack = blocks(&part.clean, part.opening, missing[0]);
                let Some(&top) = stack.last() else { return Err(Bail) };
                let mut at = top + 1;
                let tail = &part.clean[at..];
                let declarations = re(&format!(r"(?:\s*(?:{IDENT}\s+)+\**\s*{IDENT}\s*(?:\[[^]]*\])?;)*")).match_at(tail, 0);
                if let Some(d) = declarations {
                    let matched = &tail[..d[1].unwrap()];
                    if re(r"\s*(?:return|goto)\b").match_at(matched, 0).is_none() {
                        at += d[1].unwrap();
                    }
                }
                let following: Text = {
                    let rest = &part.clean[at..];
                    let mut lines = rest.splitn(3, |&c| c == '\n');
                    lines.next();
                    lines.next().map(|l| l.to_vec()).unwrap_or_default()
                };
                let mut indent = following[..following.len() - lstrip(&following).len()].to_vec();
                if indent.is_empty() {
                    indent = cs("    ");
                }
                source = [source[..at].to_vec(), cs("\n"), indent, statement, source[at..].to_vec()].concat();
            }
            changed = true;
            placed = true;
            break;
        }
        if !placed {
            break;
        }
    }
    Ok(if changed { Some(source) } else { None })
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let mut result: Vec<(&'static str, Text)> = vec![];
    let rejoined = rejoin(source, name)?.filter(|t| !t.is_empty());
    if let Some(r) = &rejoined {
        for placement in [false, true] {
            if let Some(both) = set_bases(r, name, placement)?.filter(|t| !t.is_empty()) {
                result.push((BOTH_FAMILY, both));
            }
        }
        result.push((FAMILY, r.clone()));
    }
    for placement in [false, true] {
        if let Some(based) = set_bases(source, name, placement)?.filter(|t| !t.is_empty()) {
            result.push((BASE_FAMILY, based));
        }
    }
    let mut unique: Vec<(&'static str, Text)> = vec![];
    for c in result {
        if c.1 != source && !unique.iter().any(|u| u.1 == c.1) {
            unique.push(c);
        }
    }
    Ok(unique)
}


pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{opt, s, text};
    match name {
        "split_multiple_rejoin.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        "split_multiple_rejoin.rejoin" => Some(match rejoin(&text(a[0]), &text(a[1])) {
            Ok(r) => opt(r, |t| s(&t)),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
