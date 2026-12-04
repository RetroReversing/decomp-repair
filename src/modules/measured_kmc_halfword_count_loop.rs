//! measured_kmc_halfword_count_loop.py: recover an evidenced halfword count loop with a prematurely used temporary.
//! Public: [`variants`]`(source, name, header, rows)`; `rows` are `(tag, left, right)`. `None` (`ni`) only where the Python
//! raises or reads a number this port does not (`integer` of the stride: a rejected number or one beyond an `i128`).
use super::csource::{blank, find};
use super::integer_repair_support::{integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

const BODY: &str = "
    s32 @tmp; s32 @idx;
    @idx = 0;
    if (*(&@table + ((@arg & 0xFFFF) * 2)) != 0) {
        do {
            @call(((@start + @tmp) * @stride) + &@data, @tmp);
            @tmp = @idx & 0xFFFF;
            @idx += 1;
        } while ((u32) (@idx & 0xFFFF) < (u16) *(((@arg & 0xFFFF) * 2) + &@table));
    }
";

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let count_re = re(&format!(
        r"andi \$v0, \$a0, 65535\nsll \$v0, \$v0, 1\nlui \$at, %hi\((?P<table>{IDENT})\)\naddu \$at, \$at, \$v0\nlhu \$v0, %lo\((?P=table)\)\(\$at\)\nbeqz \$v0, "
    ));
    let data_re = re(&format!(r"lui \$s2, %hi\((?P<data>{IDENT})\)\naddiu \$s2, \$s2, %lo\((?P=data)\)"));
    let table_re = re(&format!(
        r"andi \$v0, \$a0, 65535\nlui \$v1, %hi\((?P<table>{IDENT})\)\naddiu \$v1, \$v1, %lo\((?P=table)\)\nsll \$v0, \$v0, 1\naddu \$s1, \$v0, \$v1"
    ));
    let latch_re = re(r"lhu \$v1, (?:0)?\(\$s1\)\nsltu \$v0, \$v0, \$v1\nbnez \$v0, ");
    let call_re = re(&format!(
        r"lui \$v0, %hi\((?P<start>{IDENT})\)\nlhu \$v0, %lo\((?P=start)\)\(\$v0\)\nandi \$a1, \$s0, 65535\naddu \$v0, \$v0, \$a1\nsll \$a0, \$v0, 1\naddu \$a0, \$a0, \$v0\nsll \$a0, \$a0, 3\naddu \$a0, \$a0, \$v0\nsll \$a0, \$a0, 2\njal (?P<call>{IDENT})\naddu \$a0, \$a0, \$s2"
    ));
    let (count, data, table_site, call, latch) = (
        count_re.search(&target, 0),
        data_re.search(&target, 0),
        table_re.search(&target, 0),
        call_re.search(&target, 0),
        latch_re.search(&target, 0),
    );
    let part = view(source, name);
    let (Some(count), Some(data), Some(table_site), Some(call), Some(latch), Some(part)) = (count, data, table_site, call, latch, part) else {
        return none;
    };
    let s0 = |c: &Vec<Option<usize>>| c[0].unwrap();
    if !(s0(&count) < s0(&data) && s0(&data) < s0(&table_site) && s0(&table_site) < s0(&call) && s0(&call) < s0(&latch)) {
        return none;
    }
    let sh = shape(BODY, &["stride"]);
    let body_text = collapse(part.body());
    let body = sh.match_at(&body_text, 0);
    let start_pos = find(source, name)?.0;
    let sig_text = slice(&part.clean, start_pos, part.opening);
    let sig_re = re(&format!(r"(?:\s*void\s+{}\s*\(\s*s32\s+({IDENT})\s*\)\s*)\Z", e(name)));
    let signature = sig_re.match_at(sig_text, 0);
    let (Some(body), Some(signature)) = (body, signature) else { return none };
    let b = |k: &str| group(&body_text, &body, sh.names[k]).to_vec();
    if group(sig_text, &signature, 1) != b("arg").as_slice() || integer(&b("stride"))? != 100 {
        return none;
    }
    for (c, re_, key, bk) in [(&count, &count_re, "table", "table"), (&table_site, &table_re, "table", "table"), (&data, &data_re, "data", "data"), (&call, &call_re, "start", "start"), (&call, &call_re, "call", "call")] {
        if group(&target, c, re_.names[key]) != b(bk).as_slice() {
            return none;
        }
    }
    let names: Vec<Text> = ["arg", "idx", "tmp", "table", "data", "start", "call"].iter().map(|k| b(k)).collect();
    let uniq: BTreeSet<&Text> = names.iter().collect();
    if uniq.len() != names.len() || re(r"/\*|//").search(slice(source, part.opening + 1, part.end.saturating_sub(1)), 0).is_some() {
        return none;
    }
    let mut ctx = header.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(source);
    let context = blank(&ctx);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})")), &context, 0, context.len()).iter().map(|x| group(&context, x, 1).to_vec()).collect();
    if names.iter().any(|n| macros.contains(n)) {
        return none;
    }
    for (key, typ) in [("table", "M2C_UNK"), ("data", "M2C_UNK"), ("start", "u16")] {
        if re(&format!(r"\bextern\s+{typ}\s+{}\s*;", e(&b(key)))).search(&context, 0).is_none() {
            return none;
        }
    }
    let (idx, arg, table, start, data_name, callee) = (st(&b("idx")), st(&b("arg")), st(&b("table")), st(&b("start")), st(&b("data")), st(&b("call")));
    let count_expr = format!("*(u16 *)((char *)&{table} + (({arg} & 0xFFFF) * 2))");
    let code = format!(
        "\n    s32 {idx};\n\n    {idx} = 0;\n    if ({count_expr} != 0) {{\n        do {{\n            {callee}((({start} + ({idx} & 0xFFFF)) * 0x64) + (char *)&{data_name}, ({idx} & 0xFFFF));\n            {idx} += 1;\n        }} while ((u32) ({idx} & 0xFFFF) < (u16) {count_expr});\n    }}\n"
    );
    let mut out = slice(source, 0, part.opening + 1).to_vec();
    out.extend(code.chars());
    out.extend_from_slice(slice_from(source, part.end - 1));
    Some(vec![("recover_halfword_count_loop".to_string(), out)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_halfword_count_loop.variants" => {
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
