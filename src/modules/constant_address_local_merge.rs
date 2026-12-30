//! A later local that only reloads the constant address an earlier local of the same type already held, written as that
//! earlier local: `text = BUF; ... text[j] = ' '; ... msg = BUF; f(msg);` becomes `... text = BUF; f(text);`, with the
//! later local's declaration dropped. A second child also drops the function's one-shot `do { ... } while (0);` scopes,
//! because the two edits paid off only together on the function that taught this (see the learnings entry).
//!
//! Why it changes the code (read in SN GCC 2.7.2's sched.c, `birthing_insn_p` and `adjust_priority`): before reload, a
//! set of a pseudo that is set exactly once is "birthing" and gets the launch priority the moment its last in-block user
//! is scheduled, so the first scheduler puts it right before that user. An address loaded at the top of a function whose
//! first user follows a call is therefore moved below the call. Merging the later reload into the same variable gives
//! the pseudo a second set, so it is no longer birthing and stays where the source put it. The merged variable keeps one
//! register for both lifetimes, so the allocation of the rest moves too: a hypothesis to be judged per function.
use std::collections::HashMap;
use std::rc::Rc;

use super::csource::{blank, find};
use super::integer_repair_support::{address_taken, edit, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "constant_address_local_merge";
const UNWRAP: &str = "constant_address_local_merge_unwrap";
const LIMIT: usize = 4;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, UNWRAP],
    needs: &["source", "name"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// Whitespace removed, so `BUF + 4` and `BUF+4` compare equal.
fn squeeze(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

/// The function body's braces: `(open, close)` indices of `{` and its `}` in the clean text.
fn body(clean: &[char], start: usize, end: usize) -> Option<(usize, usize)> {
    let open = (start..end).find(|&i| clean[i] == '{')?;
    let close = (open + 1..end.min(clean.len())).rev().find(|&i| clean[i] == '}')?;
    Some((open, close))
}

/// Brace depth of every index inside the body, 0 for the body's own statements.
fn depths(clean: &[char], open: usize, close: usize) -> Vec<i64> {
    let mut out = vec![0; clean.len()];
    let mut depth = 0i64;
    for i in open + 1..close {
        if clean[i] == '}' {
            depth -= 1;
        }
        out[i] = depth;
        if clean[i] == '{' {
            depth += 1;
        }
    }
    out
}

/// The parameter names (the last identifier of each comma-separated part of the parameter list).
fn parameters(clean: &[char], start: usize, open: usize) -> Vec<String> {
    let head = &clean[start..open];
    let (Some(a), Some(b)) = (head.iter().position(|&c| c == '('), head.iter().rposition(|&c| c == ')')) else {
        return vec![];
    };
    if a >= b {
        return vec![];
    }
    let ident = re(IDENT);
    head[a + 1..b]
        .split(|&c| c == ',')
        .filter_map(|part| ident.find_all(part).last().map(|m| text(group(part, m, 0))))
        .collect()
}

/// A single-declarator pointer local at the body's top level: name, its type (`char*`), and the span of its line.
struct Local {
    name: String,
    kind: String,
    line: (usize, usize),
}

fn locals(clean: &[char], open: usize, close: usize, depth: &[i64]) -> Vec<Local> {
    let declaration = re_m(&format!(
        r"^[ \t]*((?:(?:const|volatile|unsigned|signed|struct|union)\s+)*{IDENT})\s*(\*+)\s*({IDENT})\s*;[ \t]*\n?"
    ));
    finditer(&declaration, clean, open + 1, close)
        .into_iter()
        .filter(|m| depth[span(m, 3).0] == 0)
        .filter(|m| !matches!(text(group(clean, m, 1)).as_str(), "return" | "goto" | "case" | "else" | "do"))
        .map(|m| Local {
            name: text(group(clean, &m, 3)),
            kind: format!("{}{}", squeeze(group(clean, &m, 1)), text(group(clean, &m, 2))),
            line: span(&m, 0),
        })
        .collect()
}

/// Every name a declaration anywhere in the body introduces (more names only make `constant` stricter).
fn declared(clean: &[char], open: usize, close: usize) -> Vec<String> {
    let declaration = re_m(&format!(
        r"^[ \t]*(?:(?:const|volatile|unsigned|signed|struct|union|static|register)\s+)*{IDENT}\s+\**\s*({IDENT})\s*[;=,\[]"
    ));
    finditer(&declaration, clean, open + 1, close).iter().map(|m| text(group(clean, m, 1))).collect()
}

/// `NAME = value;` as a statement of the body's top level: (name span, value, statement end).
struct Assignment {
    name: (usize, usize),
    value: String,
    end: usize,
}

/// The first non-space character before `at` (down to `floor`) and the two after `at`.
fn before(clean: &[char], floor: usize, at: usize) -> Option<char> {
    clean[floor..at].iter().rev().find(|c| !c.is_whitespace()).copied()
}

fn after(clean: &[char], at: usize, ceiling: usize) -> String {
    let rest: String = clean[at..ceiling].iter().collect();
    rest.trim_start().chars().take(2).collect()
}

fn assignments(clean: &[char], open: usize, close: usize, depth: &[i64], name: &str) -> Vec<Assignment> {
    occurrences(clean, name, open + 1, close)
        .into_iter()
        .filter_map(|(a, b)| {
            let next = after(clean, b, close);
            if depth[a] != 0 || !next.starts_with('=') || next == "==" || !matches!(before(clean, open, a), Some(';' | '{' | '}')) {
                return None;
            }
            let equals = (b..close).find(|&i| clean[i] == '=')?;
            let end = (equals..close).find(|&i| clean[i] == ';')?;
            if clean[equals + 1..end].iter().any(|c| *c == '{' || *c == '}') {
                return None;
            }
            Some(Assignment { name: (a, b), value: squeeze(&clean[equals + 1..end]), end: end + 1 })
        })
        .collect()
}

/// Whether the occurrence at `(a, b)` writes the local (an assignment, a compound assignment, or `++`/`--`).
fn writes(clean: &[char], open: usize, close: usize, (a, b): (usize, usize)) -> bool {
    let next = after(clean, b, close);
    let previous: String = clean[open..a].iter().collect::<String>().trim_end().chars().rev().take(2).collect();
    (next.starts_with('=') && next != "==")
        || ["+=", "-=", "|=", "&=", "*=", "/=", "++", "--"].contains(&next.as_str())
        || previous == "++"
        || previous == "--"
}

/// Whether `value` is the same at every point of the function: names that are neither locals nor parameters, numbers,
/// `+ - & ( )`, and pointer casts; no call, read through memory, or side effect.
fn constant(value: &str, own: &[String]) -> bool {
    let chars = cs(value);
    let cast = re(r"\((?:(?:const|volatile|unsigned|signed|struct|union)\s*)*[A-Za-z_]\w*\*+\)");
    let mut plain: Text = vec![];
    let mut at = 0;
    for m in cast.find_all(&chars) {
        plain.extend_from_slice(&chars[at..m[0].unwrap()]);
        plain.push(' ');
        at = m[1].unwrap();
    }
    plain.extend_from_slice(&chars[at..]);
    if plain.is_empty()
        || plain.iter().any(|c| "*[].=;?:<>!|^~%/".contains(*c))
        || squeeze(&plain).contains("++")
        || squeeze(&plain).contains("--")
        || re(&format!(r"{IDENT}\s*\(")).search(&plain, 0).is_some()
    {
        return false;
    }
    let names: Vec<String> = re(IDENT).find_all(&plain).iter().map(|m| text(group(&plain, m, 0))).collect();
    names.iter().any(|n| !n.chars().next().unwrap().is_ascii_digit())
        && names.iter().all(|n| n.starts_with(|c: char| c.is_ascii_digit()) || !own.contains(n))
}

/// Every whole-word occurrence of `name` in `clean[from..to]`.
fn occurrences(clean: &[char], name: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    finditer(&re(&format!(r"\b{name}\b")), clean, from, to).iter().map(|m| span(m, 0)).collect()
}

/// What one local's name alone says, worked out once: asked of every pair, each was a scan of the body, and a 250,000-character
/// source has thousands of pairs.
#[derive(Default)]
struct Facts {
    taken: Option<bool>,
    sets: Option<Rc<Vec<Assignment>>>,
    last: Option<Option<usize>>,
}

struct Function<'a> {
    clean: &'a [char],
    open: usize,
    close: usize,
    depth: &'a [i64],
    facts: HashMap<String, Facts>,
}

impl Function<'_> {
    fn taken(&mut self, name: &str) -> bool {
        let body = &self.clean[self.open..=self.close];
        *self.facts.entry(name.to_string()).or_default().taken.get_or_insert_with(|| address_taken(body, &cs(name)))
    }

    fn sets(&mut self, name: &str) -> Rc<Vec<Assignment>> {
        let (clean, open, close, depth) = (self.clean, self.open, self.close, self.depth);
        self.facts.entry(name.to_string()).or_default().sets.get_or_insert_with(|| Rc::new(assignments(clean, open, close, depth, name))).clone()
    }

    /// Where the body names it last.
    fn last(&mut self, name: &str) -> Option<usize> {
        let (clean, open, close) = (self.clean, self.open, self.close);
        *self.facts.entry(name.to_string()).or_default().last.get_or_insert_with(|| occurrences(clean, name, open + 1, close).last().map(|u| u.0))
    }
}

