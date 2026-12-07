//! Join two self-updates of one variable (`u = u - 0.5f;` then `u = u * 32.0f;`) onto one source line.
//!
//! Under `gcc-2.7.2-kmc -O2 -g` every new source line gets a `.loc` line note, and the assembler treats the label it
//! makes as a boundary: two dependent float instructions from two lines (`sub.s $f4` then `mul.s $f4, $f4`) got a hazard
//! `nop` between them that the same two statements written on one line do not (one fewer instruction, so a loop's
//! backward branch moved by 4 bytes). Seen on an N64 textured-quad display-list builder (205 -> 105): its matched sibling
//! wrote `u = u - 0.5f; u = u * 32.0f;` on one line in one loop and on two lines in the other, and so did the target.
//! The source line layout is the only difference, so no spelling search finds it. Each adjacent pair is one child, and
//! every pair at once is another (a function usually repeats the chain for each coordinate).

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "debug_self_update_line_join",
    families: &["debug_self_update_line_join"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 16;

fn ident_len(s: &[char]) -> usize {
    match s.first() {
        Some(c) if c.is_ascii_alphabetic() || *c == '_' => s.iter().take_while(|c| c.is_ascii_alphanumeric() || **c == '_').count(),
        _ => 0,
    }
}

fn skip_ws(s: &[char], mut i: usize) -> usize {
    while i < s.len() && (s[i] == ' ' || s[i] == '\t') {
        i += 1;
    }
    i
}

/// The variable a line updates in place (`x = x op ...;` or `x op= ...;`), when the line is exactly that one statement.
fn self_update(line: &[char]) -> Option<Vec<char>> {
    let start = skip_ws(line, 0);
    let body = &line[start..];
    let end = body.iter().rposition(|c| !c.is_whitespace())?;
    let body = &body[..=end];
    if body.last() != Some(&';') || body.iter().filter(|&&c| c == ';').count() != 1 {
        return None;
    }
    if body.iter().any(|&c| c == '{' || c == '}') || body.windows(2).any(|w| w == ['/', '/'] || w == ['/', '*']) {
        return None;
    }
    let n = ident_len(body);
    if n == 0 {
        return None;
    }
    let name = body[..n].to_vec();
    if ["return", "if", "while", "for", "do", "else", "switch", "case", "goto"].contains(&name.iter().collect::<String>().as_str()) {
        return None;
    }
    let mut i = skip_ws(body, n);
    if i + 1 < body.len() && "+-*/".contains(body[i]) && body[i + 1] == '=' {
        return Some(name);
    }
    if i < body.len() && body[i] == '=' && body.get(i + 1) != Some(&'=') {
        i = skip_ws(body, i + 1);
        let m = ident_len(&body[i..]);
        if m == n && body[i..i + m] == name[..] {
            let after = skip_ws(body, i + m);
            if after < body.len() && "+-*/".contains(body[after]) {
                return Some(name);
            }
        }
    }
    None
}

fn join(lines: &[Vec<char>], pairs: &[usize]) -> Vec<char> {
    let mut out: Vec<char> = vec![];
    let mut k = 0;
    while k < lines.len() {
        out.extend_from_slice(&lines[k]);
        if pairs.contains(&k) {
            let next = &lines[k + 1];
            let s = skip_ws(next, 0);
            let e = next.iter().rposition(|c| !c.is_whitespace()).map_or(s, |p| p + 1);
            while out.last().is_some_and(|c| *c == ' ' || *c == '\t' || *c == '\r') {
                out.pop();
            }
            out.push(' ');
            out.extend_from_slice(&next[s..e]);
            k += 1;
        }
        if k + 1 < lines.len() {
            out.push('\n');
        }
        k += 1;
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let lines: Vec<Vec<char>> = source.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let updates: Vec<Option<Vec<char>>> = lines.iter().map(|l| self_update(l)).collect();
    let mut pairs: Vec<usize> = vec![];
    let mut k = 0;
    while k + 1 < lines.len() {
        if let (Some(a), Some(b)) = (&updates[k], &updates[k + 1]) {
            if a == b {
                pairs.push(k);
                k += 2;
                continue;
            }
        }
        k += 1;
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for &p in pairs.iter().take(LIMIT) {
        out.push((cs("debug_self_update_line_join"), join(&lines, &[p])));
    }
    // Pairs on consecutive lines (the `u` chain, then the `v` chain) belong to one statement group: join them together.
    let mut runs: Vec<Vec<usize>> = vec![];
    for &p in &pairs {
        match runs.last_mut() {
            Some(run) if run.last() == Some(&(p - 2)) => run.push(p),
            _ => runs.push(vec![p]),
        }
    }
    for run in runs.iter().filter(|r| r.len() > 1 && r.len() < pairs.len()).take(LIMIT) {
        out.push((cs("debug_self_update_line_join"), join(&lines, run)));
    }
    if pairs.len() > 1 {
        out.push((cs("debug_self_update_line_join"), join(&lines, &pairs)));
    }
    out.dedup_by(|a, b| a.1 == b.1);
    out.retain(|(_, t)| t != source);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "debug_self_update_line_join.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_float_self_update_pairs() {
        let src: Vec<char> = "\
void f(f32 *out, f32 u, f32 v) {
    u = u - 0.5f;
    u = u * 32.0f;
    v = v - 0.5f;
    v *= 32.0f;
    out[0] = u;
    out[1] = v;
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("f"));
        assert_eq!(out.len(), 3);
        let one: String = out[0].1.iter().collect();
        assert!(one.contains("    u = u - 0.5f; u = u * 32.0f;\n    v = v - 0.5f;\n"));
        let all: String = out[2].1.iter().collect();
        assert!(all.contains("    u = u - 0.5f; u = u * 32.0f;\n    v = v - 0.5f; v *= 32.0f;\n    out[0] = u;"));
    }

    #[test]
    fn leaves_unrelated_lines() {
        let src: Vec<char> = "void f(void) {\n    u = u - 1;\n    v = v * 2;\n    w = u + v;\n    w = 3;\n}\n".chars().collect();
        assert!(variants(&src, &cs("f")).is_empty());
    }

    #[test]
    fn offers_each_run_of_chains() {
        let src: Vec<char> = "\
void f(f32 u, f32 v, f32 *o) {
    u = u - 0.5f;
    u = u * 32.0f;
    v = v - 0.5f;
    v = v * 32.0f;
    o[0] = u;
    u = u - 0.5f;
    u = u * 32.0f;
    v = v - 0.5f;
    v = v * 32.0f;
    o[1] = v;
}
"
        .chars()
        .collect();
        let texts: Vec<String> = variants(&src, &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        let second = "    o[0] = u;\n    u = u - 0.5f; u = u * 32.0f;\n    v = v - 0.5f; v = v * 32.0f;\n    o[1] = v;";
        assert!(texts.iter().any(|t| t.contains(second) && t.contains("{\n    u = u - 0.5f;\n    u = u * 32.0f;\n")));
    }
}
