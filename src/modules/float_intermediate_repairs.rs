//! float_intermediate_repairs.py: bounded floating product lifetime hypotheses. `variants(source, name)` and
//! `repeated_products(source, name, rows)` (rows = `(mark, target, candidate)` triples). `None` (ni) where Python raises
//! (a stride/offset literal `integer` cannot read).
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::csource::strip;
use super::integer_repair_support::{edit, integer, refs, view, View, Decl, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, slice_from, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Out = Vec<(String, Text)>;
/// A row of the evidence table: (mark, target instruction, candidate instruction).
pub type Row = (Text, Text, Text);

const LIMIT: usize = 6;
const FLOAT: &str = r"(?:float|double|f32|f64)";
const F32_REG: &str = r"\$f\d+";
const FLOAT_LITERAL: &str = r"(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?[fF]";
const REPEATED: &str = "repeated_float_product_staging";

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn st(t: &[char]) -> String { t.iter().collect() }
fn atom() -> String { format!(r"{IDENT}(?:\s*(?:->|\.)\s*{IDENT})*") }
fn set_last(t: &[char]) -> Option<char> { rstrip(t).last().copied() }
/// `x[-1:] in ('', ';', '{', '}')`.
fn boundary(t: &[char]) -> bool { matches!(set_last(t), None | Some(';') | Some('{') | Some('}')) }
/// `x[-1:] in {';', '{', '}'}` (no empty).
fn boundary_set(t: &[char]) -> bool { matches!(set_last(t), Some(';') | Some('{') | Some('}')) }
/// `x[-1:] in ';{}'` (a string: empty counts).
fn boundary_str(t: &[char]) -> bool { boundary(t) }
fn fm(pattern: &str, t: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(pattern)], 0, t) }
fn words(t: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for m in re(IDENT).find_all(t) { let w = t[m[0].unwrap()..m[1].unwrap()].to_vec(); if !out.contains(&w) { out.push(w); } }
    out
}
fn count(pattern: &str, t: &[char]) -> usize { re(pattern).find_all(t).len() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__|goto|for|while|do)\b").search(&part.clean, 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let body = part.body();
    let decl_re = re(&format!(r"\b({FLOAT})\s+({IDENT})\s*;"));
    let declarations: Vec<Vec<Option<usize>>> = finditer(&decl_re, clean, part.opening + 1, part.end).into_iter()
        .filter(|d| boundary(slice(clean, part.opening + 1, d[0].unwrap()))).collect();
    let dname = |d: &Vec<Option<usize>>| group(clean, d, 2).to_vec();
    let dtype = |d: &Vec<Option<usize>>| group(clean, d, 1).to_vec();
    let as_decl = |d: &Vec<Option<usize>>| Decl { start: d[0].unwrap(), end: d[1].unwrap(), type_span: span(d, 1), name_span: span(d, 2) };
    let mut result: Out = vec![];
    let a = atom();
    for decl in &declarations {
        let variable = st(&dname(decl));
        if count(&format!(r"\b{FLOAT}\s+{variable}\b"), body) != 1 || re(&format!(r"(?&)\s*{variable}\b")).search(body, 0).is_some() { continue; }
        let pattern = re(&format!(r"(?<![\w.>]){variable}\s*=\s*(\(\s*{FLOAT}\s*\)\s*{a})\s*;(\s*)({a}\s*=\s*[^;{{}}]+);"));
        let decl_end = decl[1].unwrap();
        for assignment in finditer(&pattern, clean, decl_end, part.end) {
            let (a0, a1) = span(&assignment, 0);
            if !boundary_set(slice(clean, part.opening + 1, a0)) { continue; }
            let expression = group(clean, &assignment, 3);
            if re(r"\+\+|--|\?|,|\b(?:sizeof|return)\b|\b\w+\s*\(").search(expression, 0).is_some() { continue; }
            let product_re = re(&format!(r"\(\s*({a})\s*\*\s*{variable}\s*\)"));
            let Some(product) = product_re.search(expression, 0) else { continue };
            if count(&format!(r"\b{variable}\b"), expression) != 1 { continue; }
            let hits = refs(&part, &as_decl(decl));
            let covered = hits.iter().filter(|h| a0 <= h.0 && h.0 < a1).count();
            if covered != 2 || hits.iter().any(|h| h.0 >= a1) { continue; }
            let cast = group(clean, &assignment, 1).to_vec();
            let (as0, _) = span(&assignment, 3);
            let (f0, f1) = span(&product, 1);
            let factor = source[as0 + f0..as0 + f1].to_vec();
            let mut both = cast.clone();
            both.extend_from_slice(&factor);
            if re(&format!(r"\b{variable}\b")).search(&both, 0).is_some() { continue; }
            let mut choices: Vec<Text> = vec![dname(decl)];
            for d in &declarations {
                let n = dname(d);
                if n != dname(decl) && dtype(d) == dtype(decl) && d[1].unwrap() < a0
                    && re(&format!(r"(?&)\s*{}\b", esc(&n))).search(body, 0).is_none()
                    && count(&format!(r"\b{FLOAT}\s+{}\b", esc(&n)), body) == 1
                    && !refs(&part, &as_decl(d)).iter().any(|h| h.0 >= a0) {
                    choices.push(n);
                }
            }
            for temporary in choices.iter().take(3) {
                let original = &source[as0..span(&assignment, 3).1];
                let (p0, p1) = span(&product, 0);
                let mut rewritten = original[..p0].to_vec();
                rewritten.extend_from_slice(temporary);
                rewritten.extend_from_slice(&original[p1..]);
                let mut replacement = cs(&format!("{} = {} * {};", st(temporary), st(&factor), st(&cast)));
                replacement.extend_from_slice(group(clean, &assignment, 2));
                replacement.extend(rewritten);
                replacement.push(';');
                let candidate = edit(source, &[(a0, a1, replacement)]);
                let item = ("float_product_intermediate".to_string(), candidate);
                if !result.contains(&item) { result.push(item); }
                if result.len() >= LIMIT { return result; }
            }
        }
    }
    result
}

