//! branch_layout_repairs.py: alternative call/leaf and switch layouts, store and scalar tails. Public Python-named helpers
//! (`call_statement`, `flat_assignments`, `terminal_case`, `controls`, `leaf_transfer`) are shared with
//! `branch_pointer_repairs`. Answers `None` (ni) where Python raises (a case label `integer` cannot read).
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, integer, locals_for, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from, span};
use super::pointer_pair_repairs::{context, qualified_types};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, HashSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Out = Vec<(String, Text)>;
/// `controls(part)`: the position of each braced control's closing brace -> (its opening brace, kind).
pub type Scopes = BTreeMap<usize, (usize, String)>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn st(t: &[char]) -> String { t.iter().collect() }
fn set_last(t: &[char]) -> Option<char> { rstrip(t).last().copied() }
/// `x.rstrip()[-1:] in ('', ';', '{', '}')` or in a string of them (the empty string counts).
fn boundary(t: &[char]) -> bool { matches!(set_last(t), None | Some(';') | Some('{') | Some('}')) }
/// `x.rstrip()[-1:] in {';', '{', '}'}`.
fn boundary_set(t: &[char]) -> bool { matches!(set_last(t), Some(';') | Some('{') | Some('}')) }
fn words(t: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for m in re(IDENT).find_all(t) { let w = t[m[0].unwrap()..m[1].unwrap()].to_vec(); if !out.contains(&w) { out.push(w); } }
    out
}
fn balanced(t: &[char]) -> bool { t.iter().filter(|&&c| c == '{').count() == t.iter().filter(|&&c| c == '}').count() }

const NOT_CALL: [&str; 6] = ["if", "for", "while", "switch", "sizeof", "return"];

/// `call_statement(text, start)`: a direct call statement (optionally assigned) from `start`: `(start, end)`.
pub fn call_statement(text: &[char], start: usize) -> Option<(usize, usize)> {
    let rest = slice_from(text, start);
    let hit = re(&format!(r"\s*(?:{IDENT}\s*=\s*)?({IDENT})\s*\(")).match_at(rest, 0)?;
    if NOT_CALL.contains(&st(group(rest, &hit, 1)).as_str()) { return None; }
    let end = close_paren(text, start + span(&hit, 0).1 - 1).filter(|&e| e != 0)?;
    let tail = re(r"\s*;").match_at(slice_from(text, end), 0)?;
    Some((start + span(&hit, 0).0, end + span(&tail, 0).1))
}

/// `flat_assignments(text)`.
pub fn flat_assignments(text: &[char]) -> bool {
    let pat = cs(&format!(r"(?:\s*{IDENT}\s*=(?!=)[^;{{}}]*;)+\s*"));
    fullmatch(&[&pat], 0, text).is_some() && re(r"\b(?:return|goto|break|continue|case|default|for|while|do)\b").search(text, 0).is_none()
}

/// `terminal_case(text)`.
pub fn terminal_case(text: &[char]) -> bool {
    let Some(terminal) = re(&format!(r"\b(?:break\s*;|return\b[^;{{}}]*;|goto\s+{IDENT}\s*;)\s*$")).search(text, 0) else { return false };
    let before = &text[..terminal[0].unwrap()];
    if !balanced(before) { return false; }
    let prefix = rstrip(before);
    prefix.is_empty() || ";}".contains(*prefix.last().unwrap())
}

