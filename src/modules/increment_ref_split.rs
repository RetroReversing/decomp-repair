//! A counter's constant step written as two statements (`x += 4; x += 4;` for `x += 8;`, `x += 2; x--;` for
//! `x++;`), or two such steps joined into one. GCC 2.7/2.8's flow.c counts each statement's set and use in
//! REG_N_REFS before combine folds the pair back into one `addiu`, so the split changes no instruction but raises the
//! register's global-alloc priority (`floor_log2(refs) * refs / live`), and the join lowers it. A 942-instruction N64
//! trail drawer (SN GCC 2.8.1 `-O2`) needed both: its pass counter one ref above the object pointer, and the vertex
//! count one above the vertex base, to take the target's callee-saved registers (1205 -> 0 together with
//! loop-shape changes; docs/learnings/finding/split-increment-raises-allocation-priority.md).
//!
//! Children, one per statement-level step of a plain local name: the step split in two (`+= C` into halves, or
//! `+= 1` and `+= C - 1` when odd; `x++`/`x--` into `+= 2`/`--` and `-= 2`/`++`), and each adjacent pair of steps
//! of one name joined into a single `+=`.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "increment_ref_split",
    families: &["increment_ref_split", "increment_ref_join"],
    needs: &["source", "name"],
    order: 159,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const SPLIT: &str = "increment_ref_split";
