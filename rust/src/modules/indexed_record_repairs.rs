//! indexed_record_repairs.py: bounded indexed-record copy, conversion and storage hypotheses.
//! Public: `rebase`, `word_captures`, `store_orders`, `counter_storage`, `conversion_orders`, `index_widths`, `operand_orders`,
//! `byte_cases`, `variants` and `sequences`, each `(source, name, header, arch, asm)`. Complete. `None` only where the Python raises
//! (an `int` beyond `i128`, a model access that indexes a missing size, or a scalar root with no declaration span to qualify).
use super::csource::{blank, sub, sub_with};
use super::indexed_record_support::{indexed_bases, part, Records, Value, IDENT, INDEX};
use super::integer_repair_support::{edit, integer};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;
/// `None`: Python raises.
type R = Option<Out>;

const FAMILIES: [&str; 10] = [
    "indexed_record_base",
    "indexed_record_word_capture",
    "indexed_record_store_order",
    "indexed_record_counter",
    "indexed_record_index_width",
    "indexed_record_operand_order",
    "indexed_record_byte_capture",
    "indexed_record_case_order",
    "indexed_record_sequence",
    "indexed_record_conversion_order",
];
const LIMIT: usize = 32;
const SEQUENCE_LIMIT: usize = 64;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn access_re() -> String {
    let index = INDEX.replace("@I", IDENT);
    format!(r"{IDENT}(?:(?:->|\.){IDENT}|\[\s*{index}\s*\])*")
}
fn field_re() -> String {
    format!(r"{}(?:->|\.){IDENT}", access_re())
}
fn mips(arch: Option<&[char]>) -> bool {
    matches!(arch, Some(a) if a == cs("mips").as_slice() || a == cs("mipsel").as_slice())
}
fn root<'a>(m: &'a Records, k: &str) -> Option<&'a Value> {
    m.roots.iter().find(|(n, _)| n == k).map(|(_, v)| v)
}
fn is_type(m: &Records, t: &str) -> bool {
    m.types.iter().any(|(n, _)| n == t)
}
fn dedupe(v: Out) -> Out {
    let mut out: Out = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}
fn access(m: &Records, e: &[char]) -> Option<Option<Value>> {
    m.access(e).ok()
}

