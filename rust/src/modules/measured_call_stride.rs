//! measured_call_stride.py: stage a byte index's shift/add stride before the first of two calls, when the measured rows
//! show the target's scaled index moved. `rows` are `(kind, left, right)` triples. Python raises (IndexError) where
//! `changed` points outside `rows`; `variants` answers `Err(())` then (`ni`). Complete otherwise.
use super::integer_repair_support::{calls, edit, integer, split_args, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, slice, Edit};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Row = [Text; 3];

fn target_pattern() -> String {
    format!(
        r"(?:sll \$a0, \$a1, 1\nlui \$at, %hi\((?P<input>{IDENT})\)\nlwc1 \$\w+, %lo\((?P=input)\)\(\$at\)\nlui \$at, {NUMBER}\nmtc1 \$at, \$\w+\nnop\nmul\.s (?P<result>\$\w+), \$\w+, \$\w+\nlui \$v0, %hi\((?P<base>{IDENT})\)\nlw \$v0, %lo\((?P=base)\)\(\$v0\)\naddu \$a0, \$a0, \$a1\nsll \$a0, \$a0, 2\nlui \$at, %hi\((?P<output>{IDENT})\)\nswc1 (?P=result), %lo\((?P=output)\)\(\$at\)\njal (?P<call>{IDENT})\naddu \$a0, \$v0, \$a0)\Z"
    )
}

fn field(kind: &str) -> String {
    format!(r"M2C_FIELD\(\s*&{IDENT}\s*,\s*{kind}\s*\*,\s*{NUMBER}\s*\)")
}

fn full(pattern: &str) -> Regex {
    re(&format!(r"(?:{pattern})\Z"))
}

fn starts_any(t: &[char], prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| t.starts_with(&cs(p)))
}

fn row(rows: &[Row], i: usize) -> Result<&Row, ()> {
    rows.get(i).ok_or(())
}

fn paired_scale(rows: &[Row], changed: &[i64]) -> Result<Option<(Text, Text)>, ()> {
    if changed.iter().any(|&c| c < 0) {
        return Err(());
    }
    let c: Vec<usize> = changed.iter().map(|&c| c as usize).collect();
    let first = c[0];
    if first == 0 {
        return Ok(None);
    }
    if c != [first, first + 7, first + 8, first + 9, first + 10, first + 14] {
        return Ok(None);
    }
    if !starts_any(&row(rows, first - 1)?[1], &["beq ", "bne ", "beqz ", "bnez "]) {
        return Ok(None);
    }
    let joined: Text = rows[first.min(rows.len())..(first + 15).min(rows.len())].iter().map(|r| r[1].clone()).collect::<Vec<_>>().join(&'\n');
    let pat = full(&target_pattern());
    let Some(target) = pat.match_at(&joined, 0) else { return Ok(None) };
    let _ = &target;
    let swap = re(r"\$(?:a0|v0)\b");
    let mut changes: Vec<Text> = vec![];
    for &i in &c[..5] {
        let t = &row(rows, i)?[1];
        let mut out = vec![];
        let mut last = 0;
        for m in swap.find_all(t) {
            out.extend_from_slice(&t[last..m[0].unwrap()]);
            out.extend(if t[m[0].unwrap() + 1] == 'a' { cs("$v0") } else { cs("$a0") });
            last = m[1].unwrap();
        }
        out.extend_from_slice(&t[last..]);
        changes.push(out);
    }
    changes.push(cs("addu $a0, $a0, $v0"));
    for (&i, expected) in c.iter().zip(&changes) {
        let r = row(rows, i)?;
        if r[0] != cs("r") || &r[2] != expected {
            return Ok(None);
        }
    }
    let lbu = full(r"lbu \$a1, (?:0x0|0)?\(\$s[0-7]\)");
    if !rows[..first.min(rows.len())].iter().any(|r| lbu.match_at(&r[1], 0).is_some()) {
        return Ok(None);
    }
    let following: Vec<Text> = rows[(first + 15).min(rows.len())..].iter().filter(|r| r[1].starts_with(&cs("jal "))).map(|r| r[1][4..].to_vec()).collect();
    let call = group(&joined, &target, target_call_group()).to_vec();
    if following.len() != 1 || following[0] == call {
        return Ok(None);
    }
    Ok(Some((call, following[0].clone())))
}

