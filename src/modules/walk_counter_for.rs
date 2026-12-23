//! walk_counter_for.py: a table walk's stepped cursors and byte-stepped counter, written as the counted `for` loop over a plain
//! index. Public: [`variants`]`(source, name, header)`. `Err(())` (answered `ni`) only where the Python raises (`int(x, 0)` on a
//! decimal literal with a leading zero, a stride of 0, an unbalanced `}` in `_always_runs`) or `scaffold_strip` hands back.
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::scaffold_strip;
use super::wave3_m_util::{fullmatch, int0, strip};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "walk_counter_for";
const MERGE: &str = "walk_counter_merge";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][\da-fA-F]+|\d+)";
const NUMU: &str = r"(?:0[xX][\da-fA-F]+|\d+)U?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn gr<'a>(t: &'a [char], m: &Caps, k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn go<'a>(t: &'a [char], m: &Caps, k: usize) -> Option<&'a [char]> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    slice(t, a, b)
}

/// `_number(text)`: `int(text.strip().rstrip('uUlL'), 0)`.
fn number(text: &[char]) -> R<u128> {
    let mut t = strip(text).to_vec();
    while t.last().is_some_and(|c| "uUlL".contains(*c)) {
        t.pop();
    }
    int0(&t)?.ok_or(())
}

/// `_top_statements(clean, lo, hi)`.
fn top_statements(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut begin) = (vec![], 0i64, lo);
    for pos in lo..hi.min(clean.len()) {
        match clean[pos] {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    begin = pos + 1;
                }
            }
            ';' if depth == 0 => {
                out.push((begin, pos + 1));
                begin = pos + 1;
            }
            _ => {}
        }
    }
    out
}

