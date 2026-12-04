//! measured_byte_signature.py: stage the bytes and constants of a measured three-byte signature check.
//! Public: [`variants`]`(source, name, header, rows, resolve)`; `rows` are `(tag, left, right)`; `resolve` is Python's callable
//! symbol -> address (`None`: not given). `None` (`ni`) only where the Python raises (`integer` of a number it rejects) or
//! reads numbers this port does not (non-ASCII digits, beyond an `i128`).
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
fn digits(t: &[char]) -> Option<i128> {
    if t.is_empty() || !t.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    st(t).parse().ok()
}

const BODY: &str = "
    s32 @result;
    @result = 0;
    if ((M2C_FIELD(&@base, u8 *, @offa) == @ca) && (M2C_FIELD(&@base, u8 *, @offb) == @cb)) {
        @result = M2C_FIELD(&@base, u8 *, @offc) == @cc;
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
        r"lui \$a0, %hi\((?P<a>{IDENT})\)\nlbu \$a0, %lo\((?P=a)\)\(\$a0\)\naddiu \$v1, \$zero, (?P<ca>\d+)\nbne \$a0, \$v1, \d+\nmove \$v0, \$zero\nlui \$a0, %hi\((?P<b>{IDENT})\)\nlbu \$a0, %lo\((?P=b)\)\(\$a0\)\naddiu \$v1, \$zero, (?P<cb>\d+)\nbne \$a0, \$v1, \d+\nnop\nlui \$v0, %hi\((?P<c>{IDENT})\)\nlbu \$v0, %lo\((?P=c)\)\(\$v0\)\nxori \$v0, \$v0, (?P<cc>\d+)\nsltiu \$v0, \$v0, 1\njr \$ra\nnop"
    ));
    let measured = target_re.search(&target, 0);
    let part = view(source, name);
    let (Some(measured), Some(part)) = (measured, part) else { return none };
    let original = slice(source, part.opening + 1, part.end.saturating_sub(1));
    if ["/*", "//", "#"].iter().any(|mk| super::pattern_repairs::contains(original, mk)) {
        return none;
    }
    let sh = shape(BODY, &["offa", "offb", "offc", "ca", "cb", "cc"]);
    let body = collapse(part.body());
    let Some(m) = sh.match_at(&body, 0) else { return none };
    let d = |k: &str| group(&body, &m, sh.names[k]).to_vec();
    let before = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bs32\s+{}\s*\(\s*void\s*\)\s*$", e(name))).search(before, 0).is_none() {
        return none;
    }
    let mut both = part.clean.clone();
    both.push('\n');
    both.extend_from_slice(header);
    if d("base") == d("result") || re(r"\b__repair_(?:byte|expected)\b").search(&both, 0).is_some() {
        return none;
    }
    let mut ctx = source.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(header);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")), &ctx, 0, ctx.len()).iter().map(|x| group(&ctx, x, 1).to_vec()).collect();
    if macros.contains(&d("base")) || macros.contains(&d("result")) {
        return none;
    }
    let Some(base) = resolve(&d("base")) else { return none };
    let mg = |k: &str| group(&target, &measured, target_re.names[k]).to_vec();
    for key in ["a", "b", "c"] {
        if resolve(&mg(key)) != Some(base + integer(&d(&format!("off{key}")))?) || integer(&d(&format!("c{key}")))? != digits(&mg(&format!("c{key}")))? {
            return none;
        }
        if !(0..=255).contains(&integer(&d(&format!("c{key}")))?) {
            return none;
        }
    }
    let (result, base_s) = (st(&d("result")), st(&d("base")));
    let (offa, offb, offc) = (st(&d("offa")), st(&d("offb")), st(&d("offc")));
    let (ca, cb, cc) = (st(&d("ca")), st(&d("cb")), st(&d("cc")));
    let text = format!(
        "\n    s32 __repair_expected;\n    s32 __repair_byte;\n    s32 {result};\n    __repair_byte = M2C_FIELD(&{base_s}, u8 *, {offa});\n    __repair_expected = {ca};\n    {result} = 0;\n    if (__repair_byte == __repair_expected) {{\n        __repair_byte = M2C_FIELD(&{base_s}, u8 *, {offb});\n        __repair_expected = {cb};\n        if (__repair_byte == __repair_expected)\n            {result} = M2C_FIELD(&{base_s}, u8 *, {offc}) == {cc};\n    }}\n    return {result};\n"
    );
    Some(vec![("measured_byte_signature".to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&text))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_byte_signature.variants" => {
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
