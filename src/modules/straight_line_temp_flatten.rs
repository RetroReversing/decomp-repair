//! Rust-only repair: m2c's temporaries in a straight-line function written away, all at once: dead stores dropped and
//! each temporary written into the one call argument that reads it.
//!
//! IDO gives every declared local a frame slot, so a draft that holds call results and `arg0 + K` sums in m2c's
//! `temp_v0_N` locals (and keeps m2c's never-read `sp28 = temp;` copies) gets a frame that is too big, and nothing else
//! differs. Inlining one temporary at a time (`call_argument_temp_inline`) never helps: the frame only reaches the
//! target's size once every temporary is gone, and the temporaries here are not used by the very next statement
//! (`t = f(); u = arg0 + K; sp28 = u; g(D + 4, arg0 + K, 0x35, t, 0);`), some are assigned several times, and the
//! dead copies mention them. Case: an N64 sound-setup function (IDO 7.1 -O2, six blocks of four calls), 9 -> 0 once
//! the six call-result temporaries, the reused sum temporary and the dead `sp28` stores were all written away.
//!
//! Only straight-line bodies (no `if`, loops, `switch`, `goto` or labels), so the next mention of a local in the text
//! is the next one executed. A local is a scalar declared in the body whose address is never taken. One pass to a fixed
//! point:
//! - `v = rhs;` with a call-free `rhs` whose next mention of `v` is another `v = ...;` (not reading `v`), or none, is a
//!   dead store: dropped;
//! - `v = rhs;` whose next mention is the only mention of `v` in a later statement, as one whole top-level argument of
//!   a call, is written into that argument, when every statement between is a call-free store to another local that
//!   `rhs` does not read and the mention after that is a store to `v` or none;
//! - a declaration with no mention left is dropped.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "straight_line_temp_flatten",
    families: &["straight_line_temp_flatten"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "straight_line_temp_flatten";

const SCALARS: &[&str] = &["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "float", "double", "char", "short", "long", "unsigned", "signed"];

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The byte offsets of `var` as a whole identifier in `line`.
fn mentions(line: &str, var: &str) -> Vec<usize> {
    let b = line.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(p) = line[from..].find(var) {
        let at = from + p;
        let before = at == 0 || !is_ident_char(b[at - 1] as char);
        let end = at + var.len();
        let after = end >= b.len() || !is_ident_char(b[end] as char);
        // a member (`p->v`, `s.v`) is not the local
        let member = at > 0 && (b[at - 1] == b'.' || (at > 1 && b[at - 1] == b'>' && b[at - 2] == b'-'));
        if before && after && !member {
            out.push(at);
        }
        from = at + var.len();
    }
    out
}

/// `T name;` with a scalar type (or a pointer to anything): the name.
fn declared(line: &str) -> Option<String> {
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    if t.contains(['=', '(', '[', ',', '{', '}']) {
        return None;
    }
    let name_start = t.rfind(|c: char| !is_ident_char(c))? + 1;
    let (ty, name) = (t[..name_start].trim(), &t[name_start..]);
    if name.is_empty() || ty.is_empty() || name.chars().next().unwrap().is_ascii_digit() {
        return None;
    }
    let pointer = ty.ends_with('*');
    let words: Vec<&str> = ty.trim_end_matches('*').split_whitespace().collect();
    let scalar = !words.is_empty() && words.iter().all(|w| SCALARS.contains(w) || *w == "register" || *w == "volatile");
    if words.contains(&"volatile") || words.contains(&"static") {
        return None;
    }
    (pointer || scalar).then(|| name.to_string())
}

/// `v = rhs;` on one line: `(v, rhs)`.
fn store(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    let eq = t.find('=')?;
    let (lhs, rhs) = (t[..eq].trim(), t[eq + 1..].trim());
    if rhs.starts_with('=') || lhs.is_empty() || !lhs.chars().all(is_ident_char) || lhs.chars().next().unwrap().is_ascii_digit() {
        return None;
    }
    if rhs.is_empty() || rhs.contains(';') || rhs.contains('?') {
        return None;
    }
    Some((lhs.to_string(), rhs.to_string()))
}

/// Whether `rhs` may be moved or dropped: no call, no side effect.
fn pure(rhs: &str) -> bool {
    !rhs.contains("++") && !rhs.contains("--") && rhs.chars().filter(|&c| c == '(').count() == count_casts(rhs)
}

/// The parentheses in `rhs` that are casts (`(s32)`, `(u8 *)`), so `(s32) (arg0 + 0x380)` stays call-free.
fn count_casts(rhs: &str) -> usize {
    let mut n = 0;
    let b: Vec<char> = rhs.chars().collect();
    let mut i = 0;
    let mut last_cast: Option<usize> = None;
    while i < b.len() {
        if b[i] == '(' {
            let close = (i + 1..b.len()).find(|&j| b[j] == ')');
            let Some(close) = close else { return usize::MAX };
            let inner: String = b[i + 1..close].iter().collect();
            let words: Vec<&str> = inner.trim().trim_end_matches('*').split_whitespace().collect();
            let cast = !words.is_empty() && words.iter().all(|w| SCALARS.contains(w) || *w == "void" || *w == "*");
            // `(arg0 + 0x380)`: grouping, not a call, when the character before it is not an identifier
            let before = rhs[..rhs.char_indices().nth(i).map_or(0, |(p, _)| p)].trim_end().chars().last();
            // a `)` before it is a call through a pointer (`(*fp)(x)`) unless that `)` closed a cast
            let grouping = match before {
                Some(')') => last_cast == Some(i),
                Some(c) => !(is_ident_char(c) || c == ']'),
                None => true,
            };
            if cast || grouping {
                n += 1;
            }
            if cast {
                // the next `(` right after this cast's `)` (spaces aside) groups
                let mut k = close + 1;
                while k < b.len() && b[k] == ' ' {
                    k += 1;
                }
                last_cast = Some(k);
            }
        }
        i += 1;
    }
    n
}

fn calls(rhs: &str) -> bool {
    !pure(rhs)
}

/// Whether the mention at `at` (`len` bytes) is one whole top-level argument of a call.
fn argument_at(line: &str, at: usize, len: usize) -> bool {
    // the mention is a whole top-level argument when it is bounded by `(`/`,` before and `,`/`)` after, and the
    // bracket that opens its argument list is a call's
    let before = line[..at].trim_end();
    let after = line[at + len..].trim_start();
    let opens = before.ends_with('(') || before.ends_with(',');
    let closes = after.starts_with(')') || after.starts_with(',');
    if !(opens && closes) {
        return false;
    }
    // walk back to the bracket that opens this argument list
    let mut depth = 0i32;
    for (i, c) in line[..at].char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' if depth == 0 => {
                return line[..i].trim_end().chars().last().is_some_and(is_ident_char);
            }
            '(' => depth -= 1,
            _ => {}
        }
    }
    false
}