/// `_always_runs(clean, opening, at, loop_start)`.
fn always_runs(clean: &[char], opening: usize, at: usize, loop_start: usize) -> R<bool> {
    let mut stack: Vec<usize> = vec![];
    for pos in opening..at {
        if clean[pos] == '{' {
            stack.push(pos);
        } else if clean[pos] == '}' {
            stack.pop().ok_or(())?;
        }
    }
    for brace in stack {
        let end = close(clean, brace, '{', '}').filter(|&c| c != 0);
        let mut n = brace;
        while n > 0 && py_isspace(clean[n - 1]) {
            n -= 1;
        }
        let bare = n > 0 && matches!(clean[n - 1], ';' | '{' | '}');
        if !bare && !end.is_some_and(|x| x > loop_start) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `_removal(clean, a, b)`.
fn removal(clean: &[char], a: usize, b: usize) -> (usize, usize) {
    let line = clean[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let tail = re(r"[ \t]*(?:\n|$)").match_at(&clean[b..], 0);
    if strip(&clean[line..a]).is_empty() {
        if let Some(t) = tail {
            return (line, b + t[1].unwrap());
        }
    }
    (a, b)
}

fn no_volatile(text: &[char]) -> Text {
    sub(&re(r"\*\s*volatile\s*\*"), text, &cs("**"))
}

struct Plan {
    counter: Text,
    cast: bool,
    bound: u128,
    suffix: &'static str,
    body: Text,
    drops: Vec<(usize, usize)>,
}

/// `_plan(source, clean, opening, end, loop)`.
fn plan(source: &[char], clean: &[char], opening: usize, end: usize, lp: (usize, usize, usize, usize, usize)) -> R<Option<Plan>> {
    let (start, body_open, body_end, cond_open, cond_end) = lp;
    let cond_text = sl(clean, cond_open + 1, cond_end - 1);
    let cond_re = format!(r"^[\s(]*(\(\s*u32\s*\)\s*)?({IDENT})[\s)]*<\s*({NUM})([uU])?[\s)]*$");
    let Some(cond) = re(&cond_re).match_at(cond_text, 0) else { return Ok(None) };
    let (counter, cast, bound_t) = (gr(cond_text, &cond, 2).to_vec(), go(cond_text, &cond, 1).is_some(), gr(cond_text, &cond, 3));
    let mut bound = number(bound_t)?;
    let suffix = if go(cond_text, &cond, 4).is_some() { "U" } else { "" };
    let (lo, hi) = (body_open + 1, body_end - 1);
    let body = sl(clean, lo, hi).to_vec();
    // (a, b, name, stride, is_count)
    let mut steps: Vec<(usize, usize, Text, u128)> = vec![];
    let count_re = format!(r"(?:({IDENT})\s*(?:\+\+|\+=\s*1U?|=\s*\1\s*\+\s*1U?)|\+\+\s*({IDENT}))\s*;");
    let step_re = format!(r"(?:({IDENT})\s*\+=\s*({NUMU})|({IDENT})\s*=\s*\3\s*\+\s*({NUMU}))\s*;");
    for (a, b) in top_statements(clean, lo, hi) {
        let text = strip(&clean[a..b]);
        let (count, step) = (full(&count_re, text), full(&step_re, text));
        if let Some(c) = count {
            steps.push((a, b, go(text, &c, 1).or(go(text, &c, 2)).unwrap().to_vec(), 1));
        } else if let Some(s) = step {
            let name = go(text, &s, 1).or(go(text, &s, 3)).unwrap().to_vec();
            let stride = go(text, &s, 2).or(go(text, &s, 4)).unwrap();
            steps.push((a, b, name, number(stride)?));
        }
    }
    let names: Vec<&Text> = steps.iter().map(|s| &s.2).collect();
    let uniq: BTreeSet<&Text> = names.iter().copied().collect();
    if !names.contains(&&counter) || uniq.len() != names.len() {
        return Ok(None);
    }
    let mut blanked = body.clone();
    for (a, b, _, _) in &steps {
        for k in a - lo..b - lo {
            blanked[k] = ' ';
        }
    }
    for (_, b, name, _) in &steps {
        if has(&format!(r"(?<![\w.>]){}\b", st(name)), &blanked[b - lo..]) {
            return Ok(None);
        }
    }
    let stride = steps.iter().find(|s| s.2 == counter).unwrap().3;
    if stride == 0 {
        return Err(());
    }
    if bound % stride != 0 || bound / stride < 1 {
        return Ok(None);
    }
    bound /= stride;
    // name -> (start, end, value span) of its last always-run initialisation
    let mut inits: Vec<(Text, (usize, usize, (usize, usize)))> = vec![];
    for name in &names {
        let r = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;{{}}]+);", st(name)));
        let region = &clean[opening..start];
        let mut hits: Vec<Caps> = vec![];
        for h in r.find_all(region) {
            if always_runs(clean, opening, opening + h[0].unwrap(), start)? {
                hits.push(h);
            }
        }
        let Some(h) = hits.last() else { return Ok(None) };
        inits.push(((*name).clone(), (opening + h[0].unwrap(), opening + h[1].unwrap(), (opening + h[2].unwrap(), opening + h[3].unwrap()))));
    }
    let init_of = |n: &[char]| inits.iter().find(|(k, _)| k == n).unwrap().1;
    let zero_span = init_of(&counter).2;
    let zero = strip(&clean[zero_span.0..zero_span.1]);
    if full(&format!(r"{NUM}[uU]?"), zero).is_none() || number(zero)? != 0 {
        return Ok(None);
    }
    let ahead = &clean[cond_end..end];
    let mut companions: Vec<(Text, (Text, u128))> = vec![];
    let mut keep_init: BTreeSet<Text> = BTreeSet::new();
    let ident = re(IDENT);
    for name in &names {
        if **name == counter {
            continue;
        }
        let step = steps.iter().find(|s| &s.2 == *name).unwrap();
        let ini = init_of(name);
        let value = strip(&clean[ini.2 .0..ini.2 .1]).to_vec();
        let gap = &clean[ini.1..start];
        let mut touched = gap.to_vec();
        touched.extend_from_slice(&clean[lo..hi]);
        let n = st(name);
        let mut idents: BTreeSet<Text> = BTreeSet::new();
        for m in ident.find_all(&value) {
            idents.insert(value[m[0].unwrap()..m[1].unwrap()].to_vec());
        }
        if has(&format!(r"(?<![\w.>]){n}\b"), ahead)
            || has(&format!(r"(?&)\s*{n}\b"), &clean[opening..end])
            || has(&format!(r"(?<![\w.>]){n}\b"), &clean[cond_open..cond_end])
            || idents.iter().any(|i| {
                let i = e(i);
                has(&format!(r"(?<![\w.>]){i}\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{i}\b|\b{i}\s*(?:\+\+|--)"), &touched)
            })
        {
            return Ok(None);
        }
        companions.push(((*name).clone(), (value, step.3)));
        if has(&format!(r"(?<![\w.>]){n}\b"), gap) {
            keep_init.insert((*name).clone());
        }
    }
    let mut edits: Vec<(usize, usize, Text)> = steps.iter().map(|(a, b, _, _)| (a - lo, b - lo, vec![])).collect();
    let ctr = st(&counter);
    for (name, (value, step)) in &companions {
        let n = st(name);
        let mut taken: Vec<(usize, usize, Text)> = vec![];
        let around = format!(r"\(\s*({NUM})\s*\*\s*{step}\s*\)");
        let ev = e(value);
        let never = r"(?!)".to_string();
        let patterns = [
            format!(r"(?<![\w.>]){n}\s*([=!]=)\s*\(\s*{around}\s*\+\s*{ev}\s*\)"),
            format!(r"(?<![\w.>]){n}\s*([=!]=)\s*\(\s*{ev}\s*\+\s*{around}\s*\)"),
            if *step == 1 { format!(r"(?<![\w.>]){n}\s*([=!]=)\s*\(\s*{ev}\s*\+\s*({NUM})\s*\)") } else { never },
        ];
        for p in &patterns {
            for h in re(p).find_all(&body) {
                let (hs, he) = (h[0].unwrap(), h[1].unwrap());
                if !taken.iter().any(|t| t.0 < he && hs < t.1) {
                    let mut t = cs(&format!("{ctr} {} ", st(gr(&body, &h, 1))));
                    t.extend(cs(&number(gr(&body, &h, 2))?.to_string()));
                    taken.push((hs, he, t));
                }
            }
        }
        edits.extend(taken.iter().cloned());
        let scaled = if *step != 1 { format!("{ctr} * {step}") } else { ctr.clone() };
        let mut value_text = if full(IDENT, value).is_some() { st(value) } else { format!("({})", st(value)) };
        let region = &clean[opening..end];
        if has(&format!(r"\b(?:char|u8|s8)\s*\*\s*{n}\s*;"), region) && has(&format!(r"\b(?:s16|u16|s32|u32|int|f32)\s+{}\s*\[", e(&cs(&value_text))), region) {
            value_text = format!("(char *) {value_text}");
        }
        for u in re(&format!(r"(?<![\w.>]){n}\b")).find_all(&body) {
            let us = u[0].unwrap();
            if !taken.iter().any(|t| t.0 <= us && us < t.1) && !steps.iter().any(|(a, b, _, _)| a - lo <= us && us < b - lo) {
                edits.push((us, u[1].unwrap(), cs(&format!("({value_text} + {scaled})"))));
            }
        }
    }
    if stride != 1 {
        let mut covered: Vec<(usize, usize)> = vec![];
        let label_re = re(&format!(r"[{{}}]|\bcase\s+({NUM})\s*:"));
        for h in re(&format!(r"\bswitch\s*\(\s*{ctr}\s*\)\s*\{{")).find_all(&body) {
            let switch_end = close(&body, h[1].unwrap() - 1, '{', '}');
            covered.push((h[0].unwrap(), h[1].unwrap()));
            let mut depth = 0i64;
            let region = match switch_end {
                Some(s) => sl(&body, h[1].unwrap() - 1, s),
                None => &body[h[1].unwrap() - 1..],
            };
            for label in label_re.find_all(region) {
                let t = &region[label[0].unwrap()..label[1].unwrap()];
                if t == ['{'] {
                    depth += 1;
                } else if t == ['}'] {
                    depth -= 1;
                } else if depth == 1 {
                    let n = number(gr(region, &label, 1))?;
                    let at = h[1].unwrap() - 1 + label[0].unwrap();
                    let rep = if n % stride == 0 { cs(&format!("case {}:", n / stride)) } else { vec![] };
                    edits.push((at, h[1].unwrap() - 1 + label[1].unwrap(), rep));
                }
            }
        }
        let eq = re(&format!(r"(?<![\w.>]){ctr}\s*([=!]=)\s*({NUM})\b|\b({NUM})\s*([=!]=)\s*{ctr}\b"));
        for h in eq.find_all(&body) {
            let nt = go(&body, &h, 2).or(go(&body, &h, 3)).unwrap();
            let n = number(nt)?;
            if n % stride != 0 {
                return Ok(None);
            }
            covered.push((h[0].unwrap(), h[1].unwrap()));
            let op = go(&body, &h, 1).or(go(&body, &h, 4)).unwrap();
            edits.push((h[0].unwrap(), h[1].unwrap(), cs(&format!("{ctr} {} {}", st(op), n / stride))));
        }
        for u in re(&format!(r"(?<![\w.>]){ctr}\b")).find_all(&body) {
            let us = u[0].unwrap();
            if !covered.iter().any(|&(a, b)| a <= us && us < b) && !steps.iter().any(|(a, b, _, _)| a - lo <= us && us < b - lo) {
                edits.push((us, u[1].unwrap(), cs(&format!("({ctr} * {stride})"))));
            }
        }
    }
    edits.sort_by(|x, y| (x.0, std::cmp::Reverse(x.1 - x.0)).cmp(&(y.0, std::cmp::Reverse(y.1 - y.0))));
    let mut text: Text = source[lo..hi].to_vec();
    let mut kept: Vec<(usize, usize, Text)> = vec![];
    let mut last: i64 = -1;
    for (a, b, v) in edits {
        if a as i64 >= last {
            last = b as i64;
            kept.push((a, b, v));
        }
    }
    kept.sort();
    kept.reverse();
    for (a, b, v) in &kept {
        let mut t = sl(&text, 0, *a).to_vec();
        t.extend_from_slice(v);
        t.extend_from_slice(sl(&text, *b, text.len()));
        text = t;
    }
    let drops: Vec<(usize, usize)> = companions.iter().filter(|(n, _)| !keep_init.contains(n)).map(|(n, _)| (init_of(n).0, init_of(n).1)).collect();
    Ok(Some(Plan { counter, cast, bound, suffix, body: no_volatile(&text), drops }))
}

/// `_unsigned(source, counter)`.
fn unsigned(source: &[char], counter: &[char]) -> Text {
    let r = re_m(&format!(r"^([ \t]*)(?:long|s32|int|signed|unsigned)\b[ \t]+{}[ \t]*;", st(counter)));
    match r.search(source, 0) {
        Some(m) => {
            let mut out = source[..m[0].unwrap()].to_vec();
            out.extend_from_slice(&source[m[2].unwrap()..m[3].unwrap()]);
            out.extend(cs(&format!("u32 {};", st(counter))));
            out.extend_from_slice(&source[m[1].unwrap()..]);
            out
        }
        None => source.to_vec(),
    }
}

/// `_rewrite(source, name, as_for)`.
fn rewrite(source: &[char], name: &[char], as_for: bool) -> R<Option<Text>> {
    let Some(span) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Ok(None) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&c| c != 0) else { return Ok(None) };
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut counters: Vec<(Text, bool)> = vec![];
    for hit in re(r"\bdo\s*\{").find_all(&clean[opening..end]) {
        let (start, body_open) = (opening + hit[0].unwrap(), opening + hit[1].unwrap() - 1);
        let Some(body_end) = close(&clean, body_open, '{', '}').filter(|&c| c != 0) else { continue };
        let Some(tail) = re(r"\s*while\s*\(").match_at(sl(&clean, body_end, end), 0) else { continue };
        let cond_open = body_end + tail[1].unwrap() - 1;
        let Some(cond_end) = close(&clean, cond_open, '(', ')').filter(|&c| c != 0) else { continue };
        let Some(semi) = re(r"\s*;").match_at(sl(&clean, cond_end, end), 0) else { continue };
        let Some(p) = plan(source, &clean, opening, end, (start, body_open, body_end, cond_open, cond_end))? else { continue };
        let ctr = st(&p.counter);
        let test = format!("{}{ctr} < {}{}", if p.cast { "(u32) " } else { "" }, p.bound, p.suffix);
        if as_for {
            edits.push((start, body_open, cs(&format!("for (; {test}; {ctr}++) "))));
            edits.push((body_open + 1, body_end - 1, p.body.clone()));
            edits.push((body_end - 1, cond_end + semi[1].unwrap(), cs("}")));
        } else {
            let mut b = p.body.clone();
            b.extend(cs(&format!("\n{ctr} += 1;\n")));
            edits.push((body_open + 1, body_end - 1, b));
            edits.push((cond_open + 1, cond_end - 1, cs(&test)));
        }
        for (a, b) in &p.drops {
            let (x, y) = removal(&clean, *a, *b);
            edits.push((x, y, vec![]));
        }
        counters.push((p.counter, p.cast));
    }
    if edits.is_empty() {
        return Ok(None);
    }
    let mut ordered = edits.clone();
    ordered.sort();
    if ordered.windows(2).any(|w| w[1].0 < w[0].1) {
        return Ok(None);
    }
    let mut text = source.to_vec();
    let mut rev = edits;
    rev.sort();
    rev.reverse();
    for (a, b, v) in &rev {
        let mut t = sl(&text, 0, *a).to_vec();
        t.extend_from_slice(v);
        t.extend_from_slice(sl(&text, *b, text.len()));
        text = t;
    }
    for (counter, cast) in &counters {
        if *cast {
            text = unsigned(&text, counter);
        }
    }
    Ok(if text != source { Some(text) } else { None })
}

