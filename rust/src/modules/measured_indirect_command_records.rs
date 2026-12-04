//! measured_indirect_command_records.py: a forwarded argument and the measured two-word command cursor.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`.
use super::integer_repair_support::{edit, view};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, find_text, re, slice};
use super::{cs, escape};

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
    if !(25..=40).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target_lines = normalized_integer_lines(&lefts)?;
    let target: Text = target_lines.join(&'\n');
    let target_re = re(r"lw \$v0, 60\(\$v1\)\nlw \$v0, 4\(\$v0\)\njalr \$v0\naddiu \$a1, \$a1, 8\nmove \$v1, \$v0\nmove \$a1, \$v1\naddiu \$v1, \$v1, 8\nlui \$a2, 3072\nori \$a2, \$a2, 32767\nlui \$a0, 1984\nori \$a0, \$a0, 1248\nlui \$a3, 2352\nori \$a3, \$a3, 1616\naddiu \$v0, \$v1, 8\nsw \$a2, \(\$a1\)\nsw \$a0, 4\(\$a1\)\nsw \$a2, \(\$v1\)\nlw \$ra, 16\(\$sp\)\nsw \$a3, 4\(\$v1\)");
    let witness = target_re.search(&target, 0);
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate: Text = normalized_integer_lines(&rights)?.join(&'\n');
    if witness.is_none() || !contains(&candidate, "jalr $v0\naddiu $a0, $a1, 8") {
        return none;
    }
    let Some(call_at) = target_lines.iter().position(|l| l[..] == cs("jalr $v0")[..]) else { return None };
    let before = re(r"(?:move|lui|lw|addiu|addu|andi|ori) \$a0,");
    if target_lines[..call_at].iter().any(|l| before.match_at(l, 0).is_some()) {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return none,
    };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_cmd)\b").search(&part.clean, 0).is_some() || re(r"\b__repair_cmd\b").search(header, 0).is_some() {
        return none;
    }
    part.end = end;
    let shp = shape(
        "void *@first; void *@second; ((@record*)@dest)->field_0 = 0x020004E0; ((@record*)@dest)->field_4 = 0x2E0; @first = M2C_FIELD(M2C_FIELD(@global, void **, 0x3C), void *(**)(void *), 4)(@dest + 8); @second = @first + 8; M2C_FIELD(@first, s32 *, 0) = 0x0C007FFF; M2C_FIELD(@first, s32 *, 4) = 0x07C004E0; M2C_FIELD(@second, s32 *, 4) = 0x09300650; M2C_FIELD(@first, s32 *, 8) = 0x0C007FFF; return @second + 8;",
        &[],
    );
    let body = collapse(part.body());
    let Some(d) = shp.match_at(&body, 0) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&format!(r"\bs32\s+{}\s*\(\s*s32\s+(?P<arg>\w+)\s*,\s*void\s*\*\s*{}\s*\)\s*$", esc(name), esc(&dg("dest"))));
    let Some(sig) = sig_re.search(head, 0) else { return none };
    let arg = named(&sig_re, head, &sig, "arg").unwrap().to_vec();
    let global = dg("global");
    let mut hi = cs("%hi(");
    hi.extend_from_slice(&global);
    hi.push(')');
    if ["__repair_p", "__repair_out", "__repair_first", "__repair_second"].iter().any(|x| arg[..] == cs(x)[..])
        || re(&format!(r"\bextern\s+void\s*\*\s*{}\s*;", esc(&global))).search(head, 0).is_none()
        || find_text(&target, &hi, 0).is_none()
    {
        return none;
    }
    let typedef = format!(r"typedef\s+struct\s*{{\s*int\s+field_0\s*;\s*int\s+field_4\s*;\s*}}\s*{}\s*;", esc(&dg("record")));
    if re(&typedef).search(head, 0).is_none() {
        return none;
    }
    let original = slice(source, part.opening + 1, part.end - 1);
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") {
        return none;
    }
    let new_body = format!(
        "\n    typedef struct {{ u32 w0, w1; }} __repair_cmd;\n    __repair_cmd *__repair_p = {}, *__repair_out;\n\n    __repair_p->w0 = 0x020004E0;\n    __repair_p->w1 = 0x2E0;\n    __repair_out = M2C_FIELD(M2C_FIELD({}, void **, 0x3C), void *(**)(s32, void *), 4)({}, __repair_p + 1);\n    {{ __repair_cmd *__repair_first = __repair_out++;\n      __repair_first->w0 = 0x0C007FFF; __repair_first->w1 = 0x07C004E0; }}\n    {{ __repair_cmd *__repair_second = __repair_out++;\n      __repair_second->w0 = 0x0C007FFF; __repair_second->w1 = 0x09300650; }}\n    return (s32) __repair_out;\n",
        st(&dg("dest")),
        st(&global),
        st(&arg)
    );
    Some(vec![("measured_indirect_command_records".to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&new_body))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_indirect_command_records.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
