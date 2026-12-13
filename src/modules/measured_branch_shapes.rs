//! measured_branch_shapes.py: MIPS branch repairs where the target shows a specific live scalar or store order.
//!
//! Python's `variants(part, name, header, rows, changed)` takes a `View`; here it takes `source` and builds the `View` itself
//! (`view(source, name)`), answering `[]` when there is none (the generator's Python stand-in does the same). `rows` are the
//! `(marker, target, actual)` triples. `None` / `ni` (keep the Python): Python raises (`IndexError` on a short `rows`, a
//! negative or out-of-range changed index, an `integer` it rejects).
use super::csource::{splitlines, strip};
use super::escape;
use super::integer_repair_support::{edit, integer, locals_for, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::wave6m_util::*;

type R<T> = Result<T, ()>;
type Row = (Text, Text, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    s(&escape(t))
}

fn fm(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn row(rows: &[Row], i: usize) -> R<&Row> {
    rows.get(i).ok_or(())
}

fn int(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

fn cnt(p: &str, t: &[char]) -> usize {
    re(p).find_all(t).len()
}

/// `variants(part, name, header, rows, changed)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], changed: &[isize]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    inner(&part, name, header, rows, changed).ok()
}

fn inner(part: &View, name: &[char], header: &[char], rows: &[Row], changed: &[isize]) -> R<Vec<(String, Text)>> {
    if changed.iter().any(|&c| c < 0) {
        return Err(());
    }
    let changed: Vec<usize> = changed.iter().map(|&c| c as usize).collect();
    let single = |f: &str, c: Option<Text>| -> Vec<(String, Text)> {
        match c {
            Some(t) if !t.is_empty() => vec![(f.to_string(), t)],
            _ => vec![],
        }
    };
    if changed.len() == 1 {
        return lookup_loop_exit(part, header, rows, changed[0]);
    }
    if changed.len() == 5 {
        let c = mask_divisor(part, name, header, rows, &changed)?;
        if c.as_ref().is_some_and(|t| !t.is_empty()) {
            return Ok(single("measured_divisor_store_order", c));
        }
    }
    if changed.len() == 6 {
        let c = mode_branches(part, header, rows, &changed)?;
        if c.as_ref().is_some_and(|t| !t.is_empty()) {
            return Ok(single("measured_mode_defaults", c));
        }
    }
    if changed.len() == 3 {
        let c = branch_constant_store(part, header, rows, &changed)?;
        if c.as_ref().is_some_and(|t| !t.is_empty()) {
            return Ok(single("measured_branch_constant_store", c));
        }
    }
    Ok(vec![])
}

fn lookup_loop_exit(part: &View, header: &[char], rows: &[Row], index: usize) -> R<Vec<(String, Text)>> {
    let (target, actual) = (&row(rows, index)?.1, &row(rows, index)?.2);
    let Some(branch) = fm(&format!(r"beqz (\$\w+), ({NUMBER})"), target) else { return Ok(vec![]) };
    let reg = group(target, &branch, 1).to_vec();
    if fm(&format!(r"beqz {}, {NUMBER}", esc(&reg)), actual).is_none() {
        return Ok(vec![]);
    }
    // `previous = next(i for i in range(index - 1, max(-1, index - 10), -1) if rows[i][1] == rows[i][2] == target)`
    let low = (index as isize - 10).max(-1);
    let mut previous: Option<usize> = None;
    let mut i = index as isize - 1;
    while i > low {
        let r = row(rows, i as usize)?;
        if r.1 == r.2 && r.2 == *target {
            previous = Some(i as usize);
            break;
        }
        i -= 1;
    }
    let Some(previous) = previous else { return Ok(vec![]) };
    if previous == 0 || re(&format!(r"lhu {}, ", esc(&reg))).match_at(&row(rows, previous - 1)?.1, 0).is_none() {
        return Ok(vec![]);
    }
    let last_token: Text = actual.iter().rposition(|&c| c == ' ').map(|i| actual[i + 1..].to_vec()).ok_or(())?;
    let beq = format!(r"beq \$\w+, \$\w+, {}", esc(&last_token));
    let mut found = false;
    for k in (index + 1)..(index + 14).min(rows.len()) {
        let r = &rows[k];
        if r.1 == r.2 && fm(&beq, &r.1).is_some() {
            found = true;
            break;
        }
    }
    if !found {
        return Ok(vec![]);
    }
    let loop_re = re_m(&format!(
        r"^([ \t]*)for\s*\(\s*({IDENT})\s*=\s*0\s*;\s*\2\s*<\s*({IDENT})\s*;\s*\2\+\+\s*\)\s*\{{\s*if\s*\(\s*({IDENT}\s*\[\s*{IDENT}\s*\+\s*\2\s*\]\s*\.\s*{IDENT}\s*==\s*{IDENT})\s*\)\s*\{{\s*break\s*;\s*\}}\s*\}}"
    ));
    let hits = finditer(&loop_re, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(vec![]);
    }
    let hit = &hits[0];
    let (hs, he) = span(hit, 0);
    let clean = &part.clean;
    let n = group(clean, hit, 3).to_vec();
    let counter = s(group(clean, hit, 2));
    let indent = s(group(clean, hit, 1));
    let prefix = &clean[part.opening + 1..hs];
    let ns = s(&n);
    let guard = format!(
        r"\b{ns}\s*=\s*{IDENT}\s*\[\s*{IDENT}\s*\]\s*\.\s*{IDENT}\s*;\s*if\s*\(\s*{ns}\s*!=\s*0\s*\)\s*\{{\s*{IDENT}\s*=\s*{IDENT}\s*\[\s*{IDENT}\s*\]\s*\.\s*{IDENT}\s*;\s*$"
    );
    if re(&guard).search(prefix, 0).is_none() {
        return Ok(vec![]);
    }
    let count = |t: &[char], c: char| t.iter().filter(|&&x| x == c).count() as isize;
    if count(prefix, '{') - count(prefix, '}') != 1 {
        return Ok(vec![]);
    }
    let suffix = &clean[he..part.end.min(clean.len())];
    let tail_re = re_m(&format!(r"^([ \t]*)({IDENT}\s*\(\s*\)\s*;\s*return\s+0\s*;\s*\}})\s*$"));
    let Some(tail) = tail_re.search(suffix, 0) else { return Ok(vec![]) };
    let ts = span(&tail, 0).0;
    if count(&suffix[..ts], '}') - count(&suffix[..ts], '{') != 1 {
        return Ok(vec![]);
    }
    let both = cat(&[clean, &chars("\n"), header]);
    if re(r"\b(?:repair_lookup_exit|repair_lookup_scan|repair_lookup_found)\b").search(&both, 0).is_some() {
        return Ok(vec![]);
    }
    if re(r"/[*/]").search(&part.source[hs..he], 0).is_some() {
        return Ok(vec![]);
    }
    let (tsp, tep) = span(hit, 4);
    let test = s(&part.source[tsp..tep]);
    let replacement = format!(
        "{indent}{counter} = 0;\n{indent}if (!(unsigned short){ns}) goto repair_lookup_exit;\n{indent}repair_lookup_scan: if ({test}) goto repair_lookup_found;\n{indent}if (++{counter} < {ns}) goto repair_lookup_scan;\n{indent}repair_lookup_found: ;"
    );
    let tail_at = he + span(&tail, 2).0;
    let edits: Vec<Edit> = vec![(hs, he, chars(&replacement)), (tail_at, tail_at, chars("repair_lookup_exit: "))];
    let mut result = vec![("measured_lookup_loop_exit".to_string(), edit(&part.source, &edits))];
    if let Some(pad) = re(r"\s*(volatile\s+s32\s+(pad\w*)\s*\[\s*2\s*\]\s*;)").match_at(prefix, 0) {
        let pname = group(prefix, &pad, 2).to_vec();
        if cnt(&format!(r"(?<![\w.>]){}\b", s(&pname)), part.body()) == 1 {
            let opening = part.opening + 1;
            let (a, b) = span(&pad, 1);
            let mut more = edits.clone();
            more.push((opening + a, opening + b, chars(&format!("f64 {}[2];", s(&pname)))));
            result.push(("measured_lookup_loop_exit_aligned".to_string(), edit(&part.source, &more)));
        }
    }
    Ok(result)
}

fn branch_constant_store(part: &View, header: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    let (first, second, store) = (changed[0], changed[1], changed[2]);
    if first < 3 || second != first + 1 || store != first + 3 {
        return Ok(None);
    }
    let Some(default) = fm(&format!(r"addiu (\$v[01]), \$zero, ({NUMBER})"), &row(rows, first)?.1) else { return Ok(None) };
    let d_text = &rows[first].1;
    let register = group(d_text, &default, 1).to_vec();
    let value = group(d_text, &default, 2).to_vec();
    let r = esc(&register);
    let alternate = fm(&format!(r"addiu {r}, \$zero, ({NUMBER})"), &row(rows, second)?.1);
    let output = fm(&format!(r"(sb|sh|sw) {r}, %lo\(({IDENT})\)\(\$at\)"), &row(rows, store)?.1);
    let load = fm(&format!(r"(?:lb|lbu|lh|lhu|lw) {r}, %lo\(({IDENT})\)\({r}\)"), &row(rows, first - 2)?.1);
    let (Some(alternate), Some(output), Some(load)) = (alternate, output, load) else { return Ok(None) };
    let alt_text = group(&rows[second].1, &alternate, 1).to_vec();
    let scalar = group(&rows[first - 2].1, &load, 1).to_vec();
    let destination = group(&rows[store].1, &output, 2).to_vec();
    let b_text = &row(rows, first - 1)?.1;
    let Some(branch) = fm(&format!(r"bnez {r}, ({NUMBER})"), b_text) else { return Ok(None) };
    if int(group(b_text, &branch, 1))? != (store as i128 - 1) * 4
        || rows[first - 3].1 != chars(&format!("lui {}, %hi({})", s(&register), s(&scalar)))
        || row(rows, store - 1)?.1 != chars(&format!("lui $at, %hi({})", s(&destination)))
    {
        return Ok(None);
    }
    let other = if register == chars("$v0") { chars("$v1") } else { chars("$v0") };
    for &i in changed {
        let rr = row(rows, i)?;
        if rr.0 != ['r'] || rr.2 != replace_all(&rr.1, &register, &other) {
            return Ok(None);
        }
    }
    let (sc, ds) = (s(&scalar), s(&destination));
    let shape = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({NUMBER});\s*if\s*\(\s*{sc}\s*==\s*0\s*\)\s*\{{\s*\2\s*=\s*({NUMBER});\s*\}}\s*{ds}\s*=\s*\2;"
    ));
    let hits = finditer(&shape, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let hit = &hits[0];
    let clean = &part.clean;
    let temporary = group(clean, hit, 2).to_vec();
    let mut types: Vec<(Text, Text)> = vec![];
    for d in locals_for(part) {
        let (n, t) = (d.name(part).to_vec(), d.type_(part).to_vec());
        match types.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => types.push((n, t)),
        }
    }
    let ty = types.iter().find(|(k, _)| *k == temporary).map(|(_, t)| t.clone());
    let width: Option<u32> = ty.as_ref().and_then(|t| match s(t).as_str() {
        "s8" | "u8" => Some(8),
        "s16" | "u16" => Some(16),
        "s32" | "u32" => Some(32),
        _ => None,
    });
    let both = cat(&[header, &chars("\n"), clean]);
    let Some(width) = width else { return Ok(None) };
    if re_m(&format!(r"^\s*#\s*define\s+(?:{}|{sc}|{ds})\b", s(&temporary))).search(&both, 0).is_some() {
        return Ok(None);
    }
    let (default_t, alt_t) = (group(clean, hit, 3).to_vec(), group(clean, hit, 4).to_vec());
    let values = (int(&default_t)?, int(&alt_t)?);
    let signed = ty.as_ref().unwrap().first() == Some(&'s');
    let bound: i128 = 1 << (width - signed as u32);
    let lower = if signed { -bound } else { 0 };
    if values != (int(&value)?, int(&alt_text)?) || !(lower <= values.0 && values.0 < bound && lower <= values.1 && values.1 < bound) {
        return Ok(None);
    }
    let body = &clean[part.opening + 1..part.end.min(clean.len())];
    if cnt(&format!(r"\b{}\b", s(&temporary)), body) != 4 {
        return Ok(None);
    }
    let indent = s(group(clean, hit, 1));
    let text = format!(
        "{indent}if ({sc}) {{\n{indent}    {ds} = {};\n{indent}}} else {{\n{indent}    {ds} = {};\n{indent}}}",
        s(&default_t),
        s(&alt_t)
    );
    let (a, b) = span(hit, 0);
    Ok(Some(edit(&part.source, &[(a, b, chars(&text))])))
}

