//! measured_packed_quad.py: measured bit-field staging and the low half of a stack argument.
//! `variants(source, name, header, rows, flags, big_endian)`; `rows` are (marker, left, right) triples of str, `flags` an optional
//! list of str. `None` (`ni`): a hexadecimal operand with a non-ASCII digit in `normalized_integer_lines`, or a number `integer` rejects.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{contains, finditer, group, re, re_m, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn collapse(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}

/// `variants(source, name, header, rows, flags, big_endian)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], flags: Option<&[Text]>, big_endian: bool) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let has = |f: &str| flags.map_or(false, |l| l.iter().any(|x| *x == cs(f)));
    if !big_endian || !(has("-mgp32") || has("-mabi=32")) || ["-mgp64", "-m64", "-mabi=64", "-mabi=n32", "-mabi=eabi"].iter().any(|f| has(f)) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(r"andi \$a1, \$a1, 31\nsll \$a1, \$a1, 17\nandi \$a2, \$a2, 31\nsll \$a2, \$a2, 9\nor \$a2, \$a1, \$a2\nandi \$a3, \$a3, 31\nsll \$a3, \$a3, 1\nor \$a2, \$a2, \$a3\nlui \$v0, 1792\nor \$a2, \$a2, \$v0\nsw \$a2, \(\$v1\)\nlhu \$v0, 18\(\$sp\)\nsll \$a3, \$a3, 8\nor \$a1, \$a1, \$a3");
    if target_re.search(&target, 0).is_none() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let original = slice(source, part.opening + 1, part.end.saturating_sub(1));
    if ["/*", "//", "#"].iter().any(|m| contains(original, m)) {
        return none;
    }
    let shp = shape(
        "s32 @high; s32 @bits; void *@cursor; @cursor = M2C_FIELD(@obj, void **, @offset); @high = (@a & 0x1F) << 0x11; @bits = (@c & 0x1F) * 2; ((@record*)@cursor)->field_0 = (s32) (@high | ((@b & 0x1F) << 9) | @bits | 0x07000000); ((@record*)@cursor)->field_4 = (s32) (@high | (@bits << 8) | ((@d & 0x1F) * 2)); M2C_FIELD(@obj, void **, @offset) = (void *) (M2C_FIELD(@obj, void **, @offset) + 8);",
        &["offset"],
    );
    let body = collapse(part.body());
    let Some(d) = shp.match_at(&body, 0) else { return none };
    let m = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&format!(
        r"\bvoid\s+{}\s*\(\s*void\s*\*\s*{}\s*,\s*s32\s+{}\s*,\s*s32\s+{}\s*,\s*s32\s+{}\s*,\s*(?P<type>u16)\s+{}\s*\)\s*$",
        esc(name),
        st(&m("obj")),
        st(&m("a")),
        st(&m("b")),
        st(&m("c")),
        st(&m("d"))
    ));
    let Some(sig) = sig_re.search(head, 0) else { return none };
    let mut outside = part.clean[..sig[0].unwrap()].to_vec();
    outside.extend_from_slice(&part.clean[part.end.min(part.clean.len())..]);
    outside.push('\n');
    outside.extend(blank(header));
    if re(&format!(r"\b{}\s*\(", esc(name))).search(&outside, 0).is_some() {
        return none;
    }
    let names = ["obj", "a", "b", "c", "d", "high", "bits", "cursor", "record"];
    let uniq: BTreeSet<Text> = names.iter().map(|k| m(k)).collect();
    let mut hay = part.clean.clone();
    hay.push('\n');
    hay.extend_from_slice(header);
    if uniq.len() != names.len() || re(r"\b__repair_(?:word|index)\b").search(&hay, 0).is_some() {
        return none;
    }
    let mut ctx = source.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(header);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")), &ctx, 0, ctx.len()).iter().map(|h| group(&ctx, h, 1).to_vec()).collect();
    if names.iter().any(|k| macros.contains(&m(k))) {
        return none;
    }
    let offset = integer(&m("offset"))?;
    if re(&format!(r"\blw \$v1, {offset}\(\$a0\)")).search(&target, 0).is_none() || re(&format!(r"\bsw \$v1, {offset}\(\$a0\)")).search(&target, 0).is_none() {
        return none;
    }
    let (obj, high, bits, cursor, off) = (st(&m("obj")), st(&m("high")), st(&m("bits")), st(&m("cursor")), st(&m("offset")));
    let (a, b, c, dd) = (st(&m("a")), st(&m("b")), st(&m("c")), st(&m("d")));
    let text = format!(
        "\n    s32 *{cursor} = M2C_FIELD({obj}, s32 **, {off});\n    s32 {high};\n    s32 __repair_word;\n    s32 {bits};\n    {high} = ({a} & 0x1F) << 17;\n    __repair_word = {high} | (({b} & 0x1F) << 9);\n    {bits} = {c} & 0x1F;\n    {bits} = {bits} << 1;\n    __repair_word = __repair_word | {bits};\n    {cursor}[0] = __repair_word | 0x07000000;\n    {bits} = {bits} << 8;\n    {high} |= {bits};\n    {high} |= (((u16 *)&{dd})[1] & 0x1F) << 1;\n    {cursor}[1] = {high};\n    {cursor} = (s32 *)((char *)M2C_FIELD({obj}, void **, {off}) + 8);\n    M2C_FIELD({obj}, void **, {off}) = {cursor};\n"
    );
    let (ts, te) = (sig[2 * sig_re.names["type"]].unwrap(), sig[2 * sig_re.names["type"] + 1].unwrap());
    Some(vec![("measured_packed_quad".to_string(), edit(source, &[(ts, te, cs("s32")), (part.opening + 1, part.end - 1, cs(&text))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_packed_quad.variants" => {
            if a.len() != 6 || a[..4].iter().any(|x| *x == "none") || a[5] == "none" {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let flags: Option<Vec<Text>> = (a[4] != "none").then(|| items(a[4]).iter().map(|f| text(f)).collect());
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, flags.as_deref(), boolean(a[5]));
            let Some(r) = r else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
