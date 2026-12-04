//! stored_compare_readback.py: a field the function has just stored from a local, read back by a later condition instead of
//! the local. Complete; `Err` (answered `ni`) only where the Python raises (an oversized number, brace pairs the kernel refuses).
use super::frame_fence_strip::strip_goto;
use super::hand_found_support::{blocks, calls_in, field_size, local_type, number, simple, store_target, writes};
use super::integer_repair_support::{edit, view, IDENT};
use super::arm_block_support::{statements, NUMBER};
use super::pattern_repairs::{close, re, re_m};
use super::wave3_m_util::{grp, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "stored_compare_readback";
const FAMILY_DEAD_COPY: &str = "stored_compare_readback_dead_copy";
const MAX_CHILDREN: usize = 8;
const WINDOW: usize = 12;
const TYPE: &str = r"[A-Za-z_][\w ]*?(?:\s*\*+)?";

#[derive(Clone, PartialEq)]
pub enum Off {
    N(i128),
    S(Text),
}
pub type Field = (Text, Option<Text>, Off);

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn spelled(kind: &[char]) -> Text {
    let spaced: Text = kind.iter().flat_map(|&c| if c == '*' { vec![' ', '*', ' '] } else { vec![c] }).collect();
    let words: Vec<&[char]> = spaced.split(|c| crate::scan::py_isspace(*c)).filter(|p| !p.is_empty()).collect();
    words.join(&' ')
}

fn full(p: &str) -> Regex {
    rx(&[&cs("(?:"), &cs(p), &cs(r")\Z")], 0)
}

fn truthy(t: &Option<Text>) -> bool {
    t.as_ref().is_some_and(|x| !x.is_empty())
}

pub fn field(clean: &[char], opening: usize, text: &[char]) -> R<Option<Field>> {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    let cast = full(&format!(
        r"\*\s*\(\s*(?P<kind>{TYPE})\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char|signed char|unsigned char)\s*\*\s*\)\s*(?:\(\s*(?P<wrapped>{IDENT})\s*\)|(?P<base>{IDENT}))\s*\+\s*(?P<offset>{NUMBER})\s*\)"
    ));
    if let Some(m) = cast.match_at(&text, 0) {
        let g = |n: &str| grp(&text, &m, cast.names[n]);
        let base = g("base").or_else(|| g("wrapped")).unwrap().to_vec();
        return Ok(Some((base, Some(spelled(g("kind").unwrap())), Off::N(number(g("offset").unwrap())?))));
    }
    let mac = full(&format!(r"M2C_FIELD\s*\(\s*(?P<base>{IDENT})\s*,\s*(?P<kind>{TYPE})\s*\*\s*,\s*(?P<offset>{NUMBER})\s*\)"));
    if let Some(m) = mac.match_at(&text, 0) {
        let g = |n: &str| grp(&text, &m, mac.names[n]).unwrap();
        return Ok(Some((g("base").to_vec(), Some(spelled(g("kind"))), Off::N(number(g("offset"))?))));
    }
    let arrow = full(&format!(r"(?P<base>{IDENT})\s*->\s*(?P<member>{IDENT})"));
    let Some(m) = arrow.match_at(&text, 0) else { return Ok(None) };
    let (base, member) = (grp(&text, &m, arrow.names["base"]).unwrap().to_vec(), grp(&text, &m, arrow.names["member"]).unwrap().to_vec());
    let head = &clean[..opening];
    let r = rx(&[&cs(&format!(r"(?<=[;{{])\s*({TYPE})(?:(?<=\*)|\s)\s*")), &escape(&member), &cs(r"\s*;")], 0);
    let declared: Vec<Text> = r.find_all(head).iter().map(|c| grp(head, c, 1).unwrap().to_vec()).collect();
    Ok(Some((base, if declared.len() == 1 { Some(spelled(&declared[0])) } else { None }, Off::S(member))))
}

pub fn apart(stored: &Field, other: &Option<Field>) -> bool {
    let Some(other) = other else { return false };
    if stored.0 != other.0 {
        return false;
    }
    match (&stored.2, &other.2) {
        (Off::S(a), Off::S(b)) => a != b,
        (Off::N(a), Off::N(b)) => {
            let size = |k: &Option<Text>| {
                let mut t = k.clone().unwrap();
                t.extend(cs(" *"));
                field_size(&t)
            };
            let (Some(sa), Some(sb)) = (size(&stored.1), size(&other.1)) else { return false };
            a + sa <= *b || b + sb <= *a
        }
        _ => false,
    }
}

fn collapse_dead_copy(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let dead = re(&format!(
        r"\bif\s*\(\s*0\s*\)\s*\{{\s*({IDENT})\s*=(?!=)\s*({IDENT})\s*;\s*(?:do\s*)?(?:\{{\s*)?goto\s+({IDENT})\s*;(?:\s*\}}(?:\s*while\s*\(\s*0\s*\)\s*;)?)?\s*\}}"
    ));
    let clean = &part.clean;
    let Some(hit) = dead.search(&clean[..part.end], part.opening) else { return Ok(None) };
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    let (copy, value, label) = (grp(clean, &hit, 1).unwrap().to_vec(), grp(clean, &hit, 2).unwrap().to_vec(), grp(clean, &hit, 3).unwrap().to_vec());
    let body = &clean[part.opening..part.end];
    let sets = |n: &[char]| re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", esc(n)));
    let (tc, tv) = (local_type(&part, &copy), local_type(&part, &value));
    if !truthy(&tc) || tc != tv || sets(&copy).find_all(body).len() != 1 || sets(&value).find_all(body).len() != 1 {
        return Ok(None);
    }
    let (c, v) = (esc(&copy), esc(&value));
    if re(&format!(r"(?:&|\+\+|--)\s*(?:{c}|{v})\b|\b(?:{c}|{v})\s*(?:\+\+|--)")).search(body, 0).is_some() {
        return Ok(None);
    }
    let reads: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){c}\b(?!\s*=(?!=))"))
        .find_all(&clean[..part.end])
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, _)| s >= he)
        .collect();
    let assigned = sets(&value).search(body, 0).unwrap();
    if reads.is_empty() || part.opening + assigned[0].unwrap() > reads[0].0 {
        return Ok(None);
    }
    let mut repl = cs("if (0) { goto ");
    repl.extend_from_slice(&label);
    repl.extend(cs("; }"));
    let mut edits = vec![(hs, he, repl)];
    edits.extend(reads.iter().map(|&(s, e)| (s, e, value.clone())));
    Ok(strip_goto(&edit(source, &edits), name))
}

