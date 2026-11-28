//! measured_loop_delta_snapshot.py: snapshot the invariant delta in a measured bounded field loop.
//! `variants(source, name, header, rows)` answers `None` where Python raises (`int('010', 0)` on a decimal with a
//! leading zero, or a number beyond 128 bits): keep the Python there.
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view};
use super::wave3_m_util::{finditer, fullmatch, int0};
use super::wave6m_util::{decode_rows, squeezed_columns};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";
const TARGET: &str = r#"lw \$v0, (?P<guard>(?:0[xX][0-9a-fA-F]+|[0-9]+))\(\$a0\)\nlw \$t1, (?P<delta>(?:0[xX][0-9a-fA-F]+|[0-9]+))\(\$a0\)\nbnez \$v0, [^\n]+\naddiu \$t0, \$zero, -1"#;
const LOOP: &str = r#"lw \$v0, (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+))\(\$a2\)\nsubu \$v0, \$v0, \$t1\nsw \$v0, (?P=field)\(\$a2\)"#;
const CANDIDATE: &str = r#"lw \$v0, (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+))\(\$a2\)\nlw \$v1, (?P<delta>(?:0[xX][0-9a-fA-F]+|[0-9]+))\(\$a0\)\nsubu \$v0, \$v0, \$v1\nsw \$v0, (?P=field)\(\$a2\)"#;
const BODY: &str = r#"\s*u32\s+(?P<temp>[A-Za-z_]\w*)\s*;\s*u32\s+(?P<index>[A-Za-z_]\w*)\s*;\s*u32\s+(?P<minimum>[A-Za-z_]\w*)\s*;\s*void\s*\*\s*(?P<cursor>[A-Za-z_]\w*)\s*;\s*(?P<init>(?P=minimum)\s*=\s*-1U\s*;)\s*if\s*\(\s*M2C_FIELD\s*\(\s*(?P<owner>[A-Za-z_]\w*)\s*,\s*u32\s*\*\s*,\s*(?P<guard>(?:0[xX][0-9a-fA-F]+|[0-9]+))\s*\)\s*==\s*0\s*\)\s*{\s*return\s+0\s*;\s*}\s*(?P=index)\s*=\s*0\s*;\s*(?P=cursor)\s*=\s*(?P=owner)\s*;\s*(?P<label>[A-Za-z_]\w*)\s*:\s*{\s*if\s*\(\s*\(\s*\(\s*u32\s*\)\s*M2C_FIELD\s*\(\s*(?P=owner)\s*,\s*u32\s*\*\s*,\s*(?P=guard)\s*\)\s*>>\s*(?P=index)\s*\)\s*&\s*1\s*\)\s*{\s*if\s*\(\s*M2C_FIELD\s*\(\s*(?P=owner)\s*,\s*s32\s*\*\s*,\s*(?P<clear>(?:0[xX][0-9a-fA-F]+|[0-9]+))\s*\)\s*!=\s*0\s*\)\s*{\s*M2C_FIELD\s*\(\s*(?P=cursor)\s*,\s*u32\s*\*\s*,\s*(?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+))\s*\)\s*=\s*\(\s*u32\s*\)\s*\(\s*M2C_FIELD\s*\(\s*(?P=cursor)\s*,\s*u32\s*\*\s*,\s*(?P=field)\s*\)\s*-\s*(?P<read>M2C_FIELD\s*\(\s*(?P=owner)\s*,\s*s32\s*\*\s*,\s*(?P<delta>(?:0[xX][0-9a-fA-F]+|[0-9]+))\s*\))\s*\)\s*;\s*}\s*(?P=temp)\s*=\s*M2C_FIELD\s*\(\s*(?P=cursor)\s*,\s*u32\s*\*\s*,\s*(?P=field)\s*\)\s*;\s*if\s*\(\s*(?P=temp)\s*<\s*(?P=minimum)\s*\)\s*{\s*(?P=minimum)\s*=\s*(?P=temp)\s*;\s*}\s*}\s*(?P=index)\s*\+=\s*1\s*;\s*(?P=cursor)\s*\+=\s*4\s*;\s*}\s*if\s*\(\s*(?P=index)\s*<\s*(?P<count>(?:0[xX][0-9a-fA-F]+|[0-9]+))U\s*\)\s*goto\s+(?P=label)\s*;\s*M2C_FIELD\s*\(\s*(?P=owner)\s*,\s*s32\s*\*\s*,\s*(?P=clear)\s*\)\s*=\s*0\s*;\s*\*\s*(?P<out>[A-Za-z_]\w*)\s*=\s*(?P=minimum)\s*;\s*return\s+1\s*;\s*"#;