/// `rebase(source, name, header, arch, asm)`.
pub fn rebase(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, asm: &[char]) -> R {
    let Some(model) = part(source, name, header).ok()? else { return Some(vec![]) };
    if !mips(arch) {
        return Some(vec![]);
    }
    let mp = model.part.as_ref().unwrap();
    let anchors = indexed_bases(asm).0;
    let c = &mp.clean;
    let pattern = re(&format!(r"\b(D_[0-9A-Fa-f]{{8}})\[\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\+\s*({IDENT})\s*\]"));
    let mut groups: Vec<((Text, i128, Text), Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&pattern, c, mp.opening + 1, mp.end) {
        let key = (group(c, &hit, 1).to_vec(), integer(group(c, &hit, 2))?, group(c, &hit, 3).to_vec());
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some(g) => g.1.push(hit),
            None => groups.push((key, vec![hit])),
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let mut declarations: Vec<String> = vec![];
    let hs = st(header) + &st(source);
    let hay: Text = cs(&hs);
    for ((base, prefix, index), hits) in &groups {
        let (bs, is) = (st(base), st(index));
        let (Some(declaration), Some(idx)) = (root(&model, &bs), root(&model, &is)) else { continue };
        if declaration.dims.len() != 1
            || !is_type(&model, &declaration.typ)
            || declaration.volatile
            || idx.volatile
            || !["u16", "u32", "s16", "s32", "int"].contains(&idx.typ.as_str())
        {
            continue;
        }
        let address = i128::from_str_radix(&bs[2..], 16).ok()?;
        let destination = address + prefix * model.size(&declaration.typ).unwrap().0;
        if !(0 < *prefix && *prefix <= 64) || !anchors.contains(&(address as i64)) || !(0..=i64::MAX as i128).contains(&destination) || !anchors.contains(&(destination as i64)) {
            continue;
        }
        let alias = format!("D_{destination:08X}");
        if root(&model, &alias).is_some() || has(&format!(r"\b{alias}\b"), &hay) {
            continue;
        }
        if declaration.dims[0] != 0 {
            continue;
        }
        for hit in hits {
            edits.push((hit[0].unwrap(), hit[1].unwrap(), cs(&format!("{alias}[{is}]"))));
        }
        declarations.push(format!("extern {} {alias}[];\n", declaration.typ));
    }
    if edits.is_empty() || declarations.len() > 2 {
        return Some(vec![]);
    }
    let last = model
        .roots
        .iter()
        .filter(|(_, v)| !v.dims.is_empty() && is_type(&model, &v.typ))
        .filter_map(|(_, v)| v.declaration.map(|d| d.1))
        .filter(|e| *e < mp.opening)
        .max()
        .unwrap_or(0);
    if last == 0 {
        return Some(vec![]);
    }
    // `source.find(';', last) + 1`: -1 + 1 = 0 when there is no semicolon.
    let point = source[last.min(source.len())..].iter().position(|ch| *ch == ';').map_or(0, |p| last + p + 1);
    let decls = declarations.concat();
    edits.push((point, point, cs(&format!("\n{}", decls.trim_end_matches('\n')))));
    Some(vec![(FAMILIES[0].to_string(), edit(source, &edits))])
}

fn pure(expression: &[char]) -> bool {
    full(r"[\w\s.>\[\]()+*/&|^~<>-]+", expression).is_some() && !has(&format!(r"\+\+|--|\b{IDENT}\s*\(|\b(?:sizeof|volatile)\b"), expression)
}

type Macro = (Text, Text, Text, Text);

/// `_conversion_macros(source)`: macro name -> (numerator, temp, type, body).
fn conversion_macros(source: &[char]) -> Vec<(Text, Macro)> {
    let b = blank(source);
    let pattern = re_m(&format!(
        r"^\s*#\s*define\s+({IDENT})\(({IDENT})\s*,\s*({IDENT})\)\s+\(\s*({IDENT})\s*=\s*\(\s*(float|f32)\s*\)\s*\(\s*\3\s*\)\s*,\s*(.+)\)\s*$"
    ));
    let mut result: Vec<(Text, Macro)> = vec![];
    for hit in pattern.find_all(&b) {
        let g = |k: usize| group(&b, &hit, k).to_vec();
        let (m, numerator, denominator, temp, typ, body) = (g(1), g(2), g(3), g(4), g(5), g(6));
        if body.contains(&'#')
            || body.contains(&'\\')
            || has(r"\b__LINE__\b|\+\+|--|=(?!=)", &body)
            || has(&format!(r"\b{IDENT}\s*\("), &body)
            || re(&format!(r"\b{}\b", st(&numerator))).find_all(&body).len() != 1
            || has(&format!(r"\b{}\b", st(&denominator)), &body)
            || !has(&format!(r"/\s*{}\b", st(&temp)), &body)
        {
            continue;
        }
        match result.iter_mut().find(|(k, _)| *k == m) {
            Some(e) => e.1 = (numerator, temp, typ, body),
            None => result.push((m, (numerator, temp, typ, body))),
        }
    }
    result
}

fn reload_evidence(asm: &[char]) -> bool {
    let accesses = indexed_bases(asm).1;
    let pairs = accesses
        .iter()
        .enumerate()
        .filter(|(i, (epoch, pc, op, address))| {
            *op == 43 && accesses[i + 1..(i + 5).min(accesses.len())].iter().any(|(e, p, o, a)| e == epoch && 0 < p - pc && p - pc <= 20 && *o == 35 && a == address)
        })
        .count();
    pairs >= 2 && has(r"\bcvt\.d\.w\b", asm)
}

/// `word_captures(source, name, header, arch, asm)`.
pub fn word_captures(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, asm: &[char]) -> R {
    let Some(model) = part(source, name, header).ok()? else { return Some(vec![]) };
    if !mips(arch) || !reload_evidence(asm) {
        return Some(vec![]);
    }
    let macros = conversion_macros(source);
    if macros.is_empty() {
        return Some(vec![]);
    }
    let mp = model.part.as_ref().unwrap();
    let c = &mp.clean;
    let (acc, fld) = (access_re(), field_re());
    let store = format!(
        r"(?P<obj>{acc})\.(?P<word>{IDENT})\s*=\s*(?P<value>{fld});\s*\n(?P<indent>[ \t]*)(?P=obj)\.(?P<byte>{IDENT})\s*=\s*(?P<bytevalue>{fld});\s*\n[ \t]*(?P=obj)\.(?P<result>{IDENT})\s*=\s*(?P<macro>{IDENT})\((?P<num>[^,;{{}}]+),\s*(?P=obj)\.(?P=word)\);"
    );
    let mut sites: Vec<Vec<Option<usize>>> = vec![];
    for hit in finditer(&re(&store), c, mp.opening + 1, mp.end) {
        let g = |k: usize| group(c, &hit, k);
        let Some((_, mac)) = macros.iter().find(|(k, _)| k == g(8)) else { continue };
        if !pure(g(9)) {
            continue;
        }
        let join = |k: usize| -> Text { let mut t = g(1).to_vec(); t.push('.'); t.extend_from_slice(g(k)); t };
        let (word, byte, result) = (access(&model, &join(2))?, access(&model, &join(5))?, access(&model, &join(7))?);
        let (value, bytevalue) = (access(&model, g(3))?, access(&model, g(6))?);
        let num = access(&model, strip(g(9)))?;
        let floating = root(&model, &st(&mac.1));
        let (Some(word), Some(byte), Some(result), Some(value), Some(bytevalue), Some(num), Some(floating)) = (word, byte, result, value, bytevalue, num, floating) else { continue };
        let offsets: BTreeSet<i128> = [word.offset, byte.offset, result.offset].into_iter().collect();
        if word.typ != "u32"
            || !word.dims.is_empty()
            || byte.size != 1
            || result.size != 1
            || byte.volatile
            || result.volatile
            || value.volatile
            || bytevalue.volatile
            || num.volatile
            || num.size != 4
            || num.pointer
            || !num.dims.is_empty()
            || floating.volatile
            || !["f32", "float"].contains(&floating.typ.as_str())
            || offsets.len() != 3
        {
            continue;
        }
        sites.push(hit);
    }
    if !(2..=12).contains(&sites.len()) {
        return Some(vec![]);
    }
    let mut temp = "__repair_record_word".to_string();
    let hay = cs(&(st(header) + &st(source)));
    while has(&format!(r"\b{temp}\b"), &hay) {
        temp.push('_');
    }
    let mut edits: Vec<Edit> = vec![];
    let mut qualified: Vec<(usize, usize)> = vec![];
    for hit in &sites {
        let g = |k: usize| group(c, hit, k);
        let (_, (formal, floating, typ, body)) = macros.iter().find(|(k, _)| k == g(8)).unwrap();
        let body = sub(&re(&format!(r"\b{}\b", st(formal))), body, strip(g(9)));
        let mut wexpr = g(1).to_vec();
        wexpr.push('.');
        wexpr.extend_from_slice(g(2));
        let word = access(&model, &wexpr)?.unwrap();
        let decl = word.declaration?;
        if !word.volatile && !qualified.contains(&decl) {
            let text = slice(source, decl.0, decl.1);
            let lead = text.iter().take_while(|ch| crate::scan::py_isspace(**ch)).count();
            let at = decl.0 + lead;
            edits.push((at, at, cs("volatile ")));
            qualified.push(decl);
        }
        let (indent, obj, w) = (st(g(4)), st(g(1)), st(g(2)));
        let lines = [
            format!("{obj}.{w} = {};", st(g(3))),
            format!("{temp} = {obj}.{w};"),
            format!("{obj}.{} = {};", st(g(5)), st(g(6))),
            format!("{} = ({}){temp};", st(floating), st(typ)),
            format!("{obj}.{} = {};", st(g(7)), st(&body)),
        ];
        edits.push((hit[0].unwrap(), hit[1].unwrap(), cs(&lines.join(&format!("\n{indent}")))));
    }
    let first_temp = &macros.iter().find(|(k, _)| k == group(c, &sites[0], 8)).unwrap().1 .1;
    let Some(anchor) = re(&format!(r"\b(?:f32|float)\s+{}\s*;", st(&super::escape(first_temp)))).search(mp.body(), 0) else { return Some(vec![]) };
    let at = mp.opening + 1 + anchor[1].unwrap();
    edits.push((at, at, cs(&format!("\n    u32 {temp};"))));
    Some(vec![(FAMILIES[1].to_string(), edit(source, &edits))])
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|ch| !crate::scan::py_isspace(*ch)).collect()
}

