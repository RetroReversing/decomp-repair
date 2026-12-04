//! measured_coordinate_staging.py: stage the two source coordinates of a measured fixed-point update.
//! Public: [`variants`]`(source, name, header, rows)`; `rows` are `(tag, left, right)`. `None` (answered `ni`) only where the
//! Python raises or reads what this port does not (a hexadecimal digit `int` accepts that is not ASCII, a number beyond an `i128`).
use super::csource::{blank, strip, sub};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, span};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
pub type Row = (Text, Text, Text);

const FAMILY: &str = "measured_coordinate_staging";

const BLOCK: &str = "
    @origin = M2C_FIELD(M2C_FIELD(&@state, void **, @stateoff), void **, @originoff);
    @coordy = M2C_FIELD(@origin, u16 *, @origy);
    @coordx = (s16) M2C_FIELD(@origin, u16 *, @origx) / 2;
    M2C_FIELD(@dst, u16 *, @dstx) = (u16) (@coordx + ((s32) ((s16) (@coordx - M2C_FIELD(@src, u16 *, @srcx)) * @factor) >> @shift));
    @valuey = (s32) ((s16) @coordy + ((u32) (@coordy << @leftshift) >> @rightshift)) >> 1;
    @object = M2C_FIELD(@dst, void **, @objectoff);
    @result = @valuey + ((s32) ((s16) (@valuey - M2C_FIELD(@src, u16 *, @srcy)) * @factor) >> @shift);
    M2C_FIELD(@dst, s16 *, @dsty) = @result;