/// `controls(part)`.
pub fn controls(part: &View) -> Scopes {
    let mut result = Scopes::new();
    let clean = &part.clean;
    let else_re = re(r"\belse$");
    let do_re = re(r"\bdo$");
    let kind_re = re(r"\b(if|switch|for|while)\s*$");
    for pos in part.opening + 1..part.end.saturating_sub(1) {
        if clean.get(pos) != Some(&'{') { continue; }
        let prefix = rstrip(&clean[..pos]);
        let mut kind = if else_re.search(prefix, 0).is_some() { "else".to_string() } else { String::new() };
        if prefix.last() == Some(&')') {
            let mut depth = 1i64;
            let mut start = prefix.len() as isize - 2;
            while start >= 0 && depth != 0 {
                let c = prefix[start as usize];
                depth += (c == ')') as i64 - (c == '(') as i64;
                start -= 1;
            }
            let upto = (start + 1).max(0) as usize;
            kind = match kind_re.search(&prefix[..upto], 0) { Some(h) => st(group(&prefix[..upto], &h, 1)), None => String::new() };
        }
        if do_re.search(prefix, 0).is_some() { kind = "do".into(); }
        if let Some(end) = close(clean, pos, '{', '}').filter(|&e| e != 0) { result.insert(end - 1, (pos, kind)); }
    }
    result
}

