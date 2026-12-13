//! stack_call_output_repairs.py: recover a float component consumed separately from two stack-buffer calls.
//! `None` ("keep the Python") only for a number the Python `int()` would read beyond 127 bits.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close_paren, group, py_int, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "stack_call_output_phases";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9]\d*)";
const FPR: &str = r"\$f(?:[asvt]?\d+)";
const SAVED: &str = r"\$(?:fp|s[0-7])";
const FLOAT_TYPE: &str = "(?:f32|float)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `int(text, 0)` for the `NUMBER` spellings.
fn int0(t: &[char]) -> Option<i128> {
    let hex = t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X');
    py_int(t, if hex { 16 } else { 10 })
}

fn full(pattern: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(pattern)], 0, t)
}

/// `_written_to_saved(window, offset)`.
fn written_to_saved(window: &[Text], offset: i128) -> Option<Option<Text>> {
    let read = format!(r"lwc1\s+({FPR}),\s*({NUMBER})\(\$sp\)");
    let sub = format!(r"sub\.s\s+({FPR}),\s*\1,\s*({FPR})");
    let keep = format!(r"mfc1\s+({SAVED}),\s*({FPR})");
    for (i, row) in window.iter().enumerate() {
        let Some(loaded) = full(&read, row) else { continue };
        if int0(group(row, &loaded, 2))? != offset {
            continue;
        }
        let lreg = group(row, &loaded, 1).to_vec();
        for j in i + 1..(i + 15).min(window.len()) {
            if let Some(subtract) = full(&sub, &window[j]) {
                if group(&window[j], &subtract, 2) == &lreg[..] {
                    let target = group(&window[j], &subtract, 1).to_vec();
                    let transfers = format!(r"mtc1\s+(\$\w+),\s*{}", esc(&target));
                    let mut original: Option<Text> = None;
                    for r in window[j.saturating_sub(8)..j].iter().rev() {
                        if let Some(m) = full(&transfers, r) {
                            original = Some(group(r, &m, 1).to_vec());
                            break;
                        }
                    }
                    for following in &window[j + 1..(j + 6).min(window.len())] {
                        if let Some(saved) = full(&keep, following) {
                            if group(following, &saved, 2) == &target[..] && Some(group(following, &saved, 1).to_vec()) == original {
                                return Some(Some(group(following, &saved, 1).to_vec()));
                            }
                        }
                    }
                    break;
                }
            }
            if re(&format!(r"\S+\s+{}(?:,|$)", esc(&lreg))).match_at(&window[j], 0).is_some()
                || full(&format!(r"mtc1\s+\$\w+,\s*{}", esc(&lreg)), &window[j]).is_some()
            {
                break;
            }
        }
    }
    Some(None)
}

/// `_target_register(assembly, callee, index)`.
fn target_register(assembly: &[Text], callee: &[char], index: i128) -> Option<Option<Text>> {
    let jal = format!(r"jal\s+{}", esc(callee));
    let calls: Vec<usize> = (0..assembly.len().saturating_sub(1)).filter(|&i| full(&jal, &assembly[i]).is_some()).collect();
    if calls.len() != 2 {
        return Some(None);
    }
    let arg = format!(r"addiu\s+\$a0,\s*\$sp,\s*({NUMBER})");
    let mut slots = vec![];
    for &i in &calls {
        let row = &assembly[i + 1];
        match full(&arg, row) {
            Some(m) => slots.push(int0(group(row, &m, 1))?),
            None => return Some(None),
        }
    }
    if slots[0] != slots[1] {
        return Some(None);
    }
    let offset = slots[0] + 4 * index;
    let control = re(r"(?:b\w*|j\w*|break|syscall)\b");
    let mut saved: Vec<Option<Text>> = vec![];
    for &call in &calls {
        let mut window: Vec<Text> = vec![];
        let from = call + 2;
        let to = (call + 26).min(assembly.len());
        if from < to {
            for row in &assembly[from..to] {
                if control.match_at(row, 0).is_some() {
                    break;
                }
                window.push(row.clone());
            }
        }
        saved.push(written_to_saved(&window, offset)?);
    }
    Some(if saved[0] == saved[1] { saved[0].clone() } else { None })
}

