//! skipped_register_parameter.py: a skipped leading/middle `argN` parameter put back and passed to the first argument-less
//! callee. Complete; `None` ("keep the Python") only where the Python raises (an `asm` with no instruction at all).
use super::argument_passthrough_to_callees::{incoming_sites, prototyped};
use super::cs;
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, group, py_int, re, slice, Edit};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "skipped_register_parameter";
const IDENT: &str = r"[A-Za-z_]\w*";
const KEYWORDS: [&str; 7] = ["if", "while", "for", "switch", "return", "sizeof", "do"];

struct Signature {
    start: usize,
    end: usize,
    pieces: Vec<Text>,
    indices: Vec<i128>,
}

/// `' '.join(piece.split())`.
fn squeeze(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}

fn signature(source: &[char], clean: &[char], opening: usize, name: &[char]) -> Option<Signature> {
    let head = &clean[..opening];
    let esc: String = super::escape(name).iter().collect();
    let found = re(&format!(r"\b{esc}\s*\(")).find_all(head).into_iter().last()?;
    let fend = found[1].unwrap();
    let end = head.iter().rposition(|&c| c == ')')?;
    if end < fend {
        return None;
    }
    let param = re(r"\s*(?:(?:const|volatile|struct|union|unsigned|signed)\s+)*[A-Za-z_]\w*[\s*]+arg(\d{1,2})\s*");
    let floating = re(r"\b(?:float|double|f32|f64)\b");
    let (mut pieces, mut indices) = (vec![], vec![]);
    for piece in slice(source, fend, end).split(|&c| c == ',') {
        let m = param.match_at(piece, 0).filter(|m| m[1] == Some(piece.len()))?;
        if !piece.contains(&'*') && floating.search(piece, 0).is_some() {
            return None;
        }
        pieces.push(squeeze(piece));
        indices.push(py_int(group(piece, &m, 1), 10)?);
    }
    if !indices.windows(2).all(|w| w[0] < w[1]) {
        return None;
    }
    Some(Signature { start: fend, end, pieces, indices })
}

/// `variants(source, name, header='', asm=None, arch=None)`; `Err` where the Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: Option<&[char]>, arch: Option<&[char]>) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if let Some(a) = arch {
        if a != &cs("mips")[..] {
            return Ok(vec![]);
        }
    }
    let Some(sig) = signature(source, &part.clean, part.opening, name) else { return Ok(vec![]) };
    let last = *sig.indices.last().unwrap();
    let missing: Vec<i128> = (0..last.min(4)).filter(|i| !sig.indices.contains(i)).collect();
    if missing.is_empty() || missing.iter().any(|i| re(&format!(r"\barg{i}\b")).search(&part.clean, 0).is_some()) {
        return Ok(vec![]);
    }
    let mut declared: std::collections::BTreeMap<i128, Text> = sig.indices.iter().copied().zip(sig.pieces.iter().cloned()).collect();
    for &i in &missing {
        declared.insert(i, cs(&format!("s32 arg{i}")));
    }
    let joined: Text = declared.values().cloned().collect::<Vec<_>>().join(&cs(", ")[..]);
    let parameters: Edit = (sig.start, sig.end, joined);
    let mut out = vec![edit(source, &[parameters.clone()])];
    if let Some(asm) = asm.filter(|a| !a.is_empty()) {
        let mut outside = blank(header);
        outside.push('\n');
        outside.extend_from_slice(&part.clean[..part.opening]);
        outside.extend_from_slice(&part.clean[part.end.min(part.clean.len())..]);
        let sites = incoming_sites(asm)?;
        let upto = &part.clean[..part.end.min(part.clean.len())];
        for hit in re(&format!(r"(?<![\w.>])({IDENT})\s*\(")).find_all(upto) {
            let callee = group(upto, &hit, 1);
            let opening = hit[1].unwrap() - 1;
            let cname: String = callee.iter().collect();
            if opening < part.opening || KEYWORDS.contains(&cname.as_str()) {
                continue;
            }
            let Some(closing) = close(&part.clean, opening, '(', ')').filter(|&e| e != 0) else { continue };
            let Some(found) = sites.iter().find(|(c, _)| *c == cname) else { continue };
            if !strip(slice(&part.clean, opening + 1, closing - 1)).is_empty() || prototyped(callee, &outside) {
                continue;
            }
            for count in 1..=4usize {
                if !declared.contains_key(&(count as i128 - 1)) || !found.1.iter().all(|m| m & (1 << (count - 1)) != 0) {
                    break;
                }
                let names: Vec<String> = (0..count).map(|i| format!("arg{i}")).collect();
                out.push(edit(source, &[parameters.clone(), (opening + 1, closing - 1, cs(&names.join(", ")))]));
            }
            break;
        }
    }
    Ok(out.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "skipped_register_parameter.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let asm = if a.len() > 3 && a[3] != "none" { Some(text(a[3])) } else { None };
            let arch = if a.len() > 4 && a[4] != "none" { Some(text(a[4])) } else { None };
            let r = variants(&text(a[0]), &text(a[1]), &header, asm.as_deref(), arch.as_deref()).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
