//! Rust twin of `global_element_load_stage.py`: a global's element stored last, read into a local above the statement
//! before it. `variants` answers `None` (`ni`) where Python raises (blocks nested deeper than 150, as in `copy_load_hoist`).
use super::copy_load_hoist::{after_declarations, blocks, fresh, line_indent, plain, statements};
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "global_element_load_stage";
const POSITIONS: usize = 4;
const LIMIT: usize = 16;
const SCALAR: &str = r"(?:[su](?:8|16|32)|f32|f64)";

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

/// `_element_type(context, name, indexed)`.
fn element_type(context: &[char], name: &[char], indexed: bool) -> Option<Text> {
    let tail = if indexed { r"\s*\[[^\]]*\]\s*;" } else { r"\s*;" };
    let m = re(&format!(r"\bextern\s+({SCALAR})\s+{}{tail}", s(name))).search(context, 0)?;
    Some(group(context, &m, 1).to_vec())
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some(part) = view(source, name) else { return Some(result) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return Some(result);
    }
    let clean = &part.clean;
    let Some(temp) = fresh(clean) else { return Some(result) };
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(clean);
    let at = after_declarations(clean, &part);
    let copy_pat = format!(
        r"([^=;{{}}]+?)\s*(?<![-+*/%&|^<>!=])=(?!=)\s*(({IDENT})(?:\s*\[\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\])?)\s*;"
    );
    let mut all = vec![];
    if blocks(clean, part.opening + 1, part.end - 1, 0, &mut all).is_err() {
        return None;
    }
    for (low, high) in all {
        let spans = statements(clean, low, high);
        let plains: Vec<_> = spans.iter().map(|&(a, b)| plain(&clean[a..b])).collect();
        for index in (1..spans.len()).rev() {
            let (a, b) = spans[index];
            let Some(found) = fullmatch(&[&cs(&copy_pat)], 0, &clean[a..b]) else { continue };
            let text = &clean[a..b];
            let lhs = group(text, &found, 1);
            if !(lhs.contains(&'*') || lhs.contains(&'.') || lhs.windows(2).any(|w| w == ['-', '>'])) {
                continue;
            }
            let load = group(text, &found, 2);
            let gname = group(text, &found, 3);
            let Some(kind) = element_type(&context, gname, load.contains(&'[')) else { continue };
            let written = re(&format!(r"\b{}\b", s(&escape(gname))));
            let mut offered = 0;
            for before in (0..index).rev() {
                let p = &plains[before];
                if !p.ok || p.stores.iter().any(|l| written.search(l, 0).is_some()) {
                    break;
                }
                let start = spans[before].0;
                let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                if !strip(&source[line..start]).is_empty() {
                    break;
                }
                let indent = line_indent(source, start);
                let mut decl = t("    ");
                decl.extend_from_slice(&kind);
                decl.push(' ');
                decl.extend_from_slice(&temp);
                decl.extend(t(";\n"));
                let mut assign = indent.clone();
                assign.extend_from_slice(&temp);
                assign.extend(t(" = "));
                assign.extend_from_slice(load);
                assign.extend(t(";\n"));
                let ls = found[4].unwrap();
                let le = found[5].unwrap();
                result.push((
                    FAMILY.to_string(),
                    edit(source, &[(at, at, decl), (line, line, assign), (a + ls, a + le, temp.clone())]),
                ));
                offered += 1;
                if offered >= POSITIONS || result.len() >= LIMIT {
                    break;
                }
            }
            if result.len() >= LIMIT {
                return Some(result);
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "global_element_load_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("-")))?;
            Some(list(&r, |(f, x)| tuple(&[fs(&t(f)), fs(x)])))
        }
        _ => None,
    }
}
