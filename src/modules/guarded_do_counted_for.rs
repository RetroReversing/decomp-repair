//! guarded_do_counted_for: a counter cleared, an entry guard and a `do { } while (++i <= n)` under it, written as the
//! `for` loop they unroll by hand.
//!
//! `i = 0; { s16 count = n; if (count >= 0) { s32 base = ...; do { BODY } while (++i <= count); } }` is what m2c and
//! agents write for GCC's own loop inversion of `for (i = 0; i <= n; i++) { s32 base = ...; BODY }`. The two compute
//! the same, but GCC copies the `for`'s exit test itself and then folds `i = 0` into it, so the guard reads
//! `(n << 16) >= 0` and keeps that shift in its own register for the bound (`move $a0, $v0`); the hand-written guard and
//! its bound local are separate pseudos. In a 548-instruction N64 path builder (SN GCC 2.7.2 `-O1`) the `for` form
//! scored 675 -> 525. `guarded_do_to_for` and its relatives need the guard straight on the loop and the counter cleared
//! right above it, so none fired on a bound copied into a block-local first.
//!
//! The loop's exit test picks the guard it must have: `++i <= B` under `B >= 0`, `++i < B` under `B > 0`, `++i != B`
//! under `B` or `B != 0`. One child keeps the bound local, and one more writes its initializer (a plain name) in its
//! place when it was declared `TYPE B = E;` right above the guard.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "guarded_do_counted_for";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(ident) && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn close_of(s: &str, open: usize) -> Option<usize> {
    let (o, c) = match s[open..].chars().next()? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, ch) in s[open..].char_indices() {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

/// The `{` that opens the block holding position `at`.
fn opener(s: &str, at: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s[..at].char_indices().rev() {
        match c {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(i),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn words(s: &str, word: &str) -> Vec<usize> {
    let b = s.as_bytes();
    s.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| (i == 0 || !ident(b[i - 1] as char)) && b.get(i + word.len()).is_none_or(|c| !ident(*c as char)))
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some(open) = words(&src, &fname).into_iter().find_map(|at| {
        let after = src[at + fname.len()..].trim_start();
        let paren = src.len() - after.len();
        if !after.starts_with('(') {
            return None;
        }
        let close = close_of(&src, paren)?;
        let rest = src[close + 1..].trim_start();
        rest.starts_with('{').then(|| src.len() - rest.len())
    }) else {
        return vec![];
    };
    let Some(end) = close_of(&src, open) else { return vec![] };
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for at in words(&src[open..end], "do").into_iter().map(|i| i + open) {
        let after = src[at + 2..].trim_start();
        let lbrace = src.len() - after.len();
        if !after.starts_with('{') {
            continue;
        }
        let Some(rbrace) = close_of(&src, lbrace) else { continue };
        let Some(semi) = src[rbrace..].find(';').map(|k| k + rbrace) else { continue };
        let test = squash(&src[rbrace + 1..semi]);
        let Some(inner) = test.strip_prefix("while(++").and_then(|t| t.strip_suffix(')')) else { continue };
        let (counter, op, bound) = match ["<=", "!=", "<"].iter().find_map(|op| inner.split_once(op).map(|(a, b)| (a, *op, b))) {
            Some(x) => x,
            None => continue,
        };
        if !is_name(counter) || !is_name(bound) {
            continue;
        }
        // The guard: `if (COND) {` opening the block the loop ends.
        let Some(guard_open) = opener(&src, at) else { continue };
        let Some(guard_close) = close_of(&src, guard_open) else { continue };
        if !src[semi + 1..guard_close].trim().is_empty() {
            continue;
        }
        let head = src[..guard_open].trim_end();
        let Some(cond_close) = head.strip_suffix(')').map(|h| h.len()) else { continue };
        let Some(cond_open) = opener_paren(&src, cond_close) else { continue };
        let if_kw = src[..cond_open].trim_end();
        if !if_kw.ends_with("if") || if_kw[..if_kw.len() - 2].ends_with(ident) {
            continue;
        }
        let if_at = if_kw.len() - 2;
        let cond = squash(&src[cond_open + 1..cond_close]);
        let fits = match op {
            "<=" => cond == format!("{bound}>=0"),
            "<" => cond == format!("{bound}>0"),
            _ => cond == bound || cond == format!("{bound}!=0"),
        };
        if !fits {
            continue;
        }
        // Above the guard: an optional `TYPE bound = E;`, an optional `{`, then `counter = 0;`.
        let mut before = src[..if_at].trim_end().to_string();
        let mut bound_decl: Option<(usize, usize, String)> = None;
        if before.ends_with(';') {
            let stmt_start = before[..before.len() - 1].rfind([';', '{', '}']).map(|k| k + 1).unwrap_or(0);
            let stmt = before[stmt_start..before.len() - 1].trim();
            if let Some((lhs, rhs)) = stmt.split_once('=') {
                let lhs: Vec<&str> = lhs.split_whitespace().collect();
                if lhs.len() >= 2 && lhs.last() == Some(&bound) && is_name(rhs.trim()) {
                    let lead = before[stmt_start..].len() - before[stmt_start..].trim_start().len();
                    bound_decl = Some((stmt_start + lead, before.len(), rhs.trim().to_string()));
                    before.truncate(stmt_start);
                    before = before.trim_end().to_string();
                }
            }
        }
        if before.ends_with('{') {
            before.pop();
            before = before.trim_end().to_string();
        }
        let Some(zero_end) = before.strip_suffix(';').map(|b| b.len()) else { continue };
        let zero_start = before[..zero_end].rfind([';', '{', '}']).map(|k| k + 1).unwrap_or(0);
        if squash(&before[zero_start..zero_end]) != format!("{counter}=0") {
            continue;
        }
        let zero_lead = before[zero_start..].len() - before[zero_start..].trim_start().len();
        let pre = src[guard_open + 1..at].trim();
        let body = src[lbrace + 1..rbrace].trim_end();
        let step = if op == "<=" { "<=" } else { op };
        let make = |b: &str, drop_decl: bool| -> String {
            let mut child = src.clone();
            let block = if pre.is_empty() { format!("{{{body}\n }}") } else { format!("{{ {pre}{body}\n }}") };
            child.replace_range(if_at..guard_close + 1, &format!("for ({counter} = 0; {counter} {step} {b}; {counter}++) {block}"));
            if drop_decl {
                if let Some((s0, s1, _)) = &bound_decl {
                    child.replace_range(*s0..*s1, "");
                }
            }
            child.replace_range(zero_start + zero_lead..zero_end + 1, "");
            child
        };
        let mut push = |child: String| {
            let child = cs(&child);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((FAMILY.to_string(), child));
            }
        };
        push(make(bound, false));
        if let Some((_, _, init)) = &bound_decl {
            push(make(init, true));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

/// The `(` matching the `)` at `close`.
fn opener_paren(s: &str, close: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s[..=close].char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_do_counted_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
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

    #[test]
    fn writes_a_guarded_do_with_a_copied_bound_as_a_for() {
        let src = "void f(void) {\n i=0;\n { s16 count = n; if(count>=0) { s32 base=k*40; do {\n   a[base+i]=0;\n } while(++i <= count); } }\n g();\n}\n";
        let res = run(src);
        assert_eq!(res.len(), 2, "{res:?}");
        assert_eq!(squash(&res[0]), "voidf(void){{s16count=n;for(i=0;i<=count;i++){s32base=k*40;a[base+i]=0;}}g();}", "{}", res[0]);
        assert_eq!(squash(&res[1]), "voidf(void){{for(i=0;i<=n;i++){s32base=k*40;a[base+i]=0;}}g();}", "{}", res[1]);
        assert!(!res[1].contains("count"), "{}", res[1]);
    }

    #[test]
    fn writes_a_plain_guard_for_not_equal() {
        let res = run("void f(void) {\n    i = 0;\n    if (n) {\n        do {\n            g(i);\n        } while (++i != n);\n    }\n}\n");
        assert_eq!(res.len(), 1, "{res:?}");
        assert_eq!(squash(&res[0]), "voidf(void){for(i=0;i!=n;i++){g(i);}}", "{}", res[0]);
    }

    #[test]
    fn leaves_a_mismatched_guard_or_no_clear() {
        assert!(run("void f(void) {\n    i = 0;\n    if (n > 0) {\n        do { g(i); } while (++i <= n);\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    if (n >= 0) {\n        do { g(i); } while (++i <= n);\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    i = 0;\n    if (n >= 0) {\n        do { g(i); } while (++i <= n);\n        h();\n    }\n}\n").is_empty());
    }
}
