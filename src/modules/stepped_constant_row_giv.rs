//! stepped_constant_row_giv.py: a local stepped by a constant in a loop, written as a product of a zero-based row counter.
//! Domain: a literal Python's `int(x, 0)` rejects (a decimal with a leading zero), an unclosed loop body of a `for`, an
//! unclosed `if` arm and the other places the Python raises make `variants` answer `None` (keep the Python).
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, close_paren, finditer, slice};
use super::wave3_m_util::{int0, strip};
use super::wave13_c_util::{g, go, txt, R};
use super::{cs, escape, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "stepped_constant_row_giv";
const LIMIT: usize = 8;
const INT: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";
const WORDS: [&str; 11] = ["int", "s32", "u32", "signed int", "unsigned int", "unsigned", "short", "s16", "u16", "long", "signed"];

fn pt(p: &str) -> String {
    p.replace("@I@", IDENT).replace("@T@", INT)
}
fn rg(p: &str) -> Regex {
    rx(&[&cs(&pt(p))], 0)
}
fn fm(p: &str, t: &[char]) -> Option<Caps> {
    rx(&[&cs("(?:"), &cs(&pt(p)), &cs(r")\Z")], 0).match_at(t, 0)
}
fn has(t: &[char], p: &str) -> bool {
    rg(p).search(t, 0).is_some()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn skip(clean: &[char], mut at: usize, end: usize) -> usize {
    while at < end && clean[at].is_whitespace() {
        at += 1;
    }
    at
}
/// `pattern.search(clean, pos, endpos)`.
fn search_in(r: &Regex, clean: &[char], pos: usize, endpos: usize) -> Option<Caps> {
    r.search(&clean[..endpos.min(clean.len())], pos)
}
/// `pattern.match(clean, pos)`.
fn match_pos(r: &Regex, clean: &[char], pos: usize) -> Option<Caps> {
    r.match_at(clean, pos)
}
fn at_or_empty(clean: &[char], a: usize, b: usize) -> &[char] {
    slice(clean, a, b)
}
/// `int(text.rstrip('uUlL'), 0)`: `Err` when Python raises.
fn ival(t: &[char]) -> R<i128> {
    let mut e = t.len();
    while e > 0 && "uUlL".contains(t[e - 1]) {
        e -= 1;
    }
    match int0(&t[..e])? {
        Some(v) if v < (1u128 << 100) => Ok(v as i128),
        _ => Err(()),
    }
}
fn find_from(t: &[char], ch: char, from: usize, to: usize) -> Option<usize> {
    (from..to.min(t.len())).find(|&i| t[i] == ch)
}
fn is_zero_text(t: &[char]) -> R<bool> {
    Ok(ival(t)? == 0)
}

const OWN_INNER: &str = r"\b(switch|for|while|do)\b\s*(?:\(|\{)";

fn own_control(clean: &[char], lo: usize, hi: usize) -> R<Option<Text>> {
    let inner_re = rg(OWN_INNER);
    let mut out: Text = vec![];
    let mut at = lo;
    loop {
        let Some(m) = search_in(&inner_re, clean, at, hi) else { break };
        let ms = m[0].unwrap();
        let word = g(clean, &m, 1).to_vec();
        let is_do = word == cs("do");
        let mut brace_opt = find_from(clean, '{', ms, hi);
        let mut brace: isize = brace_opt.map_or(-1, |b| b as isize);
        if !is_do {
            let Some(paren) = find_from(clean, '(', ms, clean.len()) else { return Err(()) };
            let Some(cond) = close_paren(clean, paren) else { return Ok(None) };
            brace = skip(clean, cond, hi) as isize;
            brace_opt = Some(brace as usize);
        }
        if brace < 0 || brace as usize >= hi || clean[brace as usize] != '{' {
            return Ok(None);
        }
        let brace = brace_opt.unwrap();
        let Some(mut stop) = close(clean, brace, '{', '}') else { return Ok(None) };
        if stop > hi {
            return Ok(None);
        }
        let region = slice(clean, brace + 1, stop - 1);
        let inner: Text = if word == cs("switch") {
            super::wave3_m_util::sub(&rg(r"\b(?:case\b[^:;{}]*|default\s*):(?!:)"), &cs(" "), region, 0)
        } else {
            region.to_vec()
        };
        if has(&inner, r"\b(?:goto|continue|return)\b") || has(&inner, &label_pattern()) {
            return Ok(None);
        }
        if is_do {
            let Some(tail) = match_pos(&rg(r"\s*while\s*\([^;]*\)\s*;"), clean, stop) else { return Ok(None) };
            if tail[1].unwrap() > hi {
                return Ok(None);
            }
            stop = tail[1].unwrap();
        }
        out.extend_from_slice(&clean[at..ms]);
        out.extend(std::iter::repeat(' ').take(stop - ms));
        at = stop;
    }
    out.extend_from_slice(&clean[at.min(hi)..hi]);
    Ok(Some(out))
}

fn label_pattern() -> String {
    r"(?:^|[;{}])\s*@I@\s*:(?!:)".to_string()
}

fn statements(clean: &[char], start: usize, end: usize) -> R<Option<Vec<(usize, usize)>>> {
    let mut result: Vec<(usize, usize)> = vec![];
    let mut at = skip(clean, start, end);
    let headre = rg(r"(if|for|while|switch)\s*\(");
    let elsere = rg(r"\s*else\s*");
    let ifre = rg(r"if\s*\(");
    let dore = rg(r"do\s*\{");
    let tailre = rg(r"\s*while\s*\([^;]*\)\s*;");
    while at < end {
        let rest = &clean[at..end];
        if let Some(head) = headre.match_at(rest, 0) {
            let cond = close_paren(clean, at + head[1].unwrap() - 1);
            let brace = skip(clean, cond.unwrap_or(end), end);
            if cond.is_none() || brace >= end || clean[brace] != '{' {
                return Ok(None);
            }
            let Some(mut stop) = close(clean, brace, '{', '}') else { return Ok(None) };
            if g(rest, &head, 1) == &cs("if")[..] {
                loop {
                    let Some(other) = elsere.match_at(&clean[stop.min(end)..end], 0) else { break };
                    let mut nxt = stop + other[1].unwrap();
                    if ifre.match_at(&clean[nxt.min(end)..end], 0).is_some() {
                        let off = find_from(&clean[nxt..end], '(', 0, end).unwrap_or(0);
                        let cond = close_paren(clean, nxt + off);
                        nxt = skip(clean, cond.unwrap_or(end), end);
                    }
                    if nxt >= end || clean[nxt] != '{' {
                        return Ok(None);
                    }
                    match close(clean, nxt, '{', '}') {
                        Some(s) => stop = s,
                        None => return Ok(None),
                    }
                }
            }
            result.push((at, stop));
        } else if dore.match_at(rest, 0).is_some() {
            let Some(brace) = find_from(clean, '{', at, clean.len()) else { return Err(()) };
            let stop = close(clean, brace, '{', '}');
            let tail = stop.and_then(|s| match_pos(&tailre, clean, s));
            match tail {
                Some(t) if t[1].unwrap() <= end => result.push((at, t[1].unwrap())),
                _ => return Ok(None),
            }
        } else if clean[at] == '{' {
            let Some(stop) = close(clean, at, '{', '}') else { return Ok(None) };
            result.push((at, stop));
        } else {
            let (mut depth, mut i) = (0i64, at);
            while i < end {
                let c = clean[i];
                if "([{".contains(c) {
                    depth += 1;
                } else if ")]}".contains(c) {
                    depth -= 1;
                } else if c == ';' && depth == 0 {
                    break;
                }
                i += 1;
            }
            if i >= end {
                return Ok(None);
            }
            result.push((at, i + 1));
        }
        at = skip(clean, result.last().unwrap().1, end);
    }
    Ok(Some(result))
}

fn unfence(t: &[char]) -> Text {
    let s = strip(t);
    match fm(r"do\s*\{\s*([^{};]*;)\s*\}\s*while\s*\(\s*0\s*\)\s*;", s) {
        Some(m) => strip(g(s, &m, 1)).to_vec(),
        None => s.to_vec(),
    }
}

fn step_of(t: &[char]) -> Option<Text> {
    let u = unfence(t);
    let m = fm(r"(?:(@I@)\s*(?:\+\+|\+=\s*1)|\+\+\s*(@I@)|(@I@)\s*=\s*(@I@)\s*\+\s*1)\s*;", &u)?;
    if let (Some(a), Some(b)) = (go(&u, &m, 3), go(&u, &m, 4)) {
        if a != b {
            return None;
        }
    }
    go(&u, &m, 1).or(go(&u, &m, 2)).or(go(&u, &m, 3)).map(|x| x.to_vec())
}

type Loop = (usize, usize, usize, usize, Option<(usize, usize)>, Text);

fn loops(clean: &[char], lo: usize, hi: usize) -> R<Vec<Loop>> {
    let mut found: Vec<Loop> = vec![];
    let region = &clean[lo..hi];
    let tailre = rg(r"\s*while\s*\(([^;]*)\)\s*;");
    for m in rg(r"\bdo\s*\{").find_all(region) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let brace = lo + me - 1;
        let stop = close(clean, brace, '{', '}');
        let tail = stop.and_then(|s| match_pos(&tailre, clean, s));
        let Some(tail) = tail else { continue };
        let stop = stop.unwrap();
        if fm(r"\s*0\s*", g(clean, &tail, 1)).is_some() {
            continue;
        }
        let Some(statements) = statements(clean, brace + 1, stop - 1)? else { continue };
        let Some(&last) = statements.last() else { continue };
        let Some(counter) = step_of(&clean[last.0..last.1]) else { continue };
        if !has(g(clean, &tail, 1), &format!(r"\b{}\b", txt(&counter))) {
            continue;
        }
        found.push((lo + ms, tail[1].unwrap(), brace, stop - 1, Some(last), counter));
    }
    for m in rg(r"\bfor\s*\(").find_all(region) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let paren = lo + me - 1;
        let cond = close_paren(clean, paren);
        let brace = skip(clean, cond.unwrap_or(hi), hi);
        if cond.is_none() || brace >= hi || clean[brace] != '{' {
            continue;
        }
        let cond = cond.unwrap();
        let parts: Vec<&[char]> = slice(clean, paren + 1, cond - 1).split(|&c| c == ';').collect();
        if parts.len() != 3 {
            continue;
        }
        let mut p2 = parts[2].to_vec();
        p2.push(';');
        let Some(counter) = step_of(&p2) else { continue };
        let Some(stop) = close(clean, brace, '{', '}') else { return Err(()) };
        found.push((lo + ms, stop, brace, stop - 1, None, counter));
    }
    Ok(found)
}

