//! global_array_repairs.py: global tables and scalars as the source declared them (`variants(source, name)`). Complete.
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::local_inline_repairs;
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, span, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;

type Fam = (&'static str, Text);
const D: &str = r"(D_[0-9A-Fa-f]{6,8})";

fn lit(t: &str) -> Text {
    cs(t)
}

fn scalars_of(t: &[char]) -> &'static [&'static str] {
    match st(t).as_str() {
        "M2C_UNK" => &["u32", "s32", "f32"],
        "s32" => &["u32", "s8", "u8", "s16", "u16", "f32"],
        "u32" => &["s32", "u8", "s8", "u16", "s16"],
        "s16" => &["u16", "s8", "u8"],
        "u16" => &["s16", "u8"],
        "s8" => &["u8"],
        "u8" => &["s8"],
        _ => &["u8"],
    }
}

fn table_index(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let mut result = vec![];
    let head = &clean[..sp.0];
    let func = &clean[sp.0..sp.1];
    for decl in finditer(&re_m(&format!(r"^[ \t]*extern\s+(?:M2C_UNK|s32|u32|f32)\s+{D}\s*;")), head, 0, head.len()) {
        let name = group(head, &decl, 1).to_vec();
        let mut uses: Vec<Edit> = vec![];
        let pat = re(&format!(r"\*\s*\(\s*&\s*{}\s*\+\s*(?=\()", esc(&name)));
        for u in finditer(&pat, func, 0, func.len()) {
            let start = sp.0 + u[0].unwrap();
            let index = sp.0 + u[1].unwrap();
            let paren = start + clean[start..].iter().position(|&c| c == '(').unwrap();
            let outer_end = close_paren(clean, paren);
            let index_end = close_paren(clean, index);
            let scaled = index_end.filter(|&e| e != 0).and_then(|e| fullmatch(&[&cs(r"\((.+?)\s*\*\s*4\s*\)")], DOTALL, &clean[index..e.max(index)]));
            let ok = match (&scaled, index_end, outer_end) {
                (Some(_), Some(ie), Some(oe)) => ie + 1 == oe && strip(&clean[ie..oe]) == [')'],
                _ => false,
            };
            if !ok {
                uses.clear();
                break;
            }
            let sc = scaled.unwrap();
            let len = group(&clean[index..index_end.unwrap()], &sc, 1).len();
            let mut r = name.clone();
            r.push('[');
            r.extend_from_slice(&source[index + 1..index + 1 + len]);
            r.push(']');
            uses.push((start, outer_end.unwrap(), r));
        }
        let count = finditer(&re(&format!(r"\b{}\b", esc(&name))), func, 0, func.len()).len();
        if !uses.is_empty() && count == uses.len() {
            for typ in ["f32", "s32", "u32"] {
                let mut e = uses.clone();
                e.push((decl[0].unwrap(), decl[1].unwrap(), cs(&format!("extern {typ} {}[];", st(&name)))));
                result.push(("global_table_index", edit(source, &e)));
            }
        }
    }
    result
}

fn byte_tables(source: &[char], clean: &[char]) -> Vec<Fam> {
    let mut result = vec![];
    let pat = re_m(&format!(r"^([ \t]*extern\s+)(char|s8|u8)(\s+D_[0-9A-Fa-f]{{6,8}}\s*\[\s*\]\s*;)"));
    for decl in finditer(&pat, clean, 0, clean.len()) {
        let t = st(group(clean, &decl, 2));
        let types: &[&str] = match t.as_str() {
            "char" => &["u8", "s8"],
            "s8" => &["u8"],
            _ => &["s8"],
        };
        let (a, b) = span(&decl, 2);
        for typ in types {
            result.push(("byte_table_signedness", edit(source, &[(a, b, cs(typ))])));
        }
    }
    result
}

fn address_tables(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let mut result = vec![];
    let head = &clean[..sp.0];
    let body = &clean[sp.0..sp.1];
    for decl in finditer(&re_m(&format!(r"^[ \t]*extern\s+(?:M2C_UNK|s32|u8|s8|char)\s+{D}\s*;")), head, 0, head.len()) {
        let name = group(head, &decl, 1).to_vec();
        let n = esc(&name);
        let hits = finditer(&re(&format!(r"(?<![\w&])&\s*{n}\b")), body, 0, body.len());
        if hits.is_empty() || hits.len() != finditer(&re(&format!(r"\b{n}\b")), body, 0, body.len()).len() {
            continue;
        }
        let uses: Vec<Edit> = hits.iter().map(|h| (sp.0 + h[0].unwrap(), sp.0 + h[1].unwrap(), name.clone())).collect();
        for typ in ["u8", "s8"] {
            let mut e = uses.clone();
            e.push((decl[0].unwrap(), decl[1].unwrap(), cs(&format!("extern {typ} {}[];", st(&name)))));
            result.push(("global_address_table", edit(source, &e)));
        }
    }
    result
}

