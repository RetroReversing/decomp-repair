//! goto_increment_pointer.py: stage one increment pointer before a shared goto store (`variants`).
//! `dispatch` answers `ni` where the Python raises (a `None` header, a non-string flag, `brace_pairs` past the text) or a flow
//! nested beyond `local_flow::MAX_DEPTH`; otherwise complete.
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::goto_increment_store_inline::{has_bad_flags_wire, is_valid_wire_str};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{re, re_m, rstrip, Edit};
use super::wave10_p_util::{gn, gspan};
use super::wave21a_util::*;
use super::wave3_m_util::{finditer, find_ch, rfind_ch};
use super::cs;
use std::collections::BTreeSet;

const FAMILY: &str = "goto_increment_pointer";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn boundary_ok(t: &[char]) -> bool {
    matches!(rstrip(t).last(), None | Some(';' | '{' | '}'))
}

fn lead_blank(t: &[char]) -> Text {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn fs(parts: &[&str]) -> Text {
    parts.iter().flat_map(|p| p.chars()).collect()
}

/// `variants(source, name, header, flags)` with `flags` already screened by the caller (`flags_bad`: the forbidden-prefix test).
pub fn variants_checked(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic|__LINE__|class|namespace|template|operator)\b|::")
        .search(&context, 0)
        .is_some()
    {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body = &clean[part.opening + 1..part.end];
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|setjmp|longjmp|__builtin_\w*)\b").search(body, 0).is_some()
    {
        return Ok(vec![]);
    }
    let directives: Text = {
        let mut out: Text = vec![];
        for (k, m) in re_m(r"^\s*#.*(?:\\\n.*)*").find_all(&context).iter().enumerate() {
            if k > 0 {
                out.push('\n');
            }
            out.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
        }
        out
    };
    let mut macros: BTreeSet<Text> = BTreeSet::new();
    for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&directives) {
        macros.insert(directives[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    let local = cs("__repair_increment_ptr");
    let value_local = cs("__repair_increment_value");
    let ident_all = re(IDENT).find_all(body);
    if ident_all.iter().any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()]))
        || [cs("s32"), name.to_vec(), local.clone(), value_local.clone()].iter().any(|n| macros.contains(n))
        || re(&format!(r"\b(?:{}|{})\b", st(&local), st(&value_local))).search(clean, 0).is_some()
    {
        return Ok(vec![]);
    }
    if re(&format!(
        r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{"
    ))
    .search(body, 0)
    .is_some()
    {
        return Ok(vec![]);
    }
    let blank_context = blank(&context);
    if scalar(&cs("s32"), &blank_context, Some(&cs("mips")), &[]) != Some((32, true)) {
        return Ok(vec![]);
    }
    let Some(pairs) = brace_pairs(clean, part.opening as isize, part.end as isize).ok_or(Bail)? else { return Ok(vec![]) };
    let signatures = re(&format!(r"\b{}\s*\(", esc(name))).find_all(&clean[..part.opening]);
    let Some(last_sig) = signatures.last() else { return Ok(vec![]) };
    let signature = last_sig[0].unwrap();
    let pattern = re_m(&format!(
        r"^[ \t]*(?P<stmt>(?P<ptr>{IDENT})\s*=\s*\(\s*(?P<index>{IDENT})\s*\*\s*4\s*\)\s*\+\s*(?P<table>{IDENT})\s*;\s*\n[ \t]*\*\s*(?P=ptr)\s*=\s*\*\s*(?P=ptr)\s*\+\s*1\s*;\s*\n[ \t]*goto\s+(?P<next>{IDENT})\s*;)"
    ));
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let mut result: Vec<(&'static str, Text)> = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let ptr = gn(clean, &hit, &pattern, "ptr");
        let table = gn(clean, &hit, &pattern, "table");
        let next_label = gn(clean, &hit, &pattern, "next");
        let index = gn(clean, &hit, &pattern, "index");
        let (stmt_s, stmt_e) = gspan(&hit, &pattern, "stmt").unwrap();
        if !boundary_ok(&clean[part.opening + 1..stmt_s]) {
            continue;
        }
        let (ptr_e, table_e) = (esc(&ptr), esc(&table));
        if re(&format!(r"\bextern\s+char\s+{table_e}\s*\[\s*\]\s*;")).search(&blank_context, 0).is_none() {
            continue;
        }
        let pointer = finditer(&re_m(&format!(r"^[ \t]*s32\s*\*\s*({ptr_e})\s*;")), body, 0, body.len());
        if pointer.len() != 1 || re(&format!(r"(?<!&)\&(?!&)\s*\(*\s*{ptr_e}\b")).search(body, 0).is_some() {
            continue;
        }
        let ptr_decl = part.opening + 1 + pointer[0][2].unwrap();
        if pairs.iter().any(|&(a, b)| part.opening < a && a < ptr_decl && ptr_decl < b) {
            continue;
        }
        let destination = re(&format!(
            r"(?P<label>{IDENT})\s*:(?!:)\s*\*\s*{ptr_e}\s*=\s*(?P<temp>{IDENT})\s*;\s*{}\s*:(?!:)",
            esc(&next_label)
        ));
        for dest in destination.find_all(body) {
            let label = gn(body, &dest, &destination, "label");
            let temp = gn(body, &dest, &destination, "temp");
            let uniq: BTreeSet<&Text> = [&ptr, &table, &label, &temp, &next_label].into_iter().collect();
            if uniq.len() != 5 {
                continue;
            }
            let (label_e, temp_e, next_e) = (esc(&label), esc(&temp), esc(&next_label));
            let decls = finditer(&re_m(&format!(r"^[ \t]*s32\s+({temp_e})\s*;")), body, 0, body.len());
            if decls.len() != 1 || re(&format!(r"(?<!&)\&(?!&)\s*\(*\s*{temp_e}\b")).search(body, 0).is_some() {
                continue;
            }
            let temp_decl = part.opening + 1 + decls[0][2].unwrap();
            if pairs.iter().any(|&(a, b)| part.opening < a && a < temp_decl && temp_decl < b) {
                continue;
            }
            let shadow = re(&format!(
                r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)({ptr_e}|{temp_e}|{table_e})\s*(?:[;=,\[)]|$)"
            ));
            let region = &clean[signature..part.end];
            let bad_shadow = shadow.find_all(region).iter().any(|m| {
                let nm = &region[m[2].unwrap()..m[3].unwrap()];
                let expected = if nm == ptr.as_slice() {
                    Some(ptr_decl)
                } else if nm == temp.as_slice() {
                    Some(temp_decl)
                } else {
                    None
                };
                Some(signature + m[2].unwrap()) != expected
            });
            if bad_shadow {
                continue;
            }
            let multi = re(&format!(r"\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*(?:{ptr_e}|{temp_e}|{table_e})\s*(?:[;=,\[])"));
            if multi.search(region, 0).is_some() {
                continue;
            }
            if re(&format!(r"\b{label_e}\s*:(?!:)")).find_all(body).len() != 1
                || re(&format!(r"\b{next_e}\s*:(?!:)")).find_all(body).len() != 1
                || re(&format!(r"&&\s*(?:{label_e}|{next_e})\b")).search(body, 0).is_some()
            {
                continue;
            }
            let next_node = flow.labels.iter().rev().find(|(l, _)| *l == next_label).map(|(_, n)| *n);
            let Some(next_node) = next_node else { continue };
            if !flow.names.contains(&temp) || flow.nodes[next_node].live.contains(&temp) {
                continue;
            }
            let store_read = gspan(&dest, &destination, "temp").unwrap().0;
            let mut broke = false;
            for occ in re(&format!(r"(?<![\w.>]){temp_e}\b")).find_all(body) {
                let (os, oe) = (occ[0].unwrap(), occ[1].unwrap());
                if os == temp_decl - part.opening - 1 || os == store_read {
                    continue;
                }
                if re(r"\s*=(?!=)").match_at(&body[oe..], 0).is_none() {
                    broke = true;
                    break;
                }
            }
            if broke {
                continue;
            }
            let at = find_ch(clean, '\n', part.opening, clean.len()).map_or(0, |p| p + 1);
            if at == 0 {
                continue;
            }
            let indent = lead_blank(&source[hit[0].unwrap()..stmt_s]);
            let ind = st(&indent);
            let (local_s, value_s, ptr_s, temp_s, table_s, label_s) = (st(&local), st(&value_local), st(&ptr), st(&temp), st(&table), st(&label));
            let index_s = st(&index);
            let replacement = fs(&[
                &format!("{local_s} = ({index_s} * 4) + {table_s};\n{ind}"),
                &format!("{temp_s} = *{local_s} + 1;\n{ind}{ptr_s} = {local_s};\n{ind}goto {label_s};"),
            ]);
            result.push((FAMILY, edit(source, &[(at, at, cs(&format!("    s32 *{local_s};\n"))), (stmt_s, stmt_e, replacement)])));
            let staged = cs(&format!(
                "{local_s} = ({index_s} * 4) + {table_s};\n{ind}{value_s} = *{local_s} + 1;\n{ind}{ptr_s} = {local_s};\n{ind}{temp_s} = {value_s};\n{ind}goto {label_s};"
            ));
            // `decls[0].end()` is the end of the whole match (group 0)
            let decl_end0 = part.opening + 1 + decls[0][1].unwrap();
            result.push((
                FAMILY,
                edit(
                    source,
                    &[
                        (at, at, cs(&format!("    s32 *{local_s};\n"))),
                        (decl_end0, decl_end0, cs(&format!("\n    s32 {value_s};"))),
                        (stmt_s, stmt_e, staged),
                    ],
                ),
            ));
            let base_local = "__repair_increment_base";
            let second_ptr = "__repair_second_ptr";
            let second_value = "__repair_second_value";
            let second = re(&format!(
                r"\{{\s*__typeof__\(\s*(?P<table>{IDENT})\s*\+\s*0\s*\)\s+(?P<base>{IDENT})\s*;\s*(?P=base)\s*=\s*(?P=table)\s*;\s*{ptr_e}\s*=\s*(?P=base)\s*\+\s*\(\s*(?P<index>{IDENT})\s*\*\s*4\s*\)\s*;\s*\}}\s*{temp_e}\s*=\s*\*\s*{ptr_e}\s*\+\s*1\s*;\s*goto\s+{label_e}\s*;"
            ));
            let matches = finditer(&second, clean, part.opening + 1, part.end);
            if matches.len() == 1 {
                let m = &matches[0];
                let (m_start, m_end) = (m[0].unwrap(), m[1].unwrap());
                let o_table = gn(clean, m, &second, "table");
                let o_base = gn(clean, m, &second, "base");
                let o_index = gn(clean, m, &second, "index");
                let uniq: BTreeSet<&Text> = [&o_table, &o_base, &o_index, &ptr, &temp].into_iter().collect();
                let names = [base_local, second_ptr, second_value];
                if boundary_ok(&clean[part.opening + 1..m_start])
                    && uniq.len() == 5
                    && !names.iter().any(|n| word_re(&cs(n)).search(clean, 0).is_some() || macros.contains(&cs(n)))
                    && re(&format!(r"\bextern\s+char\s+{}\s*\[\s*\]\s*;", esc(&o_table))).search(&blank_context, 0).is_some()
                {
                    let line = rfind_ch(source, '\n', 0, m_start).map_or(0, |p| p + 1);
                    let second_indent = st(&lead_blank(&source[line..m_start]));
                    let (ot, ob, oi) = (st(&o_table), st(&o_base), st(&o_index));
                    let combined_first = cs(&format!(
                        "{base_local} = {table_s};\n{ind}{local_s} = ({index_s} * 4) + {base_local};\n{ind}{ptr_s} = {local_s};\n{ind}{value_s} = *{ptr_s} + 1;\n{ind}{temp_s} = {value_s};\n{ind}goto {label_s};"
                    ));
                    let combined_other = cs(&format!(
                        "{{ __typeof__({ot} + 0) {ob}; {ob} = {ot}; {second_ptr} = {ob} + ({oi} * 4); }}\n{second_indent}{second_value} = *{second_ptr} + 1;\n{second_indent}{ptr_s} = {second_ptr};\n{second_indent}{temp_s} = {second_value};\n{second_indent}goto {label_s};"
                    ));
                    let declarations = cs(&format!("    s32 *{local_s};\n    char *{base_local};\n    s32 *{second_ptr};\n"));
                    let values = cs(&format!("\n    s32 {value_s};\n    s32 {second_value};"));
                    let edits: Vec<Edit> = vec![
                        (at, at, declarations),
                        (decl_end0, decl_end0, values),
                        (stmt_s, stmt_e, combined_first),
                        (m_start, m_end, combined_other),
                    ];
                    result.push((FAMILY, edit(source, &edits)));
                }
            }
            if result.len() >= LIMIT {
                return Ok(result);
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_increment_pointer.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let Some(bad_flags) = has_bad_flags_wire(a.get(3).copied()) else { return Some("ni".to_string()) };
            if bad_flags {
                return Some("[]".to_string());
            }
            if a.len() > 2 && !is_valid_wire_str(a[2]) {
                return Some("ni".to_string());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants_checked(&text(a[0]), &text(a[1]), &header) {
                Err(_) => "ni".to_string(),
                Ok(v) => encode(&v),
            })
        }
        _ => Some("ni".to_string()),
    }
}
