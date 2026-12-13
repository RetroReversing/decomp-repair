//! Rust-only repair: the call after a two-arm `if`/`else` that reads values both arms set, made at the end of each arm,
//! with those values declared in each arm (one short local per arm) and m2c's sign-bias halving written as `/ 2`.
//!
//! ```text
//! s32 x;                                            (gone)
//! s32 y;                                            (gone)
//! if (slide >= 0) {                                 if (slide >= 0) {
//!     y = pos + yOfs;                                   s32 x;
//!     x = slide + (x = (s32)((u32)slide >> 31));        s32 y;
//!     x >>= 1;                                          y = pos + yOfs;
//!     f(0x20, y, 0x32, x);                    ->        x = slide / 2;
//! } else {                                              f(0x20, y, 0x32, x);
//!     y = pos + yOfs;                                   f(0x10B, y, 0x32, x);
//!     x = slide + 0x1F;                             } else {
//!     x += (s32)((u32)x >> 31);                         s32 x;
//!     x >>= 1;                                          s32 y;
//!     f(0x20, y, 0x32, x);                              y = pos + yOfs;
//! }                                                     x = (slide + 0x1F) / 2;
//! f(0x10B, y, 0x32, x);                                 f(0x20, y, 0x32, x);
//!                                                       f(0x10B, y, 0x32, x);
//!                                                   }
//! ```
//!
//! GCC 2.7.2's first scheduler (`sched.c`) launches an insn whose destination is set exactly once as soon as it is ready
//! (`birthing_insn_p`), which, scheduling backwards, puts it right before its use. A value that both arms set is one pseudo
//! with two sets, so the arms' arithmetic keeps the source order and the argument moves follow it; a value declared in each
//! arm and computed by one `/ 2` (the compiler's own temporaries, each set once) is launched late, so `move $a1`/`li $a2`
//! come first and the halving sits right before the call: the target's order, and jump2 then cross-jumps the shared
//! `sra`/`jal` tail. On a 948-instruction N64 menu loop (SN GCC 2.7.2, `-O2`) the three edits together took 695 to 300
//! (to 305 with one arm's operands left swapped); the call moved alone scored 2380, the halving alone 830, the per-arm
//! locals with m2c's shift spelling 1180.
//!
//! Offered for an `if (...) { ... } else { ... }` followed directly by one expression statement holding a call, whose
//! function-scope locals (`T name;`, never `&name`, not named by a `#define`) are mentioned only in the two arms and that
//! statement, and are first written by a plain `name =` at each arm's top level. The children: everything at once with
//! both arms' assignments of a shared operand-swapped sum (`a + b`, `b + a`) spelled like the later arm, then the same
//! with the spelling left alone, with the earlier arm's spelling, and the move with the per-arm locals but no halving.

use super::integer_repair_support::{edit, view_with_defines, defines_mention, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_tail_call_locals",
    families: &["arm_tail_call_locals"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "arm_tail_call_locals";
const LIMIT: usize = 6;
const KEYWORDS: &[&str] = &["if", "else", "for", "while", "do", "switch", "return", "goto", "case", "default", "break", "continue"];

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

fn mention(v: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}\b", esc(v)))
}

/// The arm (open brace, past its close) whose body is `clean[open+1..close-1]`.
#[derive(Clone, Copy)]
struct Arm {
    open: usize,
    close: usize,
}

/// One site: the two arms, the tail statement (start, past its `;`), and the locals it moves into the arms.
struct Site {
    then: Arm,
    other: Arm,
    tail: (usize, usize),
    locals: Vec<(String, (usize, usize))>,
}

/// Whether `at` (inside the block opened at `open`) is at that block's own top level and starts a statement.
fn statement_start(clean: &[char], open: usize, at: usize) -> bool {
    let (mut depth, mut parens) = (0i64, 0i64);
    for &c in &clean[open + 1..at] {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            '(' => parens += 1,
            ')' => parens -= 1,
            _ => {}
        }
    }
    if depth != 0 || parens != 0 {
        return false;
    }
    let before = clean[open..at].iter().rev().find(|c| !c.is_whitespace()).copied();
    matches!(before, Some(';') | Some('{') | Some('}'))
}

