//! measured_expression_repairs.py: expression candidates tied to an observed MIPS instruction difference.
//! Public: [`variants`]`(source, name, header, rows)` with `rows` the `(marker, target, actual)` triples. Complete (the sibling
//! `measured_branch_shapes` and `local_flow` are called through their Rust ports). `None` (`ni`) only where the Python raises
//! (an `int` it rejects or beyond `i128`, a `rows` entry that is not a triple, a flow nested deeper than the port follows).
use super::csource::blank;
use super::integer_repair_support::{edit, integer, locals_for, view, View, IDENT};
use super::local_flow::analyze_checked;
use super::measured_branch_shapes;
use super::pattern_repairs::{finditer, group, py_int, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Row = (Text, Text, Text);
/// `None`: Python raises.
type R<T> = Option<T>;

const REG: &str = r"\$\w+";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn has_m(p: &str, t: &[char]) -> bool {
    re_m(p).search(t, 0).is_some()
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn g(t: &[char], m: &Caps, k: usize) -> Option<Text> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}
fn gs(t: &[char], m: &Caps, k: usize) -> String {
    g(t, m, k).map(|x| st(&x)).unwrap_or_default()
}
/// `int(text, 0)` for `-?NUM`.
fn int_auto(t: &[char]) -> R<i128> {
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, t),
    };
    let v = int0(rest).ok()??;
    let v = i128::try_from(v).ok()?;
    Some(if neg { -v } else { v })
}
fn zero_or(t: Option<Text>) -> Text {
    t.unwrap_or_else(|| cs("0"))
}
fn blank_header_ctx(header: &[char], tail: &[char]) -> Text {
    let mut v = blank(header);
    v.push('\n');
    v.extend_from_slice(tail);
    v
}
fn hc(header: &[char], clean: &[char]) -> Text {
    let mut v = header.to_vec();
    v.push('\n');
    v.extend_from_slice(clean);
    v
}

fn sign_test(source: &[char], part: &View, rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    let n = rows.len();
    if changed != [n.wrapping_sub(1)] || n < 2 || rows[n - 2].1 != cs("jr $ra") || rows[n - 2].2 != cs("jr $ra") || rows[n - 1].1 != cs("slti $v0, $v0, 0")
        || full(r"srl \$v0, \$v0, (?:31|0x1f)", &rows[n - 1].2).is_none()
    {
        return Some(None);
    }
    let pattern = re(&format!(r"\breturn\s*\(\s*(({IDENT})\s*&\s*0[xX]80000000[uU])\s*\)\s*!=\s*0\s*;"));
    let sites = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if sites.len() != 1 {
        return Some(None);
    }
    let hit = &sites[0];
    let value = st(group(&part.clean, hit, 2));
    if !has(&format!(r"\bs32\s+{value}\s*(?=[;=])"), part.body()) {
        return Some(None);
    }
    let (a, b) = span(hit, 1);
    Some(Some(edit(source, &[(a, b, cs(&format!("{value} >> 31")))])))
}

fn field_after_advance(source: &[char], header: &[char], part: &View, rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    if changed.len() != 1 || changed[0] + 1 >= rows.len() {
        return Some(None);
    }
    let index = changed[0];
    let memory = format!(r"(lhu|lw)\s+({REG}),\s*({NUM})?\(({REG})\)");
    let (want, have) = (full(&memory, &rows[index].1), full(&memory, &rows[index].2));
    let step = full(&format!(r"addiu\s+({REG}),\s*({REG}),\s*(-?{NUM})"), &rows[index + 1].1);
    let (Some(want), Some(have), Some(step)) = (want, have, step) else { return Some(None) };
    let (wt, ht, st_) = (&rows[index].1, &rows[index].2, &rows[index + 1].1);
    if rows[index + 1].0 != cs(" ")
        || g(wt, &want, 1) != Some(cs("lhu"))
        || (g(wt, &want, 1), g(wt, &want, 2), g(wt, &want, 4)) != (g(ht, &have, 1), g(ht, &have, 2), g(ht, &have, 4))
        || g(st_, &step, 2) != g(wt, &want, 4)
    {
        return Some(None);
    }
    let advance = int_auto(&g(st_, &step, 3).unwrap())?;
    let old = integer(&zero_or(g(ht, &have, 3)))? - advance;
    let new = integer(&zero_or(g(wt, &want, 3)))? - advance;
    if advance <= 0 || old.min(new) < 0 || old == new {
        return Some(None);
    }
    let pattern = re(&format!(
        r"\b({IDENT})\s*\+=\s*({NUM})\s*;\s*if\s*\(\s*\(\s*\(\s*({IDENT})\s*\*\s*\)\s*\1\s*\)\s*->\s*(field_([0-9a-fA-F]+))\s*!=\s*0\s*\)\s*goto\s+{IDENT}\s*;"
    ));
    let context = blank_header_ctx(header, slice(&part.clean, 0, part.opening));
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let c = &part.clean;
        let off = py_int(group(c, &hit, 5), 16)?;
        if integer(group(c, &hit, 2))? * 2 != advance || off != old {
            continue;
        }
        let base = st(group(c, &hit, 1));
        if !has(&format!(r"\bextern\s+u16\s*\*\s*{base}\s*;"), &context) {
            continue;
        }
        let record = st(group(c, &hit, 3));
        let records = re(&format!(r"\btypedef\s+struct\s*{{([^{{}}]*)}}\s*{record}\s*;")).find_all(&context);
        if records.len() != 1 {
            continue;
        }
        let body = group(&context, &records[0], 1);
        let mut words: Vec<(i128, Text)> = vec![];
        for m in re(r"\bu16\s+field_([0-9a-fA-F]+)\s*;").find_all(body) {
            let o = group(body, &m, 1);
            let key = py_int(o, 16)?;
            let mut name = cs("field_");
            name.extend_from_slice(o);
            match words.iter_mut().find(|(k, _)| *k == key) {
                Some(e) => e.1 = name,
                None => words.push((key, name)),
            }
        }
        let w = |k: i128| words.iter().find(|(x, _)| *x == k).map(|(_, v)| v.clone());
        if let (Some(_), Some(nn)) = (w(old), w(new)) {
            let (a, b) = span(&hit, 4);
            return Some(Some(edit(source, &[(a, b, nn)])));
        }
    }
    Some(None)
}