fn mask_divisor(part: &View, name: &[char], header: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    let first = changed[0];
    if first < 1 || changed != [first, first + 1, first + 3, first + 4, first + 8] {
        return Ok(None);
    }
    let (target, actual) = (&row(rows, first)?.1, &rows[first].2);
    let mask = fm(&format!(r"andi (\$a[0-3]), \1, ({NUMBER})"), target);
    let draft = fm(&format!(r"andi (\$\w+), (\$a[0-3]), ({NUMBER})"), actual);
    let before_t = &row(rows, first - 1)?.1;
    let before = fm(&format!(r"sw (\$\w+), ({NUMBER})\(\$\w+\)"), before_t);
    let (Some(mask), Some(draft), Some(before)) = (mask, draft, before) else { return Ok(None) };
    let (m1, m2) = (group(target, &mask, 1).to_vec(), group(target, &mask, 2).to_vec());
    let (d1, d2, d3) = (group(actual, &draft, 1).to_vec(), group(actual, &draft, 2).to_vec(), group(actual, &draft, 3).to_vec());
    let (b1, b2) = (group(before_t, &before, 1).to_vec(), group(before_t, &before, 2).to_vec());
    if m1 == d1 || m1 != d2 {
        return Ok(None);
    }
    if int(&m2)? != int(&d3)? || b1 != d1 {
        return Ok(None);
    }
    for (&index, opcode) in changed[1..].iter().zip(["beqz", "div", "bnez", "bne"]) {
        let (marker, want, have) = row(rows, index)?;
        if *marker != ['r'] || !want.starts_with(&chars(&format!("{opcode} "))) || *have != replace_all(want, &m1, &d1) {
            return Ok(None);
        }
    }
    let c_t = &row(rows, first + 2)?.1;
    let Some(constant) = fm(&format!(r"addiu (\$\w+), \$zero, ({NUMBER})"), c_t) else { return Ok(None) };
    let (c1, c2) = (group(c_t, &constant, 1).to_vec(), group(c_t, &constant, 2).to_vec());
    if row(rows, first + 3)?.1 != chars(&format!("div $zero, {}, {}", s(&c1), s(&m1))) {
        return Ok(None);
    }
    let sig_re = re(&format!(r"\b{}\(([^()]+)\)\s*$", esc(name)));
    let Some(signature) = sig_re.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let sig_text = group(&part.clean, &signature, 1);
    let params: Vec<Text> = sig_text.split(|&c| c == ',').map(|p| p.to_vec()).collect();
    let index = m1.last().and_then(|c| c.to_digit(10)).ok_or(())? as usize;
    let formal = if index < params.len() { fm(&format!(r"\s*s32\s+({IDENT})\s*"), &params[index]) } else { None };
    let Some(formal) = formal else { return Ok(None) };
    let parameter = s(group(&params[index], &formal, 1));
    let shape = re_m(&format!(
        r"^\s*M2C_FIELD\({IDENT},\s*(s32)\s*\*,\s*({NUMBER})\)\s*=\s*({IDENT});\s*(\3\s*=\s*{parameter}\s*&\s*({NUMBER});)\s*if\s*\(\s*(\3)\s*!=\s*0\s*\)\s*\{{\s*(M2C_FIELD\([^;\n]+\))\s*=\s*\(s32\)\s*\(\s*({NUMBER})\s*/\s*(\3)\s*\);\s*\}}\s*else\s*\{{\s*\7\s*=\s*({NUMBER});\s*\}}"
    ));
    let clean = &part.clean;
    let locals: Vec<Text> = locals_for(part).iter().map(|d| d.name(part).to_vec()).collect();
    let found = finditer(&shape, clean, part.opening + 1, part.end);
    if found.len() != 1 {
        return Ok(None);
    }
    let hit = &found[0];
    let g = |k: usize| group(clean, hit, k).to_vec();
    let local = g(3);
    let lname = s(&local);
    if !locals.contains(&local) || lname == parameter {
        return Ok(None);
    }
    if int(&g(2))? != int(&b2)? || int(&g(5))? != int(&m2)? || int(&g(8))? != int(&c2)? || int(&g(10))? != int(&c2)? {
        return Ok(None);
    }
    let word = format!(r"\b(?:{parameter}|{lname})\b");
    let end = part.end.min(clean.len());
    let body = part.body();
    if re(&word).search(&g(7), 0).is_some()
        || re(&word).search(&clean[span(hit, 0).1.min(end)..end], 0).is_some()
        || re(&format!(r"(?&)\s*{parameter}\b|\b(?:goto|asm|setjmp|longjmp)\b")).search(body, 0).is_some()
        || re_m(&format!(r"^\s*#\s*define\s+{parameter}\b")).search(&cat(&[header, &chars("\n"), clean]), 0).is_some()
    {
        return Ok(None);
    }
    let edits: Vec<Edit> = vec![
        (span(hit, 1).0, span(hit, 1).1, chars("volatile s32")),
        (span(hit, 4).0, span(hit, 4).1, chars(&format!("{parameter} &= {};", s(&g(5))))),
        (span(hit, 6).0, span(hit, 6).1, chars(&parameter)),
        (span(hit, 9).0, span(hit, 9).1, chars(&parameter)),
    ];
    Ok(Some(edit(&part.source, &edits)))
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    super::wave6m_util::replace_all(t, from, to)
}

