//! measured_carried_loop_test.py: a bounded loop whose draft carries a synthetic first-iteration test.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn collapse(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}
fn strip_ws(t: &[char]) -> Text {
    t.iter().copied().filter(|c| !crate::scan::py_isspace(*c)).collect()
}

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate: Text = normalized_integer_lines(&rights)?.join(&'\n');
    let part = view(source, name);
    let target_re = re(r"and \$s3, \$v1, \$v0\nmove \$s2, \$a0\nsltiu \$v0, \$s0, 2\nbnez \$v0, [^\n]+\nmove \$a0, \$s1\nbeql \$s3, \$zero, [^\n]+\naddiu \$s0, \$s0, 1\nmove \$a0, \$s1\njal ");
    let cand_re = re(r"and \$s3, \$v1, \$v0\naddiu \$v1, \$zero, 1\nmove \$s2, \$a0\nbnez \$v1, [^\n]+\nmove \$a0, \$s1\nbeql \$s3, \$zero, ");
    let Some(part) = part else { return none };
    if target_re.search(&target, 0).is_none() || cand_re.search(&candidate, 0).is_none() {
        return none;
    }
    let body_shape = shape(
        "s32 @flag; s32 @mode; s32 @carry; u32 @index; u8 @count; @count = M2C_FIELD(M2C_FIELD(&@source, void **, @srcoff), u8 *, @byteoff); @mode = M2C_FIELD(@obj, s32 *, @modeoff); @index = 1; if (@count != 0) { @flag = (@mode != 0) & (@mode != @modeval); @carry = 1U < 2U; do { if (@carry == 0) { if (@flag != 0) { goto @label; } } else { @label: M2C_FIELD(&@dest, s32 *, @destoff) = @call(@obj, @index & 0xFF); @next(@obj); } @index += 1; @carry = @index < 2U; } while (@count >= @index); }",
        &["srcoff", "byteoff", "modeoff", "modeval", "destoff"],
    );
    let body = collapse(part.body());
    let Some(d) = body_shape.match_at(&body, 0) else { return none };
    let sp = find(source, name)?;
    let sig_re = re(&format!(r"(?:\s*void\s+{}\s*\(\s*void\s*\*\s*({})\s*\)\s*)\Z", st(&escape(name)), IDENT));
    let head = slice(&part.clean, sp.0, part.opening);
    let Some(sig) = sig_re.match_at(head, 0) else { return none };
    let dg = |n: &str| named(&body_shape, &body, &d, n).unwrap().to_vec();
    if group(head, &sig, 1) != &dg("obj")[..] {
        return none;
    }
    let names: Vec<Text> = ["flag", "mode", "carry", "index", "count", "source", "obj", "dest", "call", "next", "label"].iter().map(|k| dg(k)).collect();
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let defs: Vec<Text> = finditer(&re_m(r"^\s*#\s*define\s+M2C_FIELD([^\n]*)"), &context, 0, context.len())
        .iter()
        .map(|h| group(&context, h, 1).to_vec())
        .collect();
    if defs.len() != 1
        || strip_ws(&defs[0]) != cs("(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))")
        || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some()
    {
        return none;
    }
    let blanked = blank(&context);
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let macros: BTreeSet<Text> = finditer(&define, &blanked, 0, blanked.len()).iter().map(|h| group(&blanked, h, 1).to_vec()).collect();
    let unique: BTreeSet<&Text> = names.iter().collect();
    if unique.len() != names.len() || names.iter().any(|n| macros.contains(n)) {
        return none;
    }
    let window = slice(&part.clean, part.opening + 1, part.end - 1);
    let Some(begin) = re(&format!(r"\b{}\s*=\s*1\s*;", st(&escape(&dg("index"))))).search(window, 0) else { return none };
    let start = part.opening + 1 + begin[0].unwrap();
    let stop = part.end - 1;
    if re(r"/\*|//").search(slice(source, start, stop), 0).is_some() {
        return none;
    }
    let (idx, count, mode) = (st(&dg("index")), st(&dg("count")), st(&dg("mode")));
    let text = format!(
        "for ({idx} = 1; {idx} <= {count}; {idx}++) {{\n        if ({idx} < 2U || (({mode} != 0) & ({mode} != {}))) {{\n            M2C_FIELD(&{}, s32 *, {}) = {}({}, {idx} & 0xFF);\n            {}({});\n        }}\n    }}\n",
        st(&dg("modeval")),
        st(&dg("dest")),
        st(&dg("destoff")),
        st(&dg("call")),
        st(&dg("obj")),
        st(&dg("next")),
        st(&dg("obj"))
    );
    Some(vec![("carried_first_iteration_test".to_string(), edit(source, &[(start, stop, cs(&text))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_carried_loop_test.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
