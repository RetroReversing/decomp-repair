//! measured_kmc_event_field_order.py: recover the measured order of disjoint event fields before an indirect call.
//! Domain: `rows` are (marker, left, right) triples. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`, or a field offset/literal that Python's `int` rejects or that
//! does not fit an `i128`.
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, integer, py_int, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, slice};

type Text = Vec<char>;
type Row = (Text, Text, Text);

/// `variants(source, name, header, rows)`; `None`: keep the Python (see the module note).
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(30..=45).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let observed = re(r"addiu \$v0, \$zero, (\d+)\nsh \$v0, (\d+)\(\$a2\)\nandi \$v0, \$s2, 255\nsw \$v0, (\d+)\(\$a2\)").search(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker != &[' '] {
            changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?);
        }
    }
    let has = |a: &[char], b: &str| changes.iter().any(|c| c.len() == 2 && c[0] == a && c[1] == cs(b));
    let Some(observed) = observed else { return none };
    let (o_lit, o_half, o_word) = (group(&target, &observed, 1), group(&target, &observed, 2), group(&target, &observed, 3));
    if !has(&cs("andi $v0, $s2, 255"), "") || !has(&cs(&format!("sw $v0, {}($a2)", o_word.iter().collect::<String>())), "") {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return none,
    };
    part.end = end;
    let body = part.body().to_vec();
    let draft_re = re(&format!(
        r"(M2C_FIELD\(({IDENT}), s32 \*, ({NUMBER})\)\s*=\s*\(s32\)\s*\(({IDENT})\s*&\s*0xFF\)\s*;)\s*(M2C_FIELD\(\2, s16 \*, ({NUMBER})\)\s*=\s*({NUMBER})\s*;)"
    ));
    let Some(draft) = draft_re.search(&body, 0) else { return none };
    let (wordoff, halfoff, literal, arg) = (group(&body, &draft, 3), group(&body, &draft, 6), group(&body, &draft, 7), group(&body, &draft, 4));
    if integer(wordoff)? != py_int(o_word, 10)? || integer(halfoff)? != py_int(o_half, 10)? || integer(literal)? != py_int(o_lit, 10)? {
        return none;
    }
    let esc = |t: &[char]| -> String { escape(t).iter().collect() };
    let sig = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bvoid {}\(void \*{IDENT}, void \*{IDENT}, s32 {}\)\s*$", esc(name), esc(arg))).search(sig, 0).is_none()
        || re(r"\bvolatile\b").search(slice(&part.clean, part.opening, part.end), 0).is_some()
    {
        return none;
    }
    let (word, half) = (integer(wordoff)?, integer(halfoff)?);
    if !(word + 4 <= half || half + 2 <= word) {
        return none;
    }
    let start = part.opening + 1;
    let (w_s, w_e) = (draft[2].unwrap(), draft[3].unwrap());
    let (h_s, h_e) = (draft[10].unwrap(), draft[11].unwrap());
    let fixed = edit(
        source,
        &[(start + w_s, start + w_e, group(&body, &draft, 5).to_vec()), (start + h_s, start + h_e, group(&body, &draft, 1).to_vec())],
    );
    Some(vec![("measured_disjoint_event_field_order".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_event_field_order.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
