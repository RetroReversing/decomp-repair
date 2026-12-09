//! Rust-only repair: a store of a value picked between two constants, written as a store in each arm.
//!
//! `v = c ? -10 : 10; p->f = v;` (or m2c's `v = 10; if (c) { v = -10; } p->f = v;`), where `v` is read only by that
//! store, becomes `if (c) { p->f = -10; } else { p->f = 10; }`. The target keeps a store in each arm until jump2
//! cross-jumps them: each arm sets the constant and reloads the record pointer, then both jump to one `sh` (a `j`
//! with the constant in its delay slot); one local holding the picked value gives a single set and one load of the
//! pointer after the join instead. A 598-instruction N64 actor state function (SN64 GCC 2.8.1) had two of these;
//! `guarded_constant_ternary` reached the `?:` form and stopped there (1970 -> 1565 for this step, then 0).
//! Only constants and plain names are moved into the arms, so the rewrite never repeats a side effect.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "select_store_arms",
    families: &["select_store_arms"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "select_store_arms";

/// One line of the function body: its char range in the source (without the newline) and its text.
struct Line {
    start: usize,
    end: usize,
    text: String,
}

fn lines(clean: &[char], from: usize, to: usize) -> Vec<Line> {
    let mut out = vec![];
    let mut start = from;
    for i in from..to {
        if clean[i] == '\n' {
            out.push(Line { start, end: i, text: clean[start..i].iter().collect() });
            start = i + 1;
        }
    }
    if start < to {
        out.push(Line { start, end: to, text: clean[start..to].iter().collect() });
    }
    out
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_') && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// A constant or a plain name: safe to write once per arm.
fn simple(s: &str) -> bool {
    let t = s.trim();
    let t = t.strip_prefix('-').map(str::trim).unwrap_or(t);
    if t.is_empty() {
        return false;
    }
    is_ident(t) || t.chars().all(|ch| ch.is_ascii_hexdigit() || matches!(ch, 'x' | 'X' | '.' | 'f' | 'F' | 'u' | 'U' | 'l' | 'L'))
        && t.chars().next().is_some_and(|ch| ch.is_ascii_digit())
}

fn indent(text: &str) -> &str {
    &text[..text.len() - text.trim_start().len()]
}

/// `name = rhs;` on one line: (name, rhs).
fn assignment(text: &str) -> Option<(String, String)> {
    let t = text.trim();
    let t = t.strip_suffix(';')?;
    let eq = t.find('=')?;
    let (left, right) = (t[..eq].trim(), t[eq + 1..].trim());
    if left.is_empty() || right.is_empty() || right.starts_with('=') || left.ends_with(['!', '<', '>', '+', '-', '*', '/', '&', '|', '^', '%']) {
        return None;
    }
    Some((left.to_string(), right.to_string()))
}

/// `c ? a : b` split at depth 0: (c, a, b).
fn ternary(rhs: &str) -> Option<(String, String, String)> {
    let (mut depth, mut q) = (0i32, None);
    let chars: Vec<char> = rhs.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            '?' if depth == 0 && q.is_none() => q = Some(i),
            ':' if depth == 0 && q.is_some() => {
                let q = q.unwrap();
                let s = |a: usize, b: usize| chars[a..b].iter().collect::<String>().trim().to_string();
                return Some((s(0, q), s(q + 1, i), s(i + 1, chars.len())));
            }
            _ => {}
        }
    }
    None
}

/// The condition with one pair of outer parentheses removed when they wrap it whole.
fn bare(cond: &str) -> String {
    let t = cond.trim();
    if t.starts_with('(') && t.ends_with(')') {
        let inner = &t[1..t.len() - 1];
        let mut depth = 0i32;
        if inner.chars().all(|ch| {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth >= 0
        }) && depth == 0
        {
            return inner.trim().to_string();
        }
    }
    t.to_string()
}

