//! Rust-only repair: a run of statements that reach one element of a global record array by a constant index
//! (`A[5].x`, `&A[5]`, `&A[5].hx`) rewritten through one pointer local assigned at the head of the run
//! (`p = &A[5];` then `p->x`, `p`, `&p->hx`), reusing that one pointer for each later run (`p = &A[1];`).
//!
//! GCC 2.7.2 (SN64 2.7.2, `-O2`) folds a constant-index element access to an absolute address: every `A[5].f` is
//! its own `lui; lw %lo(A+off)`, and cse relates the constant addresses to one base only within a block. A
//! pointer local is a pseudo the game keeps in a saved register across the calls of the run (`addiu $s0, $s0,
//! %lo(A+0x294)` once, then `lw 0x10($s0)` and `move $a0, $s0`), and in later blocks its known value is not
//! folded back, so the loads stay register-relative. When the game reused one pointer variable for several
//! elements, its base is unknown at each join, which also keeps sched's dependence on the struct stores the
//! target has. Separate pointers per run gave 1755 where the one reused pointer gave 0.
//!
//! Evidence: a 1206-instruction N64 actor update (SN64 GCC 2.7.2, `-G0 -mips3 -O2`). Its draft read the player
//! record, a second actor and a sixth by constant index throughout; three steps of this family took 21905 ->
//! 13290 -> 6675 -> 2765, and the rest of the match was unrelated (a temp and two branch polarities). Each child
//! inserts `PTR = &ARR[K];` before one statement that reaches `ARR[K]` and rewrites the element in the statements
//! that assignment dominates, either to the end of the function (`block`) or until a sibling statement reaches
//! another element (`sibling`); with `rel`, `&ARR[K + d]` becomes `&PTR[d]` too. An existing pointer of the same
//! type that is only ever assigned `&ARR[K]` is reused: a use whose known value the new assignment would change is
//! written back as the element it held. The function must be straight-line braced `if`/`else` code (no loops,
//! labels or `switch`), so "assigned before and dominating" is a fact of the block nesting.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "record_run_pointer",
    families: &["record_run_pointer"],
    needs: &["source", "name"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "record_run_pointer";
const LIMIT: usize = 32;
const FRESH: &str = "rec";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const SCALARS: [&str; 18] = [
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "char", "short", "int", "long", "float",
    "double", "void", "unsigned",
];

type Text = Vec<char>;
/// The value a pointer is known to hold before a line: the array, the index and the line that assigned it.
type Known = Option<(String, i64, usize)>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    t.chars().map(|c| if c.is_alphanumeric() || c == '_' { c.to_string() } else { format!("\\{c}") }).collect()
}

fn number(t: &[char]) -> Option<i64> {
    let t = st(t);
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn grp(t: &[char], m: &[Option<usize>], k: usize) -> Option<Text> {
    Some(t[m.get(2 * k).copied().flatten()?..m.get(2 * k + 1).copied().flatten()?].to_vec())
}

/// Every match of `r` in `line` replaced by `f`'s text; `None` when `f` refuses one.
fn sub(r: &Regex, line: &[char], mut f: impl FnMut(&[Option<usize>]) -> Option<Text>) -> Option<Text> {
    let (mut out, mut at) = (vec![], 0);
    for m in r.find_all(line) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&line[at..s]);
        out.extend(f(&m)?);
        at = e;
    }
    out.extend_from_slice(&line[at..]);
    Some(out)
}

fn trim(t: &[char]) -> &[char] {
    let a = t.iter().position(|c| !c.is_whitespace()).unwrap_or(t.len());
    let b = t.iter().rposition(|c| !c.is_whitespace()).map_or(a, |b| b + 1);
    &t[a..b.max(a)]
}

