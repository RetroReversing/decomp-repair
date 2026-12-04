//! frame_write_alias_split.py: a frame slot written as a plain scalar beside the pointer accesses next to it written as
//! record members. `None` (`ni`): where Python raises or reads in its own way (a decimal offset with leading zeros, a
//! number beyond 128 bits, a frame struct whose sizes `_members` cannot lay out as plain integers).
use super::frame_slot_alias_split::{join_ws, members, size_of};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::run_weight_scope::{block_statements, inner};
use super::wave3_m_util::int0;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "frame_write_alias_split";

/// (start, end, replacement, record, typedef)
type Access = (usize, usize, Text, Text, Text);

fn offset_of(t: &[char]) -> Option<i128> {
    i128::try_from(int0(t).ok()??).ok()
}

fn typed(text_start: usize, text: &[char], frame_var: &[char]) -> Option<Vec<Access>> {
    let access = re(&format!(
        r"\*\(\(((?:unsigned\s+)?{IDENT}(?:\s*\*)*)\s*\*\)\s*\(\(\(char\s*\*\)\s*({IDENT}|\(\*{IDENT}\))\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\)\)"
    ));
    let mut found = vec![];
    for hit in finditer(&access, text, 0, text.len()) {
        let kind = join_ws(group(text, &hit, 1));
        let pointer = group(text, &hit, 2);
        let offset = offset_of(group(text, &hit, 3))?;
        let size = if kind.last() == Some(&'*') { Some(4) } else { size_of(&kind) };
        let Some(size) = size else { continue };
        if size == 1 || offset % size != 0 || pointer == frame_var {
            continue;
        }
        let k: String = kind.iter().collect();
        let record = format!("__repair_rec_{offset}_{}", k.replace(' ', "_").replace('*', "p"));
        let typedef = format!("typedef struct {{ char pad[{offset}]; {k} f; }} {record};\n");
        let p: String = pointer.iter().collect();
        let (s0, e0) = span(&hit, 0);
        found.push((text_start + s0, text_start + e0, cs(&format!("(({record} *) {p})->f")), cs(&record), cs(&typedef)));
    }
    Some(found)
}

fn find_start(part: &View, name: &[char]) -> Option<usize> {
    let head = &part.source[..part.opening];
    let at = (0..head.len()).rev().find(|&i| head[i..].starts_with(name))?;
    Some(head[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let frame_re = re(&format!(r"struct\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;"));
    let Some(frame) = frame_re.search(&clean[..part.end.min(clean.len())], part.opening) else { return Some(vec![]) };
    let fe = frame[1].unwrap();
    let var = group(clean, &frame, 2).to_vec();
    let mem = match members(group(clean, &frame, 1))? {
        Some(m) if !m.is_empty() => m,
        _ => return Some(vec![]),
    };
    let var_s: String = var.iter().collect();
    let esc: String = escape(&var).iter().collect();
    let write = re(&format!(r"(?<![&\w.>])({esc})\.({IDENT})(\s*(?:[-+|&^]|<<|>>)?=(?!=))"));
    let mut result = vec![];
    let mut seen: BTreeSet<(usize, Vec<(usize, usize)>)> = BTreeSet::new();
    for (start, end) in inner(clean, fe, part.end - 1) {
        let listed = block_statements(clean, start, end);
        for (index, &(a, b, compound)) in listed.iter().enumerate() {
            let seg = slice(clean, a, b);
            let lead_len = seg.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(seg.len());
            let stripped = &seg[lead_len..];
            let Some(hit) = write.match_at(stripped, 0) else { continue };
            if compound {
                continue;
            }
            let member = group(stripped, &hit, 2);
            let Some(entry) = mem.iter().find(|e| e.0 == member) else { continue };
            let (kind, offset) = &entry.1;
            if size_of(kind) == Some(1) {
                continue;
            }
            let lead = a + lead_len;
            let k: String = kind.iter().collect();
            let op: String = group(stripped, &hit, 3).iter().collect();
            let plain: (usize, usize, Text) = (lead, lead + hit[1].unwrap(), cs(&format!("(*({k} *)((char *)&{var_s} + {offset})){op}")));
            let mut options: Vec<Vec<Access>> = vec![];
            for neighbour in [index as isize - 1, index as isize + 1] {
                if neighbour >= 0 && (neighbour as usize) < listed.len() && !listed[neighbour as usize].2 {
                    let (c, d, _) = listed[neighbour as usize];
                    options.push(typed(c, slice(clean, c, d), &var)?);
                }
            }
            options.retain(|o| !o.is_empty());
            let mut choices: Vec<Vec<&Vec<Access>>> = options.iter().map(|o| vec![o]).collect();
            if options.len() == 2 {
                choices.push(options.iter().collect());
            }
            for choice in choices {
                let accesses: Vec<&Access> = choice.iter().flat_map(|g| g.iter()).collect();
                let mut spans: Vec<(usize, usize)> = accesses.iter().map(|x| (x.0, x.1)).collect();
                spans.sort();
                if !seen.insert((lead, spans)) {
                    continue;
                }
                let mut typedefs: Vec<(Text, Text)> = vec![];
                for x in &accesses {
                    let mut needle = cs("} ");
                    needle.extend_from_slice(&x.3);
                    needle.push(';');
                    if source.windows(needle.len()).any(|w| w == &needle[..]) {
                        continue;
                    }
                    if let Some(e) = typedefs.iter_mut().find(|e| e.0 == x.3) { e.1 = x.4.clone(); } else { typedefs.push((x.3.clone(), x.4.clone())); }
                }
                let typedefs: Text = typedefs.into_iter().flat_map(|e| e.1).collect();
                let mut edits = vec![plain.clone()];
                edits.extend(accesses.iter().map(|x| (x.0, x.1, x.2.clone())));
                let at = find_start(&part, name)?;
                edits.push((at, at, typedefs));
                result.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_write_alias_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
