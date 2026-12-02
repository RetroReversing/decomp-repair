//! Code the compiler's cross-jumping merged, written as the copies the source had.
//!
//! GCC 2.x's last jump pass (jump2, `-fcross-jumping` at -O2) merges identical instruction tails of two blocks that
//! reach the same place: one copy stays and the other block jumps into it. m2c and hand-written drafts then show the
//! code once, after a join or behind a `goto`, and compile it once, so the register allocator sees one set of pseudos
//! where the original had two (one per arm). An N64 asset loader (SN GCC 2.8.1, `-G0 -mips3 -O2`) needed both:
//!
//! ```text
//! if (c) { e.has = 1; } else { e.has = 0; }      if (c) { e.has = 1; e.mask = 0; }
//! e.mask = 0;                                ->  else { e.has = 0; e.mask = 0; }
//! ```
//!
//! (`cross_jump_join_tail`: 1180 -> 800, the target reused the arm's address registers after the merge) and
//!
//! ```text
//! if (a) { if (b) { x(); goto L; } }              if (a) { if (b) { x(); t1(); t2(); } }
//! else if (d) { y(); L: t1(); t2(); }        ->  else if (d) { y(); t1(); t2(); }
//! ```
//!
//! (`cross_jump_goto_tail`: 1240 -> 1180, the two block moves before the shared calls got different scratch
//! registers, so the source had two of them). Only control flow that stays the same is rewritten: the statements
//! copied after an `if`/`else` are plain assignments, and a `goto` is replaced only when it ends its block and every
//! block between it and its label is an arm of the same `if` chain, so both paths leave the chain at its end.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cross_jump_tail_copy",
    families: &["cross_jump_join_tail", "cross_jump_goto_tail"],
    needs: &["source", "name"],
    order: 167,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true, // also run on drafts that keep m2c's in-body `#define` aliases (copied lines never hold one)
    sdk: false,
};

