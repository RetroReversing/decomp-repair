//! returned_gfx_cursor.py: a display-list cursor passed in and handed back, written as libultra's `gSP...(gfx++, ...)` macros.
//!
//! `int(text, 0)` of a decimal with a leading zero raises in Python (or a number past 128 bits): the port sets a flag at that
//! point and `variants` then answers `None` ("keep the Python"). A function whose definition has no `{` (an asm stub)
//! also answers `None`: the Python then slices with a negative index.
use super::csource::{blank, find, grp as cgrp, sl, sub_with};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use std::cell::Cell;
use std::collections::BTreeMap;

const FAMILY: &str = "returned_gfx_cursor";
const SHARED: &str = "shared_gfx_cursor";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0x[0-9A-Fa-f]+|\d+)";
pub const WORDS: &str = "typedef struct { unsigned int w0; unsigned int w1; } RepairGfxWords;\n";

thread_local! { static RAISED: Cell<bool> = Cell::new(false); }

/// `int(text, 0)`; flags the Python's exception.
fn n0(t: &[char]) -> i128 {
    match int0(t) {
        Ok(Some(v)) if v <= i128::MAX as u128 => v as i128,
        _ => { RAISED.with(|r| r.set(true)); 0 }
    }
}

fn sx(x: &[char]) -> String { x.iter().collect() }
fn re(p: &str) -> Regex { rx(&[&cs(p)], 0) }
fn rem(p: &str) -> Regex { rx(&[&cs(p)], MULTILINE) }
fn cnt(t: &[char], c: char) -> i64 { t.iter().filter(|&&x| x == c).count() as i64 }

type Store = (usize, usize, usize, usize);

fn stores(body: &[char], cursor: &[char]) -> Option<BTreeMap<i128, Store>> {
    let pat = rem(&format!(r"^[ \t]*M2C_FIELD\({}, [\w ]+\*+, ({NUMBER})\) = ([^;\n]+);[ \t]*$", sx(&escape(cursor))));
    let mut found = BTreeMap::new();
    for m in pat.find_all(body) {
        let offset = n0(grp(body, &m, 1).unwrap());
        let (s, e) = span(&m, 0);
        if found.contains_key(&offset) || cnt(&body[..s], '{') - cnt(&body[..s], '}') != 1 { return None; }
        let (vs, ve) = span(&m, 2);
        found.insert(offset, (s, e, vs, ve));
    }
    Some(found)
}

fn members(declared: &[char]) -> Option<BTreeMap<i128, Vec<char>>> {
    let (mut at, mut found) = (0i128, BTreeMap::new());
    let pad = re(&format!(r"char pad[0-9A-F]+\[({NUMBER})\]"));
    let mem = re(r"(s32|u32|f32|M2C_UNK|M2C_UNK32|void \*)[ \t]*m([0-9A-F]+)");
    for part in declared.split(|&c| c == ';') {
        let line = strip(part);
        if line.is_empty() { continue; }
        if let Some(p) = fullmatch(&[&cs(&format!(r"char pad[0-9A-F]+\[({NUMBER})\]"))], 0, line) {
            at += n0(grp(line, &p, 1).unwrap());
            continue;
        }
        let Some(m) = fullmatch(&[&cs(r"(s32|u32|f32|M2C_UNK|M2C_UNK32|void \*)[ \t]*m([0-9A-F]+)")], 0, line) else { return None };
        let hex = i128::from_str_radix(&sx(grp(line, &m, 2).unwrap()), 16).ok();
        if hex != Some(at) { return None; }
        found.insert(at, grp(line, &m, 1).unwrap().to_vec());
        at += 4;
    }
    let _ = (pad, mem);
    Some(found)
}

