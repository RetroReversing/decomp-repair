//! loop_counter_block_scope.py: a loop's counter that the function reuses elsewhere, given a fresh counter of its own in a
//! block around the loop. `assigned_first` hands back (`None`) only where `c_scan.enclosing_block` would raise (never for
//! a position inside the text); everything else is complete.
use super::c_scan::{close as c_close, enclosing_block};
use super::integer_repair_support::{edit, view, IDENT};
use super::loop_role_rename::loops;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::{strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "loop_counter_block_scope";
const LIMIT: usize = 12;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn rfind_before(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

/// `_assignment_end(text, at)`.
fn assignment_end(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for p in at..text.len() {
        let c = text[p];
        if !"()[];,".contains(c) {
            continue;
        }
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            if depth == 0 {
                return Some(p);
            }
            depth -= 1;
        } else if depth == 0 {
            return Some(p);
        }
    }
    None
}

/// `assigned_first(text, var)`.
pub fn assigned_first(text: &[char], var: &[char]) -> Option<bool> {
    let v = esc(var);
    let Some(mention) = re(&format!(r"\b{v}\b")).search(text, 0) else { return Some(true) };
    let m0 = mention[0].unwrap();
    let Some(assign) = re(&format!(r"{v}\s*=(?!=)")).match_at(text, m0) else { return Some(false) };
    let a1 = assign[1].unwrap();
    let before = slice(text, 0, m0);
    let head = rfind_before(before, ';', before.len()).max(rfind_before(before, '{', before.len())).max(rfind_before(before, '}', before.len()));
    if re(r"&&|\|\||\?").search(slice(before, (head + 1) as usize, before.len()), 0).is_some() {
        return Some(false);
    }
    let end = assignment_end(text, a1);
    match end {
        None => return Some(false),
        Some(e) => {
            if re(&format!(r"\b{v}\b")).search(slice(text, a1, e), 0).is_some() {
                return Some(false);
            }
        }
    }
    let end = end.unwrap();
    let (mut outer, mut block) = (-1isize, enclosing_block(text, m0 as isize, 0)?);
    while block >= 0 {
        outer = block;
        block = enclosing_block(text, block, 0)?;
    }
    let close = if outer >= 0 { c_close(text, outer, &['{'], &['}'])? } else { text.len() as isize };
    if close < 0 {
        return Some(false);
    }
    let close = close as usize;
    let label = re(r"\bcase\b[^:;{}]*:|\bdefault\s*:");
    for l in finditer(&label, text, end, close) {
        if !assigned_first(&text[l[1].unwrap()..], var)? {
            return Some(false);
        }
    }
    Some(outer < 0 || assigned_first(&text[(close + 1).min(text.len())..], var)?)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let body = slice(clean, lo, hi);
    if re(r"\bvolatile\b").search(body, 0).is_some() {
        return Some(vec![]);
    }
    // Forward jumps that stay outside the new block are no obstacle: (the `goto`, past its label's colon).
    let mut jumps: Vec<(usize, usize)> = vec![];
    for g in finditer(&re(r"\bgoto\b\s*([A-Za-z_]\w*)?"), clean, lo, hi) {
        let at = g[0].unwrap();
        if g[2].is_none() {
            return Some(vec![]);
        }
        let label = esc(group(clean, &g, 1));
        let Some(l) = finditer(&re(&format!(r"(?<![\w?.>])(?<!case )\b{label}\s*:(?!:)")), clean, lo, hi).first().map(|m| m[1].unwrap()) else {
            return Some(vec![]);
        };
        if l < at {
            return Some(vec![]);
        }
        jumps.push((at, l));
    }
    let mut macro_names: Vec<Text> = vec![];
    for m in re_m(r"^\s*#\s*define\s+\w+\(([^\n]*(?:\\\n[^\n]*)*)").find_all(source) {
        let t = group(source, &m, 1);
        for w in re(r"[A-Za-z_]\w*").find_all(t) {
            let w = group(t, &w, 0).to_vec();
            if !macro_names.contains(&w) {
                macro_names.push(w);
            }
        }
    }
    let ty = r"(?:unsigned\s+(?:int|short|char|long)|signed\s+(?:int|short|char)|s32|u32|s16|u16|s8|u8|int|long|short)";
    let decl_re = re_m(&format!(r"^[ \t]*({ty})[ \t]+([A-Za-z_]\w*)[ \t]*;"));
    let mut declared: Vec<(Text, Option<Text>)> = vec![];
    for d in finditer(&decl_re, clean, lo, hi) {
        let before = slice(clean, lo, d[0].unwrap());
        if before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count() {
            let n = group(clean, &d, 2).to_vec();
            if let Some(e) = declared.iter_mut().find(|(k, _)| *k == n) {
                e.1 = None;
            } else {
                declared.push((n, Some(sub(&re(r"\s+"), &cs(" "), group(clean, &d, 1), 0))));
            }
        }
    }
    let mut taken: Vec<Text> = vec![];
    for w in re(r"[A-Za-z_]\w*").find_all(source) {
        taken.push(group(source, &w, 0).to_vec());
    }
    let all_loops = loops(clean, lo, hi);
    let for_re = re(r"\bfor\s*\(\s*([A-Za-z_]\w*)\s*=(?!=)");
    let mut out: Vec<(String, Text)> = vec![];
    for &(start, _, end) in &all_loops {
        let Some(header) = for_re.match_at(clean, start) else { continue };
        let var = group(clean, &header, 1).to_vec();
        let kind = match declared.iter().find(|(k, _)| *k == var) {
            Some((_, Some(k))) if !k.is_empty() => k.clone(),
            _ => continue,
        };
        let v = esc(&var);
        if macro_names.contains(&var) || re(&format!(r"(?&)\s*{v}\b")).search(body, 0).is_some() {
            continue;
        }
        let mut outside = slice(clean, lo, start).to_vec();
        outside.extend_from_slice(slice(clean, end, hi));
        if re(&format!(r"\b{v}\b")).find_all(&outside).len() < 2 {
            continue;
        }
        let later = slice(clean, end, hi);
        // Where the scope ends: just after the loop, or, when the loop's last value is read after it (a search loop
        // and its `if (i == 16)`), at the end of the block around the loop, so long as nothing after that block reads
        // what the loop left and no `case` label enters between (#9097: a save-file scan of an N64 game, the third of
        // three loops sharing `i`, 100 -> 0 with its own counter scoped that way).
        let mut stop = end;
        if re(&format!(r"\b{v}\b")).search(later, 0).is_some() && !assigned_first(later, &var)? {
            let Some(opening) = enclosing_block(clean, start as isize, lo as isize - 1) else { continue };
            // Only a block inside the body: at the body's own level the scope would be the rest of the function.
            if opening < lo as isize {
                continue;
            }
            let Some(close) = c_close(clean, opening, &['{'], &['}']) else { continue };
            let close = close.max(0) as usize;
            if close <= end || close > hi {
                continue;
            }
            let after = slice(clean, (close + 1).min(hi), hi);
            let entered = re(r"\bcase\b[^:;{}]*:|\bdefault\s*:").search(slice(clean, end, close), 0).is_some();
            if entered || (close < hi && re(&format!(r"\b{v}\b")).search(after, 0).is_some() && !assigned_first(after, &var)?) {
                continue;
            }
            stop = start + rstrip(slice(clean, start, close)).len();
        }
        let inside = |at: usize| start <= at && at < stop;
        // a jump from past the block may skip the assignment the linear reading of `later` counted on
        if jumps.iter().any(|&(at, l)| inside(at) || inside(l - 1) || (at >= stop && !matches!(assigned_first(slice(clean, l, hi), &var), Some(true)))) {
            continue;
        }
        let mut blocked = false;
        for &(s, b, e) in &all_loops {
            if s < start && end <= e && !assigned_first(slice(clean, b + 1, e), &var)? {
                blocked = true;
                break;
            }
        }
        if blocked {
            continue;
        }
        let mut n = 1;
        let fresh = loop {
            let cand = format!("{}_{}", st(&var), n);
            if !taken.contains(&cs(&cand)) {
                break cs(&cand);
            }
            n += 1;
        };
        let line = (rfind_before(source, '\n', start) + 1) as usize;
        let lead = slice(source, line, start);
        if !strip(lead).is_empty() {
            continue;
        }
        let indent: Text = lead.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let word = re(&format!(r"\b{v}\b"));
        let lp = sub(&word, &fresh, slice(source, start, stop), 0);
        let mut loop_text: Text = vec![];
        for c in lp {
            loop_text.push(c);
            if c == '\n' {
                loop_text.extend(cs("    "));
            }
        }
        let mut wrapped = cs("{\n");
        wrapped.extend_from_slice(&indent);
        wrapped.extend(cs("    "));
        wrapped.extend_from_slice(&kind);
        wrapped.push(' ');
        wrapped.extend_from_slice(&fresh);
        wrapped.extend(cs(";\n"));
        wrapped.extend_from_slice(&indent);
        wrapped.extend(cs("    "));
        wrapped.extend_from_slice(&loop_text);
        wrapped.push('\n');
        wrapped.extend_from_slice(&indent);
        wrapped.push('}');
        let edits: Vec<Edit> = vec![(start, stop, wrapped)];
        let text = edit(source, &edits);
        if text != source && out.iter().all(|(_, t)| text != *t) {
            out.push((FAMILY.to_string(), text));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    let _ = (rstrip, span, IDENT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_counter_block_scope.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        "loop_counter_block_scope.assigned_first" => Some(match assigned_first(&text(a[0]), &text(a[1])) {
            Some(r) => b(r),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SEARCH: &str = "s32 f(void) {\n    s32 i;\n\n    for (i = 0; i < 16; i++) {\n        a[i] = 0;\n    }\n    for (k = 0; k < 9; k++) {\n        for (i = 0; i < 16; i++) {\n            if (a[i] == k) {\n                break;\n            }\n        }\n        if (i == 16) {\n            break;\n        }\n    }\n    return 0;\n}\n";

    #[test]
    fn a_search_loop_read_after_it_is_scoped_to_the_end_of_its_block() {
        let want = "s32 f(void) {\n    s32 i;\n\n    for (i = 0; i < 16; i++) {\n        a[i] = 0;\n    }\n    for (k = 0; k < 9; k++) {\n        {\n            s32 i_1;\n            for (i_1 = 0; i_1 < 16; i_1++) {\n                if (a[i_1] == k) {\n                    break;\n                }\n            }\n            if (i_1 == 16) {\n                break;\n            }\n        }\n    }\n    return 0;\n}\n";
        let got = run(SEARCH);
        assert!(got.iter().any(|t| t == want), "{got:#?}");
    }

    #[test]
    fn a_forward_goto_clear_of_the_block_does_not_stop_the_scope() {
        let src = "void f(s32 n) {\n    s32 k;\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        for (k = 0; k < 3; k++) {\n            out[k] = 0;\n        }\n    }\n    for (k = 0; k < 2; k++) {\n        if (a[k]) {\n            goto miss;\n        }\n    }\n    n = i;\nmiss:;\n}\n";
        let got = run(src);
        assert!(got.iter().any(|t| t.contains("s32 k_1;\n            for (k_1 = 0; k_1 < 3; k_1++)")), "{got:#?}");
        // the loop with the `goto` in it is left alone, and so is everything when a jump goes backwards
        assert!(got.iter().all(|t| !t.contains("if (a[k_1])")), "{got:#?}");
        assert!(run(&src.replace("    n = i;\n", "    if (n) {\n        goto back;\n    }\n").replace("    for (i = 0;", "back:\n    for (i = 0;")).is_empty());
    }

    #[test]
    fn a_counter_read_after_the_block_or_entered_by_a_case_keeps_its_name() {
        // read after the outer loop: the block would end before that read
        let after = SEARCH.replace("    return 0;", "    return i;");
        assert!(run(&after).iter().all(|t| !t.contains("if (i_1 == 16)")), "{:#?}", run(&after));
        // a `case` between the loop and the read enters with another value
        let entered = "s32 f(s32 c) {\n    s32 i;\n\n    for (i = 0; i < 4; i++) {\n        a[i] = 0;\n    }\n    switch (c) {\n    case 0:\n        for (i = 0; i < 16; i++) {\n            g(i);\n        }\n    case 1:\n        h(i);\n    }\n    return 0;\n}\n";
        assert!(run(entered).iter().all(|t| !t.contains("h(i_1)")), "{:#?}", run(entered));
    }
}
