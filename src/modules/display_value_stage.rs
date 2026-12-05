//! display_value_stage.py: a display command's colour word computed into a local before the cursor is read.
//! Complete; `None` ("keep the Python") where the Python raises (an octal-looking number in a record typedef).
use super::cs;
use super::display_cursor_record_repairs as dcr;
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{find_text, finditer, group, re, re_m, slice, Edit};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "display_value_stage";
const LIMIT: usize = 8;
const LOCAL: &str = "stage";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";
const RECORD: &str = "CursorRecord";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_value_store(text, records)`: (pointer, value) of a record word store or a store through a raw cast / member.
fn value_store(text: &[char], records: &std::collections::BTreeMap<Text, (Text, i128)>) -> R<Option<(Text, Text)>> {
    let rs = re(&format!(
        r"\(\(\s*{IDENT}\s*\*\s*\)\s*({IDENT})\s*\)\s*\[\s*(?:{NUMBER})\s*\]\s*\.\s*w[01]\s*=(?!=)\s*([^;]+?)\s*;\Z"
    ));
    if let Some(m) = rs.match_at(text, 0) {
        return Ok(Some((group(text, &m, 1).to_vec(), group(text, &m, 2).to_vec())));
    }
    Ok(dcr::store_of(text, records)?.map(|s| (s.pointer, s.value)))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let spans = dcr::statements(clean, part.opening + 1, part.end - 1);
    let head = &clean[..part.opening];
    let records = dcr::records_of(head)?;
    let heavy = re(r"\*\s*\(|[A-Za-z_]\w*\s*\*\s*[A-Za-z_(]|<<");
    let stop = re(r"[{}]|\b(?:if|else|while|for|goto|return|switch|case|break)\b|:|\b[A-Za-z_]\w*\s*\(");
    let pointer_re = re_m(&format!(r"^[ \t]*extern\s+(?:void|char|s8|u8|s32|u32|int|unsigned|{RECORD})\s*\*\s*(?:volatile\s+)?({IDENT})\s*;"));
    let mut result: Vec<(String, Text)> = vec![];
    for pointer in finditer(&pointer_re, head, 0, head.len()) {
        let cursor = group(head, &pointer, 1).to_vec();
        let c = st(&escape(&cursor));
        let read = re(&format!(r"({IDENT})\s*=\s*{c}\s*;\Z"));
        let write = re(&format!(r"{c}\s*="));
        for (i, &(a, b0)) in spans.iter().enumerate() {
            let Some(hit) = read.match_at(&clean[a..b0], 0) else { continue };
            let x = group(&clean[a..b0], &hit, 1).to_vec();
            let mut run: Vec<(usize, usize, usize)> = vec![(i, a, b0)];
            let mut b = b0;
            for (j, &(c0, d)) in spans.iter().enumerate().skip(i + 1) {
                let text = &clean[c0..d];
                if stop.search(text, 0).is_some() && write.match_at(text, 0).is_none() && value_store(text, &records)?.is_none() {
                    break;
                }
                let gap = slice(clean, b, c0);
                if gap.contains(&'{') || gap.contains(&'}') {
                    break;
                }
                run.push((j, c0, d));
                b = d;
            }
            for (idx, &(_j, c0, d)) in run.iter().enumerate().skip(1) {
                let Some((pointer_name, value)) = value_store(&clean[c0..d], &records)? else { continue };
                if pointer_name != x || heavy.search(&value, 0).is_none() {
                    continue;
                }
                let mut local = None;
                for k in 0..99 {
                    let n = if k == 0 { LOCAL.to_string() } else { format!("{LOCAL}_{}", k + 1) };
                    if re(&format!(r"\b{n}\b")).search(clean, 0).is_none() {
                        local = Some(n);
                        break;
                    }
                }
                let local = local.ok_or(())?;
                let value_start = find_text(clean, &value, c0).ok_or(())?;
                let value_src = slice(source, value_start, value_start + value.len()).to_vec();
                let end = run[idx].2;
                let mut head_t = cs(&format!("{{ u32 {local} = "));
                head_t.extend_from_slice(&value_src);
                head_t.extend(cs(";\n    "));
                let edits: Vec<Edit> = vec![(a, a, head_t), (value_start, value_start + value.len(), cs(&local)), (end, end, cs(" }"))];
                let staged = edit(source, &edits);
                result.push((FAMILY.to_string(), staged.clone()));
                for (family, text) in dcr::variants(&staged, name, header, 1, Some(&[x.clone()]))? {
                    if family == "display_cursor_record" {
                        result.push((FAMILY.to_string(), text));
                    }
                }
            }
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "display_value_stage.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
