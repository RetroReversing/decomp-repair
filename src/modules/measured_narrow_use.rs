//! measured_narrow_use.py: move byte or halfword narrowing to the use sites indicated by KMC's instruction order.
//! `rows` are `(mark, target, candidate)` text triples. Complete; a literal too large for an `i128` (the Python's
//! unbounded `int`) hands the case back.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, locals_for, view, View, IDENT, NUMBER};
use super::loaded_byte_repairs::declarators;
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, slice_from, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
/// A row of the instruction diff: mark, target instruction, candidate instruction.
pub type Row = (Text, Text, Text);

const FAMILY: &str = "measured_narrow_use";
/// `HALFWORD_INDEX`.
pub const HALFWORD_INDEX: &str = "shared_halfword_index";
/// `BYTE_BACKEDGE`.
pub const BYTE_BACKEDGE: &str = "byte_backedge_carrier";
/// `BOOLEAN_BYTE`.
pub const BOOLEAN_BYTE: &str = "boolean_byte_carrier";
const REG: &str = r"\$\w+";
const SIGNED: &str = "(?:s32|int)";
const WORD: &str = r"(?:(?:s32|int)|u32|unsigned\s+int)";

/// Expand the short names the patterns below use (`@I` identifier, `@N` number, `@R` register, `@W` word type).
fn pat(p: &str) -> String {
    p.replace("@I", IDENT).replace("@N", NUMBER).replace("@R", REG).replace("@W", WORD).replace("@S", SIGNED)
}

fn pre(p: &str) -> Regex {
    re(&pat(p))
}

/// `re.fullmatch(pattern, text)`.
fn fm(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!("(?:{})\\Z", pat(p))).match_at(t, 0)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn g<'a>(t: &'a [char], m: &Caps, n: usize) -> &'a [char] {
    group(t, m, n)
}

fn named(rx: &Regex, m: &Caps, n: &str) -> Option<(usize, usize)> {
    let i = *rx.names.get(n)?;
    Some((m[2 * i]?, m[2 * i + 1]?))
}

fn named_text<'a>(rx: &Regex, t: &'a [char], m: &Caps, n: &str) -> &'a [char] {
    let (a, b) = named(rx, m, n).unwrap();
    &t[a..b]
}

fn mask8(t: &[char]) -> Option<Caps> {
    fm(r"andi @R, (@R), (?:0xff|255)", t)
}

fn mask16(t: &[char]) -> bool {
    fm(r"andi \$v0, \$v0, (?:0xffff|65535)", t).is_some()
}

fn search_in(p: &str, t: &[char]) -> bool {
    pre(p).search(t, 0).is_some()
}

fn byte_uses(source: &[char], part: &View, rows: &[Row]) -> Vec<(String, Text)> {
    let regs: Vec<Text> = rows.iter().filter_map(|r| mask8(&r.1).map(|m| g(&r.1, &m, 1).to_vec())).collect();
    let unique: BTreeSet<&Text> = regs.iter().collect();
    if regs.len() == unique.len() || !rows.iter().any(|r| r.2.is_empty() && mask8(&r.1).is_some()) {
        return vec![];
    }
    let inline = pre(&format!(r"\b(?:inline\s+static|static\s+inline)\s+u8\s+(@I)\s*\("));
    for definition in finditer(&inline, &part.clean, 0, part.opening) {
        let helper_name = g(&part.clean, &definition, 1).to_vec();
        let hn = esc(&helper_name);
        if !search_in(&format!(r"\b{hn}\s*\("), part.body()) {
            continue;
        }
        let Some(helper) = view(source, &helper_name) else { continue };
        let tail = slice(&part.clean, definition[1].unwrap(), part.opening);
        let Some(args) = pre(r"\s*[^()]*?,\s*@W\s+(@I)\s*\)").match_at(tail, 0) else { continue };
        let parameter = esc(g(tail, &args, 1));
        let region = slice(&helper.clean, helper.opening, helper.end);
        let assigned_re = pre(&format!(r"(?<=[;{{}}])\s*(?P<name>@I)\s*=\s*(?P<cast>\(\s*u8\s*\)\s*){parameter}\s*;"));
        let Some(assigned) = assigned_re.search(region, 0) else { continue };
        let name = named_text(&assigned_re, region, &assigned, "name").to_vec();
        let nm = esc(&name);
        if !search_in(
            &format!(r"(?<=[;{{}}])\s*@W\s+{nm}\s*;"),
            slice(&helper.clean, helper.opening, helper.opening + assigned[0].unwrap()),
        ) {
            continue;
        }
        let hb = helper.body();
        let indexed_re = pre(&format!(r"\b@I\s*\[\s*(?P<use>{nm})\s*\]"));
        let compared_re = pre(&format!(r"\bif\s*\(\s*@I\s*==\s*(?P<use>{nm})\s*\)"));
        let (Some(indexed), Some(compared)) = (indexed_re.search(hb, 0), compared_re.search(hb, 0)) else { continue };
        if re(&format!(r"\b{nm}\b")).find_all(hb).len() != 4 || indexed[0].unwrap().min(compared[0].unwrap()) + 1 < assigned[1].unwrap() {
            continue;
        }
        let offset = helper.opening + 1;
        let cast = named(&assigned_re, &assigned, "cast").unwrap();
        let mut edits: Vec<Edit> = vec![(helper.opening + cast.0, helper.opening + cast.1, vec![])];
        for (rx, m) in [(&indexed_re, &indexed), (&compared_re, &compared)] {
            let u = named(rx, m, "use").unwrap();
            edits.push((offset + u.0, offset + u.1, [cs("(u8)"), name.clone()].concat()));
        }
        return vec![(FAMILY.to_string(), edit(source, &edits))];
    }
    vec![]
}