const JOIN: &str = "increment_ref_join";
const LIMIT: usize = 12;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Comments and string/char literals blanked to spaces, so scans see only code (same length as `s`).
fn blank(s: &[char]) -> Vec<char> {
    let mut out = s.to_vec();
    let mut i = 0;
    while i < s.len() {
        if s[i] == '/' && i + 1 < s.len() && s[i + 1] == '/' {
            while i < s.len() && s[i] != '\n' {
                out[i] = ' ';
                i += 1;
            }
        } else if s[i] == '/' && i + 1 < s.len() && s[i + 1] == '*' {
            let start = i;
            i += 2;
            while i + 1 < s.len() && !(s[i] == '*' && s[i + 1] == '/') {
                i += 1;
            }
            let stop = (i + 2).min(s.len());
            for c in out.iter_mut().take(stop).skip(start) {
                if *c != '\n' {
                    *c = ' ';
                }
            }
            i = stop;
        } else if s[i] == '"' || s[i] == '\'' {
            let q = s[i];
            i += 1;
            while i < s.len() && s[i] != q {
                if s[i] == '\\' {
                    out[i] = ' ';
                    i += 1;
                }
                if i < s.len() {
                    out[i] = ' ';
                }
                i += 1;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

fn match_close(c: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &ch) in c.iter().enumerate().skip(open) {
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

/// The body braces of function `name`: (open, close).
fn function_body(c: &[char], name: &str) -> Option<(usize, usize)> {
    let n: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i + n.len() <= c.len() {
        if c[i..i + n.len()] == n[..]
            && (i == 0 || !is_ident(c[i - 1]))
            && (i + n.len() == c.len() || !is_ident(c[i + n.len()]))
        {
            let mut j = i + n.len();
            while j < c.len() && c[j].is_whitespace() {
                j += 1;
            }
            if j < c.len() && c[j] == '(' {
                let mut depth = 0i32;
                let mut close = None;
                for (k, &ch) in c.iter().enumerate().skip(j) {
                    if ch == '(' {
                        depth += 1;
                    } else if ch == ')' {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(k);
                            break;
                        }
                    }
                }
                if let Some(close) = close {
                    let mut k = close + 1;
                    while k < c.len() && c[k].is_whitespace() {
                        k += 1;
                    }
                    if k < c.len() && c[k] == '{' {
                        return match_close(c, k).map(|e| (k, e));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// One statement-level constant step: `name += C;`, `name -= C;`, `name++;`, `name--;`, `++name;`, `--name;`.
#[derive(Clone, Debug)]
struct Step {
    start: usize,
    end: usize, // past the `;`
    name: String,
    delta: i64,
}

fn parse_int(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else if t.len() > 1 && t.starts_with('0') {
        None
    } else {
        t.parse().ok()
    }
}

/// The step written in `text` (one statement without its `;`), if it is one.
fn step_of(text: &str) -> Option<(String, i64)> {
    let t = text.trim();
    let plain = |n: &str| !n.is_empty() && n.chars().all(is_ident) && !n.chars().next().unwrap().is_ascii_digit();
    for (op, sign) in [("+=", 1i64), ("-=", -1i64)] {
        if let Some(p) = t.find(op) {
            let (n, v) = (t[..p].trim(), &t[p + 2..]);
            if plain(n) {
                return parse_int(v).filter(|&v| v > 0).map(|v| (n.to_string(), sign * v));
            }
        }
    }
    for (op, d) in [("++", 1i64), ("--", -1i64)] {
        if let Some(n) = t.strip_suffix(op).or_else(|| t.strip_prefix(op)) {
            let n = n.trim();
            if plain(n) {
                return Some((n.to_string(), d));
            }
        }
    }
    None
}

/// Every statement-level step inside the body `lo..hi` of the blanked code `c`.
fn steps(c: &[char], lo: usize, hi: usize) -> Vec<Step> {
    let mut out = vec![];
    let mut start = lo + 1;
    let mut paren = 0i32;
    let mut ternary = false;
    let mut i = lo + 1;
    while i < hi {
        let ch = c[i];
        if ch == '?' {
            ternary = true;
        } else if ch == ':' && ternary {
            ternary = false;
        } else if ch == '(' {
            paren += 1;
        } else if ch == ')' {
            paren -= 1;
        } else if paren == 0 && (ch == '{' || ch == '}' || ch == ':') {
            start = i + 1;
        } else if paren == 0 && ch == ';' {
            ternary = false;
            let text: String = c[start..i].iter().collect();
            if let Some((name, delta)) = step_of(&text) {
                let mut s = start;
                while s < i && c[s].is_whitespace() {
                    s += 1;
                }
                out.push(Step { start: s, end: i + 1, name, delta });
            }
            start = i + 1;
        }
        i += 1;
    }
    out
}

fn write(name: &str, delta: i64) -> String {
    match delta {
        1 => format!("{name}++;"),
        -1 => format!("{name}--;"),
        d if d < 0 => format!("{name} -= {};", -d),
        d => format!("{name} += {d};"),
    }
}

/// The two halves a step is split into.
fn halves(delta: i64) -> (i64, i64) {
    match delta {
        1 => (2, -1),
        -1 => (-2, 1),
        d if d % 2 == 0 => (d / 2, d / 2),
        d => (d.signum(), d - d.signum()),
    }
}

fn indent_before(source: &[char], at: usize) -> String {
    let mut b = at;
    while b > 0 && (source[b - 1] == ' ' || source[b - 1] == '\t') {
        b -= 1;
    }
    if b == 0 || source[b - 1] == '\n' {
        source[b..at].iter().collect()
    } else {
        String::new()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let c = blank(source);
    let name: String = name.iter().collect();
    let Some((lo, hi)) = function_body(&c, &name) else { return vec![] };
    let all = steps(&c, lo, hi);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |family: &str, text: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(family), text));
        }
    };
    // joins first: they are rarer and each one is a single child
    for pair in all.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let between: String = c[a.end..b.start].iter().collect();
        if a.name != b.name || !between.trim().is_empty() || a.delta + b.delta == 0 {
            continue;
        }
        let mut text = source[..a.start].to_vec();
        text.extend(cs(&write(&a.name, a.delta + b.delta)));
        text.extend_from_slice(&source[b.end..]);
        push(JOIN, text, &mut out);
    }
    for s in &all {
        if out.len() >= LIMIT {
            break;
        }
        let (x, y) = halves(s.delta);
        let indent = indent_before(source, s.start);
        let mut text = source[..s.start].to_vec();
        text.extend(cs(&format!("{}\n{indent}{}", write(&s.name, x), write(&s.name, y))));
        text.extend_from_slice(&source[s.end..]);
        push(SPLIT, text, &mut out);
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "increment_ref_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the trail drawer's first loop before its fix: the pass counter and the vertex count each one ref short
    const BEFORE: &str = "void f(V *vertices) {\n    s32 i;\n    s32 count;\n    i = 0;\n    count = 0;\nloop1:\n    g(&vertices[count]);\n    i++;\n    count += 8;\n    if (i < 31) goto loop1;\n    h(count);\n}\n";

    fn texts(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(f, t)| (f.iter().collect(), t.iter().collect()))
            .collect()
    }

    #[test]
    fn splits_each_step_of_the_counters() {
        let v = texts(BEFORE);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, SPLIT);
        assert!(v[0].1.contains("    i += 2;\n    i--;\n    count += 8;"), "{}", v[0].1);
        assert!(v[1].1.contains("    i++;\n    count += 4;\n    count += 4;\n"), "{}", v[1].1);
    }

    #[test]
    fn joins_adjacent_steps_of_one_name() {
        let src = "void f(void) {\n    s32 n;\n    n = 0;\n    n += 4;\n    n += 4;\n    n -= 3;\n    g(n);\n}\n";
        let v = texts(src);
        let joins: Vec<_> = v.iter().filter(|(f, _)| f == JOIN).collect();
        assert_eq!(joins.len(), 2);
        assert!(joins[0].1.contains("    n += 8;\n    n -= 3;"));
        assert!(joins[1].1.contains("    n += 4;\n    n++;\n    g(n);"));
        // odd steps split into a unit and the rest
        assert!(v.iter().any(|(f, t)| f == SPLIT && t.contains("    n--;\n    n -= 2;\n")));
    }

    #[test]
    fn leaves_fields_expressions_and_other_functions_alone() {
        let src = "void k(void) { x++; }\nvoid f(S *p) {\n    p->n += 4;\n    a[i] += 2;\n    y = x++;\n    y = a ? b : n++;\n    for (i = 0; i < 4; i++) { }\n}\n";
        assert!(texts(src).is_empty());
    }
}