/// The block path where each line's first statement runs (ids of the open braces around it), and whether the
/// line starts a statement (not a continuation, an `else` or a lone brace).
fn shape(lines: &[Text]) -> (Vec<Vec<usize>>, Vec<bool>) {
    let (mut stack, mut next) = (vec![0usize], 1usize);
    let (mut paths, mut starts) = (vec![], vec![]);
    let mut ended = true;
    for line in lines {
        let s = trim(line);
        let mut i = 0;
        while i < s.len() && (s[i] == '}' || s[i].is_whitespace()) {
            if s[i] == '}' {
                stack.pop();
            }
            i += 1;
        }
        paths.push(stack.clone());
        let rest = &s[i..];
        let is_else = rest.starts_with(&['e', 'l', 's', 'e']) && rest.get(4).is_none_or(|c| !(c.is_alphanumeric() || *c == '_'));
        starts.push(ended && !rest.is_empty() && !is_else && rest[0] != '{');
        for &c in rest {
            if c == '{' {
                stack.push(next);
                next += 1;
            } else if c == '}' {
                stack.pop();
            }
        }
        if !s.is_empty() {
            ended = matches!(s.last(), Some(';') | Some('{') | Some('}'));
        }
    }
    (paths, starts)
}

/// The last line of the statement that starts at `i` (its braces closed).
fn statement_end(lines: &[Text], i: usize) -> usize {
    let mut depth = 0i64;
    for (j, line) in lines.iter().enumerate().skip(i) {
        for &c in line {
            depth += (c == '{') as i64 - (c == '}') as i64;
        }
        if depth <= 0 && matches!(trim(line).last(), Some(';') | Some('}')) {
            return j;
        }
    }
    lines.len() - 1
}

fn statement(lines: &[Text], i: usize) -> Text {
    let mut out = vec![];
    for line in &lines[i..=statement_end(lines, i)] {
        out.extend_from_slice(line);
        out.push('\n');
    }
    out
}

fn dominates(paths: &[Vec<usize>], a: usize, l: usize) -> bool {
    a < l && paths[l].starts_with(&paths[a])
}

fn assignment(ptr: &str) -> Regex {
    re(&format!(r"^\s*{}\s*=\s*&\s*({IDENT})\s*\[\s*({NUM})\s*\]\s*;\s*$", esc(ptr)))
}

/// The pointer's known value before each line.
fn knowns(lines: &[Text], paths: &[Vec<usize>], ptr: &str) -> Vec<Known> {
    let set = assignment(ptr);
    let assigns: Vec<(usize, String, i64)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let m = set.match_at(l, 0)?;
            Some((i, st(&grp(l, &m, 1)?), number(&grp(l, &m, 2)?)?))
        })
        .collect();
    (0..lines.len())
        .map(|l| {
            let mut value: Known = None;
            for (a, arr, k) in &assigns {
                if *a >= l {
                    break;
                }
                value = if dominates(paths, *a, l) { Some((arr.clone(), *k, *a)) } else { None };
            }
            value
        })
        .collect()
}

struct Body {
    /// The source's body lines and the same lines with comments blanked.
    src: Vec<Text>,
    clean: Vec<Text>,
    paths: Vec<Vec<usize>>,
    starts: Vec<bool>,
}

/// Straight-line braced code: no loops, `switch`, `goto` or labels, and every `if`/`else` body in braces.
fn structured(body: &[char]) -> bool {
    if re(r"\b(?:for|while|do|switch|goto|case|default)\b").search(body, 0).is_some() {
        return false;
    }
    if re(&format!(r"(?m)^\s*{IDENT}\s*:(?!:)")).search(body, 0).is_some() {
        return false;
    }
    let iff = re(r"\bif\s*\(");
    for m in iff.find_all(body) {
        let mut depth = 0i64;
        let mut i = m[1].unwrap() - 1;
        while i < body.len() {
            depth += (body[i] == '(') as i64 - (body[i] == ')') as i64;
            if depth == 0 {
                break;
            }
            i += 1;
        }
        let next = body[(i + 1).min(body.len())..].iter().find(|c| !c.is_whitespace());
        if next != Some(&'{') {
            return false;
        }
    }
    for m in re(r"\belse\b\s*(\S)").find_all(body) {
        let c = body[m[2].unwrap()];
        if c != '{' && !(c == 'i' && body.get(m[2].unwrap() + 1) == Some(&'f')) {
            return false;
        }
    }
    true
}

