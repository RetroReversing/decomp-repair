//! Rust-only repair: the run of statements between a braced `if`/`else` and the end of its enclosing block, copied
//! to the end of both arms (and removed after the join), in the named function and in the `static inline` helpers it
//! calls.
//!
//! ```text
//! } else {                              } else {
//!     if (same) {                           if (same) {
//!         A(g++);                               A(g++);
//!     } else {                                  T1(g++);
//!         B(g++);                   ->          T2(g++);
//!     }                                     } else {
//!     T1(g++);                                  B(g++);
//!     T2(g++);                                  T1(g++);
//! }                                             T2(g++);
//!                                           }
//!                                       }
//! ```
//!
//! GCC 2.8 (SN64 `-O2`) keeps the join and its tail as one block that both arms jump to; when the original wrote the
//! tail in each arm, the two copies are separate blocks that the register allocator and delay-slot filler see apart.
//! On an N64 mesh display-list builder (SN GCC 2.8.1) a four-command palette-load tail after a texture-size `if`/`else`
//! took the score from 2606 to 1621. `tail_statement_into_arms` moves one statement that ends the block, and
//! `else_tail_into_arms` only a tail after arms that end with the same call, both in the named function only; this
//! moves a run of up to eight plain statements, whatever the arms end with, also inside the inline helpers the
//! function calls (where such display-list code usually sits).
use super::csource::{blank, splitlines_keep};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, lstrip, re, rstrip, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "block_tail_into_if_arms",
    families: &["block_tail_into_if_arms"],
    needs: &["source", "name"],
    order: 1003,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "block_tail_into_if_arms";
const LIMIT: usize = 6;
const MAX_STATEMENTS: usize = 8;
const MAX_TAIL_LINES: usize = 24;
const MAX_HELPERS: usize = 8;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The position of the `}` that closes the block holding `start` (scanning forward, `limit` exclusive).
fn block_end(clean: &[char], start: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &c) in slice(clean, start, limit).iter().enumerate() {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            if depth == 0 {
                return Some(start + k);
            }
            depth -= 1;
        }
    }
    None
}

/// The top-level statements of `body` (a run of statements, comments blanked): `None` when a statement is not closed.
fn statements(body: &[char]) -> Option<Vec<Text>> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (pos, &c) in body.iter().enumerate() {
        match c {
            '(' | '{' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    out.push(strip(&body[start..=pos]).to_vec());
                    start = pos + 1;
                }
            }
            ';' if depth == 0 => {
                out.push(strip(&body[start..=pos]).to_vec());
                start = pos + 1;
            }
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    if depth != 0 || !strip(&body[start..]).is_empty() {
        return None;
    }
    Some(out.into_iter().filter(|t| !t.is_empty()).collect())
}

/// The names an arm declares (`type name;`, `type *name = ...;`, `type name[N];`, several per line).
fn declared(arm: &[char]) -> Vec<String> {
    let decl = re(&format!(
        r"(?m)^\s*(?:(?:const|volatile|static|register|unsigned|signed|struct|union|enum)\s+)*{IDENT}\s+([^;=()]*?)(?:=[^;]*)?;"
    ));
    let name = re(&format!(r"\**\s*({IDENT})\s*(?:\[[^\]]*\])?\s*(?:,|$)"));
    let mut out = vec![];
    for hit in decl.find_all(arm) {
        let (Some(a), Some(b)) = (hit[2], hit[3]) else { continue };
        let list = &arm[a..b];
        for part in list.split(|&c| c == ',') {
            let part = strip(part);
            if let Some(g) = name.match_at(part, 0) {
                if let (Some(x), Some(y)) = (g[2], g[3]) {
                    out.push(s(&part[x..y]));
                }
            }
        }
    }
    out
}

fn identifiers(text: &[char]) -> Vec<String> {
    re(IDENT).find_all(text).iter().filter_map(|h| Some(s(&text[h[0]?..h[1]?]))).collect()
}

