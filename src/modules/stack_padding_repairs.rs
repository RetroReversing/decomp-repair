//! `stack_padding_repairs.layout_candidates`: measured KMC stack-layout pass
//! (`app/stack_padding_repairs.py`), ported to Rust for the KMC GCC diff-gated router.
use super::cs;
use super::frame_padding_repairs;
use super::helpers::rx;
use super::integer_repair_support::view;
use super::measured_layout_repairs::{self, Report};
use super::mips_stack::Repair;
use super::pattern_repairs::close;
use super::stack_object_size_repairs;
use super::target_schedule_diff_repairs::Row;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";

fn has(pat: &str, text: &[char]) -> bool {
    rx(&[&cs(pat)], 0).search(text, 0).is_some()
}

fn report_from_repair(repair: Option<&Repair>) -> Report {
    match repair {
        None => Report::default(),
        Some(r) => Report {
            frame_delta: r.layout.frame_delta,
            saved_deltas: Some(r.layout.saved_deltas.clone()),
            local_deltas: Some(r.layout.local_deltas.clone()),
            frame_only_gap: r.frame_only_gap,
            local_operands: Some(
                r.layout
                    .local_operands
                    .iter()
                    .map(|o| (Some(o.target), Some(o.delta)))
                    .collect(),
            ),
        },
    }
}

/// `stack_padding_repairs.measured(source, name, arch, rows, evidence=report)`
pub fn measured(source: &[char], name: &[char], inferred_growth: Option<i128>) -> Vec<(String, Text)> {
    let Some(delta) = inferred_growth else { return vec![] };
    let Some(part) = view(source, name) else { return vec![] };
    let fresh = "__repair_stack_padding";
    if has(r"\b(?:volatile|asm|__asm__)\b", part.body()) || has(&format!(r"\b{fresh}\b"), &part.clean) {
        return vec![];
    }
    let decl_re = rx(
        &[&cs(&format!(
            r"(?:typedef\b|struct\b|union\b|{IDENT}(?:[ \t]+{IDENT})*[ \t]+\**[ \t]*{IDENT}\s*(?=[;=,\[]))"
        ))],
        0,
    );
    let mut pos = part.opening + 1;
    let mut last = pos;
    while pos < part.end - 1 {
        while pos < part.end - 1 && part.clean[pos].is_whitespace() {
            pos += 1;
        }
        if decl_re.match_at(&part.clean, pos).is_none() {
            break;
        }
        let mut end = pos;
        while end < part.end - 1 && part.clean[end] != ';' {
            let ch = part.clean[end];
            if matches!(ch, '(' | '{' | '[') {
                let closer = match ch {
                    '(' => ')',
                    '{' => '}',
                    _ => ']',
                };
                let Some(next_pos) = close(&part.clean, end, ch, closer) else { return vec![] };
                end = next_pos;
            } else {
                end += 1;
            }
        }
        if end >= part.end - 1 {
            return vec![];
        }
        last = end + 1;
        pos = last;
    }
    let note = format!("\n/* Inferred frame reservation; original purpose unknown. */\nchar {fresh}[{delta}];");
    let mut out = Vec::with_capacity(source.len() + note.len());
    out.extend_from_slice(&source[..last]);
    out.extend(note.chars());
    out.extend_from_slice(&source[last..]);
    vec![("inferred_frame_reservation".to_string(), out)]
}

pub fn layout_candidates(
    source: &str,
    name: &str,
    header: &str,
    arch: &str,
    rows: &[Row],
    flags: &[String],
    asm: &str,
    repair: Option<&Repair>,
) -> Option<Vec<(String, Text)>> {
    let (src, nm, hdr, asm_c) = (cs(source), cs(name), cs(header), cs(asm));
    let crow: Vec<(Text, Text, Text)> = rows.iter().map(|r| (cs(&r[0]), cs(&r[1]), cs(&r[2]))).collect();
    let frame_delta = repair.and_then(|r| r.layout.frame_delta).unwrap_or(0);
    let mut result: Vec<(String, Text)> = vec![];
    if arch == "mips" && !asm.is_empty() && frame_delta > 0 {
        result.extend(frame_padding_repairs::forwarded_variants(source, name, header, rows, asm, frame_delta)?);
    }
    if !asm.is_empty() && frame_delta > 0 && rows.iter().all(|r| r[0] == " " || r[0] == "s") {
        result.extend(stack_object_size_repairs::variants(&src, &nm, &asm_c)?);
        if repair.and_then(|r| r.frame_only_gap).is_some() {
            result.extend(stack_object_size_repairs::record_variants(&src, &nm, &asm_c, &hdr)?);
        }
    }
    let report = report_from_repair(repair);
    result.extend(measured_layout_repairs::unused_frame_array(&src, &nm, &crow, &report).ok()?);
    if let Some(scoped) = measured_layout_repairs::scoped_frame_array(&src, &nm, &crow, &report).ok()? {
        result.push(("inferred_frame_reservation".to_string(), scoped));
    }
    result.extend(measured(&src, &nm, repair.and_then(|r| r.inferred_growth)));
    let flag_texts: Vec<Text> = flags.iter().map(|f| cs(f)).collect();
    result.extend(measured_layout_repairs::paired_word_copy(&src, &nm, &hdr, &crow, None, &flag_texts).ok()?);
    Some(result)
}