/// The expression statement starting at `start`: past its `;`, when it has no braces and holds a call.
fn tail_statement(clean: &[char], start: usize, hi: usize) -> Option<usize> {
    let word: String = clean[start..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
    if word.is_empty() && clean.get(start) != Some(&'(') && clean.get(start) != Some(&'*') {
        return None;
    }
    if KEYWORDS.contains(&word.as_str()) {
        return None;
    }
    let mut depth = 0i64;
    let mut k = start;
    while k < hi {
        match clean[k] {
            '(' => depth += 1,
            ')' => depth -= 1,
            '{' | '}' => return None,
            ';' if depth == 0 => break,
            _ => {}
        }
        k += 1;
    }
    if k >= hi {
        return None;
    }
    let call = re(&format!(r"{IDENT}\s*\("));
    let found = finditer(&call, clean, start, k).iter().any(|m| {
        let name = s(&clean[span(m, 0).0..span(m, 0).1]);
        let name = name.trim_end_matches(|c: char| c == '(' || c.is_whitespace());
        !matches!(name, "sizeof")
    });
    found.then_some(k + 1)
}

/// Function-scope `T name;` lines (one name each, at the body's own top level): name -> (line start, past newline).
fn scalar_decls(clean: &[char], lo: usize, hi: usize) -> Vec<(String, (usize, usize))> {
    let decl = re_m(&format!(r"^[ \t]*(?:(?:unsigned|signed|const|volatile)\s+)*{IDENT}\s*\**\s*({IDENT})\s*;[ \t]*\n"));
    let mut out = vec![];
    for m in finditer(&decl, clean, lo, hi) {
        let (a, b) = span(&m, 0);
        let depth = clean[lo..a].iter().fold(0i64, |d, &c| d + (c == '{') as i64 - (c == '}') as i64);
        if depth != 0 {
            continue;
        }
        let first: String = clean[a..b].iter().collect::<String>().trim().split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("").to_string();
        if KEYWORDS.contains(&first.as_str()) || first == "typedef" || first == "static" || first == "extern" {
            continue;
        }
        out.push((s(group(clean, &m, 1)), (a, b)));
    }
    out
}

fn sites(clean: &[char], lo: usize, hi: usize, defines: &[String]) -> Vec<Site> {
    let decls = scalar_decls(clean, lo, hi);
    let mut out = vec![];
    for m in finditer(&re(r"\belse\s*\{"), clean, lo, hi) {
        let (else_at, open_past) = span(&m, 0);
        let other_open = open_past - 1;
        let Some(other_close) = close(clean, other_open, '{', '}') else { continue };
        let before = clean[lo..else_at].iter().rposition(|c| !c.is_whitespace()).map(|k| lo + k);
        let Some(then_last) = before else { continue };
        if clean[then_last] != '}' {
            continue;
        }
        // the `{` that the `}` before `else` closes, after an `if (...)`
        let mut depth = 0i64;
        let mut then_open = None;
        for k in (lo..=then_last).rev() {
            match clean[k] {
                '}' => depth += 1,
                '{' => {
                    depth -= 1;
                    if depth == 0 {
                        then_open = Some(k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(then_open) = then_open else { continue };
        if clean[lo..then_open].iter().rev().find(|c| !c.is_whitespace()) != Some(&')') {
            continue;
        }
        let Some(tail_start) = (other_close..hi).find(|&k| !clean[k].is_whitespace()) else { continue };
        let Some(tail_end) = tail_statement(clean, tail_start, hi) else { continue };
        let then = Arm { open: then_open, close: then_last + 1 };
        let other = Arm { open: other_open, close: other_close };
        let mut locals = vec![];
        for (name, line) in &decls {
            let finder = mention(name);
            let hits: Vec<usize> = finditer(&finder, clean, lo, hi).iter().map(|m| span(m, 0).0).filter(|&p| p < line.0 || p >= line.1).collect();
            if !hits.iter().any(|&p| tail_start <= p && p < tail_end) {
                continue;
            }
            let inside = |p: usize| (then.open < p && p < then.close) || (other.open < p && p < other.close) || (tail_start <= p && p < tail_end);
            if !hits.iter().all(|&p| inside(p)) || defines_mention(defines, name) {
                continue;
            }
            if !finditer(&re(&format!(r"(?&)\s*{}\b", esc(name))), clean, lo, hi).is_empty() {
                continue;
            }
            let assign = re(&format!(r"{}\s*=(?!=)", esc(name)));
            let first_write = |arm: Arm| {
                hits.iter().filter(|&&p| arm.open < p && p < arm.close).min().is_some_and(|&p| assign.match_at(clean, p).is_some() && statement_start(clean, arm.open, p))
            };
            if first_write(then) && first_write(other) {
                locals.push((name.clone(), *line));
            }
        }
        if !locals.is_empty() {
            out.push(Site { then, other, tail: (tail_start, tail_end), locals });
        }
    }
    out
}

/// `a + b` as its two operands (outer parentheses around each dropped), when the text is one plain sum of two atoms.
fn sum_operands(text: &str) -> Option<(String, String)> {
    let t = text.trim();
    let parts: Vec<&str> = t.split('+').collect();
    if parts.len() != 2 {
        return None;
    }
    let atom = |p: &str| {
        let p = p.trim();
        let p = p.strip_prefix('(').and_then(|q| q.strip_suffix(')')).unwrap_or(p).trim();
        (!p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_')).then(|| p.to_string())
    };
    Some((atom(parts[0])?, atom(parts[1])?))
}

/// The halving edits (offsets into the source) for `name` inside `arm`: m2c's sign-bias forms of `e / 2`.
fn halvings(clean: &[char], source: &[char], arm: Arm, name: &str) -> Vec<Edit> {
    let v = esc(name);
    let cast = r"(?:\(\s*(?:s32|int|signed\s+int)\s*\)\s*)?";
    // `x = e + (x = (s32)((u32)e >> 31)); x >>= 1;`
    let one = re(&format!(
        r"\b{v}\s*=\s*({IDENT})\s*\+\s*\(\s*{v}\s*=\s*{cast}\(\s*\(\s*u32\s*\)\s*({IDENT})\s*>>\s*31\s*\)\s*\)\s*;\s*{v}\s*>>=\s*1\s*;"
    ));
    // `x = e; x += (s32)((u32)x >> 31); x >>= 1;`
    let three = re(&format!(
        r"\b{v}\s*=\s*([^;{{}}=]+?)\s*;\s*{v}\s*\+=\s*{cast}\(?\s*\(\s*u32\s*\)\s*{v}\s*>>\s*31\s*\)?\s*;\s*{v}\s*>>=\s*1\s*;"
    ));
    let mut out = vec![];
    for m in finditer(&one, clean, arm.open + 1, arm.close - 1) {
        let (a, b) = span(&m, 0);
        if !statement_start(clean, arm.open, a) || group(clean, &m, 1) != group(clean, &m, 2) {
            continue;
        }
        out.push((a, b, cs(&format!("{name} = {} / 2;", s(group(clean, &m, 1))))));
    }
    for m in finditer(&three, clean, arm.open + 1, arm.close - 1) {
        let (a, b) = span(&m, 0);
        if !statement_start(clean, arm.open, a) || out.iter().any(|e| e.0 < b && a < e.1) {
            continue;
        }
        let (ea, eb) = span(&m, 1);
        let e = s(&source[ea..eb]);
        let e = e.trim();
        let atom = e.chars().all(|c| c.is_alphanumeric() || c == '_');
        let e = if atom { e.to_string() } else { format!("({e})") };
        out.push((a, b, cs(&format!("{name} = {e} / 2;"))));
    }
    out
}

/// The first plain `name = ...;` at the arm's top level: (start of the right side, its `;`).
fn first_assignment(clean: &[char], arm: Arm, name: &str) -> Option<(usize, usize)> {
    let assign = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*", esc(name)));
    for m in finditer(&assign, clean, arm.open + 1, arm.close - 1) {
        let (a, b) = span(&m, 0);
        if !statement_start(clean, arm.open, a) {
            continue;
        }
        let semi = (b..arm.close).find(|&k| clean[k] == ';')?;
        return Some((b, semi));
    }
    None
}

/// The indentation of the arm's statements (that of its first line after the brace), or four spaces past the brace line's.
fn arm_indent(source: &[char], arm: Arm) -> String {
    let after = &source[arm.open + 1..arm.close];
    if let Some(nl) = after.iter().position(|&c| c == '\n') {
        let line: String = after[nl + 1..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
        if !line.is_empty() {
            return line;
        }
    }
    let start = source[..arm.open].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let base: String = source[start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    format!("{base}    ")
}

/// `spelling`: 0 keeps each arm's own, 1 copies the later arm's operand order into the earlier, 2 the reverse.
fn rewrite(part_source: &[char], clean: &[char], site: &Site, halve: bool, spelling: u8) -> Option<Text> {
    let source = part_source;
    let mut edits: Vec<Edit> = vec![];
    for (_, line) in &site.locals {
        edits.push((line.0, line.1, vec![]));
    }
    let tail_text = s(&source[site.tail.0..site.tail.1]);
    let decl_text = |name: &str, line: (usize, usize)| -> String {
        let t = s(&source[line.0..line.1]);
        let t = t.trim().to_string();
        let _ = name;
        t
    };
    for arm in [site.then, site.other] {
        let indent = arm_indent(source, arm);
        let decls: String = site.locals.iter().map(|(n, l)| format!("\n{indent}{}", decl_text(n, *l))).collect();
        edits.push((arm.open + 1, arm.open + 1, cs(&decls)));
        if halve {
            for (name, _) in &site.locals {
                edits.extend(halvings(clean, source, arm, name));
            }
        }
        let last = (arm.open + 1..arm.close - 1).rev().find(|&k| !clean[k].is_whitespace())?;
        edits.push((last + 1, last + 1, cs(&format!("\n{indent}{tail_text}"))));
    }
    if spelling != 0 {
        for (name, _) in &site.locals {
            let (Some(a), Some(b)) = (first_assignment(clean, site.then, name), first_assignment(clean, site.other, name)) else { continue };
            let (ta, tb) = (s(&source[a.0..a.1]), s(&source[b.0..b.1]));
            let (Some(sa), Some(sb)) = (sum_operands(&ta), sum_operands(&tb)) else { continue };
            if ta.trim() == tb.trim() || !(sa.0 == sb.1 && sa.1 == sb.0 || sa == sb) {
                continue;
            }
            // an assignment a halving already rewrites is left alone
            if edits.iter().any(|e| e.0 <= a.0 && a.1 <= e.1 && e.0 != e.1) || edits.iter().any(|e| e.0 <= b.0 && b.1 <= e.1 && e.0 != e.1) {
                continue;
            }
            if spelling == 1 {
                edits.push((a.0, a.1, cs(tb.trim())));
            } else {
                edits.push((b.0, b.1, cs(ta.trim())));
            }
        }
    }
    // the statement itself, with its own line when it has one
    let line_start = source[..site.tail.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let own_line = source[line_start..site.tail.0].iter().all(|c| *c == ' ' || *c == '\t') && source.get(site.tail.1) == Some(&'\n');
    if own_line {
        edits.push((line_start, site.tail.1 + 1, vec![]));
    } else {
        edits.push((site.other.close, site.tail.1, vec![]));
    }
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let mut out: Vec<Text> = vec![];
    for site in sites(clean, lo, hi, &defines) {
        for (halve, spelling) in [(true, 1u8), (true, 0), (true, 2), (false, 0)] {
            if let Some(t) = rewrite(source, clean, &site, halve, spelling) {
                out.push(t);
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_tail_call_locals.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 slide, s32 pos, s32 yOfs) {\n    s32 x;\n    s32 y;\n\n    while (pos) {\n        if (slide >= 0) {\n            y = (yOfs) + (pos);\n            x = slide + (x = (s32)((u32)slide >> 31));\n            x >>= 1;\n            g(0x20, y, 0x32, x);\n        } else {\n            y = pos + yOfs;\n            x = slide + 0x1F;\n            x += (s32)((u32)x >> 31);\n            x >>= 1;\n            g(0x20, y, 0x32, x);\n        }\n        g(0x10B, y, 0x32, x);\n        h();\n    }\n}\n";

    #[test]
    fn moves_the_call_into_both_arms_with_arm_locals_and_divisions() {
        let res = variants(&cs(SRC), &cs("f"));
        assert!(!res.is_empty(), "{res:?}");
        let t = s(&res[0].1);
        let want = "        if (slide >= 0) {\n            s32 x;\n            s32 y;\n            y = pos + yOfs;\n            x = slide / 2;\n            g(0x20, y, 0x32, x);\n            g(0x10B, y, 0x32, x);\n        } else {\n            s32 x;\n            s32 y;\n            y = pos + yOfs;\n            x = (slide + 0x1F) / 2;\n            g(0x20, y, 0x32, x);\n            g(0x10B, y, 0x32, x);\n        }\n        h();\n";
        assert!(t.contains(want), "{t}");
        assert!(!t.contains("    s32 x;\n    s32 y;\n\n    while"), "{t}");
        // the spelling left alone, and the move without the halving
        assert!(res.iter().any(|(_, v)| s(v).contains("            y = (yOfs) + (pos);\n            x = slide / 2;")));
        assert!(res.iter().any(|(_, v)| s(v).contains("            x >>= 1;\n            g(0x20, y, 0x32, x);\n            g(0x10B, y, 0x32, x);")));
    }

    #[test]
    fn leaves_a_value_read_after_the_call() {
        let src = SRC.replace("        h();\n", "        h(x);\n");
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().all(|(_, t)| !s(t).contains("            s32 x;") && s(t).contains("    s32 x;\n")), "{res:?}");
    }

    #[test]
    fn leaves_an_arm_that_reads_before_it_writes() {
        let src = SRC.replace("            y = pos + yOfs;\n            x = slide + 0x1F;", "            y = pos + x;\n            x = slide + 0x1F;");
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().all(|(_, t)| !s(t).contains("            s32 x;")), "{res:?}");
    }

    #[test]
    fn runs_on_a_body_with_a_define() {
        let src = SRC.replace("    s32 y;\n\n", "    s32 y;\n#define D (*p)\n\n");
        assert!(!variants(&cs(&src), &cs("f")).is_empty());
        let named = SRC.replace("    s32 y;\n\n", "    s32 y;\n#define D (x)\n\n");
        assert!(variants(&cs(&named), &cs("f")).iter().all(|(_, t)| !s(t).contains("            s32 x;")));
    }
}