/// `extern TYPE NAME[...];` for record types: `(name, type)`.
fn record_arrays(text: &[char]) -> Vec<(String, String)> {
    let r = re(&format!(r"\bextern\s+((?:struct\s+)?{IDENT})\s+({IDENT})\s*\[[^\]\n]*\]\s*;"));
    let mut out: Vec<(String, String)> = vec![];
    for m in r.find_all(text) {
        let kind = st(&grp(text, &m, 1).unwrap());
        let name = st(&grp(text, &m, 2).unwrap());
        if SCALARS.contains(&kind.as_str()) || out.iter().any(|(n, _)| *n == name) {
            continue;
        }
        out.push((name, kind));
    }
    out
}

/// A pointer local of `kind` that is only ever assigned `&ARR[K]` and never has its address taken.
fn reusable(body: &Body, ptr: &str, arr: &str) -> bool {
    let set = assignment(ptr);
    let p = esc(ptr);
    let write = re(&format!(r"(?<![\w.>]){p}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{p}\b|(?&)\s*{p}\b(?!\s*(?:->|\[))"));
    let decl = re(&format!(r"^\s*(?:struct\s+)?{IDENT}\s*\*\s*{p}\s*;\s*$"));
    for line in &body.clean {
        if decl.match_at(line, 0).is_some() {
            continue;
        }
        if let Some(m) = set.match_at(line, 0) {
            if st(&grp(line, &m, 1).unwrap()) != arr {
                return false;
            }
            continue;
        }
        if write.search(line, 0).is_some() {
            return false;
        }
    }
    true
}

fn element_rx(arr: &str) -> Regex {
    re(&format!(r"(?:(?<!&)(&)\s*)?(?<![\w.>]){}\s*\[\s*({NUM})\s*\](\s*\.)?", esc(arr)))
}

fn use_rx(ptr: &str) -> Regex {
    re(&format!(r"(?:(?<![&\w])(&)\s*|(?<![\w)\]])(\*)\s*)?(?<![\w.>]){}\b(?:(\s*->)|\s*\[\s*({NUM})\s*\])?", esc(ptr)))
}

struct Child {
    text: Text,
    converted: usize,
}