/// The number of the `call` group in `target_pattern` (input, result, base, output, call: 1..5).
fn target_call_group() -> usize {
    5
}

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

fn staged_scale(source: &[char], name: &[char], header: &[char], rows: &[Row], changed: &[i64]) -> Result<Option<Text>, ()> {
    let both: Text = source.iter().chain(header).copied().collect();
    if super::pattern_repairs::find_text(source, &cs("M2C_FIELD"), 0).is_none() || super::pattern_repairs::find_text(&both, &cs("__repair_stride_"), 0).is_some() {
        return Ok(None);
    }
    let Some(pair) = paired_scale(rows, changed)? else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let sites: Vec<Vec<(usize, usize)>> = [&pair.0, &pair.1].iter().map(|c| calls(&part, c)).collect();
    if sites.iter().any(|f| f.len() != 1) {
        return Ok(None);
    }
    let ((start, end), (later, later_end)) = (sites[0][0], sites[1][0]);
    let first = slice(&part.clean, start, end);
    let second = slice(&part.clean, later, later_end);
    let operands = split_args(first);
    let later_operands = split_args(second);
    if operands.len() != 2 || later_operands.len() != 2 || later <= end {
        return Ok(None);
    }
    let scale = slice(first, operands[0].0, operands[0].1);
    let index = strip(slice(first, operands[1].0, operands[1].1));
    if full(&field("u8")).match_at(index, 0).is_none() || strip(slice(second, later_operands[0].0, later_operands[0].1)) != strip(scale) {
        return Ok(None);
    }
    let idx_e: String = escape(index).iter().collect();
    let prod = full(&format!(r"\s*(?P<base>{})\s*\+\s*\(\s*{idx_e}\s*\*\s*(?P<stride>{NUMBER})\s*\)\s*", field("s32")));
    let Some(product) = prod.match_at(scale, 0) else { return Ok(None) };
    let (base, stride) = (group(scale, &product, 1), group(scale, &product, 2));
    if integer(stride) != Some(12) {
        return Ok(None);
    }
    let prefix = slice(&part.clean, part.opening + 1, start);
    let ff = field("f32");
    let fp = format!(r"{ff}\s*\*\s*\d+\.\d+[fF]");
    let rhs = format!(r"(?:{fp}|\(f32\)\s*\(\s*{fp}\s*\))");
    let pc: String = pair.0.iter().collect();
    let st = re(&format!(r"{{\n(?P<indent>[ \t]+){ff}\s*=\s*{rhs};[ \t]*\n(?P<call>[ \t]*){pc}\($"));
    let Some(store) = st.search(prefix, 0) else { return Ok(None) };
    let (indent, call_ws) = (group(prefix, &store, 1), group(prefix, &store, 2));
    let s_start = store[0].unwrap();
    if indent != call_ws || super::pattern_repairs::find_text(slice(prefix, 0, s_start), index, 0).is_none() {
        return Ok(None);
    }
    let spot = part.opening + 1;
    let declaration = spot + store[2].unwrap();
    let call_start = spot + store[4].unwrap();
    let ind: String = indent.iter().collect();
    let idx: String = index.iter().collect();
    let b: String = base.iter().collect();
    let edits: Vec<Edit> = vec![
        (declaration, declaration, cs(&format!("{ind}s32 __repair_stride_index = {idx};\n{ind}s32 __repair_stride_offset;\n"))),
        (call_start, call_start, cs(&format!("{ind}__repair_stride_offset = (__repair_stride_index << 1) + __repair_stride_index;\n{ind}__repair_stride_offset = __repair_stride_offset << 2;\n"))),
        (start, start + operands[0].1, cs(&format!("{b} + __repair_stride_offset"))),
    ];
    Ok(Some(edit(source, &edits)))
}

pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], changed: &[i64]) -> Result<Vec<(Text, Text)>, ()> {
    if changed.len() == 6 {
        if let Some(c) = staged_scale(source, name, header, rows, changed)? {
            return Ok(vec![(cs("staged_call_stride"), c)]);
        }
    }
    Ok(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, list, s, text, tuple};
    match name {
        "measured_call_stride.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| {
                let p = items(r);
                [text(p[0]), text(p[1]), text(p[2])]
            }).collect();
            let changed: Vec<i64> = items(a[4]).iter().map(|x| x.parse().unwrap()).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &changed) {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