";
const NUMBERS: [&str; 13] =
    ["stateoff", "originoff", "origy", "origx", "dstx", "srcx", "factor", "shift", "leftshift", "rightshift", "objectoff", "srcy", "dsty"];

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_shape(template, numbers)` pattern text without the end anchor, then `\ ` -> `\s+` (the module's own `re.compile`).
fn block_regex() -> Regex {
    let text: String = BLOCK.split(|c: char| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut seen, mut i, mut lit) = (String::new(), Vec::<String>::new(), 0, Vec::<char>::new());
    while i < chars.len() {
        if chars[i] == '@' && i + 1 < chars.len() && chars[i + 1].is_ascii_lowercase() {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_lowercase() {
                j += 1;
            }
            out.push_str(&e(&lit));
            lit.clear();
            let key: String = chars[i + 1..j].iter().collect();
            let token = if NUMBERS.contains(&key.as_str()) { super::integer_repair_support::NUMBER } else { IDENT };
            if seen.contains(&key) {
                out.push_str(&format!("(?P={key})"));
            } else {
                out.push_str(&format!("(?P<{key}>{token})"));
                seen.push(key);
            }
            i = j;
        } else {
            lit.push(chars[i]);
            i += 1;
        }
    }
    out.push_str(&e(&lit));
    rx(&[&cs(&out.replace(r"\ ", r"\s+"))], 0)
}

/// `variants(source, name, header, rows)`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&x| x != 0) else { return none };
    let lo = (part.opening + 1).min(source.len());
    let hi = end.saturating_sub(1).min(source.len()).max(lo);
    if re(r"/\*|//|(?m:^\s*#)").search(&source[lo..hi], 0).is_some() {
        return none;
    }
    let body: Text = part.clean[(part.opening + 1).min(part.clean.len())..end.saturating_sub(1).max(part.opening + 1).min(part.clean.len())].to_vec();
    let bre = block_regex();
    let matches = finditer(&bre, &body, 0, body.len());
    if matches.len() != 1 {
        return none;
    }
    let m = &matches[0];
    let (ms, me) = span(m, 0);
    let g = |k: &str| -> Text { group(&body, m, bre.names[k]).to_vec() };
    match rstrip(&body[..ms]).last() {
        Some(';') | Some('{') | Some('}') => {}
        _ => return none,
    }
    let (src, dst) = (g("src"), g("dst"));
    let sigre = re(&format!(r"\bvoid\s+{}\s*\(\s*void\s*\*\s*{}\s*,\s*void\s*\*\s*{}\s*\)\s*$", e(name), e(&src), e(&dst)));
    let roles: Vec<Text> = ["origin", "state", "coordy", "coordx", "dst", "src", "valuey", "object", "result"].iter().map(|k| g(k)).collect();
    let uniq: BTreeSet<&Text> = roles.iter().collect();
    if sigre.search(&part.clean[..part.opening], 0).is_none() || uniq.len() != roles.len() {
        return none;
    }
    let coordy = g("coordy");
    let decl = re_m(&format!(r"^[ \t]*(?P<type>u16|int)\s+{}\s*;", e(&coordy)));
    let decls = finditer(&decl, &body[..ms], 0, ms);
    let word = re(&format!(r"\b{}\b", e(&coordy)));
    if decls.len() != 1 || word.search(&body[me..], 0).is_some() {
        return none;
    }
    if word.find_all(&body).len() != 4 {
        return none;
    }
    let mut off = std::collections::BTreeMap::new();
    for k in ["originoff", "origy", "origx", "srcx", "srcy", "dstx", "dsty", "objectoff"] {
        off.insert(k, integer(&g(k))?);
    }
    if off.values().any(|v| !(0..=32767).contains(v)) || off["srcx"] == off["srcy"] {
        return none;
    }
    let mut lefts: Vec<Text> = vec![];
    for (_, left, _) in rows {
        if !left.is_empty() {
            lefts.push(left.clone());
        }
    }
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let first = format!(
        r"lw \$a3, {}\(\$t2\)\nlhu \$v1, {}\(\$a0\)\nlhu \$v0, {}\(\$a3\)\nlhu \$a0, {}\(\$a0\)\nlhu \$a3, {}\(\$a3\)",
        off["originoff"], off["srcx"], off["origx"], off["srcy"], off["origy"]
    );
    if re(&first).search(&target, 0).is_none() {
        return none;
    }
    let shift = integer(&g("shift"))?;
    let second = format!(r"lw \$a3, {}\(\$a1\)\nsra \$v0, \$v0, {}", off["objectoff"], shift);
    if re(&second).search(&target, 0).is_none() {
        return none;
    }
    let mut ctx_in = header.to_vec();
    ctx_in.push('\n');
    ctx_in.extend_from_slice(source);
    let context = blank(&ctx_in);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")), &context, 0, context.len())
        .iter()
        .map(|x| group(&context, x, 1).to_vec())
        .collect();
    let mut banned: Vec<Text> = roles.clone();
    for t in ["s8", "u8", "s16", "u16", "s32", "u32", "__repair_srcy"] {
        banned.push(cs(t));
    }
    if banned.iter().any(|b| macros.contains(b)) || re_m(r"\b__repair_srcy\b|(?m:^\s*#\s*undef\s+M2C_FIELD\b)").search(&context, 0).is_some() {
        return none;
    }
    for (typ, expected) in [
        ("s8", r"(?:signed\s+)?char"),
        ("s16", r"(?:signed\s+)?short(?:\s+int)?"),
        ("u16", r"unsigned\s+short(?:\s+int)?"),
        ("s32", r"(?:signed\s+)?int"),
        ("u32", r"unsigned\s+int"),
    ] {
        let aliases = finditer(&re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{typ}\s*;")), &context, 0, context.len());
        if aliases.len() != 1 {
            return none;
        }
        let a = strip(group(&context, &aliases[0], 1)).to_vec();
        if super::wave3_m_util::fullmatch(&[&cs(expected)], 0, &a).is_none() {
            return none;
        }
    }
    let mac = finditer(&re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s+([^\n]+)"), &context, 0, context.len());
    if mac.len() != 1 {
        return none;
    }
    let squeezed = sub(&re(r"\s+"), group(&context, &mac[0], 1), &[]);
    if squeezed != cs("(*(type_ptr)((s8*)(expr)+(offset)))") {
        return none;
    }
    let s = |k: &str| st(&g(k));
    let (origin, cy, cx, vy, obj, result) = (s("origin"), s("coordy"), s("coordx"), s("valuey"), s("object"), s("result"));
    let (dst_s, src_s, state) = (st(&dst), st(&src), s("state"));
    let block = format!(
        "{origin} = M2C_FIELD(M2C_FIELD(&{state}, void **, {}), void **, {});
    {cx} = (s16) M2C_FIELD({origin}, u16 *, {}) / 2;
    {cy} = M2C_FIELD({origin}, u16 *, {});
    __repair_srcy = M2C_FIELD({src_s}, u16 *, {});
    M2C_FIELD({dst_s}, u16 *, {}) = (u16) ({cx} + ((s32) ((s16) ({cx} - M2C_FIELD({src_s}, u16 *, {})) * {}) >> {}));
    {vy} = (s32) ((s16) {cy} + ((u32) ({cy} << {}) >> {})) >> 1;
    {result} = {vy} + ((s32) ((s16) ({vy} - __repair_srcy) * {}) >> {});
    {obj} = M2C_FIELD({dst_s}, void **, {});
    M2C_FIELD({dst_s}, s16 *, {}) = {result};",
        s("stateoff"), s("originoff"), s("origx"), s("origy"), s("srcy"), s("dstx"), s("srcx"), s("factor"), s("shift"),
        s("leftshift"), s("rightshift"), s("factor"), s("shift"), s("objectoff"), s("dsty"),
    );
    let offset = part.opening + 1;
    let mut changes = vec![(offset, offset, cs("\n    u16 __repair_srcy;")), (offset + ms, offset + me, cs(&block))];
    let (ts, te) = span(&decls[0], decl.names["type"]);
    if group(&body, &decls[0], decl.names["type"]) == &cs("u16")[..] {
        changes.push((offset + ts, offset + te, cs("int")));
    }
    Some(vec![(FAMILY.to_string(), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_coordinate_staging.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
