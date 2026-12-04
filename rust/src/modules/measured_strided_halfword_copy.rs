//! measured_strided_halfword_copy.py: a measured two-dimensional strided halfword copy.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`, or a number `integer` rejects.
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

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    if re(r"lhu \$v0, \(\$s0\)\nsh \$v0, \(\$a1\)").search(&target, 0).is_none() {
        return none;
    }
    if !contains(&target, "addiu $s0, $s0, 4") || !contains(&target, "addiu $a1, $a1, 2") {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let original = slice(source, part.opening + 1, part.end.saturating_sub(1));
    if ["/*", "//", "#"].iter().any(|m| contains(original, m)) {
        return none;
    }
    let shp = shape(
        "s32 @row; s32 @col; char *@dst; char *@src; @src = @arg; @dst = @callee(@global); @row = 0; if (M2C_FIELD(@global, s16 *, @height) > 0) { do { @col = 0; if (M2C_FIELD(@global, s16 *, @width) > 0) { @label: { *(u16 *)@dst = *(u16 *)@src; @src += 4; @col += 1; @dst += 2; } if (@col < M2C_FIELD(@global, s16 *, @width)) goto @label; } @row += 1; @src += @skip; } while (@row < M2C_FIELD(@global, s16 *, @height)); }",
        &["height", "width", "skip"],
    );
    let body = collapse(part.body());
    let Some(d) = shp.match_at(&body, 0) else { return none };
    let m = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let head = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bvoid\s+{}\s*\(\s*u16\s*\*\s*{}\s*\)\s*$", esc(name), st(&m("arg")))).search(head, 0).is_none() {
        return none;
    }
    let names = ["row", "col", "dst", "src", "arg", "callee", "global"];
    let uniq: BTreeSet<Text> = names.iter().map(|k| m(k)).collect();
    if uniq.len() != names.len() {
        return none;
    }
    let mut ctx = source.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(header);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")), &ctx, 0, ctx.len()).iter().map(|h| group(&ctx, h, 1).to_vec()).collect();
    if names.iter().any(|k| macros.contains(&m(k))) {
        return none;
    }
    let skip = integer(&m("skip"))?;
    if !(0 < skip && skip <= 32767) || skip % 2 != 0 || !contains(&target, &format!("addiu $s0, $s0, {skip}")) {
        return none;
    }
    for key in ["height", "width"] {
        let off = integer(&m(key))?;
        if re(&format!(r"\blh \$\w+, {off}\(\$\w+\)")).search(&target, 0).is_none() {
            return none;
        }
    }
    let callee = esc(&m("callee"));
    if re(&format!(r"\bjal {callee}\b")).search(&target, 0).is_none() {
        return none;
    }
    let mut hay = head.to_vec();
    hay.push('\n');
    hay.extend_from_slice(header);
    if re(&format!(r"\bu16\s*\*\s*{callee}\s*\(")).search(&hay, 0).is_none() {
        return none;
    }
    if re(&format!(r"lui \$\w+, %hi\({}\)", esc(&m("global")))).search(&target, 0).is_none() {
        return none;
    }
    let (row, col, dst, arg, global, height, width) = (st(&m("row")), st(&m("col")), st(&m("dst")), st(&m("arg")), st(&m("global")), st(&m("height")), st(&m("width")));
    let callee = st(&m("callee"));
    let text = format!(
        "\n    s32 {row};\n    s32 {col};\n    u16 *{dst};\n    {dst} = {callee}({global});\n    for ({row} = 0; {row} < M2C_FIELD({global}, s16 *, {height}); {row}++) {{\n        for ({col} = 0; {col} < M2C_FIELD({global}, s16 *, {width}); {col}++) {{\n            *{dst}++ = *{arg};\n            {arg} += 2;\n        }}\n        {arg} += {};\n    }}\n",
        skip / 2
    );
    Some(vec![("measured_strided_halfword_copy".to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&text))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_strided_halfword_copy.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
