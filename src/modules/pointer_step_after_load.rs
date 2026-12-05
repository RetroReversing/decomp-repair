//! A pointer step moved up to sit right after the last statement that reads through that pointer:
//! `w1 = *(u32 *)s1; w2 = *(u32 *)s2; s1 += 4; s2 += 4;` becomes
//! `w1 = *(u32 *)s1; s1 += 4; w2 = *(u32 *)s2; s2 += 4;`.
//!
//! A word-compare loop (strncmp in an N64 game's libc, KMC gcc 2.7.2 `-O1`) had its two loads back to back where the
//! target puts `addiu $a0, $a0, 4` between them; with each step written after its own load it was exact (60 -> 0).
//! At `-O1` there is no second scheduler pass to move the add, so the statement order is the instruction order
//! (hypothesis, from this one function). The draft packs several statements on one line and keeps `#ifdef PORT`
//! lines, which the line-based slides (`statement_slide`, `statement_interleave`) skip; this family reads
//! statements by their `;`, so it works on either layout and with directives in the function.
//!
//! One child per step that can move, and one with every movable step moved.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "pointer_step_after_load";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

/// One simple statement: `start..end` covers its text through the `;`.
#[derive(Clone, Copy)]
struct Stmt {
    start: usize,
    end: usize,
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `word` occurs in `text` as a whole identifier.
fn mentions(text: &[char], word: &[char]) -> bool {
    if word.is_empty() || text.len() < word.len() {
        return false;
    }
    (0..=text.len() - word.len()).any(|i| {
        text[i..i + word.len()] == *word
            && (i == 0 || !is_word(text[i - 1]))
            && (i + word.len() == text.len() || !is_word(text[i + word.len()]))
    })
}

/// Whether `text` reads through `p`: `*p`, `*(T *)p`, `p[..]` or `p->`.
fn derefs(text: &[char], p: &[char]) -> bool {
    let n = p.len();
    for i in 0..text.len() {
        if i + n > text.len() || text[i..i + n] != *p {
            continue;
        }
        if (i > 0 && is_word(text[i - 1])) || (i + n < text.len() && is_word(text[i + n])) {
            continue;
        }
        let after: String = text[i + n..].iter().collect::<String>();
        let after = after.trim_start();
        if after.starts_with('[') || after.starts_with("->") {
            return true;
        }
        // Walk back over spaces and one cast `( ... )` to a `*`.
        let mut j = i;
        while j > 0 && text[j - 1].is_whitespace() {
            j -= 1;
        }
        if j > 0 && text[j - 1] == ')' {
            let mut depth = 0i32;
            let mut k = j;
            while k > 0 {
                k -= 1;
                match text[k] {
                    ')' => depth += 1,
                    '(' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            j = k;
            while j > 0 && text[j - 1].is_whitespace() {
                j -= 1;
            }
        }
        if j > 0 && text[j - 1] == '*' {
            // `a * p` is a product: the `*` must not follow an operand.
            let mut k = j - 1;
            while k > 0 && text[k - 1].is_whitespace() {
                k -= 1;
            }
            if k == 0 || !(is_word(text[k - 1]) || text[k - 1] == ')' || text[k - 1] == ']') {
                return true;
            }
        }
    }
    false
}

/// The pointer a statement steps and the names its step reads, for `p += K;`, `p -= K;`, `p++;`, `++p;` (and `--`).
fn step_of(text: &[char]) -> Option<(Vec<char>, Vec<char>)> {
    let t: String = text.iter().collect();
    let t = t.trim().strip_suffix(';')?.trim().to_string();
    let ident = |s: &str| !s.is_empty() && s.chars().all(is_word) && !s.chars().next().unwrap().is_ascii_digit();
    for op in ["++", "--"] {
        if let Some(p) = t.strip_suffix(op).or_else(|| t.strip_prefix(op)) {
            let p = p.trim();
            if ident(p) {
                return Some((cs(p), vec![]));
            }
        }
    }
    for op in ["+=", "-="] {
        if let Some((p, k)) = t.split_once(op) {
            let p = p.trim();
            if ident(p) && !k.contains('=') && !k.contains('(') {
                return Some((cs(p), cs(k)));
            }
        }
    }
    None
}

/// Runs of simple statements in the function body: a brace, a directive line, a comment, or a statement with a
/// keyword or a brace ends a run.
fn runs(src: &[char], open: usize, close: usize) -> Vec<Vec<Stmt>> {
    let mut out = vec![];
    let mut run: Vec<Stmt> = vec![];
    let mut i = open + 1;
    let mut start: Option<usize> = None;
    let mut depth = 0i32;
    let flush = |run: &mut Vec<Stmt>, out: &mut Vec<Vec<Stmt>>| {
        if run.len() > 1 {
            out.push(std::mem::take(run));
        } else {
            run.clear();
        }
    };
    while i < close {
        let c = src[i];
        if start.is_none() {
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            let line_start = i == 0 || src[..i].iter().rev().take_while(|&&c| c != '\n').all(|c| c.is_whitespace());
            if c == '#' && line_start {
                while i < close && src[i] != '\n' {
                    i += 1;
                }
                flush(&mut run, &mut out);
                continue;
            }
            if c == '/' && i + 1 < close && (src[i + 1] == '*' || src[i + 1] == '/') {
                let block = src[i + 1] == '*';
                i += 2;
                while i < close && !(if block { src[i - 1] == '*' && src[i] == '/' && i > 1 } else { src[i] == '\n' }) {
                    i += 1;
                }
                i += 1;
                flush(&mut run, &mut out);
                continue;
            }
            if c == '{' || c == '}' {
                flush(&mut run, &mut out);
                i += 1;
                continue;
            }
            start = Some(i);
            depth = 0;
        }
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '{' | '}' => {
                // A control statement or initializer: not a simple statement.
                flush(&mut run, &mut out);
                start = None;
                if c == '{' {
                    i += 1;
                    continue;
                }
            }
            ';' if depth == 0 => {
                let s = start.take().unwrap();
                let text: String = src[s..=i].iter().collect();
                let first = text.split(|c: char| !is_word(c)).next().unwrap_or("");
                let keyword = matches!(
                    first,
                    "if" | "while" | "for" | "do" | "else" | "return" | "goto" | "break" | "continue" | "switch" | "case" | "default"
                );
                if keyword || text.contains(':') {
                    flush(&mut run, &mut out);
                } else {
                    run.push(Stmt { start: s, end: i + 1 });
                }
            }
            _ => {}
        }
        i += 1;
    }
    flush(&mut run, &mut out);
    out
}

/// The body of `name`: the `{` after `name(...)` and its matching `}`.
fn body(src: &[char], name: &[char]) -> Option<(usize, usize)> {
    let n = name.len();
    let mut i = 0;
    while i + n <= src.len() {
        if src[i..i + n] == *name && (i == 0 || !is_word(src[i - 1])) && (i + n == src.len() || !is_word(src[i + n])) {
            let mut j = i + n;
            while j < src.len() && src[j].is_whitespace() {
                j += 1;
            }
            if j < src.len() && src[j] == '(' {
                let mut depth = 0i32;
                while j < src.len() {
                    match src[j] {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                let mut k = j + 1;
                while k < src.len() && src[k].is_whitespace() {
                    k += 1;
                }
                if k < src.len() && src[k] == '{' {
                    let mut depth = 0i32;
                    let mut m = k;
                    while m < src.len() {
                        match src[m] {
                            '{' => depth += 1,
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    return Some((k, m));
                                }
                            }
                            _ => {}
                        }
                        m += 1;
                    }
                    // `#ifdef`/`#else` arms that each open a block leave the braces unbalanced: the function then
                    // runs to the last `}`.
                    return src.iter().rposition(|&c| c == '}').filter(|&e| e > k).map(|e| (k, e));
                }
            }
        }
        i += 1;
    }
    None
}

/// A move: take the step `run[j]` and put it right after `run[i]`.
fn moves(src: &[char], run: &[Stmt]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for j in 1..run.len() {
        let step = &src[run[j].start..run[j].end];
        let Some((p, k)) = step_of(step) else { continue };
        let names: Vec<Vec<char>> = k
            .split(|c: &char| !is_word(*c))
            .filter(|w| !w.is_empty() && !w[0].is_ascii_digit())
            .map(|w| w.to_vec())
            .collect();
        // The nearest earlier statement that names the pointer.
        let Some(i) = (0..j).rev().find(|&i| mentions(&src[run[i].start..run[i].end], &p)) else { continue };
        if i + 1 == j || !derefs(&src[run[i].start..run[i].end], &p) {
            continue;
        }
        // The statements it moves above must not touch the step's own operands.
        if (i + 1..j).any(|m| names.iter().any(|w| mentions(&src[run[m].start..run[m].end], w))) {
            continue;
        }
        out.push((i, j));
    }
    out
}

fn apply(src: &[char], run: &[Stmt], chosen: &[(usize, usize)]) -> Vec<char> {
    // Rebuild the run's span: statements in their new order, each keeping the gap that preceded its slot.
    let span_start = run[0].start;
    let span_end = run[run.len() - 1].end;
    let mut order: Vec<usize> = (0..run.len()).collect();
    for &(i, j) in chosen {
        let pos_j = order.iter().position(|&x| x == j).unwrap();
        order.remove(pos_j);
        let pos_i = order.iter().position(|&x| x == i).unwrap();
        order.insert(pos_i + 1, j);
    }
    let gaps: Vec<&[char]> = (0..run.len()).map(|k| if k == 0 { &src[0..0] } else { &src[run[k - 1].end..run[k].start] }).collect();
    let mut mid = vec![];
    for (slot, &k) in order.iter().enumerate() {
        mid.extend_from_slice(gaps[slot]);
        mid.extend_from_slice(&src[run[k].start..run[k].end]);
    }
    let mut out = src[..span_start].to_vec();
    out.extend(mid);
    out.extend_from_slice(&src[span_end..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((open, close)) = body(source, name) else { return vec![] };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |child: Vec<char>| {
        if child != source && seen.insert(child.clone()) {
            out.push((cs(FAMILY), child));
        }
    };
    let all_runs = runs(source, open, close);
    for run in &all_runs {
        let found = moves(source, run);
        for &mv in &found {
            push(apply(source, run, &[mv]));
        }
        if found.len() > 1 {
            push(apply(source, run, &found));
        }
    }
    out.truncate(24);
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_step_after_load.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn moves_each_step_after_its_load_on_one_line() {
        let src = "s32 f(u8 *s1, u8 *s2) {\n#ifdef PORT\n x();\n#endif\n do {\n  w1 = *(u32 *)s1; w2 = *(u32 *)s2; s1 += 4; s2 += 4; diff = w1 - w2;\n } while (diff == 0);\n return diff;\n}\n";
        let out = run(src);
        assert!(out.iter().any(|c| c.contains("w1 = *(u32 *)s1; s1 += 4; w2 = *(u32 *)s2; s2 += 4; diff = w1 - w2;")), "{out:?}");
    }

    #[test]
    fn reads_a_body_whose_directive_arms_unbalance_the_braces() {
        let src = "s32 f(u8 *s1, u8 *s2) {\n#ifdef PORT\n while (g(s1)) {\n#else\n while ((u32)s1 & 3) {\n#endif\n  s1++;\n }\n do {\n  w1 = *(u32 *)s1; w2 = *(u32 *)s2; s1 += 4; s2 += 4;\n } while (w1 == w2);\n return 0;\n}\n";
        let out = run(src);
        assert!(out.iter().any(|c| c.contains("w1 = *(u32 *)s1; s1 += 4; w2 = *(u32 *)s2; s2 += 4;")), "{out:?}");
    }

    #[test]
    fn moves_on_separate_lines() {
        let src = "void f(s32 *p, s32 *q) {\n    a = *p;\n    b = q[1];\n    p++;\n    use(a, b);\n}\n";
        let out = run(src);
        assert_eq!(out, vec!["void f(s32 *p, s32 *q) {\n    a = *p;\n    p++;\n    b = q[1];\n    use(a, b);\n}\n".to_string()]);
    }

    #[test]
    fn leaves_a_step_whose_operand_changes_or_a_product() {
        assert!(run("void f(s32 *p, s32 n) {\n    a = *p;\n    n = 2;\n    p += n;\n}\n").is_empty());
        assert!(run("void f(s32 *p, s32 c) {\n    a = c * p;\n    b = 1;\n    p += 1;\n}\n").is_empty());
        assert!(run("void f(s32 *p) {\n    a = *p;\n    p += 1;\n}\n").is_empty());
    }
}