fn scalar_types(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let head = &clean[..sp.0];
    let body = &clean[sp.0..sp.1];
    let pat = re_m(&format!(r"^[ \t]*extern\s+(M2C_UNK|s32|u32|s16|u16|s8|u8|char)\s+{D}\s*;"));
    let found: Vec<_> = finditer(&pat, head, 0, head.len())
        .into_iter()
        .filter(|d| re(&format!(r"\b{}\b", esc(group(head, d, 2)))).search(body, 0).is_some())
        .collect();
    let mut result = vec![];
    for d in &found {
        let (a, b) = span(d, 1);
        for typ in scalars_of(group(head, d, 1)) {
            result.push(("global_scalar_type", edit(source, &[(a, b, cs(typ))])));
        }
    }
    let mut declared: Vec<Text> = vec![];
    for d in &found {
        let t = group(head, d, 1).to_vec();
        if !declared.contains(&t) {
            declared.push(t);
        }
    }
    for t in declared {
        let grp: Vec<_> = found.iter().filter(|d| group(head, d, 1) == &t[..]).collect();
        if grp.len() > 1 {
            for typ in scalars_of(&t) {
                let e: Vec<Edit> = grp.iter().map(|d| { let (a, b) = span(d, 1); (a, b, cs(typ)) }).collect();
                result.push(("global_scalar_type", edit(source, &e)));
            }
        }
    }
    result
}

fn value_addresses(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let mut result = vec![];
    let head = &clean[..sp.0];
    let body = &clean[sp.0..sp.1];
    for decl in finditer(&re_m(&format!(r"^[ \t]*extern\s+(?:M2C_UNK|s32|u32)\s+{D}\s*;")), head, 0, head.len()) {
        let name = group(head, &decl, 1).to_vec();
        let hits = finditer(&re(&format!(r"(?<![=!<>+\-*/%&|^])=\s*({})\s*;", esc(&name))), body, 0, body.len());
        for hit in hits.iter().take(2) {
            let (a, b) = span(hit, 1);
            result.push(("global_value_address", edit(source, &[(sp.0 + a, sp.0 + b, cs(&format!("(s32)&{}", st(&name))))])));
        }
    }
    result
}

fn read_widths(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let head = &clean[..sp.0];
    let body = &clean[sp.0..sp.1];
    let mut per_table: Vec<Vec<usize>> = vec![];
    let before = re(r"[\w)\]]\s*$");
    for decl in finditer(&re_m(&format!(r"^[ \t]*extern\s+(?:volatile\s+)?(?:char|u8|s8)\s+{D}\s*\[\s*\]\s*;")), head, 0, head.len()) {
        let mut sites = vec![];
        let pat = re(&format!(r"\*\s*\(\s*{}\s*\+", esc(group(head, &decl, 1))));
        for hit in finditer(&pat, body, 0, body.len()) {
            let start = sp.0 + hit[0].unwrap();
            if before.search(&clean[..start], 0).is_none() {
                sites.push(start);
            }
        }
        if !sites.is_empty() {
            per_table.push(sites);
        }
    }
    let edits = |starts: &[usize], typ: &str| -> Vec<Edit> {
        starts.iter().map(|&a| (a, a + clean[a..].iter().position(|&c| c == '(').unwrap() + 1, cs(&format!("*({typ} *)(")))).collect()
    };
    let mut result = vec![];
    for typ in ["u16", "s16"] {
        if per_table.len() > 1 {
            let all: Vec<usize> = per_table.iter().flatten().copied().collect();
            result.push(("table_read_width", edit(source, &edits(&all, typ))));
        }
        for sites in &per_table {
            result.push(("table_read_width", edit(source, &edits(sites, typ))));
        }
    }
    for sites in &per_table {
        if sites.len() > 1 {
            for &site in sites {
                result.push(("table_read_width", edit(source, &edits(&[site], "u16"))));
            }
        }
    }
    result
}

