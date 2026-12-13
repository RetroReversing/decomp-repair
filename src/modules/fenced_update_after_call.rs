//! Rust-only repair: a local's one-statement update held in a `do { } while (0)` fence before a call that does not read
//! it, written plainly after the call instead.
//!
//! ```text
//! do { timer += 6; } while (0);              f(D_8008B214.x, D_8008B214.y + yOfs, 0x36, 0);
//! f(D_8008B214.x, D_8008B214.y + yOfs,  ->   timer += 6;
//!   0x36, 0);
//! ```
//!
//! A search's fence keeps the update in front of the call's argument loads; the original had it after the call. For a
//! spilled local the update is a reload, an add and a store: after the call in the source, GCC 2.7.2's first scheduler
//! still moves the pseudo's add above the call (a pseudo-only insn may cross it), reload then wraps it in `lw`/`sw`, the
//! second scheduler interleaves the reload with the argument loads, and reorg puts the store in the `jal`'s delay slot,
//! where the target has it. On a 948-instruction N64 menu loop (SN GCC 2.7.2, `-O2`) that took 300 to 20; the fence only
//! dropped scored 500, the fenced update moved after the call 530.
//!
//! Offered for `do { v op= e; } while (0);` (or `v = e;`, `v++;`) whose `v` is a function local never address-taken and
//! whose `e` holds only literals and such locals, directly followed by one expression statement with a call that names
//! neither `v` nor any of them. The children: the update after the call without the fence, then without the fence in
//! place.

use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fenced_update_after_call",
    families: &["fenced_update_after_call"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "fenced_update_after_call";
const LIMIT: usize = 8;
const KEYWORDS: &[&str] = &["if", "else", "for", "while", "do", "switch", "return", "goto", "case", "default", "break", "continue", "sizeof"];

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

/// Whether `name` is declared in the body as a plain local (`T name;`, `T name = ...;`) or is a parameter, never `&name`.
fn plain_local(clean: &[char], opening: usize, lo: usize, hi: usize, name: &str) -> bool {
    let v = esc(name);
    let declared = re(&format!(r"\b{IDENT}\s+{v}\s*[;=,]")).search(&clean[lo..hi], 0).is_some();
    let header_start = clean[..opening].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let parameter = re(&format!(r"\b{v}\s*[,)]")).search(&clean[header_start..opening], 0).is_some();
    let address = re(&format!(r"(?&)\s*{v}\b"));
    let taken = finditer(&address, clean, lo, hi).iter().any(|m| {
        let at = span(m, 0).0;
        let before = clean[lo..at].iter().rev().find(|c| !c.is_whitespace()).copied();
        // a binary `a & v` is no address
        !matches!(before, Some(c) if c.is_alphanumeric() || c == '_' || c == ')' || c == ']')
    });
    (declared || parameter) && !taken
}

/// The expression statement at `start`: past its `;`, when it has no braces, starts with no keyword and holds a call.
fn call_statement(clean: &[char], start: usize, hi: usize) -> Option<usize> {
    let word: String = clean[start..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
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
    let call = re(&format!(r"({IDENT})\s*\("));
    finditer(&call, clean, start, k).iter().any(|m| !KEYWORDS.contains(&s(group(clean, m, 1)).as_str())).then_some(k + 1)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let fence = re(&format!(
        r"\bdo\s*\{{\s*(({IDENT})\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)\s*([^;{{}}]*?)|\+\+|--)\s*;)\s*\}}\s*while\s*\(\s*0\s*\)\s*;"
    ));
    let ident = re(r"\b[A-Za-z_]\w*");
    let mut out: Vec<Text> = vec![];
    for m in finditer(&fence, clean, lo, hi) {
        let (a, b) = span(&m, 0);
        let var = s(group(clean, &m, 2));
        if !plain_local(clean, part.opening, lo, hi, &var) || defines.iter().any(|d| d.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == var)) {
            continue;
        }
        let rhs: Text = m[6].map(|x| clean[x..m[7].unwrap()].to_vec()).unwrap_or_default();
        // the update reads only literals and plain locals: the call cannot change what it computes
        let mut names = vec![var.clone()];
        let mut ok = true;
        for w in ident.find_all(&rhs) {
            let word = s(group(&rhs, &w, 0));
            if word.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                continue;
            }
            if KEYWORDS.contains(&word.as_str()) || !plain_local(clean, part.opening, lo, hi, &word) {
                ok = false;
                break;
            }
            names.push(word);
        }
        // no call, cast, subscript or member: only plain arithmetic on what was named above (a `.` only in no literal)
        let text = s(&rhs);
        if !ok || text.contains(['[', '(', '.']) || text.contains("->") {
            continue;
        }
        let Some(next) = (b..hi).find(|&k| !clean[k].is_whitespace()) else { continue };
        let Some(end) = call_statement(clean, next, hi) else { continue };
        let call_text = &clean[next..end];
        if names.iter().any(|n| re(&format!(r"(?<![\w.>]){}\b", esc(n))).search(call_text, 0).is_some()) {
            continue;
        }
        let (ua, ub) = span(&m, 1);
        let update = s(&source[ua..ub]);
        let update = update.trim();
        let between = s(&source[b..next]);
        let call = s(&source[next..end]);
        // the update after the call, with the whitespace that separated them
        let moved: Edit = (a, end, cs(&format!("{call}{between}{update}")));
        out.push(edit(source, &[moved]));
        out.push(edit(source, &[(a, b, cs(update))]));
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
        "fenced_update_after_call.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 yOfs) {\n    s32 timer;\n    s32 frame;\n\n    timer = 0;\n    while (1) {\n        do { timer += 6; } while (0);\n        g(D_8008B214.x, D_8008B214.y + yOfs, 0x36, 0);\n        if (timer >= 0x10) {\n            frame++;\n        }\n    }\n}\n";

    #[test]
    fn writes_the_update_after_the_call() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 2, "{res:?}");
        let t = s(&res[0].1);
        assert!(t.contains("        g(D_8008B214.x, D_8008B214.y + yOfs, 0x36, 0);\n        timer += 6;\n        if (timer"), "{t}");
        let plain = s(&res[1].1);
        assert!(plain.contains("        timer += 6;\n        g(D_8008B214.x"), "{plain}");
    }

    #[test]
    fn leaves_an_update_the_call_reads_or_that_reads_a_global() {
        let reads = SRC.replace("g(D_8008B214.x, D_8008B214.y + yOfs, 0x36, 0);", "g(timer, 0);");
        assert!(variants(&cs(&reads), &cs("f")).is_empty());
        let global = SRC.replace("do { timer += 6; } while (0);", "do { timer += D_80001234; } while (0);");
        assert!(variants(&cs(&global), &cs("f")).is_empty());
        let address = SRC.replace("    timer = 0;\n", "    timer = 0;\n    h(&timer);\n");
        assert!(variants(&cs(&address), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_fence_before_a_statement_without_a_call() {
        let src = SRC.replace("g(D_8008B214.x, D_8008B214.y + yOfs, 0x36, 0);", "frame = 2;");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