pub fn plain_fields(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let sp = find(source, name);
    let clean = blank(source);
    let rec = re(&format!(r"typedef struct \{{([^{{}}]*)\}} (Rec_{IDENT});"));
    let mut records: Vec<(Vec<char>, Option<BTreeMap<i128, Vec<char>>>)> = vec![];
    for f in rec.find_all(&clean) {
        let tag = grp(&clean, &f, 2).unwrap().to_vec();
        let m = members(grp(&clean, &f, 1).unwrap());
        if let Some(e) = records.iter_mut().find(|(t, _)| *t == tag) { e.1 = m; } else { records.push((tag, m)); }
    }
    let records: Vec<(Vec<char>, BTreeMap<i128, Vec<char>>)> = records.into_iter().filter_map(|(t, m)| m.filter(|m| !m.is_empty()).map(|m| (t, m))).collect();
    let sp = sp?;
    if records.is_empty() { return None; }
    let field = |tag: &[char], base: &[char], at: &[char], whole: &[char]| -> Vec<char> {
        let key = i128::from_str_radix(&sx(at), 16).ok();
        let member = records.iter().find(|(t, _)| t.as_slice() == tag).and_then(|(_, m)| key.and_then(|k| m.get(&k)));
        match member {
            None => whole.to_vec(),
            Some(m) => {
                let ms = sx(m);
                let pointer = if ms.ends_with('*') { "void **".to_string() } else { format!("{ms} *") };
                cs(&format!("M2C_FIELD({}, {pointer}, 0x{})", sx(base), sx(at)))
            }
        }
    };
    let access = format!(r"\(\((Rec_{IDENT}) \*\) ({IDENT})\)->m([0-9A-F]+)");
    let body = &source[sp.0..sp.1];
    let first = rem(&format!(r"^([ \t]*)\({}\)(?= = )", access.replace("(Rec_", "(Rec_")));
    let text = sub_with(&first, body, |t, m| {
        let whole = &t[m[0].unwrap()..m[1].unwrap()];
        join(&[cgrp(t, m, 1).unwrap(), &field(cgrp(t, m, 2).unwrap(), cgrp(t, m, 3).unwrap(), cgrp(t, m, 4).unwrap(), whole)])
    });
    let second = re(&access);
    let text = sub_with(&second, &text, |t, m| {
        let whole = &t[m[0].unwrap()..m[1].unwrap()];
        field(cgrp(t, m, 1).unwrap(), cgrp(t, m, 2).unwrap(), cgrp(t, m, 3).unwrap(), whole)
    });
    if text == body { return None; }
    Some(join(&[&source[..sp.0], &text, &source[sp.1..]]))
}

pub fn unexpanded(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let mut offsets: Vec<((Vec<char>, Vec<char>), Vec<char>)> = vec![];
    let rec = re(r"typedef struct \{([^{}]*)\} (__repair_record_\w+);");
    let mem = re(r"([A-Za-z_]\w*(?: \*+)?)[ \t]*\bfield_([0-9A-F]+);");
    for r in rec.find_all(&clean) {
        let (body, tag) = (grp(&clean, &r, 1).unwrap(), grp(&clean, &r, 2).unwrap());
        for m in mem.find_all(body) {
            let key = (tag.to_vec(), grp(body, &m, 2).unwrap().to_vec());
            let ty = grp(body, &m, 1).unwrap().to_vec();
            if let Some(e) = offsets.iter_mut().find(|(k, _)| *k == key) { e.1 = ty; } else { offsets.push((key, ty)); }
        }
    }
    let body = &source[sp.0..sp.1];
    let type_ = r"([A-Za-z_][\w ]*?\**)";
    let bytes_ = format!(r"\(\(char[ \t]*\*\)[ \t]*(\()?({IDENT})(?(2)\))[ \t]*\+[ \t]*({NUMBER})\)");
    let mut text = body.to_vec();
    for pat in [format!(r"\(\*\({type_}[ \t]*\*\){bytes_}\)"), format!(r"\*\(\({type_}[ \t]*\*\){bytes_}\)")] {
        let r = re(&pat);
        text = sub_with(&r, &text, |t, m| {
            cs(&format!("M2C_FIELD({}, {} *, {})", sx(cgrp(t, m, 3).unwrap()), sx(cgrp(t, m, 1).unwrap()), sx(cgrp(t, m, 4).unwrap())))
        });
    }
    let mp = re(&format!(r"\(\([ \t]*(__repair_record_\w+)[ \t]*\*[ \t]*\)[ \t]*({IDENT})\)->field_([0-9A-F]+)"));
    text = sub_with(&mp, &text, |t, m| {
        let key = (cgrp(t, m, 1).unwrap().to_vec(), cgrp(t, m, 3).unwrap().to_vec());
        match offsets.iter().find(|(k, _)| *k == key) {
            Some((_, kind)) if !kind.is_empty() => cs(&format!("M2C_FIELD({}, {} *, 0x{})", sx(cgrp(t, m, 2).unwrap()), sx(kind), sx(&key.1))),
            _ => t[m[0].unwrap()..m[1].unwrap()].to_vec(),
        }
    });
    let reg = rem(r"^([ \t]*)register (?=(?:void|u8|s8|char)[ \t]*\*)");
    text = sub_with(&reg, &text, |t, m| cgrp(t, m, 1).unwrap().to_vec());
    if text == body { return None; }
    Some(join(&[&source[..sp.0], &text, &source[sp.1..]]))
}

