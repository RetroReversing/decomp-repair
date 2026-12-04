//! measured_frameless_padding.py: try a measured unused frame when the draft has no stack frame at all.
//! Domain: `rows` are (marker, target, candidate) triples of str; a branch target or frame size that does not fit an
//! `i128`, or a hexadecimal digit Python's `int` accepts that is not ASCII, answers `None` (keep the Python).
use super::cs;
use super::integer_repair_support::{edit, view};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{group, py_int, re};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn side(rows: &[Row], n: usize) -> Option<Vec<Text>> {
    let lines: Vec<Text> = rows.iter().map(|r| if n == 1 { r.1.clone() } else { r.2.clone() }).filter(|l| !l.is_empty()).collect();
    normalized_integer_lines(&lines)
}

/// `variants(source, name, header, rows)`: `[(family, source)]`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let (target, candidate) = (side(rows, 1)?, side(rows, 2)?);
    if target.len() != candidate.len() + 1 || candidate.len() < 3 {
        return none;
    }
    let start = re(r"addiu \$sp, \$sp, -(\d+)\Z");
    let Some(sm) = start.match_at(&target[0], 0) else { return none };
    let Some(size) = py_int(group(&target[0], &sm, 1), 10) else { return none }; // too big for the 8..=32 range
    let tail = |n: usize, v: &[Text], want: [&str; 2]| v.len() >= n && v[v.len() - 2..].iter().zip(want).all(|(a, b)| *a == cs(b));
    let frame_end = format!("addiu $sp, $sp, {size}");
    if !(8..=32).contains(&size) || size % 8 != 0 || !tail(2, &target, ["jr $ra", &frame_end]) {
        return none;
    }
    let jal = re(r"jalr?\b");
    if !tail(2, &candidate, ["jr $ra", "nop"])
        || candidate.iter().any(|l| l.windows(3).any(|w| w == ['$', 's', 'p']) || jal.match_at(l, 0).is_some())
    {
        return none;
    }
    let mut trial: Vec<Text> = target[1..target.len() - 1].to_vec();
    trial.push(cs("nop"));
    let branch = re(r"(?P<prefix>b(?:eq|ne|eqz|nez|lez|gtz|ltz|gez)\s+[^\n]*,\s*)(?P<target>\d+)$");
    let (pi, ti) = (branch.names["prefix"], branch.names["target"]);
    let full = |l: &[char]| branch.match_at(l, 0).filter(|m| m[1] == Some(l.len()));
    for (l, r) in trial.iter().zip(&candidate) {
        if l == r {
            continue;
        }
        let (Some(a), Some(b)) = (full(l), full(r)) else { return none };
        if group(l, &a, pi) != group(r, &b, pi) {
            return none;
        }
        if py_int(group(l, &a, ti), 10)? != py_int(group(r, &b, ti), 10)? + 4 {
            return none;
        }
    }
    let Some(part) = view(source, name) else { return none };
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b__repair_unused_frame\b").search(&context, 0).is_some() {
        return none;
    }
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return none;
    }
    let text = cs(&format!("\n    s32 __repair_unused_frame[{}];", size / 4));
    Some(vec![(cs("measured_frameless_padding"), edit(source, &[(part.opening + 1, part.opening + 1, text)]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_frameless_padding.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