/// `store_orders(source, name, header, arch, asm)`.
pub fn store_orders(source: &[char], name: &[char], header: &[char], _arch: Option<&[char]>, _asm: &[char]) -> R {
    let Some(model) = part(source, name, header).ok()? else { return Some(vec![]) };
    let mp = model.part.as_ref().unwrap();
    let c = &mp.clean;
    let (acc, fld) = (access_re(), field_re());
    let pattern = format!(
        r"((?P<obj>{acc})\.(?P<left>{IDENT})\s*=\s*(?P<x>0|{fld});)(?P<gap>\s*\n[ \t]*)((?P=obj)\.(?P<right>{IDENT})\s*=\s*(?P<y>0|{fld});)"
    );
    // groups: a=1 obj=2 left=3 x=4 gap=5 b=6 right=7 y=8
    let mut sites: Vec<(Vec<Option<usize>>, bool)> = vec![];
    for hit in finditer(&re(&pattern), c, mp.opening + 1, mp.end) {
        let g = |k: usize| group(c, &hit, k);
        let (x, y) = (g(4), g(8));
        let zero = cs("0");
        if (x == &zero[..]) == (y == &zero[..]) {
            continue;
        }
        let join = |k: usize| -> Text { let mut t = g(2).to_vec(); t.push('.'); t.extend_from_slice(g(k)); t };
        let (a, b) = (access(&model, &join(3))?, access(&model, &join(7))?);
        let (rhs_expression, zero_field) = if x == &zero[..] { (y, g(3)) } else { (x, g(7)) };
        let rhs = access(&model, rhs_expression)?;
        let (Some(a), Some(b), Some(rhs)) = (a, b, rhs) else { continue };
        if a.offset == b.offset || a.size != 1 || b.size != 1 || a.volatile || b.volatile || rhs.volatile || !rhs.dims.is_empty() || rhs.pointer {
            continue;
        }
        let mut zf = g(2).to_vec();
        zf.push('.');
        zf.extend_from_slice(zero_field);
        if squash(rhs_expression) == squash(&zf) {
            continue;
        }
        let following_call = re(&format!(r"\s*{IDENT}\s*\(")).match_at(slice(c, hit[1].unwrap(), c.len()), 0).is_some();
        sites.push((hit, following_call));
    }
    if !(2..=16).contains(&sites.len()) {
        return Some(vec![]);
    }
    let mut result: Out = vec![];
    for (zero_first, preserve_call) in [(false, true), (false, false), (true, true), (true, false)] {
        let mut edits: Vec<Edit> = vec![];
        for (hit, following_call) in &sites {
            let x_zero = group(c, hit, 4) == cs("0").as_slice();
            if (preserve_call && *following_call) || x_zero == zero_first {
                continue;
            }
            let (as_, ae) = span(hit, 1);
            let (bs, be) = span(hit, 6);
            let mut t = slice(source, bs, be).to_vec();
            t.extend_from_slice(group(source, hit, 5));
            t.extend_from_slice(slice(source, as_, ae));
            edits.push((hit[0].unwrap(), hit[1].unwrap(), t));
        }
        if !edits.is_empty() {
            result.push((FAMILIES[2].to_string(), edit(source, &edits)));
        }
    }
    Some(dedupe(result))
}

