//! entry_argument_restore.py: a call argument the target never loads, written back as the caller's own parameter.
//! Complete; `None` ("keep the Python") only where the Python raises (an `asm` with no instruction).
use super::argument_passthrough_to_callees::{incoming_sites, written};
use super::cs;
use super::csource::{blank, strip};
use super::escape;
use super::integer_repair_support::{calls, edit, view, View};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{find_text, finditer, group, re, re_m, slice, Edit};
use std::collections::BTreeMap;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "entry_argument_restore";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const INTEGER: &str = r"(?:(?:unsigned|signed)\s+)?(?:[su](?:8|16|32)|char|short|int|long|M2C_UNK(?:8|16|32)?)";
const KEYWORDS: [&str; 6] = ["if", "while", "for", "switch", "return", "sizeof"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `_parameters(part)`: `[(type, name)]` when every parameter is an integer or a pointer.
fn parameters(part: &View) -> Option<Vec<(Text, Text)>> {
    let head = &part.clean[..part.opening];
    let n = head.iter().rposition(|&c| !crate::scan::py_isspace(c)).map_or(0, |p| p + 1);
    let head = &head[..n];
    if head.last() != Some(&')') {
        return None;
    }
    let (mut depth, mut at) = (0i64, head.len());
    while at > 0 {
        at -= 1;
        depth += (head[at] == ')') as i64 - (head[at] == '(') as i64;
        if depth == 0 {
            break;
        }
    }
    let mut out = vec![];
    let pr = re(&format!(r"(?:\s*([\w\s]+?[\s*]+)({IDENT})\s*)\Z"));
    let ir = re(&format!(r"(?:{INTEGER})\Z"));
    for piece in split_top_level(slice(head, at + 1, head.len() - 1)) {
        let found = pr.match_at(&piece, 0)?;
        let kind = strip(group(&piece, &found, 1)).to_vec();
        if !kind.contains(&'*') && ir.match_at(&kind, 0).is_none() {
            return None;
        }
        out.push((kind, group(&piece, &found, 2).to_vec()));
    }
    Some(out)
}

/// `_aliases(body, parameter)`.
fn aliases(body: &[char], parameter: &[char]) -> Vec<Text> {
    let mut names = vec![parameter.to_vec()];
    for f in re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{}\s*;", esc(parameter))).find_all(body) {
        let local = group(body, &f, 1);
        if re(&format!(r"(?<![\w.>]){}\s*=(?!=)", st(local))).find_all(body).len() == 1 && !names.iter().any(|n| n == local) {
            names.push(local.to_vec());
        }
    }
    names
}

/// `_retyped(source, callee, position, kind)`.
fn retyped(source: &[char], callee: &[char], position: usize, kind: &[char]) -> Text {
    let clean = blank(source);
    let pat = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?[\w ]+?[ \t*]+{}[ \t]*\(([^()]*)\)[ \t]*;", esc(callee)));
    for found in finditer(&pat, &clean, 0, clean.len()) {
        let (s1, e1) = (found[2].unwrap(), found[3].unwrap());
        let mut pieces: Vec<Text> = slice(source, s1, e1).split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
        if position >= pieces.len() || (pieces.len() == 1 && pieces[0].is_empty()) {
            continue;
        }
        let pointer = kind.contains(&'*');
        if pieces[position].contains(&'*') == pointer && pointer {
            continue;
        }
        let wanted: Text = if pointer { cs("void *") } else { kind.to_vec() };
        if pieces[position] == wanted || pieces[position] == cs("...") {
            continue;
        }
        pieces[position] = wanted;
        let mut out = source[..s1].to_vec();
        out.extend(pieces.join(&cs(", ")[..]));
        out.extend_from_slice(&source[e1..]);
        return out;
    }
    source.to_vec()
}

fn is_upper(t: &str) -> bool {
    t.chars().any(|c| c.is_uppercase()) && !t.chars().any(|c| c.is_lowercase())
}

/// `_target_sites(body, asm)`.
fn target_sites(body: &[char], asm: &[char]) -> R<Vec<(String, Vec<u8>)>> {
    let mut sites = incoming_sites(asm)?;
    let mut called: Vec<String> = vec![];
    for f in re(&format!(r"(?<![\w.>])({IDENT})\s*\(")).find_all(body) {
        let c = st(group(body, &f, 1));
        if !KEYWORDS.contains(&c.as_str()) && !is_upper(&c) && !called.contains(&c) {
            called.push(c);
        }
    }
    let unseen: Vec<&String> = called.iter().filter(|c| !sites.iter().any(|(s, _)| s == *c)).collect();
    let fun = re(r"(?:func_[0-9A-Fa-f]{8})\Z");
    let addressed: Vec<String> = sites.iter().map(|(s, _)| s.clone()).filter(|s| !called.contains(s) && fun.match_at(&cs(s), 0).is_some()).collect();
    if unseen.len() == 1 && addressed.len() == 1 {
        let pos = sites.iter().position(|(s, _)| *s == addressed[0]).unwrap();
        let (_, v) = sites.remove(pos);
        sites.push((unseen[0].clone(), v));
    }
    Ok(sites)
}

/// `variants(source, name, asm=None, arch=None, header='')`; `Err` where the Python raises.
pub fn variants(source: &[char], name: &[char], asm: Option<&[char]>, arch: Option<&[char]>) -> R<Vec<(String, Text)>> {
    if let Some(a) = arch {
        if a != &cs("mips")[..] {
            return Ok(vec![]);
        }
    }
    let asm = match asm {
        Some(a) if !a.is_empty() => a,
        _ => return Ok(vec![]),
    };
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let params = match parameters(&part) {
        Some(p) if !p.is_empty() => p,
        _ => return Ok(vec![]),
    };
    let body = part.body();
    let mut result: Vec<(String, Text)> = vec![];
    let mut sites = target_sites(body, asm)?;
    let sorted: BTreeMap<String, Vec<u8>> = sites.drain(..).collect();
    let ident = re(&format!(r"(?:{IDENT})\Z"));
    for (callee, masks) in sorted {
        let untouched = masks.iter().fold(0xffu8, |a, m| a & m);
        let cal = cs(&callee);
        let found = calls(&part, &cal);
        if found.is_empty() {
            continue;
        }
        for (position, (kind, parameter)) in params.iter().take(4).enumerate() {
            if untouched & (1 << position) == 0 || written(body, parameter) {
                continue;
            }
            let al = aliases(body, parameter);
            let mut changes: Vec<Edit> = vec![];
            for &(start, end) in &found {
                let arguments = split_top_level(slice(&part.clean, start, end));
                if position >= arguments.len() {
                    continue;
                }
                let argument = strip(&arguments[position]).to_vec();
                if ident.match_at(&argument, 0).is_none() || al.contains(&argument) {
                    continue;
                }
                let mut offset = start;
                for earlier in &arguments[..position] {
                    offset = find_text(&part.clean, &cs(","), offset + earlier.len()).ok_or(())? + 1;
                }
                offset = find_text(&part.clean, &argument, offset).ok_or(())?;
                changes.push((offset, offset + argument.len(), parameter.clone()));
            }
            if !changes.is_empty() {
                result.push((FAMILY.to_string(), retyped(&edit(source, &changes), &cal, position, kind)));
            }
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_argument_restore.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { Some(text(a[2])) } else { None };
            let arch = if a.len() > 3 && a[3] != "none" { Some(text(a[3])) } else { None };
            let r = variants(&text(a[0]), &text(a[1]), asm.as_deref(), arch.as_deref()).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