fn multiply_window(rows: &[Row]) -> R<BTreeSet<i128>> {
    let mut out = BTreeSet::new();
    if rows.len() < 6 {
        return Some(out);
    }
    let pats = [
        format!(r"sll\s+({REG}),\s*({REG}),\s*(?:2|0x2)"),
        format!(r"addu\s+({REG}),\s*({REG}),\s*({REG})"),
        format!(r"(lhu|lw)\s+({REG}),\s*({NUM})?\(({REG})\)"),
        format!(r"sll\s+({REG}),\s*({REG}),\s*(?:2|0x2)"),
        format!(r"addiu\s+({REG}),\s*({REG}),\s*(-?{NUM})"),
        format!(r"addu\s+({REG}),\s*({REG}),\s*({REG})"),
    ];
    for i in 0..rows.len() - 5 {
        let window = &rows[i..i + 6];
        let target: Vec<Option<Caps>> = pats.iter().zip(window).map(|(p, r)| full(p, &r.1)).collect();
        let prior: Vec<Option<Caps>> = pats.iter().zip(window).map(|(p, r)| full(p, &r.2)).collect();
        if !target.iter().chain(prior.iter()).all(|m| m.is_some()) || window[0].0 != cs(" ") || window[1..].iter().any(|r| r.0 != cs("r")) {
            continue;
        }
        let t = |k: usize, n: usize| g(&window[k].1, target[k].as_ref().unwrap(), n);
        let p = |k: usize, n: usize| g(&window[k].2, prior[k].as_ref().unwrap(), n);
        let cond = t(2, 1) != Some(cs("lw"))
            || (t(2, 1), t(2, 3), t(2, 4)) != (p(2, 1), p(2, 3), p(2, 4))
            || (t(0, 1), t(0, 2)) != (p(0, 1), p(0, 2))
            || (t(1, 1), t(1, 2), t(1, 3)) != (t(0, 1), t(0, 1), t(0, 2))
            || (p(1, 1), p(1, 2), p(1, 3)) != (t(0, 2), t(0, 1), t(0, 2))
            || (t(3, 1), t(3, 2)) != (t(0, 1), t(0, 1))
            || (p(3, 1), p(3, 2)) != (t(0, 2), t(0, 2))
            || (t(4, 1), t(4, 2), t(4, 3)) != (t(0, 1), t(0, 1), p(4, 3))
            || (t(5, 1), t(5, 2), t(5, 3)) != (t(2, 2), t(2, 2), t(0, 1));
        if cond {
            continue;
        }
        let literal = int_auto(&t(4, 3).unwrap())?;
        if (-32768..0).contains(&literal) {
            out.insert(-literal);
        }
    }
    Some(out)
}