/// `counter_storage(source, name, header, arch, asm)`.
pub fn counter_storage(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, asm: &[char]) -> R {
    let Some(model) = part(source, name, header).ok()? else { return Some(vec![]) };
    if !mips(arch) {
        return Some(vec![]);
    }
    let mp = model.part.as_ref().unwrap();
    let c = &mp.clean;
    let anchors = indexed_bases(asm).0;
    let pattern = re(&format!(
        r"\bu8\s+({IDENT})\s*=\s*(D_[0-9A-Fa-f]{{8}})\s*;\s*({})\s*=\s*({});\s*\2\s*=\s*\1\s*\+\s*1;",
        access_re(),
        field_re()
    ));
    let mut result: Out = vec![];
    for hit in finditer(&pattern, c, mp.opening + 1, mp.end) {
        let root_name = st(group(c, &hit, 2));
        let counter = root(&model, &root_name);
        let target = access(&model, group(c, &hit, 3))?;
        let (Some(counter), Some(target)) = (counter, target) else { continue };
        let address = i128::from_str_radix(&root_name[2..], 16).ok()?;
        if counter.typ != "u8"
            || !counter.dims.is_empty()
            || target.typ != "u32"
            || !target.dims.is_empty()
            || !anchors.contains(&(address as i64))
            || (counter.volatile && target.volatile)
        {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let mut broke = false;
        for value in [counter, &target] {
            if value.volatile {
                continue;
            }
            let (a, b) = value.declaration?;
            let text = slice(source, a, b);
            let Some(q) = re(r"\b(?:u8|u32)\b").search(text, 0) else { broke = true; break };
            edits.push((a + q[0].unwrap(), a + q[0].unwrap(), cs("volatile ")));
        }
        if !broke && !edits.is_empty() {
            result.push((FAMILIES[3].to_string(), edit(source, &edits)));
        }
    }
    result.truncate(2);
    Some(result)
}

/// `conversion_orders(source, name, header, arch, asm)`.
pub fn conversion_orders(source: &[char], name: &[char], header: &[char], _arch: Option<&[char]>, _asm: &[char]) -> R {
    let Some(model) = part(source, name, header).ok()? else { return Some(vec![]) };
    let mp = model.part.as_ref().unwrap();
    let c = &mp.clean;
    let (acc, fld) = (access_re(), field_re());
    let pattern = format!(
        r"((?P<temp>{IDENT})\s*=\s*\(\s*(?:f32|float)\s*\)(?P<obj>{acc})\.(?P<word>{IDENT});)(?P<gap>\s*\n[ \t]*)((?P=obj)\.(?P<byte>{IDENT})\s*=\s*(?P<rhs>{fld});)"
    );
    // groups: a=1 temp=2 obj=3 word=4 gap=5 b=6 byte=7 rhs=8
    let mut changes: Vec<Edit> = vec![];
    for hit in finditer(&re(&pattern), c, mp.opening + 1, mp.end) {
        let g = |k: usize| group(c, &hit, k);
        let join = |k: usize| -> Text { let mut t = g(3).to_vec(); t.push('.'); t.extend_from_slice(g(k)); t };
        let (word, byte, rhs) = (access(&model, &join(4))?, access(&model, &join(7))?, access(&model, g(8))?);
        let temp = root(&model, &st(g(2)));
        let (Some(word), Some(byte), Some(rhs), Some(temp)) = (word, byte, rhs, temp) else { continue };
        if !["f32", "float"].contains(&temp.typ.as_str())
            || temp.volatile
            || word.typ != "u32"
            || !word.dims.is_empty()
            || byte.size != 1
            || byte.volatile
            || rhs.volatile
            || (word.offset < byte.offset + byte.size && byte.offset < word.offset + word.size)
        {
            continue;
        }
        let (as_, ae) = span(&hit, 1);
        let (bs, be) = span(&hit, 6);
        let mut t = slice(source, bs, be).to_vec();
        t.extend_from_slice(group(source, &hit, 5));
        t.extend_from_slice(slice(source, as_, ae));
        changes.push((hit[0].unwrap(), hit[1].unwrap(), t));
    }
    Some(if changes.is_empty() { vec![] } else { vec![(FAMILIES[9].to_string(), edit(source, &changes))] })
}

/// `index_widths(source, name, header, arch, asm)`.
pub fn index_widths(source: &[char], name: &[char], header: &[char], _arch: Option<&[char]>, _asm: &[char]) -> R {
    let Some(model) = part(source, name, header).ok()? else { return Some(vec![]) };
    let mp = model.part.as_ref().unwrap();
    let c = &mp.clean;
    let mut result: Out = vec![];
    for hit in finditer(&re(&format!(r"\bu16\s+({IDENT})\s*=\s*({IDENT})\s*;")), c, mp.opening + 1, mp.end) {
        let (variable, rhs) = (st(group(c, &hit, 1)), st(group(c, &hit, 2)));
        let tail = slice(c, hit[1].unwrap(), mp.end);
        let Some(value) = root(&model, &rhs) else { continue };
        if value.typ != "u16"
            || value.volatile
            || !value.dims.is_empty()
            || value.pointer
            || has(&format!(r"(?<!&)&\s*{variable}\b|\b{variable}\s*(?:\+\+|--|[+*/%&|^-]?=(?!=))|\bsizeof\b"), tail)
        {
            continue;
        }
        let uses = re(&format!(r"\b{variable}\b")).find_all(tail);
        let bad = uses.iter().any(|u| {
            let before = super::pattern_repairs::rstrip(&tail[..u[0].unwrap()]);
            let after = super::pattern_repairs::lstrip(&tail[u[1].unwrap()..]);
            before.last() != Some(&'[') || after.first() != Some(&']')
        });
        if uses.is_empty() || bad {
            continue;
        }
        result.push((FAMILIES[4].to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&format!("u32 {variable} = {rhs} & 0xFFFF;")))])));
    }
    result.truncate(2);
    Some(result)
}