/// `leaf_transfer(part, start, scopes)`: `(start, end, goto target)` of the terminal transfer.
pub fn leaf_transfer(part: &View, start: usize, scopes: &Scopes) -> Option<(usize, usize, Option<Text>)> {
    let clean = &part.clean;
    let mut pos = start;
    loop {
        while pos < part.end && pos < clean.len() && py_isspace(clean[pos]) { pos += 1; }
        if clean.get(pos) != Some(&'}') { break; }
        match scopes.get(&pos) { Some((_, k)) if k == "if" || k == "else" => {}, _ => return None }
        pos += 1;
        if let Some(other) = re(r"\s*else\s*\{").match_at(slice_from(clean, pos), 0) {
            let end = close(clean, pos + span(&other, 0).1 - 1, '{', '}').filter(|&e| e != 0)?;
            pos = end;
        } else if re(r"\s*else\b").match_at(slice_from(clean, pos), 0).is_some() {
            return None;
        }
    }
    let rest = slice_from(clean, pos);
    let terminal = re(&format!(r"\s*(?:goto\s+({IDENT})|return(?:\s+[^;{{}}]+)?|break)\s*;")).match_at(rest, 0)?;
    let target = if terminal[2].is_some() { Some(group(rest, &terminal, 1).to_vec()) } else { None };
    Some((pos, pos + span(&terminal, 0).1, target))
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Out> { run_variants(source, name).ok() }

fn count_family(result: &Out, family: &str) -> usize { result.iter().filter(|(f, _)| f == family).count() }

fn run_variants(source: &[char], name: &[char]) -> R<Out> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut result: Out = vec![];
    let clean = &part.clean;
    let body = part.body();
    let o1 = part.opening + 1;
    let brace = re(r"\s*\{");
    let else_brace = re(r"\s*else\s*\{");
    for hit in re(r"\bif\s*\(").find_all(body) {
        let Some(cond_end) = close_paren(clean, o1 + hit[1].unwrap() - 1).filter(|&e| e != 0) else { continue };
        let Some(arm) = brace.match_at(slice_from(clean, cond_end), 0) else { continue };
        let left = cond_end + span(&arm, 0).1 - 1;
        let Some(left_end) = close(clean, left, '{', '}').filter(|&e| e != 0) else { continue };
        let Some(other) = else_brace.match_at(slice_from(clean, left_end), 0) else { continue };
        let right = left_end + span(&other, 0).1 - 1;
        let Some(right_end) = close(clean, right, '{', '}').filter(|&e| e != 0) else { continue };
        if !(flat_assignments(slice(clean, left + 1, left_end - 1)) && flat_assignments(slice(clean, right + 1, right_end - 1))) { continue; }
        let Some(call) = call_statement(clean, right_end) else { continue };
        let statement = slice(source, call.0, call.1).to_vec();
        result.push(("branch_call".to_string(), edit(source, &[(left_end - 1, left_end - 1, statement.clone()), (right_end - 1, right_end - 1, statement), (call.0, call.1, vec![])])));
        if count_family(&result, "branch_call") >= 4 { break; }
    }
    // Inline a leaf with its terminal transfer, never a label whose following code would fall through.
    let decl_re = re(&format!(r"(?:^|[;{{}}])\s*(?!goto\b|return\b|break\b|continue\b)(?:{IDENT}\s+)+\**\s*({IDENT})\s*(?=[;=,\[])"));
    let decls = decl_re.find_all(body);
    let declarations: Vec<Text> = decls.iter().map(|d| group(body, d, 1).to_vec()).collect();
    let nested = decls.iter().any(|d| !balanced(&body[..span(d, 1).0]));
    let unique: HashSet<&Text> = declarations.iter().collect();
    if !nested && declarations.len() == unique.len() {
        let scopes = controls(&part);
        let mut unbraced = false;
        for lp in re(r"\b(?:for|while)\s*\(").find_all(body) {
            let loop_start = o1 + lp[0].unwrap();
            if body[lp[0].unwrap()..].starts_with(&cs("while"))
                && scopes.iter().any(|(&ending, (_, kind))| kind == "do" && ending < loop_start && strip(slice(clean, ending + 1, loop_start)).is_empty()) { continue; }
            if let Some(loop_end) = close_paren(clean, o1 + lp[1].unwrap() - 1).filter(|&e| e != 0) {
                if brace.match_at(slice_from(clean, loop_end), 0).is_none() { unbraced = true; }
            }
        }
        let break_scope = |pos: usize| -> Option<(usize, usize)> {
            scopes.iter().filter(|(&ending, (opening, kind))| *opening < pos && pos < ending && ["switch", "for", "while", "do"].contains(&kind.as_str()))
                .map(|(&ending, (opening, _))| (*opening, ending)).max()
        };
        let break_re = re(r"\bbreak\b");
        for label in re(&format!(r"\b({IDENT})\s*:(?!:)")).find_all(body) {
            let start = o1 + label[1].unwrap();
            let Some(call) = call_statement(clean, start) else { continue };
            let Some((transfer_start, end, destination)) = leaf_transfer(&part, call.1, &scopes) else { continue };
            let mut leaf = slice(source, start, call.1).to_vec();
            leaf.extend_from_slice(slice(source, transfer_start, end));
            let label_name = group(body, &label, 1).to_vec();
            if destination.as_ref() == Some(&label_name) { continue; }
            for jump in re(&format!(r"\bgoto\s+{}\s*;", esc(&label_name))).find_all(body) {
                let pos = o1 + jump[0].unwrap();
                if start <= pos && pos < end { continue; }
                if break_re.search(slice(clean, transfer_start, end), 0).is_some()
                    && (unbraced || break_scope(pos).is_none() || break_scope(pos) != break_scope(start)) { continue; }
                let mut rep = vec!['{'];
                rep.extend_from_slice(&leaf);
                rep.push('}');
                result.push(("goto_leaf".to_string(), edit(source, &[(pos, o1 + jump[1].unwrap(), rep)])));
                if count_family(&result, "goto_leaf") >= 4 { break; }
            }
            if count_family(&result, "goto_leaf") >= 4 { break; }
        }
    }
    let labels_re = re(&format!(r"\b(?:case\s+(-?{NUMBER})|default)\s*:"));
    let all_labels_re = re(r"\b(?:case\b[^:]*|default)\s*:");
    for sw in re(r"\bswitch\s*\(").find_all(body) {
        let Some(condition) = close_paren(clean, o1 + sw[1].unwrap() - 1).filter(|&e| e != 0) else { continue };
        let Some(arm) = brace.match_at(slice_from(clean, condition), 0) else { continue };
        let opening = condition + span(&arm, 0).1 - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let inside = slice(clean, opening + 1, end - 1);
        let labels: Vec<Vec<Option<usize>>> = labels_re.find_all(inside).into_iter().filter(|h| balanced(&inside[..h[0].unwrap()])).collect();
        if labels.is_empty() || !strip(&inside[..labels[0][0].unwrap()]).is_empty() { continue; }
        let all_labels = all_labels_re.find_all(inside).into_iter().filter(|h| balanced(&inside[..h[0].unwrap()])).count();
        if labels.len() != all_labels { continue; }
        let mut has_zero = false;
        for l in &labels {
            if l[2].is_none() { has_zero = true; break; }
            let num = group(inside, l, 1);
            let digits: Text = num.iter().skip_while(|&&c| c == '-').copied().collect();
            if integer(&digits).ok_or(())? == 0 { has_zero = true; break; }
        }
        if !has_zero { result.push(("switch_layout".to_string(), edit(source, &[(opening + 1, opening + 1, cs("\ncase 0: break;\n"))]))); }
        let mut starts: Vec<(usize, usize)> = vec![];
        let mut pending = labels[0][0].unwrap();
        let mut valid = true;
        let declared = re(&format!(r"\b(?:{INTEGER}|void|float|double)\s*\**\s*{IDENT}"));
        for (index, label) in labels.iter().enumerate() {
            let stop = if index + 1 < labels.len() { labels[index + 1][0].unwrap() } else { inside.len() };
            let code = slice(inside, label[1].unwrap(), stop);
            if strip(code).is_empty() { continue; }
            if declared.search(code, 0).is_some() || !terminal_case(code) { valid = false; break; }
            starts.push((pending, stop));
            pending = stop;
        }
        if !valid || !(2..=6).contains(&starts.len()) { continue; }
        let chunks: Vec<Text> = starts.iter().map(|&(a, b)| slice(source, opening + 1 + a, opening + 1 + b).to_vec()).collect();
        let n = chunks.len();
        let mut orders: Vec<Vec<usize>> = (1..n).map(|rot| (rot..n).chain(0..rot).collect()).collect();
        orders.push((0..n).rev().collect());
        for order in orders.iter().take(6) {
            let joined: Text = order.iter().flat_map(|&i| chunks[i].iter().copied()).collect();
            result.push(("switch_layout".to_string(), edit(source, &[(opening + 1 + starts[0].0, opening + 1 + starts[starts.len() - 1].1, joined)])));
        }
        break;
    }
    let mut seen: Out = vec![];
    for r in result { if !seen.contains(&r) { seen.push(r); } }
    Ok(seen)
}