fn pure(text: &[char], cursor: &[char]) -> bool {
    if rx(&[&cs(r"\b"), cursor, &cs(r"\b")], 0).search(text, 0).is_some() || re(&format!(r"\b(?!sizeof|M2C_FIELD){IDENT}\s*\(")).search(text, 0).is_some() { return false; }
    let assign = re(&format!(r"\s*{IDENT} = [^;]*;[ \t]*"));
    let mut text = text;
    while !strip(text).is_empty() {
        match assign.match_at(text, 0) { Some(f) => text = &text[f[1].unwrap()..], None => return false }
    }
    true
}

fn drop_parameter(prefix: &[char], callee: &[char], count: usize) -> Vec<char> {
    let pat = rx(&[&cs(r"^[^\n;{]*\b"), callee, &cs(r"[ \t]*\(([^()\n;]*)\)[ \t]*;")], MULTILINE);
    let Some(f) = pat.search(&blank(prefix), 0) else { return prefix.to_vec() };
    let (ls, le) = span(&f, 1);
    let list = &prefix[ls..le];
    let parts: Vec<&[char]> = list.split(|&c| c == ',').collect();
    if parts.len() != count { return prefix.to_vec(); }
    let kept: Vec<char> = parts[..parts.len() - 1].join(&',');
    let kept = if kept.is_empty() { cs("void") } else { kept };
    join(&[&prefix[..ls], &kept, &prefix[le..]])
}

fn top(body: &[char], at: usize) -> bool { cnt(&body[..at], '{') - cnt(&body[..at], '}') == 1 }

fn find_open(clean: &[char], sp: (usize, usize)) -> Option<usize> { find_ch(clean, '{', sp.0, sp.1) }