/// `operand_orders(source, name, header, arch, asm)`.
pub fn operand_orders(source: &[char], name: &[char], header: &[char], _arch: Option<&[char]>, _asm: &[char]) -> R {
    let Some(model) = part(source, name, header).ok()? else { return Some(vec![]) };
    let mp = model.part.as_ref().unwrap();
    let c = &mp.clean;
    let mut groups: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&re(&format!(r"\b({IDENT}->{IDENT})\[({IDENT})\]")), c, mp.opening + 1, mp.end) {
        let base = access(&model, group(c, &hit, 1))?;
        let index = root(&model, &st(group(c, &hit, 2)));
        let (Some(base), Some(index)) = (base, index) else { continue };
        if !base.dims.is_empty() && !base.volatile && !index.volatile && !index.pointer {
            let key = group(c, &hit, 1).to_vec();
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some(g) => g.1.push(hit),
                None => groups.push((key, vec![hit])),
            }
        }
    }
    groups.sort_by_key(|(_, h)| std::cmp::Reverse(h.len()));
    let mut result: Out = vec![];
    for (_, hits) in groups.iter().take(2) {
        if hits.len() >= 2 {
            let edits: Vec<Edit> = hits
                .iter()
                .map(|h| (h[0].unwrap(), h[1].unwrap(), cs(&format!("{}[{}]", st(group(c, h, 2)), st(group(c, h, 1))))))
                .collect();
            result.push((FAMILIES[5].to_string(), edit(source, &edits)));
        }
    }
    Some(result)
}

