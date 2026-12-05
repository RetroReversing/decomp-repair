//! Rust-only repair: two control-flow shapes that the last steps of a 3990-instruction N64 track-validation function
//! (KMC GCC 2.7.2 `-G0 -mips3 -mgp32 -mfp32 -O1`) needed, each at several sites at once, where one site alone scores
//! no better than its parent (scores are that function's).
//!
//! - `exit_tail_copy_all_but_one`: a labelled run that ends in `return` (`fail: cursorX = ..; cursorY = ..; return 0;`)
//!   copied over every `goto` into it but one, one child per `goto` left out. Each copy is a block of its own until
//!   jump2's cross-jumping folds the copies back into the labelled run after register allocation, so the arms keep
//!   their branch shapes (`beq $v0, $v1, ok; j fail`) and the variables they read stay referenced at each site
//!   (flow.c's counts rank them for global.c). With one `goto` per site the test before it is inverted early instead;
//!   all copies at once scored 995 and all but the one `goto` whose arm is the last of its `else if` chain 635, from
//!   1965 (each copy alone 1965..2315; `goto_exit_tail_copy` offers each copy alone and all of them).
//! - `chain_tail_label_copy`: an assignment that follows an `if`/`else if` chain with no final `else`
//!   (`if (d == 0) {..} else if (d == 1) {..} .. else if (d == 3) {..}  v = E;`) written into the chain: the last arm
//!   ends `L: v = E;`, every earlier arm ends `goto L;`, and a final `else { v = E; }` gets its own copy, which
//!   cross-jumping merges with the labelled one. The statement after the chain then starts a basic block of its own,
//!   so combine cannot fold `v`'s load into the zero-extension of its first use there (`lbu $s5, ..; ..; andi $v1,
//!   $s5, 0xff` instead of one `lbu $v1`), while each `goto` keeps its arm's test shape (`beq ..., L`) (160 -> 0).
//! - `equality_load_swap`: an `==`/`!=` test of two loads (`T[next].b != T[cur].b`) written the other way round, one
//!   child per test. gcc evaluates the left side first, so the swap changes which index is extended first and which
//!   register each load takes; `comparison_sides` swaps only `<`/`>`-style tests and `equality_operand_swap` only two
//!   plain names (50 -> 0 after `chain_tail_label_copy`).
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "chain_tail_repairs",
    families: &["exit_tail_copy_all_but_one", "chain_tail_label_copy", "equality_load_swap"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 12;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The index of the bracket closing the one at `open` (`(`, `{` or `[`), before `hi`.
fn close_of(clean: &[char], open: usize, hi: usize) -> Option<usize> {
    let (a, b) = match clean.get(open) {
        Some('(') => ('(', ')'),
        Some('{') => ('{', '}'),
        Some('[') => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().take(hi).skip(open) {
        if ch == a {
            depth += 1;
        } else if ch == b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip_ws(clean: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word_at(clean: &[char], i: usize, w: &str) -> bool {
    let wc: Vec<char> = w.chars().collect();
    i + wc.len() <= clean.len()
        && clean[i..i + wc.len()] == wc[..]
        && (i == 0 || !is_ident(clean[i - 1]))
        && clean.get(i + wc.len()).map_or(true, |&c| !is_ident(c))
}

/// The function body `(after its '{', its closing '}')`.
fn body(source: &[char], clean: &[char], name: &[char]) -> Option<(usize, usize)> {
    let (fstart, fend) = find(source, name)?;
    let m = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*\{{", s(name))).search(&clean[..fend.min(clean.len())], fstart)?;
    let open = m[1]? - 1;
    let close = close_of(clean, open, clean.len())?;
    Some((open + 1, close))
}

/// Whole-word positions of `name` in `clean[lo..hi]`, not member names (`.x`, `->x`).
fn mentions(clean: &[char], name: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let n = name.len();
    let mut out = vec![];
    let mut i = lo;
    while i + n <= hi {
        if clean[i..i + n] == name[..]
            && (i == 0 || (!is_ident(clean[i - 1]) && clean[i - 1] != '.' && !(clean[i - 1] == '>' && i >= 2 && clean[i - 2] == '-')))
            && clean.get(i + n).map_or(true, |&c| !is_ident(c))
        {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// The innermost `{ ... }` around `at` inside `lo..hi`: `(open, close)`.
fn enclosing_block(clean: &[char], at: usize, lo: usize, hi: usize) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let mut k = at;
    while k > lo {
        k -= 1;
        match clean[k] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some((k, close_of(clean, k, hi)?));
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// Whether `name` at `p` is written by a plain assignment (`name =`, not `==`).
fn assigned_at(clean: &[char], p: usize, len: usize, hi: usize) -> bool {
    let k = skip_ws(clean, p + len, hi);
    clean.get(k) == Some(&'=') && clean.get(k + 1) != Some(&'=')
}

/// The statement start before `at`: one past the previous `;`, `{` or `}`.
fn statement_start(clean: &[char], at: usize, lo: usize) -> usize {
    let mut k = at;
    while k > lo && !matches!(clean[k - 1], ';' | '{' | '}') {
        k -= 1;
    }
    skip_ws(clean, k, at)
}


/// The run after the label `name:` at `at` (its `:` at `colon`): `(start, end)` of the statements up to and including
/// the first top-level `return ...;`, when the run has no other label, `goto`, `break`, `continue`, `case` or `default`.
fn return_run(clean: &[char], colon: usize, hi: usize) -> Option<(usize, usize)> {
    let start = colon + 1;
    let mut depth = 0i64;
    let mut k = start;
    while k < hi {
        let c = clean[k];
        match c {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
        if is_ident(c) && (k == 0 || !is_ident(clean[k - 1])) {
            for w in ["goto", "break", "continue", "case", "default"] {
                if word_at(clean, k, w) {
                    return None;
                }
            }
            if depth == 0 && word_at(clean, k, "return") {
                let semi = (k..hi).find(|&q| clean[q] == ';')?;
                return Some((start, semi + 1));
            }
            // A label inside the run.
            let mut e = k;
            while e < hi && is_ident(clean[e]) {
                e += 1;
            }
            let after = skip_ws(clean, e, hi);
            if clean.get(after) == Some(&':') && clean.get(after + 1) != Some(&':') && !clean[..k].iter().rev().find(|c| !c.is_whitespace()).map_or(false, |&p| p == '?') {
                return None;
            }
            k = e;
            continue;
        }
        k += 1;
    }
    None
}

/// `exit_tail_copy_all_but_one`.
fn exit_tail_copy_all_but_one(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let label = re(r"(?:^|[;{}]\s*)([A-Za-z_]\w*)\s*:[^:]");
    let mut out = vec![];
    let mut at = lo;
    while let Some(m) = label.search(&clean[..hi], at) {
        at = m[3].unwrap();
        let (n0, n1) = (m[2].unwrap(), m[3].unwrap());
        let name: Text = clean[n0..n1].to_vec();
        if ["default", "case"].iter().any(|w| word_at(clean, n0, w)) {
            continue;
        }
        let colon = skip_ws(clean, n1, hi);
        let Some((r0, r1)) = return_run(clean, colon, hi) else { continue };
        let goto = re(&format!(r"\bgoto\s+{}\s*;", s(&name)));
        let mut gotos = vec![];
        let mut g = lo;
        while let Some(h) = goto.search(&clean[..hi], g) {
            gotos.push((h[0].unwrap(), h[1].unwrap()));
            g = h[1].unwrap();
        }
        if gotos.len() < 3 {
            continue;
        }
        let run: Text = {
            let t = &source[r0..r1];
            let a = t.iter().position(|c| !c.is_whitespace()).unwrap_or(0);
            t[a..].to_vec()
        };
        for skip in 0..gotos.len() {
            let edits: Vec<Edit> = gotos
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != skip)
                .map(|(_, &(a, b))| {
                    let mut copy: Text = vec!['{', ' '];
                    copy.extend_from_slice(&run);
                    copy.extend(cs(" }"));
                    (a, b, copy)
                })
                .collect();
            out.push((cs("exit_tail_copy_all_but_one"), edit(source, &edits)));
            if out.len() >= 2 * LIMIT {
                return out;
            }
        }
    }
    out
}

/// The `if (...) {...} else if (...) {...} ...` chain starting at `i` (an `if`): the arms' `(open, close)` braces, and
/// whether it ends with a plain `else`. `None` when an arm is not a braced block.
fn chain_arms(clean: &[char], i: usize, hi: usize) -> Option<(Vec<(usize, usize)>, bool, usize)> {
    let mut arms = vec![];
    let mut k = i;
    loop {
        if !word_at(clean, k, "if") {
            return None;
        }
        let open = skip_ws(clean, k + 2, hi);
        if clean.get(open) != Some(&'(') {
            return None;
        }
        let cond = close_of(clean, open, hi)?;
        let b = skip_ws(clean, cond + 1, hi);
        if clean.get(b) != Some(&'{') {
            return None;
        }
        let e = close_of(clean, b, hi)?;
        arms.push((b, e));
        let j = skip_ws(clean, e + 1, hi);
        if !word_at(clean, j, "else") {
            return Some((arms, false, e + 1));
        }
        let n = skip_ws(clean, j + 4, hi);
        if word_at(clean, n, "if") {
            k = n;
            continue;
        }
        return Some((arms, true, e + 1));
    }
}

/// `chain_tail_label_copy`.
fn chain_tail_label_copy(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let assign = re(r"^\s*([A-Za-z_]\w*)\s*=[^=][^;]*;");
    let mut out = vec![];
    let mut k = lo;
    while k < hi {
        let starts = word_at(clean, k, "if") && statement_start(clean, k, lo) == k && {
            // Not the `if` of an `else if`.
            let mut p = k;
            while p > lo && clean[p - 1].is_whitespace() {
                p -= 1;
            }
            !(p >= 4 && word_at(clean, p - 4, "else"))
        };
        if !starts {
            k += 1;
            continue;
        }
        let Some((arms, has_else, end)) = chain_arms(clean, k, hi) else {
            k += 1;
            continue;
        };
        k += 2;
        if has_else || arms.len() < 3 {
            continue;
        }
        let Some(m) = assign.search(&clean[end..hi], 0) else { continue };
        let (s0, s1) = (end + skip_ws(clean, end, hi) - end, end + m[1].unwrap());
        let stmt: Text = source[s0..s1].to_vec();
        let var: Text = clean[end + m[2].unwrap()..end + m[3].unwrap()].to_vec();
        // The statement must not read what the arms leave behind in a way the copy changes: it only reads globals
        // and locals the arms do not assign.
        if stmt.contains(&'(') {
            continue;
        }
        let label: Text = {
            let mut l = cs("lk_");
            l.extend_from_slice(&var);
            if !mentions(clean, &l, 0, clean.len()).is_empty() {
                continue;
            }
            l
        };
        let indent: Text = {
            let mut q = s0;
            while q > 0 && clean[q - 1] != '\n' {
                q -= 1;
            }
            source[q..s0].to_vec()
        };
        let mut edits: Vec<Edit> = vec![];
        let last = arms.len() - 1;
        for (n, &(_, close)) in arms.iter().enumerate() {
            let mut ins: Text = cs("    ");
            ins.extend_from_slice(&indent);
            if n < last {
                ins.extend(cs("goto "));
                ins.extend_from_slice(&label);
                ins.push(';');
            } else {
                ins.extend_from_slice(&label);
                ins.extend(cs(":\n    "));
                ins.extend_from_slice(&indent);
                ins.extend_from_slice(&stmt);
            }
            ins.push('\n');
            ins.extend_from_slice(&indent);
            // Before the arm's closing brace, after its last line.
            let mut q = close;
            while q > 0 && clean[q - 1] != '\n' && clean[q - 1].is_whitespace() {
                q -= 1;
            }
            edits.push((q, close, ins));
        }
        let mut tail: Text = cs(" else {\n    ");
        tail.extend_from_slice(&indent);
        tail.extend_from_slice(&stmt);
        tail.push('\n');
        tail.extend_from_slice(&indent);
        tail.push('}');
        edits.push((end, s1, tail));
        out.push((cs("chain_tail_label_copy"), edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}


/// The operand of a test that ends right before `end` (a load: names, `.`, `->` and `[...]`): its start.
fn load_start(clean: &[char], end: usize, lo: usize) -> Option<usize> {
    let mut k = end;
    while k > lo && clean[k - 1].is_whitespace() {
        k -= 1;
    }
    let stop = k;
    loop {
        if k > lo && clean[k - 1] == ']' {
            let mut depth = 0i64;
            let mut j = k;
            while j > lo {
                j -= 1;
                match clean[j] {
                    ']' => depth += 1,
                    '[' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            k = j;
            continue;
        }
        if k > lo && is_ident(clean[k - 1]) {
            while k > lo && is_ident(clean[k - 1]) {
                k -= 1;
            }
            if k > lo && clean[k - 1] == '.' {
                k -= 1;
                continue;
            }
            if k > lo + 1 && clean[k - 1] == '>' && clean[k - 2] == '-' {
                k -= 2;
                continue;
            }
            break;
        }
        return None;
    }
    if k == stop || clean[k].is_ascii_digit() {
        return None;
    }
    Some(k)
}

/// The operand of a test that starts at `start` (a load): its end.
fn load_end(clean: &[char], start: usize, hi: usize) -> Option<usize> {
    let mut k = skip_ws(clean, start, hi);
    if k >= hi || !is_ident(clean[k]) || clean[k].is_ascii_digit() {
        return None;
    }
    while k < hi && is_ident(clean[k]) {
        k += 1;
    }
    loop {
        if clean.get(k) == Some(&'[') {
            k = close_of(clean, k, hi)? + 1;
        } else if clean.get(k) == Some(&'.') && clean.get(k + 1).map_or(false, |&c| is_ident(c)) {
            k += 1;
            while k < hi && is_ident(clean[k]) {
                k += 1;
            }
        } else if clean.get(k) == Some(&'-') && clean.get(k + 1) == Some(&'>') {
            k += 2;
            while k < hi && is_ident(clean[k]) {
                k += 1;
            }
        } else {
            return Some(k);
        }
    }
}

/// `equality_load_swap`.
fn equality_load_swap(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let mut out = vec![];
    let mut k = lo;
    while k + 1 < hi {
        let op = (clean[k] == '=' || clean[k] == '!') && clean[k + 1] == '='
            && !(k > lo && matches!(clean[k - 1], '=' | '!' | '<' | '>'))
            && clean.get(k + 2) != Some(&'=');
        if !op {
            k += 1;
            continue;
        }
        let (Some(l0), Some(r1)) = (load_start(clean, k, lo), load_end(clean, k + 2, hi)) else {
            k += 2;
            continue;
        };
        let r0 = skip_ws(clean, k + 2, hi);
        let mut l1 = k;
        while l1 > l0 && clean[l1 - 1].is_whitespace() {
            l1 -= 1;
        }
        let left = &clean[l0..l1];
        let right = &clean[r0..r1];
        let loads = |t: &[char]| t.contains(&'[') || t.contains(&'.') || t.contains(&'>');
        let before = clean[..l0].iter().rev().find(|c| !c.is_whitespace()).copied();
        let after = clean[r1..hi].iter().find(|c| !c.is_whitespace()).copied();
        let bounded = matches!(before, Some('(') | Some('&') | Some('|') | Some('!') | Some('?') | Some(','))
            && matches!(after, Some(')') | Some('&') | Some('|') | Some('?') | Some(','));
        if loads(left) && loads(right) && left != right && bounded {
            let mut swapped: Text = source[r0..r1].to_vec();
            swapped.push(' ');
            swapped.extend_from_slice(&source[k..k + 2]);
            swapped.push(' ');
            swapped.extend_from_slice(&source[l0..l1]);
            out.push((cs("equality_load_swap"), edit(source, &[(l0, r1, swapped)])));
            if out.len() >= 4 * LIMIT {
                break;
            }
        }
        k += 2;
    }
    // The tests nearest the end of the function first: later blocks are the ones a match finishes last.
    out.reverse();
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some((lo, hi)) = body(source, &clean, name) else { return vec![] };
    let mut out = exit_tail_copy_all_but_one(source, &clean, lo, hi);
    out.extend(chain_tail_label_copy(source, &clean, lo, hi));
    out.extend(equality_load_swap(source, &clean, lo, hi));
    out.retain(|(_, t)| t[..] != source[..]);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chain_tail_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, family: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| s(f) == family).map(|(_, t)| s(&t)).collect()
    }

    fn squash(t: &str) -> String {
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    const FAIL: &str = "u8 f(void) {\n    if (d == 0) {\n        if (k != 1) {\n            goto fail;\n        }\n    } else if (d == 1) {\n        if (k != 2) {\n            goto fail;\n        }\n    } else if (d == 2) {\n        if (k != 3) {\n            goto fail;\n        }\n    }\n    goto finish;\nfail:\n    cx = T[c].x;\n    return 0;\nfinish:\n    return n;\n}\n";

    #[test]
    fn copies_the_run_over_all_gotos_but_one() {
        let out = run(FAIL, "exit_tail_copy_all_but_one");
        assert_eq!(out.len(), 3, "{out:?}");
        let t = squash(&out[2]);
        assert!(t.contains("if (k != 1) { { cx = T[c].x; return 0; } }"), "{t}");
        assert!(t.contains("if (k != 2) { { cx = T[c].x; return 0; } }"), "{t}");
        assert!(t.contains("if (k != 3) { goto fail; }"), "{t}");
        assert!(t.contains("fail: cx = T[c].x; return 0; finish:"), "{t}");
    }

    #[test]
    fn keeps_a_run_with_a_goto_inside() {
        let src = FAIL.replace("    cx = T[c].x;\n    return 0;\nfinish:", "    cx = T[c].x;\n    goto finish;\nfinish:");
        assert!(run(&src, "exit_tail_copy_all_but_one").is_empty());
    }

    const CHAIN: &str = "u8 f(void) {\n    if (d == 0) {\n        if (a) {\n            return 0;\n        }\n    } else if (d == 1) {\n        if (b) {\n            return 0;\n        }\n    } else if (d == 3) {\n        if (c) {\n            return 0;\n        }\n    }\n    nx = L[p.x + p.y * 24];\n    if (T[cur].b != T[nx].b) {\n        return 0;\n    }\n    return 1;\n}\n";

    #[test]
    fn moves_the_assignment_into_the_chain() {
        let out = run(CHAIN, "chain_tail_label_copy");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = squash(&out[0]);
        assert!(t.contains("if (a) { return 0; } goto lk_nx; } else if (d == 1)"), "{t}");
        assert!(t.contains("if (b) { return 0; } goto lk_nx; } else if (d == 3)"), "{t}");
        assert!(t.contains("if (c) { return 0; } lk_nx: nx = L[p.x + p.y * 24]; } else { nx = L[p.x + p.y * 24]; } if (T[cur].b"), "{t}");
    }

    #[test]
    fn keeps_a_chain_with_an_else() {
        let src = CHAIN.replace("    }\n    nx = L", "    } else {\n        g = 1;\n    }\n    nx = L");
        assert!(run(&src, "chain_tail_label_copy").is_empty());
    }

    #[test]
    fn swaps_an_equality_of_two_loads() {
        let src = "u8 f(void) {\n    if (T[next].b != T[cur].b) {\n        return 0;\n    }\n    if (a == b) {\n        return 2;\n    }\n    if (T[i].x == 3) {\n        return 3;\n    }\n    return 1;\n}\n";
        let out = run(src, "equality_load_swap");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(squash(&out[0]).contains("if (T[cur].b != T[next].b)"), "{}", out[0]);
    }

    #[test]
    fn keeps_an_equality_inside_arithmetic() {
        let src = "u8 f(void) {\n    if (x + T[n].b == T[c].b) {\n        return 0;\n    }\n    return 1;\n}\n";
        assert!(run(src, "equality_load_swap").is_empty());
    }

    #[test]
    fn keeps_a_call_after_the_chain() {
        let src = CHAIN.replace("nx = L[p.x + p.y * 24];", "nx = g(p.x);");
        assert!(run(&src, "chain_tail_label_copy").is_empty());
    }
}
