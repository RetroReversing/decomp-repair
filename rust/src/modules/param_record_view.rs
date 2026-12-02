//! param_record_view.py: a `void *` parameter (or local) m2c reads through byte offsets, written as the record the game
//! declared. `variants` answers `Err(Ni)` (ni) where Python's `int(text, 0)` raises (a decimal with a leading zero) or the
//! number does not fit 128 bits.
use super::csource::find;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave3_m_util::int0;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "param_record_view";
const LOCAL: &str = "local_record_view";
const LIMIT: usize = 48;
const SIZES: [(&str, u128); 8] = [("u8", 1), ("s8", 1), ("u16", 2), ("s16", 2), ("u32", 4), ("s32", 4), ("f32", 4), ("f64", 8)];

pub struct Ni;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn size_of(kind: &str) -> u128 {
    SIZES.iter().find(|(k, _)| *k == kind).unwrap().1
}
fn number(t: &[char]) -> Result<u128, Ni> {
    match int0(t) {
        Ok(Some(n)) => Ok(n),
        _ => Err(Ni),
    }
}

#[derive(Clone, PartialEq)]
enum Kind {
    Plain(String),
    Union(String, String, String),
}

impl Kind {
    fn size(&self) -> u128 {
        match self {
            Kind::Plain(k) => size_of(k),
            Kind::Union(..) => 4,
        }
    }
}

fn read_re() -> crate::pyre::Regex {
    let kinds: Vec<&str> = SIZES.iter().map(|(k, _)| *k).collect();
    re(&format!(
        r"\*\s*\(\(\s*(volatile\s+)?({})\s*\*\s*\)\s*\(\(\(\s*char\s*\*\s*\)\s*([A-Za-z_]\w*)\s*\)\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\)",
        kinds.join("|")
    ))
}

fn find_from(t: &[char], ch: char, start: usize) -> Option<usize> {
    (start..t.len()).find(|&i| t[i] == ch)
}

fn parameters(source: &[char], name: &[char], part: &View) -> Vec<(Text, usize, usize)> {
    let head = &source[..part.opening.min(source.len())];
    let mut with_paren = name.to_vec();
    with_paren.push('(');
    let find_last = |needle: &[char]| (0..=head.len().saturating_sub(needle.len())).rev().find(|&i| head.len() >= needle.len() && head[i..].starts_with(needle));
    let found = find_last(&with_paren);
    let start = match found {
        Some(i) => i as isize,
        None => find_last(name).map_or(-1, |i| i as isize),
    };
    let from = if start < 0 { head.len().saturating_sub(1) } else { start as usize };
    let Some(open_paren) = find_from(head, '(', from) else { return vec![] };
    let rclose = head.iter().rposition(|&c| c == ')').map_or(head.len() as isize - 1, |i| i as isize);
    let params = slice(head, open_paren + 1, if rclose < 0 { 0 } else { rclose as usize });
    let mut out = vec![];
    let mut offset = open_paren + 1;
    for piece in params.split(|&c| c == ',') {
        let mut p = cs(r"(?:");
        p.extend(cs(r"(\s*)void\s*\*\s*([A-Za-z_]\w*)(\s*)"));
        p.extend(cs(r")\Z"));
        if let Some(m) = crate::pyre::Regex::new(&p, 0).unwrap().match_at(piece, 0) {
            let g1 = span(&m, 1);
            let g3 = span(&m, 3);
            out.push((group(piece, &m, 2).to_vec(), offset + (g1.1 - g1.0), offset + piece.len() - (g3.1 - g3.0)));
        }
        offset += piece.len() + 1;
    }
    out
}

struct Site {
    start: usize,
    end: usize,
    offset: u128,
    kind: String,
    volatile: bool,
}