/// The one statement that gives `late` its value and every place it is named, when it is a local that can go.
fn mergeable(f: &mut Function, own: &[String], late: &Local) -> Option<(Rc<Vec<Assignment>>, Vec<(usize, usize)>)> {
    if f.taken(&late.name) {
        return None;
    }
    let late_sets = f.sets(&late.name);
    let [set] = late_sets.as_slice() else { return None };
    // The later local is first written by this statement, and never written again in any other way.
    let uses = occurrences(f.clean, &late.name, late.line.1, f.close);
    if uses.first().map(|u| u.0) != Some(set.name.0) {
        return None;
    }
    if uses[1..].iter().any(|&u| writes(f.clean, f.open, f.close, u)) {
        return None;
    }
    if !constant(&set.value, own) {
        return None;
    }
    Some((late_sets, uses))
}

/// The merged source for one pair, or `None` when the pair does not qualify.
fn merge(source: &[char], f: &mut Function, early: &Local, late: &Local, set: &Assignment, uses: &[(usize, usize)]) -> Option<Text> {
    if early.name == late.name || early.kind != late.kind || f.taken(&early.name) {
        return None;
    }
    // The earlier local held the same value, set before, and is not mentioned again from the later set on.
    f.sets(&early.name).iter().filter(|e| e.end <= set.name.0).last().filter(|e| e.value == set.value)?;
    if f.last(&early.name).is_some_and(|at| at >= set.name.0) {
        return None;
    }
    let mut edits: Vec<Edit> = vec![(late.line.0, late.line.1, vec![])];
    edits.extend(uses.iter().map(|&(a, b)| (a, b, cs(&early.name))));
    Some(edit(source, &edits))
}