fn bounded_scale(source: &[char], part: &View, rows: &[Row]) -> R<Option<Text>> {
    let biases = multiply_window(rows)?;
    if biases.is_empty() {
        return Some(None);
    }
    let c = &part.clean;
    let pattern = re(&format!(
        r"\bs32\s+({IDENT})\s*=\s*(({IDENT})\s*\*\s*5)\s*;\s*s32\s+{IDENT}\s*=\s*M2C_FIELD\([^;]+\)\s*;\s*\1\s*=\s*(\(\s*\1\s*<<\s*2\s*\))\s*-\s*({NUM})\s*;"
    ));
    for hit in finditer(&pattern, c, part.opening + 1, part.end) {
        let value = st(group(c, &hit, 3));
        let writes: Vec<String> = re(&format!(r"\b{value}\s*(?:=(?!=)\s*([^;]+)|[+\-*/%&|^]=|\+\+|--)"))
            .find_all(part.body())
            .iter()
            .map(|m| gs(part.body(), m, 1))
            .collect();
        if !biases.contains(&integer(group(c, &hit, 5))?) || writes.len() != 1 {
            continue;
        }
        let decls = re(&format!(r"\bs32\s+{value}\s*;")).find_all(part.body()).len();
        let w: Text = strip(&cs(&writes[0])).to_vec();
        if decls == 1
            && full(&format!(r"{IDENT}\s*&\s*(?:0[xX][fF]{{4}}|65535)"), &w).is_some()
            && !has(&format!(r"(?&)\s*{value}\b"), part.body())
        {
            let (a, b) = span(&hit, 2);
            let (sa, sb) = span(&hit, 4);
            let acc = group(c, &hit, 1).to_vec();
            return Some(Some(edit(source, &[(a, b, cs(&format!("(({value} << 2) + {value}) << 2"))), (sa, sb, acc)])));
        }
    }
    Some(None)
}

fn staged_negation(source: &[char], part: &View, rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    if changed.len() != 2 {
        return Some(None);
    }
    let (i, j) = (changed[0], changed[1]);
    let (old, new) = (&rows[i], &rows[j]);
    let neg = full(&format!(r"neg\.s\s+({REG}),\s*{REG}"), &new.1);
    if j < i + 4 || j - i != 4 || j + 1 >= rows.len() {
        return Some(None);
    }
    let Some(neg) = neg else { return Some(None) };
    if !old.1.is_empty() || old.2 != new.1 || !new.2.is_empty() {
        return Some(None);
    }
    let cvt = full(&format!(r"cvt\.s\.w\s+({REG}),\s*\1"), &rows[j - 1].1);
    let Some(cvt) = cvt else { return Some(None) };
    let (c1, n1) = (st(&g(&rows[j - 1].1, &cvt, 1).unwrap()), st(&g(&new.1, &neg, 1).unwrap()));
    if rows[j - 1].0 != cs(" ") || rows[j + 1].0 != cs(" ") || rows[j + 1].1 != cs(&format!("c.lt.s {c1}, {n1}")) {
        return Some(None);
    }
    let pattern = re(&format!(
        r"\b({IDENT})\s*=\s*-\s*({IDENT})\s*;\s*if\s*\(\s*\(\s*({IDENT})\s*=\s*(\(\s*f32\s*\)\s*\(\s*({IDENT})\s*>>\s*1\s*\))\s*\)\s*<\s*\1\s*\)"
    ));
    let c = &part.clean;
    for hit in finditer(&pattern, c, part.opening + 1, part.end) {
        let names: Vec<Text> = [1usize, 2, 3, 5].iter().map(|k| group(c, &hit, *k).to_vec()).collect();
        let distinct: BTreeSet<&Text> = names.iter().collect();
        let alt = names.iter().map(|n| st(n)).collect::<Vec<_>>().join("|");
        if distinct.len() != 4
            || has(&format!(r"\bvolatile\s+(?:f32|s32)\s+(?:{alt})\b"), c)
            || !has(&format!(r"\bs32\s+{}\s*;", st(&names[3])), part.body())
            || !names[..3].iter().all(|n| has(&format!(r"\bf32\s+{}\s*(?=[,);])", st(n)), slice(c, 0, hit[0].unwrap())))
        {
            continue;
        }
        let (hs, he) = span(&hit, 0);
        let text = format!(
            "do {{ {} = {}; }} while (0);\n{} = -{};\nif ({} < {})",
            st(&names[2]),
            st(group(c, &hit, 4)),
            st(&names[0]),
            st(&names[1]),
            st(&names[2]),
            st(&names[0])
        );
        return Some(Some(edit(source, &[(hs, he, cs(&text))])));
    }
    Some(None)
}