fn members(part: &View, param: &[char], local: bool) -> Result<Option<(BTreeMap<u128, Kind>, Vec<Site>)>, Ni> {
    let body = part.body();
    let base = part.opening + 1;
    let mut sites: Vec<Site> = vec![];
    let mut mem: BTreeMap<u128, Kind> = BTreeMap::new();
    let mut words: Vec<(u128, BTreeSet<String>)> = vec![];
    let mut covered: Vec<(usize, usize)> = vec![];
    for hit in read_re().find_all(body) {
        if group(body, &hit, 3) != param {
            continue;
        }
        let offset = number(group(body, &hit, 4))?;
        let kind = st(group(body, &hit, 2));
        match mem.get(&offset) {
            None => {
                mem.insert(offset, Kind::Plain(kind.clone()));
            }
            Some(Kind::Plain(k)) if *k == kind => {}
            Some(_) => {
                if !local {
                    return Ok(None);
                }
                match words.iter_mut().find(|(o, _)| *o == offset) {
                    Some((_, s)) => {
                        s.insert(kind.clone());
                    }
                    None => words.push((offset, [kind.clone()].into())),
                }
            }
        }
        sites.push(Site { start: base + hit[0].unwrap(), end: base + hit[1].unwrap(), offset, kind, volatile: hit[2].is_some() });
        covered.push((hit[0].unwrap(), hit[1].unwrap()));
    }
    if sites.is_empty() || mem.len() > LIMIT {
        return Ok(None);
    }
    let mention = re(&format!(r"(?<![\w.>]){}\b", esc(param)));
    let assign = re(r"=[^=]");
    let plus_k = re(r"\+\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*[,)]");
    for m in mention.find_all(body) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if covered.iter().any(|&(a, b)| a <= ms && ms < b) {
            continue;
        }
        let before = super::pattern_repairs::rstrip(&body[..ms]);
        let after = super::pattern_repairs::lstrip(&body[me..]);
        let b_open = matches!(before.last(), Some('(') | Some(','));
        if b_open && matches!(after.first(), Some(',') | Some(')')) {
            continue;
        }
        if local && (before.is_empty() || matches!(before.last(), Some(';') | Some('{') | Some('}'))) && assign.match_at(after, 0).is_some() {
            continue;
        }
        if local && before.last() == Some(&'*') && after.first() == Some(&';') {
            continue;
        }
        if local && b_open && plus_k.match_at(after, 0).is_some() {
            continue;
        }
        return Ok(None);
    }
    if !words.is_empty() {
        for (offset, kinds) in &mut words {
            let Kind::Plain(k0) = mem[offset].clone() else { return Ok(None) };
            kinds.insert(k0);
            let word: Vec<&String> = kinds.iter().filter(|k| size_of(k) == 4).collect();
            let half: Vec<&String> = kinds.iter().filter(|k| size_of(k) == 2).collect();
            if kinds.len() != 2 || word.len() != 1 || half.len() != 1 || *offset % 4 != 0 {
                return Ok(None);
            }
            let high = match mem.get(&(*offset + 2)) {
                Some(Kind::Plain(h)) => h.clone(),
                Some(_) => return Ok(None),
                None => half[0].clone(),
            };
            if size_of(&high) != 2 {
                return Ok(None);
            }
            mem.insert(*offset, Kind::Union(word[0].clone(), half[0].clone(), high));
            mem.remove(&(*offset + 2));
        }
    }
    let spans: Vec<(u128, u128)> = mem.iter().map(|(o, k)| (*o, *o + k.size())).collect();
    if mem.iter().any(|(o, k)| *o % k.size() != 0) {
        return Ok(None);
    }
    if spans.windows(2).any(|w| w[0].1 > w[1].0) {
        return Ok(None);
    }
    Ok(Some((mem, sites)))
}

fn member(param: &str, offset: u128, wide: bool, mem: &BTreeMap<u128, Kind>) -> String {
    if matches!(mem.get(&offset), Some(Kind::Union(..))) {
        return if wide { format!("{param}->u{offset:X}.w") } else { format!("{param}->u{offset:X}.h.m{offset:X}") };
    }
    if offset >= 2 && matches!(mem.get(&(offset - 2)), Some(Kind::Union(..))) {
        return format!("{param}->u{:X}.h.m{offset:X}", offset - 2);
    }
    format!("{param}->m{offset:X}")
}

fn record(name: &str, param: &str, mem: &BTreeMap<u128, Kind>) -> (String, String) {
    let tag = format!("Rec_{name}_{param}");
    let (mut lines, mut cursor) = (vec![], 0u128);
    for (offset, kind) in mem {
        if *offset > cursor {
            lines.push(format!("u8 pad{cursor:X}[{}];", offset - cursor));
        }
        match kind {
            Kind::Union(word, low, high) => lines.push(format!(
                "union {{ {word} w; struct {{ {low} m{offset:X}; {high} m{:X}; }} h; }} u{offset:X};",
                offset + 2
            )),
            Kind::Plain(k) => lines.push(format!("{k} m{offset:X};")),
        }
        cursor = offset + kind.size();
    }
    let typedef = format!("typedef struct {tag} {{\n  {}\n}} {tag};\n\n", lines.join("\n  "));
    (tag, typedef)
}