fn re(p: &str) -> crate::pyre::Regex {
    rx(&[&cs(p)], 0)
}
/// `int(s, 0)` of a NUM match; `Err` when Python raises or the value is huge.
fn iv(s: &[char]) -> Result<u128, ()> {
    int0(s)?.ok_or(())
}

fn run(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Result<Vec<(String, Text)>, ()> {
    let (target, candidate) = squeezed_columns(&rows.to_vec());
    let (tr, lr, cr) = (rx(&[&cs(TARGET)], 0), rx(&[&cs(LOOP)], 0), rx(&[&cs(CANDIDATE)], 0));
    let (t, lp, c) = (tr.search(&target, 0), lr.search(&target, 0), cr.search(&candidate, 0));
    let (Some(t), Some(lp), Some(c)) = (t, lp, c) else { return Ok(vec![]) };
    let nm = |r: &crate::pyre::Regex, k: &str| r.names[k];
    let tg = |m: &[Option<usize>], r: &crate::pyre::Regex, text: &[char], k: &str| -> Text {
        let i = nm(r, k);
        text[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].to_vec()
    };
    let (t_guard, t_delta) = (tg(&t, &tr, &target, "guard"), tg(&t, &tr, &target, "delta"));
    let (l_field, c_field, c_delta) = (tg(&lp, &lr, &target, "field"), tg(&c, &cr, &candidate, "field"), tg(&c, &cr, &candidate, "delta"));
    if iv(&t_delta)? != iv(&c_delta)? {
        return Ok(vec![]);
    }
    if iv(&l_field)? != iv(&c_field)? {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let pattern = rx(&[&cs(&format!(r"(?:{BODY})\Z"))], 0);
    let body = part.body();
    let Some(m) = pattern.match_at(body, 0) else { return Ok(vec![]) };
    let get = |k: &str| -> Text {
        let i = pattern.names[k];
        body[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].to_vec()
    };
    let st = |k: &str| (m[2 * pattern.names[k]].unwrap(), m[2 * pattern.names[k] + 1].unwrap());
    for (k, v) in [("guard", &t_guard), ("delta", &t_delta), ("field", &l_field)] {
        if iv(&get(k))? != iv(v)? {
            return Ok(vec![]);
        }
    }
    let (count, field, delta) = (iv(&get("count"))?, iv(&get("field"))?, iv(&get("delta"))?);
    if !(1..=32).contains(&count) || !(delta + 4 <= field || delta >= field + 4 * count) {
        return Ok(vec![]);
    }
    let names: Vec<Text> = ["temp", "index", "minimum", "cursor", "owner", "out"].iter().map(|k| get(k)).collect();
    let distinct: BTreeSet<&Text> = names.iter().collect();
    if distinct.len() != 6 {
        return Ok(vec![]);
    }
    let signature = &part.clean[..part.opening];
    let sig = format!(
        r"\b{}\s*\(\s*void\s*\*\s*{}\s*,\s*u32\s*\*\s*{}\s*\)\s*$",
        escape(name).iter().collect::<String>(),
        get("owner").iter().collect::<String>(),
        get("out").iter().collect::<String>()
    );
    if re(&sig).search(signature, 0).is_none() {
        return Ok(vec![]);
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let defs = rx(&[&cs(r"^\s*#\s*define\s+([A-Za-z_]\w*)\b")], crate::pyre::MULTILINE);
    let macros: BTreeSet<Text> = finditer(&defs, &both, 0, both.len()).iter().map(|x| both[x[2].unwrap()..x[3].unwrap()].to_vec()).collect();
    if names.iter().any(|n| macros.contains(n)) {
        return Ok(vec![]);
    }
    let mut ctx = part.clean.clone();
    ctx.push('\n');
    ctx.extend_from_slice(header);
    if re(r"\b__repair_delta_snapshot\b").search(&ctx, 0).is_some() {
        return Ok(vec![]);
    }
    let start = part.opening + 1;
    let (init_s, _) = st("init");
    let (read_s, read_e) = st("read");
    let _ = (blank, strip);
    Ok(vec![(
        "measured_loop_delta_snapshot".to_string(),
        edit(
            source,
            &[
                (start, start, cs("\n    s32 __repair_delta_snapshot;")),
                (start + init_s, start + init_s, cs(&format!("__repair_delta_snapshot = {};\n    ", get("read").iter().collect::<String>()))),
                (start + read_s, start + read_e, cs("__repair_delta_snapshot")),
            ],
        ),
    )])
}

pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let _ = NUM;
    run(source, name, header, rows).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_loop_delta_snapshot.variants" => Some(super::wave6m_util::encode_variants(variants(&text(a[0]), &text(a[1]), &text(a[2]), &decode_rows(a[3])))),
        _ => None,
    }
}