/// `store_tails(source, name, header='')`; `None` where Python raises.
pub fn store_tails(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some((part, _, macros)) = context(source, name, header, false) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    let lhs = format!(r"{IDENT}(?:\s*->\s*{IDENT}|\s*\[\s*{NUMBER}\s*\])+");
    let store = re(&format!(r"\s*((?:{lhs}\s*=(?!=)\s*)+{IDENT}\s*;)"));
    let field_store = re(&format!(r"\s*(M2C_FIELD\(\s*{IDENT}\s*,\s*(?:u8|s8|u16|s16|u32|s32)\s*\*\s*,\s*{NUMBER}\s*\)\s*=\s*{NUMBER}\s*;)"));
    let known = |w: &Text| macros.iter().any(|m| &m.0 == w);
    let mut out: Out = vec![];
    for hit in re(r"\bif\s*\(").find_all(body) {
        let Some(cond) = close_paren(clean, part.opening + hit[1].unwrap()).filter(|&e| e != 0) else { continue };
        let Some(left) = re(r"\s*\{").match_at(slice_from(clean, cond), 0) else { continue };
        let a = cond + span(&left, 0).1 - 1;
        let Some(b) = close(clean, a, '{', '}').filter(|&e| e != 0) else { continue };
        let Some(other) = re(r"\s*else\s*\{").match_at(slice_from(clean, b), 0) else { continue };
        let c = b + span(&other, 0).1 - 1;
        let Some(d) = close(clean, c, '{', '}').filter(|&e| e != 0) else { continue };
        let mut tail = store.match_at(clean, d);
        let mut field = false;
        if tail.is_none() { tail = field_store.match_at(clean, d); field = tail.is_some(); }
        let Some(tail) = tail else { continue };
        let tail_end = span(&tail, 0).1;
        if re(r"/[*/]|#").search(slice(source, d, tail_end), 0).is_some() { continue; }
        let mut arms = slice(clean, a + 1, b - 1).to_vec();
        arms.push('\n');
        arms.extend_from_slice(slice(clean, c + 1, d - 1));
        if re(&format!(r"\b(?:goto|return|break|continue|case|default|asm|setjmp|longjmp)\b|{IDENT}\s*:(?!:)")).search(&arms, 0).is_some() { continue; }
        let store_text = group(clean, &tail, 1).to_vec();
        let mut names = words(&store_text);
        if field {
            if re(r"\b(?:for|while|do|switch)\b").search(&arms, 0).is_some()
                || re(&format!(r"(?:^|[;{{}}])\s*(?:(?:const|volatile|signed|unsigned|struct)\s+)*{IDENT}\s*\*+\s*{IDENT}\s*(?=[=;,\[])")).search(&arms, 0).is_some() { continue; }
            let mut both = source.to_vec();
            both.push('\n');
            both.extend_from_slice(header);
            let definitions = re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*").find_all(&both);
            if definitions.len() != 1 { continue; }
            let defn = slice(&both, definitions[0][0].unwrap(), definitions[0][1].unwrap());
            let pat = cs(r"\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*");
            if fullmatch(&[&pat], 0, defn).is_none() { continue; }
            names.retain(|w| w != &cs("M2C_FIELD"));
        }
        if names.iter().any(|w| known(w)) { continue; }
        if re(&format!(r"(?:^|[;{{}}])\s*(?:struct\s+)?{IDENT}\s+\**\s*{IDENT}\s*(?=[=;,\[])")).search(&arms, 0).is_some() { continue; }
        let text = group(clean, &tail, 1);
        let text = slice(source, span(&tail, 1).0, span(&tail, 1).1).to_vec();
        let _ = text.len();
        let mut ins = vec!['\n'];
        ins.extend_from_slice(&text);
        ins.push('\n');
        out.push(("branch_store_tail".to_string(), edit(source, &[(b - 1, b - 1, ins.clone()), (d - 1, d - 1, ins), (d, tail_end, vec![])])));
        if out.len() >= 4 { break; }
    }
    out
}

