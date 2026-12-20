//! implied_loop_guard.py: a guard that only repeats a loop's first test, removed. Complete for every argument except a loop bound
//! that does not fit an `i128` (Python's `int` is unbounded): that answers `None` ("keep the Python").
use super::csource::{find_char, rfind_char, sl, strip};
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::pattern_repairs::{blank_tail, close, finditer, group, re, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "implied_loop_guard";
const LIMIT: usize = 4;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn atom() -> String {
    format!(r"(?:{IDENT}|{NUMBER})")
}

fn mirror(op: &[char]) -> Text {
    let s: String = op.iter().collect();
    cs(match s.as_str() { "<" => ">", ">" => "<", "<=" => ">=", ">=" => "<=", _ => "!=" })
}

type Cmp = (Text, Text, Text);

/// `_comparison(text)`.
fn comparison(text: &[char]) -> R<Option<Cmp>> {
    let cast = re(r"\(\s*(?:[su](?:8|16|32)|int|unsigned(?:\s+int)?)\s*\)");
    let mut t = super::csource::sub(&cast, text, &[]);
    t = super::csource::sub(&re(r"\s+"), &t, &[]);
    t.retain(|&c| c != '(' && c != ')');
    let a = atom();
    let test = re(&format!(r"^(?P<left>{a})(?P<op><=|>=|!=|<|>)(?P<right>{a})$"));
    let Some(hit) = test.match_at(&t, 0) else { return Ok(None) };
    let value = |at: &[char]| -> R<Text> {
        if at[0].is_ascii_digit() { integer(at).map(|v| cs(&v.to_string())).ok_or(()) } else { Ok(at.to_vec()) }
    };
    Ok(Some((value(group(&t, &hit, test.names["left"]))?, group(&t, &hit, test.names["op"]).to_vec(), value(group(&t, &hit, test.names["right"]))?)))
}

fn implied(guard: &[char], test: &[char], counter: &[char], start: &[char]) -> R<bool> {
    let (Some(guard), Some(test)) = (comparison(guard)?, comparison(test)?) else { return Ok(false) };
    if counter != &test.0[..] && counter != &test.2[..] { return Ok(false); }
    let swap = |at: &Text| -> R<Text> {
        if at == counter { integer(start).map(|v| cs(&v.to_string())).ok_or(()) } else { Ok(at.clone()) }
    };
    // the operator is never the counter (an identifier)
    let first: Cmp = (swap(&test.0)?, test.1.clone(), swap(&test.2)?);
    let flipped: Cmp = (first.2.clone(), mirror(&first.1), first.0.clone());
    Ok(guard == first || guard == flipped)
}

fn skip(clean: &[char], mut at: usize, end: usize) -> usize {
    while at < end && py_isspace(clean[at]) { at += 1; }
    at
}

struct Guard { start: usize, condition: Text, opening: usize, after: usize }

fn guards(clean: &[char], part: &View) -> Vec<Guard> {
    let mut out = vec![];
    let else_end = re(r"\belse$");
    for hit in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        if else_end.search(rstrip(sl(clean, part.opening, hs)), 0).is_some() { continue; }
        let Some(stop) = close(clean, he - 1, '(', ')') else { continue };
        let opening = skip(clean, stop, part.end);
        if clean.get(opening) != Some(&'{') { continue; }
        let Some(after) = close(clean, opening, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(sl(clean, after, part.end), 0).is_some() { continue; }
        out.push(Guard { start: hs, condition: sl(clean, he, stop - 1).to_vec(), opening, after });
    }
    out
}

fn lstrip_len(line: &[char]) -> usize {
    line.iter().take_while(|&&c| py_isspace(c)).count()
}

fn blank(line: &[char]) -> bool { strip(line).is_empty() }

fn split_lines(t: &[char]) -> Vec<Text> {
    t.split(|&c| c == '\n').map(|p| p.to_vec()).collect()
}

fn dedent(text: &[char], indent: &[char]) -> Text {
    let lines = split_lines(text);
    let (first, rest) = lines.split_first().unwrap();
    if rest.is_empty() { return first.clone(); }
    let inner = rest.iter().filter(|l| !blank(l)).map(|l| lstrip_len(l)).min().unwrap_or(0);
    let mut out = first.clone();
    for line in rest {
        out.push('\n');
        if !blank(line) { out.extend_from_slice(indent); out.extend_from_slice(slice_from(line, inner)); } else { out.extend_from_slice(line); }
    }
    out
}

fn do_loop(source: &[char], part: &View, start: usize, guard: &[char], inside: usize, after: usize, indent: &[char]) -> R<Option<Text>> {
    let clean = &part.clean;
    let start_pat = format!(r"(?P<counter>{IDENT})\s*=\s*(?P<start>{NUMBER})\s*;");
    let begin_re = re(&start_pat);
    let begin = begin_re.match_at(clean, inside);
    let mut outside: Option<Vec<Option<usize>>> = None;
    let outside_re = re(&format!(r"(?<![\w.>]){start_pat}$"));
    let mut before: Text = vec![];
    let at = if let Some(b) = &begin { skip(clean, b[1].unwrap(), after) } else {
        before = rstrip(sl(clean, 0, start)).to_vec();
        outside = outside_re.search(&before, 0);
        let Some(o) = &outside else { return Ok(None) };
        let prior = rstrip(&before[..o[0].unwrap()]);
        if !matches!(prior.last(), Some(';' | '{' | '}')) { return Ok(None); }
        inside
    };
    let (m, names, text): (&Vec<Option<usize>>, _, &[char]) = match (&begin, &outside) {
        (Some(b), _) => (b, &begin_re.names, clean),
        (None, Some(o)) => (o, &outside_re.names, &before),
        _ => unreachable!(),
    };
    let counter = group(text, m, names["counter"]).to_vec();
    let value = group(text, m, names["start"]).to_vec();
    let Some(doo) = re(r"do\s*\{").match_at(clean, at) else { return Ok(None) };
    let Some(body_end) = close(clean, doo[1].unwrap() - 1, '{', '}') else { return Ok(None) };
    let Some(tail) = re(r"\s*while\s*\(").match_at(clean, body_end) else { return Ok(None) };
    let Some(test_end) = close(clean, tail[1].unwrap() - 1, '(', ')') else { return Ok(None) };
    if re(r"\s*;\s*\}$").match_at(sl(clean, test_end, after), 0).is_none() { return Ok(None); }
    let (do_end, tail_end) = (doo[1].unwrap(), tail[1].unwrap());
    let test = sl(clean, tail_end, test_end - 1);
    let body = sl(clean, do_end, body_end - 1);
    let c = esc(&counter);
    let step_re = re(&format!(r"(?<![\w.>])(?P<step>{c}\s*(?:\+\+|--|[+-]=\s*{NUMBER})|(?:\+\+|--)\s*{c})\s*;\s*$"));
    let Some(step) = step_re.search(body, 0) else { return Ok(None) };
    let step_at = step[0].unwrap();
    let prior = rstrip(&body[..step_at]);
    if !matches!(prior.last(), None | Some(';' | '{' | '}')) || re(r"\bcontinue\b").search(body, 0).is_some() || !implied(guard, test, &counter, &value)? {
        return Ok(None);
    }
    if begin.is_some() {
        let mut rest = sl(clean, part.opening, start).to_vec();
        rest.push(' ');
        rest.extend_from_slice(sl(clean, after, part.end));
        rest = super::csource::sub(&re(&format!(r"\b(?:u8|s8|u16|s16|u32|s32|int|short|char)\s+{c}\s*;")), &rest, &[]);
        rest = super::csource::sub(&re(&format!(r"(?<![\w.>]){c}\s*=(?!=)\s*{NUMBER}\s*;")), &rest, &[]);
        if re(&format!(r"(?<![\w.>]){c}\b")).search(&rest, 0).is_some() { return Ok(None); }
    }
    let kept = rstrip(sl(source, do_end, do_end + step_at)).to_vec();
    let inner: Text = if kept.first() == Some(&'\n') {
        let lines = split_lines(&kept[1..]);
        let width = if lines.iter().any(|l| !blank(l)) { lines.iter().filter(|l| !blank(l)).map(|l| lstrip_len(l)).min().unwrap() } else { 0 };
        let mut out = cs("{");
        for line in &lines {
            out.push('\n');
            if !blank(line) { out.extend_from_slice(indent); out.extend(cs("    ")); out.extend_from_slice(slice_from(line, width)); } else { out.extend_from_slice(line); }
        }
        out.push('\n');
        out.extend_from_slice(indent);
        out.push('}');
        out
    } else {
        let mut out = cs("{");
        out.extend_from_slice(&kept);
        out.extend(cs(" }"));
        out
    };
    let mut lp = cs("for (");
    lp.extend_from_slice(&counter);
    lp.extend(cs(" = "));
    lp.extend_from_slice(&value);
    lp.extend(cs("; "));
    lp.extend_from_slice(strip(sl(source, tail_end, test_end - 1)));
    lp.extend(cs("; "));
    lp.extend_from_slice(strip(group(body, &step, step_re.names["step"])));
    lp.extend(cs(") "));
    lp.extend(inner);
    let mut edits: Vec<Edit> = vec![(start, after, lp)];
    if let Some(o) = &outside {
        let (os, oe) = (o[0].unwrap(), o[1].unwrap());
        let line = (rfind_char(source, '\n', os) + 1) as usize;
        if blank(sl(source, line, os)) && source.get(oe) == Some(&'\n') { edits.push((line, oe + 1, vec![])); } else { edits.push((os, oe, vec![])); }
    }
    Ok(Some(edit(source, &edits)))
}

fn run(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut found: Vec<(String, Text)> = vec![];
    let for_re = re(&format!(r"for\s*\(\s*(?P<counter>{IDENT})\s*=\s*(?P<start>{NUMBER})\s*;(?P<test>[^;]*);"));
    for g in guards(clean, &part) {
        let inside = skip(clean, g.opening + 1, g.after);
        let ind: Text = {
            let prefix = slice(source, 0, g.start);
            let m = blank_tail(prefix);
            prefix[m[0].unwrap()..m[1].unwrap()].to_vec()
        };
        if let Some(lp) = for_re.match_at(clean, inside) {
            let open = find_char(clean, '(', inside) as usize;
            let Some(header) = close(clean, open, '(', ')') else { return Err(()) };
            let body = skip(clean, header, g.after);
            let Some(&bc) = clean.get(body) else { return Err(()) };
            let stop = if bc == '{' { close(clean, body, '{', '}') } else {
                let f = find_char(clean, ';', body);
                if f < 0 { None } else { Some(f as usize + 1) }
            };
            if let Some(stop) = stop {
                if blank(sl(clean, stop, g.after - 1)) && implied(&g.condition, group(clean, &lp, for_re.names["test"]), group(clean, &lp, for_re.names["counter"]), group(clean, &lp, for_re.names["start"]))? {
                    found.push((FAMILY.into(), edit(source, &[(g.start, g.after, dedent(sl(source, inside, stop), &ind))])));
                }
            }
            continue;
        }
        if let Some(child) = do_loop(source, &part, g.start, &g.condition, inside, g.after, &ind)? {
            found.push((FAMILY.into(), child));
        }
        if found.len() >= LIMIT { break; }
    }
    found.truncate(LIMIT);
    Ok(found)
}

/// `variants(source, name)`; `None` when a literal does not fit an `i128`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "implied_loop_guard.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".into()),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spent_regex_budget_does_not_panic() {
        // An error report: the indentation search ran out of regex steps on a long source and its "no match" was unwrapped
        // (implied_loop_guard.rs:197). A small budget and a long prefix make the same thing happen here.
        let mut src = String::from("void f(s16 i) {\n    s16 j;\n");
        for k in 0..200 {
            src.push_str(&format!("    use({k});\n"));
        }
        src.push_str("    if (i < 9) {\n        for (j = 0; j < 9; j++) {\n            use(j);\n        }\n    }\n}\n");
        let before = crate::pyre::set_step_budget(500);
        let out = std::panic::catch_unwind(|| variants(&cs(&src), &cs("f")));
        crate::pyre::set_step_budget(before);
        assert!(out.is_ok(), "the family panicked");
    }
}