fn remainder(source: &[char], part: &View, rows: &[Row]) -> Vec<(String, Text)> {
    let target: Vec<&Text> = rows.iter().map(|r| &r.1).filter(|t| !t.is_empty()).collect();
    let candidate: Vec<&Text> = rows.iter().map(|r| &r.2).filter(|t| !t.is_empty()).collect();
    let a = target.windows(2).any(|w| mask8(w[0]).is_some() && mask16(w[1]));
    let b = candidate.windows(2).any(|w| mask16(w[0]) && mask8(w[1]).is_some());
    if !(a && b) {
        return vec![];
    }
    let pattern = pre(
        r"(?<=[;{}])\s*(?P<var>@I)\s*=\s*@I\s*\(\s*\)(?P<mask>\s*&\s*(?:0[xX][fF]{4}|65535))\s*;\s*(?P=var)\s*=\s*(?P<use>(?P=var))\s*%",
    );
    for hit in finditer(&pattern, &part.clean, part.opening, part.end) {
        let var = named_text(&pattern, &part.clean, &hit, "var").to_vec();
        let v = esc(&var);
        if !search_in(&format!(r"(?<=[;{{}}])\s*@S\s+{v}\s*;"), slice(&part.clean, part.opening, hit[0].unwrap()))
            || search_in(&format!(r"(?&)\s*\(*\s*{v}\b"), part.body())
        {
            continue;
        }
        let (m, u) = (named(&pattern, &hit, "mask").unwrap(), named(&pattern, &hit, "use").unwrap());
        return vec![(FAMILY.to_string(), edit(source, &[(m.0, m.1, vec![]), (u.0, u.1, [cs("(u16)"), var].concat())]))];
    }
    vec![]
}

fn zero_store_width(source: &[char], name: &[char], rows: &[Row]) -> Vec<(String, Text)> {
    let changes: Vec<(&Text, &Text)> = rows.iter().filter(|r| r.0 != [' ']).map(|r| (&r.1, &r.2)).collect();
    if changes.len() != 1 {
        return vec![];
    }
    let (wanted, current) = changes[0];
    let address = r"\$zero, (?:0|0x0)?\((?P<base>@R)\)";
    let (store_re, word_re) = (format!(r"s(?P<width>[bh]) {address}"), format!("sw {address}"));
    let (Some(store), Some(word)) = (fm(&store_re, wanted), fm(&word_re, current)) else { return vec![] };
    let (sr, wr) = (pre(&store_re), pre(&word_re));
    if named_text(&sr, wanted, &store, "base") != named_text(&wr, current, &word, "base") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    let mut end = body.len();
    while end > 0 && ['}', '\n', ' '].contains(&body[end - 1]) {
        end -= 1;
    }
    let stmt_re = format!(
        r"\s*\*\(\s*(?P<type>[su]32)\s*\*\s*\)\s*\(\(\s*@I\s*\*\s*@N\s*\)\s*\+\s*@I\s*\)\s*=\s*0\s*;\s*"
    );
    let Some(statement) = fm(&stmt_re, &body[..end]) else { return vec![] };
    let (s, e) = named(&pre(&stmt_re), &statement, "type").unwrap();
    let offset = part.opening + 1;
    let width = named_text(&sr, wanted, &store, "width");
    let kind = if width == ['b'] { "u8" } else { "u16" };
    vec![("measured_zero_store_width".to_string(), edit(source, &[(offset + s, offset + e, cs(kind))]))]
}