fn mode_branches(part: &View, header: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    if rows.len() != 18 || changed != [1, 2, 4, 6, 7, 15] {
        return Ok(None);
    }
    let pick = |p: &str, i: usize| -> Option<Text> { fm(p, &rows[i].1).map(|m| group(&rows[i].1, &m, 1).to_vec()) };
    let load = pick(&format!(r"lbu \$a1, ({NUMBER})\(\$v1\)"), 1);
    let threshold = pick(&format!(r"sltiu \$v0, \$a1, ({NUMBER})"), 2);
    let low = pick(&format!(r"addiu \$v0, \$zero, ({NUMBER})"), 4);
    let special = pick(&format!(r"addiu \$v0, \$zero, ({NUMBER})"), 5);
    let high = pick(&format!(r"addiu \$v0, \$zero, ({NUMBER})"), 7);
    let output = pick(&format!(r"sw \$v0, ({NUMBER})\(\$v1\)"), 15);
    let (Some(load), Some(threshold), Some(low), Some(special), Some(high), Some(output)) = (load, threshold, low, special, high, output) else {
        return Ok(None);
    };
    if rows[3].1 != chars("bnez $v0, 0x3c") || rows[6].1 != chars("bne $a1, $v0, 0x3c") || rows[16].1 != chars("jr $ra") {
        return Ok(None);
    }
    for i in [1, 2, 6] {
        if rows[i].0 != ['r'] || rows[i].2 != replace_all(&rows[i].1, &chars("$a1"), &chars("$a2")) {
            return Ok(None);
        }
    }
    for i in [4, 7, 15] {
        if rows[i].0 != ['r'] || rows[i].2 != replace_all(&rows[i].1, &chars("$v0"), &chars("$a1")) {
            return Ok(None);
        }
    }
    let source = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ({NUMBER})\);\s*(({IDENT}) = ({NUMBER});\s*if \(\1 >= ({NUMBER})\) \{{\s*\5 = ({NUMBER});\s*if \(\1 == ({NUMBER})\) \{{\s*([^{{}}]+?return\s*;)\s*\}}\s*\}})\s*M2C_FIELD\(\2, s32 \*, ({NUMBER})\) = \5;"
    ));
    let clean = &part.clean;
    let end = part.end.min(clean.len());
    let Some(hit) = source.search(&clean[..end], part.opening + 1) else { return Ok(None) };
    let g = |k: usize| group(clean, &hit, k).to_vec();
    // offset, threshold, low, special, high, output
    let pairs = [(3, &load), (7, &threshold), (6, &low), (9, &special), (8, &high), (11, &output)];
    for (k, v) in pairs {
        if int(&g(k))? != int(v)? {
            return Ok(None);
        }
    }
    let mut locals: Vec<(Text, Text)> = vec![];
    for d in locals_for(part) {
        let (n, t) = (d.name(part).to_vec(), d.type_(part).to_vec());
        match locals.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => locals.push((n, t)),
        }
    }
    let ty = |n: &Text| locals.iter().find(|(k, _)| k == n).map(|(_, t)| s(t));
    let (result, mode, body_t) = (g(5), g(1), g(10));
    let (rs, ms) = (s(&result), s(&mode));
    if ty(&mode).as_deref() != Some("u8")
        || ty(&result).as_deref() != Some("s32")
        || re(&format!(r"\b(?:{rs}|goto|asm|if|else|switch|for|while|do)\b")).search(&body_t, 0).is_some()
        || re_m(&format!(r"^\s*#\s*define\s+(?:{rs}|{ms})\b")).search(&cat(&[header, &chars("\n"), clean]), 0).is_some()
    {
        return Ok(None);
    }
    let (bs, be) = span(&hit, 10);
    let original = &part.source[bs..be];
    let lines: Vec<Text> = splitlines(original).iter().map(|l| strip(l).to_vec()).collect();
    let body = s(&join_lines_with(&lines, "\n        "));
    let (th, lo, sp, hi) = (s(&g(7)), s(&g(6)), s(&g(9)), s(&g(8)));
    let replacement = format!(
        "if ({ms} < {th}) {{\n        {rs} = {lo};\n    }} else if ({ms} == {sp}) {{\n        {body}\n    }} else {{\n        {rs} = {hi};\n    }}"
    );
    let (a, b) = span(&hit, 4);
    Ok(Some(edit(&part.source, &[(a, b, chars(&replacement))])))
}

fn join_lines_with(lines: &[Text], sep: &str) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.extend(sep.chars());
        }
        out.extend_from_slice(l);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_branch_shapes.variants" => {
            if a.len() != 5 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let mut rows: Vec<Row> = vec![];
            for r in items(a[3]) {
                let p = items(r);
                if p.len() != 3 {
                    return Some("ni".into());
                }
                rows.push((text(p[0]), text(p[1]), text(p[2])));
            }
            let changed: Vec<isize> = items(a[4]).iter().map(|x| x.parse().unwrap()).collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &changed).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&chars(f)), super::fmt::s(t)]))))
        }
        _ => None,
    }
}
