//! measured_stack_records.py: recover a stack record when the linked draft loses the payload store. Complete; `None`
//! (the Python raises or reads in its own way) only for a hexadecimal digit that is not ASCII or a number beyond 128 bits.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::close;
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape, rx};

type Text = Vec<char>;

const PREFIX: &str = "__repair_stack_record";

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn immediate(text: &[char]) -> Option<i128> {
    if text.first() == Some(&'-') { integer(&text[1..]).map(|v| -v) } else { integer(text) }
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)` triples. `None`: keep the Python.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if rows.len() != 12 || rows[3].1.is_empty() || !rows[3].2.is_empty() {
        return Some(vec![]);
    }
    let wanted = normalized_integer_lines(&rows.iter().map(|r| r.1.clone()).collect::<Vec<_>>())?;
    let found = normalized_integer_lines(&rows.iter().map(|r| r.2.clone()).collect::<Vec<_>>())?;
    let target_pattern = format!(
        r"addiu \$sp, \$sp, -(\d+)\naddiu \$v0, \$zero, (-?\d+)\naddiu \$a0, \$a0, (-?\d+)\n(sh|sw) \$a1, (\d+)\(\$sp\)\naddiu \$a1, \$sp, (\d+)\nmove \$a2, \$zero\nsw \$ra, (\d+)\(\$sp\)\njal ({IDENT})\nsh \$v0, \6\(\$sp\)\nlw \$ra, \7\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, \1"
    );
    let joined = wanted.join(&'\n');
    let Some(target) = fullmatch(&[&cs(&target_pattern)], 0, &joined) else { return Some(vec![]) };
    if source.windows(PREFIX.len()).any(|w| w == cs(PREFIX).as_slice()) || header.windows(PREFIX.len()).any(|w| w == cs(PREFIX).as_slice()) {
        return Some(vec![]);
    }
    let t = |k: usize| grp(&joined, &target, k).unwrap().to_vec();
    let num = |k: usize| string(&t(k)).parse::<i128>().ok();
    let (frame, record, payload, saved) = (num(1)?, num(6)?, num(5)?, num(7)?);
    let pad = saved - record - 8;
    if record < 16 || record % 4 != 0 || payload != record + 4 || saved != frame - 8 || pad <= 0 || pad % 8 != 0 || pad > 64 {
        return Some(vec![]);
    }
    let (lean_frame, lean_saved) = (frame - pad, saved - pad);
    let candidate: Vec<Text> = vec![
        cs(&format!("addiu $sp, $sp, -{lean_frame}")),
        wanted[1].clone(),
        wanted[2].clone(),
        vec![],
        wanted[4].clone(),
        wanted[5].clone(),
        cs(&format!("sw $ra, {lean_saved}($sp)")),
        wanted[7].clone(),
        wanted[8].clone(),
        cs(&format!("lw $ra, {lean_saved}($sp)")),
        cs("jr $ra"),
        cs(&format!("addiu $sp, $sp, {lean_frame}")),
    ];
    if found != candidate {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    let source_pattern = format!(
        r"\s*([su]16)\s+({IDENT})\s*;\s*([su](?:16|32))\s+({IDENT})\s*;\s*\4\s*=\s*({IDENT})\s*;\s*\2\s*=\s*(-?{NUMBER})\s*;\s*({IDENT})\s*\(\s*({IDENT})\s*\+\s*(-?{NUMBER})\s*,\s*&\s*\2\s*,\s*0\s*\)\s*;\s*"
    );
    let inner = &part.clean[part.opening + 1..end - 1];
    let body = fullmatch(&[&cs(&source_pattern)], 0, inner);
    let esc: String = string(&escape(name));
    let sig_re = rx(
        &[&cs(&format!(r"\bvoid\s+{esc}\s*\(\s*(?:[su]32|void\s*\*)\s*({IDENT})\s*,\s*[su](?:16|32)\s+({IDENT})\s*\)\s*$"))],
        0,
    );
    let sig = sig_re.search(&part.clean[..part.opening], 0);
    let (Some(body), Some(sig)) = (body, sig) else { return Some(vec![]) };
    let b = |k: usize| grp(inner, &body, k).unwrap().to_vec();
    let sg = |k: usize| grp(&part.clean[..part.opening], &sig, k).unwrap().to_vec();
    let (tagtype, tagvar, payloadtype, payloadvar, second, tag, callee, first, delta) = (b(1), b(2), b(3), b(4), b(5), b(6), b(7), b(8), b(9));
    if sg(1) != first || sg(2) != second {
        return Some(vec![]);
    }
    let mut distinct = vec![first.clone(), second.clone(), payloadvar.clone(), tagvar.clone(), callee.clone()];
    distinct.sort();
    distinct.dedup();
    if callee != t(8)
        || callee == name
        || immediate(&tag)? != num(2)?
        || immediate(&delta)? != num(3)?
        || (t(4) == cs("sh")) != payloadtype.ends_with(&cs("16"))
        || distinct.len() != 5
    {
        return Some(vec![]);
    }
    let (tag_name, data) = (format!("{PREFIX}_tag"), format!("{PREFIX}_data"));
    let fixed = format!(
        "\n    struct {{\n        {} {tag_name};\n        s16 {PREFIX}_gap;\n        {} {data};\n        s32 {PREFIX}_tail[{}];\n    }} {PREFIX};\n\n    {PREFIX}.{data} = {};\n    {PREFIX}.{tag_name} = {};\n    {}({} + {}, &{PREFIX}.{tag_name}, 0);\n",
        string(&tagtype), string(&payloadtype), pad / 4, string(&second), string(&tag), string(&callee), string(&first), string(&delta)
    );
    Some(vec![("measured_tagged_stack_record".to_string(), edit(&part.source, &[(part.opening + 1, end - 1, cs(&fixed))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_stack_records.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