fn straight_line(body: &str) -> bool {
    let words = ["if", "else", "while", "for", "do", "switch", "goto", "case", "default", "return"];
    for w in words {
        if !mentions(body, w).is_empty() {
            return false;
        }
    }
    // labels and nested blocks
    !body.lines().any(|l| {
        let t = l.trim();
        t.ends_with(':') || t.contains('{') || t.contains('}')
    })
}

/// One rewrite of `lines` (a dead store dropped or a temporary inlined); false at the fixed point.
fn step(lines: &mut Vec<String>, locals: &[String]) -> bool {
    for (i, line) in lines.iter().enumerate() {
        let Some((v, rhs)) = store(line) else { continue };
        if !locals.contains(&v) || !mentions(&rhs, &v).is_empty() {
            continue;
        }
        let next = (i + 1..lines.len()).find(|&j| !mentions(&lines[j], &v).is_empty());
        // dead store
        if !calls(&rhs) {
            let dead = match next {
                None => true,
                Some(j) => store(&lines[j]).is_some_and(|(w, r)| w == v && mentions(&r, &v).is_empty()),
            };
            if dead {
                lines.remove(i);
                return true;
            }
        }
        let Some(j) = next else { continue };
        let found = mentions(&lines[j], &v);
        if found.len() != 1 || !argument_at(&lines[j], found[0], v.len()) {
            continue;
        }
        if store(&lines[j]).is_some_and(|(w, _)| w == v) {
            continue;
        }
        let between_ok = (i + 1..j).all(|k| {
            store(&lines[k]).is_some_and(|(w, r)| w != v && locals.contains(&w) && !calls(&r) && mentions(&rhs, &w).is_empty())
        });
        if !between_ok {
            continue;
        }
        let later = (j + 1..lines.len()).find(|&k| !mentions(&lines[k], &v).is_empty());
        if let Some(k) = later {
            if !store(&lines[k]).is_some_and(|(w, r)| w == v && mentions(&r, &v).is_empty()) {
                continue;
            }
        }
        let at = found[0];
        let replaced = format!("{}{}{}", &lines[j][..at], rhs, &lines[j][at + v.len()..]);
        lines[j] = replaced;
        lines.remove(i);
        return true;
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let a = part.opening + 1;
    let Some(b) = (a..part.end.min(source.len())).rev().find(|&i| source[i] == '}') else { return vec![] };
    if part.clean[a..b] != source[a..b] {
        return vec![]; // comments in the body: keep it simple
    }
    let body: String = source[a..b].iter().collect();
    if !straight_line(&body) {
        return vec![];
    }
    let mut lines: Vec<String> = body.split('\n').map(str::to_string).collect();
    let mut locals: Vec<String> = lines.iter().filter_map(|l| declared(l)).collect();
    // a local whose address is taken is not a temporary
    locals.retain(|v| !lines.iter().any(|l| mentions(l, v).iter().any(|&p| l[..p].trim_end().ends_with('&') && !l[..p].trim_end().ends_with("&&"))));
    if locals.is_empty() {
        return vec![];
    }
    let mut changed = 0;
    while changed < 1000 && step(&mut lines, &locals) {
        changed += 1;
    }
    if changed == 0 {
        return vec![];
    }
    // declarations nobody mentions any more
    let unused: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let v = declared(l)?;
            (locals.contains(&v) && lines.iter().enumerate().all(|(k, m)| k == i || mentions(m, &v).is_empty())).then_some(i)
        })
        .collect();
    for i in unused.into_iter().rev() {
        lines.remove(i);
    }
    let new_body: String = lines.join("\n");
    if new_body == body {
        return vec![];
    }
    let mut out: Vec<char> = source[..a].to_vec();
    out.extend(new_body.chars());
    out.extend_from_slice(&source[b..]);
    vec![(cs(FAMILY), out)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "straight_line_temp_flatten.variants" => {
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

    #[test]
    fn call_results_sums_and_dead_copies_are_written_away() {
        let src = "void f(s32 arg0) {\n  s32 sp28;\n  s32 t0;\n  s32 t1;\n  s32 t3;\n  t0 = g(1, 0);\n  t3 = arg0 + 0x370;\n  sp28 = t3;\n  h(D + 4, arg0 + 0x370, 0x35, t0, 0);\n  k(D + 4, arg0 + 0x370, 1);\n  t1 = g(1, 0);\n  t3 = arg0 + 0x378;\n  sp28 = t3;\n  h(D + 4, t3, 0x25, t1, 0x20);\n  t3 = g(1, 0);\n  sp28 = (s32) (arg0 + 0x380);\n  h(D + 4, (s32) (arg0 + 0x380), 0x35, t3, 0);\n}\n";
        let r = run(src);
        assert_eq!(r.len(), 1);
        assert_eq!(
            r[0],
            "void f(s32 arg0) {\n  h(D + 4, arg0 + 0x370, 0x35, g(1, 0), 0);\n  k(D + 4, arg0 + 0x370, 1);\n  h(D + 4, arg0 + 0x378, 0x25, g(1, 0), 0x20);\n  h(D + 4, (s32) (arg0 + 0x380), 0x35, g(1, 0), 0);\n}\n"
        );
    }

    #[test]
    fn a_branch_keeps_the_body() {
        assert!(run("void f(s32 a) {\n  s32 t;\n  t = g();\n  if (a) h(t);\n}\n").is_empty());
    }

    #[test]
    fn two_reads_keep_the_temporary() {
        assert!(run("void f(s32 a) {\n  s32 t;\n  t = g();\n  h(t);\n  h(t);\n}\n").is_empty());
    }

    #[test]
    fn a_call_between_keeps_the_order() {
        assert!(run("void f(s32 a) {\n  s32 t;\n  t = g();\n  k();\n  h(t);\n}\n").is_empty());
    }

    #[test]
    fn an_address_taken_local_stays() {
        assert!(run("void f(s32 a) {\n  s32 t;\n  t = 1;\n  h(&t);\n  t = 2;\n}\n").is_empty());
    }
}