/// `selected_byte_stores(source, name, header='')`; `None` where Python raises.
pub fn selected_byte_stores(source: &[char], name: &[char], header: &[char]) -> Option<Out> { run_selected(source, name, header).ok() }

fn run_selected(source: &[char], name: &[char], header: &[char]) -> R<Out> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\bvolatile\s+(?:short|s16|u16)\b").search(part.body(), 0).is_none() { return Ok(vec![]); }
    let mut context: Text = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let byte_globals = words_of(&context, &format!(r"\bextern\s+(?:u8|unsigned\s+char)\s+({IDENT})\s*;"));
    let pattern = re(&format!(
        r"\bif\s*\(\s*(?P<outer>{IDENT}(?:\s*!=\s*0)?)\s*\)\s*\{{\s*(?:if\s*\(\s*1\s*\)\s*\{{\s*)?if\s*\(\s*(?P<inner>{IDENT})\s*\)\s*\{{\s*(?P<temp>{IDENT})\s*=\s*(?P<literal>{NUMBER})\s*;\s*\}}\s*else\s*\{{\s*(?P=temp)\s*=\s*(?P=literal)\s*;\s*\}}\s*(?:\}}\s*(?P<empty>if\s*\(\s*{IDENT}\s*==\s*0\s*\)\s*\{{\s*\}})\s*)?\}}\s*else(?:\s+if\s*\(\s*1\s*\))?\s*\{{\s*(?P=temp)\s*=\s*(?P<read>{IDENT})\s*;\s*\}}\s*(?P<dest>{IDENT})\s*=\s*(?P=temp)\s*;"));
    let n = &pattern.names;
    let clean = &part.clean;
    let body = part.body();
    let defines = words_of(&context, &format!(r"^\s*#\s*define\s+({IDENT})"));
    let mut result: Out = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let g = |k: &str| group(clean, &hit, n[k]).to_vec();
        let (temp, dest, read, literal) = (g("temp"), g("dest"), g("read"), g("literal"));
        let (h0, h1) = span(&hit, 0);
        if !(byte_globals.contains(&dest) && byte_globals.contains(&read)) { continue; }
        if integer(&literal).ok_or(())? > 255 { continue; }
        if !boundary_set(slice(clean, part.opening, h0)) { continue; }
        let ts = esc(&temp);
        let decl_re = re(&format!(r"(?<=[;{{}}])\s*volatile\s+(?:short|s16|u16)\s+{ts}\s*;"));
        let limited = &clean[..h0];
        let Some(declaration) = decl_re.search(limited, part.opening + 1) else { continue };
        let (d0, d1) = span(&declaration, 0);
        if block_path(&part, d0) != vec![part.opening]
            || re(&format!(r"\b{ts}\b")).find_all(body).len() != 5
            || re_m(&format!(r"^\s*#\s*define[^\n]*\b{ts}\b")).search(&context, 0).is_some() { continue; }
        let mut involved: Vec<Text> = vec![dest.clone(), read.clone(), temp.clone()];
        let mut oi = g("outer");
        oi.push(' ');
        oi.extend(g("inner"));
        involved.extend(words(&oi));
        if involved.iter().any(|w| defines.contains(w)) { continue; }
        if [&dest, &read].iter().any(|obj| re(&format!(r"\b{IDENT}\s+\**\s*{}\s*(?=[;=,\[])", esc(obj))).search(body, 0).is_some()) { continue; }
        let store = format!("{} = {};", st(&dest), st(&literal));
        let empty = if hit[2 * n["empty"]].is_some() { st(&g("empty")) } else { String::new() };
        let replacement = format!("if ({}) {{ if ({}) {{ {empty} {store} }} else {{ {empty} {store} }} }} else {{ {} = {}; }}", st(&g("outer")), st(&g("inner")), st(&dest), st(&read));
        if d1 > h0 { continue; }
        result.push(("branch_store_tail".to_string(), edit(source, &[(d0, d1, vec![]), (h0, h1, cs(&replacement))])));
    }
    result.truncate(4);
    Ok(result)
}