/// The function's one-shot `do { ... } while (0);` scopes without nested braces, `break` or `continue`, unwrapped.
fn unwrap(source: &[char], name: &[char]) -> Option<Text> {
    let (start, end) = find(source, name)?;
    let clean = blank(source);
    let scope = re(r"\bdo\s*\{([^{}]*)\}\s*while\s*\(\s*0\s*\)\s*;");
    let jump = re(r"\b(?:break|continue)\b");
    let edits: Vec<Edit> = finditer(&scope, &clean, start, end)
        .into_iter()
        .filter(|m| jump.search(group(&clean, m, 1), 0).is_none())
        .map(|m| {
            let (a, b) = span(&m, 1);
            let inner: String = source[a..b].iter().collect();
            (m[0].unwrap(), m[1].unwrap(), cs(inner.trim()))
        })
        .collect();
    (!edits.is_empty()).then(|| edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some((open, close)) = body(&clean, start, end) else { return vec![] };
    let depth = depths(&clean, open, close);
    let found = locals(&clean, open, close, &depth);
    let mut own = declared(&clean, open, close);
    own.extend(parameters(&clean, start, open));
    let mut out: Vec<(Text, Text)> = vec![];
    let mut function = Function { clean: &clean, open, close, depth: &depth, facts: HashMap::new() };
    for late in &found {
        let Some((sets, uses)) = mergeable(&mut function, &own, late) else { continue };
        for early in &found {
            if out.len() >= 2 * LIMIT {
                return out;
            }
            let Some(merged) = merge(source, &mut function, early, late, &sets[0], &uses) else { continue };
            if let Some(unwrapped) = unwrap(&merged, name) {
                out.push((cs(UNWRAP), unwrapped));
            }
            out.push((cs(FAMILY), merged));
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "constant_address_local_merge.variants" {
        return None;
    }
    Some(list(&variants(&text_of(args[0]), &text_of(args[1])), |(family, source)| tuple(&[s(family), s(source)])))
}

fn text_of(t: &str) -> Text {
    super::fmt::text(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "#define BUF (base + 0x618)
extern char base[];
void show(s32, char *, s32);
void start(s32 a, s32 b);
s32 f(void) {
    s32 j;
    s32 handle;
    char *text;
    char *msg;

    handle = 3;
    text = BUF;
    do { start(1, 2); } while (0);
    for (j = 0; j < 0x820; j++) {
        text[j] = ' ';
    }
    msg = BUF;
    show(handle, msg, 0);
    do {
        show(handle, msg, 1);
    } while (handle++ < 4);
    return 0;
}
";

    fn run(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f")).into_iter().map(|(f, s)| (text(&f), text(&s))).collect()
    }

    #[test]
    fn merges_the_reload_and_drops_its_declaration() {
        let out = run(SOURCE);
        let merged = &out.iter().find(|(f, _)| f == FAMILY).unwrap().1;
        assert!(!merged.contains("msg"));
        assert!(merged.contains("    text = BUF;\n    show(handle, text, 0);"));
        assert!(merged.contains("show(handle, text, 1);"));
        assert!(merged.contains("do { start(1, 2); } while (0);"));
    }

    #[test]
    fn offers_the_merge_with_the_one_shot_scopes_unwrapped() {
        let out = run(SOURCE);
        let unwrapped = &out.iter().find(|(f, _)| f == UNWRAP).unwrap().1;
        assert!(unwrapped.contains("    text = BUF;\n    start(1, 2);\n    for"));
        assert!(unwrapped.contains("} while (handle++ < 4);"), "a real loop is kept");
        assert!(!unwrapped.contains("msg"));
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn keeps_locals_that_are_still_used_or_hold_other_values() {
        let still_used = SOURCE.replace("show(handle, msg, 0);", "show(handle, msg, text[0]);");
        assert!(run(&still_used).is_empty());
        let other_value = SOURCE.replace("msg = BUF;", "msg = BUF + 4;");
        assert!(run(&other_value).is_empty());
        let other_type = SOURCE.replace("char *msg;", "u8 *msg;");
        assert!(run(&other_type).is_empty());
        let local_value = SOURCE.replace("text = BUF;", "text = base + handle;").replace("msg = BUF;", "msg = base + handle;");
        assert!(run(&local_value).is_empty());
        let call_value = SOURCE.replace("BUF;", "get();");
        assert!(run(&call_value).is_empty());
    }

    #[test]
    fn keeps_a_reload_inside_a_block_or_written_twice() {
        let nested = SOURCE.replace("    msg = BUF;\n", "    if (handle) {\n        msg = BUF;\n    }\n");
        assert!(run(&nested).is_empty());
        let twice = SOURCE.replace("show(handle, msg, 0);", "msg += 1; show(handle, msg, 0);");
        assert!(run(&twice).is_empty());
        let addressed = SOURCE.replace("show(handle, msg, 0);", "show(handle, *&msg, 0);");
        assert!(run(&addressed).is_empty());
    }

    #[test]
    fn dispatch_answers_its_own_name_only() {
        assert!(dispatch("constant_address_local_merge.variants", &[SOURCE, "f"]).is_some());
        assert!(dispatch("other.variants", &[SOURCE, "f"]).is_none());
    }
}
