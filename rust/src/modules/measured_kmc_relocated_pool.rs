//! measured_kmc_relocated_pool.py: stage a relocated pool cursor and its index when the target uses both globals.
//! Public: [`variants`]`(source, name, header, rows, resolve)`; `rows` are `(tag, left, right)`; `resolve` is Python's callable
//! symbol -> address (`None`: not given). `None` (`ni`) only where the Python raises (`integer` of a number it rejects) or
//! reads numbers this port does not (non-ASCII digits, beyond an `i128`).
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, slice};
use super::{cs, escape};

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

const SOURCE: &str = "
    s32 *@cursor;
    @cursor = (M2C_FIELD(&@base, s32 *, @index) * 4) + ((char *)&@base + @table);
    *@cursor += @amount;
";

/// `variants(source, name, header, rows, resolve=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    if !(10..=12).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(&format!(
        r"(?:lui \$v1, %hi\((?P<index>{IDENT})\)\nlw \$v1, %lo\((?P=index)\)\(\$v1\)\nlui \$v0, %hi\((?P<table>{IDENT})\)\naddiu \$v0, \$v0, %lo\((?P=table)\)\nsll \$v1, \$v1, 2\naddu \$v1, \$v1, \$v0\nlw \$v0, \(\$v1\)\naddiu \$a0, \$v0, (?P<amount>\d+)\njr \$ra\nsw \$a0, \(\$v1\))\Z"
    ));
    let observed = target_re.match_at(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let Some(observed) = observed else { return none };
    if !changes.iter().any(|c| c[0].starts_with(&cs("lui $v1, %hi(")) && c[1].starts_with(&cs("lui $v0, %hi("))) {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|x| *x != 0) else { return none };
    part.end = end;
    let sh = shape(SOURCE, &["index", "table", "amount"]);
    let body_text = collapse(part.body());
    let draft = sh.match_at(&body_text, 0);
    let before = slice(&part.clean, 0, part.opening);
    let sig = re(&format!(r"\bvoid {}\(void\)\s*$", e(name))).search(before, 0);
    let (Some(draft), Some(sig)) = (draft, sig) else { return none };
    let d = |k: &str| group(&body_text, &draft, sh.names[k]).to_vec();
    let o = |k: &str| group(&target, &observed, target_re.names[k]).to_vec();
    if integer(&d("amount"))? != digits(&o("amount"))? || re(r"\bvolatile\b|\b__repair_index\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let Some(base) = resolve(&d("base")) else { return none };
    let (index, table) = (o("index"), o("table"));
    if Some(base + integer(&d("index"))?) != resolve(&index) || Some(base + integer(&d("table"))?) != resolve(&table) || index == table {
        return none;
    }
    let mut hay = part.clean.clone();
    hay.push('\n');
    hay.extend(blank(header));
    if re(&format!(r"\b(?:{}|{})\b", e(&index), e(&table))).search(&hay, 0).is_some() {
        return none;
    }
    let sig_start = sig[0].unwrap();
    let (cursor, amount) = (st(&d("cursor")), st(&d("amount")));
    let (index_s, table_s) = (st(&index), st(&table));
    let body = format!(
        "\n    s32 *{cursor};\n    s32 __repair_index;\n\n    {cursor} = &{table_s};\n    __repair_index = {index_s};\n    {cursor} += __repair_index;\n    *{cursor} += {amount};\n"
    );
    let decl = format!("extern s32 {index_s};\nextern s32 {table_s};\n\n");
    let fixed = edit(source, &[(sig_start, sig_start, cs(&decl)), (part.opening + 1, part.end - 1, cs(&body))]);
    let mut result = vec![("measured_relocated_pool_cursor".to_string(), fixed)];
    let names = ["__repair_pool_index", "__repair_pool_ptr", "__repair_pool_old"];
    let call_re = re(&format!(r"\b{}\s*\(", e(name)));
    let mut ph = part.clean.clone();
    ph.push('\n');
    ph.extend_from_slice(header);
    if call_re.search(&blank(header), 0).is_none()
        && finditer(&call_re, &part.clean, 0, part.clean.len()).len() == 1
        && !names.iter().any(|n| re(&format!(r"\b{n}\b")).search(&ph, 0).is_some())
    {
        let returned = format!(
            "\n    s32 __repair_pool_index = {index_s};\n    s32 *__repair_pool_ptr = &{table_s}[__repair_pool_index];\n    s32 __repair_pool_old = *__repair_pool_ptr;\n    *__repair_pool_ptr = __repair_pool_old + {amount};\n    return __repair_pool_old;\n"
        );
        let declarations = format!("extern s32 {index_s};\nextern s32 {table_s}[];\n\n");
        result.push((
            "measured_relocated_pool_return".to_string(),
            edit(source, &[(sig_start, sig_start + 4, cs(&format!("{declarations}s32"))), (part.opening + 1, part.end - 1, cs(&returned))]),
        ));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_relocated_pool.variants" => {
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