fn line_start(text: &[char], at: usize) -> usize {
    text[..at.min(text.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)
}

fn indent(text: &[char], at: usize) -> Text {
    text[line_start(text, at)..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn remove(text: &[char], start: usize, end: usize) -> (usize, usize) {
    let line = line_start(text, start);
    let after = (end..text.len()).find(|&i| text[i] == '\n');
    let before_blank = strip(slice(text, line, start)).is_empty();
    let after_blank = after.map_or(true, |a| strip(slice(text, end, a)).is_empty());
    if before_blank && after_blank {
        (line, after.map_or(text.len(), |a| a + 1))
    } else {
        (start, end)
    }
}

type Stride = (Vec<(usize, usize)>, Text);

fn increments(clean: &[char], statements: &[(usize, usize)], var: &[char]) -> R<Option<Stride>> {
    let v = esc(var);
    let step_p = format!(r"{v}\s*\+=\s*(@T@)\s*;");
    let word = format!(r"\b{v}\b");
    let top: Vec<(usize, usize)> = statements.iter().copied().filter(|&(s, e)| fm(&step_p, &unfence(&clean[s..e])).is_some()).collect();
    let later_use = |e: usize| statements.iter().any(|&(a, b)| a >= e && has(&clean[a..b], &word));
    if top.len() == 1 {
        let (s, e) = top[0];
        if later_use(e) {
            return Ok(None);
        }
        let u = unfence(&clean[s..e]);
        let m = fm(&step_p, &u).unwrap();
        return Ok(Some((top, g(&u, &m, 1).to_vec())));
    }
    if !top.is_empty() {
        return Ok(None);
    }
    for &(s, e) in statements {
        if rg(r"if\s*\(").match_at(&clean[s..e], 0).is_none() || !has(&clean[s..e], &format!(r"\b{v}\s*\+=")) {
            continue;
        }
        let off = find_from(&clean[s..e], '(', 0, e - s).unwrap_or(0);
        let Some(cond) = close_paren(clean, s + off) else { return Err(()) };
        let mut arms: Vec<(usize, usize)> = vec![];
        let mut at = skip(clean, cond, e);
        while at < e {
            let Some(stop) = close(clean, at, '{', '}') else { return Err(()) };
            arms.push((at + 1, stop - 1));
            let tail = &clean[stop.min(e)..e];
            let Some(other) = rg(r"\s*else\s*(?:if\s*\([^{]*\)\s*)?").match_at(tail, 0) else { break };
            at = skip(clean, stop + other[1].unwrap(), e);
            let elsews = rg(r"\s*else\s*").match_at(tail, 0).unwrap()[1].unwrap();
            if rg(r"if\s*\(").match_at(&clean[(stop + elsews).min(e)..e], 0).is_some() {
                return Ok(None);
            }
        }
        if arms.len() != 2 {
            return Ok(None);
        }
        let mut found: Vec<(usize, usize)> = vec![];
        let mut constant: Option<Text> = None;
        for (a, b) in arms {
            let Some(inner) = statements_of(clean, a, b)? else { return Ok(None) };
            let Some(&li) = inner.last() else { return Ok(None) };
            let u = unfence(&clean[li.0..li.1]);
            let Some(last) = fm(&step_p, &u) else { return Ok(None) };
            let lc = g(&u, &last, 1).to_vec();
            if let Some(c) = &constant {
                if ival(&lc)? != ival(c)? {
                    return Ok(None);
                }
            }
            if has(slice(clean, a, li.0), &format!(r"\b{v}\s*(?:[-+*/%&|^]?=(?!=)|\+\+|--)")) {
                return Ok(None);
            }
            constant = Some(lc);
            found.push(li);
        }
        if later_use(e) {
            return Ok(None);
        }
        return Ok(Some((found, constant.unwrap())));
    }
    Ok(None)
}

fn statements_of(clean: &[char], a: usize, b: usize) -> R<Option<Vec<(usize, usize)>>> {
    // `if not inner` in Python: no statements read counts like none
    Ok(statements(clean, a, b)?.filter(|v| !v.is_empty()))
}

fn fresh(clean: &[char]) -> Text {
    let (base, mut n) = ("row", 2);
    let mut name = base.to_string();
    while has(clean, &format!(r"\b{name}\b")) {
        name = format!("{base}{n}");
        n += 1;
    }
    cs(&name)
}

fn zero_start(clean: &[char], opening: usize, start: usize, body_open: usize, body_close: usize, last: Option<(usize, usize)>, counter: &[char]) -> bool {
    let c = esc(counter);
    let write = rg(&format!(r"(?<![\w.>]){c}\s*(?:[-+*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{c}\b"));
    let mut body: Text = slice(clean, body_open + 1, body_close).to_vec();
    if let Some(l) = last {
        body = slice(clean, body_open + 1, l.0).to_vec();
        body.extend(std::iter::repeat(' ').take(l.1 - l.0));
        body.extend_from_slice(slice(clean, l.1, body_close));
    }
    if write.search(&body, 0).is_some() {
        return false;
    }
    let region = slice(clean, start, body_open);
    if let Some(head) = rg(r"for\s*\(([^;]*);").match_at(region, 0) {
        let h = g(region, &head, 1);
        if has(h, &format!(r"\b{c}\b")) {
            return h.split(|&x| x == ',').any(|item| fm(&format!(r"{c}\s*=\s*0[uUlL]*"), strip(item)).is_some());
        }
    }
    let writes = finditer(&write, clean, opening, start);
    let Some(hit) = writes.last() else { return false };
    let hs = hit[0].unwrap();
    let zero = match_pos(&rg(&format!(r"{c}\s*=\s*0[uUlL]*\s*;")), clean, hs);
    let count = |ch: char| clean[opening..hs].iter().filter(|&&x| x == ch).count() as i64;
    zero.is_some() && count('{') - count('}') == 1
}

type HeaderLoop = (usize, usize, usize, Vec<Text>, Vec<Text>, Text);
type Giv = (Text, Text, Text);

fn header_givs(clean: &[char], opening: usize, end: usize) -> R<Vec<(HeaderLoop, Vec<Giv>, Text)>> {
    struct L {
        start: usize,
        paren: usize,
        cond: usize,
        brace: usize,
        stop: usize,
        inits: Vec<Text>,
        steps: Vec<Text>,
        counter: Text,
    }
    let mut loops: Vec<L> = vec![];
    let region = &clean[opening..end];
    for m in rg(r"\bfor\s*\(").find_all(region) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let paren = opening + me - 1;
        let cond = close_paren(clean, paren);
        let brace = skip(clean, cond.unwrap_or(end), end);
        if cond.is_none() || brace >= end || clean[brace] != '{' {
            continue;
        }
        let cond = cond.unwrap();
        let parts: Vec<&[char]> = slice(clean, paren + 1, cond - 1).split(|&c| c == ';').collect();
        if parts.len() != 3 {
            continue;
        }
        let Some(stop) = close(clean, brace, '{', '}') else { continue };
        let inits: Vec<Text> = parts[0].split(|&c| c == ',').map(|i| strip(i).to_vec()).collect();
        let steps: Vec<Text> = parts[2].split(|&c| c == ',').map(|i| strip(i).to_vec()).collect();
        let counter = steps.iter().find_map(|item| {
            let mut t = item.clone();
            t.push(';');
            step_of(&t)
        });
        let Some(counter) = counter else { continue };
        let c = esc(&counter);
        if !inits.iter().any(|item| fm(&format!(r"{c}\s*=\s*0[uUlL]*"), item).is_some()) {
            continue;
        }
        loops.push(L { start: opening + ms, paren, cond, brace, stop, inits, steps, counter });
    }
    let write = r"(?:[-+*/%&|^]?=(?!=)|\+\+|--)";
    let mut found = vec![];
    for lp in &loops {
        let body = slice(clean, lp.brace + 1, lp.stop - 1);
        let c = esc(&lp.counter);
        if has(body, &format!(r"(?<![\w.>]){c}\s*{write}")) {
            continue;
        }
        let mut givs: Vec<Giv> = vec![];
        for item in &lp.inits {
            let Some(hit) = fm(r"(@I@)\s*=\s*(@T@)", item) else { continue };
            let var = g(item, &hit, 1).to_vec();
            if var == lp.counter {
                continue;
            }
            let v = esc(&var);
            let stride: Vec<Text> = lp
                .steps
                .iter()
                .filter_map(|st| fm(&format!(r"{v}\s*\+=\s*(@T@)"), st).map(|m| g(st, &m, 1).to_vec()))
                .collect();
            let all = &clean[opening..end];
            if stride.len() != 1 || has(body, &format!(r"(?<![\w.>]){v}\s*{write}")) || has(all, &format!(r"(?&)\s*{v}\b")) {
                continue;
            }
            let mut mentions: Vec<usize> = rg(&format!(r"(?<![\w.>]){v}\b")).find_all(all).iter().map(|x| opening + x[0].unwrap()).collect();
            let Some(decl) = rg(&format!(r"(?:^|[;{{}}])\s*(?:unsigned\s+|signed\s+)?\w+\s+{v}\s*;")).search(all, 0) else { continue };
            mentions.retain(|&x| x >= opening + decl[1].unwrap());
            let owners: Vec<&L> = loops.iter().filter(|l| l.inits.iter().any(|it| fm(&format!(r"{v}\s*=\s*@T@"), it).is_some())).collect();
            if !mentions.iter().all(|&x| owners.iter().any(|l| l.paren < x && x < l.stop)) {
                continue;
            }
            givs.push((var, g(item, &hit, 2).to_vec(), stride[0].clone()));
        }
        if !givs.is_empty() {
            found.push(((lp.paren, lp.cond, lp.brace, lp.inits.clone(), lp.steps.clone(), lp.counter.clone()), givs, slice(clean, lp.start, lp.brace).to_vec()));
        }
    }
    Ok(found)
}

fn apply(text: &[char], a: usize, b: usize, new: &[char]) -> Text {
    let mut out = text[..a.min(text.len())].to_vec();
    out.extend_from_slice(new);
    out.extend_from_slice(&text[b.min(text.len())..]);
    out
}

fn permutations(n: usize) -> Vec<Vec<usize>> {
    fn go(items: &mut Vec<usize>, k: usize, used: &mut Vec<bool>, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in 0..items.len() {
            if !used[i] {
                used[i] = true;
                cur.push(items[i]);
                go(items, k, used, cur, out);
                cur.pop();
                used[i] = false;
            }
        }
    }
    let mut out = vec![];
    go(&mut (0..n).collect(), n, &mut vec![false; n], &mut vec![], &mut out);
    out
}

fn header_variants(source: &[char], clean: &[char], opening: usize, end: usize) -> R<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = vec![];
    let loops = header_givs(clean, opening, end)?;
    for (lp, givs, head) in &loops {
        let same: Vec<&HeaderLoop> = loops.iter().filter(|o| o.2 == *head && o.1 == *givs).map(|o| &o.0).collect();
        for perm in permutations(givs.len()) {
            let order: Vec<&Giv> = perm.iter().map(|&i| &givs[i]).collect();
            let groups: Vec<Vec<&HeaderLoop>> = if same.len() > 1 { vec![vec![lp], same.clone()] } else { vec![vec![lp]] };
            for group in groups {
                let mut edits: Vec<(usize, usize, Text)> = vec![];
                for (paren, cond, brace, inits, steps, counter) in group {
                    let names: Vec<&Text> = order.iter().map(|o| &o.0).collect();
                    let keep_inits: Vec<&Text> = inits.iter().filter(|it| !names.iter().any(|v| fm(&format!(r"{}\s*=.*", esc(v)), it).is_some())).collect();
                    let keep_steps: Vec<&Text> = steps.iter().filter(|st| !names.iter().any(|v| fm(&format!(r"{}\s*\+=.*", esc(v)), st).is_some())).collect();
                    let join = |v: &[&Text]| -> String { v.iter().map(|t| txt(t)).collect::<Vec<_>>().join(", ") };
                    let region = slice(source, paren + 1, cond - 1);
                    let middle = strip(region.split(|&c| c == ';').nth(1).unwrap_or(&[])).to_vec();
                    let header = format!("{}; {}; {}", join(&keep_inits), txt(&middle), join(&keep_steps));
                    let first = skip(clean, brace + 1, end);
                    let ind = txt(&indent(source, first));
                    let mut lines = String::new();
                    for (v, c, k) in &order {
                        lines.push_str(&format!("{} = {} * {}", txt(v), txt(counter), txt(k)));
                        if !is_zero_text(c)? {
                            lines.push_str(&format!(" + {}", txt(c)));
                        }
                        lines.push_str(&format!(";\n{ind}"));
                    }
                    edits.push((paren + 1, cond - 1, cs(&header)));
                    edits.push((first, first, cs(&lines)));
                }
                edits.sort();
                let mut text = source.to_vec();
                for (a, b, new) in edits.iter().rev() {
                    text = apply(&text, *a, *b, new);
                }
                if text != source && !out.iter().any(|(_, t)| *t == text) {
                    out.push((FAMILY.to_string(), text));
                }
            }
        }
    }
    Ok(out)
}

/// `variants(source, name)`: `[(family, new_source)]`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

fn run(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_from(&clean, '{', span.0, span.1) else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let mut results: Vec<(String, Text)> = vec![];
    let control = rg(r"\b(?:goto|break|continue|return|switch|case|default)\b");
    for (start, stop, body_open, body_close, last, counter) in loops(&clean, opening + 1, end - 1)? {
        let body = slice(&clean, body_open + 1, body_close).to_vec();
        let Some(own) = own_control(&clean, body_open + 1, body_close)? else { continue };
        if control.search(&own, 0).is_some() || has(&own, &label_pattern()) {
            continue;
        }
        let Some(stmts) = statements_of(&clean, body_open + 1, body_close)? else { continue };
        let mut vars: Vec<Text> = vec![];
        for m in rg(r"\b(@I@)\s*\+=\s*@T@\s*;").find_all(&body) {
            let v = g(&body, &m, 1).to_vec();
            if !vars.contains(&v) {
                vars.push(v);
            }
        }
        for var in vars {
            if var == counter {
                continue;
            }
            let v = esc(&var);
            let all = &clean[opening..end];
            let refs: Vec<usize> = rg(&format!(r"(?<![\w.>]){v}\b")).find_all(all).iter().map(|x| opening + x[0].unwrap()).collect();
            let decl = rg(&format!(r"(?:^|[;{{}}])\s*((?:unsigned\s+|signed\s+)?\w+)\s+{v}\s*;")).search(all, 0);
            let Some(decl) = decl else { continue };
            let dtype = txt(g(all, &decl, 1));
            if !WORDS.contains(&dtype.as_str()) || has(all, &format!(r"(?&)\s*{v}\b")) {
                continue;
            }
            let declared = opening + decl[1].unwrap();
            let outside: Vec<usize> = refs.iter().copied().filter(|&r| !(start <= r && r < stop) && r >= declared).collect();
            if outside.len() != 1 || outside[0] > start {
                continue;
            }
            let Some(init) = match_pos(&rg(&format!(r"{v}\s*=\s*(@T@)\s*;")), &clean, outside[0]) else { continue };
            let init_val = g(&clean, &init, 1).to_vec();
            let (mut init_start, mut init_end) = (outside[0], init[1].unwrap());
            let lo = opening.max(init_start.saturating_sub(40));
            let wrap = rg(r"do\s*\{\s*$").search(slice(&clean, lo, init_start), 0);
            let tail = match_pos(&rg(r"\s*\}\s*while\s*\(\s*0\s*\)\s*;"), &clean, init_end);
            if let (Some(w), Some(t)) = (wrap, tail) {
                init_start = lo + w[0].unwrap();
                init_end = t[1].unwrap();
            }
            let Some((places, stride)) = increments(&clean, &stmts, &var)? else { continue };
            let inside: Vec<usize> = refs.iter().copied().filter(|&r| start <= r && r < stop).collect();
            let assigned = rg(&format!(r"{v}\s*(?:[-*/%&|^]?=(?!=)|\+\+|--)"));
            let bumped = rg(r"(?:\+\+|--)\s*$");
            if inside.iter().any(|&r| assigned.match_at(&clean[r..], 0).is_some() || bumped.search(slice(&clean, r.saturating_sub(3), r), 0).is_some()) {
                continue;
            }
            let row = txt(&fresh(&clean));
            let body_indent = txt(&indent(source, stmts[0].0));
            let var_s = txt(&var);
            let mut common: Vec<(usize, usize, Text)> = places.iter().map(|&(a, b)| { let (x, y) = remove(source, a, b); (x, y, vec![]) }).collect();
            common.push((stmts[0].0, stmts[0].0, cs(&format!("{var_s} = {row} * {} + {};\n{body_indent}", txt(&stride), txt(&init_val)))));
            common.push((opening + 1, opening + 1, cs(&format!("\n    s32 {row};"))));
            let tail_line = line_start(source, body_close);
            let at_end = (tail_line, tail_line, cs(&format!("{body_indent}{row}++;\n")));
            let in_place = (init_start, init_end, cs(&format!("{row} = 0;")));
            let (rx_, ry_) = remove(source, init_start, init_end);
            let moved = vec![(rx_, ry_, vec![]), (start, start, cs(&format!("{row} = 0;\n{}", txt(&indent(source, start)))))];
            let before;
            let mut choices: Vec<Vec<(usize, usize, Text)>>;
            match last {
                None => {
                    before = at_end.clone();
                    choices = vec![vec![before.clone(), in_place.clone()]];
                }
                Some(l) => {
                    before = (l.0, l.0, cs(&format!("{row}++;\n{}", txt(&indent(source, l.0)))));
                    choices = vec![vec![before.clone(), in_place.clone()], vec![at_end.clone(), in_place.clone()]];
                }
            }
            if !strip(slice(&clean, init_end, start)).is_empty() {
                let mut c = vec![before.clone()];
                c.extend(moved.iter().cloned());
                choices.push(c);
            }
            let mut edits: Vec<Vec<(usize, usize, Text)>> = choices
                .into_iter()
                .map(|extra| {
                    let mut e = common.clone();
                    e.extend(extra);
                    e
                })
                .collect();
            if zero_start(&clean, opening, start, body_open, body_close, last, &counter) {
                let mut tops = vec![stmts[0].0];
                let mut after = 0;
                let lead = format!(r"@I@\s*=\s*{}\s*\*\s*@T@(?:\s*\+\s*@T@)?\s*;", esc(&counter));
                while after < stmts.len() && fm(&lead, strip(&clean[stmts[after].0..stmts[after].1])).is_some() {
                    after += 1;
                }
                if 0 < after && after < stmts.len() {
                    tops.push(stmts[after].0);
                }
                for top in tops {
                    let mut own: Vec<(usize, usize, Text)> = places.iter().map(|&(a, b)| { let (x, y) = remove(source, a, b); (x, y, vec![]) }).collect();
                    let value = format!("{} * {}{}", txt(&counter), txt(&stride), if is_zero_text(&init_val)? { String::new() } else { format!(" + {}", txt(&init_val)) });
                    own.push((top, top, cs(&format!("{var_s} = {value};\n{body_indent}"))));
                    let (x, y) = remove(source, init_start, init_end);
                    own.push((x, y, vec![]));
                    edits.push(own);
                }
            }
            for mut each in edits {
                each.sort_by(|x, y| (y.0, y.1).cmp(&(x.0, x.1)));
                let mut text = source.to_vec();
                for (a, b, new) in &each {
                    text = apply(&text, *a, *b, new);
                }
                if text != source && !results.iter().any(|(_, t)| *t == text) {
                    results.push((FAMILY.to_string(), text));
                }
            }
        }
    }
    let header = header_variants(source, &clean, opening + 1, end - 1)?;
    let mut out: Vec<(String, Text)> = results.into_iter().take(LIMIT).collect();
    out.extend(header.into_iter().take(LIMIT));
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_constant_row_giv.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