/// `None`: an integer literal too large for the port (the Python reads it exactly).
fn stage_masked_halfword_or(source: &[char], name: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let changes: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].0 != [' ']).collect();
    if changes.len() != 1 || changes[0] < 3 || changes[0] + 2 >= rows.len() {
        return Some(vec![]);
    }
    let i = changes[0];
    let a = fm(r"or (@R), (@R), (\$a[0-3])", &rows[i].1);
    let b = fm(r"or (@R), (\$a[0-3]), (@R)", &rows[i].2);
    let (Some(a), Some(b)) = (a, b) else { return Some(vec![]) };
    let (a1, a2, a3) = (g(&rows[i].1, &a, 1), g(&rows[i].1, &a, 2), g(&rows[i].1, &a, 3));
    let (b1, b2, b3) = (g(&rows[i].2, &b, 1), g(&rows[i].2, &b, 2), g(&rows[i].2, &b, 3));
    if !(a1 == b1 && a2 == b3 && a3 == b2) {
        return Some(vec![]);
    }
    let e = esc(a2);
    let mask = fm(&format!(r"andi {e}, {e}, (@N)"), &rows[i - 1].1);
    let load = fm(&format!(r"lhu {e}, (@N)\((@R)\)"), &rows[i - 3].1);
    let store = fm(&format!(r"sh {}, (@N)\((@R)\)", esc(a1)), &rows[i + 2].1);
    let (Some(mask), Some(load), Some(store)) = (mask, load, store) else { return Some(vec![]) };
    if g(&rows[i - 3].1, &load, 1) != g(&rows[i + 2].1, &store, 1) || g(&rows[i - 3].1, &load, 2) != g(&rows[i + 2].1, &store, 2) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if search_in(r"\b(?:volatile|asm|__asm__)\b", part.body()) {
        return Some(vec![]);
    }
    let pattern = pre(
        r", (?P<temp>@I) = (?P<expr>\((?P<field>M2C_FIELD\(@I, u16 \*, (?P<offset>@N)\)) & (?P<mask>@N)\) \| (?P<arg>@I)), (?P=field) = (?P=temp),",
    );
    let body = part.body();
    let mut edits: Vec<Edit> = vec![];
    let want_offset = integer(g(&rows[i - 3].1, &load, 1))?;
    let want_mask = integer(g(&rows[i - 1].1, &mask, 1))?;
    for hit in pattern.find_all(body) {
        let f = |n: &str| named_text(&pattern, body, &hit, n);
        let (Some(o), Some(m)) = (integer(f("offset")), integer(f("mask"))) else { return None };
        if o != want_offset || m != want_mask {
            continue;
        }
        let (temp, arg) = (f("temp").to_vec(), f("arg").to_vec());
        if !search_in(&format!(r"\bu16 {}\s*;", esc(&temp)), body) {
            continue;
        }
        // `u16 temp;` above: `.` is not escaped in Python's f-string either; only identifiers occur
        if !search_in(&format!(r"\bu16 {}\s*(?=[,)])", esc(&arg)), slice(&part.clean, 0, part.opening)) {
            continue;
        }
        let (s0, e0) = named(&pattern, &hit, "expr").unwrap();
        let (start, end) = (part.opening + 1 + s0, part.opening + 1 + e0);
        if slice(source, start, end) != &body[s0..e0] {
            continue;
        }
        let text = [f("field").to_vec(), cs(" & "), f("mask").to_vec(), cs(", "), temp, cs(" |= "), arg].concat();
        edits.push((start, end, text));
    }
    Some(if edits.len() == 1 { vec![("measured_masked_halfword_or".to_string(), edit(source, &edits))] } else { vec![] })
}