/// `_inline_scratch(source, name)`.
fn inline_scratch(source: &[char], name: &[char]) -> Option<Text> {
    let span = find(source, name)?;
    let clean = blank(source);
    let r = re(&format!(r"({IDENT})\s*=\s*([^;{{}}=]+?)\s*;\s*({IDENT})\s*=\s*\1\s*([-+])\s*({NUM})\s*;"));
    let region = &clean[..span.1.min(clean.len())];
    let mut text = source.to_vec();
    for hit in finditer(&r, region, span.0, span.1).iter().rev() {
        let later = sl(&clean, hit[1].unwrap(), span.1);
        let (v, w) = (gr(&clean, hit, 1), gr(&clean, hit, 3));
        let vs = st(v);
        if v == w || has(&format!(r"(?<![\w.>]){vs}\b"), later) || has(&format!(r"(?&)\s*{vs}\b"), sl(&clean, span.0, span.1)) {
            continue;
        }
        let mut out = text[..hit[0].unwrap()].to_vec();
        out.extend(cs(&format!("{} = {} {} {};", st(w), st(strip(gr(&clean, hit, 2))), st(gr(&clean, hit, 4)), st(gr(&clean, hit, 5)))));
        out.extend_from_slice(&text[hit[1].unwrap()..]);
        text = out;
    }
    if text != source { Some(text) } else { None }
}

