//! array_cursor_counter.py: a pointer walked through a global array on some passes, written as the array indexed by a
//! counter of its own. Complete for every argument (`variants(source, name, header='')`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, re_m, slice, splice, IDENT};
use super::wave3_m_util::{finditer, fullmatch, grp, lstrip, rstrip, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "array_cursor_counter";
const MAX_CURSORS: usize = 6;
const NOT_TYPES: [&str; 6] = ["return", "goto", "else", "case", "do", "sizeof"];

fn decl() -> crate::pyre::Regex {
    re(&format!(
        r"(?<=[;{{}}])(\s*)((?:(?:struct|union|unsigned|signed)\s+)?{IDENT})(?:\s+|(?=\*))\*\s*({IDENT})(\s*=\s*[^;,{{}}]+)?\s*;"
    ))
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn ends_with_any(t: &[char], ps: &[&str]) -> bool {
    ps.iter().any(|p| {
        let p = cs(p);
        t.len() >= p.len() && t[t.len() - p.len()..] == p[..]
    })
}

fn split_ws(t: &[char]) -> Vec<Text> {
    t.split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).map(|p| p.to_vec()).collect()
}

/// `_start(value, element)`.
fn start(value: &[char], element: &[char]) -> Option<Text> {
    let mut value = strip(value);
    if let Some(c) = re(&format!(r"\(\s*{}\s*\*\s*\)\s*", esc(element))).match_at(value, 0) {
        value = &value[c[1].unwrap()..];
    }
    let m = fullmatch(&[&cs(&format!(r"&\s*({IDENT})\s*\[\s*0\s*\]|({IDENT})"))], 0, value)?;
    Some(grp(value, &m, 1).or_else(|| grp(value, &m, 2)).filter(|g| !g.is_empty()).map(|g| g.to_vec())?)
}

/// `_array_of(text, array, element)`.
fn array_of(text: &[char], array: &[char], element: &[char]) -> bool {
    let kind = split_ws(element).iter().map(|p| esc(p)).collect::<Vec<_>>().join(r"\s+");
    re_m(&format!(
        r"(?:^|(?<=[;{{}}]))[ \t]*(?:(?:extern|static)\s+)?{kind}\s+{}\s*\[[^\]\[]*\]\s*[;=]",
        esc(array)
    ))
    .search(text, 0)
    .is_some()
}


type PlanEdit = (usize, usize, Option<Text>);

fn t(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn starts(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.len() >= p.len() && t[..p.len()] == p[..]
}

fn index_of(t: &[char], p: &str) -> usize {
    let p = cs(p);
    (0..t.len()).find(|&i| t[i..].starts_with(&p)).unwrap()
}

/// `_plan(body, clean, declared, found)`; `text` is the text `found` matched in (`body` or `clean`). `None` for Python's `None`.
fn plan(body: &[char], clean: &[char], declared: &[char], text: &[char], found: &Caps) -> Option<Vec<(usize, usize, Text)>> {
    let pointer = grp(text, found, 3).unwrap().to_vec();
    let element: Text = split_ws(grp(text, found, 2).unwrap()).join(&' ');
    if NOT_TYPES.iter().any(|n| cs(n) == element) {
        return None;
    }
    let word = esc(&pointer);
    let counter = t(&[&pointer, &cs("_index")]);
    if re(&format!(r"\b{}\b", esc(&counter))).search(clean, 0).is_some() {
        return None;
    }
    if re(&format!(r"(?<![&\w])&\s*{word}\b(?!\s*(?:\[|->))|\bsizeof\s*\(?\s*{word}\b")).search(clean, 0).is_some() {
        return None;
    }
    let init = grp(text, found, 4).map(|g| g.to_vec()).filter(|g| !g.is_empty());
    let found_end = found[1].unwrap();
    let after: Vec<Caps> = finditer(&re(&format!(r"(?<![\w.]){word}\b")), clean, 0, clean.len())
        .into_iter()
        .filter(|m| m[0].unwrap() >= found_end)
        .collect();
    if after.iter().any(|m| ends_with_any(rstrip(&clean[..m[0].unwrap()]), &["->"])) {
        return None;
    }
    let mut array: Option<Text> = None;
    if let Some(init) = &init {
        let eq = init.iter().position(|&c| c == '=').unwrap();
        array = Some(start(&init[eq + 1..], &element)?);
    } else if after.is_empty()
        || re(&format!(r"{word}\s*=(?!=)")).match_at(&clean[after[0][0].unwrap()..], 0).is_none()
    {
        return None;
    }
    let mut edits: Vec<PlanEdit> = vec![];
    let (mut stepped, mut resume) = (false, 0usize);
    let assign_re = re(r"\s*=(?!=)\s*([^;]*);");
    let step_re = re(&format!(r"{word}\b\s*([+-])"));
    let ends = [";", "{", "}", ")", ":"];
    for u in &after {
        let (at, end) = (u[0].unwrap(), u[1].unwrap());
        if at < resume {
            return None;
        }
        let before = rstrip(&clean[..at]);
        let rest = &clean[end..];
        let statement = ends_with_any(before, &ends) || ends_with_any(before, &["else", " do"]);
        let assign = assign_re.match_at(rest, 0);
        if let (Some(a), true) = (&assign, statement) {
            let (g1s, g1e) = (a[2].unwrap(), a[3].unwrap());
            if step_re.match_at(&rest[g1s..g1e], 0).is_some() {
                let inner = end + g1s;
                edits.push((at, end, Some(counter.clone())));
                edits.push((inner, inner + pointer.len(), Some(counter.clone())));
                resume = inner + pointer.len();
                stepped = true;
                continue;
            }
            let s = start(&body[end + g1s..end + g1e], &element)?;
            if array.as_ref().is_some_and(|x| *x != s) {
                return None;
            }
            array = Some(s);
            edits.push((at, end + a[1].unwrap(), Some(t(&[&counter, &cs(" = 0;")]))));
            continue;
        }
        if re(r"\s*[+\-]=").match_at(rest, 0).is_some() || re(r"\s*(?:\+\+|--)").match_at(rest, 0).is_some() {
            edits.push((at, end, None));
            stepped = true;
            continue;
        }
        if ends_with_any(before, &["++", "--"]) {
            edits.push((at, end, Some(counter.clone())));
            stepped = true;
            continue;
        }
        edits.push((at, end, None));
    }
    let array = array.filter(|a| !a.is_empty())?;
    if !stepped || !array_of(declared, &array, &element) {
        return None;
    }
    if re(&format!(r"(?<=[;{{}}])\s*{IDENT}[\s*]+{}\b", esc(&array))).search(clean, 0).is_some() {
        return None;
    }
    let mut out: Vec<(usize, usize, Text)> = vec![];
    let post_re = re(r"\s*(\+\+|--)");
    let deref_re = re(r"\*\s*(\(\s*)?$");
    let ends_else = |b: &[char]| ends_with_any(b, &ends) || ends_with_any(b, &["else"]);
    for (at, end, text_) in edits {
        if let Some(x) = text_ {
            out.push((at, end, x));
            continue;
        }
        let before = rstrip(&clean[..at]);
        let rest = &clean[end..];
        let post = post_re.match_at(rest, 0);
        let compound = re(r"\s*[+\-]=").match_at(rest, 0);
        let prefix = &clean[..at];
        let deref = deref_re.search(prefix, 0);
        let deref_open = deref.as_ref().is_some_and(|d| d[2].is_some());
        let ltrim = lstrip(rest);
        if compound.is_some() {
            if !ends_else(before) {
                return None;
            }
            out.push((at, end, counter.clone()));
        } else if let Some(p) = &post {
            let tail = &rest[p[1].unwrap()..];
            let ltail = lstrip(tail);
            let op = grp(rest, p, 1).unwrap();
            let idx = t(&[&array, &cs("["), &counter, op, &cs("]")]);
            if starts(ltail, ";") && ends_else(before) && deref.is_none() {
                out.push((at, end, counter.clone()));
            } else if starts(ltail, "->") {
                let arrow = end + p[1].unwrap() + index_of(tail, "->");
                out.push((at, arrow + 2, t(&[&idx, &cs(".")])));
            } else if deref.is_some() && (!deref_open || starts(ltail, ")")) {
                let mut stop = end + p[1].unwrap();
                if deref_open {
                    stop += index_of(tail, ")") + 1;
                }
                out.push((deref.unwrap()[0].unwrap(), stop, idx));
            } else {
                out.push((at, end + p[1].unwrap(), t(&[&cs("("), &array, &cs(" + "), &counter, op, &cs(")")])));
            }
        } else if starts(ltrim, "->") {
            out.push((at, end + index_of(rest, "->") + 2, t(&[&array, &cs("["), &counter, &cs("].")])));
        } else if starts(ltrim, "[") {
            let opening = end + index_of(rest, "[");
            let Some(mut closing) = close(clean, opening, '[', ']') else { return None };
            if clean[closing - 1] != ']' || re(&format!(r"\b{word}\b")).search(&clean[opening..closing], 0).is_some() {
                return None;
            }
            closing -= 1;
            if strip(&body[opening + 1..closing]) == &cs("0")[..] {
                out.push((at, closing + 1, t(&[&array, &cs("["), &counter, &cs("]")])));
            } else {
                out.push((at, opening + 1, t(&[&array, &cs("["), &counter, &cs(" + (")])));
                out.push((closing, closing + 1, cs(")]")));
            }
        } else if deref.is_some() && !deref_open {
            out.push((deref.unwrap()[0].unwrap(), end, t(&[&array, &cs("["), &counter, &cs("]")])));
        } else {
            out.push((at, end, t(&[&cs("("), &array, &cs(" + "), &counter, &cs(")")])));
        }
    }
    let zero = if init.is_some() { " = 0" } else { "" };
    out.push((found[2 * 2].unwrap(), found_end, t(&[&cs("int "), &counter, &cs(zero), &cs(";")])));
    Some(out)
}

fn apply(text: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    e.reverse();
    splice(text.to_vec(), &e)
}

fn rewrite(source: &[char], name: &[char], pointer: &[char], header: &[char]) -> Option<Text> {
    let sp = find(source, name)?;
    let body = &source[sp.0..sp.1];
    let clean = blank(body);
    let d = decl();
    let found = finditer(&d, &clean, 0, clean.len()).into_iter().find(|m| grp(&clean, m, 3).unwrap() == pointer)?;
    let mut declared = blank(header);
    declared.push('\n');
    declared.extend(blank(&source[..sp.0]));
    let edits = match d.match_at(body, found[0].unwrap()) {
        Some(m) => plan(body, &clean, &declared, body, &m),
        None => plan(body, &clean, &declared, &clean, &found),
    }?;
    Some(t(&[&source[..sp.0], &apply(body, &edits), &source[sp.1..]]))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(&source[sp.0..sp.1]);
    if re(r"\b(?:for|while|do|goto)\b").search(&clean, 0).is_none() {
        return vec![];
    }
    let pointers: Vec<Text> =
        finditer(&decl(), &clean, 0, clean.len()).iter().map(|m| grp(&clean, m, 3).unwrap().to_vec()).collect();
    let mut alone: Vec<(Text, Text)> = vec![];
    for p in &pointers {
        if let Some(child) = rewrite(source, name, p, header) {
            alone.push((p.clone(), child));
        }
        if alone.len() == MAX_CURSORS {
            break;
        }
    }
    let mut out = vec![];
    if alone.len() > 1 {
        let mut together = source.to_vec();
        for (p, _) in &alone {
            together = rewrite(&together, name, p, header).unwrap_or(together);
        }
        out.push((cs(FAMILY), together));
    }
    out.extend(alone.into_iter().map(|(_, c)| (cs(FAMILY), c)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_cursor_counter.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