fn stage_byte_pack_return(part: &View, rows: &[Row]) -> Option<Text> {
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].0 != [' ']).collect();
    if changed.len() != 5 || changed != (changed[0]..changed[0] + 5).collect::<Vec<_>>() {
        return None;
    }
    let first = changed[0];
    let shift = fm(r"sll \$v1, (\$a[0-3]), 8", &rows[first].1)?;
    let reg = st(g(&rows[first].1, &shift, 1));
    let target = [
        format!("sll $v1, {reg}, 8"),
        format!("srl $v0, {reg}, 8"),
        "andi $v0, $v0, 0xff".to_string(),
        format!("or {reg}, $v1, $v0"),
        format!("andi $v0, {reg}, 0xffff"),
    ];
    let actual = [
        format!("sll $v0, {reg}, 8"),
        format!("srl $v1, {reg}, 8"),
        "andi $v1, $v1, 0xff".to_string(),
        "or $v0, $v0, $v1".to_string(),
        "andi $v0, $v0, 0xffff".to_string(),
    ];
    for k in 0..5 {
        let row = &rows[first + k];
        if row.0 != ['r'] || row.1 != cs(&target[k]) || row.2 != cs(&actual[k]) {
            return None;
        }
    }
    let shape = pre(
        r"(?m)^(?P<indent>[ \t]*)return\s*\(\(\s*(?P<local>@I)\s*<<\s*8\s*\)\s*\|\s*\(\(\s*(?P=local)\s*>>\s*8\s*\)\s*&\s*(?P<byte>@N)\s*\)\)\s*&\s*(?P<word>@N)\s*;",
    );
    let hits = finditer(&shape, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return None;
    }
    let hit = &hits[0];
    let f = |n: &str| named_text(&shape, &part.clean, hit, n);
    let local = f("local").to_vec();
    let (byte, word) = (integer(f("byte")), integer(f("word")));
    if byte != Some(0xff) || word != Some(0xffff) {
        return None;
    }
    if !locals_for(part).iter().any(|d| d.name(part) == local.as_slice() && d.type_(part) == cs("u32").as_slice()) {
        return None;
    }
    let before = rstrip(slice(&part.clean, part.opening + 1, hit[0].unwrap()));
    if !matches!(before.last(), Some(';') | Some('}')) {
        return None;
    }
    if fm(r"\s*}\s*", slice(&part.clean, hit[1].unwrap(), part.end)).is_none() {
        return None;
    }
    let l = esc(&local);
    if search_in(&format!(r"(?&)\s*{l}\b|\b(?:volatile|asm|__asm__)\b"), part.body())
        || search_in(&format!(r"(?m)^\s*#\s*define\s+{l}\b"), &part.clean)
    {
        return None;
    }
    let indent = f("indent");
    let (byte_t, word_t) = (f("byte"), f("word"));
    let replacement = [
        indent.to_vec(), local.clone(), cs(" = ("), local.clone(), cs(" << 8) | (("), local.clone(), cs(" >> 8) & "), byte_t.to_vec(), cs(");\n"),
        indent.to_vec(), cs("return "), local, cs(" & "), word_t.to_vec(), cs(";"),
    ]
    .concat();
    Some(edit(&part.source, &[(hit[0].unwrap(), hit[1].unwrap(), replacement)]))
}

/// `variants(source, name, rows)`: offer narrowing repairs separately so the next diff can guide the search. `None`:
/// an integer literal beyond `i128`, left to the Python.
pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let zero = zero_store_width(source, name, rows);
    if !zero.is_empty() {
        return Some(zero);
    }
    let halfword = stage_masked_halfword_or(source, name, rows)?;
    if !halfword.is_empty() {
        return Some(halfword);
    }
    if !rows.iter().any(|r| r.1.windows(5).any(|w| w == ['a', 'n', 'd', 'i', ' '])) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if let Some(candidate) = stage_byte_pack_return(&part, rows) {
        if !candidate.is_empty() {
            return Some(vec![("measured_stage_byte_pack_return".to_string(), candidate)]);
        }
    }
    if search_in(r"\b(?:goto|asm|__asm__)\b", &blank(source)) {
        return Some(vec![]);
    }
    let mut out = byte_uses(source, &part, rows);
    out.extend(remainder(source, &part, rows));
    Some(out)
}

