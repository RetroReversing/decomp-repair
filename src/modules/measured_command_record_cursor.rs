//! measured_command_record_cursor.py: recover the measured two-word command cursor after a call.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`.
use super::integer_repair_support::{edit, view, IDENT};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, re, slice};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn st(t: &[char]) -> String { t.iter().collect() }
fn collapse(t: &[char]) -> Text {
    let s: String = t.iter().collect();
    s.split(|c: char| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().collect()
}
fn has(changes: &[Vec<Text>], a: &str, b: &str) -> bool {
    changes.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b))
}

fn contains(t: &[char], s: &str) -> bool { super::pattern_repairs::contains(t, s) }

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(18..=30).contains(&rows.len()) { return none; }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(&format!(
        r"jal (?P<pull>{IDENT})\nnop\nmove \$v1, \$v0\nmove \$a0, \$v1\nlui \$v0, 3328\nsw \$v0, \(\$a0\)\nlui \$a0, %hi\((?P<global>{IDENT})\)\nlw \$a0, %lo\((?P=global)\)\(\$a0\)\naddiu \$v1, \$v1, 8\nlui \$v0, 1582\nsw \$v0, \(\$v1\)\nlw \$a0, 84\(\$a0\)\naddiu \$v0, \$v1, 8\nlw \$ra, 16\(\$sp\)\nsw \$a0, 4\(\$v1\)"));
    let Some(w) = target_re.search(&target, 0) else { return none };
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate: Text = normalized_integer_lines(&rights)?.join(&'\n');
    if !contains(&candidate, "sw $v0, 8($v1)") || !contains(&candidate, "addiu $v0, $v1, 16") { return none; }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') { Some(e) if e != 0 => e, _ => return none };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_cmd)\b").search(&part.clean, 0).is_some()
        || re(r"\b__repair_cmd\b").search(header, 0).is_some() { return none; }
    part.end = end;
    let shp = shape(
        "void *@first; void *@second; @first = @pull(); ((@record*)@first)->field_0 = 0x0D000000; @second = @first + 8; ((@record*)@first)->field_8 = 0x062E0000; M2C_FIELD(@second, s32 *, 4) = (s32) M2C_FIELD(@global, s32 *, 0x54); return @second + 8;",
        &[]);
    let body = collapse(part.body());
    let Some(d) = shp.match_at(&body, 0) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let wg = |n: &str| named(&target_re, &target, &w, n).unwrap().to_vec();
    if dg("global") != wg("global") || dg("pull") != wg("pull") { return none; }
    let head = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bvoid\s*\*\s*{}\s*\(\s*void\s*\)\s*$", esc(name))).search(head, 0).is_none()
        || re(&format!(r"\bextern\s+void\s*\*\s*{}\s*;", esc(&dg("global")))).search(head, 0).is_none() { return none; }
    let typedef = format!(
        r"typedef\s+struct\s*{{\s*int\s+field_0\s*;\s*unsigned\s+char\s+pad_4\s*\[\s*4\s*\]\s*;\s*int\s+field_8\s*;\s*}}\s*{}\s*;", esc(&dg("record")));
    if re(&typedef).search(head, 0).is_none() { return none; }
    let original = slice(source, part.opening + 1, part.end - 1);
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") { return none; }
    let new_body = cs(&format!(
        "\n    typedef struct {{ u32 w0, w1; }} __repair_cmd;\n    __repair_cmd *cmd = {}();\n    __repair_cmd *first;\n\n    first = cmd++;\n    *(u32 *) first = 0x0D000000;\n    cmd->w0 = 0x062E0000;\n    cmd->w1 = *(u32 *) ((char *) {} + 0x54);\n    return cmd + 1;\n",
        st(&dg("pull")), st(&dg("global"))));
    Some(vec![("measured_command_record_cursor".to_string(), edit(source, &[(part.opening + 1, part.end - 1, new_body)]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_command_record_cursor.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
