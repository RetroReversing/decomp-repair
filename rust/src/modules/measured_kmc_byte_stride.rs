//! measured_kmc_byte_stride.py: recover byte-strided lookups and a masked argument forwarded to a call.
//! `variants(source, name, header, rows)` with `rows` (marker, left, right) triples. `None` (`ni`): a hexadecimal operand with
//! a non-ASCII digit makes `normalized_integer_lines` hand over, or `int(field, 0)` raises (a leading-zero decimal) or a field
//! is beyond 128 bits.
use super::csource::blank;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, span};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn lit(s: &str) -> Text {
    s.chars().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(10..=65).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target_lines = normalized_integer_lines(&lefts)?;
    let mut target: Text = vec![];
    for (i, l) in target_lines.iter().enumerate() {
        if i > 0 {
            target.push('\n');
        }
        target.extend_from_slice(l);
    }
    let mut changes: Vec<(Text, Text)> = vec![];
    for (tag, left, right) in rows {
        if st(tag) != " " {
            let n = normalized_integer_lines(&[left.clone(), right.clone()])?;
            changes.push((n[0].clone(), n[1].clone()));
        }
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return none };
    part.end = end;
    let has = |a: &str, b: &str| changes.iter().any(|(x, y)| *x == lit(a) && *y == lit(b));
    let call_pat = cs(&format!(
        r"addiu \$sp, \$sp, -24\nsw \$s0, 16\(\$sp\)\nmove \$s0, \$a1\nsw \$ra, 20\(\$sp\)\njal ({IDENT})\nandi \$a1, \$s0, 65535\nsb \$s0, (\d+)\(\$v0\)\nlw \$ra, 20\(\$sp\)\nlw \$s0, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24"
    ));
    let (family, fixed): (&str, Option<Text>);
    let byte_re = re(&format!(
        r"lui \$at, %hi\(({IDENT})\)\naddu \$at, \$at, \$(?:s2|v0)\n(lbu|sb) \$v0, %lo\(\1\)\(\$at\)"
    ));
    let call_hit = fullmatch(&[&call_pat], 0, &target);
    let byte_hit = byte_re.search(&target, 0);
    if call_hit.is_some() && has("andi $a1, $s0, 65535", "andi $a0, $a1, 65535") {
        fixed = call(&part, name, header, &target, &call_hit.unwrap())?;
        family = "measured_masked_second_call_argument";
    } else if let Some(b) = byte_hit.filter(|b| {
        let (table, op) = (st(group(&target, b, 1)), st(group(&target, b, 2)));
        has(&format!("{op} $v0, %lo({table})($at)"), &format!("{} $v0, %lo({table})($at)", if op == "lbu" { "lw" } else { "sw" }))
    }) {
        let load = re(&format!(r"lui \$at, %hi\(({IDENT})\)\naddu \$at, \$at, \$v1\nlw \$v1, %lo\(\1\)\(\$at\)")).search(&target, 0);
        fixed = byte(&part, &target, &b, load.as_ref(), &has);
        family = "measured_indexed_byte_global";
    } else {
        return none;
    }
    Some(match fixed {
        Some(f) if !f.is_empty() => vec![(family.to_string(), f)],
        _ => vec![],
    })
}

