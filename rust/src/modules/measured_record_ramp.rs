//! measured_record_ramp.py: restore a measured byte-to-record ramp loop (one generated body, matched whole).
//! Complete for every argument except an offset literal `int(text, 0)` would reject (decimal with a leading zero) or too
//! large for an `i128`: `variants` answers `None` there and dispatch hands back (`ni`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{py_int, re, re_m};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const TEMPLATE: &str = r#"
s32 @masked@;
s32 @offset@;
s32 @step@;
s32 @counter@;
s32 @value@;
u16 @count@;
short @level@;
void *@table@;
@table@ = M2C_FIELD(@obj@, void **, @table_off@);
@count@ = M2C_FIELD(@obj@, u16 *, @count_off@);
@level@ = M2C_FIELD(@table@, u8 *, @start_off@);
@step@ = (s32) (M2C_FIELD(@table@, u8 *, @end_off@) - @level@) / (s32) (@count@ - 1);
@counter@ = 0;
if (@count@ != 0) {
    @value@ = @level@ * 5;
    @label@: {
        @masked@ = @counter@ & 0xFFFF;
        @offset@ = @masked@ * 0xC;
        @callee@(@obj@, @masked@, (s16) @level@, M2C_FIELD(M2C_FIELD(@obj@, void **, @table_off@), s32 *, @array_off@) + @offset@ + 6);
        @counter@ += 1;
        M2C_FIELD((@offset@ + M2C_FIELD(M2C_FIELD(@obj@, void **, @table_off@), s32 *, @array_off@)), s16 *, 4) = (s16) (@value@ * 2);
        @value@ += @step@ * 5;
        @level@ += @step@;
    }
    if ((u32) (@counter@ & 0xFFFF) < (u16) M2C_FIELD(@obj@, u16 *, @count_off@)) goto @label@;
}
"#;

/// `_body_pattern()` as a pattern string (the template split on `@name@` and whitespace runs).
fn body_pattern() -> String {
    let t: Vec<char> = TEMPLATE.chars().collect();
    let (mut out, mut seen) = (String::new(), BTreeSet::new());
    let mut i = 0;
    while i < t.len() {
        if py_isspace(t[i]) {
            while i < t.len() && py_isspace(t[i]) { i += 1 }
            out.push_str(r"\s*");
            continue;
        }
        if t[i] == '@' {
            let mut j = i + 1;
            while j < t.len() && (t[j].is_alphanumeric() || t[j] == '_') { j += 1 }
            if j > i + 1 && j < t.len() && t[j] == '@' {
                let key: String = t[i + 1..j].iter().collect();
                if seen.contains(&key) {
                    out.push_str(&format!("(?P={key})"));
                } else {
                    let val = if key.ends_with("_off") { r"(?:0[xX][0-9a-fA-F]+|[0-9]+)" } else { IDENT };
                    out.push_str(&format!("(?P<{key}>{val})"));
                    seen.insert(key);
                }
                i = j + 1;
                continue;
            }
        }
        let mut j = i;
        loop {
            j += 1;
            if j >= t.len() || py_isspace(t[j]) { break }
            if t[j] == '@' {
                let mut k = j + 1;
                while k < t.len() && (t[k].is_alphanumeric() || t[k] == '_') { k += 1 }
                if k > j + 1 && k < t.len() && t[k] == '@' { break }
            }
        }
        out.push_str(&escape(&t[i..j]).iter().collect::<String>());
        i = j;
    }
    out
}

fn int0(text: &[char]) -> Option<i128> {
    if text.len() > 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') { return py_int(&text[2..], 16) }
    if !text.iter().all(|c| c.is_ascii_digit()) { return None }
    if text.len() > 1 && text[0] == '0' && text.iter().any(|&c| c != '0') { return None }
    py_int(text, 10)
}

fn squash(x: &[char]) -> Text {
    let mut out = vec![];
    let mut pending = false;
    for &c in x {
        if py_isspace(c) { pending = true } else {
            if pending && !out.is_empty() { out.push(' ') }
            pending = false;
            out.push(c);
        }
    }
    out
}