fn multiply_conversion_sites(rows: &[Row]) -> usize {
    let (mul, convert, mv) = (
        format!(r"mul\.s ({F32_REG}), ({F32_REG}), ({F32_REG})"),
        format!(r"trunc\.w\.s ({F32_REG}), ({F32_REG})"),
        format!(r"mfc1 (\$\w+), ({F32_REG})"),
    );
    let mut n = 0;
    for i in 0..rows.len().saturating_sub(2) {
        let (p, c, t) = (&rows[i], &rows[i + 1], &rows[i + 2]);
        let (Some(a), Some(b)) = (fm(&mul, &p.1), fm(&mul, &p.2)) else { continue };
        let (Some(cc), Some(d)) = (fm(&convert, &c.1), fm(&convert, &c.2)) else { continue };
        let (Some(e), Some(f)) = (fm(&mv, &t.1), fm(&mv, &t.2)) else { continue };
        let g = |m: &Vec<Option<usize>>, t: &[char], k: usize| group(t, m, k).to_vec();
        let (a1, b1) = (g(&a, &p.1, 1), g(&b, &p.2, 1));
        if a1 == g(&cc, &c.1, 2) && b1 == g(&d, &c.2, 2) && g(&cc, &c.1, 1) == g(&e, &t.1, 2) && g(&d, &c.2, 1) == g(&f, &t.2, 2)
            && g(&e, &t.1, 1) == g(&f, &t.2, 1) && a1 != b1 { n += 1; }
    }
    n
}

/// `_unused_float_locals(part, before)`: (names, sorted names mentioned once).
fn unused_float_locals(part: &View, before: usize) -> (Vec<Text>, Vec<Text>) {
    let decl = re(&format!(r"(?<=[;{{}}])\s*f32\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"));
    let region = slice(&part.clean, 0, before);
    let mut names: Vec<Text> = vec![];
    for m in decl.find_all(region) {
        if block_path(part, span(&m, 1).0) == vec![part.opening] {
            for w in words(group(region, &m, 1)) { if !names.contains(&w) { names.push(w); } }
        }
    }
    let mut unused: Vec<Text> = names.iter().filter(|n| count(&format!(r"\b{}\b", esc(n)), part.body()) == 1).cloned().collect();
    unused.sort();
    (names, unused)
}

fn array_names(part: &View) -> Vec<Text> {
    let decl = re(&format!(r"(?<=[;{{}}])\s*extern\s+f32\s+({IDENT}\s*\[\s*\](?:\s*,\s*{IDENT}\s*\[\s*\])*)\s*;"));
    let mut text = vec![';'];
    text.extend_from_slice(slice(&part.clean, 0, part.opening));
    let mut out: Vec<Text> = vec![];
    for m in decl.find_all(&text) { for w in words(group(&text, &m, 1)) { if !out.contains(&w) { out.push(w); } } }
    out
}