fn is_ident(t: &[char]) -> bool {
    full(IDENT).match_at(t, 0).is_some()
}

fn readbacks(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:union|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let mut out = vec![];
    let allow = vec![cs("M2C_FIELD"), cs("sizeof")];
    let step = re(r"\+\+|--");
    for (lo, hi) in blocks(&part).ok_or(())? {
        let spans = statements(clean, lo as isize, hi as isize).ok_or(())?;
        for (k, &(start, end)) in spans.iter().enumerate() {
            let seg = &clean[start..end];
            if !simple(seg) {
                continue;
            }
            let Some((lvalue, local)) = store_target(seg) else { continue };
            if !is_ident(&local) {
                continue;
            }
            let Some(stored) = field(clean, part.opening, &lvalue)? else { continue };
            let kind = local_type(&part, &local);
            if !truthy(&stored.1) || !truthy(&kind) || spelled(kind.as_ref().unwrap()) != *stored.1.as_ref().unwrap() || stored.0 == local {
                continue;
            }
            for &(a, b) in spans.iter().skip(k + 1).take(WINDOW) {
                let text = &clean[a..b];
                if let Some(head) = re(r"\s*if\s*\(").match_at(text, 0) {
                    let opening = a + head[1].unwrap() - 1;
                    let stop = close(clean, opening, '(', ')').filter(|&s| s != 0);
                    let condition: &[char] = stop.map_or(&[][..], |s| &clean[opening..s]);
                    if stop.is_none() || !calls_in(condition, &allow).is_empty() || writes(condition, &local) || step.search(condition, 0).is_some() {
                        break;
                    }
                    let reads: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>&]){}\b(?!\s*(?:\[|\.|->|\())", esc(&local)))
                        .find_all(condition)
                        .iter()
                        .map(|m| (opening + m[0].unwrap(), opening + m[1].unwrap()))
                        .collect();
                    let spelled_src = &source[start..end];
                    let first = strip(spelled_src).first().copied().unwrap();
                    let from = spelled_src.iter().position(|&c| c == first).unwrap();
                    let rest = &spelled_src[from..];
                    let eq = rest.iter().position(|&c| c == '=').unwrap_or(rest.len());
                    let written = strip(&rest[..eq]).to_vec();
                    if !reads.is_empty() && written == strip(&lvalue) {
                        let read: Text = if written.first() == Some(&'*') {
                            let mut r = vec!['('];
                            r.extend_from_slice(&written);
                            r.push(')');
                            r
                        } else {
                            written
                        };
                        let edits: Vec<_> = reads.iter().map(|&(x, y)| (x, y, read.clone())).collect();
                        out.push(edit(source, &edits));
                    }
                    break;
                }
                let assigned = if simple(text) && calls_in(text, &allow).is_empty() && step.search(text, 0).is_none() { store_target(text) } else { None };
                let Some(assigned) = assigned else { break };
                let target = strip(&assigned.0).to_vec();
                if is_ident(&target) {
                    if target == local || target == stored.0 || !truthy(&local_type(&part, &target)) {
                        break;
                    }
                } else if !apart(&stored, &field(clean, part.opening, &target)?) {
                    break;
                }
            }
        }
    }
    Ok(out)
}

/// `variants(source, name)`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = readbacks(source, name)?.into_iter().map(|c| (FAMILY.to_string(), c)).collect();
    if let Some(collapsed) = collapse_dead_copy(source, name)?.filter(|c| !c.is_empty()) {
        out.extend(readbacks(&collapsed, name)?.into_iter().map(|c| (FAMILY_DEAD_COPY.to_string(), c)));
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for x in out {
        if !seen.contains(&x) {
            seen.push(x);
        }
    }
    seen.truncate(MAX_CHILDREN);
    Ok(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_compare_readback.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))),
        _ => None,
    }
}
