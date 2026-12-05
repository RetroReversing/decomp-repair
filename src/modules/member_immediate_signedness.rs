//! member_immediate_signedness.py: a narrow struct member's signedness, taken from how the target builds the constant stored in it.
//! `None` (keep the Python) where Python's `int(text, 0)` would raise (a decimal with a leading zero) or the value passes u64.
use super::csource::{blank, find, strip};
use super::{cs, rx};
use crate::pyre::Regex;

type Text = Vec<char>;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn finditer(re: &Regex, t: &[char], pos: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

const TYPE: &str = r"(?:u8|u16|unsigned\s+char|unsigned\s+short)";
const IDENT: &str = r"[A-Za-z_]\w*";

fn int0(t: &[char]) -> Option<u64> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None;
    }
    if !s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn signed(kind: &[char]) -> Text {
    let k: String = kind.iter().collect();
    cs(match k.as_str() {
        "u8" => "s8",
        "u16" => "s16",
        "unsigned char" => "signed char",
        _ => "short",
    })
}

/// `' '.join(t.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn struct_bodies(clean: &[char]) -> Vec<(usize, usize)> {
    let re = rx(&[&cs(r"\b(?:struct|union)\b[^;{}()=]*\{")], 0);
    let mut out = vec![];
    for m in re.find_all(clean) {
        let (mut depth, mut at) = (1i32, m[1].unwrap());
        while at < clean.len() && depth != 0 {
            depth += match clean[at] { '{' => 1, '}' => -1, _ => 0 };
            at += 1;
        }
        if depth == 0 {
            out.push((m[1].unwrap(), at - 1));
        }
    }
    out
}

fn find_from(t: &[char], ch: char, from: usize) -> Option<usize> {
    t.get(from..)?.iter().position(|&c| c == ch).map(|i| from + i)
}

fn unsigned_ty(kind: &[char]) -> Text {
    let k: String = kind.iter().collect();
    cs(match k.as_str() {
        "s8" => "u8",
        "s16" => "u16",
        "signed char" => "unsigned char",
        _ => "unsigned short",
    })
}

fn width_bits(kind: &[char]) -> u32 {
    let k: String = kind.iter().collect();
    match k.as_str() {
        "u8" | "s8" | "unsigned char" | "signed char" => 8,
        _ => 16,
    }
}