fn words_of(text: &[char], pattern: &str) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let r = if pattern.starts_with("^") { re_m(pattern) } else { re(pattern) };
    for m in r.find_all(text) { let w = group(text, &m, 1).to_vec(); if !out.contains(&w) { out.push(w); } }
    out
}

/// `identical_uninitialized_arms(source, name, header='')`.
pub fn identical_uninitialized_arms(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let types = format!(r"{INTEGER}|float|double|f32|f64");
    let candidates = re(&format!(r"\bif\s*\(\s*({IDENT})\s*\)\s*\{{"));
    let mut context: Text = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    let qualified = qualified_types(&context);
    let macros: Vec<Text> = re_m(r"^\s*#\s*define[^\n]*").find_all(&context).iter().map(|m| context[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let clean = &part.clean;
    let mut out: Out = vec![];
    for hit in finditer(&candidates, clean, part.opening + 1, part.end - 1) {
        let local = group(clean, &hit, 1).to_vec();
        let h0 = span(&hit, 0).0;
        if block_path(&part, h0) != vec![part.opening] { continue; }
        let before = slice(clean, part.opening, h0);
        if !boundary_set(before) { continue; }
        let ls = esc(&local);
        let Some(declaration) = re(&format!(r"(?<=[;{{}}])\s*({types})\s+{ls}\s*;")).search(before, 0) else { continue };
        let ty = group(before, &declaration, 1).to_vec();
        if qualified.contains(&ty) || block_path(&part, part.opening + span(&declaration, 1).0) != vec![part.opening]
            || re(&format!(r"\b{ls}\b")).find_all(before).len() != 1 { continue; }
        let word = re(&format!(r"\b{ls}\b"));
        if macros.iter().any(|m| word.search(m, 0).is_some()) { continue; }
        let first = span(&hit, 0).1 - 1;
        let Some(first_end) = close(clean, first, '{', '}').filter(|&e| e != 0) else { continue };
        let Some(alternate) = re(r"\s*else\s*\{").match_at(slice_from(clean, first_end), 0) else { continue };
        let second = first_end + span(&alternate, 0).1 - 1;
        let Some(second_end) = close(clean, second, '{', '}').filter(|&e| e != 0) else { continue };
        let (first_arm, second_arm) = (slice(source, first, first_end), slice(source, second, second_end));
        if first_arm != second_arm || re(&format!(r"\b(?:case|default|__LINE__|asm|__asm__)\b|\b{IDENT}\s*:(?!:)")).search(first_arm, 0).is_some() { continue; }
        let blank_of = |a: usize, b: usize| -> Text { slice(source, a, b).iter().map(|&c| if c == '\n' { '\n' } else { ' ' }).collect() };
        let candidate = edit(source, &[(h0, first, blank_of(h0, first)), (first_end, second_end, blank_of(first_end, second_end))]);
        out.push(("common_scalar_tail".to_string(), candidate));
        if out.len() == 4 { break; }
    }
    out
}

/// `scalar_tails(source, name, header='')`; `None` where Python raises.
pub fn scalar_tails(source: &[char], name: &[char], header: &[char]) -> Option<Out> {
    let context_ = context(source, name, header, false);
    let mut out = identical_uninitialized_arms(source, name, header);
    let Some((part, _, macros)) = context_ else {
        out.extend(selected_byte_stores(source, name, header)?);
        return Some(out);
    };
    let clean = &part.clean;
    let body = part.body();
    let known = |w: &Text| macros.iter().any(|m| &m.0 == w);
    let locals_: Vec<Text> = locals_for(&part).iter().filter(|d| balanced(slice(clean, part.opening + 1, d.start))).map(|d| d.name(&part).to_vec()).collect();
    let mut globals_src: Text = slice(clean, 0, part.opening).to_vec();
    globals_src.push('\n');
    globals_src.extend_from_slice(header);
    let globals_ = words_of(&globals_src, &format!(r"\bextern\s+(?:s8|u8|s16|u16|s32|u32|int)\s+({IDENT})\s*;"));
    let reset = re(&format!(r"({IDENT})\s*=\s*0\s*;(?=\s*({IDENT})\s*=\s*{NUMBER}\s*;\s*$)"));
    let tail = re(&format!(r"({IDENT})\s*=\s*({IDENT})\s*\*\s*({NUMBER})\s*;\s*$"));
    let mut results = out;
    for hit in re(r"\bif\s*\(").find_all(body) {
        let prefix = rstrip(&body[..hit[0].unwrap()]);
        if let Some(&l) = prefix.last() { if !";{}".contains(l) { continue; } }
        let Some(condition) = close_paren(clean, part.opening + 1 + hit[1].unwrap() - 1).filter(|&e| e != 0) else { continue };
        let Some(arm) = re(r"\s*\{").match_at(slice_from(clean, condition), 0) else { continue };
        let a = condition + span(&arm, 0).1 - 1;
        let Some(b) = close(clean, a, '{', '}').filter(|&e| e != 0) else { continue };
        let Some(other) = re(r"\s*else\s*\{").match_at(slice_from(clean, b), 0) else { continue };
        let c = b + span(&other, 0).1 - 1;
        let Some(d) = close(clean, c, '{', '}').filter(|&e| e != 0) else { continue };
        let (left, right) = (slice(clean, a + 1, b - 1), slice(clean, c + 1, d - 1));
        let mut matches: Vec<Option<Vec<Option<usize>>>> = vec![tail.search(left, 0), tail.search(right, 0)];
        let literal_reset = !matches.iter().all(|m| m.is_some());
        if literal_reset {
            matches = vec![reset.search(left, 0), reset.search(right, 0)];
            if !matches.iter().all(|m| m.is_some()) { continue; }
        }
        let (one, two) = (matches[0].clone().unwrap(), matches[1].clone().unwrap());
        let groups = if literal_reset { 2 } else { 3 };
        if (1..=groups).any(|k| group(left, &one, k) != group(right, &two, k)) { continue; }
        let (lhs, rhs) = (group(left, &one, 1).to_vec(), group(left, &one, 2).to_vec());
        if literal_reset {
            if !(globals_.contains(&lhs) && !locals_.contains(&lhs)) || !locals_.contains(&rhs) { continue; }
        } else if !(locals_.contains(&lhs) && locals_.contains(&rhs)) { continue; }
        if known(&lhs) || known(&rhs) { continue; }
        let mut arms = left.to_vec();
        arms.push('\n');
        arms.extend_from_slice(right);
        if words(&arms).iter().any(|w| known(w)) { continue; }
        if re(&format!(r"[{{}}:]|\b(?:goto|return|break|continue|case|default|if|for|while|do)\b|{IDENT}\s*\(")).search(&arms, 0).is_some() { continue; }
        if re(&format!(r"\b{IDENT}\s+\**\s*{IDENT}\s*(?=[=;,\[])")).search(&arms, 0).is_some() { continue; }
        let starts = [a + 1 + span(&one, 0).0, c + 1 + span(&two, 0).0];
        if starts.iter().any(|&s| !";{} \t\n".contains(clean[s - 1])) { continue; }
        let bad = [(left, &one), (right, &two)].iter().any(|(text, m)| { let p = rstrip(&text[..span(m, 0).0]); !p.is_empty() && *p.last().unwrap() != ';' });
        if bad { continue; }
        let statement = rstrip(slice(source, starts[0], a + 1 + span(&one, 0).1)).to_vec();
        let removals = vec![(starts[0], a + 1 + span(&one, 0).1, vec![]), (starts[1], c + 1 + span(&two, 0).1, vec![])];
        let mut ins = vec!['\n'];
        ins.extend_from_slice(&statement);
        ins.push('\n');
        let mut e1 = removals.clone();
        e1.push((d, d, ins.clone()));
        results.push(("common_scalar_tail".to_string(), edit(source, &e1)));
        let following_re = re(&format!(r"\s*({IDENT})\s*=\s*{NUMBER}\s*;"));
        if let Some(following) = following_re.match_at(slice_from(clean, d), 0) {
            let f = group(slice_from(clean, d), &following, 1).to_vec();
            if locals_.contains(&f) && f != lhs && f != rhs && !known(&f) {
                let end = d + span(&following, 0).1;
                let mut e2 = removals.clone();
                e2.push((end, end, ins));
                results.push(("common_scalar_tail".to_string(), edit(source, &e2)));
            }
        }
        if results.len() >= 8 { break; }
    }
    let mut seen: Out = vec![];
    for r in results { if !seen.contains(&r) { seen.push(r); } }
    Some(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |v: &[(String, Text)]| list(v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    let fmt_opt = |v: Option<Out>| match v { Some(v) => out(&v), None => "ni".to_string() };
    match name {
        "branch_layout_repairs.variants" => Some(fmt_opt(variants(&text(a[0]), &text(a[1])))),
        "branch_layout_repairs.store_tails" => Some(out(&store_tails(&text(a[0]), &text(a[1]), &a.get(2).map_or(vec![], |x| text(x))))),
        "branch_layout_repairs.selected_byte_stores" => Some(fmt_opt(selected_byte_stores(&text(a[0]), &text(a[1]), &a.get(2).map_or(vec![], |x| text(x))))),
        "branch_layout_repairs.identical_uninitialized_arms" => Some(out(&identical_uninitialized_arms(&text(a[0]), &text(a[1]), &a.get(2).map_or(vec![], |x| text(x))))),
        "branch_layout_repairs.scalar_tails" => Some(fmt_opt(scalar_tails(&text(a[0]), &text(a[1]), &a.get(2).map_or(vec![], |x| text(x))))),
        "branch_layout_repairs.terminal_case" => Some(b(terminal_case(&text(a[0])))),
        "branch_layout_repairs.flat_assignments" => Some(b(flat_assignments(&text(a[0])))),
        "branch_layout_repairs.call_statement" => Some(opt(call_statement(&text(a[0]), a[1].parse().unwrap()), |(x, y)| tuple(&[x.to_string(), y.to_string()]))),
        _ => None,
    }
}
