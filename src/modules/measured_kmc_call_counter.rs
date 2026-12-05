//! measured_kmc_call_counter.py: move a loop-counter initialization past a call when the target schedules it there.
//! Domain: `rows` are (marker, left, right) triples of str. A hexadecimal operand with a non-ASCII digit (which Python's
//! `int` accepts) makes `variants` answer `None` (keep the Python).
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, slice, slice_from, span};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    if !(25..=29).contains(&rows.len()) { return Some(vec![]); }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut found = false;
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] {
            let c = normalized_integer_lines(&[left.clone(), right.clone()])?;
            if c[0] == cs("move $s1, $zero") && c[1] == cs("nop") { found = true; }
        }
    }
    if !found { return Some(vec![]); }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    part.end = end;
    let body = part.body().to_vec();
    let source_re = re(&format!(
        r"(({IDENT})\s*=\s*0\s*;)\s*(if\s*\(\s*({IDENT})\s*\(\s*\(char\s*\*\)\s*&({IDENT})\s*\+\s*{NUMBER}\s*\)\s*!=\s*0\s*\)\s*\{{)"));
    // groups: 1 init, 2 counter, 3 guard, 4 call, 5 base
    let Some(draft) = source_re.search(&body, 0) else { return Some(vec![]) };
    let init = group(&body, &draft, 1).to_vec();
    let counter = group(&body, &draft, 2).to_vec();
    let call = group(&body, &draft, 4).to_vec();
    let (init_s, init_e) = span(&draft, 1);
    let (_, guard_e) = span(&draft, 3);
    let Some(guard_end) = close(&body, guard_e - 1, '{', '}') else { return Some(vec![]) };
    let c = esc(&counter);
    if re(&format!(r"\b{c}\b")).search(slice_from(&body, guard_end), 0).is_some()
        || re(&format!(r"\bs32\s+{c}\s*;")).search(slice(&body, 0, draft[0].unwrap()), 0).is_none()
        || re(&format!(r"(?:&|\+\+|--)\s*{c}\b")).search(&body, 0).is_some()
        || re(r"\bvolatile\b").search(slice(&part.clean, part.opening, part.end), 0).is_some()
        || re(&format!(r"jal {}\naddiu \$a0, \$a0, %lo\({IDENT}\)\nbeqz \$v0, \d+\nmove \$s1, \$zero", esc(&call)))
            .search(&target, 0).is_none() {
        return Some(vec![]);
    }
    let _ = sub;
    let start = part.opening + 1;
    let mut indent_init = cs("\n            ");
    indent_init.extend_from_slice(&init);
    let fixed = edit(source, &[(start + init_s, start + init_e, vec![]), (start + guard_e, start + guard_e, indent_init)]);
    Some(vec![("measured_call_then_counter_init".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_call_counter.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