fn flatten(source: &[char], sp: (usize, usize), cursor: &[char]) -> Option<Vec<char>> {
    let clean = blank(source);
    let opening = find_open(&clean, sp)?;
    let (body, text0) = (&clean[opening..sp.1], &source[opening..sp.1]);
    let mut offsets: Vec<(Vec<char>, i128)> = vec![(cursor.to_vec(), 0)];
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    let line = rem(&format!(r"^[ \t]*({IDENT}) = ({IDENT}) \+ ({NUMBER});[ \t]*\n"));
    for f in line.find_all(body) {
        let (name, base) = (grp(body, &f, 1).unwrap(), grp(body, &f, 2).unwrap());
        let add = n0(grp(body, &f, 3).unwrap());
        let (fs, fe) = span(&f, 0);
        let base_off = offsets.iter().find(|(n, _)| n.as_slice() == base).map(|x| x.1);
        if base_off.is_none() || offsets.iter().any(|(n, _)| n.as_slice() == name) || add % 8 != 0 || !top(body, fs) { continue; }
        let ne = sx(&escape(name));
        let Some(declared) = rem(&format!(r"^[ \t]*(?:void|u8|s8|char)[ \t]*\*[ \t]*{ne};[ \t]*\n")).search(body, 0) else { continue };
        if re(&format!(r"(?<![\w.>]){ne} =(?!=)")).find_all(body).len() != 1 { continue; }
        let (ds, de) = span(&declared, 0);
        let nstart = f[2].unwrap();
        let mentions: Vec<usize> = re(&format!(r"\b{ne}\b")).find_all(body).iter().map(|c| c[0].unwrap()).collect();
        if mentions.iter().any(|&at| at < nstart && !(ds <= at && at < de)) { continue; }
        offsets.push((name.to_vec(), base_off.unwrap() + add));
        edits.push((ds, de, vec![]));
        edits.push((fs, fe, vec![]));
    }
    if offsets.len() == 1 { return None; }
    let names = offsets.iter().map(|(n, _)| sx(n)).collect::<Vec<_>>().join("|");
    let off_of = |n: &[char]| offsets.iter().find(|(m, _)| m.as_slice() == n).map(|x| x.1).unwrap_or(0);
    let mut uses: Vec<(Vec<char>, usize)> = offsets.iter().filter(|(n, _)| n.as_slice() != cursor).map(|(n, _)| (n.clone(), 2)).collect();
    let first = rem(&format!(r"^[ \t]*{IDENT} = ({names}) \+ (?:{NUMBER});"));
    for f in first.find_all(body) {
        let base = grp(body, &f, 1).unwrap();
        if let Some(u) = uses.iter_mut().find(|(n, _)| n.as_slice() == base) {
            if edits.iter().any(|(a, b, _)| *a <= f[0].unwrap() && f[0].unwrap() < *b) { u.1 += 1; }
        }
    }
    for f in re(&format!(r"M2C_FIELD\(({names}), ([\w ]+\*+), ({NUMBER})\)(?= = )")).find_all(body) {
        let base = grp(body, &f, 1).unwrap();
        if base != cursor {
            if let Some(u) = uses.iter_mut().find(|(n, _)| n.as_slice() == base) { u.1 += 1; }
            let off = n0(grp(body, &f, 3).unwrap());
            let t = format!("M2C_FIELD({}, {}, {})", sx(cursor), sx(grp(body, &f, 2).unwrap()), off_of(base) + off);
            edits.push((f[0].unwrap(), f[1].unwrap(), cs(&t)));
        }
    }
    for f in re(&format!(r"\breturn[ \t]+({names})[ \t]*\+[ \t]*({NUMBER})[ \t]*;")).find_all(body) {
        let base = grp(body, &f, 1).unwrap();
        if base != cursor {
            if let Some(u) = uses.iter_mut().find(|(n, _)| n.as_slice() == base) { u.1 += 1; }
            let add = n0(grp(body, &f, 2).unwrap());
            let t = format!("return {} + {};", sx(cursor), off_of(base) + add);
            edits.push((f[0].unwrap(), f[1].unwrap(), cs(&t)));
        }
    }
    for f in re(&format!(r"(?<=[(,])(\s*)({names})[ \t]*\+[ \t]*({NUMBER})(?=\s*[,)])")).find_all(body) {
        let base = grp(body, &f, 2).unwrap();
        if base != cursor {
            if let Some(u) = uses.iter_mut().find(|(n, _)| n.as_slice() == base) { u.1 += 1; }
            let add = n0(grp(body, &f, 3).unwrap());
            let t = format!("{} + {}", sx(cursor), off_of(base) + add);
            edits.push((f[4].unwrap(), f[1].unwrap(), cs(&t)));
        }
    }
    for (name, count) in &uses {
        if rx(&[&cs(r"\b"), &escape(name), &cs(r"\b")], 0).find_all(body).len() != *count { return None; }
    }
    edits.sort();
    let mut text = text0.to_vec();
    for (a, b, n) in edits.iter().rev() { text = join(&[&text[..(*a).min(text.len())], n, &text[(*b).min(text.len())..]]); }
    Some(join(&[&source[..opening], &in_address_order(&text, cursor), &source[sp.1..]]))
}