fn marked(rows: &[Row]) -> Vec<usize> { rows.iter().enumerate().filter(|(_, r)| r.0 != [' ']).map(|(i, _)| i).collect() }

fn swapped_product_loads(rows: &[Row]) -> R<Option<(i128, i128)>> {
    let changed = marked(rows);
    if changed.len() != 4 || changed != (changed[0]..changed[0] + 4).collect::<Vec<_>>() { return Ok(None); }
    let start = changed[0];
    let target: Vec<&Text> = rows[start..start + 4].iter().map(|r| &r.1).collect();
    let candidate: Vec<&Text> = rows[start..start + 4].iter().map(|r| &r.2).collect();
    let mut rotated = target[2..].to_vec();
    rotated.extend_from_slice(&target[..2]);
    if candidate != rotated { return Ok(None); }
    let load = format!(r"lwc1 ({F32_REG}), ({NUMBER})\((\$a[0-3])\)");
    let product = format!(r"mul\.s {F32_REG}, ({F32_REG}), {F32_REG}");
    let (Some(a), Some(b)) = (fm(&load, target[0]), fm(&load, target[2])) else { return Ok(None) };
    let (Some(x), Some(y)) = (fm(&product, target[1]), fm(&product, target[3])) else { return Ok(None) };
    let g = |m: &Vec<Option<usize>>, t: &[char], k: usize| group(t, m, k).to_vec();
    if g(&a, target[0], 1) != g(&x, target[1], 1) || g(&b, target[2], 1) != g(&y, target[3], 1) || g(&a, target[0], 3) != g(&b, target[2], 3) { return Ok(None); }
    let (Some(o1), Some(o2)) = (integer(group(target[0], &a, 2)), integer(group(target[2], &b, 2))) else { return Err(()) };
    Ok(Some((o1, o2)))
}

fn bad_body(part: &View) -> bool { re(r"\b(?:volatile|asm|__asm__|goto)\b").search(part.body(), 0).is_some() }

fn stage_subtracted_product(source: &[char], name: &[char], rows: &[Row]) -> R<Out> {
    let Some((o0, o1)) = swapped_product_loads(rows)? else { return Ok(vec![]) };
    if o0 == o1 { return Ok(vec![]); }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if bad_body(&part) { return Ok(vec![]); }
    let clean = &part.clean;
    let difference = re_m(&format!(r"^([ \t]*){IDENT} = \(({IDENT}) \* {IDENT}\) - (\(({IDENT}) \* {IDENT}\));"));
    let mut proposals: Out = vec![];
    for hit in finditer(&difference, clean, part.opening + 1, part.end) {
        let (h0, h1) = span(&hit, 0);
        if block_path(&part, h0) != vec![part.opening] || set_last(slice(clean, 0, h0)) != Some(';') { continue; }
        let (names, _) = unused_float_locals(&part, h0);
        let whole = slice(clean, h0, h1);
        if !words(whole).iter().all(|w| names.contains(w)) { continue; }
        let mut bindings: Vec<(Text, i128)> = vec![];
        for operand in [group(clean, &hit, 4), group(clean, &hit, 2)] {
            let assignments = finditer(&re(&format!(r"\b{}\s*=(?!=)", esc(operand))), clean, part.opening + 1, h0);
            if assignments.len() != 1 { break; }
            let pos = span(&assignments[0], 0).1;
            let field_re = re(&format!(r"\s*M2C_FIELD\(({IDENT}), f32 \*, ({NUMBER})\);"));
            let Some(field) = field_re.match_at(slice_from(clean, pos), 0) else { break };
            if block_path(&part, pos) != vec![part.opening] || re(&format!(r"(?&)\s*{}\b", esc(operand))).search(part.body(), 0).is_some() { break; }
            let tail = slice_from(clean, pos);
            let Some(off) = integer(group(tail, &field, 2)) else { return Err(()) };
            bindings.push((group(tail, &field, 1).to_vec(), off));
        }
        if bindings.len() != 2 || bindings[0].0 != bindings[1].0 || (bindings[0].1, bindings[1].1) != (o0, o1) { continue; }
        let temporary = fresh(source, &[], "repair_subtracted_product");
        let sub = span(&hit, 3);
        if slice(source, h0, h1) == whole {
            let indent = st(group(clean, &hit, 1));
            let subtracted = st(group(clean, &hit, 3));
            proposals.push(("staged_subtracted_float_product".to_string(), edit(source, &[
                (part.opening + 1, part.opening + 1, cs(&format!("\n    f32 {temporary};"))),
                (h0, h0, cs(&format!("{indent}{temporary} = {subtracted};\n"))),
                (sub.0, sub.1, cs(&temporary)),
            ])));
        }
    }
    Ok(if proposals.len() == 1 { proposals } else { vec![] })
}