fn byte_lane_merge(part: &View, header: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    if changed.len() != 1 {
        return Some(None);
    }
    let row = changed[0];
    if rows[row].0 != cs("r") || row < 5 || row + 2 >= rows.len() {
        return Some(None);
    }
    let Some(op) = full(&format!(r"or ({REG}), \1, ({REG})"), &rows[row].1) else { return Some(None) };
    let (o1, o2) = (g(&rows[row].1, &op, 1).unwrap(), g(&rows[row].1, &op, 2).unwrap());
    let (byte, flag) = (esc(&o1), esc(&o2));
    let Some(have) = full(&format!(r"or ({REG}), \1, {flag}"), &rows[row].2) else { return Some(None) };
    let h1 = g(&rows[row].2, &have, 1).unwrap();
    if h1 == o1 {
        return Some(None);
    }
    let result = esc(&h1);
    let window: Vec<&Text> = rows[row - 5..row + 3].iter().map(|r| &r.1).collect();
    let (h1s, o1s) = (st(&h1), st(&o1));
    let store = full(&format!(r"sw {result}, ({NUM})\({REG}\)"), window[7]);
    if !(re(&format!(r"lbu {byte}, ")).match_at(window[0], 0).is_some()
        && *window[1] == cs(&format!("nor {h1s}, $zero, {o1s}"))
        && full(&format!(r"andi {result}, {result}, (?:255|0xff)"), window[2]).is_some()
        && full(&format!(r"sll {result}, {result}, (?:16|0x10)"), window[3]).is_some()
        && full(&format!(r"lui {flag}, (?:65280|0xff00)"), window[4]).is_some()
        && *window[6] == cs(&format!("or {h1s}, {h1s}, {o1s}"))
        && store.is_some())
    {
        return Some(None);
    }
    let store = store.unwrap();
    let fresh = "__repair_inverted_byte";
    let hay: Text = part.source.iter().chain(header.iter()).copied().collect();
    if super::pattern_repairs::contains(&hay, fresh) || has(r"\b(?:asm|__asm__|volatile)\b", part.body()) {
        return Some(None);
    }
    let c = &part.clean;
    let pattern = re_m(&format!(
        r"^([ \t]*)(M2C_FIELD\({IDENT}, s32 \*, ({NUM})\)) = \(s32\) \(\(\(~({IDENT}) & (?:0x[fF]{{2}}|255)\) << (?:0x10|16)\) \| \(\4 \| 0[xX][fF]{{2}}000000\)\);"
    ));
    let sites = finditer(&pattern, c, part.opening + 1, part.end);
    if sites.len() != 1 {
        return Some(None);
    }
    let hit = &sites[0];
    if integer(group(c, hit, 3))? != integer(&g(window[7], &store, 1).unwrap())? {
        return Some(None);
    }
    let (name, indent) = (st(group(c, hit, 4)), st(group(c, hit, 1)));
    let start = part.opening + 1;
    let before = slice(c, start, hit[0].unwrap());
    let declaration = re_m(&format!(r"^[ \t]*(u8)\s+{name};")).search(before, 0);
    let initial = re_m(&format!(r"^[ \t]*{name}\s*=\s*(\*\([^;\n]+\));")).search(before, 0);
    let (Some(declaration), Some(initial)) = (declaration, initial) else { return Some(None) };
    if declaration[0].unwrap() >= initial[0].unwrap() || re(&format!(r"\b{name}\b")).find_all(part.body()).len() != 4 {
        return Some(None);
    }
    let (a, b) = span(&initial, 1);
    let (da, db) = span(&declaration, 1);
    let local_end = start + declaration[1].unwrap();
    let original = st(slice(&part.source, start + a, start + b));
    let dst = st(group(c, hit, 2));
    let replacement = format!("{indent}{fresh} = (~{name} & 0xFF) << 16;\n{indent}{name} |= 0xFF000000;\n{indent}{dst} = {fresh} | {name};");
    let edits: Vec<Edit> = vec![
        (start + da, start + db, cs("u32")),
        (local_end, local_end, cs(&format!("\n{indent}u32 {fresh};"))),
        (start + a, start + b, cs(&format!("(u8) {original}"))),
        (hit[0].unwrap(), hit[1].unwrap(), cs(&replacement)),
    ];
    Some(Some(edit(&part.source, &edits)))
}

fn row_side(r: &Row, side: usize) -> &Text {
    if side == 1 { &r.1 } else { &r.2 }
}