/// `_COMMENT_OR_STRING.sub(...)` that keeps character literals and blanks comments and strings (newlines kept).
fn visible_text(t: &[char]) -> Text {
    let n = t.len();
    let mut out = t.to_vec();
    let mut i = 0;
    while i < n {
        let c = t[i];
        let mut end: Option<usize> = None;
        let mut keep = false;
        if c == '/' && i + 1 < n && t[i + 1] == '/' {
            let mut j = i + 2;
            while j < n && t[j] != '\n' {
                j += 1;
            }
            end = Some(j);
        } else if c == '/' && i + 1 < n && t[i + 1] == '*' {
            let mut j = i + 2;
            while j + 1 < n {
                if t[j] == '*' && t[j + 1] == '/' {
                    end = Some(j + 2);
                    break;
                }
                j += 1;
            }
        } else if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < n {
                if t[j] == c {
                    end = Some(j + 1);
                    break;
                }
                if t[j] == '\\' {
                    if j + 1 < n { j += 2 } else { break }
                } else {
                    j += 1;
                }
            }
            keep = c == '\'';
        }
        match end {
            Some(e) => {
                if !keep {
                    for k in i..e {
                        if t[k] != '\n' {
                            out[k] = ' ';
                        }
                    }
                }
                i = e;
            }
            None => i += 1,
        }
    }
    out
}

fn permutations(items: &[Text]) -> Vec<Vec<Text>> {
    fn go(items: &[Text], used: &mut Vec<bool>, cur: &mut Vec<Text>, out: &mut Vec<Vec<Text>>) {
        if cur.len() == items.len() {
            out.push(cur.clone());
            return;
        }
        for i in 0..items.len() {
            if !used[i] {
                used[i] = true;
                cur.push(items[i].clone());
                go(items, used, cur, out);
                cur.pop();
                used[i] = false;
            }
        }
    }
    let mut out = vec![];
    go(items, &mut vec![false; items.len()], &mut vec![], &mut out);
    out
}

