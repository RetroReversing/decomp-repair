//! callback_pointer_local.py: a callback stored into a record and called back through it, the call reading the field into
//! a function-pointer local. Complete; `variants` answers `ni` where Python raises (a huge offset, a refused statement
//! range, or a declaration edit that cannot be built).
use super::arm_block_support::statements;
use super::hand_found_support::{blocks, declare, fields, fresh, instructions, memory, simple, LOADS};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, group, re};
use super::wave3_m_util::{fullmatch, span, strip};
use super::cs;
use crate::pyre::DOTALL;

type Text = Vec<char>;

const FAMILY: &str = "callback_pointer_local";
const STORE_FAMILY: &str = "callback_pointer_store";
const LIMIT: usize = 4;
const MAX_STORES: usize = 3;
const WINDOW: usize = 4;

/// `evidence(asm)`: (offsets the target calls through, symbols whose address it builds with `lui %hi`); `Err` where Python raises.
pub fn evidence(asm: &[char]) -> Result<(Vec<i128>, Vec<Text>), ()> {
    let ops = instructions(asm);
    let (mut offsets, mut built): (Vec<i128>, Vec<Text>) = (vec![], vec![]);
    let high = re(&format!(r"%hi\(\s*({IDENT})"));
    for (index, (op, args)) in ops.iter().enumerate() {
        if op == &cs("lui") && args.len() == 2 {
            if let Some(m) = high.search(&args[1], 0) {
                let sym = group(&args[1], &m, 1).to_vec();
                if !built.contains(&sym) { built.push(sym); }
            }
        }
        let o: String = op.iter().collect();
        if !LOADS.contains(&o.as_str()) || args.len() != 2 { continue; }
        let Some((off, _)) = memory(&args[1])? else { continue };
        for (later, later_args) in ops.iter().skip(index + 1).take(WINDOW) {
            if (later == &cs("jalr") || later == &cs("jr")) && later_args.last() == Some(&args[0]) {
                if !offsets.contains(&off) { offsets.push(off); }
                break;
            }
        }
    }
    Ok((offsets, built))
}

fn function_names(source: &[char], header: &[char], out: &mut Vec<Text>) {
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    for m in re(&format!(r"({IDENT})\s*\([^;{{}}]*\)\s*;")).find_all(&all) {
        let n = group(&all, &m, 1).to_vec();
        if !out.contains(&n) { out.push(n); }
    }
}

