//! target_event_union_locals.py: rebuild a target-proved event with split word and byte payloads.
//! Returns `None` (`"ni"`) when:
//! - `header` is `None` (`"none"` on the wire), where Python raises `TypeError` on `source + '\n' + None`;
//! - `target_bases(asm)` returns `None` (leading-zero octal or > `i128` literal in `asm`).
use super::csource::sub;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, Edit};
use super::target_stack_event_record::target_bases;
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;
const FAMILY: &str = "target_event_union_locals";

fn esc(s: &str) -> String {
    escape(&cs(s)).into_iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let part = view(source, name);
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    let Some(part) = part else { return Some(vec![]) };
    if re(r"\b(?:__LINE__|__COUNTER__)\b").search(&context, 0).is_some()
        || re(r"\bvolatile\b").search(part.body(), 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s16|s32|u8)\s*;").search(&context, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+(?:s16|s32|u8|type|pad|ptr|data|value|bytes|chan)\b")
            .search(&context, 0)
            .is_some()
    {
        return Some(vec![]);
    }
    let aliases: [(&str, &str, &str); 12] = [
        ("sp20", "s32", "type"),
        ("sp24", r"void\s*\*", "ptr"),
        ("sp28", "s32", "data.value"),
        ("sp2C", "u8", "chan"),
        ("unksp29", "s32", "data.bytes[1]"),
        ("unksp2A", "s32", "data.bytes[2]"),
        ("sp24_a1", r"void\s*\*", "ptr"),
        ("sp24_a2", r"void\s*\*", "ptr"),
        ("sp28_a1", "s32", "data.value"),
        ("sp28_a2", "s32", "data.value"),
        ("sp28_a3", "s32", "data.bytes[0]"),
        ("sp2C_a1", "u8", "chan"),
    ];
    let mut result = Vec::new();
    for base in target_bases(asm)? {
        if base != 0x20 {
            continue;
        }
        if aliases
            .iter()
            .any(|(n, _, _)| re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{}\b", esc(n))).search(&context, 0).is_some())
        {
            continue;
        }
        let raw_slice = &source[part.opening..part.end];
        let mut declarations: Vec<(usize, usize)> = Vec::new();
        for (local, kind, _) in &aliases {
            let found = re_m(&format!(r"^[ \t]*{kind}\s*{}\s*;[^\n]*\n", esc(local))).find_all(raw_slice);
            if found.len() != 1 {
                break;
            }
            declarations.push((part.opening + found[0][0].unwrap(), part.opening + found[0][1].unwrap()));
        }
        if declarations.len() != aliases.len() {
            continue;
        }
        if re(r"\balEvtqPostEvent\s*\([^;{}]*&\s*sp20\b[^;{}]*\)").find_all(part.body()).len() != 4 {
            continue;
        }
        if re(r"(?&)\s*sp20\b").find_all(part.body()).len() != 4 {
            continue;
        }
        let (decl_start, decl_end) = declarations[0];
        let clean_slice = &part.clean[part.opening..part.end];
        let sp20_re = re(r"\bsp20\b");
        let addr_end_re = re(r"(?&)\s*$");
        let assign_lit_re = re(r"\s*=\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*;");
        let bad_sp20 = sp20_re.find_all(clean_slice).into_iter().any(|r| {
            let rs = part.opening + r[0].unwrap();
            let re_pos = part.opening + r[1].unwrap();
            !((decl_start <= rs && rs < decl_end)
                || addr_end_re.search(&part.clean[part.opening..rs], 0).is_some()
                || assign_lit_re.match_at(&part.clean[re_pos..part.end], 0).is_some())
        });
        if bad_sp20 {
            continue;
        }
        let bad_alias = aliases.iter().filter(|(n, _, _)| *n != "sp20").any(|(n, _, _)| {
            let en = esc(n);
            let stripped = sub(&re_m(&format!(r"^\s*[^\n;]*\b{en}\s*;[^\n]*$")), part.body(), &[]);
            re(&format!(r"\b{en}\b(?!\s*=)")).search(&stripped, 0).is_some()
        });
        if bad_alias {
            continue;
        }
        let sb_ok = [base + 8, base + 9, base + 10].iter().all(|off| {
            rx(
                &[&cs(&format!(r"\bsb\s+\$\w+\s*,\s*(?:0x{:X}|{})\(\$sp\)", off, off))],
                IGNORECASE,
            )
            .search(asm, 0)
            .is_some()
        });
        if !sb_ok {
            continue;
        }
        let fresh = "__repair_event";
        if re(&format!(r"\b{fresh}\b")).search(&context, 0).is_some() {
            continue;
        }
        let mut changes: Vec<Edit> = declarations.iter().map(|&(a, b)| (a, b, vec![])).collect();
        changes.push((
            part.opening + 1,
            part.opening + 1,
            cs(&format!(
                "\n    struct {{ s16 type; s16 pad; void *ptr; union {{ s32 value; u8 bytes[4]; }} data; u8 chan; }} {fresh};"
            )),
        ));
        for (local, _, field) in &aliases {
            for r in re(&format!(r"\b{}\b", esc(local))).find_all(clean_slice) {
                let start = part.opening + r[0].unwrap();
                if declarations.iter().any(|&(a, b)| a <= start && start < b) {
                    continue;
                }
                changes.push((start, start + local.len(), cs(&format!("{fresh}.{field}"))));
            }
        }
        result.push((FAMILY.to_string(), edit(source, &changes)));
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_event_union_locals.variants" => {
            if a.len() > 3 && a[3] == "none" {
                return Some("ni".to_string());
            }
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &asm, &header) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