fn stage_comparison_load(source: &[char], name: &[char], rows: &[Row]) -> R<Out> {
    let changed = marked(rows);
    if changed.len() != 2 || changed[1] != changed[0] + 1 || changed[1] + 1 >= rows.len() { return Ok(vec![]); }
    let (first, second) = (changed[0], changed[1]);
    let target = [&rows[first].1, &rows[second].1];
    if rows[first].2 != *target[1] || rows[second].2 != *target[0] { return Ok(vec![]); }
    let load = format!(r"lwc1 ({F32_REG}), ({NUMBER})?\((\$\w+)\)");
    let (Some(left), Some(right)) = (fm(&load, target[0]), fm(&load, target[1])) else { return Ok(vec![]) };
    if group(target[0], &left, 3) == group(target[1], &right, 3) { return Ok(vec![]); }
    let comparison = format!("c.lt.s {}, {}", st(group(target[0], &left, 1)), st(group(target[1], &right, 1)));
    let next = &rows[second + 1];
    if next.0 != [' '] || st(&next.1) != comparison || st(&next.2) != comparison { return Ok(vec![]); }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if bad_body(&part) { return Ok(vec![]); }
    let field = |side: &str| format!(r"M2C_FIELD\((?P<{side}_base>{IDENT}), f32 \*, (?P<{side}_offset>{NUMBER})\)");
    let pattern = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<local>{IDENT}) = {};\s*if \((?P<left>{}) < (?P=local)\) \{{", field("rhs"), field("lhs")));
    let n = &pattern.names;
    let clean = &part.clean;
    let off = |t: &[char], m: &[char]| -> R<i128> {
        if m.is_empty() { return integer(&cs("0")).ok_or(()); }
        let _ = t; integer(m).ok_or(())
    };
    let loff_t = match left.get(4).copied().flatten() { Some(_) => group(target[0], &left, 2).to_vec(), None => vec![] };
    let roff_t = match right.get(4).copied().flatten() { Some(_) => group(target[1], &right, 2).to_vec(), None => vec![] };
    let (lo, ro) = (off(&[], &loff_t)?, off(&[], &roff_t)?);
    let mut edits: Vec<Vec<(usize, usize, Text)>> = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (h0, h1) = span(&hit, 0);
        if block_path(&part, h0) != vec![part.opening] || !boundary_str(slice(clean, 0, h0)) || !(matches!(set_last(slice(clean, 0, h0)), None | Some(';') | Some('}'))) { continue; }
        let g = |k: &str| group(clean, &hit, n[k]).to_vec();
        if g("rhs_base") == g("lhs_base") { continue; }
        let (Some(a), Some(b)) = (integer(&g("lhs_offset")), integer(&g("rhs_offset"))) else { return Err(()) };
        if (a, b) != (lo, ro) { continue; }
        let (names, _) = unused_float_locals(&part, h0);
        if !names.contains(&g("local")) || slice(source, h0, h1) != slice(clean, h0, h1) { continue; }
        let temporary = fresh(source, &[], "repair_compare_left");
        let lspan = span(&hit, n["left"]);
        edits.push(vec![
            (part.opening + 1, part.opening + 1, cs(&format!("\n    f32 {temporary};"))),
            (h0, h0, cs(&format!("{}{temporary} = {};\n", st(&g("indent")), st(&g("left"))))),
            (lspan.0, lspan.1, cs(&temporary)),
        ]);
    }
    Ok(if edits.len() == 1 { vec![("staged_float_comparison_load".to_string(), edit(source, &edits[0]))] } else { vec![] })
}