const LIMIT: usize = 8;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Index of the brace matching the `{` at `open`, skipping string and character literals.
fn match_forward(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = open;
    while i < t.len() {
        match t[i] {
            '"' | '\'' => {
                let q = t[i];
                i += 1;
                while i < t.len() && t[i] != q {
                    if t[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Index of the `{` matching the `}` at `close` (literals are rare in these spans; braces in them are not expected).
fn match_backward(t: &[char], close: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = close as isize;
    while i >= 0 {
        match t[i as usize] {
            '}' => depth += 1,
            '{' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i as usize);
                }
            }
            _ => {}
        }
        i -= 1;
    }
    None
}

fn line_start(t: &[char], i: usize) -> usize {
    let mut j = i;
    while j > 0 && t[j - 1] != '\n' {
        j -= 1;
    }
    j
}

fn indent_of(t: &[char], i: usize) -> String {
    let s = line_start(t, i);
    t[s..].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

/// True when only spaces or tabs sit between the start of `i`'s line and `i`.
fn starts_line(t: &[char], i: usize) -> bool {
    t[line_start(t, i)..i].iter().all(|c| *c == ' ' || *c == '\t')
}

fn skip_ws_back(t: &[char], mut i: usize) -> usize {
    while i > 0 && t[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

fn word_before(t: &[char], end: usize) -> String {
    let e = skip_ws_back(t, end);
    let mut s = e;
    while s > 0 && is_ident(t[s - 1]) {
        s -= 1;
    }
    t[s..e].iter().collect()
}

/// A plain assignment statement on one line: `lhs = rhs;` (compound assignments too), no control flow.
fn plain_assignment(line: &str) -> bool {
    let s = line.trim();
    if !s.ends_with(';') || s.contains('{') || s.contains('}') || s.starts_with('#') {
        return false;
    }
    let first: String = s.chars().take_while(|c| is_ident(*c)).collect();
    if matches!(
        first.as_str(),
        "if" | "for" | "while" | "do" | "return" | "goto" | "case" | "default" | "break" | "continue" | "switch" | "else"
    ) {
        return false;
    }
    let b: Vec<char> = s.chars().collect();
    let mut depth = 0i32;
    for k in 0..b.len() {
        match b[k] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if k > 0 { b[k - 1] } else { ' ' };
                let next = if k + 1 < b.len() { b[k + 1] } else { ' ' };
                if next != '=' && !matches!(prev, '=' | '!' | '<' | '>') {
                    return k > 0;
                }
                if next == '=' {
                    return false;
                }
            }
            _ => {}
        }
    }
    false
}

/// `if (...) { A } else { B }` followed by one or two assignments: the assignments copied into the end of both arms.
fn join_tail(t: &[char], out: &mut Vec<(Vec<char>, Vec<char>)>) {
    let src: String = t.iter().collect();
    let mut from = 0;
    while let Some(off) = src[from..].find("else") {
        let at = from + off;
        from = at + 4;
        // Byte offsets equal char offsets only for ASCII; work on the char vector from here on.
        if !src.is_ascii() {
            return;
        }
        if at > 0 && is_ident(t[at - 1]) || at + 4 < t.len() && is_ident(t[at + 4]) {
            continue;
        }
        let tc = skip_ws_back(t, at);
        if tc == 0 || t[tc - 1] != '}' {
            continue;
        }
        let then_close = tc - 1;
        let mut eo = at + 4;
        while eo < t.len() && t[eo].is_whitespace() {
            eo += 1;
        }
        if eo >= t.len() || t[eo] != '{' {
            continue; // `else if`: only a final `else` closes the chain
        }
        let Some(else_close) = match_forward(t, eo) else { continue };
        let Some(then_open) = match_backward(t, then_close) else { continue };
        // The `if (...)` header before the then-block, not itself an `else if` (the chain's other arms would need it).
        let hdr_end = skip_ws_back(t, then_open);
        if hdr_end == 0 || t[hdr_end - 1] != ')' {
            continue;
        }
        let mut depth = 0i32;
        let mut k = hdr_end;
        let mut cond_open = None;
        while k > 0 {
            k -= 1;
            match t[k] {
                ')' => depth += 1,
                '(' => {
                    depth -= 1;
                    if depth == 0 {
                        cond_open = Some(k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(cond_open) = cond_open else { continue };
        if word_before(t, cond_open) != "if" {
            continue;
        }
        let if_at = skip_ws_back(t, cond_open) - 2;
        if word_before(t, if_at) == "else" {
            continue;
        }
        if !starts_line(t, then_close) || !starts_line(t, else_close) {
            continue;
        }
        // The following lines: one or two plain assignments.
        let mut stmts: Vec<(usize, usize)> = Vec::new(); // line start, line end (exclusive of '\n')
        let mut p = else_close + 1;
        if p >= t.len() || t[p] != '\n' {
            continue;
        }
        while stmts.len() < 2 {
            let ls = p + 1;
            if ls >= t.len() {
                break;
            }
            let mut le = ls;
            while le < t.len() && t[le] != '\n' {
                le += 1;
            }
            let line: String = t[ls..le].iter().collect();
            if !plain_assignment(&line) {
                break;
            }
            stmts.push((ls, le));
            p = le;
        }
        for n in 1..=stmts.len() {
            let take = &stmts[..n];
            let inner = format!("{}    ", indent_of(t, then_close));
            let body: String = take
                .iter()
                .map(|(s, e)| format!("{inner}{}\n", t[*s..*e].iter().collect::<String>().trim()))
                .collect();
            let then_ls = line_start(t, then_close);
            let else_ls = line_start(t, else_close);
            let cut_from = take[0].0;
            let cut_to = (take[n - 1].1 + 1).min(t.len());
            let mut next = String::new();
            next.extend(&t[..then_ls]);
            next.push_str(&body);
            next.extend(&t[then_ls..else_ls]);
            next.push_str(&body);
            next.extend(&t[else_ls..cut_from]);
            next.extend(&t[cut_to..]);
            if next != src {
                out.push((cs("cross_jump_join_tail"), cs(&next)));
            }
            if out.len() >= LIMIT {
                return;
            }
        }
    }
}

/// `goto L;` ending a block whose path leaves the same `if` chain that `L:`'s block ends: the labelled tail copied
/// in place of the `goto`, and the label dropped.
fn goto_tail(t: &[char], out: &mut Vec<(Vec<char>, Vec<char>)>) {
    let src: String = t.iter().collect();
    if !src.is_ascii() || !src.contains("goto ") {
        return;
    }
    let before = out.len();
    let mut from = 0;
    while let Some(off) = src[from..].find("goto ") {
        let g = from + off;
        from = g + 5;
        if g > 0 && is_ident(t[g - 1]) {
            continue;
        }
        let name: String = t[g + 5..].iter().take_while(|c| is_ident(**c)).collect();
        if name.is_empty() {
            continue;
        }
        let semi = g + 5 + name.len();
        if semi >= t.len() || t[semi] != ';' {
            continue;
        }
        if src.matches(&format!("goto {name};")).count() != 1 {
            continue;
        }
        let label = format!("{name}:");
        let mut found = None;
        let mut s = 0;
        while let Some(o) = src[s..].find(&label) {
            let at = s + o;
            s = at + label.len();
            if starts_line(t, at) && (at + label.len() >= t.len() || t[at + label.len()] != ':') {
                found = Some(at);
                break;
            }
        }
        let Some(lab) = found else { continue };
        if lab < g {
            continue;
        }
        // The goto ends its block: only closers and `else [if (...)] {` headers until the label's block opens,
        // and that block's statements before the label hold no braces (no nested control flow skipped over).
        let mut k = semi + 1;
        let mut closers = 0;
        let mut chain_ok = false;
        loop {
            while k < lab && t[k].is_whitespace() {
                k += 1;
            }
            if k < lab && t[k] == '}' {
                closers += 1;
                k += 1;
                continue;
            }
            break;
        }
        if closers == 0 {
            continue;
        }
        let rest: String = t[k..lab].iter().collect();
        if let Some(r) = rest.strip_prefix("else") {
            let r = r.trim_start();
            let body = if let Some(r2) = r.strip_prefix("if") {
                // skip the balanced condition
                let rc: Vec<char> = r2.trim_start().chars().collect();
                if rc.first() != Some(&'(') {
                    continue;
                }
                let mut d = 0;
                let mut e = 0;
                for (i, c) in rc.iter().enumerate() {
                    if *c == '(' {
                        d += 1;
                    } else if *c == ')' {
                        d -= 1;
                        if d == 0 {
                            e = i + 1;
                            break;
                        }
                    }
                }
                rc[e..].iter().collect::<String>()
            } else {
                r.to_string()
            };
            let body = body.trim_start();
            if let Some(b) = body.strip_prefix('{') {
                chain_ok = !b.contains('{') && !b.contains('}');
            }
        }
        if !chain_ok {
            continue;
        }
        // The label's block: from the label to the `}` that closes it, and nothing chained after that.
        let mut depth = 0i32;
        let mut bc = None;
        let mut i = lab + label.len();
        while i < t.len() {
            match t[i] {
                '{' => depth += 1,
                '}' => {
                    if depth == 0 {
                        bc = Some(i);
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            i += 1;
        }
        let Some(bc) = bc else { continue };
        let mut a = bc + 1;
        while a < t.len() && t[a].is_whitespace() {
            a += 1;
        }
        if src[a..].starts_with("else") {
            continue;
        }
        let tail_start = lab + label.len();
        let tail_end = line_start(t, bc);
        let tail: String = t[tail_start..tail_end].iter().collect();
        let lines: Vec<&str> = tail.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
        if lines.is_empty()
            || lines.iter().any(|l| l.starts_with('#') || l.contains("goto ") || (l.ends_with(':') && !l.contains(' ')))
        {
            continue;
        }
        let ind = indent_of(t, g);
        let copy: String = lines.iter().enumerate().map(|(n, l)| {
            if n == 0 { format!("{l}\n") } else { format!("{ind}{l}\n") }
        }).collect();
        let copy = copy.trim_end_matches('\n').to_string();
        // Drop the label: its own line when it stands alone, else just the `L:` text.
        let lab_ls = line_start(t, lab);
        let mut lab_le = tail_start;
        while lab_le < t.len() && (t[lab_le] == ' ' || t[lab_le] == '\t') {
            lab_le += 1;
        }
        let (cut_a, cut_b) = if lab_le < t.len() && t[lab_le] == '\n' { (lab_ls, lab_le + 1) } else { (lab, lab_le) };
        let mut next = String::new();
        next.extend(&t[..g]);
        next.push_str(&copy);
        next.extend(&t[semi + 1..cut_a]);
        next.extend(&t[cut_b..]);
        if next != src {
            out.push((cs("cross_jump_goto_tail"), cs(&next)));
            // With the join gone, a local that only ever held one address for the copied tail is that address
            // written at each use (two arms set `p = (u8 *)&buf;` before the shared calls `f(p)`; the target kept
            // the address in a register of its own per arm).
            for v in tail_locals(&lines) {
                if let Some(inlined) = inline_constant_local(&next, &v) {
                    out.push((cs("cross_jump_goto_tail"), cs(&inlined)));
                }
            }
        }
        if out.len() - before >= LIMIT {
            return;
        }
    }
}

/// Identifiers passed in the copied tail lines (call arguments), in order, without repeats.
fn tail_locals(lines: &[&str]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for l in lines {
        let Some(open) = l.find('(') else { continue };
        for arg in l[open + 1..].trim_end_matches(';').trim_end_matches(')').split(',') {
            let a = arg.trim();
            if !a.is_empty() && a.chars().all(is_ident) && !a.chars().next().unwrap().is_ascii_digit() && !seen.iter().any(|x| x == a) {
                seen.push(a.to_string());
            }
        }
    }
    seen
}

/// `v` replaced by the one address expression every assignment gives it, its assignments dropped; None when `v` is
/// assigned anything else, written through `++`/`+=`, has its address taken, or the expression is not a plain address.
fn inline_constant_local(src: &str, v: &str) -> Option<String> {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let mut value: Option<String> = None;
    let mut drop = Vec::new();
    let mut decl = None;
    let word = |l: &str| -> bool {
        let b: Vec<char> = l.chars().collect();
        let w: Vec<char> = v.chars().collect();
        (0..b.len()).any(|i| {
            b[i..].starts_with(&w)
                && (i == 0 || !is_ident(b[i - 1]))
                && (i + w.len() >= b.len() || !is_ident(b[i + w.len()]))
        })
    };
    for (n, l) in lines.iter().enumerate() {
        if !word(l) {
            continue;
        }
        let s = l.trim();
        if let Some(rest) = s.strip_prefix(v).map(str::trim_start) {
            if let Some(e) = rest.strip_prefix('=').filter(|r| !r.starts_with('=')) {
                let e = e.trim().strip_suffix(';')?.trim().to_string();
                if !e.contains('&') || !e.chars().all(|c| is_ident(c) || " *()&".contains(c)) {
                    return None;
                }
                if value.as_ref().is_some_and(|x| *x != e) {
                    return None;
                }
                value = Some(e);
                drop.push(n);
                continue;
            }
            if !rest.starts_with(')') && !rest.starts_with(',') {
                return None; // `v += ...`, `v++`, `v[...] = ...` and the like
            }
        }
        let decl_like = s.ends_with(&format!("{v};")) && s.split_whitespace().next().is_some_and(|w| w.chars().all(is_ident))
            && !s.contains('=') && !s.contains('(');
        if decl_like {
            decl = Some(n);
            continue;
        }
        if s.contains(&format!("&{v}")) || s.contains(&format!("{v}++")) || s.contains(&format!("++{v}")) {
            return None;
        }
    }
    let value = value?;
    let mut out = String::new();
    for (n, l) in lines.iter().enumerate() {
        if drop.contains(&n) || Some(n) == decl {
            continue;
        }
        if word(l) {
            let b: Vec<char> = l.chars().collect();
            let w: Vec<char> = v.chars().collect();
            let mut i = 0;
            while i < b.len() {
                if b[i..].starts_with(&w)
                    && (i == 0 || !is_ident(b[i - 1]))
                    && (i + w.len() >= b.len() || !is_ident(b[i + w.len()]))
                {
                    out.push_str(&value);
                    i += w.len();
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
        } else {
            out.push_str(l);
        }
    }
    Some(out)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = Vec::new();
    join_tail(source, &mut out);
    goto_tail(source, &mut out);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cross_jump_tail_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(f, t)| (f.iter().collect(), t.iter().collect()))
            .collect()
    }

    #[test]
    fn join_tail_is_copied_into_both_arms() {
        let src = "void f(void) {\n    if (c != 0) {\n        e[n].has = 1;\n    } else {\n        e[n].has = 0;\n    }\n    e[n].mask = 0;\n    g();\n}\n";
        let res = run(src);
        let hit: Vec<_> = res.iter().filter(|(f, _)| f == "cross_jump_join_tail").collect();
        assert_eq!(hit.len(), 1, "{res:?}");
        assert_eq!(
            hit[0].1,
            "void f(void) {\n    if (c != 0) {\n        e[n].has = 1;\n        e[n].mask = 0;\n    } else {\n        e[n].has = 0;\n        e[n].mask = 0;\n    }\n    g();\n}\n"
        );
    }

    #[test]
    fn calls_and_else_if_chains_are_left_alone() {
        assert!(run("void f(void) {\n    if (c) {\n        a = 1;\n    } else {\n        a = 2;\n    }\n    g();\n}\n").is_empty());
        let chain = "void f(void) {\n    if (c) {\n        a = 1;\n    } else if (d) {\n        a = 2;\n    } else {\n        a = 3;\n    }\n    b = 0;\n}\n";
        assert!(run(chain).iter().all(|(f, _)| f != "cross_jump_join_tail"));
    }

    #[test]
    fn goto_tail_is_copied_and_label_dropped() {
        let src = "void f(void) {\n    if (a == 4) {\n        if (w > 64) {\n            x();\n            goto L;\n        }\n    } else if (a == 8) {\n        y();\nL:\n        t1(p);\n        t2(p);\n    }\n    z();\n}\n";
        let res = run(src);
        let hit: Vec<_> = res.iter().filter(|(f, _)| f == "cross_jump_goto_tail").collect();
        assert_eq!(hit.len(), 1, "{res:?}");
        assert_eq!(
            hit[0].1,
            "void f(void) {\n    if (a == 4) {\n        if (w > 64) {\n            x();\n            t1(p);\n            t2(p);\n        }\n    } else if (a == 8) {\n        y();\n        t1(p);\n        t2(p);\n    }\n    z();\n}\n"
        );
    }

    #[test]
    fn goto_tail_also_inlines_its_one_address_local() {
        let src = "void f(void) {\n    u8 *p;\n    if (a == 4) {\n        if (w > 64) {\n            p = (u8 *)&buf;\n            x();\n            goto L;\n        }\n    } else if (a == 8) {\n        p = (u8 *)&buf;\n        y();\nL:\n        t1(p, q);\n    }\n}\n";
        let res = run(src);
        assert!(res.iter().any(|(f, t)| f == "cross_jump_goto_tail" && !t.contains("p = ") && t.matches("t1((u8 *)&buf, q);").count() == 2), "{res:?}");
    }

    #[test]
    fn goto_out_of_a_loop_is_left_alone() {
        let src = "void f(void) {\n    while (a) {\n        if (b) goto L;\n        c();\n    }\n    d();\nL:\n    e();\n}\n";
        assert!(run(src).iter().all(|(f, _)| f != "cross_jump_goto_tail"));
    }
}
