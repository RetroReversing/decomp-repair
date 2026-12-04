//! entry_scheduling_scope.py: the statements that open a function wrapped in a `do { } while (0)`.
//! Texts are `&[char]`, offsets code points. Outer `None` of `variants`: the parameter list could not be read by the
//! scan kernel (Python then falls back to its own loop): keep the Python.
use super::csource::{find_char, rfind_str, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::line_scan::lines;
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, join};
use super::{cs, escape};
use crate::scan::parameter_texts;

type Text = Vec<char>;

const FAMILY: &str = "entry_scheduling_scope";
const MIN_RUN: usize = 3;
const DECLARATION: &str = r"\s*((?:(?:unsigned|signed|const|register)\s+)*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?[\s*]*?)\b([A-Za-z_]\w*)\s*;";
const CALL: &str = r"\b(?!M2C_FIELD\b|sizeof\b)[A-Za-z_]\w*\s*\(";
const ASSIGNMENT: &str = r"^[^;{}=!<>]*[\w\]\)]\s*=(?!=)[^;{}]*;\s*$";
const COMPOUND: &str = r"^\s*(?:if|else|for|while|do|switch|case|default|return|goto|break|continue|asm|__asm__)\b|^\s*\w+\s*:(?!:)|[{}]";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn count(t: &[char], c: char) -> i64 {
    t.iter().filter(|&&x| x == c).count() as i64
}

/// `_run(body)`: (index of the first statement line, the run of plain assignment lines from it).
fn run_of(body: &[super::line_scan::Line]) -> (Option<usize>, Vec<usize>) {
    let (assign, call, compound) = (re(ASSIGNMENT), re(CALL), re(COMPOUND));
    let decl = re(&format!(r"(?:{DECLARATION})\Z"));
    let mut depth = 0i64;
    for (index, line) in body.iter().enumerate() {
        let text = line.stripped();
        let opened = depth;
        depth += count(text, '{') - count(text, '}');
        if opened != 0 || depth != 0 || text.is_empty() {
            continue;
        }
        let mut spaced = vec![' '];
        spaced.extend_from_slice(text);
        if assign.match_at(text, 0).is_some() && call.search(text, 0).is_none() && decl.match_at(&spaced, 0).is_none() {
            let mut run = vec![];
            for (k, later) in body.iter().enumerate().skip(index) {
                if assign.match_at(later.stripped(), 0).is_none() || call.search(later.stripped(), 0).is_some() {
                    break;
                }
                run.push(k);
            }
            return (Some(index), run);
        }
        if compound.search(text, 0).is_some() {
            return (None, vec![]);
        }
    }
    (None, vec![])
}

