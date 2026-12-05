//! call_lifetime_repairs.py: bounded lexical lifetimes (`branch_tail_lifetimes`) and scalar call staging
//! (`staged_call_arguments`, `combined_call_lifetimes`). Complete for every argument (no keep-Python domain).
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, split_args, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};

type Text = Vec<char>;

const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `block_path(part, position)`: the braces open at `position`, counted from the function's opening brace.
pub fn block_path(part: &View, position: usize) -> Vec<usize> {
    let mut stack = vec![];
    for offset in part.opening..position {
        let c = part.clean.get(offset).copied();
        if c == Some('{') {
            stack.push(offset);
        } else if c == Some('}') {
            stack.pop();
        }
    }
    stack
}

fn macros_of(source: &[char], header: &[char]) -> Vec<Text> {
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let mut out: Vec<Text> = vec![];
    for m in re_m(r"^\s*#\s*define\s+(\w+)").find_all(&both) {
        let w = group(&both, &m, 1).to_vec();
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// `tails(source, name, header='')`.
pub fn tails(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let macros = macros_of(source, header);
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__|goto|case|default|for|while|do)\b|(?<!:):(?!:)").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let ident = re(IDENT);
    let else_re = re(r"\s*else\s*\{");
    let brace = re(r"\s*\{");
    let tail_bad = re(r"[{}]|\b(?:if|break|continue)\b");
    let stm = re(r"[^;]+;");
    let sfull = cs(&format!(r"\s*(?:{IDENT}\s*\([^;]*\)|return(?:\s+[^;]+)?);"));
    let call_start = re(&format!(r"\s*{IDENT}\s*\("));
    for hit in re(r"\bif\s*\(").find_all(part.body()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let Some(test_end) = close_paren(clean, part.opening + 1 + hit[1].unwrap() - 1) else { continue };
        let Some(arm) = brace.match_at(slice_from(clean, test_end), 0) else { continue };
        let a = test_end + arm[1].unwrap() - 1;
        let Some(b) = close(clean, a, '{', '}') else { continue };
        let Some(other) = else_re.match_at(slice_from(clean, b), 0) else { continue };
        let c = b + other[1].unwrap() - 1;
        let Some(d) = close(clean, c, '{', '}') else { continue };
        if d >= part.end - 1 {
            continue;
        }
        let tail = slice(clean, d, part.end - 1);
        let mut region = slice(clean, a, d).to_vec();
        region.extend_from_slice(tail);
        if ident.find_all(&region).iter().any(|m| macros.contains(&region[m[0].unwrap()..m[1].unwrap()].to_vec())) {
            continue;
        }
        if tail_bad.search(tail, 0).is_some() {
            continue;
        }
        let statements: Vec<Text> = stm.find_all(tail).iter().map(|m| tail[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let joined: Text = statements.iter().flat_map(|s| s.iter().copied()).collect();
        if strip(&joined) != strip(tail) || !(2..=4).contains(&statements.len()) {
            continue;
        }
        if !statements.iter().all(|s| fullmatch(&[&sfull], 0, s).is_some()) {
            continue;
        }
        if statements.iter().filter(|s| call_start.match_at(s, 0).is_some()).count() != 2 {
            continue;
        }
        for decl in locals_for(&part) {
            let var = decl.name(&part).to_vec();
            if decl.start >= start || block_path(&part, decl.start) != vec![part.opening] {
                continue;
            }
            let arms = [slice(clean, a + 1, b - 1), slice(clean, c + 1, d - 1)];
            let v = esc(&var);
            let first_re = re(&format!(r"\s*{v}\s*=(?!=)([^;{{}}]+);"));
            let firsts: Vec<_> = arms.iter().map(|body| first_re.match_at(body, 0).map(|m| group(body, &m, 1).to_vec())).collect();
            let word = re(&format!(r"\b{v}\b"));
            if firsts.iter().any(|f| f.is_none()) || firsts.iter().any(|f| word.search(f.as_ref().unwrap(), 0).is_some()) {
                continue;
            }
            let mut outside = slice(clean, part.opening + 1, decl.start).to_vec();
            outside.extend_from_slice(slice(clean, decl.end, start));
            outside.extend_from_slice(slice(clean, start, a));
            if word.search(&outside, 0).is_some() {
                continue;
            }
            if word.search(tail, 0).is_none() {
                continue;
            }
            let fresh = "__repair_branch_value";
            if re(&esc(&cs(fresh))).search(clean, 0).is_some() {
                continue;
            }
            let typ = decl.type_(&part).to_vec();
            let block = |left: usize, right: usize, fresh: &str| -> Option<Text> {
                let mut text = slice(source, left + 1, right - 1).to_vec();
                text.extend_from_slice(slice(source, d, part.end - 1));
                if re(&format!(r"(?:\.|->)\s*{v}\b")).search(&text, 0).is_some() {
                    return None;
                }
                let blanked = blank(&text);
                let edits: Vec<Edit> = word.find_all(&blanked).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), cs(fresh))).collect();
                let text = edit(&text, &edits);
                let mut out = cs("{\n");
                out.extend_from_slice(&typ);
                out.push(' ');
                out.extend(cs(fresh));
                out.extend(cs(";\n"));
                out.extend(text);
                out.extend(cs("\n}"));
                Some(out)
            };
            let l = block(a, b, &format!("{fresh}_0"));
            let r = block(c, d, &format!("{fresh}_1"));
            if let (Some(l), Some(r)) = (l, r) {
                let mut replacement = slice(source, start, a).to_vec();
                replacement.extend(l);
                replacement.extend_from_slice(slice(source, b, c));
                replacement.extend(r);
                result.push(("branch_tail_lifetimes".to_string(), edit(source, &[(decl.start, decl.end, vec![]), (start, part.end - 1, replacement)])));
            }
            if result.len() >= 2 {
                return result;
            }
        }
    }
    result
}