fn reorder_swapped_float_locals(source: &[char], name: &[char], rows: &[Row]) -> R<Out> {
    let changed: Vec<&Row> = rows.iter().filter(|r| r.0 != [' ']).collect();
    if !(4..=12).contains(&changed.len()) || changed.iter().any(|r| r.0 != ['r']) { return Ok(vec![]); }
    let reg = re(F32_REG);
    let mut registers: Vec<Text> = vec![];
    for r in &changed {
        let tr: Vec<Text> = reg.find_all(&r.1).iter().map(|m| r.1[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let cr: Vec<Text> = reg.find_all(&r.2).iter().map(|m| r.2[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if tr.len() != cr.len() { return Ok(vec![]); }
        for (a, b) in tr.iter().zip(&cr) { if a != b { for x in [a, b] { if !registers.contains(x) { registers.push(x.clone()); } } } }
    }
    if registers.len() != 2 { return Ok(vec![]); }
    registers.sort();
    let (first, second) = (registers[0].clone(), registers[1].clone());
    for r in &changed {
        let mut o: Text = vec![];
        let mut at = 0;
        for m in reg.find_all(&r.2) {
            o.extend_from_slice(&r.2[at..m[0].unwrap()]);
            let w = &r.2[m[0].unwrap()..m[1].unwrap()];
            o.extend_from_slice(if w == &first[..] { &second } else if w == &second[..] { &first } else { w });
            at = m[1].unwrap();
        }
        o.extend_from_slice(&r.2[at..]);
        if r.1 != o { return Ok(vec![]); }
    }
    let operations: Vec<&Text> = changed.iter().map(|r| &r.1).collect();
    let arithmetic = format!(r"add\.s ({F32_REG}), {F32_REG}, {F32_REG}");
    let adds: Vec<Text> = operations.iter().filter_map(|op| fm(&arithmetic, op).map(|m| group(op, &m, 1).to_vec())).filter(|h| registers.contains(h)).collect();
    let load = format!(r"lwc1 ({F32_REG}), ({NUMBER})?\(\$a[0-3]\)");
    let loads: Vec<(Text, Option<Text>)> = operations.iter().filter_map(|op| fm(&load, op).map(|m| (group(op, &m, 1).to_vec(), if m[4].is_some() { Some(group(op, &m, 2).to_vec()) } else { None }))).collect();
    if adds.len() != 1 || loads.len() != 1 || adds[0] == loads[0].0 { return Ok(vec![]); }
    let prefix = cs(&format!("c.eq.s {}, ", st(&adds[0])));
    if !operations.iter().any(|op| op.starts_with(&prefix)) { return Ok(vec![]); }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if bad_body(&part) { return Ok(vec![]); }
    let pattern = re_m(&format!(r"^[ \t]*({IDENT}) = ([^;{{}}]+);\s*(?:(?!\b\1\b){IDENT} = 0;\s*)?if \(\1 != 0\.0f\) \{{\s*({IDENT}) = M2C_FIELD\({IDENT}, f32 \*, ({NUMBER})\);"));
    let want = match &loads[0].1 { Some(t) => integer(t).ok_or(())?, None => 0 };
    let clean = &part.clean;
    let mut edits: Vec<Vec<(usize, usize, Text)>> = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        if !group(clean, &hit, 2).contains(&'+') { continue; }
        if integer(group(clean, &hit, 4)).ok_or(())? != want { continue; }
        let mut declarations: Vec<(usize, usize, Text)> = vec![];
        for key in [1usize, 3] {
            let word = group(clean, &hit, key).to_vec();
            let decls = finditer(&re_m(&format!(r"^[ \t]*f32\s+({})\s*;", esc(&word))), clean, part.opening + 1, span(&hit, 0).0);
            if decls.len() != 1 || block_path(&part, span(&decls[0], 0).0) != vec![part.opening] { break; }
            let sp = span(&decls[0], 1);
            declarations.push((sp.0, sp.1, word));
        }
        if declarations.len() == 2 {
            let (a, b) = (&declarations[0], &declarations[1]);
            edits.push(vec![(a.0, a.1, b.2.clone()), (b.0, b.1, a.2.clone())]);
        }
    }
    Ok(if edits.len() == 1 { vec![("measured_float_declaration_swap".to_string(), edit(source, &edits[0]))] } else { vec![] })
}

fn paired_conversion_evidence(rows: &[Row]) -> bool {
    let store = format!(r"swc1 ({F32_REG}), {NUMBER}\(\$sp\)");
    let lt = format!(r"c\.lt\.s ({F32_REG}), ({F32_REG})");
    let mul = format!(r"mul\.s {F32_REG}, ({F32_REG}), ({F32_REG})");
    let trunc_re = format!(r"trunc\.w\.s ({F32_REG}), ({F32_REG})");
    let transfer_re = format!(r"mfc1 (\$\w+), ({F32_REG})");
    let g = |m: &Vec<Option<usize>>, t: &[char], k: usize| group(t, m, k).to_vec();
    let mut witnesses = 0;
    'rows: for (at, row) in rows.iter().enumerate() {
        let Some(trunc) = fm(&trunc_re, &row.2) else { continue };
        if !row.1.is_empty() || at == 0 { continue; }
        let (Some(a), Some(b)) = (fm(&store, &rows[at - 1].1), fm(&store, &rows[at - 1].2)) else { continue };
        if g(&trunc, &row.2, 2) != g(&b, &rows[at - 1].2, 1) { continue; }
        let mut before: Vec<Text> = vec![];
        let (mut cmp, mut other): (Option<Text>, Option<Text>) = (None, None);
        let mut found = false;
        for r in rows.iter().skip(at + 1).take(7) {
            if let Some(c) = fm(&lt, &r.1) {
                cmp = Some(g(&c, &r.1, 1));
                other = fm(&lt, &r.2).map(|o| g(&o, &r.2, 1));
                found = true;
                break;
            }
            if !r.1.is_empty() || r.2.is_empty() { break; }
            if r.2 != cs("nop") { before.push(r.2.clone()); }
        }
        if !found { continue; }
        let (Some(cmp), Some(converted)) = (cmp, other) else { continue };
        if before.len() != 3 || cmp != g(&a, &rows[at - 1].1, 1) { continue; }
        let Some(transfer) = fm(&transfer_re, &before[0]) else { continue };
        if g(&transfer, &before[0], 2) != g(&trunc, &row.2, 1) { continue; }
        let t1 = g(&transfer, &before[0], 1);
        if before[1] != cs(&format!("mtc1 {}, {}", st(&t1), st(&converted))) || before[2] != cs(&format!("cvt.s.w {0}, {0}", st(&converted))) { continue; }
        let mut products: Vec<(Vec<Option<usize>>, &Row, Option<Vec<Option<usize>>>)> = vec![];
        for r in rows.iter().skip(at + 1).take(21) {
            if let Some(m) = fm(&mul, &r.1) { products.push((m, r, fm(&mul, &r.2))); }
        }
        if products.len() < 3 { continue 'rows; }
        let a1 = g(&a, &rows[at - 1].1, 1);
        let expected = products.iter().take(3).all(|(m, r, _)| g(m, &r.1, 1) == a1 || g(m, &r.1, 2) == a1);
        let b1 = g(&b, &rows[at - 1].2, 1);
        let actual: Vec<Text> = products.iter().take(3).map(|(_, r, right)| right.as_ref().map_or(vec![], |m| g(m, &r.2, 1))).collect();
        if expected && actual == vec![b1.clone(), b1, converted.clone()] { witnesses += 1; }
    }
    witnesses == 1
}

fn paired_conversion(source: &[char], name: &[char], rows: &[Row]) -> Out {
    if !paired_conversion_evidence(rows) { return vec![]; }
    let Some(part) = view(source, name) else { return vec![] };
    let cast = r"(?:int|s32)";
    let shape = re_m(&format!(
        r"^[ \t]*(?P<saved>{IDENT})\s*=\s*(?P<value>{IDENT})\s*;\s*if\s*\(\s*\(\s*(?P=value)\s*>=\s*0\.0[fF]\s*\)\s*&&\s*(?P<comparison>\(\s*\(\s*\({cast}\)\s*(?P=value)\s*\)\s*<\s*(?P<bound>{IDENT})\s*\))\s*\)\s*\{{\s*(?:{IDENT}\s*=\s*[^;{{}}]*;\s*)?(?:{IDENT}\s*=\s*{IDENT}\s*-\s*\(\s*(?P=value)\s*\*\s*{IDENT}\s*\)\s*;\s*){{2}}{IDENT}\s*=\s*{IDENT}\s*-\s*\(\s*(?P<product>\(\s*\({cast}\)\s*(?P=value)\s*\))\s*\*\s*{IDENT}\s*\)\s*;"));
    let n = &shape.names;
    let clean = &part.clean;
    let mut matches: Vec<Text> = vec![];
    for m in finditer(&shape, clean, part.opening + 1, part.end) {
        let (m0, m1) = span(&m, 0);
        let (names, _) = unused_float_locals(&part, m0);
        let g = |k: &str| group(clean, &m, n[k]).to_vec();
        let (saved, value, bound) = (g("saved"), g("value"), g("bound"));
        if saved == value || saved == bound || value == bound { continue; }
        if ![&saved, &value, &bound].iter().all(|w| names.contains(w)) { continue; }
        let comparison = span(&m, n["comparison"]);
        let region = slice(clean, comparison.1, m1);
        if re(&format!(r"(?:\b{}\s*=(?!=)|\b{}\s*=(?!=))", esc(&saved), esc(&value))).search(region, 0).is_some() { continue; }
        let product = span(&m, n["product"]);
        matches.push(edit(source, &[(comparison.0, comparison.1, cs(&format!("({} < {})", st(&saved), st(&bound)))), (product.0, product.1, saved.clone())]));
    }
    if matches.len() == 1 { vec![("untruncated_float_compare_and_product".to_string(), matches.remove(0))] } else { vec![] }
}

fn interpolation() -> String {
    format!(r"\(\s*\(\s*1\.0[fF]\s*-\s*(?P<weight>{IDENT})\s*\)\s*\*\s*(?P<left>{IDENT})\s*\[\s*(?P<index>{IDENT})\s*\]\s*\+\s*(?P=weight)\s*\*\s*(?P<right>{IDENT})\s*\[\s*(?P=index)(?:\s*\+\s*1)?\s*\]\s*\)")
}

fn squash(t: &[char]) -> Text { t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect() }

/// `repeated_products(source, name, rows)`; `None` where Python raises.
pub fn repeated_products(source: &[char], name: &[char], rows: &[Row]) -> Option<Out> { run_repeated(source, name, rows).ok() }

fn run_repeated(source: &[char], name: &[char], rows: &[Row]) -> R<Out> {
    let part = view(source, name);
    let Some(part) = (if multiply_conversion_sites(rows) < 2 { None } else { part }) else {
        let a = paired_conversion(source, name, rows);
        if !a.is_empty() { return Ok(a); }
        let b = stage_subtracted_product(source, name, rows)?;
        if !b.is_empty() { return Ok(b); }
        let c = stage_comparison_load(source, name, rows)?;
        if !c.is_empty() { return Ok(c); }
        return reorder_swapped_float_locals(source, name, rows);
    };
    if re(r"\b(?:goto|for|while|do|asm|__asm__)\b").search(part.body(), 0).is_some() { return Ok(vec![]); }
    let clean = &part.clean;
    let interp = interpolation();
    let scaled = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<out>\*\s*{IDENT}|{IDENT})\s*=\s*(?P<cast>\(s32\)\s*\()?(?P<factor>{IDENT})\s*\*\s*(?P<interp>{interp})\s*\*\s*(?P<gain>{FLOAT_LITERAL})(?(cast)\s*\))\s*;"));
    let bridge = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<out>{IDENT})\s*=\s*(?P<factor>{IDENT})\s*\*\s*(?P<interp>{interp})\s*;"));
    let arrays = array_names(&part);
    let sn = &scaled.names;
    let mut groups: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    for m in finditer(&scaled, clean, part.opening + 1, part.end) {
        let (l, r) = (group(clean, &m, sn["left"]).to_vec(), group(clean, &m, sn["right"]).to_vec());
        if arrays.contains(&l) && arrays.contains(&r) && boundary_str(slice(clean, 0, span(&m, 0).0)) {
            let key = squash(group(clean, &m, sn["interp"]));
            match groups.iter_mut().find(|(k, _)| *k == key) { Some(g) => g.1.push(m), None => groups.push((key, vec![m])) }
        }
    }
    let bn = &bridge.names;
    let mut result: Out = vec![];
    for (key, sites) in &groups {
        if sites.len() != 3 { continue; }
        let (a, b, c) = (&sites[0], &sites[1], &sites[2]);
        let linked: Vec<Vec<Option<usize>>> = finditer(&bridge, clean, span(a, 0).1, span(b, 0).0).into_iter()
            .filter(|m| squash(group(clean, m, bn["interp"])) == *key && boundary_str(slice(clean, 0, span(m, 0).0))).collect();
        if linked.len() != 1 { continue; }
        let intermediate = &linked[0];
        let (names, unused) = unused_float_locals(&part, span(a, 0).0);
        let carrier = group(clean, intermediate, bn["out"]).to_vec();
        let ga = |m: &Vec<Option<usize>>, k: &str| group(clean, m, sn[k]).to_vec();
        if unused.is_empty() { continue; }
        if [ga(a, "weight"), ga(a, "factor"), carrier.clone(), ga(c, "out")].iter().any(|w| !names.contains(w)) { continue; }
        let a_cast = a[2 * sn["cast"]].is_some();
        let b_cast = b[2 * sn["cast"]].is_some();
        let c_cast = c[2 * sn["cast"]].is_some();
        let star = format!(r"\*\s*{IDENT}");
        if ga(a, "factor") != group(clean, intermediate, bn["factor"]) || ga(b, "factor") != carrier || ga(c, "factor") != carrier
            || !a_cast || !b_cast || c_cast
            || !(fm(&star, &ga(a, "out")).is_some() && fm(&star, &ga(b, "out")).is_some()) { continue; }
        let temporary = unused[0].clone();
        let mut edits: Vec<(usize, usize, Text)> = sites.iter().map(|m| (span(m, 0).0, span(m, 0).1, stage_scaled(source, m, sn, &temporary))).collect();
        let isp = span(intermediate, bn["interp"]);
        let expr = &source[isp.0..isp.1];
        let prefix = st(group(clean, intermediate, bn["indent"]));
        let ifactor = st(group(clean, intermediate, bn["factor"]));
        let isp0 = span(intermediate, 0);
        edits.push((isp0.0, isp0.1, cs(&format!("{prefix}{} = {};\n{prefix}{} = {ifactor} * {};", st(&temporary), st(expr), st(&carrier), st(&temporary)))));
        let last = final_interpolation(&part, span(c, 0).1, &carrier, &arrays);
        if edits.iter().any(|(s, e, _)| source[*s..*e] != clean[*s..*e]) { continue; }
        if let Some(l) = &last {
            if source[l.0..l.1] == clean[l.0..l.1] {
                let mut with = edits.clone();
                with.push(l.clone());
                result.push((REPEATED.to_string(), edit(source, &with)));
            }
        }
        result.push((REPEATED.to_string(), edit(source, &edits)));
    }
    result.truncate(4);
    Ok(result)
}

fn stage_scaled(source: &[char], m: &[Option<usize>], n: &std::collections::HashMap<String, usize>, temporary: &[char]) -> Text {
    let clean_group = |k: &str| span(m, n[k]);
    let indent = st(&source[clean_group("indent").0..clean_group("indent").1]);
    let product = st(&source[clean_group("factor").0..clean_group("interp").1]);
    let has_cast = m[2 * n["cast"]].is_some();
    let (cast, suffix) = if has_cast { ("(s32)(", ")") } else { ("", "") };
    let out = st(&source[clean_group("out").0..clean_group("out").1]);
    let gain = st(&source[clean_group("gain").0..clean_group("gain").1]);
    cs(&format!("{indent}{0} = {product};\n{indent}{out} = {cast}{0} * {gain}{suffix};", st(temporary)))
}

fn final_interpolation(part: &View, after: usize, carrier: &[char], arrays: &[Text]) -> Option<(usize, usize, Text)> {
    let pattern = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<out>\*\s*{IDENT})\s*=\s*\(s32\)\s*\(\s*(?P<interp>{})\s*\*\s*(?P<gain>{FLOAT_LITERAL})\s*\)\s*;\s*}}\s*$", interpolation()));
    let n = &pattern.names;
    let clean = &part.clean;
    let limited = &clean[..part.end.min(clean.len())];
    let last = pattern.search(limited, after)?;
    let g = |k: &str| group(clean, &last, n[k]).to_vec();
    if !arrays.contains(&g("left")) || !arrays.contains(&g("right")) { return None; }
    let l0 = span(&last, 0).0;
    if !boundary_str(slice(clean, 0, l0)) || re(&format!(r"(?&)\s*\(*\s*{}\b", esc(carrier))).search(part.body(), 0).is_some() { return None; }
    let interp = span(&last, n["interp"]);
    let expr = &part.source[interp.0 + 1..interp.1 - 1];
    let gain_end = span(&last, n["gain"]).1;
    let end = clean[gain_end..].iter().position(|&c| c == ';').map(|p| gain_end + p + 1)?;
    let text = cs(&format!("{}{} = {}; {} = (s32)({} * {});", st(&g("indent")), st(carrier), st(expr), st(&g("out")), st(carrier), st(&g("gain"))));
    Some((l0, end, text))
}

fn rows_from(a: &str) -> Vec<Row> {
    use super::fmt::*;
    items(a).into_iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |v: &[(String, Text)]| list(v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "float_intermediate_repairs.variants" => Some(out(&variants(&text(a[0]), &text(a[1])))),
        "float_intermediate_repairs.repeated_products" => Some(match repeated_products(&text(a[0]), &text(a[1]), &rows_from(a[2])) { Some(v) => out(&v), None => "ni".into() }),
        _ => None,
    }
}