fn rfind_nl(t: &[char], end: usize) -> usize {
    t[..end].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

fn indent(text: &[char], extra: &str) -> Text {
    let mut out = vec![];
    for line in splitlines_keep(text) {
        if !strip(line).is_empty() {
            out.extend(cs(extra));
        }
        out.extend_from_slice(line);
    }
    out
}

/// The function itself and the `static inline` helpers defined in the file that its body calls.
fn targets(source: &[char], name: &[char]) -> Vec<Text> {
    let mut out = vec![name.to_vec()];
    let Some(part) = view(source, name) else { return out };
    let body = part.body();
    let clean = blank(source);
    let helper = re(&format!(r"\bstatic\s+inline\s+[^;{{}}()]*?\b({IDENT})\s*\([^;{{}}]*\)\s*\{{"));
    for hit in helper.find_all(&clean) {
        let (Some(a), Some(b)) = (hit[2], hit[3]) else { continue };
        let helper_name = clean[a..b].to_vec();
        if helper_name == name || out.contains(&helper_name) {
            continue;
        }
        let call = re(&format!(r"\b{}\s*\(", s(&helper_name)));
        if call.search(body, 0).is_some() {
            out.push(helper_name);
            if out.len() > MAX_HELPERS {
                break;
            }
        }
    }
    out
}

/// One child per braced two-arm `if`/`else` in `function` followed by a plain run of statements up to its block's end.
fn sites(source: &[char], function: &[char], result: &mut Vec<(String, Text)>) {
    let Some(part) = view(source, function) else { return };
    let clean = &part.clean;
    let if_re = re(r"(?<![\w.])if\s*\(");
    let else_before = re(r"\belse\s*$");
    let else_open = re(r"\s*else\s*\{");
    let jump = re(r"^(?:return|break|continue|goto)\b");
    let bad_tail = re(&format!(r"(?m)^\s*{IDENT}\s*:(?!:)|\b(?:case|default|goto|return|break|continue)\b"));
    let decl_tail = re(&format!(
        r"(?m)^\s*(?:(?:const|volatile|static|register|unsigned|signed|struct|union|enum)\s+)*{IDENT}\s+\**\s*{IDENT}\s*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;"
    ));
    let body_start = part.opening + 1;
    let body_end = part.end.saturating_sub(1);
    for found in if_re.find_all(slice(clean, body_start, body_end)) {
        let (fs, fe) = (body_start + found[0].unwrap(), body_start + found[1].unwrap());
        if else_before.search(&clean[..fs], 0).is_some() {
            continue;
        }
        let Some(condition) = close(clean, fe - 1, '(', ')') else { continue };
        let Some(first) = (condition..body_end).find(|&i| clean[i] == '{') else { continue };
        if !strip(&clean[condition..first]).is_empty() {
            continue;
        }
        let Some(first_end) = close(clean, first, '{', '}') else { continue };
        let Some(other) = else_open.match_at(&clean[first_end..], 0) else { continue };
        let second = first_end + other[1].unwrap() - 1;
        let Some(second_end) = close(clean, second, '{', '}') else { continue };
        if else_open.match_at(&clean[second_end..], 0).is_some() {
            continue;
        }
        let Some(end) = block_end(clean, second_end, body_end + 1) else { continue };
        let tail = &clean[second_end..end];
        if strip(tail).is_empty() || tail.iter().filter(|&&c| c == '\n').count() > MAX_TAIL_LINES {
            continue;
        }
        if bad_tail.search(tail, 0).is_some() || decl_tail.search(tail, 0).is_some() || tail.contains(&'#') {
            continue;
        }
        let Some(run) = statements(tail) else { continue };
        if run.is_empty() || run.len() > MAX_STATEMENTS {
            continue;
        }
        let (then_arm, else_arm) = (&clean[first + 1..first_end - 1], &clean[second + 1..second_end - 1]);
        let ends_in_jump = |arm: &[char]| {
            statements(arm).and_then(|st| st.last().cloned()).is_some_and(|last| jump.match_at(&last, 0).is_some())
        };
        if ends_in_jump(then_arm) || ends_in_jump(else_arm) {
            continue;
        }
        let used = identifiers(tail);
        let mut shadowed = declared(then_arm);
        shadowed.extend(declared(else_arm));
        if shadowed.iter().any(|n| used.contains(n)) {
            continue;
        }
        // The arms' closing braces and the block's must each start their own line.
        let (then_close, else_close) = (first_end - 1, second_end - 1);
        let then_line = rfind_nl(source, then_close);
        let else_line = rfind_nl(source, else_close);
        let end_line = rfind_nl(source, end);
        if then_line == 0 || else_line == 0 || end_line == 0 {
            continue;
        }
        if !strip(&source[then_line..then_close]).is_empty()
            || !strip(&source[else_line..else_close]).is_empty()
            || !strip(&source[end_line..end]).is_empty()
        {
            continue;
        }
        let original = &source[second_end..end];
        let (mut a, mut b) = (0, original.len());
        while a < b && original[a] != '\n' && original[a].is_whitespace() {
            a += 1;
        }
        if a < b && original[a] != '\n' {
            continue; // something follows the else arm's brace on its line
        }
        while a < b && original[a] == '\n' {
            a += 1;
        }
        while b > a && original[b - 1].is_whitespace() {
            b -= 1;
        }
        let lines = &original[a..b];
        if strip(lines).is_empty() {
            continue;
        }
        let mut arm_tail: Text = vec!['\n'];
        arm_tail.extend(rstrip(&indent(lines, "    ")));
        let mut closing: Text = vec!['\n'];
        closing.extend_from_slice(&source[end_line..end]);
        let edits: Vec<Edit> = vec![
            (then_line - 1, then_line - 1, arm_tail.clone()),
            (else_line - 1, else_line - 1, arm_tail),
            (second_end, end, closing),
        ];
        let child = edit(source, &edits);
        if child != source && !result.iter().any(|(_, t)| *t == child) {
            result.push((FAMILY.into(), child));
        }
        if result.len() >= LIMIT {
            return;
        }
    }
}

/// `variants(source, name)`: one child per site, then (when there are several) every site moved at once.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out = vec![];
    for function in targets(source, name) {
        sites(source, &function, &mut out);
        if out.len() >= LIMIT {
            break;
        }
    }
    if out.len() > 1 {
        let mut combined = source.to_vec();
        for _ in 0..LIMIT {
            let mut step = vec![];
            for function in targets(&combined, name) {
                sites(&combined, &function, &mut step);
                if !step.is_empty() {
                    break;
                }
            }
            match step.into_iter().next() {
                Some((_, next)) => combined = next,
                None => break,
            }
        }
        if combined != source && !out.iter().any(|(_, t)| *t == combined) {
            out.push((FAMILY.into(), combined));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "block_tail_into_if_arms.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const HELPER: &str = "typedef struct { int w0; int w1; } Cmd;
#define Op(p, c) { Cmd *_g = (p); _g->w0 = (c); _g->w1 = 0; }
extern int table[];

static inline void load(Cmd **gp, int tex, int last, int mode)
{
    Cmd *g = *gp;

    if (mode == 1) {
        Op(g++, 1);
    } else {
        if (last != -1 && table[tex] == table[last]) {
            Op(g++, 2);
        } else {
            Op(g++, 3);
            Op(g++, 4);
        }
        Op(g++, 0xE7);
        Op(g++, table[tex]);
    }
    *gp = g;
}

void f(Cmd *gfx, int n, int mode)
{
    int i;

    for (i = 0; i < n; i++) {
        load(&gfx, i, i - 1, mode);
    }
}
";

    #[test]
    fn moves_the_tail_into_both_arms_inside_a_called_inline_helper() {
        let out = run(HELPER, "f");
        // The outer `if (mode == 1)` and its `*gp = g;` tail, the inner size test and its palette tail, both at once.
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("        Op(g++, 1);\n        *gp = g;\n    } else {"), "{}", out[0]);
        let child = &out[1];
        assert!(
            child.contains("            Op(g++, 2);\n            Op(g++, 0xE7);\n            Op(g++, table[tex]);\n        } else {"),
            "{child}"
        );
        assert!(
            child.contains("            Op(g++, 4);\n            Op(g++, 0xE7);\n            Op(g++, table[tex]);\n        }\n    }\n    *gp = g;"),
            "{child}"
        );
        assert_eq!(child.matches("0xE7").count(), 2, "{child}");
    }

    #[test]
    fn moves_a_tail_in_the_named_function() {
        let src = "void g(int);\nvoid f(int a, int b)\n{\n    if (a) {\n        g(1);\n    } else {\n        g(2);\n    }\n    g(b);\n    b++;\n}\n";
        let out = run(src, "f");
        assert_eq!(out, vec!["void g(int);\nvoid f(int a, int b)\n{\n    if (a) {\n        g(1);\n        g(b);\n        b++;\n    } else {\n        g(2);\n        g(b);\n        b++;\n    }\n}\n".to_string()]);
    }

    #[test]
    fn leaves_chains_jumps_and_shadowed_names_alone() {
        let chain = "void g(int);\nvoid f(int a)\n{\n    if (a == 1) {\n        g(1);\n    } else if (a == 2) {\n        g(2);\n    } else {\n        g(3);\n    }\n    g(a);\n}\n";
        assert!(run(chain, "f").is_empty());
        let ret = "int g(int);\nint f(int a)\n{\n    if (a) {\n        g(1);\n    } else {\n        g(2);\n    }\n    return g(a);\n}\n";
        assert!(run(ret, "f").is_empty());
        let shadow = "void g(int);\nvoid f(int a)\n{\n    int x = a;\n    if (a) {\n        int x = 2;\n        g(x);\n    } else {\n        g(3);\n    }\n    g(x);\n}\n";
        assert!(run(shadow, "f").is_empty());
        let jumps = "void g(int);\nvoid f(int a)\n{\n    while (a) {\n        if (a > 3) {\n            break;\n        } else {\n            g(3);\n        }\n        a--;\n    }\n}\n";
        assert!(run(jumps, "f").is_empty());
    }
}