/// `_halfword_index_callees(rows)`: callees called twice with a common target carrier and different candidate carriers.
fn halfword_index_callees(rows: &[Row]) -> BTreeSet<Text> {
    let masked = r"andi (?P<dst>@R), \$v0, 0xffff";
    let mrx = pre(masked);
    let mut calls: Vec<((Text, Text), BTreeSet<Text>)> = vec![];
    for w in rows.windows(6) {
        let (call, delay, mask, scale, add, load) = (&w[0], &w[1], &w[2], &w[3], &w[4], &w[5]);
        let callee = fm(r"jal (@I)", &call.1);
        let (target, candidate) = (fm(masked, &mask.1), fm(masked, &mask.2));
        let (Some(callee), Some(target), Some(candidate)) = (callee, target, candidate) else { continue };
        if call.1 != call.2 || delay.1 != delay.2 || add.1 != add.2 {
            continue;
        }
        let td = named_text(&mrx, &mask.1, &target, "dst").to_vec();
        let cd = named_text(&mrx, &mask.2, &candidate, "dst").to_vec();
        if td == cd {
            continue;
        }
        if scale.1 != cs(&format!("sll $v0, {}, 1", st(&td)))
            || scale.2 != cs(&format!("sll $v0, {}, 1", st(&cd)))
            || !(fm(r"lh @R, \(\$v0\)", &load.1).is_some() && fm(r"lh @R, \(\$v0\)", &load.2).is_some())
        {
            continue;
        }
        let key = (g(&call.1, &callee, 1).to_vec(), td);
        match calls.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => {
                e.1.insert(cd);
            }
            None => calls.push((key, BTreeSet::from([cd]))),
        }
    }
    calls.into_iter().filter(|(_, c)| c.len() >= 2).map(|((callee, _), _)| callee).collect()
}

/// `shared_halfword_index_variants(source, name, rows)`: reuse a narrowed call result across two score loops and inline
/// the second load.
pub fn shared_halfword_index_variants(source: &[char], name: &[char], rows: &[Row]) -> Vec<(String, Text)> {
    let callees = halfword_index_callees(rows);
    if callees.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    if search_in(r"\bvolatile\b", part.body()) {
        return vec![];
    }
    let first = pre(
        r"\bdo\s*\{\s*(?P<decl>u16\s+)(?P<slot>@I)\s*=\s*(?P<callee>@I)\s*\(\s*\(u16\)\s*(?P<i>@I)\s*\)\s*;\s*(?P<score>@I)\s*=\s*(?P<table>@I\s*\.\s*(?P<field>@I))\s*\[\s*(?P=slot)\s*\]\s*;\s*if\s*\(\s*(?P<best>@I)\s*<\s*(?P=score)\s*\)\s*\{\s*(?P=best)\s*=\s*(?P=score)\s*;\s*@I\s*=\s*(?P=slot)\s*;\s*\}\s*(?P=i)\+\+\s*;\s*\}\s*while\s*\(\s*(?P=i)\s*<\s*@I\s*\)\s*;",
    );
    let mut results: Vec<(String, Text)> = vec![];
    let clean = &part.clean;
    for lp in finditer(&first, clean, part.opening + 1, part.end) {
        let n = |k: &str| named_text(&first, clean, &lp, k).to_vec();
        let (call, i, score, table, slot) = (n("callee"), n("i"), n("score"), n("table"), n("slot"));
        if !callees.contains(&call) || !search_in(&format!(r"\bs16\s*\*\s*{}\s*;", esc(&n("field"))), part.body()) {
            continue;
        }
        let (ie, se) = (esc(&i), esc(&score));
        let second_re = pre(&format!(
            r"\bdo\s*\{{\s*(?P<index>@I)\s*=\s*\(u16\)\s*{}\s*\(\s*\(u16\)\s*{ie}\s*\)\s*;(?P<load>\s*{se}\s*=\s*(?P<read>{}\s*\[\s*(?P=index)\s*\])\s*;)\s*{ie}\+\+\s*;\s*{}\s*\+=\s*(?P<compare>\*\s*(?P<ptr>@I)\s*==\s*{se})\s*;\s*\}}\s*while\s*\(\s*{ie}\s*<\s*@I\s*\)\s*;",
            esc(&call),
            esc(&table),
            esc(&n("best"))
        ));
        let limit = &clean[..part.end.min(clean.len())];
        let Some(second) = second_re.search(limit, lp[1].unwrap()) else { continue };
        let (index, ptr) = (named_text(&second_re, clean, &second, "index").to_vec(), named_text(&second_re, clean, &second, "ptr").to_vec());
        let four: BTreeSet<&Text> = [&index, &i, &score, &slot].into_iter().collect();
        if four.len() != 4 || !search_in(&format!(r"\bs16\s*\*\s*{}\s*;", esc(&ptr)), part.body()) {
            continue;
        }
        let head = slice(clean, part.opening + 1, lp[0].unwrap());
        let grouped_re = pre(r"\s*s32\s+(?P<names>@I(?:\s*,\s*@I)+)\s*;");
        let Some(grouped) = grouped_re.match_at(head, 0) else { continue };
        let names_span = named(&grouped_re, &grouped, "names").unwrap();
        let names: Vec<Text> = re(IDENT).find_all(&head[names_span.0..names_span.1]).iter().map(|m| group(&head[names_span.0..names_span.1], m, 0).to_vec()).collect();
        let nameset: BTreeSet<&Text> = names.iter().collect();
        let best = n("best");
        let required: BTreeSet<&Text> = [&index, &i, &score, &best].into_iter().collect();
        if required.difference(&nameset).next().is_some()
            || nameset.contains(&slot)
            || search_in(&format!(r"(?&)\s*\(*\s*(?:{}|{ie}|{se})\b", esc(&index)), part.body())
        {
            continue;
        }
        let ix = esc(&index);
        if search_in(&format!(r"\b(?:{ix}|{se})\b"), slice(clean, second[1].unwrap(), part.end))
            || search_in(&format!(r"\b{ix}\b"), slice(clean, lp[0].unwrap(), lp[1].unwrap()))
            || search_in(&format!(r"\b{ix}\b"), slice(clean, lp[1].unwrap(), second[0].unwrap()))
        {
            continue;
        }
        let (start, end) = (part.opening + 1 + names_span.0, part.opening + 1 + names_span.1);
        let decl_end = part.opening + 1 + grouped[1].unwrap();
        let replacement = names.iter().filter(|x| **x != score).map(|x| st(x)).collect::<Vec<_>>().join(", ");
        let read = named_text(&second_re, clean, &second, "read");
        let comparison = [read.to_vec(), cs(" == *"), ptr.clone()].concat();
        let ds = named(&first, &lp, "decl").unwrap();
        let ld = named(&second_re, &second, "load").unwrap();
        let cm = named(&second_re, &second, "compare").unwrap();
        let mut edits: Vec<Edit> = vec![
            (start, end, cs(&replacement)),
            (decl_end, decl_end, cs(&format!(" s32 {};", st(&score)))),
            (ds.0, ds.1, vec![]),
            (ld.0, ld.1, vec![]),
            (cm.0, cm.1, comparison),
        ];
        let slot_re = re(&format!(r"\b{}\b", esc(&slot)));
        for h in finditer(&slot_re, clean, lp[0].unwrap(), lp[1].unwrap()) {
            edits.push((h[0].unwrap(), h[1].unwrap(), index.clone()));
        }
        let slot_end = named(&first, &lp, "slot").unwrap().1;
        let Some(lhs) = (slot_end..lp[1].unwrap()).find(|&k| clean[k] == '=') else { continue };
        edits.push((lhs + 1, lhs + 1, cs(" (u16)")));
        if edits.iter().all(|(a, b, _)| slice(source, *a, *b) == slice(clean, *a, *b)) {
            results.push((HALFWORD_INDEX.to_string(), edit(source, &edits)));
        }
    }
    results.truncate(2);
    results
}

