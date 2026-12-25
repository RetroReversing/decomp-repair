//! Rust-only repair: short jump tails (`{ S1; S2; ...; goto L; }`) that m2c or a rewrite wrote in place, moved out to
//! labels placed after a later `if` arm of the function, each in-place copy becoming a `goto` to its label.
//!
//! The compiler lays basic blocks in the order the source writes them, and a block reached only by a `goto` sits where
//! its label is. When the target puts several such tails together after another arm (a string scan that writes a
//! two-letter suffix in three arms of a mode test, SN64 GCC 2.8.1 `-O2`), writing them where they are reached puts
//! their code inside each scan's loop body and changes the layout, the branch polarities and the registers. Writing
//! them as labels after the arm the target lays them behind (with a `goto L;` closing that arm first, so it still
//! falls out the same way) gave the target's layout: 1010 -> 0 on a 586-instruction level loader. One child per
//! (group of tails sharing their `goto` target, host arm); all tails of a group move together, in source order.
//!
//! The jump that closes the host arm goes where falling out of it went: `goto L;` only when the `if` chain is
//! followed by `L`, `continue;` when nothing follows it in a loop's body, else no child for that host. Writing
//! `goto L;` regardless made an arm of a state loop leave the loop (a different program that still scored better).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_goto_tail_outline",
    families: &["arm_goto_tail_outline"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_goto_tail_outline";
const MAX_CHILDREN: usize = 40;
const MAX_TAIL: usize = 600;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn close_of(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().skip(open) {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn open_paren_of(clean: &[char], close: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = close as i64;
    while i >= 0 {
        match clean[i as usize] {
            ')' => depth += 1,
            '(' => {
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

fn back_ws(clean: &[char], mut k: usize) -> usize {
    while k > 0 && clean[k - 1].is_whitespace() {
        k -= 1;
    }
    k
}

/// Whether the `{` at `open` opens an `if (...)` arm or an `else` arm.
fn arm_open(clean: &[char], open: usize) -> bool {
    let k = back_ws(clean, open);
    if k >= 4 && s(&clean[k - 4..k]) == "else" && (k == 4 || !is_word(clean[k - 5])) {
        return true;
    }
    if k == 0 || clean[k - 1] != ')' {
        return false;
    }
    let Some(p) = open_paren_of(clean, k - 1) else { return false };
    let j = back_ws(clean, p);
    j >= 2 && s(&clean[j - 2..j]) == "if" && (j == 2 || !is_word(clean[j - 3]))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn line_indent(text: &[char], at: usize) -> String {
    let mut st = at;
    while st > 0 && text[st - 1] != '\n' {
        st -= 1;
    }
    text[st..].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

/// The statements of a brace-free block (split on `;`), or None when one is not a plain statement.
fn plain_statements(inner: &str) -> Option<Vec<String>> {
    let parts: Vec<String> = inner.split(';').map(|p| p.trim().to_string()).collect();
    let (last, body) = parts.split_last()?;
    if !last.is_empty() {
        return None;
    }
    let decl = super::pattern_repairs::re(
        r"^(?:const\s+|volatile\s+|unsigned\s+|signed\s+)*(?:[us](?:8|16|32|64)|f32|f64|int|char|short|long|float|double|void)\b",
    );
    let mut out = vec![];
    for p in body {
        if p.is_empty() || p.contains('{') || p.contains('}') {
            return None;
        }
        let first = p.split(|c: char| !is_word(c)).next().unwrap_or("");
        if matches!(first, "return" | "break" | "continue" | "case" | "default" | "if" | "while" | "for" | "do" | "switch") {
            return None;
        }
        let pc = cs(p);
        if decl.match_at(&pc, 0).is_some() || super::pattern_repairs::re(r"^\w+\s*:(?!:)").match_at(&pc, 0).is_some() {
            return None;
        }
        out.push(p.clone());
    }
    Some(out)
}

/// Where control goes on falling out of the arm whose `}` is at `close`, as the jump that says so: `goto target;`
/// when the whole `if` chain is followed by the target, `continue;` when it ends a loop's body. None otherwise.
fn falls_to(clean: &[char], lo: usize, hi: usize, close: usize, target: &str) -> Option<String> {
    let word_at = |i: usize, w: &str| {
        let n = w.len();
        i + n <= hi && s(&clean[i..i + n]) == w && (i + n == hi || !is_word(clean[i + n]))
    };
    let skip = |mut i: usize| {
        while i < hi && clean[i].is_whitespace() {
            i += 1;
        }
        i
    };
    let mut i = skip(close + 1);
    loop {
        // the rest of the chain: `else if (..) {..}` and `else {..}`
        while i < hi && word_at(i, "else") {
            let mut j = skip(i + 4);
            if word_at(j, "if") {
                j = skip(j + 2);
                let mut depth = 0i64;
                while j < hi {
                    match clean[j] {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                    if depth == 0 {
                        break;
                    }
                }
                j = skip(j);
            }
            if j >= hi || clean[j] != '{' {
                return None;
            }
            i = skip(close_of(clean, j)? + 1);
        }
        if i >= hi {
            return None;
        }
        if clean[i] != '}' {
            let rest: String = clean[i..hi].iter().collect();
            let label = super::pattern_repairs::re(&format!(r"^{target}\s*:(?!:)"));
            let jump = super::pattern_repairs::re(&format!(r"^goto\s+{target}\s*;"));
            let there = label.match_at(&cs(&rest), 0).is_some() || jump.match_at(&cs(&rest), 0).is_some();
            return there.then(|| format!("goto {target};"));
        }
        // the end of the block around the chain: what follows depends on what opened it
        let mut depth = 0i64;
        let mut open = i;
        loop {
            match clean[open] {
                '}' => depth += 1,
                '{' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                break;
            }
            if open <= lo {
                return None;
            }
            open -= 1;
        }
        let k = back_ws(clean, open);
        let ends_with_word = |end: usize, w: &str| {
            let n = w.len();
            end >= n && s(&clean[end - n..end]) == w && (end == n || !is_word(clean[end - n - 1]))
        };
        if ends_with_word(k, "do") {
            return Some("continue;".to_string());
        }
        if k > 0 && clean[k - 1] == ')' {
            let head = back_ws(clean, open_paren_of(clean, k - 1)?);
            if ends_with_word(head, "for") || ends_with_word(head, "while") {
                return Some("continue;".to_string());
            }
            if ends_with_word(head, "switch") {
                return None;
            }
        }
        i = skip(i + 1);
    }
}

struct Tail {
    open: usize,
    close: usize,
    target: String,
    lines: Vec<String>,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1).min(clean.len()));
    let mut tails: Vec<Tail> = vec![];
    let mut hosts: Vec<usize> = vec![];
    for open in lo..hi {
        if clean[open] != '{' || !arm_open(clean, open) {
            continue;
        }
        let Some(close) = close_of(clean, open) else { continue };
        if close >= hi {
            continue;
        }
        let after = clean[close + 1..hi].iter().collect::<String>();
        if after.trim_start().starts_with("else") && !after.trim_start()[4..].starts_with(|c: char| is_word(c)) {
            hosts.push(close);
        }
        let inner = s(&clean[open + 1..close]);
        if inner.len() > MAX_TAIL || inner.contains('{') {
            continue;
        }
        let Some(stmts) = plain_statements(&inner) else { continue };
        if stmts.len() < 3 {
            continue;
        }
        let last = stmts.last().unwrap();
        let Some(target) = last.strip_prefix("goto").map(|t| t.trim().to_string()) else { continue };
        if target.is_empty() || !target.chars().all(is_word) || stmts[..stmts.len() - 1].iter().any(|t| t.starts_with("goto")) {
            continue;
        }
        // the source's own spelling of each statement (comments are blank in `clean`)
        let raw = s(&source[open + 1..close]);
        let lines: Vec<String> = raw.split(';').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
        if lines.len() != stmts.len() {
            continue;
        }
        tails.push(Tail { open, close, target, lines });
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut targets: Vec<String> = tails.iter().map(|t| t.target.clone()).collect();
    targets.dedup();
    let mut seen = std::collections::HashSet::new();
    for target in targets {
        if !seen.insert(target.clone()) {
            continue;
        }
        let all: Vec<&Tail> = tails.iter().filter(|t| t.target == target).collect();
        if all.len() < 2 {
            continue;
        }
        // every run of two or more consecutive tails, hosted by an arm that ends between its first and last tail
        // (the target lays them behind a sibling arm of their chain); the whole group also behind the arms after it
        let mut plans: Vec<(Vec<&Tail>, usize)> = vec![];
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                for &h in hosts.iter().filter(|&&h| h > all[i].close && h < all[j].open) {
                    plans.push((all[i..=j].to_vec(), h));
                }
            }
        }
        for &h in hosts.iter().filter(|&&h| h > all[all.len() - 1].close).take(4) {
            plans.push((all.clone(), h));
        }
        let mut used = 0usize;
        for (group, host) in plans {
            if used >= MAX_CHILDREN {
                break;
            }
            // a host inside one of the tails would move code into itself
            if group.iter().any(|t| t.open < host && host <= t.close) {
                continue;
            }
            // close the host arm with a jump to where it went unless it already ends in a jump
            let body_end = back_ws(clean, host);
            let before = s(&clean[..body_end]);
            let last_stmt = before.rsplit(|c| c == ';' || c == '{' || c == '}').nth(1).unwrap_or("").trim().to_string();
            let ends_in_jump = before.ends_with(';')
                && ["goto", "return", "break", "continue"].iter().any(|k| last_stmt.starts_with(k));
            let way_out = if ends_in_jump { None } else { falls_to(clean, lo, hi, host, &target) };
            if !ends_in_jump && way_out.is_none() {
                continue;
            }
            let indent = line_indent(source, host);
            let inner_indent = format!("{indent}    ");
            let mut labels = vec![];
            let mut n = 0usize;
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            for t in &group {
                let label = loop {
                    let candidate = format!("arm_tail_{n}");
                    n += 1;
                    if !s(clean).contains(&candidate) {
                        break candidate;
                    }
                };
                edits.push((t.open + 1, t.close, cs(&format!(" goto {label}; "))));
                labels.push((label, t));
            }
            let mut text = String::new();
            if let Some(jump) = &way_out {
                text.push_str(&format!("{inner_indent}{jump}\n"));
            }
            for (label, t) in labels.iter() {
                text.push_str(&format!("{label}:\n"));
                for l in &t.lines {
                    text.push_str(&format!("{inner_indent}{l};\n"));
                }
            }
            let line_start = (0..host).rev().find(|&i| source[i] == '\n').map(|i| i + 1).unwrap_or(host);
            if s(&source[line_start..host]).trim().is_empty() {
                edits.push((line_start, line_start, cs(&text)));
            } else {
                edits.push((host, host, cs(&format!("\n{text}{indent}"))));
            }
            out.push((cs(FAMILY), edit(source, &edits)));
            used += 1;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_goto_tail_outline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(u8 *p, s32 a, s32 b) {\n    u8 c;\n    if (a != 0) {\n        c = *p;\n        if (c == '.') {\n            *p = 'C';\n            p += 1;\n            *p = c;\n            goto done;\n        }\n    } else if (b != 0) {\n        c = *p;\n        if (c == '.') {\n            *p = 'D';\n            p += 1;\n            *p = c;\n            goto done;\n        }\n        g();\n    } else {\n        h();\n    }\ndone:\n    return 1;\n}\n";

    #[test]
    fn moves_both_tails_after_a_later_arm() {
        let res = variants(&cs(SRC), &cs("f"));
        assert!(!res.is_empty());
        let texts: Vec<String> = res.iter().map(|(_, t)| s(t)).collect();
        let hosted = texts.iter().find(|t| t.contains("g();\n        goto done;\narm_tail_0:")).expect("host after the second arm");
        assert!(hosted.contains("if (c == '.') { goto arm_tail_0; }"), "{hosted}");
        assert!(hosted.contains("if (c == '.') { goto arm_tail_1; }"), "{hosted}");
        assert!(hosted.contains("arm_tail_1:\n        *p = 'D';\n        p += 1;\n        *p = c;\n        goto done;\n    } else {"), "{hosted}");
    }

    #[test]
    fn a_host_in_a_loop_goes_round_again() {
        let tail = "if (a) {\n                *p = 1;\n                p += 1;\n                goto end;\n            }";
        let src = format!(
            "void f(u8 *p, s32 a) {{\n    for (;;) {{\n        if (g()) {{\n            if (a == 0) {{\n            {tail}\n            }} else if (a == 1) {{\n                h();\n                a = 2;\n            }} else {{\n            {tail}\n            }}\n        }} else {{\n            h();\n        }}\n    }}\nend:\n    k();\n}}\n"
        );
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().any(|(_, t)| s(t).contains("a = 2;\n                continue;\narm_tail_0:")), "host after the second arm");
        for (_, t) in &res {
            let t = s(t);
            assert!(t.contains("continue;\narm_tail_0:"), "{t}");
        }
    }

    #[test]
    fn no_child_when_something_follows_the_chain() {
        let other = SRC.replace("    }\ndone:\n", "    }\n    k();\ndone:\n");
        assert!(variants(&cs(&other), &cs("f")).is_empty());
    }

    #[test]
    fn needs_two_tails_to_one_target() {
        let src = "s32 f(u8 *p, s32 a) {\n    if (a) {\n        *p = 1;\n        p += 1;\n        goto done;\n    } else {\n        h();\n    }\ndone:\n    return 1;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