/// `_first_load(run, clean, part)`: (index of the statement, pointer, its scalar type).
fn first_load(run: &[&[char]], clean: &[char], opening: usize, end: usize) -> Option<(usize, Text, Text)> {
    let plain = re(&format!(r"({IDENT})\s*=\s*({IDENT})\s*;\Z"));
    let staged = re(&format!(
        r"\(\s*\*\s*({IDENT})\s*\*\s*({IDENT})\s*\)|\(\s*({IDENT})\s*\*\s*\*\s*({IDENT})\s*\)"
    ));
    let mut copies: Vec<(Text, Text)> = vec![];
    for (index, text) in run.iter().enumerate() {
        if let Some(p) = plain.match_at(text, 0) {
            let (d, s) = (grp(text, &p, 1).unwrap().to_vec(), grp(text, &p, 2).unwrap().to_vec());
            copies.retain(|(k, _)| *k != d);
            copies.push((d, s));
            continue;
        }
        for hit in staged.find_all(text) {
            let (copy, ptr) = match grp(text, &hit, 2) {
                Some(c) => (c, grp(text, &hit, 1).unwrap()),
                None => (grp(text, &hit, 3).unwrap(), grp(text, &hit, 4).unwrap()),
            };
            if copies.iter().any(|(k, _)| k == copy) {
                let kind = re(&format!(r"\b(f32|float|f64|double)\s+{}\s*;", esc(copy))).search(slice(clean, opening, end), 0);
                if let Some(k) = kind {
                    let region = slice(clean, opening, end);
                    return Some((index, ptr.to_vec(), region[k[2].unwrap()..k[3].unwrap()].to_vec()));
                }
            }
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__|volatile)\b|^\s*#").search(part.body(), 0).is_some() || super::pattern_repairs::contains(part.body(), "while (0)") {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let body = lines(&part, source);
    let (first, run) = run_of(&body);
    if first.is_none() || run.len() < MIN_RUN {
        return Some(vec![]);
    }
    let (start, end) = (body[run[0]].start, body[*run.last().unwrap()].end);
    let indent: Text = body[run[0]].indent().to_vec();
    let texts: Vec<Text> = run.iter().map(|&k| join(&[&body[k].source, &cs("\n")])).collect();
    let wrap = |inner: &[Text]| -> Text {
        let mut t = join(&[&indent, &cs("do {\n")]);
        for x in inner {
            t.extend_from_slice(x);
        }
        t.extend(join(&[&indent, &cs("} while (0);\n")]));
        t
    };
    let mut found: Vec<(String, Text)> = vec![];
    found.push((FAMILY.into(), edit(source, &[(start, end, wrap(&texts))])));
    let run_src: Vec<&[char]> = run.iter().map(|&k| &body[k].text[..]).collect();
    let run_stripped: Vec<&[char]> = run_src.iter().map(|t| strip(t)).collect();
    let staged = first_load(&run_stripped, clean, part.opening, part.end);
    let mut texts_staged: Option<Vec<Text>> = None;
    let (mut at2, mut decl2): (usize, Text) = (0, vec![]);
    let decl_re = re(DECLARATION);
    if let Some((number, pointer, kind)) = staged {
        let local = join(&[&cs("staged_"), &pointer]);
        let decl = finditer(&decl_re, clean, part.opening + 1, part.end).into_iter().next();
        let at = match &decl {
            Some(d) => rfind_nl(source, d[2].unwrap()).wrapping_add(1),
            None => find_char(source, '\n', part.opening).wrapping_add(1) as usize,
        };
        let mut changed: Text = body[run[number]].source.clone();
        let p = esc(&pointer);
        for pattern in [format!(r"\(\s*\*\s*{p}\s*\*"), format!(r"\*\s*{p}\s*\)")] {
            let r = re(&pattern);
            if let Some(m) = r.search(&changed, 0) {
                let (s, e) = (m[0].unwrap(), m[1].unwrap());
                let piece: String = changed[s..e].iter().collect();
                let mut star_p = String::from("*");
                star_p.extend(pointer.iter());
                let mut star_sp = String::from("* ");
                star_sp.extend(pointer.iter());
                let lc: String = local.iter().collect();
                let new: String = piece.replace(&star_p, &lc).replace(&star_sp, &lc);
                let mut next = changed[..s].to_vec();
                next.extend(cs(&new));
                next.extend_from_slice(&changed[e..]);
                changed = next;
            }
        }
        let mut ts: Vec<Text> = vec![join(&[&indent, &cs("    "), &local, &cs(" = *"), &pointer, &cs(";\n")])];
        for (i, &k) in run.iter().enumerate() {
            ts.push(if i != number { join(&[&body[k].source, &cs("\n")]) } else { join(&[&changed, &cs("\n")]) });
        }
        at2 = at;
        decl2 = join(&[&cs("    "), &kind, &cs(" "), &local, &cs(";\n")]);
        let wrapped = wrap(&ts);
        found.push((FAMILY.into(), edit(source, &[(start, end, wrapped), (at2, at2, decl2.clone())])));
        texts_staged = Some(ts);
    }
    // a narrow stack parameter (the fifth or later) the function reads after the run
    let narrow_re = re(&format!(r"\b(u8|s8|u16|s16|char|short|unsigned char|unsigned short)\s+({IDENT})\s*$"));
    let opening = find_char(clean, '(', rfind_str(clean, name, part.opening).max(0) as usize);
    let params = parameter_texts(clean, opening, part.opening as isize)?;
    let mut narrow: Vec<(Text, Text)> = vec![];
    for (number, text) in params.iter().enumerate() {
        if let Some(h) = narrow_re.search(text, 0) {
            let nm = text[h[4].unwrap()..h[5].unwrap()].to_vec();
            let ty = text[h[2].unwrap()..h[3].unwrap()].to_vec();
            let after = slice(clean, end, part.end);
            if number >= 4 && re(&format!(r"(?<![\w.>]){}\b", esc(&nm))).search(after, 0).is_some() {
                narrow.push((ty, nm));
            }
        }
    }
    if !narrow.is_empty() {
        let mut names: Vec<(Text, Text)> = vec![];
        for (_, nm) in &narrow {
            let copy = join(&[&cs("copy_"), nm]);
            if let Some(e) = names.iter_mut().find(|(k, _)| k == nm) {
                e.1 = copy;
            } else {
                names.push((nm.clone(), copy));
            }
        }
        let name_of = |n: &[char]| names.iter().find(|(k, _)| k == n).unwrap().1.clone();
        let copies: Vec<Text> = narrow.iter().map(|(_, nm)| join(&[&indent, &cs("    "), &name_of(nm), &cs(" = "), nm, &cs(";\n")])).collect();
        let alt: Vec<String> = names.iter().map(|(k, _)| esc(k)).collect();
        let pat = re(&format!(r"(?<![\w.>])({})\b", alt.join("|")));
        let region = slice(clean, end, part.end);
        let later: Vec<Edit> = pat
            .find_all(region)
            .iter()
            .map(|h| (end + h[0].unwrap(), end + h[1].unwrap(), name_of(&region[h[2].unwrap()..h[3].unwrap()])))
            .collect();
        let decl = finditer(&decl_re, clean, part.opening + 1, part.end).into_iter().find(|m| {
            let s = m[0].unwrap();
            let a = &clean[part.opening + 1..s.max(part.opening + 1)];
            count(a, '{') == count(a, '}')
        });
        let at = match &decl {
            Some(d) => rfind_nl(source, d[2].unwrap()).wrapping_add(1),
            None => find_char(source, '\n', part.opening).wrapping_add(1) as usize,
        };
        let mut declared: Text = vec![];
        for (ty, nm) in &narrow {
            declared.extend(join(&[&cs("    "), ty, &cs(" "), &name_of(nm), &cs(";\n")]));
        }
        let bases: [(Option<&Vec<Text>>, [usize; 2], bool); 2] = [(Some(&texts), [0, 1], false), (texts_staged.as_ref(), [1, 2], true)];
        for (base, places, is_staged) in bases {
            let Some(base) = base else { continue };
            for place in places {
                let mut wrapped: Vec<Text> = base[..place.min(base.len())].to_vec();
                wrapped.extend(copies.iter().cloned());
                wrapped.extend(base[place.min(base.len())..].iter().cloned());
                let mut edits: Vec<Edit> = vec![(start, end, wrap(&wrapped))];
                edits.extend(later.iter().cloned());
                edits.push((at, at, declared.clone()));
                if is_staged {
                    edits.push((at2, at2, decl2.clone()));
                }
                found.push((FAMILY.into(), edit(source, &edits)));
            }
        }
    }
    let _ = fullmatch;
    Some(found)
}

fn rfind_nl(t: &[char], end: usize) -> usize {
    // `str.rfind('\n', 0, end) + 1` is the start of the line; the caller adds 1 to the result of rfind (-1 gives 0)
    match t[..end.min(t.len())].iter().rposition(|&c| c == '\n') {
        Some(p) => p,
        None => usize::MAX,
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_scheduling_scope.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
