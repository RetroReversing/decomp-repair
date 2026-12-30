//! reassigned_local_inline.py: a local's first value, read only by the test right after it and assigned again, written into that test.
use super::csource::{blank, find, sl, unbraced_body};
use super::wave3_m_util::*;
use super::{cs, escape, rx};

const FAMILY: &str = "reassigned_local_inline";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: [&str; 18] = ["u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "char", "short", "int", "long", "unsigned", "signed", "f32", "f64", "float", "double"];

fn is_type(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    s == "void" || TYPES.contains(&s.as_str())
}

/// `_python_match(clean, open_at)`: the index where the `(`/`{` depth returns to 0, or -1.
pub fn pmatch(clean: &[char], open_at: usize) -> isize {
    let mut depth = 0i64;
    for i in open_at..clean.len() {
        if clean[i] == '(' || clean[i] == '{' { depth += 1; }
        if clean[i] == ')' || clean[i] == '}' { depth -= 1; }
        if depth == 0 { return i as isize; }
    }
    -1
}

fn rfind(t: &[char], ch: char, hi: usize) -> isize { rfind_ch(t, ch, 0, hi).map_or(-1, |x| x as isize) }

fn in_loop(clean: &[char], opening: usize, position: usize) -> bool {
    let mut stack = vec![];
    for i in opening..position {
        if clean[i] == '{' { stack.push(i); } else if clean[i] == '}' && !stack.is_empty() { stack.pop(); }
    }
    let for_while = rx(&[&cs(r"\b(?:for|while)\s*\(")], 0);
    let do_end = rx(&[&cs(r"\bdo$")], 0);
    let tail_re = rx(&[&cs(r"\s*while\s*\(\s*([^)]*?)\s*\)")], 0);
    for &brace in &stack {
        let m = rfind(clean, ';', brace).max(rfind(clean, '{', brace)).max(rfind(clean, '}', brace));
        let header = strip(&clean[(m + 1) as usize..brace]);
        if for_while.search(header, 0).is_some() { return true; }
        if do_end.search(header, 0).is_some() {
            let close = pmatch(clean, brace);
            let tail = if close > 0 { tail_re.match_at(&clean[(close + 1) as usize..], 0) } else { None };
            match tail {
                None => return true,
                Some(t) => if grp(&clean[(close + 1) as usize..], &t, 1).unwrap() != ['0'] { return true; },
            }
        }
    }
    let gotos = rx(&[&cs(&format!(r"\bgoto\s+({IDENT})\s*;"))], 0);
    let after = &clean[position..];
    let labels: Vec<Vec<char>> = gotos.find_all(after).iter().map(|c| grp(after, c, 1).unwrap().to_vec()).collect();
    let before = &clean[opening..position];
    labels.iter().any(|l| rx(&[&cs(r"(?<![\w.])"), l, &cs(r"\s*:(?!:)")], 0).search(before, 0).is_some())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return vec![] };
    if rx(&[&cs(r"\b(?:volatile|asm|__asm__)\b")], 0).search(&clean[start..end], 0).is_some() { return vec![]; }
    let Some(opening) = find_ch(&clean, '{', start, end) else { return vec![] };
    let ident_b = rx(&[&cs(&format!(r"\b{IDENT}\b"))], 0);
    let head = &clean[start..opening];
    let mut known: Vec<Vec<char>> = ident_b.find_all(head).iter().map(|c| head[c[0].unwrap()..c[1].unwrap()].to_vec()).collect();
    let decl = rx(&[&cs(&format!(r"\b(?:{})\s+\**\s*({IDENT})\s*[;=,\[]", [&TYPES[..], &["void"]].concat().join("|")))], 0);
    let body = &clean[opening..end];
    for c in decl.find_all(body) { known.push(grp(body, &c, 1).unwrap().to_vec()); }
    let hit_re = rx(&[&cs(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;{{}}=]+);"))], 0);
    let ident = rx(&[&cs(IDENT)], 0);
    let bad_value = rx(&[&cs(r"\w\s*\(|\[|->|&|\+\+|--|[^=!<>]=[^=]|(?<![\w)])\*")], 0);
    let cond_re = rx(&[&cs(r"\s*if\s*\(")], 0);
    let mut result: Vec<Vec<char>> = vec![];
    for hit in hit_re.find_all(body) {
        let var = grp(body, &hit, 1).unwrap();
        let value = strip(grp(body, &hit, 2).unwrap());
        let (hs, he) = span(&hit, 0);
        let (begin, stop) = (opening + hs, opening + he);
        if !known.iter().any(|k| k.as_slice() == var) || is_type(var) { continue; }
        let lastc = rstrip(&clean[opening..begin]).last().copied();
        if !matches!(lastc, Some('{') | Some(';') | Some('}')) { continue; }
        let mut names: Vec<Vec<char>> = vec![];
        for c in ident.find_all(value) {
            let n = value[c[0].unwrap()..c[1].unwrap()].to_vec();
            if !is_type(&n) && !names.contains(&n) { names.push(n); }
        }
        if names.is_empty() || names.iter().any(|n| n.as_slice() == var) || !names.iter().all(|n| known.contains(n)) || bad_value.search(value, 0).is_some() { continue; }
        let rest = &clean[stop..end];
        let condition = cond_re.match_at(rest, 0);
        let last: isize;
        if let Some(c) = &condition {
            last = pmatch(&clean, stop + c[1].unwrap() - 1);
        } else {
            let l = find_ch(&clean, ';', stop, clean.len());
            match l {
                None => continue,
                Some(l) => {
                    if clean[stop..l].iter().any(|&c| c == '{' || c == '}') { continue; }
                    last = l as isize;
                }
            }
        }
        if last < 0 { continue; }
        let last = last as usize;
        let var_s: String = var.iter().collect();
        let use_re = rx(&[&cs(r"(?<![\w.>])"), var, &cs(r"\b")], 0);
        if use_re.search(sl(&clean, stop, last), 0).is_none() { continue; }
        let piece = sl(&clean, stop, last + 1);
        let alts: Vec<String> = std::iter::once(escape(var)).chain(names.iter().map(|n| escape(n))).map(|e| e.iter().collect()).collect();
        let write = rx(&[&cs(&format!(r"(?<![\w.>])(?:{})\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|\+\+|--", alts.join("|")))], 0);
        if write.search(piece, 0).is_some() { continue; }
        let _ = var_s;
        let lim = &clean[..end];
        if let Some(after) = use_re.search_from(lim, last + 1, false) {
            let tail = &clean[after[1].unwrap()..];
            // an assignment that is an unbraced body may not run: what follows it still reads this value
            if rx(&[&cs(r"\s*=(?!=)")], 0).match_at(tail, 0).is_none() || unbraced_body(&clean, after[0].unwrap()) { continue; }
            // and the assignment has to be on every path from here: in this block, not under a later test or past a `}`
            let passed = &clean[last + 1..after[0].unwrap()];
            let mut depth = 0i64;
            let level = passed.iter().all(|&c| { depth += (c == '{') as i64 - (c == '}') as i64; depth >= 0 }) && depth == 0;
            // (with no read of it left after that assignment, which path ran it is all the same)
            let read_later = use_re.find_all(&clean[..end]).iter().any(|m| {
                m[0].unwrap() > after[0].unwrap() && rx(&[&cs(r"\s*=(?!=)")], 0).match_at(&clean[m[1].unwrap()..], 0).is_none()
            });
            if read_later && (!level || !matches!(passed.iter().rev().find(|c| !c.is_whitespace()), None | Some(';' | '{' | '}'))) { continue; }
        }
        if in_loop(&clean, opening, begin) { continue; }
        let inner = sl(source, stop, last + 1);
        let repl = join(&[&cs("("), value, &cs(")")]);
        let replaced = sub(&use_re, &repl, inner, 0);
        let lstripped: &[char] = &replaced[replaced.iter().position(|&c| c != ' ').unwrap_or(replaced.len())..];
        let text = join(&[&source[..begin], lstripped, &source[(last + 1).min(source.len())..]]);
        if text != source && !result.contains(&text) { result.push(text); }
    }
    result.truncate(LIMIT);
    result.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reassigned_local_inline.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conditional_assignment_leaves_the_value_read() {
        let run = |src: &str| variants(&cs(src), &cs("f")).len();
        let src = "void f(s32 b, s32 q) {\n    s32 a;\n    a = b + 3;\n    if (a < q)\n        g(1);\n    a = b;\n    h(a);\n}\n";
        // the condition, and `h(a)` after the second assignment
        assert_eq!(run(src), 2);
        assert_eq!(run(&src.replace("        g(1);\n    a = b;", "        a = b;")), 0);
    }
}
