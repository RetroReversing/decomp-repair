//! measured_storage_shapes.py: measured MIPS pointer and return-value storage repairs. `variants` is complete; it answers
//! `None` (keep the Python) wherever Python raises, including a sibling's hand-over. Siblings are the Rust twins of
//! `measured_draft_shapes`, `measured_indexed_storage`, `measured_record_layouts`, `measured_relocated_indices`,
//! `measured_relocated_lifetimes` and `measured_call_stride`. `big_endian` is the keyword-only flag, last in the dispatch arguments.
use super::csource::blank;
use super::integer_repair_support::{calls, edit, integer, view, IDENT};
use super::mips_returns::instructions;
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{fullmatch, grp, rstrip};
use super::{cs, escape};
use super::{measured_call_stride, measured_draft_shapes, measured_indexed_storage, measured_record_layouts};
use super::{measured_relocated_indices, measured_relocated_lifetimes};

type Text = Vec<char>;
type Row = (Text, Text, Text);
type R<T> = Result<T, ()>;

const REG: &str = r"\$[a-z][a-z0-9]*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const WORD: &str = r"(?:s32|u32)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn int(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

fn full(pattern: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(pattern)], 0, t)
}

fn g(t: &[char], m: &Vec<Option<usize>>, n: usize) -> Text {
    grp(t, m, n).unwrap().to_vec()
}

fn has(pattern: &str, t: &[char]) -> bool {
    re(pattern).search(t, 0).is_some()
}

fn has_m(pattern: &str, t: &[char]) -> bool {
    re_m(pattern).search(t, 0).is_some()
}