/// `byte_cases(source, name, header, arch, asm)`.
pub fn byte_cases(source: &[char], name: &[char], header: &[char], _arch: Option<&[char]>, _asm: &[char]) -> R {
    let Some(model) = part(source, name, header).ok()? else { return Some(vec![]) };
    let mp = model.part.as_ref().unwrap();
    let assignment = format!(r"({IDENT})\s*=\s*({IDENT})\[([0-9]+)\]\s*-\s*('[^'\\]')\s*;");
    let visible = visible_text(source);
    let region = slice(&visible, mp.opening + 1, mp.end);
    let mut result: Out = vec![];
    for hit in re(&format!(r"{assignment}\s*\n[ \t]*{assignment}")).find_all(region) {
        let g = |k: usize| st(group(region, &hit, k));
        let (first, base, index, constant, second, base2, index2, constant2) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8));
        let Some(value) = root(&model, &base) else { continue };
        if first == second || base != base2 || value.typ != "char" || value.volatile || value.dims.len() != 1 {
            continue;
        }
        if root(&model, &first).is_none() || root(&model, &second).is_none() {
            continue;
        }
        let big = |s: &str| s.parse::<i128>().map_or(true, |v| v >= value.dims[0]);
        if big(&index) || big(&index2) {
            continue;
        }
        let bad = [&first, &second].iter().any(|k| {
            let r = root(&model, k).unwrap();
            r.volatile || r.pointer || !r.dims.is_empty() || model.macros.contains(k.as_str()) || has(&format!(r"(?<!&)&(?!&)\s*\(*\s*{k}\b"), mp.body())
        });
        if bad {
            continue;
        }
        let mut temp = "__repair_byte".to_string();
        let hay = cs(&(st(source) + &st(header)));
        while has(&format!(r"\b{temp}\b"), &hay) {
            temp.push('_');
        }
        let at = mp.opening + 1;
        let text = format!(
            "{{ char {temp} = {base}[{index}]; {first} = {temp} - {constant}; {temp} = {base}[{index2}]; {second} = {temp} - {constant2}; }}"
        );
        result.push((FAMILIES[6].to_string(), edit(source, &[(at + hit[0].unwrap(), at + hit[1].unwrap(), cs(&text))])));
        break;
    }
    let ident_start = re(IDENT);
    let assign_full = format!("{assignment}");
    for case in re(r"\bcase\s+[^:;{}]+:\s*([^{}:]+?)\bbreak\s*;").find_all(region) {
        let body = group(region, &case, 1);
        let statements = re_m(&format!(r"^[ \t]*({IDENT}\s*=\s*[^;{{}}]+;)")).find_all(body);
        let heads: Vec<Text> = statements
            .iter()
            .map(|m| {
                let t = group(body, m, 1);
                let h = ident_start.match_at(t, 0).unwrap();
                t[..h[1].unwrap()].to_vec()
            })
            .collect();
        let distinct: BTreeSet<&Text> = heads.iter().collect();
        if statements.len() != 3 || distinct.len() != 3 {
            continue;
        }
        let mut remainder = body.to_vec();
        for s in statements.iter().rev() {
            remainder = [&remainder[..s[0].unwrap()], &remainder[s[1].unwrap()..]].concat();
        }
        if !strip(&remainder).is_empty() {
            continue;
        }
        let reads: Vec<Option<Vec<Option<usize>>>> = statements.iter().map(|m| full(&assign_full, group(body, m, 1))).collect();
        let zero_assign = statements.iter().any(|m| full(&format!(r"{IDENT}\s*=\s*0;"), group(body, m, 1)).is_some());
        if reads.iter().filter(|r| r.is_some()).count() != 2 || !zero_assign {
            continue;
        }
        let arrays: BTreeSet<Text> = reads.iter().zip(&statements).filter_map(|(r, m)| r.as_ref().map(|r| group(group(body, m, 1), r, 2).to_vec())).collect();
        if arrays.len() != 1 {
            continue;
        }
        let Some(array) = root(&model, &st(arrays.iter().next().unwrap())) else { continue };
        if array.volatile || array.typ != "char" || array.dims.len() != 1 {
            continue;
        }
        let bad = heads.iter().any(|v| {
            let vs = st(v);
            match root(&model, &vs) {
                None => true,
                Some(r) => r.volatile || !r.dims.is_empty() || r.pointer || has(&format!(r"(?<!&)&(?!&)\s*\(*\s*{vs}\b"), mp.body()),
            }
        });
        if bad {
            continue;
        }
        let case_start = case[2].unwrap();
        let a = mp.opening + 1 + case_start + statements[0][2].unwrap();
        let b = mp.opening + 1 + case_start + statements[2][3].unwrap();
        let before = slice(source, 0, a);
        let indent = st(&before[re(r"[ \t]*$").search(before, 0).unwrap()[0].unwrap()..]);
        let original: Vec<Text> = statements.iter().map(|m| group(body, m, 1).to_vec()).collect();
        let mut orders: Vec<Vec<Text>> = vec![original.iter().rev().cloned().collect()];
        orders.extend(permutations(&original));
        let mut seen: Vec<Vec<Text>> = vec![];
        for ordered in orders {
            if seen.contains(&ordered) {
                continue;
            }
            seen.push(ordered.clone());
            let joined = ordered.iter().map(|t| st(t)).collect::<Vec<_>>().join(&format!("\n{indent}"));
            let text = cs(&joined);
            if text != slice(source, a, b) {
                result.push((FAMILIES[7].to_string(), edit(source, &[(a, b, text)])));
            }
        }
        break;
    }
    result.truncate(6);
    Some(result)
}

