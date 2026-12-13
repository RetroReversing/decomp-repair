//! narrow_param_clamp_repairs.py: halfword shift casts, halfword locals, byte-masked parameters and clamp flags.
//! Complete except where Python raises: a byte mask like `0755` (`int('0755', 0)` raises) or non-ASCII digits make
//! `variants` answer `None` ("keep the Python").
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{re, Edit};
use super::wave3_m_util::{fullmatch, grp, int0, strip};
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const WORD: &str = r"(?:u32|unsigned\s+int|unsigned|s32|int)";
const HALF: &str = r"(?:u16|unsigned\s+short)";

fn t(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn sl(x: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(x.len());
    if a >= b { &[] } else { &x[a..b] }
}

/// `_parameters(part)`: (name, start, end, stripped type text), a repeated name keeps its first position, last value.
fn parameters(part: &View) -> Vec<(Text, usize, usize, Text)> {
    let Some(h) = re(r"\(([^()]*)\)\s*$").search(sl(&part.clean, 0, part.opening), 0) else { return vec![] };
    let head = &part.clean[..part.opening];
    let inner = &head[h[2].unwrap()..h[3].unwrap()];
    let base = h[2].unwrap();
    let mut found: Vec<(Text, usize, usize, Text)> = vec![];
    let piece = re(&format!(r"((?:const\s+)?[A-Za-z_][\w\s]*?\*?)\s*({IDENT})\s*(?:,|$)"));
    for p in piece.find_all(inner) {
        let name = grp(inner, &p, 2).unwrap().to_vec();
        let entry = (name.clone(), base + p[2].unwrap(), base + p[3].unwrap(), strip(grp(inner, &p, 1).unwrap()).to_vec());
        match found.iter_mut().find(|e| e.0 == name) {
            Some(e) => *e = entry,
            None => found.push(entry),
        }
    }
    found
}

fn shift_cast(part: &View) -> Vec<(usize, usize, Text)> {
    let body = sl(&part.clean, part.opening, part.end);
    let pattern = format!(
        r"\(\s*\(\s*{HALF}\s*\)\s*({IDENT})\s*\)\s*>>\s*16\b|\(\s*{HALF}\s*\)\s*({IDENT})\s*>>\s*16\b"
    );
    re(&pattern)
        .find_all(body)
        .iter()
        .map(|h| {
            let name = grp(body, h, 1).or_else(|| grp(body, h, 2)).unwrap();
            (part.opening + h[0].unwrap(), part.opening + h[1].unwrap(), t(&[name, &cs(" >> 16")]))
        })
        .collect()
}

fn local_width(part: &View, params: &[(Text, usize, usize, Text)]) -> Vec<(usize, usize, Text)> {
    let mut edits = vec![];
    let body = sl(&part.clean, part.opening, part.end);
    let pat = re(&format!(r"\b({WORD})\s+({IDENT})\s*=\s*({IDENT})\s*>>\s*16\s*;"));
    for hit in pat.find_all(body) {
        let name: String = grp(body, &hit, 2).unwrap().iter().collect();
        let origin = grp(body, &hit, 3).unwrap();
        let o: String = origin.iter().collect();
        let in_params = params.iter().rev().find(|p| p.0 == origin).is_some_and(|p| {
            fullmatch(&[&cs(r"u32|unsigned(?:\s+int)?")], 0, &p.3).is_some()
        });
        let wide = in_params || re(&format!(r"\b(?:u32|unsigned(?:\s+int)?)\s+{o}\b")).search(body, 0).is_some();
        let others = re(&format!(r"(?<![\w.>]){name}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)")).find_all(body).len();
        if !wide || others != 1 || re(&format!(r"(?&)\s*{name}\b")).search(body, 0).is_some() {
            continue;
        }
        let ty = grp(body, &hit, 1).unwrap();
        let start = part.opening + hit[2].unwrap();
        edits.push((start, start + ty.len(), cs("u16")));
    }
    edits
}

struct Helper {
    start: usize,
    end: usize,
    ty: Text,
    name: Text,
    body: Text,
}

fn helper_parameter(clean: &[char], helper: &[char], index: usize) -> Option<Helper> {
    let h: String = escape(helper).iter().collect();
    let def = re(&format!(r"\bstatic\b[^;{{}}]*?\b{h}\s*\(([^()]*)\)\s*\{{")).search(clean, 0)?;
    let inner = sl(clean, def[2].unwrap(), def[3].unwrap());
    let pieces = re(&format!(r"([A-Za-z_][\w\s]*?)\s*({IDENT})\s*(?:,|$)")).find_all(inner);
    if index >= pieces.len() {
        return None;
    }
    let (mut depth, mut end) = (0i64, def[1].unwrap() - 1);
    for i in end..clean.len() {
        depth += (clean[i] == '{') as i64 - (clean[i] == '}') as i64;
        if depth == 0 {
            end = i;
            break;
        }
    }
    let p = &pieces[index];
    let base = def[2].unwrap();
    Some(Helper {
        start: base + p[2].unwrap(),
        end: base + p[3].unwrap(),
        ty: strip(grp(inner, p, 1).unwrap()).to_vec(),
        name: grp(inner, p, 2).unwrap().to_vec(),
        body: sl(clean, def[1].unwrap(), end).to_vec(),
    })
}

/// `int(text, 0)` > or <= 0xFF: `Err` when Python raises (or reads non-ASCII digits), else the value (huge: `u128::MAX`).
fn mask_value(m: &[char]) -> Result<u128, ()> {
    if !m.iter().all(|c| c.is_ascii()) {
        return Err(());
    }
    Ok(int0(m)?.unwrap_or(u128::MAX))
}

fn mask_re() -> crate::pyre::Regex {
    re(r"\s*&\s*(0[xX][0-9a-fA-F]+|\d+)\b")
}

fn only_byte_masked(text: &[char], name: &[char]) -> Result<bool, ()> {
    let n: String = name.iter().collect();
    let uses = re(&format!(r"(?<![\w.>]){n}\b")).find_all(text);
    if uses.is_empty() {
        return Ok(false);
    }
    for u in uses {
        let (us, ue) = (u[0].unwrap(), u[1].unwrap());
        let tail = sl(text, ue, ue + 24);
        let Some(mask) = mask_re().match_at(tail, 0) else { return Ok(false) };
        if mask_value(grp(tail, &mask, 1).unwrap())? > 0xFF {
            return Ok(false);
        }
        if re(r"\s*[-+*/|&^]?=(?!=)").match_at(tail, 0).is_some() || re(r"(?&)\s*$").search(&text[..us], 0).is_some() {
            return Ok(false);
        }
    }
    Ok(true)
}

type Found = (Vec<Edit>, Vec<Edit>);

fn byte_parameter(part: &View, params: &[(Text, usize, usize, Text)]) -> Result<Vec<Found>, ()> {
    let body = sl(&part.clean, part.opening, part.end);
    let mut found = vec![];
    for (name_t, start, end, text) in params {
        if fullmatch(&[&cs(WORD)], 0, text).is_none() {
            continue;
        }
        let name: String = name_t.iter().collect();
        let changed = re(&format!(
            r"(?<![\w*.>]){name}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?&)\s*{name}\b|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)"
        ))
        .search(body, 0)
        .is_some();
        let uses = re(&format!(r"(?<![\w.>]){name}\b")).find_all(body);
        if changed || uses.is_empty() {
            continue;
        }
        let mut function_edits: Vec<Edit> = vec![(*start, *end, cs("u8"))];
        let mut helper_edits: Vec<Edit> = vec![];
        let mut ok = true;
        for u in &uses {
            let (us, ue) = (u[0].unwrap(), u[1].unwrap());
            let tail = sl(body, ue, ue + 24);
            let mask = mask_re().match_at(tail, 0);
            if let Some(m) = &mask {
                let v = mask_value(grp(tail, m, 1).unwrap())?;
                if v <= 0xFF {
                    if v == 0xFF {
                        function_edits.push((part.opening + ue, part.opening + ue + m[1].unwrap(), vec![]));
                    }
                    continue;
                }
            }
            let call = re(&format!(r"({IDENT})\s*\(([^()]*)$")).search(&body[..us], 0);
            if let Some(c) = call {
                if re(r"\s*[,)]").match_at(tail, 0).is_some() {
                    let before = &body[..us];
                    let position = grp(before, &c, 2).unwrap().iter().filter(|&&x| x == ',').count();
                    if let Some(h) = helper_parameter(&part.clean, grp(before, &c, 1).unwrap(), position) {
                        if fullmatch(&[&cs(WORD)], 0, &h.ty).is_some() && only_byte_masked(&h.body, &h.name)? {
                            helper_edits.push((h.start, h.end, cs("u8")));
                            continue;
                        }
                    }
                }
            }
            ok = false;
            break;
        }
        if ok {
            helper_edits.sort();
            helper_edits.dedup();
            found.push((function_edits, helper_edits));
        }
    }
    Ok(found)
}

fn clamp_flag(part: &View) -> Vec<(usize, usize, Text, Text)> {
    let body = sl(&part.clean, part.opening, part.end);
    let clamp = re(&format!(
        r"(?P<indent>[ \t]*)if\s*\(\s*(?P<x>{IDENT})\s*<\s*0\s*\)\s*\{{?\s*(?P<v>{IDENT})\s*=\s*0\s*;\s*\}}?\s*else\s*if\s*\(\s*(?P=x)\s*<\s*(?P<k>0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\{{?\s*(?P=v)\s*=\s*(?P=x)\s*;\s*\}}?\s*else\s*\{{?\s*(?P=v)\s*=\s*(?P<c>0[xX][0-9a-fA-F]+|\d+)\s*;\s*\}}?"
    ));
    let mut taken: Vec<Text> = re(IDENT).find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut edits = vec![];
    for hit in clamp.find_all(body) {
        let (indent, x, v, k, c) = (
            grp(body, &hit, 1).unwrap(),
            grp(body, &hit, 2).unwrap(),
            grp(body, &hit, 3).unwrap(),
            grp(body, &hit, 4).unwrap(),
            grp(body, &hit, 5).unwrap(),
        );
        let mut flag = t(&[x, &cs("InRange")]);
        while taken.contains(&flag) {
            flag.push('_');
        }
        taken.push(flag.clone());
        let text = t(&[
            indent, &flag, &cs(" = "), x, &cs(" < "), k, &cs(";\n"), indent, &cs("if ("), x, &cs(" < 0) "), v, &cs(" = 0; else if (!"),
            &flag, &cs(") "), v, &cs(" = "), c, &cs("; else "), v, &cs(" = "), x, &cs(";"),
        ]);
        edits.push((part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap(), text, flag));
    }
    edits
}

fn declare(source: &[char], part: &View, flags: &[Text]) -> Edit {
    let line = source[part.opening.min(source.len())..].iter().position(|&c| c == '\n').map_or(0, |p| part.opening + p + 1);
    let mut text = vec![];
    for f in flags {
        text.extend(t(&[&cs("  s32 "), f, &cs(";\n")]));
    }
    (line, line, text)
}

/// `_each(source, name)`: `None` when Python raises.
fn each(source: &[char], name: &[char]) -> Option<Vec<(&'static str, Vec<Edit>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let params = parameters(&part);
    let mut found: Vec<(&'static str, Vec<Edit>)> = vec![];
    let casts = shift_cast(&part);
    for one in &casts {
        found.push(("halfword_shift_cast", vec![one.clone()]));
    }
    if casts.len() > 1 {
        found.push(("halfword_shift_cast", casts));
    }
    for one in local_width(&part, &params) {
        found.push(("halfword_local_width", vec![one]));
    }
    for (function_edits, helper_edits) in byte_parameter(&part, &params).ok()? {
        found.push(("mask_parameter_narrow", function_edits.clone()));
        if !helper_edits.is_empty() {
            found.push(("mask_parameter_narrow", [function_edits, helper_edits].concat()));
        }
    }
    for c in clamp_flag(&part) {
        found.push(("clamp_range_flag", vec![(c.0, c.1, c.2), declare(source, &part, &[c.3])]));
    }
    Some(found)
}

/// `variants(source, name)`; `None`: Python raises (a mask Python cannot read as a number).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut out: Vec<(Text, Text)> = vec![];
    for (family, edits) in each(source, name)? {
        out.push((cs(family), edit(source, &edits)));
    }
    let (mut chained, mut text, mut applied) = (0usize, source.to_vec(), vec![]);
    for _ in 0..6 {
        let options: Vec<_> = each(&text, name)?.into_iter().filter(|(f, _)| !applied.contains(f)).collect();
        let Some(first) = options.first().map(|o| o.0) else { break };
        let Some(step) = options.iter().rev().find(|o| o.0 == first) else { break };
        applied.push(step.0);
        chained += 1;
        text = edit(&text, &step.1);
    }
    if chained > 1 {
        out.push((cs("narrow_clamp_chain"), text));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_param_clamp_repairs.variants" => Some(
            variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))),
        ),
        _ => None,
    }
}