/// `_unify(source, name)`.
fn unify(source: &[char], name: &[char]) -> Option<Text> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0)?;
    let end = close(&clean, opening, '{', '}').filter(|&c| c != 0)?;
    let mut loops: Vec<(Text, usize, usize, bool)> = vec![];
    let for_re = re(&format!(r"\bfor\s*\(\s*;\s*(?:\(u32\)\s*)?({IDENT})\s*<\s*{NUM}U?\s*;\s*\1\+\+\s*\)\s*\{{"));
    for hit in for_re.find_all(&clean[opening..end]) {
        let body_open = opening + hit[1].unwrap() - 1;
        let loop_end = close(&clean, body_open, '{', '}');
        let c = gr(&clean[opening..end], &hit, 1).to_vec();
        let mut init = None;
        for f in re(&format!(r"(?<![\w.>]){}\s*=\s*0U?\s*;", st(&c))).find_all(&clean[opening..opening + hit[0].unwrap()]) {
            init = Some(f);
        }
        let matched: Text = clean[opening + hit[0].unwrap()..opening + hit[1].unwrap()].iter().copied().filter(|&ch| ch != ' ').collect();
        if let (Some(le), Some(init)) = (loop_end.filter(|&x| x != 0), init) {
            loops.push((c, opening + init[0].unwrap(), le, st(&matched).contains("(u32)")));
        }
    }
    let mut eligible: Vec<(Text, usize, usize, bool)> = vec![];
    for (counter, init, loop_end, uns) in &loops {
        let c = st(counter);
        let outside: Vec<Caps> = re(&format!(r"(?<![\w.>]){c}\b"))
            .find_all(&clean[opening..end])
            .into_iter()
            .filter(|m| !(*init <= opening + m[0].unwrap() && opening + m[0].unwrap() < *loop_end))
            .collect();
        let mut ok = true;
        for m in &outside {
            let at = opening + m[0].unwrap();
            let after = re(r"[ \t]*;|[ \t]*\n").match_at(&clean[opening + m[1].unwrap()..], 0).is_some();
            let ls = clean[..at].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
            let le_ = clean[at..].iter().position(|&ch| ch == '\n').map(|p| p + at);
            // Python slices `clean[ls:clean.find('\n', at)]`, and `find` gives -1 when there is none
            let seg: &[char] = match le_ {
                Some(x) => &clean[ls..x],
                None => &clean[ls..clean.len().saturating_sub(1).max(ls)],
            };
            let decl = re_m(&format!(r"^[ \t]*[A-Za-z_][\w ]*[ \t]{c}[ \t]*;[ \t]*$")).search(seg, 0).is_some();
            if !(after && decl) {
                ok = false;
                break;
            }
        }
        if ok {
            eligible.push((counter.clone(), *init, *loop_end, *uns));
        }
    }
    let distinct: BTreeSet<&Text> = eligible.iter().map(|x| &x.0).collect();
    if eligible.len() < 2 || distinct.len() < eligible.len() {
        return None;
    }
    let canonical = eligible[0].0.clone();
    let mut text = source.to_vec();
    let mut rest: Vec<&(Text, usize, usize, bool)> = eligible[1..].iter().collect();
    rest.sort_by_key(|x| std::cmp::Reverse(x.1));
    for (counter, init, loop_end, _) in rest {
        let region = sl(&text, *init, *loop_end).to_vec();
        let replaced = sub(&re(&format!(r"(?<![\w.>]){}\b", st(counter))), &region, &canonical);
        let mut out = text[..(*init).min(text.len())].to_vec();
        out.extend(replaced);
        out.extend_from_slice(sl(&text, *loop_end, text.len()));
        text = out;
    }
    for (counter, ..) in &eligible[1..] {
        let r = re_m(&format!(r"^[ \t]*[A-Za-z_][\w ]*[ \t]{}[ \t]*;[ \t]*\n", st(counter)));
        if let Some(m) = r.search(&text, 0) {
            let mut out = text[..m[0].unwrap()].to_vec();
            out.extend_from_slice(&text[m[1].unwrap()..]);
            text = out;
        }
    }
    if eligible.iter().any(|x| x.3) {
        text = unsigned(&text, &canonical);
    }
    if text != source { Some(text) } else { None }
}

