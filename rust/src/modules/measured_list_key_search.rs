//! measured_list_key_search.py: restore a measured null-terminated list search with a key comparison.
//! Public: [`variants`]`(source, name, header, rows, resolve)`; `rows` are `(tag, left, right)`; `resolve` is Python's callable
//! symbol -> address (`None`: not given; the generator's `WRAPPERS` passes a dict's `.get`). `None` (`ni`) only where the
//! Python raises (`integer` of a number it rejects) or reads digits/numbers this port does not (non-ASCII, beyond an `i128`).
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
/// `int(text)` of `\d+` text; `None` for anything but ASCII digits or beyond an `i128`.
fn digits(t: &[char]) -> Option<i128> {
    if t.is_empty() || !t.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    st(t).parse().ok()
}

const BODY: &str = "
    void *@result;
    void *@cursor;
    @cursor = *M2C_FIELD(&@base, void ***, @head);
    @result = NULL;
    if (@cursor != NULL) {
        @label:
        @result = @cursor;
        if (M2C_FIELD(@cursor, s32 *, @key) != @arg) {
            @cursor = M2C_FIELD(@cursor, void **, @next);
            @result = NULL;
            if (@cursor != NULL) { goto @label; }
        }
    }
    return @result;
";

/// `variants(source, name, header, rows, resolve)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(&format!(
        r"lui \$v0, %hi\((?P<head>{IDENT})\)\nlw \$v0, %lo\((?P=head)\)\(\$v0\)\nlw \$v1, \(\$v0\)\nbeqz \$v1, \d+\nmove \$v0, \$zero\nlw \$v0, (?P<key>\d+)\(\$v1\)\nbeq \$v0, \$a0, \d+\nmove \$v0, \$v1\nlw \$v1, (?P<next>\d+)\(\$v1\)\nbnez \$v1, \d+\nmove \$v0, \$zero\njr \$ra\nnop"
    ));
    let measured = target_re.search(&target, 0);
    let part = view(source, name);
    let (Some(measured), Some(part)) = (measured, part) else { return none };
    let inner = slice(source, part.opening + 1, part.end.saturating_sub(1));
    if ["/*", "//", "#"].iter().any(|mk| super::pattern_repairs::contains(inner, mk)) {
        return none;
    }
    let sh = shape(BODY, &["head", "key", "next"]);
    let body = collapse(part.body());
    let Some(m) = sh.match_at(&body, 0) else { return none };
    let d = |k: &str| group(&body, &m, sh.names[k]).to_vec();
    let before = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bvoid\s*\*\s*{}\s*\(\s*s32\s+{}\s*\)\s*$", e(name), e(&d("arg")))).search(before, 0).is_none() {
        return none;
    }
    let roles: Vec<Text> = ["result", "cursor", "base", "arg"].iter().map(|k| d(k)).collect();
    let distinct: BTreeSet<&Text> = roles.iter().collect();
    if distinct.len() != roles.len() {
        return none;
    }
    let mut ctx = source.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(header);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")), &ctx, 0, ctx.len()).iter().map(|x| group(&ctx, x, 1).to_vec()).collect();
    if roles.iter().any(|r| macros.contains(r)) {
        return none;
    }
    let Some(base) = resolve(&d("base")) else { return none };
    let mg = |k: &str| group(&target, &measured, target_re.names[k]).to_vec();
    if resolve(&mg("head")) != Some(base + integer(&d("head"))?) {
        return none;
    }
    if integer(&d("key"))? != digits(&mg("key"))? || integer(&d("next"))? != digits(&mg("next"))? {
        return none;
    }
    let (cursor, head, key, next, arg, base) = (st(&d("cursor")), st(&d("head")), st(&d("key")), st(&d("next")), st(&d("arg")), st(&d("base")));
    let text = format!(
        "\n    void *{cursor};\n    {cursor} = *M2C_FIELD(&{base}, void ***, {head});\n    while ({cursor} != NULL) {{\n        if (M2C_FIELD({cursor}, s32 *, {key}) == {arg})\n            return {cursor};\n        {cursor} = M2C_FIELD({cursor}, void **, {next});\n    }}\n    return NULL;\n"
    );
    Some(vec![("measured_list_key_search".to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&text))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_list_key_search.variants" => {
            if a.len() != 5 || a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4])
                    .iter()
                    .map(|p| {
                        let q = items(p);
                        (text(q[0]), q[1].parse::<i128>().unwrap())
                    })
                    .collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