/// `staged(source, name, header='')`.
pub fn staged(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let macros = macros_of(source, header);
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut declarations: Vec<(Text, super::integer_repair_support::Decl)> = vec![];
    for d in locals_for(&part) {
        let n = d.name(&part).to_vec();
        if re(&format!(r"\b{}\b", esc(&n))).search(slice(clean, 0, part.opening), 0).is_none() {
            match declarations.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = d,
                None => declarations.push((n, d)),
            }
        }
    }
    let declared = |n: &[char]| declarations.iter().find(|(k, _)| k == n).map(|e| &e.1);
    let mut result = vec![];
    let number = cs(&format!("{NUMBER}"));
    let suffix_re = re(r"[uUlL]$");
    for hit in re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*\(")).find_all(part.body()) {
        let callee = group(part.body(), &hit, 1).to_vec();
        if ["if", "while", "for", "switch", "sizeof"].iter().any(|k| cs(k) == callee) || macros.contains(&callee) || declared(&callee).is_some() {
            continue;
        }
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + hit[1].unwrap();
        let Some(end) = close_paren(clean, opening) else { continue };
        let Some(suffix) = re(r"\s*;").match_at(slice_from(clean, end), 0) else { continue };
        let text = slice(clean, opening + 1, end - 1);
        let args: Vec<Text> = split_args(text).iter().map(|&(a, b)| strip(slice(text, a, b)).to_vec()).collect();
        let mut types: Vec<Text> = vec![];
        for arg in &args {
            if let Some(decl) = declared(arg) {
                let path = block_path(&part, decl.start);
                let here = block_path(&part, start);
                if decl.start >= start || here[..path.len().min(here.len())] != path[..] {
                    break;
                }
                types.push(decl.type_(&part).to_vec());
            } else if fullmatch(&[&number], 0, arg).is_some() && suffix_re.search(arg, 0).is_none() && below_2_31(arg) {
                types.push(cs("int"));
            } else {
                break;
            }
        }
        if types.len() != args.len() || !(2..=8).contains(&args.len()) || !args.iter().any(|a| declared(a).is_some()) {
            continue;
        }
        if re("__repair_call_arg").search(clean, 0).is_some() {
            continue;
        }
        let prefix = slice(part.body(), 0, hit[0].unwrap());
        if prefix.iter().filter(|&&c| c == '(').count() != prefix.iter().filter(|&&c| c == ')').count() {
            continue;
        }
        let names: Vec<String> = (0..args.len()).map(|i| format!("__repair_call_arg{i}")).collect();
        let mut block = cs("{\n");
        for (t, n) in types.iter().zip(&names) {
            block.extend_from_slice(t);
            block.extend(cs(&format!(" {n};\n")));
        }
        for (n, a) in names.iter().zip(&args) {
            block.extend(cs(&format!("{n} = ")));
            block.extend_from_slice(a);
            block.extend(cs(";\n"));
        }
        block.extend_from_slice(&callee);
        block.extend(cs(&format!("({});\n}}", names.join(", "))));
        result.push(("staged_call_arguments".to_string(), edit(source, &[(start, end + suffix[1].unwrap(), block)])));
        if result.len() >= 3 {
            break;
        }
    }
    let _ = finditer;
    result
}

/// `int(arg, 0 if hex else 10) < 2**31` for a `NUMBER` without a `u`/`l` suffix.
fn below_2_31(arg: &[char]) -> bool {
    let hex = arg.len() >= 2 && arg[0] == '0' && (arg[1] == 'x' || arg[1] == 'X');
    let digits = if hex { &arg[2..] } else { arg };
    match u128::from_str_radix(&st(digits), if hex { 16 } else { 10 }) {
        Ok(v) => v < 1u128 << 31,
        Err(_) => false,
    }
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let branches = tails(source, name, header);
    let mut result = branches.clone();
    result.extend(staged(source, name, header));
    for (_, first) in &branches {
        for (_, second) in staged(first, name, header) {
            result.push(("combined_call_lifetimes".to_string(), second));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let (src, nm, hd) = match name {
        "call_lifetime_repairs.variants" | "call_lifetime_repairs.tails" | "call_lifetime_repairs.staged" => (text(a[0]), text(a[1]), text(a[2])),
        _ => return Some("ni".to_string()),
    };
    let r = match name {
        "call_lifetime_repairs.variants" => variants(&src, &nm, &hd),
        "call_lifetime_repairs.tails" => tails(&src, &nm, &hd),
        _ => staged(&src, &nm, &hd),
    };
    Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
}