/// `_byte_backedge_evidence(rows)`: a byte load feeds the loop branch and its delay-slot mask in both builds.
fn byte_backedge_evidence(rows: &[Row]) -> bool {
    let load = r"lbu (?P<dst>@R), (?P<address>(?:0x[0-9a-f]+|\d+)?\(@R\))";
    let branch = r"bne (?P<byte>@R), (?P<sentinel>@R), (?P<edge>\S+)";
    let (lrx, brx) = (pre(load), pre(branch));
    for w in rows.windows(3) {
        let (read, jump, narrow) = (&w[0], &w[1], &w[2]);
        let (Some(t), Some(c)) = (fm(load, &read.1), fm(load, &read.2)) else { continue };
        let tn = |k: &str| named_text(&lrx, &read.1, &t, k);
        let cn = |k: &str| named_text(&lrx, &read.2, &c, k);
        if tn("dst") == cn("dst") || tn("address") != cn("address") {
            continue;
        }
        let (Some(f1), Some(f2)) = (fm(branch, &jump.1), fm(branch, &jump.2)) else { continue };
        let (fb, sb) = (|k: &str| named_text(&brx, &jump.1, &f1, k), |k: &str| named_text(&brx, &jump.2, &f2, k));
        if let (Some(a), Some(b)) = (mask8(&narrow.1), mask8(&narrow.2)) {
            let td = tn("dst").to_vec();
            let cd = cn("dst").to_vec();
            let expected = {
                let needle = cs(&format!(", {},", st(&cd)));
                let swap = cs(&format!(", {},", st(&td)));
                let hay = &narrow.2;
                match hay.windows(needle.len()).position(|w| w == needle.as_slice()) {
                    Some(p) => [hay[..p].to_vec(), swap, hay[p + needle.len()..].to_vec()].concat(),
                    None => hay.clone(),
                }
            };
            if fb("byte") == td.as_slice()
                && sb("byte") == cd.as_slice()
                && fb("sentinel") == sb("sentinel")
                && fb("edge") == sb("edge")
                && g(&narrow.1, &a, 1) == td.as_slice()
                && g(&narrow.2, &b, 1) == cd.as_slice()
                && narrow.1 == expected
            {
                return true;
            }
        }
    }
    false
}