/// How often `name` occurs as a whole word in `text`.
fn uses(text: &str, name: &str) -> usize {
    let b = text.as_bytes();
    let mut n = 0;
    let mut at = 0;
    while let Some(i) = text[at..].find(name) {
        let s = at + i;
        let e = s + name.len();
        let word = |k: usize| b[k].is_ascii_alphanumeric() || b[k] == b'_';
        if (s == 0 || !word(s - 1)) && (e >= b.len() || !word(e)) {
            n += 1;
        }
        at = e;
    }
    n
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = lines(&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let nonblank: Vec<&Line> = body.iter().filter(|l| !l.text.trim().is_empty()).collect();
    // The picked value must be read by the one store only: after it, the name is next assigned afresh (another
    // web of a reused local, as m2c writes `var_v0` twice) or never named again. With a loop or a `goto` a later
    // read could flow back, so those functions are left alone.
    let looped = nonblank.iter().any(|l| ["while", "for", "goto"].iter().any(|k| uses(&l.text, k) > 0));
    let dead_after = |v: &str, at: usize| {
        !looped
            && match nonblank[at + 1..].iter().find(|l| uses(&l.text, v) > 0) {
                None => true,
                Some(l) => matches!(assignment(&l.text), Some((left, right)) if left == v && uses(&right, v) == 0),
            }
    };
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    let mut push = |first: &Line, last: &Line, cond: &str, store: &str, yes: &str, no: &str, pad: &str| {
        let text = format!("{pad}if ({}) {{\n{pad}    {store} = {yes};\n{pad}}} else {{\n{pad}    {store} = {no};\n{pad}}}", bare(cond));
        edits.push((first.start, last.end, cs(&text)));
    };
    for i in 0..nonblank.len() {
        let Some((v, rhs)) = assignment(&nonblank[i].text) else { continue };
        if !is_ident(&v) {
            continue;
        }
        // `v = c ? a : b;` then `store = v;`
        if let Some((cond, yes, no)) = ternary(&rhs) {
            if let Some(next) = nonblank.get(i + 1) {
                if let Some((store, value)) = assignment(&next.text) {
                    if value == v && uses(&store, &v) == 0 && simple(&yes) && simple(&no) && dead_after(&v, i + 1) {
                        push(nonblank[i], next, &cond, &store, &yes, &no, indent(&next.text));
                    }
                }
            }
            continue;
        }
        // `v = b; if (c) { v = a; } store = v;`
        if !simple(&rhs) || i + 4 >= nonblank.len() {
            continue;
        }
        let head = nonblank[i + 1].text.trim();
        let Some(cond) = head.strip_prefix("if").map(str::trim).and_then(|c| c.strip_suffix('{')).map(str::trim) else {
            continue;
        };
        if !(cond.starts_with('(') && cond.ends_with(')')) || bare(cond).len() + 2 != cond.len() {
            continue;
        }
        let Some((inner, yes)) = assignment(&nonblank[i + 2].text) else { continue };
        if inner != v || !simple(&yes) || nonblank[i + 3].text.trim() != "}" {
            continue;
        }
        let Some((store, value)) = assignment(&nonblank[i + 4].text) else { continue };
        if value != v || uses(&store, &v) != 0 || uses(cond, &v) != 0 || !dead_after(&v, i + 4) {
            continue;
        }
        push(nonblank[i], nonblank[i + 4], cond, &store, &yes, &rhs, indent(&nonblank[i + 4].text));
    }
    // One child per site, and every site at once: a function whose sites all pay off reaches them in one step.
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut groups: Vec<Vec<(usize, usize, Vec<char>)>> = edits.iter().map(|e| vec![e.clone()]).collect();
    if edits.len() > 1 {
        groups.push(edits.clone());
    }
    for group in groups {
        let cand = edit(source, &group);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "select_store_arms.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const ARMS: &str = "if ((g() & 0x3F) >= 0x20) {\n        p->m9E = -10;\n    } else {\n        p->m9E = 10;\n    }";

    #[test]
    fn ternary_store_becomes_arm_stores() {
        let out = run("void f(void) {\n    s16 v;\n    v = ((g() & 0x3F) >= 0x20) ? -10 : 10;\n    p->m9E = v;\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains(ARMS), "{}", out[0]);
        assert!(!out[0].contains("= v;"));
    }

    #[test]
    fn a_reused_local_takes_each_web_on_its_own() {
        let src = "void f(void) {\n    s16 v;\n    v = c ? -10 : 10;\n    p->a = v;\n    h();\n    v = d ? -30 : 30;\n    p->b = v;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 3);
        assert!(out.iter().any(|t| t.contains("p->a = -10;") && t.contains("p->b = -30;")));
        assert!(out.iter().any(|t| t.contains("if (c) {\n        p->a = -10;\n    } else {\n        p->a = 10;\n    }")));
        assert!(out.iter().any(|t| t.contains("if (d) {\n        p->b = -30;\n    } else {\n        p->b = 30;\n    }")));
    }

    #[test]
    fn default_then_override_becomes_arm_stores() {
        let out = run("void f(void) {\n    s16 v;\n    v = 10;\n    if ((g() & 0x3F) >= 0x20) {\n        v = -10;\n    }\n    p->m9E = v;\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains(ARMS), "{}", out[0]);
    }

    #[test]
    fn declines_when_the_value_is_read_again_or_not_simple() {
        assert!(run("void f(void) {\n    s16 v;\n    v = c ? -10 : 10;\n    p->a = v;\n    p->b = v;\n}\n").is_empty());
        assert!(run("void f(void) {\n    s16 v;\n    v = c ? g() : 10;\n    p->a = v;\n}\n").is_empty());
        assert!(run("void f(void) {\n    s16 v;\n    v = c ? -10 : 10;\n    p->a = v;\n    if (d) {\n        p->b = v;\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    s16 v;\n    while (d) {\n        v = c ? -10 : 10;\n        p->a = v;\n    }\n}\n").is_empty());
    }
}