#[allow(clippy::too_many_arguments)]
fn child(source: &[char], open_line: usize, body: &Body, arr: &str, kind: &str, ptr: &str, fresh: bool, at: usize, k: i64, sibling: bool, rel: bool) -> Option<Child> {
    let indent: Text = body.src[at].iter().take_while(|c| c.is_whitespace()).copied().collect();
    let mut set_line = indent.clone();
    set_line.extend(cs(&format!("{ptr} = &{arr}[{k}];")));
    let insert = |v: &[Text], x: Text| -> Vec<Text> {
        let mut out = v[..at].to_vec();
        out.push(x);
        out.extend_from_slice(&v[at..]);
        out
    };
    let mut src = insert(&body.src, set_line.clone());
    let clean = insert(&body.clean, set_line);
    let mut paths = body.paths.clone();
    paths.insert(at, body.paths[at].clone());
    let mut starts = body.starts.clone();
    starts.insert(at, true);
    let mut old = knowns(&body.clean, &body.paths, ptr);
    old.insert(at, None);
    let new = knowns(&clean, &paths, ptr);
    let mut stop = clean.len();
    if sibling {
        let element = element_rx(arr);
        for j in at + 2..clean.len() {
            if !paths[j].starts_with(&paths[at]) {
                stop = j;
                break;
            }
            if starts[j] && paths[j] == paths[at] {
                let text = statement(&clean, j);
                let ks: Vec<i64> = element.find_all(&text).iter().filter_map(|m| number(&grp(&text, m, 2)?)).collect();
                if ks.iter().any(|&x| x != k) {
                    stop = j;
                    break;
                }
            }
        }
    }
    let set = assignment(ptr);
    let decl = re(&format!(r"^\s*(?:struct\s+)?{IDENT}\s*\*\s*{}\s*;\s*$", esc(ptr)));
    let uses = use_rx(ptr);
    let element = element_rx(arr);
    let mut converted = 0usize;
    for j in 0..clean.len() {
        if j == at || set.match_at(&clean[j], 0).is_some() || decl.match_at(&clean[j], 0).is_some() {
            continue;
        }
        // A use whose value the new assignment changes is written back as the element it held.
        let mut line = clean[j].clone();
        let mut source_line = src[j].clone();
        if uses.search(&line, 0).is_some() {
            if new[j].as_ref().map(|v| (&v.0, v.1)) != old[j].as_ref().map(|v| (&v.0, v.1)) {
                let (a, base, _) = old[j].clone()?;
                let back = |m: &[Option<usize>], l: &[char]| -> Option<Text> {
                    let amp = m[2].is_some();
                    let star = m[4].is_some();
                    let arrow = m[6].is_some();
                    let index = match grp(l, m, 4) {
                        Some(t) => Some(number(&t)?),
                        None => None,
                    };
                    let star_text = if star { "*" } else { "" };
                    Some(cs(&if arrow {
                        format!("{}{star_text}{a}[{base}].", if amp { "&" } else { "" })
                    } else if let Some(d) = index {
                        format!("{}{star_text}{a}[{}]", if amp { "&" } else { "" }, base + d)
                    } else if star {
                        format!("{a}[{base}]")
                    } else if amp {
                        return None;
                    } else {
                        format!("&{a}[{base}]")
                    }))
                };
                let l2 = line.clone();
                line = sub(&uses, &l2, |m| back(m, &l2))?;
                let s2 = source_line.clone();
                source_line = sub(&uses, &s2, |m| back(m, &s2))?;
            } else if old[j].is_none() {
                return None;
            }
        }
        if at < j && j < stop {
            if let Some((a, kk, _)) = &new[j] {
                if a == arr {
                    let mut count = 0usize;
                    let mut conv = |m: &[Option<usize>], l: &[char]| -> Option<Text> {
                        let n = number(&grp(l, m, 2)?)?;
                        let amp = m[2].is_some();
                        let dot = m[6].is_some();
                        let whole = l[m[0]?..m[1]?].to_vec();
                        if n == *kk {
                            count += 1;
                            return Some(cs(&if dot {
                                format!("{}{ptr}->", if amp { "&" } else { "" })
                            } else if amp {
                                ptr.to_string()
                            } else {
                                format!("*{ptr}")
                            }));
                        }
                        if rel && amp && !dot && n > *kk && n - *kk <= 3 {
                            count += 1;
                            return Some(cs(&format!("&{ptr}[{}]", n - *kk)));
                        }
                        Some(whole)
                    };
                    let l2 = line.clone();
                    line = sub(&element, &l2, |m| conv(m, &l2))?;
                    converted += count;
                    let mut ignore = 0usize;
                    let s2 = source_line.clone();
                    let mut conv2 = |m: &[Option<usize>], l: &[char]| -> Option<Text> {
                        let n = number(&grp(l, m, 2)?)?;
                        let amp = m[2].is_some();
                        let dot = m[6].is_some();
                        if n == *kk {
                            ignore += 1;
                            return Some(cs(&if dot {
                                format!("{}{ptr}->", if amp { "&" } else { "" })
                            } else if amp {
                                ptr.to_string()
                            } else {
                                format!("*{ptr}")
                            }));
                        }
                        if rel && amp && !dot && n > *kk && n - *kk <= 3 {
                            return Some(cs(&format!("&{ptr}[{}]", n - *kk)));
                        }
                        Some(l[m[0]?..m[1]?].to_vec())
                    };
                    source_line = sub(&element, &s2, |m| conv2(m, &s2))?;
                }
            }
        }
        src[j] = source_line;
        let _ = line;
    }
    if converted == 0 {
        return None;
    }
    // Drop assignments nothing reads.
    let rewritten_clean: Vec<Text> = src.clone();
    let after = knowns(&rewritten_clean, &paths, ptr);
    let bare = re(&format!(r"(?<![\w.>]){}\b", esc(ptr)));
    let mut used = std::collections::BTreeSet::new();
    for (j, line) in rewritten_clean.iter().enumerate() {
        if set.match_at(line, 0).is_some() || decl.match_at(line, 0).is_some() {
            continue;
        }
        if bare.search(line, 0).is_some() {
            used.insert(after[j].as_ref()?.2);
        }
    }
    let mut body_text: Text = vec![];
    for (j, line) in src.iter().enumerate() {
        if set.match_at(line, 0).is_some() && !used.contains(&j) {
            continue;
        }
        if j > 0 {
            body_text.push('\n');
        }
        body_text.extend_from_slice(line);
        if j == 0 && fresh {
            body_text.extend(cs(&format!("\n    {kind} *{ptr};")));
        }
    }
    let mut text = source[..open_line].to_vec();
    text.extend(body_text);
    Some(Child { text, converted })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let body = &part.clean[body_start..body_end];
    if !structured(body) {
        return vec![];
    }
    let split = |t: &[char]| -> Vec<Text> { t.split(|&c| c == '\n').map(|l| l.to_vec()).collect() };
    let src_lines = split(&source[body_start..body_end]);
    let clean_lines = split(body);
    let (paths, starts) = shape(&clean_lines);
    let lines = Body { src: src_lines, clean: clean_lines, paths, starts };
    let decl = re(&format!(r"^\s*((?:struct\s+)?{IDENT})\s*\*\s*({IDENT})\s*;\s*$"));
    let mut found: Vec<(usize, Text)> = vec![];
    for (arr, kind) in record_arrays(&part.clean[..part.opening]) {
        let element = element_rx(&arr);
        let member = re(&format!(r"(?<![\w.>]){}\s*\[\s*{NUM}\s*\]\s*\.", esc(&arr)));
        if member.search(body, 0).is_none() {
            continue;
        }
        let mut pointers: Vec<(String, bool)> = vec![];
        for line in &lines.clean {
            if let Some(m) = decl.match_at(line, 0) {
                let ptr = st(&grp(line, &m, 2).unwrap());
                if st(&grp(line, &m, 1).unwrap()) == kind && reusable(&lines, &ptr, &arr) {
                    pointers.push((ptr, false));
                }
            }
        }
        if pointers.is_empty() && re(&format!(r"\b{FRESH}\b")).search(source, 0).is_none() {
            pointers.push((FRESH.to_string(), true));
        }
        for (ptr, fresh) in &pointers {
            let known = knowns(&lines.clean, &lines.paths, ptr);
            for i in 0..lines.clean.len() {
                if !lines.starts[i] {
                    continue;
                }
                let text = statement(&lines.clean, i);
                let mut ks: Vec<i64> = element.find_all(&text).iter().filter_map(|m| number(&grp(&text, m, 2)?)).collect();
                ks.sort();
                ks.dedup();
                for k in ks {
                    if known[i].as_ref().is_some_and(|(a, kk, _)| *a == arr && *kk == k) {
                        continue;
                    }
                    for sibling in [false, true] {
                        for rel in [false, true] {
                            if let Some(c) = child(source, body_start, &lines, &arr, &kind, ptr, *fresh, i, k, sibling, rel) {
                                let mut text = c.text;
                                text.extend_from_slice(&source[body_end..]);
                                if text != source && !found.iter().any(|(_, t)| *t == text) {
                                    found.push((c.converted, text));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.truncate(LIMIT);
    found.into_iter().map(|(_, t)| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_run_pointer.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef struct { s32 x; s32 y; u16 flags; } Actor;\nextern Actor D_801DEE8C[];\nvoid func_80028DA0();\n";

    fn run(body: &str) -> Vec<String> {
        let src = format!("{HEAD}void func_80000C3C(void) {{\n{body}}}\n");
        variants(&cs(&src), &cs("func_80000C3C")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    /// The run of statements on one element read through a fresh pointer assigned before the first of them.
    #[test]
    fn introduces_one_pointer_for_a_run() {
        let got = run("    s32 t;\n\n    t = 3;\n    D_801DEE8C[5].x = t;\n    func_80028DA0(&D_801DEE8C[5], 1);\n    D_801DEE8C[5].flags |= 4;\n");
        let want = "{\n    Actor *rec;\n    s32 t;\n\n    t = 3;\n    rec = &D_801DEE8C[5];\n    rec->x = t;\n    func_80028DA0(rec, 1);\n    rec->flags |= 4;\n}";
        assert!(got.iter().any(|g| g.contains(want)), "{got:#?}");
    }

    /// A second run reuses the pointer; the first run's uses that the new assignment would change are untouched
    /// because the assignment only dominates what follows.
    #[test]
    fn reuses_the_pointer_for_a_later_run() {
        let body = "    Actor *rec;\n\n    rec = &D_801DEE8C[0];\n    rec->x = 1;\n    if (rec->y != 0) {\n        D_801DEE8C[1].x = 2;\n        func_80028DA0(&D_801DEE8C[1]);\n    }\n    rec->y = 0;\n";
        let got = run(body);
        // Inside the `if`: the uses after the block are no longer known to hold &A[0], so they are written back.
        let want = "    rec = &D_801DEE8C[0];\n    rec->x = 1;\n    if (rec->y != 0) {\n        rec = &D_801DEE8C[1];\n        rec->x = 2;\n        func_80028DA0(rec);\n    }\n    D_801DEE8C[0].y = 0;\n";
        assert!(got.iter().any(|g| g.contains(want)), "{got:#?}");
    }

    #[test]
    fn rel_reads_a_neighbour_through_the_pointer() {
        let got = run("    D_801DEE8C[5].x = 1;\n    func_80028DA0(&D_801DEE8C[6]);\n");
        assert!(got.iter().any(|g| g.contains("    rec = &D_801DEE8C[5];\n    rec->x = 1;\n    func_80028DA0(&rec[1]);\n")), "{got:#?}");
    }

    #[test]
    fn sibling_stops_at_another_element() {
        let got = run("    D_801DEE8C[5].x = 1;\n    D_801DEE8C[2].x = 1;\n    D_801DEE8C[5].y = 1;\n");
        assert!(got.iter().any(|g| g.contains("    rec = &D_801DEE8C[5];\n    rec->x = 1;\n    D_801DEE8C[2].x = 1;\n    D_801DEE8C[5].y = 1;\n")), "{got:#?}");
    }

    #[test]
    fn leaves_loops_unbraced_ifs_and_scalar_arrays() {
        assert!(run("    s32 i;\n    for (i = 0; i < 2; i++) {\n        D_801DEE8C[5].x = 1;\n    }\n").is_empty());
        assert!(run("    if (D_801DEE8C[5].x)\n        D_801DEE8C[5].x = 1;\n").is_empty());
        let src = "extern s32 D_80001000[];\nvoid f(void) {\n    D_80001000[1] = 2;\n    D_80001000[1] += 2;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    /// A pointer that is also assigned something else (or has its address taken) is not reused, and no fresh one
    /// is made while `rec` names something else.
    #[test]
    fn leaves_a_pointer_with_other_writes() {
        assert!(run("    Actor *rec;\n\n    rec = D_801DEE8C + 2;\n    D_801DEE8C[5].x = rec->x;\n").is_empty());
    }
}