/// `_call`: `Some(None)` is Python's `None` (no repair); the outer `None` is a Python raise.
fn call(part: &View, name: &[char], header: &[char], target: &[char], hit: &[Option<usize>]) -> Option<Option<Text>> {
    let callee = st(group(target, hit, 1));
    let field = group(target, hit, 2);
    let head = &part.clean[..part.opening];
    let sig = re(&format!(r"\bvoid {}\(s32 ({IDENT}), (s8) ({IDENT})\)\s*$", esc(name))).search(head, 0);
    let Some(sig) = sig else { return Some(None) };
    let body = part.body();
    let body_pat = cs(&format!(
        r"\s*M2C_FIELD\({callee}\(({IDENT}) & 0xFFFF\), s8 \*, (0[xX][0-9A-Fa-f]+|\d+)\) = \1;\s*"
    ));
    let Some(b) = fullmatch(&[&body_pat], 0, body) else { return Some(None) };
    if group(head, &sig, 3) != group(body, &b, 1) {
        return Some(None);
    }
    let bf = int0(group(body, &b, 2)).ok()?;
    let tf = int0(field).ok().flatten();
    // (the target's field is `\d+`: Python reads it as plain decimal `int(...)`, which int0 reads the same when no leading zero)
    let (Some(bf), Some(tf)) = (bf, st(field).parse::<u128>().ok().or(tf)) else { return None };
    if bf != tf {
        return Some(None);
    }
    let mut outside = blank(header);
    outside.extend_from_slice(&head[..sig[0].unwrap()]);
    outside.extend_from_slice(&part.clean[part.end.min(part.clean.len())..]);
    if re(&format!(r"\b{}\b", esc(name))).search(&outside, 0).is_some()
        || re(&format!(r"\bvoid\s*\*{callee}\(\);")).search(head, 0).is_none()
    {
        return Some(None);
    }
    let start = part.opening + 1;
    let c = re(&format!(r"\b{callee}\(")).search(body, 0)?;
    let at = start + c[1].unwrap();
    let (ts, te) = span(&sig, 2);
    let mut ins = group(head, &sig, 1).to_vec();
    ins.extend(", ".chars());
    Some(Some(edit(&part.source, &[(ts, te, lit("s32")), (at, at, ins)])))
}

fn byte(
    part: &View,
    target: &[char],
    t: &[Option<usize>],
    load: Option<&Vec<Option<usize>>>,
    has: &dyn Fn(&str, &str) -> bool,
) -> Option<Text> {
    let (byte, mode) = (st(group(target, t, 1)), st(group(target, t, 2)));
    let body = part.body();
    let mut args: Vec<(usize, usize, Text)> = vec![];
    let replacement: Text;
    if mode == "lbu" {
        let load = load?;
        if !has("sll $v1, $v1, 2", "sll $v1, $v1, 4") {
            return None;
        }
        let pointer = st(group(target, load, 1));
        let hit = re(&format!(r"\*\(&{pointer} \+ \(\(({IDENT}) & 0xFFFF\) \* 0x64\)\)")).search(body, 0)?;
        let index = st(group(body, &hit, 1));
        args.push((
            hit[0].unwrap(),
            hit[1].unwrap(),
            lit(&format!("*(void **)((char *)&{pointer} + (({index} & 0xFFFF) * 0x64))")),
        ));
        let found = re(&format!(r"\*\(&{byte} \+ \(\(({IDENT}) & 0xFFFF\) \* 0x64\)\)")).search(body, 0)?;
        if group(body, &found, 1) != group(body, &hit, 1) {
            return None;
        }
        replacement = lit(&format!("*(u8 *)((char *)&{byte} + (({index} & 0xFFFF) * 0x64))"));
        args.push((found[0].unwrap(), found[1].unwrap(), replacement));
    } else {
        if !has("sll $s2, $v0, 2", "sll $s2, $v0, 4") {
            return None;
        }
        let addr = re(&format!(r"({IDENT}) = ({IDENT}) \+ &({IDENT});")).search(body, 0)?;
        let (tmp, offset, base) = (st(group(body, &addr, 1)), st(group(body, &addr, 2)), st(group(body, &addr, 3)));
        args.push((addr[0].unwrap(), addr[1].unwrap(), lit(&format!("{tmp} = {offset} + (u8 *)&{base};"))));
        let found = re(&format!(r"\*\(&{byte} \+ {offset}\)")).search(body, 0)?;
        replacement = lit(&format!("*(u8 *)((char *)&{byte} + {offset})"));
        args.push((found[0].unwrap(), found[1].unwrap(), replacement));
    }
    let start = part.opening + 1;
    let edits: Vec<_> = args.into_iter().map(|(a, b, r)| (start + a, start + b, r)).collect();
    Some(edit(&part.source, &edits))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_byte_stride.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
