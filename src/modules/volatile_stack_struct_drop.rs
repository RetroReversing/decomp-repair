//! volatile_stack_struct_drop.py: a `volatile struct` of stack words with `#define` names for its members, written as plain locals.
use super::csource::find;
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "volatile_stack_struct_drop";
const ID: &str = r"[A-Za-z_]\w*";

type Members = Vec<(Vec<char>, Vec<char>)>;

/// `_fields(text)`: the members as (type, name) pairs, or None for anything but plain scalar members.
fn fields(text: &[char]) -> Option<Members> {
    let field = cs(&format!(r"\s*([A-Za-z_][\w \t]*?)[ \t]+({ID})[ \t]*$"));
    let agg = rx(&[&cs(r"\b(?:struct|union)\b")], 0);
    let ws = rx(&[&cs(r"\s+")], 0);
    let mut out: Members = vec![];
    for part in text.split(|&c| c == ';') {
        if strip(part).is_empty() { continue; }
        let hit = fullmatch(&[&field], 0, part)?;
        if part.contains(&'*') || part.contains(&'[') || agg.search(part, 0).is_some() { return None; }
        // ' '.join(type.split()): the type holds only word characters, spaces and tabs
        let ty = grp(part, &hit, 1).unwrap();
        let ty = strip(&sub(&ws, &cs(" "), strip(ty), 0)).to_vec();
        out.push((ty, grp(part, &hit, 2).unwrap().to_vec()));
    }
    if out.is_empty() { None } else { Some(out) }
}

fn lookup<'a>(kinds: &'a Members, field: &[char]) -> Option<&'a Vec<char>> {
    kinds.iter().rev().find(|(_, n)| n.as_slice() == field).map(|(k, _)| k)
}

fn re(parts: &[&str], flags: u32) -> crate::pyre::Regex {
    let v: Vec<Vec<char>> = parts.iter().map(|p| cs(p)).collect();
    rx(&v.iter().map(|x| x.as_slice()).collect::<Vec<_>>(), flags)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let text = &source[sp.0..sp.1];
    let structure = re(&[&format!(r"^([ \t]*)volatile[ \t]+struct[ \t]*\{{([^{{}}]*)\}}[ \t]*({ID})[ \t]*;[ \t]*\n")], MULTILINE);
    let Some(hit) = structure.search(text, 0) else { return vec![] };
    let (hs, he) = span(&hit, 0);
    let var = grp(text, &hit, 3).unwrap().to_vec();
    let indent = grp(text, &hit, 1).unwrap().to_vec();
    let Some(members) = fields(grp(text, &hit, 2).unwrap()) else { return vec![] };
    let vs: String = escape(&var).iter().collect();
    // defines: alias -> (whole define text, field), in first-insertion order, a later alias overriding the value
    let define = re(&[&format!(r"^[ \t]*#[ \t]*define[ \t]+({ID})[ \t]+({ID})[ \t]*\.[ \t]*({ID})[ \t]*\n")], MULTILINE);
    let mut defines: Vec<(Vec<char>, Vec<char>, Vec<char>)> = vec![];
    for d in define.find_all(text) {
        let (var_d, field) = (grp(text, &d, 2).unwrap(), grp(text, &d, 3).unwrap());
        if var_d == var.as_slice() && lookup(&members, field).is_some() {
            let alias = grp(text, &d, 1).unwrap().to_vec();
            let (a, b) = span(&d, 0);
            let entry = (alias.clone(), text[a..b].to_vec(), field.to_vec());
            match defines.iter_mut().find(|e| e.0 == alias) {
                Some(e) => *e = entry,
                None => defines.push(entry),
            }
        }
    }
    let mut rest = join(&[&text[..hs], &text[he..]]);
    for (_, whole, _) in &defines {
        if let Some(k) = find_sub(&rest, whole, 0) {
            rest = join(&[&rest[..k], &rest[k + whole.len()..]]);
        }
    }
    if re(&[&format!(r"(?&)\s*{vs}\b")], 0).search(&rest, 0).is_some() { return vec![]; }
    let plain: Vec<(Vec<char>, Vec<char>)> = defines.iter().map(|(alias, _, field)| (lookup(&members, field).unwrap().clone(), alias.clone())).collect();
    let usage = re(&[&format!(r"\b{vs}\s*\.\s*({ID})")], 0);
    let mut direct: Vec<(Vec<char>, Vec<char>)> = vec![];
    for u in usage.find_all(&rest) {
        let f = grp(&rest, &u, 1).unwrap();
        if lookup(&members, f).is_none() { return vec![]; }
        let local = join(&[&var, &cs("_"), f]);
        match direct.iter_mut().find(|e| e.0 == f) {
            Some(e) => e.1 = local,
            None => direct.push((f.to_vec(), local)),
        }
    }
    if plain.is_empty() && direct.is_empty() { return vec![]; }
    // re.sub with a function: every use is a member of `direct`
    let mut replaced = vec![];
    let mut last = 0;
    for u in usage.find_all(&rest) {
        let (a, b) = span(&u, 0);
        let f = grp(&rest, &u, 1).unwrap();
        replaced.extend_from_slice(&rest[last..a]);
        replaced.extend_from_slice(&direct.iter().find(|e| e.0 == f).unwrap().1);
        last = b;
    }
    replaced.extend_from_slice(&rest[last..]);
    let rest = replaced;
    if re(&[&format!(r"\b{vs}\b")], 0).search(&rest, 0).is_some() { return vec![]; }
    let outside = join(&[&source[..sp.0], &source[sp.1..]]);
    for (_, alias) in &plain {
        let a: String = escape(alias).iter().collect();
        if re(&[&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{a}\b")], MULTILINE).search(&rest, 0).is_some()
            || re(&[&format!(r"\b{a}\b")], 0).search(&outside, 0).is_some()
        {
            return vec![];
        }
    }
    let mut decl: Vec<char> = vec![];
    for (kind, alias) in &plain {
        decl.extend(join(&[&indent, kind, &cs(" "), alias, &cs(";\n")]));
    }
    for (field, local) in &direct {
        decl.extend(join(&[&indent, lookup(&members, field).unwrap(), &cs(" "), local, &cs(";\n")]));
    }
    let child = join(&[&text[..hs], &decl, &rest[hs.min(rest.len())..]]);
    vec![(cs(FAMILY), join(&[&source[..sp.0], &child, &source[sp.1..]]))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_stack_struct_drop.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