fn first_element(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let head = &clean[..sp.0];
    let mut result = vec![];
    let pat = re_m(r"^[ \t]*extern\s+(?:s32|u32|s16|u16|s8|u8|f32)\s+([A-Za-z_]\w*)\s*;");
    let (opens, closes) = (re(r"(?:\(|,)\s*$"), re(r"\s*[,)]"));
    for decl in finditer(&pat, head, 0, head.len()) {
        let name = group(head, &decl, 1).to_vec();
        let uses = finditer(&re(&format!(r"\b{}\b", esc(&name))), clean, 0, clean.len());
        if uses.len() != 2 {
            continue;
        }
        let (us, ue) = span(&uses[1], 0);
        if !(sp.0 <= us && us < sp.1) {
            continue;
        }
        if opens.search(&clean[sp.0..us], 0).is_none() || closes.match_at(&clean[ue..sp.1], 0).is_none() {
            continue;
        }
        let at = decl[3].unwrap();
        let mut repl = name.clone();
        repl.extend(cs("[0]"));
        result.push(("global_first_element", edit(source, &[(at, at, cs("[]")), (us, ue, repl)])));
    }
    result
}

fn first_element_reads(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let head = &clean[..sp.0];
    let mut result = vec![];
    let pat = re_m(r"^[ \t]*extern\s+(?:s32|u32|s16|u16|s8|u8|f32|char)\s+([A-Za-z_]\w*)\s*;");
    let read_before = re(r"(?:[(,!]|&&|\|\||[=!<>]=|[<>?:+\-*/%|^]|\breturn|\bif)\s*$|[^&=+\-*/%|^<>!]=\s*$");
    let read_after = re(r"\s*(?:[,);?:]|&&|\|\||[=!<>]=|[<>|^&+\-*/%](?![=+\-])|$)");
    let volatile_read = re(r"\*\s*\(\s*volatile\s+(?:s8|u8|s16|u16|s32|u32|f32|char)\s*\*\s*\)\s*&\s*$");
    let step = re(r"(?:\+\+|--)\s*$");
    for decl in finditer(&pat, head, 0, head.len()) {
        let name = group(head, &decl, 1).to_vec();
        let all = finditer(&re(&format!(r"\b{}\b", esc(&name))), clean, 0, clean.len());
        let uses: Vec<_> = all.into_iter().skip(1).collect();
        if uses.is_empty() || uses.iter().any(|u| !(sp.0 <= u[0].unwrap() && u[0].unwrap() < sp.1)) {
            continue;
        }
        let at = decl[3].unwrap();
        let mut edits: Option<Vec<Edit>> = Some(vec![(at, at, cs("[]"))]);
        for u in &uses {
            let (mut start, end) = span(u, 0);
            let prefix = &clean[sp.0..start];
            if let Some(v) = volatile_read.search(prefix, 0) {
                start = sp.0 + v[0].unwrap();
            } else if read_before.search(prefix, 0).is_none() || step.search(prefix, 0).is_some() {
                edits = None;
                break;
            }
            if read_after.match_at(&clean[end..sp.1.max(end)], 0).is_none() {
                edits = None;
                break;
            }
            let mut repl = name.clone();
            repl.extend(cs("[0]"));
            edits.as_mut().unwrap().push((start, end, repl));
        }
        if let Some(e) = edits {
            result.push(("global_first_element", edit(source, &e)));
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut tables = address_tables(source, &clean, sp);
    let mut extra = vec![];
    for (_, table) in tables.iter().take(2) {
        for (_, text) in local_inline_repairs::variants(table, name, 4) {
            extra.push(("global_address_table", text));
        }
    }
    tables.extend(extra);
    let single = first_element(source, &clean, sp);
    let mut out = single.clone();
    for v in first_element_reads(source, &clean, sp) {
        if !single.contains(&v) {
            out.push(v);
        }
    }
    out.extend(table_index(source, &clean, sp));
    out.extend(read_widths(source, &clean, sp));
    out.extend(byte_tables(source, &clean));
    out.extend(tables);
    out.extend(value_addresses(source, &clean, sp));
    out.extend(scalar_types(source, &clean, sp));
    out.truncate(20);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    let _ = lit;
    match name {
        "global_array_repairs.variants" => Some(encode(&variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