/// `byte_backedge_variants(source, name, rows)`: try reusing the byte carrier from the guarded loop entry at its back edge.
pub fn byte_backedge_variants(source: &[char], name: &[char], rows: &[Row]) -> Vec<(String, Text)> {
    if !byte_backedge_evidence(rows) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mask = "(?:255|0[xX][fF]{2})";
    let entry = pre(&format!(
        r"(?<=[;{{}}])\s*(?P<old>@I)\s*=\s*\*\s*(?P<ptr>@I)\s*;\s*if\s*\(\s*\(\s*\(u8\)\s*(?P=old)\s*\)\s*!=\s*(?P<stop>\d+)\s*\)\s*\{{\s*(?P<opcode>@I)\s*=\s*(?P=old)\s*&\s*{mask}\s*;\s*do\s*\{{"
    ));
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&entry, clean, part.opening + 1, part.end) {
        let n = |k: &str| named_text(&entry, clean, &hit, k).to_vec();
        let (old, ptr, opcode, stop) = (n("old"), n("ptr"), n("opcode"), n("stop"));
        let Some(end) = close(clean, hit[1].unwrap() - 1, '{', '}') else { continue };
        let (pe, oe) = (esc(&ptr), esc(&opcode));
        if !search_in(&format!(r"(?<=[;{{}}])\s*u8\s*\*\s*{pe}\s*(?:=|;)"), slice(clean, 0, hit[0].unwrap())) {
            continue;
        }
        let tail_re = pre(&format!(
            r"(?<=[;{{}}])\s*(?P<phase>@I)\s*=\s*\*\s*{pe}\s*;\s*{oe}\s*=\s*(?P=phase)\s*&\s*{mask}\s*;\s*\}}\s*$"
        ));
        let loop_slice = slice(clean, hit[1].unwrap(), end);
        let Some(tail) = tail_re.search(loop_slice, 0) else { continue };
        let phase = named_text(&tail_re, loop_slice, &tail, "phase").to_vec();
        let latch_re = pre(&format!(r"\s*while\s*\(\s*(?P<phase>{})\s*!=\s*{}\s*\)\s*;", esc(&phase), esc(&stop)));
        let Some(latch) = latch_re.match_at(slice(clean, end, part.end), 0) else { continue };
        let four: BTreeSet<&Text> = [&old, &ptr, &opcode, &phase].into_iter().collect();
        if four.len() != 4 {
            continue;
        }
        let before = slice(clean, 0, hit[0].unwrap());
        let ok = [(&old, "(?:long|s32|int|u32)"), (&phase, WORD)].iter().all(|(var, typ)| {
            search_in(&format!(r"(?<=[;{{}}])\s*{typ}\s+{}\s*;", esc(var)), before) && declarators(clean, var).len() == 1
        });
        if !ok {
            continue;
        }
        let (phe, ole) = (esc(&phase), esc(&old));
        if re(&format!(r"\b{phe}\b")).find_all(part.body()).len() != 4
            || search_in(&format!(r"\b{ole}\b"), slice(clean, end + latch[1].unwrap(), part.end))
            || search_in(&format!(r"(?&)\s*\(*\s*{ole}\b"), part.body())
            || declarators(clean, &ptr).len() != 1
        {
            continue;
        }
        let loop_body = slice(clean, hit[1].unwrap(), end);
        let jump_re = pre(r"\bgoto\s+(@I)\s*;");
        let jumps: BTreeSet<Text> = jump_re.find_all(loop_body).iter().map(|m| group(loop_body, m, 1).to_vec()).collect();
        let labels: BTreeSet<Text> =
            pre(r"(?m)^[ \t]*(@I)[ \t]*:").find_all(loop_body).iter().map(|m| group(loop_body, m, 1).to_vec()).collect();
        if jumps.difference(&labels).next().is_some() || search_in(r"\b(?:asm|__asm__)\b", loop_body) {
            continue;
        }
        let phase_re = re(&format!(r"\b{phe}\b"));
        let edits: Vec<Edit> = finditer(&phase_re, clean, hit[1].unwrap() + tail[0].unwrap(), end + latch[1].unwrap())
            .iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap(), old.clone()))
            .collect();
        result.push((BYTE_BACKEDGE.to_string(), edit(source, &edits)));
    }
    result.truncate(4);
    result
}