fn in_address_order(text: &[char], cursor: &[char]) -> Vec<char> {
    let line = format!(r"[ \t]*M2C_FIELD\({}, [\w ]+\*+, ({NUMBER})\) = ([^;\n]+);[ \t]*", sx(&escape(cursor)));
    let lines: Vec<&[char]> = text.split(|&c| c == '\n').collect();
    let matched: Vec<Option<Caps>> = lines.iter().map(|l| fullmatch(&[&cs(&line)], 0, l)).collect();
    let at: Vec<usize> = (0..lines.len()).filter(|&k| matched[k].is_some()).collect();
    if at.is_empty() { return text.to_vec(); }
    if (at[0]..*at.last().unwrap()).any(|k| !strip(lines[k]).is_empty() && !at.contains(&k)) { return text.to_vec(); }
    let run: Vec<(&Caps, &[char])> = at.iter().map(|&k| (matched[k].as_ref().unwrap(), lines[k])).collect();
    let mut keyed: Vec<(i128, usize)> = run.iter().enumerate().map(|(k, (c, whole))| (n0(grp(whole, c, 1).unwrap()), k)).collect();
    keyed.sort();
    let ordered: Vec<(&Caps, &[char])> = keyed.iter().map(|&(_, k)| run[k]).collect();
    let cast = re(r"\(\s*(?:[su](?:8|16|32)|int|unsigned|void)[ \t]*\**\s*\)");
    let called_re = re(&format!(r"\b(?!sizeof\b){IDENT}(?=\s*\()"));
    let named = re(&format!(r"\b(?!0[xX]){IDENT}"));
    let calls = |items: &[(&Caps, &[char])]| -> (BTreeMap<Vec<char>, usize>, Vec<Vec<char>>) {
        let (mut seen, mut out, mut order) = (0usize, BTreeMap::new(), vec![]);
        for (found, whole) in items {
            let value = sub(&cast, &[], grp(whole, found, 2).unwrap(), 0);
            let called = called_re.find_all(&value).len();
            if named.search(&value, 0).is_some() { out.insert(whole.to_vec(), seen); }
            seen += called;
            if called > 0 { order.push(value); }
        }
        (out, order)
    };
    if calls(&run) != calls(&ordered) { return text.to_vec(); }
    let kept: Vec<&[char]> = (0..lines.len()).filter(|k| !at.contains(k) && at[0] < *k && *k < *at.last().unwrap()).map(|k| lines[k]).collect();
    let mut all: Vec<&[char]> = lines[..at[0]].to_vec();
    all.extend(ordered.iter().map(|(_, w)| *w));
    all.extend(kept);
    all.extend(lines[at.last().unwrap() + 1..].iter().copied());
    all.join(&'\n')
}

fn handoffs(body: &[char], cursor: &[char], size: i128) -> Vec<Caps> {
    let pat = rx(&[&cs(r"(?<=[(,])\s*("), &escape(cursor), &cs(&format!(r"[ \t]*\+[ \t]*({NUMBER}))(?=\s*[,)])"))], 0);
    let call_before = re(&format!(r"\b(?!if\b|while\b|switch\b|for\b|sizeof\b|M2C_FIELD\b){IDENT}\s*\([^;{{}}]*$"));
    pat.find_all(body)
        .into_iter()
        .filter(|m| n0(grp(body, m, 2).unwrap()) == size && call_before.search(&body[..m[0].unwrap()], 0).is_some())
        .collect()
}