/// `_source_calls(part, buffer, before)`: (match start, indent, callee, end of the statement).
fn source_calls(part: &View, buffer: &[char], before: usize) -> Vec<(usize, Text, Text, usize)> {
    let expr = re_m(&format!(r"^([ \t]*)({IDENT})\s*\(\s*{}\b\s*,", esc(buffer)));
    let mut out = vec![];
    let clean = &part.clean;
    for hit in super::pattern_repairs::finditer(&expr, clean, part.opening + 1, before) {
        let (c0, c1) = span(&hit, 2);
        let (h0, h1) = span(&hit, 0);
        let Some(offset) = (c0..h1).find(|&p| clean[p] == '(') else { continue };
        let Some(end) = close_paren(clean, offset) else { continue };
        if end > before {
            continue;
        }
        let Some(suffix) = re(r"\s*;").match_at(slice(clean, 0, before), end) else { continue };
        let _ = c1;
        match rstrip(slice(clean, part.opening, h0)).last() {
            Some(c) if ";{}".contains(*c) => {}
            _ => continue,
        }
        out.push((h0, group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec(), suffix[1].unwrap()));
    }
    out
}

/// `variants(source, name, rows)`: `rows` are the assembly rows' second items (`row[1]`).
pub fn variants(source: &[char], name: &[char], rows: &[Text]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if rows.is_empty() || rows.len() > 8192 {
        return Some(vec![]);
    }
    let targets: Vec<Text> = rows
        .iter()
        .filter(|r| !strip(r).is_empty())
        .map(|r| {
            let cut = r.iter().position(|&c| c == ';').unwrap_or(r.len());
            strip(&r[..cut]).to_vec()
        })
        .collect();
    let clean = &part.clean;
    let repeated = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*\(\s*(0\.0[fF])\s*-\s*({IDENT})\s*\[\s*({NUMBER})\s*\]\s*\)\s*-\s*\3\s*\[\s*\4\s*\]\s*;"
    ));
    let label = re_m(r"^[ \t]*[A-Za-z_]\w*\s*:(?!:)|\b(?:case\s+[^:{}\n]+|default\s*):");
    let mut proposals = vec![];
    for hit in super::pattern_repairs::finditer(&repeated, clean, part.opening + 1, part.end) {
        let (h0, h1) = span(&hit, 0);
        let value = group(clean, &hit, 1).to_vec();
        let seed = group(clean, &hit, 2).to_vec();
        let buf = group(clean, &hit, 3).to_vec();
        let index_text = group(clean, &hit, 4).to_vec();
        let index = int0(&index_text)?;
        let (b, v) = (esc(&buf), esc(&value));
        let arrays = re_m(&format!(r"^[ \t]*{FLOAT_TYPE}\s+{b}\s*\[\s*(\d+)\s*\]\s*;")).find_all(part.body());
        let locals = re_m(&format!(r"^[ \t]*{FLOAT_TYPE}\s+{v}\s*;")).find_all(slice(clean, part.opening + 1, h0));
        if arrays.len() != 1 || locals.len() != 1 {
            continue;
        }
        if index >= py_int(group(part.body(), &arrays[0], 1), 10)? {
            continue;
        }
        let calls = source_calls(&part, &buf, h0);
        if calls.len() != 2 || calls[0].2 != calls[1].2 {
            continue;
        }
        let scope = block_path(&part, h0);
        if scope.is_empty() || calls.iter().any(|c| block_path(&part, c.0) != scope) {
            continue;
        }
        let between = slice(clean, calls[0].3, h0);
        if label.search(between, 0).is_some()
            || re(&format!(r"\b(?:{v}|goto|break|continue|return)\b")).search(between, 0).is_some()
            || re(&format!(r"(?&)\s*\(*\s*{v}\b")).search(part.body(), 0).is_some()
        {
            continue;
        }
        let register = match target_register(&targets, &calls[0].2, index)? {
            Some(r) => r,
            None => continue,
        };
        let mut expected = cs("var_");
        expected.extend_from_slice(register.strip_prefix(&['$'][..]).unwrap_or(&register));
        if value != expected {
            continue;
        }
        let mut operand = buf.clone();
        operand.push('[');
        operand.extend_from_slice(&index_text);
        operand.push(']');
        let mut before = cs("\n");
        before.extend_from_slice(&calls[0].1);
        before.extend_from_slice(&value);
        before.extend(cs(" = "));
        before.extend_from_slice(&seed);
        before.extend(cs(" - "));
        before.extend_from_slice(&operand);
        before.push(';');
        let mut after = value.clone();
        after.extend(cs(" -= "));
        after.extend_from_slice(&operand);
        after.push(';');
        let (v0, _) = span(&hit, 1);
        let edits: Vec<Edit> = vec![(calls[0].3, calls[0].3, before), (v0, h1, after)];
        proposals.push((FAMILY.to_string(), edit(source, &edits)));
    }
    proposals.truncate(3);
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_call_output_repairs.variants" => {
            let mut rows: Vec<Text> = vec![];
            for r in items(a[2]) {
                let parts = items(r);
                if parts.len() < 2 {
                    return Some("ni".to_string());
                }
                rows.push(text(parts[1]));
            }
            Some(match variants(&text(a[0]), &text(a[1]), &rows) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