fn branch_field_common_store(rows: &[Row], changed: &[usize]) -> R<Option<(i128, i128)>> {
    let first = changed[0];
    let mut expect = vec![first];
    expect.extend(first + 3..first + 7);
    if changed != expect.as_slice() || changed.iter().any(|i| rows[*i].0 != cs("r")) {
        return Some(None);
    }
    let mut target: Vec<(i128, i128, Text)> = vec![];
    for side in [1usize, 2] {
        let mut block: Vec<&Text> = vec![];
        for at in first..first + 7 {
            block.push(row_side(rows.get(at)?, side));
        }
        let bits = full(&format!(r"addiu ({REG}), \$zero, -({NUM})"), block[0]);
        let read = full(&format!(r"lw ({REG}), ({NUM})?\(({REG})\)"), block[1]);
        let (Some(bits), Some(read)) = (bits, read) else { return Some(None) };
        if !block[2].starts_with(&cs("j ")) {
            return Some(None);
        }
        let (set_, clear, merge, store) = (block[3], block[4], block[5], block[6]);
        let (r1, r2, r3) = (g(block[1], &read, 1).unwrap(), g(block[1], &read, 2), g(block[1], &read, 3).unwrap());
        let update = full(&format!(r"ori ({REG}), {}, ({NUM})", esc(&r1)), set_);
        let Some(update) = update else { return Some(None) };
        let (u1, u2) = (g(set_, &update, 1).unwrap(), g(set_, &update, 2).unwrap());
        let b1 = g(block[0], &bits, 1).unwrap();
        if u1 == b1 || [cs("$sp"), cs("$fp"), cs("$s8")].contains(&r3) {
            return Some(None);
        }
        let off = r2.clone().unwrap_or_default();
        let (u1s, offs, bases, b1s) = (st(&u1), st(&off), st(&r3), st(&b1));
        if *clear != cs(&format!("lw {u1s}, {offs}({bases})"))
            || *merge != cs(&format!("and {u1s}, {u1s}, {b1s}"))
            || full(&format!(r"sw {}, {}\({}\)", esc(&u1), esc(&off), esc(&r3)), store).is_none()
        {
            return Some(None);
        }
        let mask = integer(&u2)?;
        if !(0 < mask && mask <= 0xffff) || integer(&g(block[0], &bits, 2).unwrap())? != mask + 1 {
            return Some(None);
        }
        target.push((integer(&zero_or(r2))?, mask, r3));
    }
    Some(if target[0] == target[1] { Some((target[0].0, target[0].1)) } else { None })
}

fn branch_field_evidence(rows: &[Row], changed: &[usize]) -> R<Option<(i128, i128)>> {
    if changed.len() == 5 {
        return branch_field_common_store(rows, changed);
    }
    if changed.len() != 3 {
        return Some(None);
    }
    let (first, second, merge) = (changed[0], changed[1], changed[2]);
    if second != first + 1 || merge != first + 3 || merge + 3 >= rows.len() {
        return Some(None);
    }
    if changed.iter().any(|i| rows[*i].0 != cs("r")) || !rows[merge - 1].1.starts_with(&cs("j ")) {
        return Some(None);
    }
    let (mut offset, mut mask): (Option<i128>, Option<i128>) = (None, None);
    for side in [1usize, 2] {
        let mut pair = [row_side(&rows[first], side), row_side(&rows[second], side)];
        pair.sort();
        let (mask_op, load_op) = (pair[0], pair[1]);
        let bits = full(&format!(r"addiu ({REG}), \$zero, -({NUM})"), mask_op);
        let field = full(&format!(r"lw ({REG}), ({NUM})?\(({REG})\)"), load_op);
        let mix = full(&format!(r"and ({REG}), ({REG}), ({REG})"), row_side(&rows[merge], side));
        let (Some(bits), Some(field), Some(mix)) = (bits, field, mix) else { return Some(None) };
        let mrow = row_side(&rows[merge], side);
        let (m2, m3) = (g(mrow, &mix, 2).unwrap(), g(mrow, &mix, 3).unwrap());
        let (b1, f1) = (g(mask_op, &bits, 1).unwrap(), g(load_op, &field, 1).unwrap());
        let set: BTreeSet<&Text> = [&m2, &m3].into_iter().collect();
        let set2: BTreeSet<&Text> = [&b1, &f1].into_iter().collect();
        if set != set2 || b1 == f1 {
            return Some(None);
        }
        let (result, base) = (g(mrow, &mix, 1).unwrap(), g(load_op, &field, 3).unwrap());
        let observed_offset = integer(&zero_or(g(load_op, &field, 2)))?;
        let observed_mask = integer(&g(mask_op, &bits, 2).unwrap())? - 1;
        if side == 1 {
            offset = Some(observed_offset);
            mask = Some(observed_mask);
        } else if (offset, mask) != (Some(observed_offset), Some(observed_mask)) {
            return Some(None);
        }
        let m = mask.unwrap();
        if [cs("$sp"), cs("$fp"), cs("$s8")].contains(&base) || !(0 < m && m <= 0xffff) {
            return Some(None);
        }
        let again = full(&format!(r"lw {}, ({NUM})?\({}\)", esc(&result), esc(&base)), row_side(&rows[merge + 1], side));
        let set_bit = full(&format!(r"ori {}, {}, ({NUM})", esc(&result), esc(&result)), row_side(&rows[merge + 2], side));
        let mut store_row = merge + 3;
        if *row_side(&rows[store_row], side) == cs("jr $ra") {
            store_row += 1;
        }
        if store_row >= rows.len() {
            return Some(None);
        }
        let store = full(&format!(r"sw {}, ({NUM})?\({}\)", esc(&result), esc(&base)), row_side(&rows[store_row], side));
        let (Some(again), Some(set_bit), Some(store)) = (again, set_bit, store) else { return Some(None) };
        let o = offset.unwrap();
        if integer(&zero_or(g(row_side(&rows[merge + 1], side), &again, 1)))? != o
            || integer(&zero_or(g(row_side(&rows[store_row], side), &store, 1)))? != o
            || integer(&g(row_side(&rows[merge + 2], side), &set_bit, 1).unwrap())? != m
        {
            return Some(None);
        }
    }
    Some(Some((offset.unwrap(), mask.unwrap())))
}