fn rewrite(source: &[char], clean: &[char], sp: (usize, usize), cursor: &[char], shared: bool) -> Option<Vec<char>> {
    let opening = find_open(clean, sp)?;
    let (body, mut text) = (&clean[opening..sp.1], source[opening..sp.1].to_vec());
    let st = stores(body, cursor)?;
    if st.is_empty() { return None; }
    let count = (st.len() / 2) as i128;
    let want: Vec<i128> = (0..count).flat_map(|k| [8 * k, 8 * k + 4]).collect();
    if st.keys().copied().collect::<Vec<_>>() != want { return None; }
    let order: Vec<Store> = st.values().copied().collect();
    if order.windows(2).any(|w| w[0].1 > w[1].0) { return None; }
    let ret = rx(&[&cs(r"\breturn[ \t]+"), cursor, &cs(&format!(r"[ \t]*\+[ \t]*({NUMBER})[ \t]*;"))], 0);
    let returns = ret.find_all(body);
    let ho = if returns.is_empty() { handoffs(body, cursor, 8 * count) } else { vec![] };
    if !returns.is_empty() {
        if returns.len() != re(r"\breturn\b").find_all(body).len() { return None; }
        for f in &returns {
            if n0(grp(body, f, 1).unwrap()) != 8 * count || f[0].unwrap() < order.last().unwrap().1 { return None; }
        }
    } else if ho.len() != 1 || ho[0][0].unwrap() < order.last().unwrap().1 || !top(body, ho[0][0].unwrap()) {
        return None;
    }
    if shared && (count < 2 || re(r"\b_g\b").search(body, 0).is_some()) {
        return None;
    }
    let stray = rx(&[&cs(r",[ \t]*"), cursor, &cs(r"(?=\)[ \t]*;)")], 0).find_all(body);
    if stray.iter().any(|f| f[0].unwrap() < order[0].1) { return None; }
    let used = rx(&[&cs(r"\b"), cursor, &cs(r"\b")], 0).find_all(body).len();
    if used != 2 * count as usize + returns.len() + ho.len() + stray.len() { return None; }
    let mut edits: Vec<(usize, usize, Vec<char>)> = returns.iter().map(|f| (f[0].unwrap(), f[1].unwrap(), join(&[&cs("return "), cursor, &cs(";")]))).collect();
    for f in &ho {
        edits.push((f[2].unwrap(), f[3].unwrap(), cursor.to_vec()));
    }
    let mut dropped: Vec<(Vec<char>, usize)> = vec![];
    let callee_re = re(&format!(r"({IDENT})\s*$"));
    for f in &stray {
        let (mut depth, mut commas, mut at) = (0i64, 1usize, f[0].unwrap() as isize - 1);
        while at >= 0 && !(body[at as usize] == '(' && depth == 0) {
            let c = body[at as usize];
            depth += (c == ')') as i64 - (c == '(') as i64;
            commas += (c == ',' && depth == 0) as usize;
            at -= 1;
        }
        let head = if at >= 0 { &body[..at as usize] } else { &body[..body.len().saturating_sub(1)] };
        let Some(callee) = callee_re.search(head, 0) else { return None };
        let cname = grp(head, &callee, 1).unwrap().to_vec();
        if let Some(d) = dropped.iter_mut().find(|(n, _)| *n == cname) { d.1 = commas + 1; } else { dropped.push((cname, commas + 1)); }
        edits.push((f[0].unwrap(), f[1].unwrap(), vec![]));
    }
    let mut commands: Vec<(usize, usize, Vec<char>, Vec<char>)> = vec![];
    for k in 0..count as usize {
        let (first, second) = (order[2 * k], order[2 * k + 1]);
        if !pure(sl(body, first.1, second.0), cursor)
            || (shared && k > 0 && !pure(sl(body, order[2 * k - 1].1, first.0), cursor))
        {
            return None;
        }
        let indent: Vec<char> = text[first.0..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let inner = join(&[&indent, &cs("    ")]);
        let mid_src = sl(&text, first.1, second.0);
        let mut middle: Vec<char> = vec![];
        for l in mid_src.split(|&c| c == '\n') {
            let l = strip(l);
            if !l.is_empty() { middle = join(&[&middle, &cs("\n"), &inner, l]); }
        }
        let c = sx(cursor);
        let take = if shared { "_g = " } else { "RepairGfxWords *_g = " };
        let lines = join(&[
            &inner,
            &cs(&format!("{take}(RepairGfxWords *){c};\n")),
            &inner,
            &cs(&format!("{c} = (void *)((char *){c} + 8);\n")),
            &inner,
            &cs("_g->w0 = "),
            sl(&text, first.2, first.3),
            &cs(";"),
            &middle,
            &cs("\n"),
            &inner,
            &cs("_g->w1 = (unsigned int)("),
            sl(&text, second.2, second.3),
            &cs(");\n"),
        ]);
        commands.push((first.0, second.1, indent, lines));
    }
    if shared {
        let indent = &commands[0].2;
        let mut parts = join(&[indent, &cs("{\n"), indent, &cs("    RepairGfxWords *_g;\n")]);
        for (k, (start, _, _, lines)) in commands.iter().enumerate() {
            if k > 0 {
                let between = sl(&text, commands[k - 1].1, *start);
                for l in between.split(|&c| c == '\n') {
                    let l = strip(l);
                    if !l.is_empty() {
                        parts = join(&[&parts, indent, &cs("    "), l, &cs("\n")]);
                    }
                }
            }
            parts.extend_from_slice(lines);
        }
        parts = join(&[&parts, indent, &cs("}")]);
        edits.push((commands[0].0, commands.last().unwrap().1, parts));
    } else {
        for (start, end, indent, lines) in commands {
            edits.push((start, end, join(&[&indent, &cs("{\n"), &lines, &indent, &cs("}")])));
        }
    }
    edits.sort();
    for (a, b, n) in edits.iter().rev() { text = join(&[&text[..(*a).min(text.len())], n, &text[(*b).min(text.len())..]]); }
    let mut prefix = source[..opening].to_vec();
    for (callee, arguments) in &dropped { prefix = drop_parameter(&prefix, callee, *arguments); }
    let start = if !strip(sl(&prefix, sp.0, prefix.len())).is_empty() {
        rfind_ch(&prefix, '\n', 0, sp.0 + 1).map_or(0, |x| x + 1)
    } else { sp.0 };
    if find_sub(&prefix, &cs("RepairGfxWords;"), 0).is_none() {
        prefix = join(&[&prefix[..start.min(prefix.len())], &cs(WORDS), &prefix[start.min(prefix.len())..]]);
    }
    Some(join(&[&prefix, &text, &source[sp.1..]]))
}

/// `_children`; `None`: the definition has no `{` (the Python slices with a negative index) or `int` raised.
fn children(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = find_open(&clean, sp)?;
    let r = rfind_ch(&clean, '\n', 0, 0); let _ = r;
    let nr = (0..opening.saturating_sub(name.len() - 1)).rev().find(|&i| clean[i..].starts_with(name) && i + name.len() <= opening)?;
    let head = &clean[nr..opening];
    let param = re(&format!(r"(?:void|u8|s8|char)[ \t]*\*[ \t]*({IDENT})[ \t]*(?=[,)])"));
    let mut result = vec![];
    for p in param.find_all(head) {
        let pname = grp(head, &p, 1).unwrap().to_vec();
        for (fam, shared) in [(FAMILY, false), (SHARED, true)] {
            let mut rewritten = rewrite(source, &clean, sp, &pname, shared);
            if rewritten.is_none() {
                if let Some(flat) = flatten(source, sp, &pname) {
                    let fsp = find(&flat, name)?;
                    rewritten = rewrite(&flat, &blank(&flat), fsp, &pname, shared);
                }
            }
            if let Some(rw) = rewritten { result.push((cs(fam), rw)); }
        }
    }
    Some(result)
}

/// `variants(source, name, header='')`. `None`: keep the Python (see the module comment).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    RAISED.with(|r| r.set(false));
    let out = variants_inner(source, name);
    if RAISED.with(|r| r.get()) { None } else { out }
}

fn variants_inner(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    if find(source, name).is_none() { return Some(vec![]); }
    let base = plain_fields(source, name).unwrap_or_else(|| source.to_vec());
    let result = children(&base, name)?;
    if !result.is_empty() { return Some(result); }
    let Some(expanded) = unexpanded(source, name) else { return Some(vec![]) };
    let expanded = plain_fields(&expanded, name).unwrap_or(expanded);
    let limit = count_sub(source, &cs("M2C_FIELD("));
    Some(children(&expanded, name)?.into_iter().filter(|(_, c)| count_sub(c, &cs("M2C_FIELD(")) <= limit).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "returned_gfx_cursor.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