fn line_indent(source: &[char], at: usize) -> Text {
    let start = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, header='', arch='mips', asm='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    if arch != cs("mips").as_slice() || asm.is_empty() { return Some(vec![]); }
    let (offsets, built) = evidence(asm).ok()?;
    let part = if !offsets.is_empty() { view(source, name) } else { None };
    let Some(part) = part else { return Some(vec![]) };
    let clean = &part.clean;
    let mut functions: Vec<Text> = vec![];
    function_names(&clean[..part.opening], header, &mut functions);
    function_names(&source[..part.opening], &[], &mut functions);
    let mut taken: Vec<Text> = vec![];
    for t in [source, header] {
        for m in re(IDENT).find_all(t) { taken.push(group(t, &m, 0).to_vec()); }
    }
    let call_start = re(r"\s*\(");
    let mut children: Vec<(String, Text)> = vec![];
    for (lo, hi) in blocks(&part)? {
        let spans = statements(clean, lo as isize, hi as isize)?;
        for (index, &(start, end)) in spans.iter().enumerate() {
            let text = &clean[start..end];
            if !simple(text) { continue; }
            let mut found = vec![];
            for f in fields(clean, start, Some(end)).ok()? {
                if call_start.match_at(&clean[f.end..end], 0).is_some() { found.push(f); }
            }
            if found.len() != 1 || !offsets.contains(&found[0].offset) { continue; }
            let field = &found[0];
            let opening = field.end + clean[field.end..end].iter().position(|&c| c == '(').unwrap();
            let closing = close_paren(clean, opening);
            let before_text = &clean[start..field.start];
            let before = fullmatch(&[&cs(r"\s*(?:([^=;()]+?)\s*=(?!=)\s*)?")], 0, before_text);
            let (Some(closing), Some(before)) = (closing, before) else { continue };
            if closing == 0 { continue; }
            if fullmatch(&[&cs(r"\s*;\s*")], 0, &clean[closing..end]).is_none() { continue; }
            let lhs = super::wave3_m_util::grp(before_text, &before, 1).map(|t| t.to_vec());
            let kind: Text = {
                let mut k = vec![];
                for (i, w) in field.kind.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).enumerate() {
                    if i > 0 { k.push(' '); }
                    k.extend_from_slice(w);
                }
                k
            };
            let Some(pm) = fullmatch(&[&cs(r"(.+?)\(\s*\*\*\s*\)\s*\((.*)\)")], DOTALL, &kind) else { continue };
            let ret = group(&kind, &pm, 1).to_vec();
            let params = group(&kind, &pm, 2).to_vec();
            let call_span = (field.start, field.end);
            let args_span = (opening + 1, closing - 1);
            // _children
            let local = fresh(&cs("callback"), &taken, &cs("fn"));
            let mut decl_text = strip(&ret).to_vec();
            decl_text.extend(cs(" (*"));
            decl_text.extend_from_slice(&local);
            decl_text.extend(cs(")("));
            decl_text.extend_from_slice(strip(&params));
            decl_text.extend(cs(");"));
            let declaration = declare(source, &part, &[decl_text])?;
            let indent = line_indent(source, start);
            let lhs_text: Text = match &lhs {
                Some(l) if !l.is_empty() => { let mut t = strip(l).to_vec(); t.extend(cs(" = ")); t }
                _ => vec![],
            };
            let call = &source[call_span.0..call_span.1];
            let arguments = &source[args_span.0..args_span.1];
            let readback = (start, end, join(&[&local, &cs(" = "), call, &cs(";\n"), &indent, &lhs_text, &local, &cs("("), arguments, &cs(");")]));
                    let store_pat = cs(&format!(r"(M2C_FIELD\(.*\))\s*=(?!=)\s*&?\s*({IDENT})\s*;"));
            let mut out: Vec<(String, Text)> = vec![];
            for at in 0..index {
                let (a, b) = spans[at];
                let stext = &clean[a..b];
                let Some(store) = fullmatch(&[&store_pat], DOTALL, stext) else { continue };
                let target = group(stext, &store, 2).to_vec();
                let extern_re = re(&format!(r"\bextern\s+M2C_UNK\s+{}\s*;", target.iter().collect::<String>()));
                if !functions.contains(&target) && extern_re.search(clean, 0).is_none() { continue; }
                let lvalue_end = span(&store, 1).1;
                let written = fields(clean, a, Some(b)).ok()?;
                if written.is_empty() || written[0].offset != field.offset || written[0].end != a + lvalue_end { continue; }
                if !built.contains(&target) { continue; }
                let indent_store = line_indent(source, a);
                let gap = &clean[a + lvalue_end..a + span(&store, 2).0];
                let mut value: Text = if gap.contains(&'&') { vec!['&'] } else { vec![] };
                value.extend_from_slice(&target);
                let reuse = (a, b, join(&[&local, &cs(" = "), &value, &cs(";\n"), &indent_store, &source[a..a + lvalue_end], &cs(" = "), &local, &cs(";")]));
                out.push((STORE_FAMILY.to_string(), edit(source, &[declaration.clone(), reuse, readback.clone()])));
            }
            if !out.is_empty() {
                children.push((FAMILY.to_string(), edit(source, &[declaration.clone(), readback.clone()])));
                children.extend(out.into_iter().take(MAX_STORES));
            }
        }
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for c in children {
        if !uniq.contains(&c) { uniq.push(c); }
    }
    uniq.truncate(LIMIT);
    Some(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callback_pointer_local.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
