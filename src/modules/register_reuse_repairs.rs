//! register_reuse_repairs.py: small def/use hypotheses for register-only near misses (constant and copy reuse, a
//! final in-place shift). Uses `loop_liveness::final_reuse`.
use super::csource::unbraced_body;
use super::integer_repair_support::{edit, refs, view, Decl, IDENT, INTEGER, NUMBER};
use super::loop_liveness;
use super::pattern_repairs::{finditer, re, rstrip, slice, slice_from};
use super::{cs, escape};

const LIMIT: usize = 16;
type Text = Vec<char>;

fn t(x: &[char]) -> String {
    x.iter().collect()
}

struct Local {
    decl: Decl,
    type_: Text,
    name: Text,
    value: Option<Text>,
}

/// `_same_path(gap)`.
fn same_path(gap: &[char]) -> bool {
    if re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)")).search(gap, 0).is_some() {
        return false;
    }
    let mut depth = 0i64;
    for &c in gap {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    true
}

struct Out {
    source: Text,
    result: Vec<(Text, Text)>,
}

impl Out {
    fn add(&mut self, family: &str, edits: &[(usize, usize, Text)]) {
        let candidate = edit(&self.source, edits);
        let family = cs(family);
        if candidate != self.source && !self.result.iter().any(|(f, c)| *f == family && *c == candidate) && self.result.len() < LIMIT {
            self.result.push((family, candidate));
        }
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(r"\b(?:volatile|asm|__asm__)\b").search(clean, 0).is_some() {
        return vec![];
    }
    let decl_rx = re(&format!(r"\b(?P<type>{INTEGER})\s+(?P<name>{IDENT})\s*(?:=\s*(?P<value>{NUMBER}))?\s*;"));
    let (gt, gn, gv) = (decl_rx.names["type"], decl_rx.names["name"], decl_rx.names["value"]);
    let mut locals: Vec<Local> = vec![];
    for m in finditer(&decl_rx, clean, part.opening + 1, part.end) {
        let start = m[0].unwrap();
        let prefix = rstrip(slice(clean, part.opening + 1, start));
        if let Some(&last) = prefix.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let name_t = clean[m[2 * gn].unwrap()..m[2 * gn + 1].unwrap()].to_vec();
        let v = t(&name_t);
        let shadows = re(&format!(r"\b(?:{INTEGER}|void|float|double)\s*\**\s*{v}\s*(?=[;=,\[])")).find_all(part.body()).len();
        if shadows != 1 || re(&format!(r"(?&)\s*(?:\(\s*)*{v}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let decl = Decl { start, end: m[1].unwrap(), type_span: (m[2 * gt].unwrap(), m[2 * gt + 1].unwrap()), name_span: (m[2 * gn].unwrap(), m[2 * gn + 1].unwrap()) };
        let value = match (m[2 * gv], m[2 * gv + 1]) {
            (Some(a), Some(b)) => Some(clean[a..b].to_vec()),
            _ => None,
        };
        locals.push(Local { type_: clean[decl.type_span.0..decl.type_span.1].to_vec(), name: name_t, value, decl });
    }
    let mut out = Out { source: source.to_vec(), result: vec![] };
    let write_after = re(r"\s*(?:=(?!=)|[-+*/%&|^]?=|\+\+|--)");
    let write_after2 = re(r"\s*(?:[+\-*/%&|^]?=|\+\+|--)");
    let step_before = re(r"(?:\+\+|--)\s*$");
    for local in &locals {
        let hits = refs(&part, &local.decl);
        if hits.is_empty() {
            continue;
        }
        let variable = t(&local.name);
        let writes: Vec<&(usize, usize)> = hits
            .iter()
            .filter(|h| write_after.match_at(slice_from(clean, h.1), 0).is_some() || step_before.search(slice(clean, 0, h.0), 0).is_some())
            .collect();
        if local.value.is_none() {
            let stop = writes.first().map_or(part.end, |h| h.0);
            let early: Vec<&(usize, usize)> = hits.iter().filter(|h| h.0 < stop).collect();
            for constant in &locals {
                if early.is_empty() || constant.value.is_none() || constant.type_ != local.type_ || constant.decl.end > early[0].0 {
                    continue;
                }
                let last_end = early[early.len() - 1].1;
                if refs(&part, &constant.decl)
                    .iter()
                    .filter(|h| constant.decl.end < h.0 && h.0 < last_end)
                    .any(|h| write_after2.match_at(slice_from(clean, h.1), 0).is_some())
                {
                    continue;
                }
                let edits: Vec<_> = early.iter().map(|h| (h.0, h.1, constant.name.clone())).collect();
                out.add("constant_register_reuse", &edits);
            }
        }
        let assign_rx = re(&format!(r"\b{variable}\s*=\s*({IDENT})\s*;"));
        for assignment in assign_rx.find_all(part.body()) {
            let end = part.opening + 1 + assignment[1].unwrap();
            // `if (c) a = b;`: past the statement the two are equal only when the test held
            if unbraced_body(clean, part.opening + 1 + assignment[0].unwrap()) {
                continue;
            }
            let source_name = part.body()[assignment[2].unwrap()..assignment[3].unwrap()].to_vec();
            let Some(origin) = locals.iter().find(|d| d.name == source_name && d.type_ == local.type_) else { continue };
            if origin.name == local.name {
                continue;
            }
            let origin_name = t(&origin.name);
            let blockers = re(&format!(
                r"\b(?:{variable}|{origin_name})\s*(?:[+\-*/%&|^]?=|\+\+|--)|(?:\+\+|--)\s*(?:{variable}|{origin_name})\b|\b(?:goto|for|while|do|case|default)\b"
            ));
            let mut selected: Vec<(usize, usize, Text)> = vec![];
            for h in &hits {
                if h.0 < end {
                    continue;
                }
                let gap = slice(clean, end, h.0);
                if blockers.search(gap, 0).is_some() || !same_path(gap) || write_after2.match_at(slice_from(clean, h.1), 0).is_some() {
                    break;
                }
                selected.push((h.0, h.1, origin.name.clone()));
                out.add("copy_register_reuse", &[(h.0, h.1, origin.name.clone())]);
            }
            if selected.len() > 1 {
                out.add("copy_register_reuse", &selected);
            }
            let assignment_start = part.opening + 1 + assignment[0].unwrap();
            let prefix = rstrip(slice(clean, part.opening + 1, assignment_start));
            if !selected.is_empty()
                && local.value.is_none()
                && prefix.last().map_or(false, |c| ";{}".contains(*c))
                && hits.iter().all(|h| h.0 == assignment_start || selected.iter().any(|s| s.0 == h.0))
            {
                let mut edits = selected.clone();
                edits.push((assignment_start, end, vec![]));
                edits.push((local.decl.start, local.decl.end, vec![]));
                out.add("copy_register_reuse", &edits);
            }
        }
        let (last_start, last_end) = hits[hits.len() - 1];
        let ty = t(&local.type_);
        if loop_liveness::final_reuse(&part, &local.decl, &local.name, local.value.is_some(), last_start)
            && ["s32", "u32", "int", "signed int", "unsigned int"].contains(&ty.as_str())
        {
            let shift_rx = re(r"\s*<<\s*([1-9]|[12][0-9]|3[01])\b");
            if let Some(shift) = shift_rx.match_at(slice_from(clean, last_end), 0) {
                let shift_end = shift[1].unwrap();
                if re(r"\s*[+*/%.\-]").match_at(slice_from(clean, last_end + shift_end), 0).is_none() {
                    let amount = t(slice(slice_from(clean, last_end), shift[2].unwrap(), shift[3].unwrap()));
                    out.add("last_shift_reuse", &[(last_start, last_end + shift_end, cs(&format!("({variable} <<= {amount})")))]);
                }
            }
            if let Some(scale) = re(r"\s*\*\s*(2|4|8|16)\b").match_at(slice_from(clean, last_end), 0) {
                let amount = t(slice(slice_from(clean, last_end), scale[2].unwrap(), scale[3].unwrap()));
                out.add("last_shift_reuse", &[(last_start, last_end + scale[1].unwrap(), cs(&format!("({variable} *= {amount})")))]);
            }
        }
    }
    let _ = escape;
    out.result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "register_reuse_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_made_only_under_an_unbraced_if_is_not_read_as_its_origin() {
        let reused = |head: &str| {
            let source = format!("void f(s32 c) {{\n    s32 a;\n    s32 b;\n    a = g();\n    b = g();\n    {head}a = b;\n    h(a);\n}}\n");
            variants(&cs(&source), &cs("f")).iter().any(|(_, t)| t.iter().collect::<String>().contains("h(b);"))
        };
        assert!(reused(""));
        for head in ["if (c) ", "if (c)\n        ", "if (c) g(); else ", "while (g()) "] {
            assert!(!reused(head), "{head}");
        }
    }
}
