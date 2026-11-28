//! measured_indexed_mode_tail.py: recover a measured indexed two-mode selection and direct return.
//! `variants(source, name, header, rows)` answers `None` where Python raises (`int('010', 0)` on a decimal with a
//! leading zero, or a number beyond 128 bits): keep the Python there.
use super::integer_repair_support::{edit, view};
use super::wave3_m_util::{finditer, int0};
use super::wave6m_util::{decode_rows, encode_variants, squeezed_columns};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeSet;

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";
const TARGET: &str = r#"lui \$v0, %hi\((?P<global>[A-Za-z_]\w*)\)\nlw \$v0, %lo\((?P=global)\)\(\$v0\)\nandi \$a0, \$a0, 0xff\nsll \$v1, \$a0, 2\naddu \$v1, \$v1, \$a0\nsll \$v1, \$v1, 2\nsw \$ra, [^\n]+\naddu \$v1, \$v0, \$v1\nlw \$v0, (?P<first>(?:0x[0-9a-fA-F]+|[0-9]+))\(\$v1\)\nbne \$a1, \$v0, [^\n]+\nnop\nj [^\n]+\nlui \$a1, (?P<mode1>(?:0x[0-9a-fA-F]+|[0-9]+))\nlw \$v0, (?P<second>(?:0x[0-9a-fA-F]+|[0-9]+))\(\$v1\)\nbne \$a1, \$v0, [^\n]+\nmove \$v0, \$zero\nlui \$a1, (?P<mode2>(?:0x[0-9a-fA-F]+|[0-9]+))\njal (?P<callee>[A-Za-z_]\w*)\nnop\nsll \$v0, \$v0, 0x18"#;
const CANDIDATE: &str = r#"lui \$v1, %hi\((?P<global>[A-Za-z_]\w*)\)\nlw \$v1, %lo\((?P=global)\)\(\$v1\)\nandi \$a0, \$a0, 0xff\nsll \$v0, \$a0, 2\naddu \$v0, \$v0, \$a0\nsll \$v0, \$v0, 2"#;

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn iv(s: &[char]) -> Result<u128, ()> {
    int0(s)?.ok_or(())
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn count(pattern: &str, t: &[char]) -> usize {
    re(pattern).find_all(t).len()
}

fn run(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Result<Vec<(String, Text)>, ()> {
    let (target, candidate) = squeezed_columns(&rows.to_vec());
    let (tr, cr) = (re(TARGET), re(CANDIDATE));
    let (t, c) = (tr.search(&target, 0), cr.search(&candidate, 0));
    let (Some(t), Some(c)) = (t, c) else { return Ok(vec![]) };
    let tg = |k: &str| -> Text {
        let i = tr.names[k];
        target[t[2 * i].unwrap()..t[2 * i + 1].unwrap()].to_vec()
    };
    let cglobal = {
        let i = cr.names["global"];
        candidate[c[2 * i].unwrap()..c[2 * i + 1].unwrap()].to_vec()
    };
    if tg("global") != cglobal {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Ok(vec![]);
    }
    let head = &part.clean[..part.opening];
    let sigr = re(&format!(r"\bs8\s+{}\s*\(\s*s32\s+(?P<indexarg>{IDENT})\s*,\s*s32\s+(?P<key>{IDENT})\s*\)", esc(name)));
    let Some(sg) = sigr.search(head, 0) else { return Ok(vec![]) };
    let sgi = |k: &str| -> Text {
        let i = sigr.names[k];
        head[sg[2 * i].unwrap()..sg[2 * i + 1].unwrap()].to_vec()
    };
    let (indexarg, key) = (sgi("indexarg"), sgi("key"));
    let (ia, ke) = (esc(&indexarg), esc(&key));
    let (global, callee) = (tg("global"), tg("callee"));
    let (ge, ce) = (esc(&global), esc(&callee));
    let pattern = re(&format!(
        concat!(
            r"(?P<index>{IDENT})\s*=\s*{ia}\s*&\s*0[xX]FF\s*;\s*",
            r"(?P<entry>{IDENT})\s*=\s*\(void\s*\*\)\s*\(\s*{ge}\s*\)\s*;\s*",
            r"(?P=entry)\s*=\s*\(void\s*\*\)\s*\(\s*\(char\s*\*\)\s*(?P=entry)\s*\+\s*",
            r"\(s32\)\s*\(\s*\(\s*(?P=index)\s*\*\s*(?P<stride>{NUM})\s*\)\s*\)\s*\)\s*;\s*",
            r"if\s*\(\s*{ke}\s*==\s*M2C_FIELD\(\s*(?P=entry)\s*,\s*s32\s*\*\s*,\s*",
            r"(?P<first>{NUM})\s*\)\s*\)\s*{{\s*(?P<mode>{IDENT})\s*=\s*(?P<mode1>{NUM})\s*;\s*",
            r"goto\s+(?P<label>{IDENT})\s*;\s*}}\s*(?P<result>{IDENT})\s*=\s*0\s*;\s*",
            r"if\s*\(\s*{ke}\s*==\s*M2C_FIELD\(\s*(?P=entry)\s*,\s*s32\s*\*\s*,\s*",
            r"(?P<second>{NUM})\s*\)\s*\)\s*{{\s*(?P=mode)\s*=\s*(?P<mode2>{NUM})\s*;\s*",
            r"(?P=label)\s*:\s*(?P=result)\s*=\s*{ce}\(\s*(?P=index)\s*,\s*(?P=mode)\s*\)\s*;\s*}}\s*",
            r"return\s+(?P=result)\s*;"
        ),
        IDENT = IDENT,
        NUM = NUM,
        ia = ia,
        ge = ge,
        ke = ke,
        ce = ce
    ));
    let body = part.body();
    let hits = finditer(&pattern, body, 0, body.len());
    if hits.len() != 1 {
        return Ok(vec![]);
    }
    let m = &hits[0];
    let mg = |k: &str| -> Text {
        let i = pattern.names[k];
        body[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].to_vec()
    };
    if iv(&mg("stride"))? != 20 {
        return Ok(vec![]);
    }
    for k in ["first", "second"] {
        if iv(&mg(k))? != iv(&tg(k))? {
            return Ok(vec![]);
        }
    }
    for k in ["mode1", "mode2"] {
        if iv(&mg(k))? != iv(&tg(k))?.checked_mul(65536).ok_or(())? {
            return Ok(vec![]);
        }
    }
    let label = mg("label");
    if count(&format!(r"\b{}\b", esc(&label)), body) != 2 {
        return Ok(vec![]);
    }
    let (index, entry, mode, result_) = (mg("index"), mg("entry"), mg("mode"), mg("result"));
    let six: BTreeSet<&Text> = [&indexarg, &key, &index, &entry, &mode, &result_].into_iter().collect();
    if six.len() != 6 {
        return Ok(vec![]);
    }
    for (typ, k, n) in [("s32", &index, 4), (r"void\s*\*", &entry, 6), ("M2C_UNK", &mode, 4), ("s8", &result_, 4)] {
        if re(&format!(r"\b{typ}\s*{}\s*;", esc(k))).search(body, 0).is_none() {
            return Ok(vec![]);
        }
        if count(&format!(r"\b{}\b", esc(k)), body) != n {
            return Ok(vec![]);
        }
    }
    if re(&format!(r"\bextern\s+s32\s+{ge}\s*;")).search(head, 0).is_none() {
        return Ok(vec![]);
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    for x in [&global, &indexarg, &key, &index, &entry, &mode] {
        if rx(&[&cs(&format!(r"^\s*#\s*define\s+{}\b", esc(x)))], MULTILINE).search(&both, 0).is_some() {
            return Ok(vec![]);
        }
    }
    let tmp = "__repair_index_base";
    if re(&format!(r"\b{tmp}\b")).search(&both, 0).is_some() {
        return Ok(vec![]);
    }
    let (ms, me) = (m[0].unwrap(), m[1].unwrap());
    let original = &source[(part.opening + 1 + ms).min(source.len())..(part.opening + 1 + me).min(source.len())];
    let has = |s: &str| original.windows(s.len()).any(|w| w.iter().collect::<String>() == s);
    if has("/*") || has("//") || original.contains(&'#') {
        return Ok(vec![]);
    }
    let s = |t: &Text| t.iter().collect::<String>();
    let replacement = format!(
        "{tmp} = (void *){g};\n    {idx} = {ia} & 0xFF;\n    {entry} = (void *)((char *){tmp} + {idx} * {stride});\n    if ({key} == M2C_FIELD({entry}, s32 *, {first})) {{\n        {mode} = {mode1};\n    }} else if ({key} == M2C_FIELD({entry}, s32 *, {second})) {{\n        {mode} = {mode2};\n    }} else {{\n        return 0;\n    }}\n    return {callee}({idx}, {mode});",
        g = s(&global),
        idx = s(&index),
        ia = s(&indexarg),
        entry = s(&entry),
        stride = s(&mg("stride")),
        key = s(&key),
        first = s(&mg("first")),
        mode = s(&mode),
        mode1 = s(&mg("mode1")),
        second = s(&mg("second")),
        mode2 = s(&mg("mode2")),
        callee = s(&callee),
    );
    Ok(vec![(
        "measured_indexed_mode_tail".to_string(),
        edit(
            source,
            &[
                (part.opening + 1, part.opening + 1, cs(&format!("\n    void *{tmp};"))),
                (part.opening + 1 + ms, part.opening + 1 + me, cs(&replacement)),
            ],
        ),
    )])
}

pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    run(source, name, header, rows).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_indexed_mode_tail.variants" => Some(encode_variants(variants(&text(a[0]), &text(a[1]), &text(a[2]), &decode_rows(a[3])))),
        _ => None,
    }
}
