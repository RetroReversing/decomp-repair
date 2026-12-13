//! measured_reset_loops.py: recover a staged call argument and a shared counter across two reset loops.
//! `variants(source, name, header, rows)`: `rows` is `[(tag, target_asm, candidate_asm)]`. `Err(())`: the Python raises or
//! reads its arguments in its own way (a literal that does not fit `int`, a non-ASCII hex digit); keep the Python.
use super::integer_repair_support::{edit, integer, locals_for, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use crate::pyre::DOTALL;

const FAMILY: &str = "measured_reset_loops";

type Text = Vec<char>;

pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Result<Vec<(Text, Text)>, ()> {
    let none = Ok(vec![]);
    let part = view(source, name);
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let Some(part) = part else { return none };
    let clean = &part.clean;
    if re(r"\b(?:volatile|asm|__asm__)\b").search(clean, 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s8|s16|s32|u32)\s*;").search(header, 0).is_some()
        || context.windows(19).any(|w| w.iter().copied().eq("__repair_reset_head".chars()))
    {
        return none;
    }
    let definitions = re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*").find_all(&context);
    if definitions.len() != 1 {
        return none;
    }
    let def = &context[definitions[0][0].unwrap()..definitions[0][1].unwrap()];
    if fullmatch(
        &[&cs(r"\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*")],
        0,
        def,
    )
    .is_none()
    {
        return none;
    }
    let pattern = rx(
        &[&cs(&format!(
            r"(?P<save>{IDENT})\s*=\s*M2C_FIELD\(\s*(?P<base>{IDENT})\s*,\s*s32\s*\*\s*,\s*{NUMBER}\s*\)\s*;\s*(?P<first>{IDENT})\s*=\s*0\s*;\s*(?P<p>{IDENT})\s*=\s*(?P=base)\s*;\s*do\s*\{{\s*M2C_FIELD\(\s*(?P=p)\s*,\s*s16\s*\*\s*,\s*(?P<firstoff>{NUMBER})\s*\)\s*=\s*0\s*;\s*(?P=first)\s*\+=\s*1\s*;\s*(?P=p)\s*\+=\s*2\s*;\s*\}}\s*while\s*\(\s*(?P=first)\s*<\s*(?P<count1>{NUMBER})\s*\)\s*;\s*(?P<second>{IDENT})\s*=\s*0\s*;\s*(?P<cursorinit>(?P<q>{IDENT})\s*=\s*(?P=base)\s*;)\s*do\s*\{{\s*(?P<byte>M2C_FIELD\(\s*(?P=q)\s*,\s*s8\s*\*\s*,\s*(?P<secondoff>{NUMBER})\s*\)\s*=\s*0\s*;)\s*(?P=second)\s*\+=\s*1\s*;\s*(?P<cursorend>(?P=q)\s*=\s*(?P=base)\s*\+\s*(?P=second)\s*;)\s*\}}\s*while\s*\(\s*(?P=second)\s*<\s*(?P<count2>{NUMBER})\s*\)\s*;\s*(?P<call>{IDENT})\s*\(\s*(?P<load>M2C_FIELD\(\s*(?P=base)\s*,\s*s32\s*\*\s*,\s*(?P<loadoff>{NUMBER})\s*\))\s*,"
        ))],
        DOTALL,
    );
    let hits = finditer(&pattern, clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return none;
    }
    let hit = &hits[0];
    let g = |k: &str| group(clean, hit, pattern.names[k]).to_vec();
    let sp = |k: &str| span(hit, pattern.names[k]);
    let names: Vec<Text> = ["save", "base", "first", "p", "second", "q"].iter().map(|k| g(k)).collect();
    let mut distinct = names.clone();
    distinct.sort();
    distinct.dedup();
    let whole = slice(source, hit[0].unwrap(), hit[1].unwrap());
    if distinct.len() != names.len() || re(r"/[*/]|#").search(whole, 0).is_some() {
        return none;
    }
    let mut decls: Vec<(Text, Text)> = vec![];
    for d in locals_for(&part) {
        let (n, t) = (d.name(&part).to_vec(), d.type_(&part).to_vec());
        match decls.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => decls.push((n, t)),
        }
    }
    let decl_of = |n: &Text| decls.iter().find(|(k, _)| k == n).map(|(_, t)| t.iter().collect::<String>());
    let word = |t: &[char]| -> String { escape(t).iter().collect() };
    if decl_of(&g("save")).as_deref() != Some("s32")
        || decl_of(&g("first")).as_deref() != Some("u32")
        || decl_of(&g("second")).as_deref() != Some("u32")
        || ["base", "p", "q"].iter().any(|k| re(&format!(r"\bvoid\s*\*\s*{}\b", word(&g(k)))).find_all(clean).len() != 1)
    {
        return none;
    }
    let macros = re_m(r"^\s*#\s*define[^\n]*").find_all(&context);
    let mut checked = names.clone();
    checked.push(g("call"));
    for n in &checked {
        let r = re(&format!(r"\b{}\b", word(n)));
        for m in &macros {
            if r.search(&context[m[0].unwrap()..m[1].unwrap()], 0).is_some() {
                return none;
            }
        }
    }
    let after_cursor = slice(clean, sp("cursorend").1, part.end);
    if ["first", "q"].iter().any(|k| re(&format!(r"\b{}\b", word(&g(k)))).search(after_cursor, 0).is_some()) {
        return none;
    }
    // The second counter's last use is its loop condition; the first counter is dead there and can be reused.
    let count2_end = sp("count2").1;
    let Some(semi) = (count2_end..clean.len()).find(|&i| clean[i] == ';') else { return none };
    let loopend = semi + 1;
    let second_word = re(&format!(r"\b{}\b", word(&g("second"))));
    if second_word.search(slice(clean, loopend, part.end), 0).is_some()
        || ["save", "base", "first", "p", "second", "q"].iter().any(|k| re(&format!(r"(?&)\s*{}\b", word(&g(k)))).search(part.body(), 0).is_some())
    {
        return none;
    }
    let num = |k: &str| integer(&g(k)).ok_or(());
    let (n1, n2, off1, off2, load) = (num("count1")?, num("count2")?, num("firstoff")?, num("secondoff")?, num("loadoff")?);
    if !((1..=16).contains(&n1) && (1..=16).contains(&n2)) {
        return none;
    }
    let read = load..load + 4;
    let written = |x: i128| (off1..off1 + 2 * n1).contains(&x) || (off2..off2 + n2).contains(&x);
    if read.clone().any(written) {
        return none;
    }
    let mut diff: Vec<(Text, Text)> = vec![];
    for (_, a, b) in rows {
        let d = normalized_integer_lines(&[a.clone(), b.clone()]).ok_or(())?;
        diff.push((d[0].clone(), d[1].clone()));
    }
    let wanted = re(&format!(r"lw \$a0, {load}\(\$s[0-7]\)\Z"));
    let early: Vec<(usize, &Text)> = diff
        .iter()
        .enumerate()
        .filter(|(_, (a, b))| !a.is_empty() && b.is_empty() && wanted.match_at(a, 0).is_some_and(|m| m[1] == Some(a.len())))
        .map(|(i, (a, _))| (i, a))
        .collect();
    if early.len() != 1 || !diff.iter().enumerate().any(|(i, (a, b))| i > early[0].0 && a.is_empty() && b == early[0].1) {
        return none;
    }
    let prefix = rstrip(slice(clean, part.opening + 1, hit[0].unwrap()));
    if let Some(&last) = prefix.last() {
        if !";{}".contains(last) {
            return none;
        }
    }
    let second_start = sp("second").0;
    let mut section = slice(source, second_start, loopend).to_vec();
    let rel = |k: &str| (sp(k).0 - second_start, sp(k).1 - second_start);
    let mut edits: Vec<Edit> = vec![
        (rel("cursorinit").0, rel("cursorinit").1, vec![]),
        (rel("cursorend").0, rel("cursorend").1, vec![]),
        (rel("byte").0, rel("byte").0, cs(&format!("{} = {} + {};\n        ", g("q").iter().collect::<String>(), g("base").iter().collect::<String>(), g("second").iter().collect::<String>()))),
    ];
    edits.sort();
    for (start, end, replacement) in edits.iter().rev() {
        let mut out = slice(&section, 0, *start).to_vec();
        out.extend_from_slice(replacement);
        out.extend_from_slice(slice_from(&section, *end));
        section = out;
    }
    section = super::wave3_m_util::sub(&second_word, &g("first"), &section, 0);
    let (ls, le) = sp("load");
    let load_text = slice(source, ls, le);
    let mut head = cs("__repair_reset_head = ");
    head.extend_from_slice(load_text);
    head.extend(cs(";\n    "));
    let changes: Vec<Edit> = vec![
        (part.opening + 1, part.opening + 1, cs("\n    s32 __repair_reset_head;")),
        (hit[0].unwrap(), hit[0].unwrap(), head),
        (second_start, loopend, section),
        (ls, le, cs("__repair_reset_head")),
    ];
    Ok(vec![(cs(FAMILY), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_reset_loops.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                Err(()) => "ni".to_string(),
            })
        }
        _ => None,
    }
}