fn volatile_form(kind: &str, member: &str, volatile: bool) -> String {
    if volatile { format!("(*(volatile {kind} *) &{member})") } else { member.to_string() }
}

fn insert_at(text: &[char], at: usize, typedef: &str) -> Text {
    let mut out = slice(text, 0, at).to_vec();
    out.extend(cs(typedef));
    out.extend_from_slice(super::pattern_repairs::slice_from(text, at));
    out
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let part = view(source, name);
    let sp = find(source, name);
    let (Some(part), Some(sp)) = (part, sp) else { return Ok(vec![]) };
    let mut out: Vec<(String, Text)> = vec![];
    for (param, type_start, type_end) in parameters(source, name, &part).into_iter().take(4) {
        let Some((mem, sites)) = members(&part, &param, false)? else { continue };
        let (pn, nn) = (st(&param), st(name));
        let (tag, typedef) = record(&nn, &pn, &mem);
        if re(&format!(r"\b{tag}\b")).search(source, 0).is_some() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(type_start, type_end, cs(&format!("{tag} *{pn}")))];
        for s in &sites {
            let m = format!("{pn}->m{:X}", s.offset);
            edits.push((s.start, s.end, cs(&volatile_form(&s.kind, &m, s.volatile))));
        }
        let text = edit(source, &edits);
        out.push((FAMILY.to_string(), insert_at(&text, sp.0, &typedef)));
    }
    out.extend(locals(source, name, &part, sp)?);
    Ok(out)
}

fn locals(source: &[char], name: &[char], part: &View, sp: (usize, usize)) -> Result<Vec<(String, Text)>, Ni> {
    let mut out = vec![];
    let body = part.body();
    let base = part.opening + 1;
    let decl_re = re(r"(?<=[;{}\n])(\s*)void\s*\*\s*([A-Za-z_]\w*)\s*;");
    for decl in decl_re.find_all(body).into_iter().take(4) {
        let local = group(body, &decl, 2).to_vec();
        let Some((mem, sites)) = members(part, &local, true)? else { continue };
        let (ln, nn) = (st(&local), st(name));
        let (tag, typedef) = record(&nn, &ln, &mem);
        if re(&format!(r"\b{tag}\b")).search(source, 0).is_some() {
            continue;
        }
        let lead = span(&decl, 1);
        let mut edits: Vec<Edit> = vec![(base + lead.0 + (lead.1 - lead.0), base + decl[1].unwrap(), cs(&format!("{tag} *{ln};")))];
        for s in &sites {
            let m = member(&ln, s.offset, size_of(&s.kind) == 4, &mem);
            edits.push((s.start, s.end, cs(&volatile_form(&s.kind, &m, s.volatile))));
        }
        let assign = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;]*);", esc(&local)));
        for hit in assign.find_all(body) {
            let before = super::pattern_repairs::rstrip(&body[..hit[0].unwrap()]);
            if !matches!(before.last(), Some(';') | Some('{') | Some('}')) {
                continue;
            }
            let rhs = span(&hit, 1);
            edits.push((base + rhs.0, base + rhs.1, cs(&format!("({tag} *) ({})", st(slice(source, base + rhs.0, base + rhs.1))))));
        }
        let plus = re(&format!(r"(?<=[(,])(\s*){}\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)(?=\s*[,)])", esc(&local)));
        for hit in finditer(&plus, body, 0, body.len()) {
            let ktext = group(body, &hit, 2);
            let k = number(ktext)?;
            let inside = mem.iter().any(|(o, v)| k == *o || (matches!(v, Kind::Union(..)) && k == *o + 2));
            let mut text = if inside {
                format!("&{}", member(&ln, k, false, &mem))
            } else {
                format!("(char *) {ln} + {}", st(ktext))
            };
            if inside {
                if let Some(Kind::Plain(_)) = mem.get(&k) {
                    text = format!("&{ln}->m{k:X}");
                }
            }
            let lead = span(&hit, 1);
            edits.push((base + hit[0].unwrap() + (lead.1 - lead.0), base + hit[1].unwrap(), cs(&text)));
        }
        let text = edit(source, &edits);
        out.push((LOCAL.to_string(), insert_at(&text, sp.0, &typedef)));
    }
    let _ = re_m;
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_record_view.variants" => match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            Err(Ni) => Some("ni".to_string()),
        },
        _ => None,
    }
}