fn branch_field_update(part: &View, name: &[char], header: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    let Some((offset, mask)) = branch_field_evidence(rows, changed)? else { return Some(None) };
    if !super::pattern_repairs::contains(part.body(), "M2C_FIELD") {
        return Some(None);
    }
    if has(&format!(r"\b(?:volatile|goto|asm|__asm__|setjmp|longjmp)\b|\b{IDENT}\s*:(?!:)"), part.body()) {
        return Some(None);
    }
    let c = &part.clean;
    let pattern = re_m(&format!(
        r"^[ \t]*(({IDENT}) = (M2C_FIELD\(({IDENT}), (?:s32|u32) \*, ({NUM})\)) (& ~|\| )({NUM});)\s*}}\s*else\s*{{\s*(\2 = \3 (& ~|\| )({NUM});)\s*}}(\n[ \t]*\3 = \2;)"
    ));
    let matches = finditer(&pattern, c, part.opening + 1, part.end);
    if matches.len() != 1 {
        return Some(None);
    }
    let hit = &matches[0];
    let (op, other_op) = (group(c, hit, 6).to_vec(), group(c, hit, 9).to_vec());
    if integer(group(c, hit, 5))? != offset || integer(group(c, hit, 7))? != mask || integer(group(c, hit, 10))? != mask || op == other_op {
        return Some(None);
    }
    let (temp, base) = (st(group(c, hit, 2)), st(group(c, hit, 4)));
    if has_m(&format!(r"^\s*#\s*define\s+(?:{temp}|{base})\b"), &hc(header, c)) {
        return Some(None);
    }
    let uses = re(&format!(r"\b{temp}\b")).find_all(part.body());
    let decls = re_m(&format!(r"^[ \t]*(?:s32|u32)\s+{temp}\s*;[ \t]*\n")).find_all(slice(c, 0, hit[0].unwrap()));
    if decls.len() != 1 || decls[0][0].unwrap() < part.opening {
        return Some(None);
    }
    let mut changes: Vec<Edit> = vec![(span(hit, 11).0, span(hit, 11).1, vec![])];
    if uses.len() == 4 {
        changes.push((decls[0][0].unwrap(), decls[0][1].unwrap(), vec![]));
    } else {
        let all = locals_for(part);
        let declaration = all.iter().find(|d| d.name(part) == cs(&temp).as_slice()).cloned();
        let flow = match &declaration {
            Some(d) => analyze_checked(&part.source, name, Some(&[d.clone()]), false).ok()?,
            None => None,
        };
        let field = group(c, hit, 3);
        let at = span(hit, 11).1 - (field.len() + " = ".len() + temp.chars().count() + 1);
        let join = flow.as_ref().and_then(|f| f.at(at));
        let (Some(flow), Some(join)) = (flow.as_ref(), join) else { return Some(None) };
        if join.successors.iter().any(|i| flow.nodes[*i].live.contains(&cs(&temp))) {
            return Some(None);
        }
    }
    for (grp, opg, number) in [(1usize, 6usize, 7usize), (8, 9, 10)] {
        let operator = if group(c, hit, opg) == cs("& ~").as_slice() { "&= ~" } else { "|= " };
        let (a, b) = span(hit, grp);
        changes.push((a, b, cs(&format!("{} {operator}{};", st(group(c, hit, 3)), st(group(c, hit, number))))));
    }
    Some(Some(edit(&part.source, &changes)))
}

