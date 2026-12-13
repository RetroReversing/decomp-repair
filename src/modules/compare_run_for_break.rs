//! compare_run_for_break.py: m2c's `goto` form of a compare of two runs, written as the indexed `for` loop with a `break`.
//! `ni`: a loop limit `int(text, 0)` rejects (a leading-zero decimal) or one beyond `u128`.
use super::csource::splitlines;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

fn g(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { g(&escape(t)) }
fn trunc(t: &[char], end: usize) -> &[char] { &t[..end.min(t.len())] }

fn step_re() -> Regex { re(&format!(r"\s*(?:({IDENT})\s*(?:\+\+|\+=\s*1)|\+\+\s*({IDENT}))\s*;")) }
fn step_name(t: &[char], m: &Caps) -> Text { if m[2].is_some() { group(t, m, 1).to_vec() } else { group(t, m, 2).to_vec() } }

/// `_block`: (inside start, inside end, offset past the `}`).
fn block(clean: &[char], pat: &Regex, at: usize) -> Option<(usize, usize, usize)> {
    let opened = pat.match_at(clean, at)?;
    let past = close(clean, opened[1].unwrap() - 1, '{', '}')?;
    if past == 0 { return None; }
    Some((opened[1].unwrap(), past - 1, past))
}

fn compare(clean: &[char], source: &[char], start: usize, end: usize) -> Option<(Text, Text, Text)> {
    let (mut depth, mut found) = (0i32, vec![]);
    for at in start..end {
        let c = clean[at];
        depth += (c == '(' || c == '[') as i32 - (c == ')' || c == ']') as i32;
        let two = slice(clean, at, at + 2);
        let prev = clean[(at + clean.len() - 1) % clean.len()];
        if depth == 0 && (two == ['=', '='] || two == ['!', '=']) && !"<>!=".contains(prev) { found.push(at); }
        if depth == 0 && (two == ['&', '&'] || two == ['|', '|']) { return None; }
    }
    if found.len() != 1 { return None; }
    let at = found[0];
    Some((strip(slice(source, start, at)).to_vec(), slice(clean, at, at + 2).to_vec(), strip(slice(source, at + 2, end)).to_vec()))
}

/// `_latch`: (steps, counter, limit) or `Err` for `ni`; Ok(None) for no match.
fn latch(clean: &[char], start: usize, end: usize, label: &str) -> Result<Option<(Vec<Text>, Text, Text)>, ()> {
    let (mut steps, mut at) = (vec![], start);
    let sre = step_re();
    let cut = trunc(clean, end);
    while let Some(h) = sre.match_at(cut, at) {
        steps.push(step_name(cut, &h));
        at = h[1].unwrap();
    }
    let tail = re(&format!(r"\s*if\s*\(\s*({IDENT})\s*<\s*({NUMBER})\s*\)\s*(?:\{{\s*goto\s+{label}\s*;\s*\}}|goto\s+{label}\s*;)\s*$"))
        .match_at(cut, at);
    let Some(tail) = tail else { return Ok(None) };
    let limit = group(cut, &tail, 2).to_vec();
    let mut digits = limit.clone();
    while matches!(digits.last(), Some('u' | 'U' | 'l' | 'L')) { digits.pop(); }
    let v = int0(&digits)?.ok_or(())?;
    if v == 0 { return Ok(None); }
    Ok(Some((steps, group(cut, &tail, 1).to_vec(), limit)))
}

type Spans = Vec<(Text, (usize, usize))>;

fn inits(clean: &[char], floor: usize, label_at: usize, wanted: &[Text]) -> Option<(Spans, Vec<(usize, usize)>)> {
    let (mut values, mut cuts): (Spans, Vec<(usize, usize)>) = (vec![], vec![]);
    let mut end = label_at;
    let set = format!(r"{IDENT}\s*=(?!=)\s*[^;{{}}=]+;");
    let fence_re = re(&format!(r"\bdo\s*\{{((?:\s*{set})+)\s*\}}\s*while\s*\(\s*0\s*\)\s*;\s*$"));
    let sets_re = re(&format!(r"({IDENT})\s*=\s*([^;{{}}=]+);"));
    let last_re = re(&format!(r"(?<![\w.>*\]])({IDENT})\s*=(?!=)\s*([^;{{}}=]+);\s*$"));
    while wanted.iter().any(|w| !values.iter().any(|(n, _)| n == w)) {
        let text = slice(clean, floor, end);
        if let Some(fence) = fence_re.search(text, 0) {
            let body = group(text, &fence, 1);
            let sets = finditer(&sets_re, body, 0, body.len());
            let base = floor + fence[2].unwrap();
            let names: Vec<Text> = sets.iter().map(|s| group(body, s, 1).to_vec()).collect();
            let mut uniq = names.clone();
            uniq.sort();
            uniq.dedup();
            if names.iter().any(|n| !wanted.contains(n)) || uniq.len() != names.len() || names.iter().any(|n| values.iter().any(|(k, _)| k == n)) {
                return None;
            }
            for s in &sets { values.push((group(body, s, 1).to_vec(), (base + s[4].unwrap(), base + s[5].unwrap()))); }
            cuts.push((floor + fence[0].unwrap(), floor + fence[1].unwrap()));
            end = floor + fence[0].unwrap();
            continue;
        }
        let last = last_re.search(text, 0)?;
        let name = group(text, &last, 1).to_vec();
        if !wanted.contains(&name) || values.iter().any(|(k, _)| *k == name) { return None; }
        values.push((name, (floor + last[4].unwrap(), floor + last[5].unwrap())));
        cuts.push((floor + last[0].unwrap(), floor + last[1].unwrap()));
        end = floor + last[0].unwrap();
    }
    Some((values, cuts))
}

fn pointed(part: &View, pointer: &[char]) -> Option<String> {
    let hit = re(&format!(r"(?<![\w])((?:unsigned\s+|signed\s+|struct\s+)?{IDENT})\s*\*\s*{}\s*;", g(pointer)))
        .search(slice(&part.clean, part.opening, part.end), 0)?;
    let region = slice(&part.clean, part.opening, part.end);
    let words: Vec<String> = g(group(region, &hit, 1)).split_whitespace().map(String::from).collect();
    Some(words.join(" "))
}

fn element(part: &View, name: &[char], pointer: &[char], base: &[char], counter: &str) -> Option<String> {
    let kind = pointed(part, pointer);
    let mut base: Text = strip(base).to_vec();
    let base_pat = format!(r"(?&)?{IDENT}(?:(?:\.|->){IDENT})*");
    if kind.is_none() || fullmatch(&[&cs(&base_pat)], 0, &base).is_none() {
        let k = kind.as_ref()?;
        let cast = fullmatch(&[&cs(&format!(r"\(\s*{}\s*\*\s*\)\s*({base_pat})", esc(&cs(k))))], 0, &base)?;
        base = group(&base, &cast, 1).to_vec();
    }
    let kind = kind.unwrap_or_default();
    let bs = g(&base);
    let head = slice(&part.clean, 0, part.opening);
    let region = slice(&part.clean, part.opening, part.end);
    if base.first() == Some(&'&') {
        let local = &bs[1..];
        let same = re(&format!(r"(?<![\w]){kind}\s+{local}\s*[;\[]")).search(region, 0).is_some();
        return Some(if same { format!("({bs})[{counter}]") } else { format!("(({kind} *) {bs})[{counter}]") });
    }
    let nm = (0..head.len()).rev().find(|&i| head[i..].starts_with(name));
    let from = match nm { Some(i) => i, None => head.len().saturating_sub(1) };
    let eb = esc(&base);
    let same = re(&format!(r"(?<![\w]){kind}\s*\*\s*{eb}\s*[,)]")).search(&head[from..], 0).is_some()
        || re(&format!(r"(?<![\w]){kind}\s*(?:\*\s*{eb}\s*;|\s{eb}\s*\[)")).search(region, 0).is_some();
    Some(if same { format!("{bs}[{counter}]") } else { format!("(({kind} *) {bs})[{counter}]") })
}

struct Run { start: usize, end: usize, label: usize, counter: Text, limit: Text, sides: Vec<Text>, exit: Text }

fn run(part: &View, name: &[char], label: &Caps) -> Result<Option<Run>, ()> {
    let (source, clean) = (&part.source, &part.clean);
    let word = group(clean, label, 1).to_vec();
    let ws = g(&word);
    let region = slice(clean, part.opening, part.end);
    if ws == "case" || ws == "default" || finditer(&re(&format!(r"\bgoto\s+{ws}\s*;")), region, 0, region.len()).len() != 1 { return Ok(None); }
    let (mut at, mut early) = (label[1].unwrap(), Vec::<Text>::new());
    let sre = step_re();
    while let Some(h) = sre.match_at(clean, at) {
        early.push(step_name(clean, &h));
        at = h[1].unwrap();
    }
    let head = re(r"\s*if\s*\(").match_at(clean, at);
    let past = match &head { Some(h) => close_paren(clean, h[1].unwrap() - 1), None => None };
    let Some(past) = past else { return Ok(None) };
    if past == 0 { return Ok(None); }
    let Some((left, operator, right)) = compare(clean, source, head.as_ref().unwrap()[1].unwrap(), past - 1) else { return Ok(None) };
    let Some(first) = block(clean, &re(r"\s*\{"), past) else { return Ok(None) };
    let other = block(clean, &re(r"\s*else\s*\{"), first.2);
    let (going, leaving) = if operator == ['=', '='] { (Some(first), other) } else { (other, Some(first)) };
    let end = other.map_or(first.2, |o| o.2);
    let Some(going) = going else { return Ok(None) };
    let Some((steps, counter, limit)) = latch(clean, going.0, going.1, &ws)? else { return Ok(None) };
    let mut all = early.clone();
    all.extend(steps);
    let mut uniq = all.clone();
    uniq.sort();
    uniq.dedup();
    if all.iter().filter(|s| **s == counter).count() != 1 || early.contains(&counter) || uniq.len() != all.len() { return Ok(None); }
    let pointers: Vec<Text> = all.iter().filter(|s| **s != counter).cloned().collect();
    let exit_text = leaving.map_or(vec![], |l| strip(slice(source, l.0, l.1)).to_vec());
    let exit_clean = leaving.map_or(vec![], |l| slice(clean, l.0, l.1).to_vec());
    if re(r"\b(?:goto|break|continue|case|default|switch|for|while|do)\b|(?<!\?)\b[A-Za-z_]\w*\s*:(?!:)").search(&exit_clean, 0).is_some() { return Ok(None); }
    let mut wanted = vec![counter.clone()];
    wanted.extend(pointers.iter().cloned());
    let Some((values, cuts)) = inits(clean, part.opening + 1, label[0].unwrap(), &wanted) else { return Ok(None) };
    let span_of = |n: &Text| values.iter().find(|(k, _)| k == n).unwrap().1;
    let cs_ = span_of(&counter);
    if g(strip(slice(source, cs_.0, cs_.1))) != "0" { return Ok(None); }
    let cn = g(&counter);
    let mut sides = vec![left, right];
    for pointer in &pointers {
        let pat = cs(&format!(r"\*\s*{}", g(pointer)));
        let reads: Vec<usize> = (0..2).filter(|&i| fullmatch(&[&pat], 0, &sides[i]).is_some()).collect();
        if reads.len() != 1 { return Ok(None); }
        let sp = span_of(pointer);
        let Some(el) = element(part, name, pointer, slice(source, sp.0, sp.1), &cn) else { return Ok(None) };
        sides[reads[0]] = cs(&el);
    }
    let start = cuts.iter().map(|c| c.0).min().unwrap();
    let idx = re(&format!(r"\[\s*{cn}\s*\]"));
    if !sides.iter().all(|s| idx.search(s, 0).is_some()) { return Ok(None); }
    let body = slice(clean, part.opening, part.end);
    for pointer in &pointers {
        let p = g(pointer);
        let mut outside = slice(clean, part.opening, start).to_vec();
        outside.extend(slice(clean, end, part.end));
        let wp = re(&format!(r"(?<![\w.>]){p}\b"));
        if finditer(&wp, &outside, 0, outside.len()).len() != 1 || re(&format!(r"(?&)\s*{p}\b")).search(body, 0).is_some()
            || wp.search(&exit_clean, 0).is_some() { return Ok(None); }
    }
    if re(&format!(r"(?&)\s*{cn}\b")).search(body, 0).is_some() { return Ok(None); }
    Ok(Some(Run { start, end, label: label[2].unwrap(), counter, limit, sides, exit: exit_text }))
}

fn sub_lit(re: &Regex, repl: &[char], t: &[char]) -> Text { super::wave3_m_util::sub(re, repl, t, 0) }

fn loop_text(source: &[char], r: &Run, counter: &str) -> Text {
    let line = (0..r.start.min(source.len())).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
    let indent: String = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    let rc = g(&r.counter);
    let idx = re(&format!(r"\[{rc}\]"));
    let sides: Vec<String> = r.sides.iter().map(|s| g(&sub_lit(&idx, &cs(&format!("[{counter}]")), s))).collect();
    let exit_text = sub_lit(&re(&format!(r"(?<![\w.>]){rc}\b")), &cs(counter), &r.exit);
    let mut inner = String::new();
    for row in splitlines(&exit_text) {
        let t = g(strip(row));
        if !t.is_empty() { inner += &format!("{indent}        {t}\n"); }
    }
    cs(&format!("for ({counter} = 0; {counter} < {}; {counter}++) {{\n{indent}    if ({} != {}) {{\n{inner}{indent}        break;\n{indent}    }}\n{indent}}}",
                g(&r.limit), sides[0], sides[1]))
}

fn owned(part: &View, r: &Run) -> bool {
    let mut outside = slice(&part.clean, part.opening, r.start).to_vec();
    outside.extend(slice(&part.clean, r.end, part.end));
    finditer(&re(&format!(r"(?<![\w.>]){}\b", g(&r.counter))), &outside, 0, outside.len()).len() == 1
}

fn write(part: &View, runs: &[&Run], shared: Option<&Text>) -> Text {
    let mut edits: Vec<Edit> = runs.iter().map(|r| {
        let c = shared.map_or_else(|| g(&r.counter), |s| g(s));
        (r.start, r.end, loop_text(&part.source, r, &c))
    }).collect();
    if let Some(sh) = shared {
        let mut others: Vec<&Text> = runs.iter().map(|r| &r.counter).filter(|c| *c != sh).collect();
        others.sort();
        others.dedup();
        for other in others {
            let region = slice(&part.clean, part.opening, part.end);
            let pat = re_m(&format!(r"(?m)^[ \t]*(?:unsigned\s+|signed\s+)?{IDENT}\s+{}\s*;[ \t]*\n", g(other)));
            if let Some(d) = pat.search(region, 0) { edits.push((part.opening + d[0].unwrap(), part.opening + d[1].unwrap(), vec![])); }
        }
    }
    edit(&part.source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if !part.body().windows(4).any(|w| w == ['g', 'o', 't', 'o']) { return Some(vec![]); }
    let mut runs: Vec<Run> = vec![];
    let label_re = re(&format!(r"(?<![\w.?:])({IDENT})[ \t]*:(?![:=])\s*"));
    for label in finditer(&label_re, &part.clean, part.opening, part.end) {
        if let Some(r) = run(&part, name, &label).ok()? {
            if runs.last().map_or(true, |l| l.end <= r.start) { runs.push(r); }
        }
    }
    if runs.is_empty() { return Some(vec![]); }
    let mut out = vec![];
    let all: Vec<&Run> = runs.iter().collect();
    let mut counters: Vec<&Text> = runs.iter().map(|r| &r.counter).collect();
    counters.sort();
    counters.dedup();
    if runs.len() > 1 && counters.len() > 1 && runs.iter().all(|r| owned(&part, r)) {
        out.push((cs("compare_run_shared_counter"), write(&part, &all, Some(&runs[0].counter))));
    }
    out.push((cs("compare_run_for_break"), write(&part, &all, None)));
    if runs.len() > 1 {
        for r in runs.iter().take(4) { out.push((cs("compare_run_for_break"), write(&part, &[r], None))); }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_run_for_break.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
