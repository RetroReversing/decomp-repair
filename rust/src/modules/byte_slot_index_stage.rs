//! byte_slot_index_stage.py: stage a byte index used to address word slots in a byte array.
//!
//! `dispatch` returns `"ni"` when `source`, `name`, or `header` is not a valid wire string (e.g. `None` or
//! non-string), or when `flags` is non-string / a list containing non-string items before any forbidden prefix.
use super::csource::{blank, find_char, starts_at, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "byte_slot_index_stage";
const LIMIT: usize = 6;

fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.')
        .all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

fn has_bad_flags_wire(arg: Option<&str>) -> Option<bool> {
    let Some(raw) = arg else { return Some(false) };
    if raw == "none" {
        return Some(false);
    }
    if raw.starts_with('[') && raw.ends_with(']') {
        let prefixes = [
            cs("-D"),
            cs("-include"),
            cs("-imacros"),
            cs("-Wp,"),
            cs("-Xpreprocessor"),
            cs("@"),
        ];
        for item in super::fmt::items(raw) {
            if !is_valid_wire_str(item) {
                return None;
            }
            let f = super::fmt::text(item);
            if prefixes.iter().any(|p| f.starts_with(p)) {
                return Some(true);
            }
        }
        return Some(false);
    }
    if !is_valid_wire_str(raw) {
        return None;
    }
    Some(super::fmt::text(raw).contains(&'@'))
}

pub fn entry(clean: &[char], body_start: usize, start: usize) -> bool {
    let prefix = rstrip(slice(clean, body_start, start));
    if prefix.is_empty() || matches!(prefix.last(), Some(';' | '{' | '}')) {
        return true;
    }
    let Some(label) = re(&format!(r"\b{IDENT}\s*:(?!:)\s*$")).search(prefix, 0) else {
        return false;
    };
    let label_text = strip(slice(prefix, label[0].unwrap(), label[1].unwrap()));
    if starts_at(label_text, 0, "case ") || starts_at(label_text, 0, "default:") {
        return false;
    }
    let before = rstrip(&prefix[..label[0].unwrap()]);
    before.is_empty() || matches!(before.last(), Some(';' | '{' | '}'))
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let prefixes = [
        cs("-D"),
        cs("-include"),
        cs("-imacros"),
        cs("-Wp,"),
        cs("-Xpreprocessor"),
        cs("@"),
    ];
    if flags.iter().any(|f| prefixes.iter().any(|p| f.starts_with(p))) {
        return vec![];
    }
    variants_checked(source, name, header)
}

fn variants_checked(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);

    if re(r"\b(?:class|namespace|template|operator)\b|::").search(&context, 0).is_some() {
        return vec![];
    }
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic|__LINE__)\b")
        .search(&context, 0)
        .is_some()
    {
        return vec![];
    }

    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(body, 0).is_some()
    {
        return vec![];
    }

    let dir_re = re_m(r"^\s*#.*(?:\\\n.*)*");
    let mut directives = Text::new();
    for (idx, m) in dir_re.find_all(&context).iter().enumerate() {
        if idx > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
    }
    let def_re = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = def_re
        .find_all(&directives)
        .iter()
        .map(|m| directives[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();

    let local = cs("__repair_slot_index");
    if re(IDENT)
        .find_all(body)
        .iter()
        .any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()]))
        || macros.contains(&cs("__typeof__"))
        || macros.contains(name)
        || macros.contains(&local)
        || re(r"\b__repair_slot_index\b").search(clean, 0).is_some()
    {
        return vec![];
    }

    let sig_re = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\(")], 0);
    let signatures = sig_re.find_all(slice(clean, 0, part.opening));
    let Some(last_sig) = signatures.last() else {
        return vec![];
    };
    let signature = last_sig[0].unwrap();

    let pattern = re_m(&format!(
        concat!(
            r"^[ \t]*(?P<statement>(?P<dest>{IDENT})\s*=\s*\(\s*",
            r"(?P<read>\*\s*\(\s*(?P<table>{IDENT})\s*\+\s*\(\s*\(\s*",
            r"(?P<arg>{IDENT})\s*&\s*0[xX][fF]{{4}}\s*\)\s*\*\s*(?:0[xX]64|100)\s*\)\s*\))",
            r"\s*\*\s*4\s*\)\s*\+\s*(?P<slots>{IDENT})\s*;)"
        ),
        IDENT = IDENT
    ));
    let indent_re = re(r"[ \t]*");
    let fn_slice = slice(clean, signature, part.end);
    let context_blank = blank(&context);

    let mut sites: Vec<((Text, Text), Vec<Edit>)> = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let table = gn(clean, &hit, &pattern, "table");
        let slots = gn(clean, &hit, &pattern, "slots");
        let dest = gn(clean, &hit, &pattern, "dest");
        let (stmt_s, _) = gspan(&hit, &pattern, "statement").unwrap();
        let (read_s, read_e) = gspan(&hit, &pattern, "read").unwrap();
        if table == slots || !entry(clean, part.opening + 1, stmt_s) {
            continue;
        }
        let esc_table = escape(&table);
        let esc_slots = escape(&slots);
        if rx(&[&cs(r"\bextern\s+unsigned\s+char\s+"), &esc_table, &cs(r"\s*\[\s*\]\s*;")], 0)
            .search(&context_blank, 0)
            .is_none()
        {
            continue;
        }
        if rx(&[&cs(r"\bextern\s+char\s+"), &esc_slots, &cs(r"\s*\[\s*\]\s*;")], 0)
            .search(&context_blank, 0)
            .is_none()
        {
            continue;
        }
        let shadow = rx(
            &[
                &cs(r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*"),
                &cs(IDENT),
                &cs(r"\s*(?:\*\s*|\s+)(?:"),
                &esc_table,
                &cs("|"),
                &esc_slots,
                &cs(r")\s*(?:[;=,\[)]|$)"),
            ],
            0,
        );
        let multi = rx(
            &[
                &cs(r"\b"),
                &cs(IDENT),
                &cs(r"\s+[^;{}()]*,\s*\**\s*(?:"),
                &esc_table,
                &cs("|"),
                &esc_slots,
                &cs(r")\s*(?:[;=,\[])"),
            ],
            0,
        );
        if shadow.search(fn_slice, 0).is_some() || multi.search(fn_slice, 0).is_some() {
            continue;
        }
        let lead_slice = &source[hit[0].unwrap()..stmt_s];
        let indent = match indent_re.match_at(lead_slice, 0) {
            Some(m) => &lead_slice[m[0].unwrap()..m[1].unwrap()],
            None => &[],
        };
        let read = &source[read_s..read_e];
        let mut ins = local.clone();
        ins.extend_from_slice(&cs(" = "));
        ins.extend_from_slice(read);
        ins.extend_from_slice(&cs(";\n"));
        ins.extend_from_slice(indent);
        sites.push((
            (dest, table),
            vec![(stmt_s, stmt_s, ins), (read_s, read_e, local.clone())],
        ));
        if sites.len() >= LIMIT {
            break;
        }
    }

    let decl_at = (find_char(clean, '\n', part.opening) + 1) as usize;
    if sites.is_empty() || decl_at == 0 {
        return vec![];
    }
    let declaration = |table: &[char]| -> Edit {
        let mut text = cs("    __typeof__(*");
        text.extend_from_slice(table);
        text.extend_from_slice(&cs(" + 0) "));
        text.extend_from_slice(&local);
        text.extend_from_slice(&cs(";\n"));
        (decl_at, decl_at, text)
    };

    let mut result: Vec<(String, Text)> = Vec::new();
    for ((_, table), site) in &sites {
        let mut edits = vec![declaration(table)];
        edits.extend(site.iter().cloned());
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    let mut keys: Vec<(Text, Text)> = Vec::new();
    for (key, _) in &sites {
        if !keys.contains(key) {
            keys.push(key.clone());
        }
    }
    for key in &keys {
        let group: Vec<&Vec<Edit>> = sites
            .iter()
            .filter_map(|(target, site)| if target == key { Some(site) } else { None })
            .collect();
        if group.len() > 1 {
            let mut edits = vec![declaration(&key.1)];
            for site in group {
                edits.extend(site.iter().cloned());
            }
            result.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    let mut tables: Vec<Text> = Vec::new();
    for (key, _) in &sites {
        if !tables.contains(&key.1) {
            tables.push(key.1.clone());
        }
    }
    for table in &tables {
        let group: Vec<&Vec<Edit>> = sites
            .iter()
            .filter_map(|(key, site)| if &key.1 == table { Some(site) } else { None })
            .collect();
        if group.len() > 1 {
            let mut edits = vec![declaration(table)];
            for site in group {
                edits.extend(site.iter().cloned());
            }
            result.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }

    let mut deduped = Vec::with_capacity(result.len());
    for item in result {
        if !deduped.contains(&item) {
            deduped.push(item);
        }
    }
    deduped
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_slot_index_stage.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let Some(bad_flags) = has_bad_flags_wire(a.get(3).copied()) else {
                return Some("ni".to_string());
            };
            if bad_flags {
                return Some("[]".to_string());
            }
            if a.len() > 2 && !is_valid_wire_str(a[2]) {
                return Some("ni".to_string());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let res = variants_checked(&text(a[0]), &text(a[1]), &header);
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
