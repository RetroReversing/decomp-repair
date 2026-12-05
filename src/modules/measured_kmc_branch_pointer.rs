//! measured_kmc_branch_pointer.py: keep the selected halfword pointer live across a branch.
//! Public: [`variants`]`(source, name, header, rows)`; `rows` are `(tag, left, right)`. `None` (`ni`) only where the Python
//! raises (`normalized_integer_lines` on a non-ASCII hex digit).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, group, re, slice};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

const SOURCE: &str = "
    s32 @state; u16 @value;
    @state = @disable();
    if (@input & 0xFF) { @value = *@pointer | 0x20; }
    else { @value = *@pointer & 0xFFDF; }
    *@pointer = @value;
    @restore(@state);
";

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if rows.len() != 25 {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(&format!(
        r"(?:addiu \$sp, \$sp, -24\nsw \$s0, 16\(\$sp\)\nsw \$ra, 20\(\$sp\)\njal (?P<disable>{IDENT})\nmove \$s0, \$a0\nandi \$s0, \$s0, 255\nbeqz \$s0, \d+\nmove \$a0, \$v0\nlui \$v1, %hi\((?P<pointer>{IDENT})\)\nlw \$v1, %lo\((?P=pointer)\)\(\$v1\)\nlhu \$v0, \(\$v1\)\nj (?P<name>{IDENT})\+\d+\nori \$v0, \$v0, 32\nlui \$v1, %hi\((?P=pointer)\)\nlw \$v1, %lo\((?P=pointer)\)\(\$v1\)\nlhu \$v0, \(\$v1\)\nandi \$v0, \$v0, 65503\njal (?P<restore>{IDENT})\nsh \$v0, \(\$v1\)\nlw \$ra, 20\(\$sp\)\nlw \$s0, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24)\Z"
    ));
    let Some(hit) = target_re.match_at(&target, 0) else { return none };
    let h = |k: &str| group(&target, &hit, target_re.names[k]).to_vec();
    if h("name") != name {
        return none;
    }
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let pointer = st(&h("pointer"));
    let has = |b: String| changes.iter().any(|c| c[0].is_empty() && c[1] == cs(&b));
    if !has(format!("lui $v0, %hi({pointer})")) || !has(format!("lw $v0, %lo({pointer})($v0)")) {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|x| *x != 0) else { return none };
    part.end = end;
    let sh = shape(SOURCE, &[]);
    let body_text = collapse(part.body());
    let draft = sh.match_at(&body_text, 0);
    let before = slice(&part.clean, 0, part.opening);
    let signature = re(&format!(r"\bvoid {}\(s32 ({IDENT})\)\s*$", e(name))).search(before, 0);
    let (Some(draft), Some(signature)) = (draft, signature) else { return none };
    let d = |k: &str| group(&body_text, &draft, sh.names[k]).to_vec();
    let local = "__repair_branch_pointer";
    let mut both = part.clean.clone();
    both.push('\n');
    both.extend(blank(header));
    if group(before, &signature, 1) != d("input").as_slice()
        || ["pointer", "disable", "restore"].iter().any(|k| d(k) != h(k))
        || contains(&both, local)
        || re(&format!(r"\bextern u16\s*\*{}\s*;", st(&d("pointer")))).search(before, 0).is_none()
    {
        return none;
    }
    let (state, value, pointer, input) = (st(&d("state")), st(&d("value")), st(&d("pointer")), st(&d("input")));
    let (disable, restore) = (st(&d("disable")), st(&d("restore")));
    let fixed = format!(
        "\n    s32 {state};\n    u16 {value};\n    u16 *{local};\n\n    {state} = {disable}();\n    if ({input} & 0xFF) {{\n        {local} = (u16 *){pointer};\n        {value} = *{local} | 0x20;\n    }} else {{\n        {local} = (u16 *){pointer};\n        {value} = *{local} & 0xFFDF;\n    }}\n    *{local} = {value};\n    {restore}({state});\n"
    );
    Some(vec![("measured_branch_halfword_pointer".to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&fixed))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_branch_pointer.variants" => {
            if a.len() != 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
