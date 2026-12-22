//! stack_run_array_repairs.py: a run of m2c's stack locals (one array whose first element's address escapes) declared as that
//! array again. An offset declared twice (`s32 sp30;` in the function and again in a block, as `arm_scratch_block_locals`
//! writes it) is left out of every run: the uses are rewritten by name, which can't tell the two apart. `ni` when an offset
//! is wider than 128 bits.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, splice, Edit};
use super::wave3_m_util::{grp, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "stack_run_array";

fn size_of(t: &[char]) -> Option<i128> {
    Some(match t.iter().collect::<String>().as_str() {
        "f32" | "s32" | "u32" | "M2C_UNK" | "M2C_UNK32" => 4,
        "f64" => 8,
        "s16" | "u16" => 2,
        "s8" | "u8" => 1,
        _ => return None,
    })
}

fn hex(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(&s);
    i128::from_str_radix(s, 16).ok()
}

struct Decl { off: i128, typ: Text, size: i128, start: usize, end: usize, indent: Text, off_text: Text }

fn runs(decls: &[Decl], escaped: &BTreeSet<i128>) -> Vec<(Text, Vec<i128>)> {
    let by_off = |o: i128| decls.iter().rev().find(|d| d.off == o);
    let mut sorted: Vec<&Decl> = decls.iter().collect();
    sorted.sort_by(|a, b| (a.off, &a.typ).cmp(&(b.off, &b.typ)));
    let mut out = vec![];
    for d in sorted {
        if !escaped.contains(&d.off) { continue; }
        let mut run = vec![d.off];
        let mut nxt = d.off + d.size;
        while let Some(n) = by_off(nxt) {
            if n.size != d.size || escaped.contains(&nxt) { break; }
            run.push(nxt);
            nxt += d.size;
        }
        if run.len() >= 2 { out.push((d.typ.clone(), run)); }
    }
    out
}

fn out_param_runs(body: &[char], decls: &[Decl], taken: &[(Text, Vec<i128>)]) -> Option<Vec<(Text, Vec<i128>)>> {
    let by_off = |o: i128| decls.iter().rev().find(|d| d.off == o);
    let mut used: BTreeSet<i128> = taken.iter().flat_map(|(_, r)| r.iter().copied()).collect();
    let mut out = vec![];
    let hit_re = re(r"(?&)\s*sp[0-9A-Fa-f]+\b(?:\s*,\s*&\s*sp[0-9A-Fa-f]+\b)+");
    let sp = re(r"sp([0-9A-Fa-f]+)");
    for hit in hit_re.find_all(body) {
        let text = slice(body, hit[0].unwrap(), hit[1].unwrap());
        let mut offs: Vec<Option<i128>> = vec![];
        for m in sp.find_all(text) { offs.push(Some(hex(grp(text, &m, 1).unwrap())?)); }
        offs.push(None);
        let mut stretch: Vec<i128> = vec![];
        for off in offs {
            if let (Some(first), Some(o)) = (stretch.first().and_then(|&f| by_off(f)), off) {
                if let Some(d) = by_off(o) {
                    if !used.contains(&o) && d.size == first.size && o == stretch.last().unwrap() + first.size {
                        stretch.push(o);
                        continue;
                    }
                }
            }
            if stretch.len() >= 2 && !stretch.iter().any(|o| used.contains(o)) {
                out.push((by_off(stretch[0]).unwrap().typ.clone(), stretch.clone()));
                used.extend(stretch.iter().copied());
            }
            stretch = match off { Some(o) if by_off(o).is_some() && !used.contains(&o) => vec![o], _ => vec![] };
        }
    }
    Some(out)
}

/// `variants(source, name, asm='')`; `None`: Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    let body = slice(&clean, opening, end).to_vec();
    let decl_re = re_m(r"^([ \t]*)(f32|s32|u32|M2C_UNK|M2C_UNK32|f64|s16|u16|s8|u8)\s+sp([0-9A-Fa-f]+)\s*;[ \t]*\n");
    let mut decls: Vec<Decl> = vec![];
    for m in finditer(&decl_re, &body, 0, body.len()) {
        let typ = grp(&body, &m, 2).unwrap().to_vec();
        decls.push(Decl { off: hex(grp(&body, &m, 3).unwrap())?, size: size_of(&typ).unwrap(), typ, start: m[0].unwrap(), end: m[1].unwrap(),
                          indent: grp(&body, &m, 1).unwrap().to_vec(), off_text: grp(&body, &m, 3).unwrap().to_vec() });
    }
    if decls.len() < 2 { return Some(vec![]); }
    let mut seen: BTreeSet<i128> = BTreeSet::new();
    let twice: BTreeSet<i128> = decls.iter().map(|d| d.off).filter(|&off| !seen.insert(off)).collect();
    let mut escaped: BTreeSet<i128> = BTreeSet::new();
    for m in re(r"(?&)\s*sp([0-9A-Fa-f]+)\b").find_all(&body) { escaped.insert(hex(grp(&body, &m, 1).unwrap())?); }
    if !asm.is_empty() {
        let mut slots: BTreeSet<i128> = BTreeSet::new();
        for m in re(r"\b(?:lwc1|swc1|lw|sw)\s+\$\w+\s*,\s*(0x[0-9A-Fa-f]+)\(\$sp\)").find_all(asm) { slots.insert(hex(grp(asm, &m, 1).unwrap())?); }
        for d in &decls {
            if slots.contains(&d.off) && slots.contains(&(d.off + d.size)) && !decls.iter().any(|o| o.off == d.off - d.size) {
                escaped.insert(d.off);
            }
        }
    }
    let mut all = runs(&decls, &escaped);
    let extra = out_param_runs(&body, &decls, &all)?;
    all.extend(extra);
    all.retain(|(_, run)| !run.iter().any(|off| twice.contains(off)));
    let mut chosen_lists: Vec<Vec<(Text, Vec<i128>)>> = vec![];
    if all.len() > 1 {
        chosen_lists.push(all.clone());
        for r in &all { chosen_lists.push(vec![r.clone()]); }
    } else {
        chosen_lists.push(all.clone());
    }
    let mut result: Vec<(Text, Text)> = vec![];
    for chosen in chosen_lists {
        if chosen.is_empty() { continue; }
        let mut edits: Vec<Edit> = vec![];
        for (typ, run) in &chosen {
            let first = run[0];
            let name_of = |off: i128| -> Option<Text> { decls.iter().rev().find(|d| d.off == off).map(|d| { let mut n = cs("sp"); n.extend_from_slice(&d.off_text); n }) };
            let names_first = name_of(first).unwrap_or_default();
            let size = size_of(typ).unwrap();
            for d in &decls {
                if d.off == first {
                    let mut t = d.indent.clone();
                    t.extend_from_slice(typ);
                    t.push(' ');
                    t.extend_from_slice(&names_first);
                    t.extend(format!("[{}];\n", run.len()).chars());
                    edits.push((opening + d.start, opening + d.end, t));
                } else if run.contains(&d.off) {
                    edits.push((opening + d.start, opening + d.end, vec![]));
                }
            }
            for &off in run {
                let index = (off - first).div_euclid(size);
                let Some(nm) = name_of(off) else { return None }; // Python: KeyError
                let use_re = re(&format!(r"(?<![\w.>])((?&)\s*)?{}\b(?!\s*\[)", escape(&nm).iter().collect::<String>()));
                for u in use_re.find_all(&body) {
                    let (us, ue) = (u[0].unwrap(), u[1].unwrap());
                    let ls = (0..us).rev().find(|&i| body[i] == '\n').map_or(0, |i| i + 1);
                    if decl_re.match_at(&body, ls).is_some() && size_of(strip(&body[ls..us])).is_some() { continue; }
                    let written: Text = if u[2].is_some() {
                        if index == 0 { names_first.clone() } else { let mut w = vec!['&']; w.extend_from_slice(&names_first); w.extend(format!("[{index}]").chars()); w }
                    } else {
                        let mut w = names_first.clone();
                        w.extend(format!("[{index}]").chars());
                        w
                    };
                    edits.push((opening + us, opening + ue, written));
                }
            }
        }
        let set: BTreeSet<Edit> = edits.into_iter().collect();
        let ordered: Vec<Edit> = set.into_iter().rev().collect();
        let text = splice(source.to_vec(), &ordered);
        if text != source && !result.iter().any(|(_, t)| *t == text) { result.push((cs(FAMILY), text)); }
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_run_array_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_declared_in_two_scopes_leaves_the_other_runs() {
        let src = "void f(void)\n{\n    s32 sp30;\n    s32 sp40;\n    s32 sp44;\n    {\n        s32 sp30;\n        g(&sp30);\n    }\n    g(&sp40);\n    sp44 = sp30;\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs("")).unwrap();
        assert_eq!(out.len(), 1, "{}", out.len());
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("s32 sp40[2];") && text.contains("sp40[1] = sp30;") && !text.contains("sp30["), "{text}");
    }
}