fn boolean_byte_evidence(rows: &[Row]) -> bool {
    for w in rows.windows(2) {
        let (compare, copy) = (&w[0], &w[1]);
        if compare.1 != compare.2 {
            continue;
        }
        let Some(test) = fm(r"(?:sltu (@R), \$zero, @R|sltiu (@R), @R, 1)", &compare.1) else { continue };
        let reg = match test[2] {
            Some(a) => compare.1[a..test[3].unwrap()].to_vec(),
            None => compare.1[test[4].unwrap()..test[5].unwrap()].to_vec(),
        };
        let Some(moved) = fm(&format!(r"move (@R), {}", esc(&reg)), &copy.1) else { continue };
        if copy.2 == cs(&format!("andi {}, {}, 0xff", st(g(&copy.1, &moved, 1)), st(&reg))) {
            return true;
        }
    }
    false
}

/// `boolean_byte_carriers(source, name, rows)`: give a comparison result a byte local when the target copies it without
/// a mask.
pub fn boolean_byte_carriers(source: &[char], name: &[char], rows: &[Row]) -> Vec<(String, Text)> {
    if !boolean_byte_evidence(rows) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let pattern = pre(
        r"(?<=[;{}])\s*(?P<value>@I)\s*=\s*[^;{}?:=!<>]+(?:==|!=)\s*(?:0x[0-9a-fA-F]+|\d+)\s*;\s*(?P<flag>@I)\s*=\s*(?P<cast>\(\s*u8\s*\)\s*)(?P=value)\s*;",
    );
    let words: Vec<_> = locals_for(&part).into_iter().filter(|d| d.type_(&part) == cs("s32").as_slice()).collect();
    let mut result: Vec<(String, Text)> = vec![];
    let clean = &part.clean;
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let n = |k: &str| named_text(&pattern, clean, &m, k).to_vec();
        let (flag, value) = (n("flag"), n("value"));
        let decl = words.iter().rev().find(|d| d.name(&part) == flag.as_slice());
        let Some(decl) = decl else { continue };
        if value == flag || !words.iter().any(|d| d.name(&part) == value.as_slice()) || decl.end > m[0].unwrap() {
            continue;
        }
        let fe = esc(&flag);
        let uses = re(&format!(r"\b{fe}\b")).find_all(part.body()).len();
        let resets = pre(&format!(r"(?<=[;{{}}])\s*{fe}\s*=\s*0\s*;")).find_all(part.body()).len();
        let tests = pre(&format!(r"\b{fe}\s*&\s*(?:0[xX][fF]{{2}}|255)\b")).find_all(part.body()).len();
        if resets != 1 || tests == 0 || uses != 3 + tests {
            continue;
        }
        let (start, end) = named(&pattern, &m, "cast").unwrap();
        if slice(source, start, end) == n("cast").as_slice() {
            result.push((BOOLEAN_BYTE.to_string(), edit(source, &[(decl.type_span.0, decl.type_span.1, cs("u8")), (start, end, vec![])])));
        }
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let known = [
        "measured_narrow_use.variants",
        "measured_narrow_use.shared_halfword_index_variants",
        "measured_narrow_use.byte_backedge_variants",
        "measured_narrow_use.boolean_byte_carriers",
    ];
    if !known.contains(&name) {
        return Some("ni".into());
    }
    let rows: Vec<Row> = items(a[2]).into_iter().map(|r| { let it = items(r); (text(it[0]), text(it[1]), text(it[2])) }).collect();
    let (source, func) = (text(a[0]), text(a[1]));
    let out = match name {
        "measured_narrow_use.variants" => variants(&source, &func, &rows),
        "measured_narrow_use.shared_halfword_index_variants" => Some(shared_halfword_index_variants(&source, &func, &rows)),
        "measured_narrow_use.byte_backedge_variants" => Some(byte_backedge_variants(&source, &func, &rows)),
        _ => Some(boolean_byte_carriers(&source, &func, &rows)),
    };
    Some(match out {
        Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        None => "ni".into(),
    })
}