fn inline_rounded_shift(part: &View, header: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    if changed.len() != 2 {
        return Some(None);
    }
    let (first, second) = (changed[0], changed[1]);
    if first < 4 || second != first + 4 {
        return Some(None);
    }
    let (early, late) = (&rows[first], &rows[second]);
    if early.0 != cs("o") || !early.1.is_empty() || early.2 != late.1 || late.0 != cs("o") || !late.2.is_empty() || !late.1.starts_with(&cs("neg.s ")) {
        return Some(None);
    }
    let (branch, negative, positive, shift) = (&rows[first - 4].1, &rows[first - 3].1, &rows[first - 2].1, &rows[first - 1].1);
    let Some(ir) = full(&format!(r"bltzl ({REG}), {NUM}"), branch) else { return Some(None) };
    let reg = st(&g(branch, &ir, 1).unwrap());
    if *negative != cs(&format!("addiu {reg}, {reg}, -1")) || *positive != cs(&format!("addiu {reg}, {reg}, 1")) || *shift != cs(&format!("sra {reg}, {reg}, 1")) {
        return Some(None);
    }
    let Some(transfer) = full(&format!(r"mtc1 {}, (\$f\d+)", esc(&cs(&reg))), &rows[first + 1].1) else { return Some(None) };
    let t1 = st(&g(&rows[first + 1].1, &transfer, 1).unwrap());
    if rows[first + 2].1 != cs("nop") || rows[first + 3].1 != cs(&format!("cvt.s.w {t1}, {t1}")) {
        return Some(None);
    }
    let c = &part.clean;
    let shape = re(&format!(
        r"\bif\s*\(\s*({IDENT})\s*>=\s*0\s*\)\s*{{\s*({IDENT})\s*=\s*\1\s*\+\s*1\s*;\s*}}\s*else\s*{{\s*\2\s*=\s*\1\s*-\s*1\s*;\s*}}\s*({IDENT})\s*=\s*\(\s*(f32|float)\s*\)\s*\(\s*\2\s*>>\s*1\s*\)\s*;"
    ));
    let hits = finditer(&shape, c, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Some(None);
    }
    let hit = &hits[0];
    let (value, temp, result) = (group(c, hit, 1).to_vec(), group(c, hit, 2).to_vec(), group(c, hit, 3).to_vec());
    let locals = locals_for(part);
    let ty = |n: &Text| locals.iter().rev().find(|d| d.name(part) == n.as_slice()).map(|d| d.type_(part).to_vec());
    let distinct: BTreeSet<&Text> = [&value, &temp, &result].into_iter().collect();
    let (vs, ts, rs) = (st(&value), st(&temp), st(&result));
    if distinct.len() != 3
        || ty(&value) != Some(cs("s32"))
        || ty(&temp) != Some(cs("s32"))
        || re(&format!(r"\b{ts}\b")).find_all(part.body()).len() != 4
        || has_m(&format!(r"^\s*#\s*define\s+(?:{vs}|{ts}|{rs})\b"), &hc(header, c))
        || has(r"\b(?:goto|asm|__asm__|volatile)\b", part.body())
    {
        return Some(None);
    }
    let (hs, he) = span(hit, 0);
    let text = format!("{rs} = ({})(({vs} >= 0 ? {vs} + 1 : {vs} - 1) >> 1);", st(group(c, hit, 4)));
    Some(Some(edit(&part.source, &[(hs, he, cs(&text))])))
}

