//! measured_varbyte_lookup.py: recover a variable-byte table index and an observed forwarded argument.
//! Public: [`variants`]`(source, name, header, rows, asm)`; `rows` are `(tag, left, right)`. The final step calls the Rust
//! port of `passthrough_argument_repairs.variants` (the Python test monkeypatches it, the generator's `WRAPPERS` does not).
//! `None` (`ni`): the Python raises (non-ASCII hex digit in `normalized_integer_lines`, a failure of the entry-path walk).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::passthrough_argument_repairs;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn g<'a>(r: &Regex, c: &[Option<usize>], t: &'a [char], n: &str) -> &'a [char] {
    group(t, c, r.names[n])
}
fn body_re() -> Regex {
    re(&format!(
        r"(?:\s*u8\s+(?P<index>{IDENT})\s*;\s*void\s*\*\s*(?P<cursor>{IDENT})\s*;\s*(?P=cursor)\s*=\s*\(\s*void\s*\*\s*\)\s*\(\s*(?P<src>{IDENT})\s*\)\s*;\s*(?P=cursor)\s*=\s*\(\s*void\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*(?P=cursor)\s*\+\s*\(\s*s32\s*\)\s*\(\s*1\s*\)\s*\)\s*;\s*(?P=index)\s*=\s*M2C_FIELD\(\s*(?P=src)\s*,\s*u8\s*\*\s*,\s*0\s*\)\s*;\s*if\s*\(\s*(?P=index)\s*&\s*0[xX]80\s*\)\s*\{{\s*(?P=index)\s*=\s*\(\s*\(\s*(?P=index)\s*&\s*0[xX]7[fF]\s*\)\s*<<\s*8\s*\)\s*\|\s*M2C_FIELD\(\s*(?P=src)\s*,\s*u8\s*\*\s*,\s*1\s*\)\s*;\s*(?P=cursor)\s*\+=\s*1\s*;\s*\}}\s*(?P<call>{IDENT})\s*\(\s*(?P<lookup>M2C_FIELD\(\s*M2C_FIELD\(\s*(?P<dst>{IDENT})\s*,\s*void\s*\*\*\s*,\s*{NUMBER}\s*\)\s*,\s*s32\s*\*\s*,\s*{NUMBER}\s*\)\s*\+\s*\(\s*(?P=index)\s*\*\s*{NUMBER}\s*\))\s*\)\s*;\s*return\s+(?P=cursor)\s*;\s*)\Z"
    ))
}

fn rfind(t: &[char], needle: &[char], end: usize) -> Option<usize> {
    let end = end.min(t.len());
    if needle.len() > end {
        return None;
    }
    (0..=end - needle.len()).rev().find(|&i| t[i..i + needle.len()] == *needle)
}

/// `variants(source, name, header, rows, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let part = view(source, name);
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let Some(part) = part else { return none };
    if re(r"\b(?:volatile|asm|__asm__|goto|setjmp|longjmp)\b").search(&part.clean, 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:u8|u32|s32)\s*;").search(header, 0).is_some()
    {
        return none;
    }
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|x| *x != 0) else { return none };
    let br = body_re();
    let inner = slice(&part.clean, part.opening + 1, end - 1);
    let Some(hit) = br.match_at(inner, 0) else { return none };
    let [index, cursor, src, dst, call] = ["index", "cursor", "src", "dst", "call"].map(|k| g(&br, &hit, inner, k).to_vec());
    let mut set = vec![index.clone(), cursor.clone(), src.clone(), dst.clone(), call.clone()];
    set.sort();
    set.dedup();
    if set.len() != 5 {
        return none;
    }
    let from = rfind(&part.clean, name, part.opening)?;
    let signature = slice(&part.clean, from, part.opening);
    let sig_re = re(&format!(r"\bvoid\s*\*\s*{}\s*,\s*void\s*\*\s*{}\s*\)", e(&dst), e(&src)));
    if sig_re.search(signature, 0).is_none() || re(r"/[*/]|#").search(slice(source, part.opening + 1, end - 1), 0).is_some() {
        return none;
    }
    let macros: Vec<Text> = finditer(&re_m(r"^\s*#\s*define[^\n]*"), &context, 0, context.len()).iter().map(|m| group(&context, m, 0).to_vec()).collect();
    for n in [&index, &cursor, &src, &dst, &call] {
        let w = re(&format!(r"\b{}\b", e(n)));
        if macros.iter().any(|line| w.search(line, 0).is_some()) {
            return none;
        }
    }
    let defs = finditer(&re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*"), &context, 0, context.len());
    if defs.len() != 1 {
        return none;
    }
    let def = group(&context, &defs[0], 0);
    let want = re(r"(?:\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*)\Z");
    if want.match_at(def, 0).is_none() {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = normalized_integer_lines(&lefts)?;
    let prior = normalized_integer_lines(&rights)?;
    let mut jal = cs("jal ");
    jal.extend_from_slice(&call);
    let required: Vec<Text> = ["lbu $v1, ($s0)", "andi $v1, $v1, 127", "lbu $v0, ($s0)", "sll $v1, $v1, 8", "or $v1, $v1, $v0"].iter().map(|s| cs(s)).chain([jal]).collect();
    let pos = |x: &Text| target.iter().position(|l| l == x);
    if !required.iter().all(|r| pos(r).is_some()) || !prior.contains(&cs("lbu $v1, ($a1)")) {
        return none;
    }
    if !(pos(&required[1])? < pos(&required[2])? && pos(&required[2])? < pos(&required[3])? && pos(&required[3])? < pos(&required[4])?) {
        return none;
    }
    let (ls, le) = span(&hit, br.names["lookup"]);
    let lookup: String = slice(source, part.opening + 1 + ls, part.opening + 1 + le).iter().collect();
    let (i, c, s, k) = (st(&index), st(&cursor), st(&src), st(&call));
    let body = format!(
        "\n    u32 {i};\n    u8 *{c};\n\n    {c} = {s};\n    {i} = *{c};\n    {c} += 1;\n    if ({i} & 0x80) {{\n        {i} &= 0x7F;\n        {i} <<= 8;\n        {i} |= *{c};\n        {c} += 1;\n    }}\n    {k}({lookup});\n    return {c};\n"
    );
    let moved = edit(source, &[(part.opening + 1, end - 1, cs(&body))]);
    let mut result = vec![("measured_varbyte_lookup".to_string(), moved.clone())];
    let forwarded = passthrough_argument_repairs::variants(&moved, name, Some(asm), Some(&cs("mips")), header, &[], true, Some(&call), 0, None, &[]).ok()?;
    result.extend(forwarded.into_iter().map(|(_, cand)| ("forwarded_varbyte_lookup".to_string(), cand)));
    Some(result)
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_varbyte_lookup.variants" => {
            if a.len() != 5 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