fn unsigned_variants(source: &[char], s0: usize, s1: usize, asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let pos = rx(&[&cs(r"\b(?:addiu|li|ori)\s+\$\w+\s*,\s*(?:\$(?:zero|0)\s*,\s*)?(0x[0-9a-fA-F]+|\d+)\b")], 0);
    let mut built: Vec<u64> = vec![];
    for m in pos.find_all(asm) {
        let v = int0(grp(asm, &m, 1))?;
        if (0x80..0x100).contains(&v) || (0x8000..0x10000).contains(&v) {
            if !built.contains(&v) {
                built.push(v);
            }
        }
    }
    if built.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let body = &clean[s0..s1.min(clean.len())];
    let mut assigned: Vec<(Text, u64)> = vec![];
    let asg = rx(&[&cs(r"(?:->|\.)\s*("), &cs(IDENT), &cs(r")(?:\s*\[[^\][]*\])?[\s)]*=\s*(0x[0-9a-fA-F]+|\d+)\s*;")], 0);
    for m in asg.find_all(body) {
        let v = int0(grp(body, &m, 2))?;
        if built.contains(&v) {
            let name = grp(body, &m, 1).to_vec();
            match assigned.iter_mut().find(|(n, _)| *n == name) {
                Some(e) => e.1 = v,
                None => assigned.push((name, v)),
            }
        }
    }
    let pat = rx(&[&cs(r"(?<![\w])(s8|s16|signed\s+char|short)[ \t]+("), &cs(IDENT), &cs(r")(?:\[\w+\])?\s*;")], 0);
    let mut edits: Vec<(Text, Vec<(usize, usize, Text)>)> = vec![];
    for (start, end) in struct_bodies(&clean) {
        for m in finditer(&pat, &clean, start, end) {
            let kind = squeeze(grp(&clean, &m, 1));
            let mname = grp(&clean, &m, 2).to_vec();
            if let Some((_, val)) = assigned.iter().find(|(n, _)| *n == mname) {
                if (*val >> (width_bits(&kind) - 1)) == 1 {
                    let e = (m[2].unwrap(), m[3].unwrap(), unsigned_ty(&kind));
                    match edits.iter_mut().find(|(n, _)| *n == mname) {
                        Some((_, list)) => list.push(e),
                        None => edits.push((mname, vec![e])),
                    }
                }
            }
        }
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    let apply = |members: &[&Text]| -> Text {
        let mut chosen: Vec<(usize, usize, Text)> = vec![];
        for member in members {
            chosen.extend(edits.iter().find(|(n, _)| n == *member).unwrap().1.iter().cloned());
        }
        chosen.sort();
        let mut text = source.to_vec();
        for (a, b, new) in chosen.into_iter().rev() {
            let mut t2 = text[..a].to_vec();
            t2.extend(new);
            t2.extend_from_slice(&text[b..]);
            text = t2;
        }
        text
    };
    let all_members: Vec<&Text> = edits.iter().map(|(n, _)| n).collect();
    let mut texts = vec![apply(&all_members)];
    if edits.len() > 1 {
        for m in all_members.iter().take(5) {
            texts.push(apply(&[*m]));
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for t in texts {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    Some(uniq.into_iter().map(|t| (cs("member_immediate_signedness"), t)).collect())
}

/// `variants(source, name, asm)`: `[(family, source)]`; `None` where Python raises in `int(.., 0)`.
pub fn variants(source: &[char], name: &[char], asm: Option<&[char]>) -> Option<Vec<(Text, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    let asm = match asm {
        Some(a) if !a.is_empty() => a,
        _ => return Some(vec![]),
    };
    let mut out = signed_variants(source, s0, s1, asm)?;
    out.extend(unsigned_variants(source, s0, s1, asm)?);
    Some(out)
}

fn signed_variants(source: &[char], s0: usize, s1: usize, asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let neg = rx(&[&cs(r"\b(?:addiu|li)\s+\$\w+\s*,\s*(?:\$(?:zero|0)\s*,\s*)?-(0x[0-9a-fA-F]+|\d+)\b")], 0);
    let mut wanted: Vec<u64> = vec![];
    for m in neg.find_all(asm) {
        wanted.push(int0(grp(asm, &m, 1))?);
    }
    if wanted.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let body = &clean[s0..s1.min(clean.len())];
    let mut assigned: Vec<Text> = vec![];
    let asg = rx(
        &[&cs(r"(?:->|\.)\s*("), &cs(IDENT), &cs(r")(?:\s*\[[^\][]*\])?[\s)]*=\s*-\s*(0x[0-9a-fA-F]+|\d+)\s*;")],
        0,
    );
    for m in asg.find_all(body) {
        if wanted.contains(&int0(grp(body, &m, 2))?) {
            assigned.push(grp(body, &m, 1).to_vec());
        }
    }

    let decl_re = rx(
        &[
            &cs(r"(?<![\w])("), &cs(TYPE), &cs(r")[ \t]+("), &cs(IDENT), &cs(r"(?:\[\w+\])?(?:\s*,\s*"), &cs(IDENT),
            &cs(r"(?:\[\w+\])?)*)\s*;"),
        ],
        0,
    );
    // declarations keyed by start, insertion-ordered, a later match replacing an earlier one in place
    let mut declarations: Vec<(usize, Vec<Option<usize>>)> = vec![];
    for (start, end) in struct_bodies(&clean) {
        for m in finditer(&decl_re, &clean, start, end) {
            let at = m[0].unwrap();
            match declarations.iter_mut().find(|d| d.0 == at) {
                Some(d) => d.1 = m,
                None => declarations.push((at, m)),
            }
        }
    }
    // member -> [(at, item)], insertion-ordered
    let mut sites: Vec<(Text, Vec<(usize, Text)>)> = vec![];
    for (at, m) in &declarations {
        let names = grp(&clean, m, 2);
        for item in names.split(|&c| c == ',').map(strip) {
            let member: Text = item.iter().copied().take_while(|&c| c != '[').collect();
            if assigned.contains(&member) {
                match sites.iter_mut().find(|s| s.0 == member) {
                    Some(s) => s.1.push((*at, item.to_vec())),
                    None => sites.push((member, vec![(*at, item.to_vec())])),
                }
            }
        }
    }
    let mut casts: Vec<(usize, usize, Text)> = vec![];
    let cast_re = rx(&[&cs(r"\*\s*\(\s*\(\s*("), &cs(TYPE), &cs(r")\s*\*\s*\)")], 0);
    let val_re = rx(&[&cs(r"(?<![=!<>+\-*/&|^])=\s*-\s*(0x[0-9a-fA-F]+|\d+)\s*$")], 0);
    for m in cast_re.find_all(body) {
        let Some(stop) = find_from(body, ';', m[1].unwrap()) else { continue };
        let seg = &body[m[1].unwrap()..stop];
        if let Some(v) = val_re.search(seg, 0) {
            if wanted.contains(&int0(grp(seg, &v, 1))?) {
                casts.push((s0 + m[2].unwrap(), s0 + m[3].unwrap(), signed(&squeeze(grp(body, &m, 1)))));
            }
        }
    }
    if sites.is_empty() && casts.is_empty() {
        return Some(vec![]);
    }

    let apply = |members: &[&Text], chosen: &[(usize, usize, Text)]| -> Text {
        let mut edits: Vec<(usize, usize, Text)> = chosen.to_vec();
        let mut changed: Vec<(usize, Vec<Text>)> = vec![];
        for member in members {
            for (at, item) in &sites.iter().find(|s| &s.0 == *member).unwrap().1 {
                match changed.iter_mut().find(|c| c.0 == *at) {
                    Some(c) => {
                        if !c.1.contains(item) {
                            c.1.push(item.clone());
                        }
                    }
                    None => changed.push((*at, vec![item.clone()])),
                }
            }
        }
        for (at, items) in &changed {
            let m = &declarations.iter().find(|d| d.0 == *at).unwrap().1;
            let kind = squeeze(grp(&clean, m, 1));
            let names: Vec<Text> = grp(&clean, m, 2).split(|&c| c == ',').map(|x| strip(x).to_vec()).collect();
            if items.len() == names.len() {
                edits.push((m[2].unwrap(), m[3].unwrap(), signed(&kind)));
                continue;
            }
            let line = source[..*at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let pad = &source[line..*at];
            let gap: Text = if strip(pad).is_empty() { std::iter::once('\n').chain(pad.iter().copied()).collect() } else { vec![' '] };
            let mut text: Text = vec![];
            for (i, item) in names.iter().enumerate() {
                if i > 0 {
                    text.extend_from_slice(&gap);
                }
                text.extend(if items.contains(item) { signed(&kind) } else { kind.clone() });
                text.push(' ');
                text.extend_from_slice(item);
                text.push(';');
            }
            edits.push((*at, m[1].unwrap(), text));
        }
        edits.sort();
        let mut text = source.to_vec();
        for (a, b, new) in edits.iter().rev() {
            let (a, b) = ((*a).min(text.len()), (*b).min(text.len()));
            let mut t2 = text[..a].to_vec();
            t2.extend_from_slice(new);
            t2.extend_from_slice(&text[b..]);
            text = t2;
        }
        text
    };

    let all: Vec<&Text> = sites.iter().map(|s| &s.0).collect();
    let mut result: Vec<Text> = vec![apply(&all, &casts)];
    let mut single: Vec<Text> = all.iter().map(|m| apply(&[m], &[])).collect();
    single.extend(casts.iter().map(|c| apply(&[], std::slice::from_ref(c))));
    if single.len() > 1 {
        result.extend(single.into_iter().take(5));
    }
    let mut seen: Vec<Text> = vec![];
    for t in result {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    Some(seen.into_iter().filter(|t| t != source).map(|t| (cs("member_immediate_signedness"), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_immediate_signedness.variants" => {
            let asm = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(variants(&text(a[0]), &text(a[1]), asm.as_deref()).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