fn square_vector_locals(part: &View, header: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    if !(2..=9).contains(&changed.len()) {
        return Some(None);
    }
    let first_word = |t: &Text| -> Text { t.split(|c| *c == ' ').next().unwrap_or(&[]).to_vec() };
    let operations = [cs("lwc1"), cs("sub.s"), cs("mul.s"), cs("add.s")];
    for i in changed {
        let (mark, target, actual) = &rows[*i];
        if *mark != cs("r") || !operations.contains(&first_word(target)) || first_word(target) != first_word(actual) {
            return Some(None);
        }
    }
    if !changed.iter().any(|i| rows[*i].1.starts_with(&cs("sub.s "))) {
        return Some(None);
    }
    let c = &part.clean;
    let pattern = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*\(\s*\(\s*({IDENT})\s*\*\s*\3\s*\)\s*\+\s*\(\s*({IDENT})\s*\*\s*\4\s*\)\s*\+\s*\(\s*({IDENT})\s*\*\s*\5\s*\)\s*\)\s*;\s*$"
    ));
    let region = &c[..part.end.min(c.len())];
    let Some(hit) = pattern.search(region, part.opening + 1) else { return Some(None) };
    if full(r"\s*}\s*", slice(c, hit[1].unwrap(), part.end)).is_none() {
        return Some(None);
    }
    let names: Vec<Text> = [3usize, 4, 5].iter().map(|k| group(c, &hit, *k).to_vec()).collect();
    let distinct: BTreeSet<&Text> = names.iter().collect();
    if distinct.len() != 3 {
        return Some(None);
    }
    let prefix = slice(c, part.opening + 1, hit[0].unwrap());
    let field = format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*const\s+f32\s*\*\s*,\s*({NUM})\s*\)");
    let assignments = re(&format!(r"\b({IDENT})\s*=\s*{field}\s*-\s*{field}\s*;")).find_all(prefix);
    let got: Vec<Text> = assignments.iter().map(|a| group(prefix, a, 1).to_vec()).collect();
    if got != names {
        return Some(None);
    }
    let bases: BTreeSet<(Text, Text)> = assignments.iter().map(|a| (group(prefix, a, 2).to_vec(), group(prefix, a, 4).to_vec())).collect();
    let mut offsets = vec![];
    for a in &assignments {
        offsets.push((integer(group(prefix, a, 3))?, integer(group(prefix, a, 5))?));
    }
    if bases.len() != 1 || offsets != [(0, 0), (4, 4), (8, 8)] {
        return Some(None);
    }
    let defs = hc(header, c);
    for local in &names {
        let l = st(local);
        if !has_m(&format!(r"^[ \t]*f32\s+{l}\s*;"), prefix)
            || re(&format!(r"\b{l}\b")).find_all(prefix).len() != 2
            || has_m(&format!(r"^\s*#\s*define\s+{l}\b"), &defs)
        {
            return Some(None);
        }
    }
    let before = rstrip(slice(prefix, 0, assignments[0][0].unwrap()));
    let gaps_bad = assignments.windows(2).any(|w| !strip(slice(prefix, w[0][1].unwrap(), w[1][0].unwrap())).is_empty());
    let count = |ch: char| prefix.iter().filter(|x| **x == ch).count();
    if before.last() != Some(&';')
        || gaps_bad
        || !strip(slice(prefix, assignments.last().unwrap()[1].unwrap(), prefix.len())).is_empty()
        || count('{') != count('}')
        || has(r"\b(?:goto|asm|__asm__|volatile)\b", prefix)
    {
        return Some(None);
    }
    let indent = st(group(c, &hit, 1));
    let mut replacement = String::new();
    for l in &names {
        replacement.push_str(&format!("{indent}{0} = {0} * {0};\n", st(l)));
    }
    replacement.push_str(&format!("{indent}{}({});", st(group(c, &hit, 2)), names.iter().map(|n| st(n)).collect::<Vec<_>>().join(" + ")));
    let stop = rstrip(slice(c, 0, hit[1].unwrap())).len();
    Some(Some(edit(&part.source, &[(hit[0].unwrap(), stop, cs(&replacement))])))
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Vec<(String, Text)>> {
    let changed: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.0 != cs(" ")).map(|(i, _)| i).collect();
    if !(1..=9).contains(&changed.len()) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let one = |family: &str, c: Option<Text>| -> Option<Vec<(String, Text)>> { c.filter(|t| !t.is_empty()).map(|t| vec![(family.to_string(), t)]) };
    if let Some(v) = one("measured_square_vector_locals", square_vector_locals(&part, header, rows, &changed)?) {
        return Some(v);
    }
    if changed.len() > 6 {
        return Some(vec![]);
    }
    if let Some(v) = one("measured_sign_test", sign_test(source, &part, rows, &changed)?) {
        return Some(v);
    }
    if let Some(v) = one("measured_advanced_field", field_after_advance(source, header, &part, rows, &changed)?) {
        return Some(v);
    }
    if let Some(v) = one("measured_scaled_expression", bounded_scale(source, &part, rows)?) {
        return Some(v);
    }
    if let Some(v) = one("measured_staged_negation", staged_negation(source, &part, rows, &changed)?) {
        return Some(v);
    }
    if let Some(v) = one("measured_byte_lane_merge", byte_lane_merge(&part, header, rows, &changed)?) {
        return Some(v);
    }
    if let Some(v) = one("measured_branch_field_update", branch_field_update(&part, name, header, rows, &changed)?) {
        return Some(v);
    }
    if let Some(v) = one("measured_inline_rounded_shift", inline_rounded_shift(&part, header, rows, &changed)?) {
        return Some(v);
    }
    let ch: Vec<isize> = changed.iter().map(|c| *c as isize).collect();
    measured_branch_shapes::variants(source, name, header, rows, &ch)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_expression_repairs.variants" => {
            if a.len() != 4 || a.iter().any(|x| *x == "none") || !a[3].starts_with('[') {
                return Some("ni".into());
            }
            let mut rows: Vec<Row> = vec![];
            for r in items(a[3]) {
                if !r.starts_with('[') {
                    return Some("ni".into());
                }
                let p = items(r);
                if p.len() != 3 {
                    return Some("ni".into());
                }
                rows.push((text(p[0]), text(p[1]), text(p[2])));
            }
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