fn byte_offset_scale(source: &[char], name: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    if !(2..=4).contains(&changed.len()) {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let mut shifts: Vec<(i128, i128)> = vec![];
    for &index in changed {
        let (_, target, current) = &rows[index];
        let Some(wanted) = full(&format!(r"(sll {REG}, {REG}, )({NUMBER})"), target) else { return Ok(None) };
        let Some(actual) = full(&format!("{}({NUMBER})", esc(&g(target, &wanted, 1))), current) else { return Ok(None) };
        let pair = (int(&g(current, &actual, 1))?, int(&g(target, &wanted, 2))?);
        if !shifts.contains(&pair) {
            shifts.push(pair);
        }
    }
    if shifts.len() != 1 {
        return Ok(None);
    }
    let (old, new) = shifts[0];
    if !((1..=8).contains(&old) && (1..=8).contains(&new) && old != new) {
        return Ok(None);
    }
    let binding = re_m(&format!(r"^\s*({IDENT})\s*=\s*({IDENT})\s*\*\s*({NUMBER})\s*;"));
    let clean = &part.clean;
    let mut bindings = vec![];
    for hit in finditer(&binding, clean, part.opening + 1, part.end) {
        if int(grp(clean, &hit, 3).unwrap())? == 1i128 << old {
            bindings.push(hit);
        }
    }
    let mut indexes: Vec<Text> = vec![];
    for h in &bindings {
        let i = g(clean, h, 2);
        if !indexes.contains(&i) {
            indexes.push(i);
        }
    }
    if bindings.len() != changed.len() || indexes.len() != 1 {
        return Ok(None);
    }
    let body = part.body();
    for hit in &bindings {
        let n = esc(&g(clean, hit, 1));
        let addresses = re(&format!(r"\(\s*(?:s8|char|unsigned\s+char)\s*\*\s*\)\s*&{IDENT}\s*\+\s*{n}\s*\)")).find_all(body).len();
        if addresses == 0
            || !has(&format!(r"\bs32\s+{n}\s*;"), body)
            || re(&format!(r"\b{n}\b")).find_all(body).len() != 2 + addresses
        {
            return Ok(None);
        }
    }
    let edits: Vec<Edit> = bindings.iter().map(|h| (h[6].unwrap(), h[7].unwrap(), cs(&(1i128 << new).to_string()))).collect();
    Ok(Some(edit(source, &edits)))
}

fn pointer_advance(source: &[char], name: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    let (add, store) = (changed[0], changed[1]);
    if add < 3 || store != add + 2 || store != rows.len() - 1 || rows[add + 1].1 != cs("jr $ra") {
        return Ok(None);
    }
    let Some(advance) = full(&format!(r"addiu ({REG}), ({REG}), ({NUMBER})"), &rows[add].1) else { return Ok(None) };
    let (dest, old, step) = (g(&rows[add].1, &advance, 1), g(&rows[add].1, &advance, 2), g(&rows[add].1, &advance, 3));
    let saved = full(&format!(r"sw {}, ({NUMBER})\(({REG})\)", esc(&dest)), &rows[store].1);
    let Some(saved) = saved else { return Ok(None) };
    let slot = g(&rows[store].1, &saved, 1);
    let context = g(&rows[store].1, &saved, 2);
    let (o, sl, cx) = (st(&old), st(&slot), st(&context));
    if dest == old
        || rows[add].2 != cs(&format!("addiu {o}, {o}, {}", st(&step)))
        || rows[store].2 != cs(&format!("sw {o}, {sl}({cx})"))
        || rows[add - 1].1 != cs(&format!("lw {o}, {sl}({cx})"))
        || full(&format!(r"sw {REG}, {NUMBER}\({}\)", esc(&dest)), &rows[add - 2].1).is_none()
    {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let block = rstrip(&part.clean[part.opening + 1..part.end]).to_vec();
    let field = format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*void\s*\*\s*\*\s*,\s*({NUMBER})\s*\)");
    let update = re_m(&format!(
        r"^([ \t]*)({field})\s*=\s*\(void\s*\*\)\s*\(\s*\2\s*\+\s*({NUMBER})\s*\);\s*}}$"
    ))
    .search(&block, 0);
    let Some(update) = update else { return Ok(None) };
    // groups: 1 indent, 2 field, 3 base, 4 offset, 5 step
    if int(&g(&block, &update, 4))? != int(&slot)? || int(&g(&block, &update, 5))? != int(&step)? {
        return Ok(None);
    }
    let field_text = g(&block, &update, 2);
    let upto = &block[..update[0].unwrap()];
    let locals = finditer(&re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*{}\s*;", esc(&field_text))), upto, 0, upto.len());
    if locals.len() != 1 {
        return Ok(None);
    }
    let local = st(&g(upto, &locals[0], 1));
    let before = &block[..locals[0][0].unwrap()];
    let between = &block[locals[0][1].unwrap()..update[0].unwrap()];
    if !has(&format!(r"\bvoid\s*\*\s*{local}\s*;"), before)
        || has(&format!(r"(?&)\s*{local}\b"), &block)
        || has(&format!(r"\b{local}\s*="), between)
        || !has_m(&format!(r"^\s*M2C_FIELD\(\s*{local}\s*,[^;\n]+\)\s*="), between)
    {
        return Ok(None);
    }
    let opening = part.opening + 1;
    let step_end = update[11].unwrap();
    let Some(semi) = (step_end..block.len()).find(|&i| block[i] == ';') else { return Err(()) };
    let stop = opening + semi + 1;
    let original_field = source[opening + update[4].unwrap()..opening + update[5].unwrap()].to_vec();
    let indent = g(&block, &update, 1);
    let mut replacement = indent.clone();
    replacement.extend(cs(&format!("{local} = ")));
    replacement.extend_from_slice(&original_field);
    replacement.extend(cs(" + "));
    replacement.extend(g(&block, &update, 5));
    replacement.extend(cs(";\n"));
    replacement.extend(indent);
    replacement.extend_from_slice(&original_field);
    replacement.extend(cs(&format!(" = {local};")));
    Ok(Some(edit(source, &[(opening + update[0].unwrap(), stop, replacement)])))
}

fn cursor(source: &[char], name: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    let (zero, load, copy) = (changed[0], changed[1], changed[2]);
    let mv = full(r"move (\$a[0-3]), (\$a[0-3])", &rows[copy].1);
    let reset = &rows[zero].1;
    let Some(mv) = mv else { return Ok(None) };
    let (dest, base) = (g(&rows[copy].1, &mv, 1), g(&rows[copy].1, &mv, 2));
    if base == dest
        || load != zero + 2
        || copy != load + 1
        || full(r"move \$t[0-9], \$zero", reset).is_none()
        || rows[zero].2 != rows[copy].1
        || rows[copy].2 != *reset
    {
        return Ok(None);
    }
    let Some(read) = full(&format!(r"lw ({REG}), ({NUMBER})\({}\)", esc(&base)), &rows[load].1) else { return Ok(None) };
    let (value, offset) = (g(&rows[load].1, &read, 1), g(&rows[load].1, &read, 2));
    if rows[load].2 != cs(&format!("lw {}, {}({})", st(&value), st(&offset), st(&dest)))
        || full(&format!(r"sw {}, {NUMBER}\({REG}\)", esc(&value)), &rows[zero + 1].1).is_none()
        || !rows[copy + 1..(copy + 6).min(rows.len())]
            .iter()
            .any(|r| full(&format!(r"lw {REG}, {NUMBER}\({}\)", esc(&dest)), &r.1).is_some())
    {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let pair = re_m(&format!(
        r"^([ \t]*({IDENT})\s*=\s*({IDENT})\s*;)([ \t]*\n)([ \t]*M2C_FIELD\([^;\n]+\)\s*=\s*(?:\({WORD}\)\s*)?M2C_FIELD\(\s*\3\s*,\s*{WORD}\s*\*,\s*({NUMBER})\s*\);)"
    ));
    let clean = &part.clean;
    for m in finditer(&pair, clean, part.opening + 1, part.end) {
        let local = st(&g(clean, &m, 2));
        let prefix = &clean[part.opening + 1..m[0].unwrap()];
        let trimmed = rstrip(prefix);
        let last_ok = matches!(trimmed.last(), Some(';') | Some('{'));
        let copy_text = &clean[m[10].unwrap()..m[11].unwrap()];
        if int(&g(clean, &m, 6))? != int(&offset)?
            || !last_ok
            || !has(&format!(r"\bvoid\s*\*\s*{local}\s*;"), prefix)
            || re(&format!(r"\b{local}\b")).find_all(prefix).len() != 1
            || has(&format!(r"\b{local}\b"), copy_text)
        {
            continue;
        }
        let (bs, be, cs_, ce) = (m[2].unwrap(), m[3].unwrap(), m[10].unwrap(), m[11].unwrap());
        return Ok(Some(edit(source, &[(bs, be, source[cs_..ce].to_vec()), (cs_, ce, source[bs..be].to_vec())])));
    }
    Ok(None)
}

fn split_join(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn wide_return(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char], low: usize) -> R<Option<Text>> {
    let (target, candidate) = (&rows[low].1, &rows[low].2);
    let swapped = {
        let t = st(target);
        t.replacen("$v1,", "$v0,", 1)
    };
    if low < 5 || !target.starts_with(&cs("sw $v1, ")) || *candidate != cs(&swapped) || has(r"\bosGetTime\s*\(", &blank(header)) {
        return Ok(None);
    }
    let ops: Vec<Text> = instructions(asm).iter().map(|r| split_join(r)).collect();
    if ops.len() != rows.len() || ops[low - 5] != cs("jal osGetTime") || ops[low - 4] != cs("nop") {
        return Ok(None);
    }
    let store = format!(r"sw \$v([01]), %lo\(({IDENT})\s*\+\s*({NUMBER})\)\(\$at\)");
    let (high_slot, low_slot) = (full(&store, &ops[low - 2]), full(&store, &ops[low]));
    let (Some(h), Some(l)) = (high_slot, low_slot) else { return Ok(None) };
    if g(&ops[low - 2], &h, 1) != cs("0") || g(&ops[low], &l, 1) != cs("1") {
        return Ok(None);
    }
    let base = g(&ops[low - 2], &h, 2);
    let high_offset = int(&g(&ops[low - 2], &h, 3))?;
    let low_offset = int(&g(&ops[low], &l, 3))?;
    if g(&ops[low], &l, 2) != base || low_offset != high_offset + 4 {
        return Ok(None);
    }
    for (at, ops_at, slot) in [(low - 3, &ops[low - 2], &h), (low - 1, &ops[low], &l)] {
        let offset = st(&g(ops_at, slot, 3));
        if full(&format!(r"lui \$at, %hi\({}\s*\+\s*{offset}\)", st(&base)), &ops[at]).is_none() {
            return Ok(None);
        }
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    if calls(&part, &cs("osGetTime")).len() != 1 {
        return Ok(None);
    }
    let prototype = re_m(r"^[ \t]*(s32|M2C_UNK)\s+osGetTime\s*\(\s*\)\s*;(?=[ \t]*/\* extern \*/)").search(&source[..part.opening], 0);
    let b = st(&base);
    let region = &part.clean[part.opening + 1..part.end];
    let found = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*osGetTime\(\);\s*\n[ \t]*M2C_FIELD\(\s*&{b}\s*,\s*s32\s*\*,\s*({NUMBER})\)\s*=\s*\2;\s*\n[ \t]*M2C_FIELD\(\s*&{b}\s*,\s*u32\s*\*,\s*({NUMBER})\)\s*=\s*\(u32\)\s*\(u64\)\s*\2;"
    ))
    .search(region, 0);
    let (Some(prototype), Some(m)) = (prototype, found) else { return Ok(None) };
    if (int(&g(region, &m, 3))?, int(&g(region, &m, 4))?) != (high_offset, low_offset) {
        return Ok(None);
    }
    let local = st(&g(region, &m, 2));
    let body = part.body();
    let decl = re_m(&format!(r"^[ \t]*(?:s32|M2C_UNK)\s+{local}\s*;[ \t]*\n")).search(&body[..m[0].unwrap().min(body.len())], 0);
    let Some(decl) = decl else { return Ok(None) };
    if re(&format!(r"\b{local}\b")).find_all(body).len() != 4 {
        return Ok(None);
    }
    let opening = part.opening + 1;
    let mut replacement = g(region, &m, 1);
    replacement.extend(cs(&format!("M2C_FIELD(&{b}, long long *, {}) = osGetTime();", st(&g(region, &m, 3)))));
    Ok(Some(edit(
        source,
        &[
            (prototype[2].unwrap(), prototype[1].unwrap(), cs("long long osGetTime(void);")),
            (opening + decl[0].unwrap(), opening + decl[1].unwrap(), vec![]),
            (opening + m[0].unwrap(), opening + m[1].unwrap(), replacement),
        ],
    )))
}

/// `variants(source, name, header, rows, asm, *, big_endian)`; `rows` are `(marker, target, candidate)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char], big_endian: bool) -> Option<Vec<(Text, Text)>> {
    let changed: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.0 != cs(" ")).map(|(i, _)| i).collect();
    let choices = measured_draft_shapes::variants(source, name, header, rows, asm).ok()?;
    if !choices.is_empty() {
        return Some(choices.into_iter().map(|(f, t)| (cs(&f), t)).collect());
    }
    let choices = measured_indexed_storage::variants(source, name, header, rows, asm)?;
    if !choices.is_empty() {
        return Some(choices);
    }
    let choices = measured_record_layouts::variants(source, name, header, rows, asm)?;
    if !choices.is_empty() {
        return Some(choices);
    }
    if let Some(c) = byte_offset_scale(source, name, rows, &changed).ok()?.filter(|c| !c.is_empty()) {
        return Some(vec![(cs("measured_byte_offset_scale"), c)]);
    }
    let pairs: Vec<(Text, Text)> = rows.iter().map(|r| (r.1.clone(), r.2.clone())).collect();
    let ci: Vec<i64> = changed.iter().map(|&i| i as i64).collect();
    let choices = measured_relocated_indices::variants(source, name, header, &pairs, &ci)?;
    if !choices.is_empty() {
        return Some(choices);
    }
    let (label, candidate) = if changed.len() == 1 && big_endian {
        ("wide_sdk_return_store", wide_return(source, name, header, rows, asm, changed[0]).ok()?)
    } else if changed.len() == 2 {
        ("staged_pointer_advance", pointer_advance(source, name, rows, &changed).ok()?)
    } else if changed.len() == 3 {
        ("cursor_after_word_copy", cursor(source, name, rows, &changed).ok()?)
    } else {
        ("", None)
    };
    if let Some(c) = candidate.filter(|c| !c.is_empty()) {
        return Some(vec![(cs(label), c)]);
    }
    let triples: Vec<[Text; 3]> = rows.iter().map(|r| [r.0.clone(), r.1.clone(), r.2.clone()]).collect();
    let cs_: Vec<isize> = changed.iter().map(|&i| i as isize).collect();
    let mut out = measured_relocated_lifetimes::variants(source, name, header, &triples, asm, &cs_).ok()?;
    out.extend(measured_call_stride::variants(source, name, header, &triples, &ci).ok()?);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_storage_shapes.variants" => {
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4]), boolean(a[5]))
                .map(|v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
