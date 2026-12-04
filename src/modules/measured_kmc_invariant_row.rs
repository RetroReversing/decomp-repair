//! measured_kmc_invariant_row.py: expose a target-proven row offset before a small nested copy loop.
//! Public: [`variants`]`(source, name, header, rows)`; `rows` are `(tag, left, right)`. `None` (`ni`) only where the Python
//! raises (`normalized_integer_lines` on a non-ASCII hex digit).
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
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
    char *@rowptr; char *@srcptr; f32 @value; s32 @col; s32 @row; s32 @dstptr;
    @rowptr = @src; @row = 0;
    do {
        @col = 0; @srcptr = @rowptr; @dstptr = @dst;
        @label:
        @value = *(f32 *)@srcptr; @srcptr += 4; @col += 1;
        *(f32 *)((@row * 4) + @dstptr) = @value;
        @dstptr += 0x10;
        if (@col < 4) { goto @label; }
        @row += 1; @rowptr += 0x10;
    } while (@row < 4);
";

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let candidate = normalized_integer_lines(&rights)?.join(&'\n');
    let part = view(source, name);
    let target_re = re(r"move \$a3, \$zero\nsll \$t1, \$t0, 2\nmove \$a2, \$a0\nmove \$v1, \$a1\nlwc1 \$f0, \(\$a2\)\naddiu \$a2, \$a2, 4\naddu \$v0, \$t1, \$v1\naddiu \$a3, \$a3, 1\nswc1 \$f0, \(\$v0\)");
    let candidate_re = re(r"move \$a3, \$zero\nmove \$a2, \$a0\nmove \$v1, \$a1\nlwc1 \$f0, \(\$a2\)\naddiu \$a2, \$a2, 4\naddiu \$a3, \$a3, 1\nsll \$v0, \$t0, 2\naddu \$v0, \$v0, \$v1\nswc1 \$f0, \(\$v0\)");
    if target_re.search(&target, 0).is_none() || candidate_re.search(&candidate, 0).is_none() {
        return none;
    }
    let Some(part) = part else { return none };
    let sh = shape(BODY, &[]);
    let body_text = collapse(part.body());
    let body = sh.match_at(&body_text, 0);
    let start_pos = find(source, name)?.0;
    let sig_text = slice(&part.clean, start_pos, part.opening);
    let sig_re = re(&format!(r"(?:\s*void\s+{}\s*\(\s*f32\s*\*\s*({IDENT})\s*,\s*s32\s+({IDENT})\s*\)\s*)\Z", e(name)));
    let signature = sig_re.match_at(sig_text, 0);
    let (Some(body), Some(signature)) = (body, signature) else { return none };
    let b = |k: &str| group(&body_text, &body, sh.names[k]).to_vec();
    if group(sig_text, &signature, 1) != b("src").as_slice() || group(sig_text, &signature, 2) != b("dst").as_slice() {
        return none;
    }
    let roles: Vec<Text> = ["rowptr", "srcptr", "value", "col", "row", "dstptr", "src", "dst", "label"].iter().map(|k| b(k)).collect();
    let mut ctx = header.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(source);
    let context = blank(&ctx);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})")), &context, 0, context.len()).iter().map(|x| group(&context, x, 1).to_vec()).collect();
    let uniq: BTreeSet<&Text> = roles.iter().collect();
    if uniq.len() != roles.len() || roles.iter().any(|r| macros.contains(r)) {
        return none;
    }
    let (row, col, srcptr, rowptr) = (st(&b("row")), st(&b("col")), st(&b("srcptr")), st(&b("rowptr")));
    let (row_e, col_e, srcptr_e, rowptr_e) = (e(&b("row")), e(&b("col")), e(&b("srcptr")), e(&b("rowptr")));
    let window = slice(&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let mut positions: Vec<(usize, usize)> = vec![];
    for pattern in [
        format!(r"\b{srcptr_e}\s*=\s*{rowptr_e}\s*;"),
        format!(r"\(\s*{row_e}\s*\*\s*4\s*\)"),
        format!(r"\b{col_e}\s*\+=\s*1\s*;"),
        format!(r"\b{col_e}\s*<\s*4\b"),
    ] {
        let hits = finditer(&re(&pattern), window, 0, window.len());
        if hits.len() != 1 {
            return none;
        }
        positions.push(span(&hits[0], 0));
    }
    let (init, offset, increment, condition) = (positions[0], positions[1], positions[2], positions[3]);
    let local = fresh(source, header, "repair_row_offset");
    let base = part.opening + 1;
    let changes = vec![
        (base, base, cs(&format!("\n    s32 {local};"))),
        (base + init.0, base + init.0, cs(&format!("{local} = {row} * 4;\n        "))),
        (base + offset.0, base + offset.1, cs(&local)),
        (base + increment.0, base + increment.1, vec![]),
        (base + condition.0, base + condition.1, cs(&format!("++{col} < 4"))),
    ];
    let _ = (&srcptr, &rowptr);
    Some(vec![("invariant_row_offset".to_string(), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_invariant_row.variants" => {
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
