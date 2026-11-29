//! stored_constant_operand.py: a literal factor that was just stored into a member, read back from the member.
//! Complete. Answers `None` (keep the Python) where Python raises or a number beyond 128 bits is compared, or where the
//! shared helpers (`runs`, struct layout) leave the text to Python.
use super::csource::{blank, strip};
use super::field_offsets::Layouts;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{re, slice};
use super::statement_slide::runs_min;
use super::wave3_m_util::{grp, int0, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "stored_constant_operand";
const LIMIT: usize = 24;
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|[1-9]\d*";

fn st(t: &[char]) -> String { t.iter().collect() }

/// `str.strip()`-split of `re.split(pattern, text)`: the pieces between matches.
fn re_split(rx: &crate::pyre::Regex, text: &[char]) -> Vec<Text> {
    let (mut out, mut last) = (vec![], 0);
    for m in rx.find_all(text) {
        let (s, e) = span(&m, 0);
        out.push(text[last..s].to_vec());
        last = e;
    }
    out.push(text[last..].to_vec());
    out
}

fn width_of(name: &str) -> Option<i128> {
    match name { "s8" | "u8" | "char" => Some(1), "s16" | "u16" => Some(2), "s32" | "u32" | "f32" | "int" => Some(4), _ => None }
}

/// `(targets, value)` of `a = b = K;`.
fn targets(text: &[char]) -> Result<Option<(Vec<Text>, u128)>, ()> {
    let pieces: Vec<Text> = re_split(&re(r"(?<![=!<>+\-*/&|^%])=(?!=)"), text).iter().map(|p| strip(p).to_vec()).collect();
    if pieces.len() < 2 { return Ok(None); }
    let value = re(&format!(r"(?:\s*({NUMBER})[uU]?\s*;?\s*)\Z"));
    let last = &pieces[pieces.len() - 1];
    let Some(m) = value.match_at(last, 0) else { return Ok(None) };
    let v = int0(grp(last, &m, 1).unwrap())?.ok_or(())?;
    Ok(Some((pieces[..pieces.len() - 1].to_vec(), v)))
}

struct Ctx { types: Layouts, pointers: Vec<(Text, Vec<super::field_offsets::MemberInfo>)> }

fn holds(target: &[char], value: u128, c: &Ctx) -> Option<Text> {
    let cell = re(&format!(r"(?:M2C_FIELD\(\s*({IDENT})\s*,\s*(\w+)\s*\*\s*,\s*(?:{NUMBER}|0)\s*\))\Z"));
    let cast = re(&format!(r"(?:\*\s*\(\s*(\w+)\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*({IDENT})\s*\+\s*(?:{NUMBER})\s*\))\Z"));
    let member = re(&format!(r"(?:({IDENT})\s*(?:->|\.)\s*({IDENT}))\Z"));
    let (base, width, signed);
    if let Some(m) = cell.match_at(target, 0).map(|m| (m, 1usize, 2usize)).or_else(|| cast.match_at(target, 0).map(|m| (m, 2, 1))) {
        let (m, bi, ti) = m;
        let ty = grp(target, &m, ti).unwrap();
        let kind = c.types.resolve(ty);
        width = width_of(&st(ty)).or_else(|| width_of(&st(&kind)));
        signed = !st(&kind).starts_with('u');
        base = grp(target, &m, bi).unwrap().to_vec();
    } else {
        let found = member.match_at(target, 0)?;
        let b = grp(target, &found, 1).unwrap();
        let rec = c.pointers.iter().find(|(n, _)| n == b)?;
        let mem = rec.1.iter().find(|m| m.name == grp(target, &found, 2).unwrap())?;
        if mem.has_dims || mem.stars > 0 { return None; }
        width = Some(mem.size);
        signed = !st(&c.types.resolve(&mem.ctype)).starts_with('u');
        base = b.to_vec();
    }
    let width = width?;
    if ![1, 2, 4].contains(&width) { return None; }
    let limit: u128 = 1u128 << (8 * width as u32 - signed as u32);
    if value >= limit { return None; }
    Some(base)
}

fn variants_inner(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut types = Layouts::new(source, header);
    let both: Text = [header.to_vec(), vec!['\n'], source.to_vec()].concat();
    let pointers = types.pointers(&both).ok_or(())?;
    let ctx = Ctx { types, pointers };
    let call = re(r"\b(?!(?:s8|u8|s16|u16|s32|u32|f32|int|char|short|long|unsigned|signed)\b)[A-Za-z_]\w*\s*\(");
    let field_name = re(r"\bM2C_FIELD\s*\(");
    let uses = re(&format!(r"(?:(?<=[\w\])]\s\*\s)|(?<=[\w\])]\*)|(?<=[\w\])]\s[/%]\s))({NUMBER})(?![\w.])|(?<![\w.])({NUMBER})(?=\s*\*\s*[A-Za-z_(])"));
    let eq = re(r"(?<![=!<>])=(?!=)");
    let clean = &part.clean;
    let close = clean[part.opening..part.end].iter().rposition(|&c| c == '}').ok_or(())? + part.opening;
    let mut found: Vec<Text> = vec![];
    for run in runs_min(clean, part.opening + 1, close, 2)? {
        let texts: Vec<Text> = run.iter().map(|&(s, e)| clean[s..e].to_vec()).collect();
        for index in 0..texts.len() {
            let mut t = texts[index].clone();
            while t.last() == Some(&';') { t.pop(); }
            let Some((tgts, value)) = targets(&t)? else { continue };
            if value < 2 { continue; }
            for target in &tgts {
                let Some(base) = holds(target, value, &ctx) else { continue };
                for later in index + 1..texts.len() {
                    let probe = super::csource::sub(&field_name, &texts[later], &cs("("));
                    if call.search(&probe, 0).is_some() { break; }
                    let start = run[later].0;
                    for u in uses.find_all(&texts[later]) {
                        let lit = grp(&texts[later], &u, 1).or_else(|| grp(&texts[later], &u, 2)).unwrap();
                        if int0(lit)?.ok_or(())? == value {
                            let (us, ue) = span(&u, 0);
                            let child = [slice(source, 0, start + us), target, slice(source, start + ue, source.len())].concat();
                            if !found.contains(&child) { found.push(child); }
                        }
                    }
                    let written = {
                        let mut p = re_split(&eq, &texts[later]);
                        p.pop();
                        p
                    };
                    let assigned = re(&format!(r"(?<![\w.>]){}\s*(?:=(?!=)|\+\+|--|[-+]=)", st(&escape(&base))));
                    if written.iter().any(|piece| piece.windows(target.len().max(1)).any(|w| w == target.as_slice()) && !target.is_empty())
                        || assigned.search(&texts[later], 0).is_some() { break; }
                }
            }
        }
    }
    let _ = blank;
    Ok(found.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> { variants_inner(source, name, header).ok() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_constant_operand.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