fn find_family(v: &Out, family: &str) -> Vec<Text> {
    v.iter().filter(|(f, _)| f == family).map(|(_, t)| t.clone()).collect()
}

/// `sequences(source, name, header, arch, asm)`.
pub fn sequences(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, asm: &[char]) -> R {
    if word_captures(source, name, header, arch, asm)?.is_empty() {
        return Some(vec![]);
    }
    let mut current = source.to_vec();
    type Gen = fn(&[char], &[char], &[char], Option<&[char]>, &[char]) -> R;
    for generate in [rebase as Gen, word_captures, conversion_orders, counter_storage, index_widths] {
        let choices = generate(&current, name, header, arch, asm)?;
        if let Some(first) = choices.first() {
            current = first.1.clone();
        }
    }
    let captured = find_family(&byte_cases(&current, name, header, arch, asm)?, FAMILIES[6]);
    if let Some(first) = captured.first() {
        current = first.clone();
    }
    let mut cases = vec![current.clone()];
    cases.extend(find_family(&byte_cases(&current, name, header, arch, asm)?, FAMILIES[7]));
    let mut result: Out = vec![];
    for case in &cases {
        let mut orders: Vec<Text> = store_orders(case, name, header, arch, asm)?.into_iter().map(|x| x.1).collect();
        orders.push(case.clone());
        for ordered in &orders {
            let mut operands: Vec<Text> = operand_orders(ordered, name, header, arch, asm)?.into_iter().map(|x| x.1).collect();
            operands.push(ordered.clone());
            for candidate in operands {
                if candidate != source {
                    result.push(("indexed_record_sequence".to_string(), candidate));
                }
                if result.len() >= SEQUENCE_LIMIT {
                    return Some(dedupe(result));
                }
            }
        }
    }
    Some(dedupe(result))
}

/// `variants(source, name, header='', arch=None, asm='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, asm: &[char]) -> R {
    type Gen = fn(&[char], &[char], &[char], Option<&[char]>, &[char]) -> R;
    let functions: [Gen; 8] = [rebase, word_captures, conversion_orders, store_orders, counter_storage, index_widths, operand_orders, byte_cases];
    let mut result: Out = vec![];
    for f in functions {
        result.extend(f(source, name, header, arch, asm)?);
    }
    let mut all = sequences(source, name, header, arch, asm)?;
    all.extend(result.into_iter().take(LIMIT));
    Some(dedupe(all))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let which = name.strip_prefix("indexed_record_repairs.")?;
    type Gen = fn(&[char], &[char], &[char], Option<&[char]>, &[char]) -> R;
    let f: Gen = match which {
        "rebase" => rebase,
        "word_captures" => word_captures,
        "store_orders" => store_orders,
        "counter_storage" => counter_storage,
        "conversion_orders" => conversion_orders,
        "index_widths" => index_widths,
        "operand_orders" => operand_orders,
        "byte_cases" => byte_cases,
        "variants" => variants,
        "sequences" => sequences,
        _ => return None,
    };
    if a.len() != 5 || a[0] == "none" || a[1] == "none" || a[2] == "none" || a[4] == "none" {
        return Some("ni".into());
    }
    let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
    Some(match f(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref(), &text(a[4])) {
        Some(r) => list(&r, |(fam, t)| tuple(&[s(&cs(fam)), s(t)])),
        None => "ni".into(),
    })
}