/// `variants(source, name, header, rows)`; `None` where Python would raise (see the module doc).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let mut target: Text = vec![];
    let mut first = true;
    for (_, left, _) in rows {
        if left.is_empty() { continue }
        if !first { target.push('\n') }
        first = false;
        target.extend(squash(left));
    }
    let has = |p: &str| re(p).search(&target, 0).is_some();
    if !has(r"\bdiv \$zero, \$v1, \$v0\b") || !super::pattern_repairs::contains(&target, "mflo $s5") { return Some(vec![]) }
    if !has("sll \\$s0, \\$a1, 1\naddu \\$s0, \\$s0, \\$a1\nsll \\$s0, \\$s0, 2") { return Some(vec![]) }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let original = &source[(part.opening + 1).min(source.len())..part.end.saturating_sub(1).max(0).min(source.len())];
    if ["/*", "//", "#"].iter().any(|m| super::pattern_repairs::contains(original, m)) { return Some(vec![]) }
    let pattern = re(&format!(r"(?:{})\Z", body_pattern()));
    let Some(m) = pattern.match_at(part.body(), 0) else { return Some(vec![]) };
    let get = |key: &str| -> Text {
        let g = pattern.names[key];
        part.body()[m[2 * g].unwrap()..m[2 * g + 1].unwrap()].to_vec()
    };
    let st = |k: &str| get(k).iter().collect::<String>();
    let head = &part.clean[..part.opening];
    let sig = format!(r"\bvoid\s+{}\s*\(\s*void\s*\*\s*{}\s*\)\s*$", escape(name).iter().collect::<String>(), st("obj"));
    if re(&sig).search(head, 0).is_none() { return Some(vec![]) }
    let names = ["masked", "offset", "step", "counter", "value", "count", "level", "table", "obj", "callee"];
    let uniq: BTreeSet<Text> = names.iter().map(|k| get(k)).collect();
    if uniq.len() != names.len() { return Some(vec![]) }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&both).iter().map(|x| both[x[2].unwrap()..x[3].unwrap()].to_vec()).collect();
    if names.iter().any(|k| macros.contains(&get(k))) { return Some(vec![]) }
    let mut hdr = part.clean.clone();
    hdr.push('\n');
    hdr.extend_from_slice(header);
    if re(r"\b__repair_(?:start|end)\b").search(&hdr, 0).is_some() { return Some(vec![]) }
    for key in ["table_off", "count_off", "start_off", "end_off", "array_off"] {
        let off = int0(&get(key))?;
        if !has(&format!(r"\b(?:lw|lbu|lhu) \$\w+, (?:0x{off:x}|{off})\(\$\w+\)")) { return Some(vec![]) }
    }
    if !has(&format!(r"\bjal {}\b", escape(&get("callee")).iter().collect::<String>())) { return Some(vec![]) }
    let (masked, step, counter, value, level, table, obj) = (st("masked"), st("step"), st("counter"), st("value"), st("level"), st("table"), st("obj"));
    let (label, callee) = (st("label"), st("callee"));
    let (table_off, count_off, start_off, end_off, array_off) = (st("table_off"), st("count_off"), st("start_off"), st("end_off"), st("array_off"));
    let body = format!(
"
    s32 {masked}, {step}, {counter}, {value}, {level};
    u8 __repair_start, __repair_end;
    void *{table};
    {table} = M2C_FIELD({obj}, void **, {table_off});
    {masked} = M2C_FIELD({obj}, u16 *, {count_off});
    __repair_start = M2C_FIELD({table}, u8 *, {start_off});
    __repair_end = M2C_FIELD({table}, u8 *, {end_off});
    {step} = (s32) (__repair_end - __repair_start) / (s32) ({masked} - 1);
    {level} = __repair_start;
    {counter} = 0;
    if ({masked} != 0) {{
        {value} = {level} * 5;
        {label}:
        {masked} = {counter} & 0xFFFF;
        {callee}({obj}, {masked}, (s16) {level},
            M2C_FIELD(M2C_FIELD({obj}, void **, {table_off}), s32 *, {array_off}) + {masked} * 0xC + 6);
        {counter} += 1;
        M2C_FIELD(({masked} * 0xC + M2C_FIELD(M2C_FIELD({obj}, void **, {table_off}), s32 *, {array_off})), s16 *, 4) = (s16) ({value} * 2);
        {value} += {step} * 5;
        if ((u32) ({counter} & 0xFFFF) < (u16) M2C_FIELD({obj}, u16 *, {count_off})) {{
            {level} += {step};
            goto {label};
        }}
    }}
");
    Some(vec![("measured_record_ramp".to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&body))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_record_ramp.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