/// `variants(source, name, header='')`.
/// `label: { BODY } if (c) { goto label; }` (the label's only use) written `do { BODY } while (c);`: the form
/// `explicit_loop_backedge` and `do_while_goto_loop` leave, which `rewrite` reads as a do loop. An N64 transform copy (KMC GCC
/// 2.7.2): saved best 10 in that form, no child; the flat do/while's child 20.
fn label_loop_as_do(source: &[char], name: &[char]) -> Option<Text> {
    let (start, end) = find(source, name)?;
    let clean = blank(source);
    let label = re(&format!(r"(?<![\w.>])({IDENT})\s*:\s*\{{"));
    for hit in finditer(&label, &clean, start, end) {
        let (at, open) = (hit[0]?, hit[1]? - 1);
        let tag = &clean[hit[2]?..hit[3]?];
        let shut = close(&clean, open, '{', '}')? - 1; // (`close` answers the index after the brace)
        let after = re(&format!(r"\A\s*if\s*\(([^;{{}}]+)\)\s*\{{\s*goto\s+{}\s*;\s*\}}", e(tag)));
        let Some(tail) = after.search(slice(&clean, shut + 1, end), 0) else { continue };
        if re(&format!(r"\b{}\b", e(tag))).find_all(slice(&clean, start, end)).len() != 2 {
            continue;
        }
        let (c0, c1) = (shut + 1 + tail[2]?, shut + 1 + tail[3]?);
        let mut out = source[..at].to_vec();
        out.extend(cs("do {"));
        out.extend_from_slice(&source[open + 1..shut]);
        out.extend(cs("} while ("));
        out.extend_from_slice(strip(&source[c0..c1]));
        out.extend(cs(");"));
        out.extend_from_slice(&source[shut + 1 + tail[1]?..]);
        return Some(out);
    }
    None
}

/// `do { { BODY } } while (c);` with the inner braces dropped (scaffolding's output).
fn braced_do_body_opened(source: &[char], name: &[char]) -> Option<Text> {
    let (start, end) = find(source, name)?;
    let clean = blank(source);
    for hit in finditer(&re(r"\bdo\s*\{\s*\{"), &clean, start, end) {
        let (outer, inner) = (hit[0]? + clean[hit[0]?..].iter().position(|&c| c == '{')?, hit[1]? - 1);
        let (Some(inner_shut), Some(outer_shut)) = (close(&clean, inner, '{', '}'), close(&clean, outer, '{', '}')) else { continue };
        let (inner_shut, outer_shut) = (inner_shut - 1, outer_shut - 1);
        if !strip(&clean[inner_shut + 1..outer_shut]).is_empty() {
            continue;
        }
        let mut out = source[..inner].to_vec();
        out.extend_from_slice(&source[inner + 1..inner_shut]);
        out.extend_from_slice(&source[inner_shut + 1..]);
        return Some(out);
    }
    None
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let stripped = scaffold_strip::plain(source, name, header).ok_or(())?.filter(|t| !t.is_empty());
    let mut texts: Vec<Text> = stripped.into_iter().collect();
    texts.push(source.to_vec());
    // the same loop as the search leaves it: `label: { BODY } if (c) { goto label; }`, or a do body in one more brace pair
    for shape in [label_loop_as_do(source, name), braced_do_body_opened(source, name)].into_iter().flatten() {
        if !texts.contains(&shape) {
            texts.push(shape);
        }
    }
    for text in &texts {
        for as_for in [true, false] {
            let Some(child) = rewrite(text, name, as_for)?.filter(|c| !c.is_empty()) else { continue };
            if seen.contains(&child) {
                continue;
            }
            seen.push(child.clone());
            out.push((FAMILY.into(), child.clone()));
            let tidy = if as_for { inline_scratch(&child, name).filter(|t| !t.is_empty()) } else { None };
            let merged = if as_for { unify(tidy.as_ref().unwrap_or(&child), name).filter(|t| !t.is_empty()) } else { None };
            if let Some(m) = merged {
                if !seen.contains(&m) {
                    seen.push(m.clone());
                    out.push((FAMILY.into(), m));
                }
            }
        }
    }
    let tidy = inline_scratch(source, name).filter(|t| !t.is_empty());
    if let Some(t) = &tidy {
        if !seen.contains(t) {
            seen.push(t.clone());
            out.push((MERGE.into(), t.clone()));
        }
    }
    let merged = unify(tidy.as_ref().unwrap_or(&source.to_vec()), name).filter(|t| !t.is_empty());
    if let Some(m) = merged {
        if !seen.contains(&m) {
            out.push((MERGE.into(), m));
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "walk_counter_for.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(variants(&text(a[0]), &text(a[1]), &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;

    const LABEL: &str = "void f(f32 *a, f32 *b) {\n    s32 i;\n    f32 *p;\n    i = 0;\n    p = b;\n    rows:\n    {\n        a[0] = *p;\n        i += 1;\n        p += 1;\n    }\n\n    if (i < 3)\n    {\n        goto rows;\n    }\n}\n";

    #[test]
    fn reads_the_label_loop_as_a_do_loop() {
        let text: String = label_loop_as_do(&cs(LABEL), &cs("f")).unwrap().iter().collect();
        assert!(text.contains("    do {\n        a[0] = *p;\n        i += 1;\n        p += 1;\n    } while (i < 3);\n}"), "{text}");
        let twice = LABEL.replace("    p = b;\n", "    p = b;\n    if (!b) goto rows;\n");
        assert!(label_loop_as_do(&cs(&twice), &cs("f")).is_none());
    }

    #[test]
    fn opens_a_braced_do_body() {
        let src = "void f(void) {\n    do {\n        {\n            g();\n        }\n    } while (h());\n}\n";
        let text: String = braced_do_body_opened(&cs(src), &cs("f")).unwrap().iter().collect();
        assert!(!text.contains("{\n        {") && text.contains("g();") && text.matches('{').count() == 2, "{text}");
    }
}
