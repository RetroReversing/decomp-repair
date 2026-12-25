//! loop_tail_step_into_for: a `for` loop whose body ends by stepping a second variable (`for (i = 0; i < n; i++) {
//! ...; p++; }`), with that step moved into the header after the counter's (`for (i = 0; i < n; i++, p++)`) and before
//! it (`p++, i++`).
//!
//! The header's steps are expanded after the body's last statement, in the order written, so where the body's own
//! `p++` came before the header's `i++` the target stepped the counter first: a 714-instruction N64 model loader
//! (SN64 GCC 2.8.1 `-O2 -mfp64`) had `addiu $s1, $s1, 1; addiu $s0, $s0, 0x3c; lhu $v0, 2($s2); sltu` where the body's
//! `records++` gave `addiu $s0, ...; lhu; addiu $s1, ...` (2325 -> 2245, a 42-instruction region matching).
//! `for_step_order` and `for_increment_ptr_before_index` swap steps already in the header; none moved one there. A
//! body with `continue` is left alone (the moved step would then run on `continue` too).
//!
//! `loop_tail_step_run_into_for`: a body that ends with several steps of different variables (`...; idx++; v++; }`)
//! moves them all, in their order, as one child (`for (i = 0; i < n; i++, idx++, v++)`). Moving them one at a time
//! cannot reach that header: the second move puts its step before or after the whole header, never between the
//! counter and the first moved step. An SN64 GCC 2.8.1 display-list mesh builder (662 instructions, `-O2 -mfp64`)
//! wanted exactly `i++, idx++, v++` in its two vertex loops (3386 -> 3346); `i++, v++, idx++` and `idx++, i++, v++`
//! both stayed at 3386.
//!
//! A step is also m2c's byte step through a cast, `p = (char *)p + 0x40;`: a 1387-instruction N64 effect handler
//! (SN64 GCC 2.8.1 `-O2 -mfp64`) stepped a vertex pointer that way after a `for (k = 3; k > 0; k--)` counter, and the
//! target decremented the counter before the pointer's induction values (365 -> 350; with the particle loop's `p++`
//! moved too, 330).
//!
//! The step after the counter's is only written where the two can trade places: `v += i; }` under `i++` reads the counter
//! before it steps, so only `v += i, i++` keeps what the loop does. A step of a variable the body declares stays there.
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_tail_step_into_for",
    families: &["loop_tail_step_into_for", "loop_tail_step_run_into_for"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "loop_tail_step_into_for";
const RUN_FAMILY: &str = "loop_tail_step_run_into_for";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn closing(text: &[char], open: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in text.iter().enumerate().skip(open) {
        if c == left {
            depth += 1;
        } else if c == right {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The top-level `;`-separated parts of a `for` header.
fn parts(header: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (vec![], String::new(), 0i32);
    for c in header.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ';' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out.push(cur.trim().to_string());
    out
}

/// The variable a step statement changes (`p++`, `++p`, `p--`, `p += k`, `p -= k`, `p = p + k`, `p = (T *)p + k`), or
/// `None`.
fn stepped(step: &str) -> Option<String> {
    let t = cs(step.trim());
    let forms = [
        format!(r"^({IDENT})\s*(?:\+\+|--)$"),
        format!(r"^(?:\+\+|--)\s*({IDENT})$"),
        format!(r"^({IDENT})\s*[-+]=\s*[^=;{{}},]+$"),
        format!(r"^({IDENT})\s*=\s*({IDENT})\s*[-+]\s*[^=;{{}},]+$"),
        // m2c's byte step of a pointer, `p = (char *)p + 0x40;`
        format!(r"^({IDENT})\s*=\s*\([^()]*\)\s*({IDENT})\s*[-+]\s*[^=;{{}},]+$"),
    ];
    for (k, f) in forms.iter().enumerate() {
        if let Some(m) = re(f).search(&t, 0) {
            let name = st(&t[m[2].unwrap()..m[3].unwrap()]);
            if k >= 3 && st(&t[m[4].unwrap()..m[5].unwrap()]) != name {
                return None;
            }
            return Some(name);
        }
    }
    None
}

/// Whether `text` declares `name` (`T name;`, `T *name = ..`, `T a, name[2]`), and not as `static`.
fn declares(text: &str, name: &str) -> bool {
    re(&format!(r"(?:^|[;{{}}])\s*(?!(?:return|goto|else|case|static|extern|typedef)\b){IDENT}\b(?:\s+{IDENT}\b)*(?:\s+|\s*\*[\s*]*)(?:[^;{{}}()]*,[\s*]*)?{name}\s*[;=,\[]"))
        .search(&cs(text), 0)
        .is_some()
}

/// Whether only the function's own statements can read or write `name`: a parameter or a local that is neither `static` nor
/// has its address taken. Anything else a call may read, and a caller sees it after a return.
pub(super) fn plain_local(part: &View, name: &str) -> bool {
    if address_taken(part.body(), &cs(name)) {
        return false;
    }
    let from = part.clean[..part.opening].iter().rposition(|c| ";}".contains(*c)).map_or(0, |p| p + 1);
    re(&format!(r"\([^{{}}]*\b{name}\b")).search(&part.clean[from..part.opening], 0).is_some() || declares(&st(part.body()), name)
}

/// Whether two simple statements do the same in either order: neither writes a name the other mentions, a store through
/// memory does not meet a read of memory, and a call does not meet a write of what it could see.
pub(super) fn commute(part: &View, a: &str, b: &str) -> bool {
    let written = |x: &str| -> Vec<String> {
        let mut names = vec![];
        for m in re(&format!(r"\b({IDENT})\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*({IDENT})\b")).find_all(&cs(x)) {
            let k = if m[2].is_some() { 2 } else { 4 };
            names.push(st(&cs(x)[m[k].unwrap()..m[k + 1].unwrap()]));
        }
        names
    };
    let has = |pattern: &str, x: &str| re(pattern).search(&cs(x), 0).is_some();
    let calls = |x: &str| has(&format!(r"(?<!\w)(?!sizeof\b){IDENT}\s*\("), x);
    let memory = |x: &str| calls(x) || has(r"\[|->|\.\s*[A-Za-z_]|(?:^|[=(,+\-&|<>!~])\s*\*+\s*[A-Za-z_(]", x);
    let stores = |x: &str| calls(x) || has(&format!(r"\]\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:->|\.)\s*{IDENT}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:^|,)\s*\*|(?:\+\+|--)\s*[(*]|\)\s*(?:\+\+|--)"), x);
    let clear = |x: &str, y: &str| {
        written(x).iter().all(|n| !has(&format!(r"\b{n}\b"), y) && (!calls(y) || plain_local(part, n))) && !(stores(x) && memory(y))
    };
    clear(a, b) && clear(b, a)
}

/// The children for the named function's loops, then for the loops of each `static inline` helper the function calls
/// (the mesh builder's vertex loops were in two helpers it inlined, so its own body had no loop to move a step in).
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out = variants_in(source, name);
    let Some(part) = view(source, name) else { return out };
    let body = st(&part.clean[part.opening..part.end]);
    let whole = st(&part.clean);
    let own = st(name);
    for m in re(&format!(r"\bstatic\s+(?:__)?inline(?:__)?\s+[^;{{}}()=]*?\b({IDENT})\s*\(")).find_all(&cs(&whole)) {
        let helper = st(&part.clean[m[2].unwrap()..m[3].unwrap()]);
        if helper == own || re(&format!(r"\b{helper}\s*\(")).search(&cs(&body), 0).is_none() {
            continue;
        }
        for child in variants_in(source, &cs(&helper)) {
            if out.len() >= LIMIT {
                return out;
            }
            if !out.iter().any(|(_, t)| *t == child.1) {
                out.push(child);
            }
        }
    }
    out
}

fn variants_in(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let head = re(r"\bfor\s*\(");
    let mut out: Vec<(String, Text)> = vec![];
    for m in head.find_all(&clean[lo..hi]) {
        let open = lo + m[1].unwrap() - 1;
        let Some(close) = closing(clean, open, '(', ')') else { continue };
        let header = parts(&st(&clean[open + 1..close]));
        if header.len() != 3 {
            continue;
        }
        let mut brace = close + 1;
        while brace < hi && clean[brace].is_whitespace() {
            brace += 1;
        }
        if brace >= hi || clean[brace] != '{' {
            continue;
        }
        let Some(end) = closing(clean, brace, '{', '}') else { continue };
        let body = st(&clean[brace + 1..end]);
        if re(r"\bcontinue\b").search(&cs(&body), 0).is_some() {
            continue;
        }
        // the body's last statement: after the last `;`, `{` or `}` before its final `;`
        let trimmed = body.trim_end();
        if !trimmed.ends_with(';') {
            continue;
        }
        let without = &trimmed[..trimmed.len() - 1];
        let from = without.rfind(|c| c == ';' || c == '{' || c == '}').map_or(0, |k| k + 1);
        let last = without[from..].trim().to_string();
        let Some(var) = stepped(&last) else { continue };
        let own = |step: &str| re(&format!(r"\b{IDENT}\b")).find_all(&cs(step)).iter().any(|m| declares(&body, &st(&cs(step)[m[0].unwrap()..m[1].unwrap()])));
        if own(&last) {
            continue;
        }
        if stepped(&header[2]).as_deref() == Some(var.as_str()) {
            continue;
        }
        // where the statement starts and ends in the source, with the line it sits on
        let body_start = brace + 1;
        let stmt_start = body_start + without[..from].chars().count() + (without[from..].len() - without[from..].trim_start().len());
        let stmt_end = body_start + trimmed.chars().count();
        let line_start = clean[..stmt_start].iter().rposition(|&c| c == '\n').map_or(stmt_start, |p| p + 1);
        let line_end = clean[stmt_end..].iter().position(|&c| c == '\n').map_or(stmt_end, |p| stmt_end + p + 1);
        let only_on_line = clean[line_start..stmt_start].iter().all(|c| c.is_whitespace()) && clean[stmt_end..line_end].iter().all(|c| c.is_whitespace());
        let (cut_start, cut_end) = if only_on_line { (line_start, line_end) } else { (stmt_start, stmt_end) };
        let step = st(&source[stmt_start..stmt_end - 1]).trim().to_string();
        let third_at = {
            let raw: Vec<char> = source[open + 1..close].to_vec();
            let (mut depth, mut semis, mut at) = (0i32, 0, 0usize);
            for (k, &c) in raw.iter().enumerate() {
                match c {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    ';' if depth == 0 => {
                        semis += 1;
                        if semis == 2 {
                            at = k + 1;
                        }
                    }
                    _ => {}
                }
            }
            at
        };
        let current = st(&source[open + 1 + third_at..close]).trim().to_string();
        // the run of steps of different variables that ends the body, the last one first
        let counter = stepped(&header[2]);
        let (mut run, mut vars): (Vec<(usize, usize)>, Vec<String>) = (vec![], vec![]);
        let mut tail: &str = trimmed;
        while tail.ends_with(';') {
            let before = &tail[..tail.len() - 1];
            let at = before.rfind(|c| c == ';' || c == '{' || c == '}').map_or(0, |k| k + 1);
            let Some(name) = stepped(before[at..].trim()) else { break };
            if counter.as_deref() == Some(name.as_str()) || vars.contains(&name) || own(before[at..].trim()) {
                break;
            }
            let start = body_start + before[..at].chars().count() + (before[at..].len() - before[at..].trim_start().len());
            run.push((start, body_start + tail.chars().count()));
            vars.push(name);
            if at == 0 || !before[..at].ends_with(';') {
                break;
            }
            tail = before[..at].trim_end();
        }
        if run.len() >= 2 {
            run.reverse();
            let joined = run.iter().map(|&(a, b)| st(&source[a..b - 1]).trim().to_string()).collect::<Vec<_>>().join(", ");
            let mut headers = vec![];
            if current.is_empty() {
                headers.push(joined);
            } else {
                if commute(&part, &current, &joined) {
                    headers.push(format!("{current}, {joined}"));
                }
                headers.push(format!("{joined}, {current}"));
            }
            for new_step in headers {
                let mut edits = vec![(open + 1 + third_at, close, cs(&format!(" {new_step}")))];
                for &(a, b) in &run {
                    let ls = clean[..a].iter().rposition(|&c| c == '\n').map_or(a, |p| p + 1);
                    let le = clean[b..].iter().position(|&c| c == '\n').map_or(b, |p| b + p + 1);
                    let alone = clean[ls..a].iter().all(|c| c.is_whitespace()) && clean[b..le].iter().all(|c| c.is_whitespace());
                    edits.push(if alone { (ls, le, vec![]) } else { (a, b, vec![]) });
                }
                let child = edit(source, &edits);
                if child != source && !out.iter().any(|(_, t)| *t == child) {
                    out.push((RUN_FAMILY.to_string(), child));
                }
            }
        }
        let mut steps = vec![];
        if current.is_empty() {
            steps.push(step.clone());
        } else {
            if commute(&part, &current, &step) {
                steps.push(format!("{current}, {step}"));
            }
            steps.push(format!("{step}, {current}"));
        }
        for new_step in steps {
            let replacement = format!(" {new_step}");
            let child = edit(source, &[(open + 1 + third_at, close, cs(&replacement)), (cut_start, cut_end, vec![])]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_tail_step_into_for.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_body_step_joins_the_header() {
        let k = kids("void f(Rec *r, s32 n) {\n    u32 i;\n\n    for (i = 0; i < n; i++)\n    {\n        r->a = g();\n        r++;\n    }\n}\n");
        assert_eq!(k.len(), 2, "{k:?}");
        assert_eq!(k[0], "void f(Rec *r, s32 n) {\n    u32 i;\n\n    for (i = 0; i < n; i++, r++)\n    {\n        r->a = g();\n    }\n}\n");
        assert!(k[1].contains("for (i = 0; i < n; r++, i++)"), "{}", k[1]);
    }

    #[test]
    fn an_empty_step_and_compound_steps() {
        let k = kids("void f(u8 *p, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n;)\n    {\n        h(p);\n        i++;\n    }\n}\n");
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("for (i = 0; i < n; i++)\n    {\n        h(p);\n    }"), "{}", k[0]);
        let k = kids("void f(u8 *p, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        h(p);\n        p += 12;\n    }\n}\n");
        assert!(k[0].contains("for (i = 0; i < n; i++, p += 12)"), "{k:?}");
        // m2c's byte step through a cast: an SN64 GCC 2.8.1 particle loop wanted it after the counter's
        let k = kids("void f(void *p) {\n    s32 i;\n\n    for (i = 3; i > 0; i--) {\n        h(p);\n        p = (char *)p + 0x40;\n    }\n}\n");
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(k[0].contains("for (i = 3; i > 0; i--, p = (char *)p + 0x40) {\n        h(p);\n    }"), "{}", k[0]);
        // a cast step of another variable is not a step of this one
        assert!(kids("void f(void *p, void *q) {\n    s32 i;\n\n    for (i = 3; i > 0; i--) {\n        h(p);\n        p = (char *)q + 0x40;\n    }\n}\n").is_empty());
    }

    #[test]
    fn a_run_of_steps_moves_in_order() {
        let src = "void f(V *v, s32 n, s32 idx) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        v->x = g(idx);\n        idx++;\n        v++;\n    }\n}\n";
        let all = variants(&cs(src), &cs("f"));
        let run: Vec<String> = all.iter().filter(|(f, _)| f == RUN_FAMILY).map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(run.len(), 2, "{all:?}");
        assert_eq!(run[0], "void f(V *v, s32 n, s32 idx) {\n    s32 i;\n\n    for (i = 0; i < n; i++, idx++, v++) {\n        v->x = g(idx);\n    }\n}\n");
        assert!(run[1].contains("for (i = 0; i < n; idx++, v++, i++)"), "{}", run[1]);
        // the single-step children are still there
        assert!(all.iter().any(|(f, t)| f == FAMILY && t.iter().collect::<String>().contains("i++, v++)")));
        // a step of the counter, or the same variable twice, ends the run
        let k = variants(&cs("void f(V *v, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        g(v);\n        v++;\n        v++;\n    }\n}\n"), &cs("f"));
        assert!(k.iter().all(|(f, _)| f != RUN_FAMILY), "{k:?}");
    }

    #[test]
    fn steps_in_a_called_inline_helper() {
        let src = "static inline void put(V **vp, s32 n, s32 idx) {\n    V *v = *vp;\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        v->x = g(idx);\n        idx++;\n        v++;\n    }\n    *vp = v;\n}\n\nstatic inline void unused(V *v, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        v->x = 0;\n        v++;\n    }\n}\n\nvoid f(V *v, s32 n) {\n    put(&v, n, 0);\n}\n";
        let all = variants(&cs(src), &cs("f"));
        let texts: Vec<String> = all.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(texts.iter().any(|t| t.contains("for (i = 0; i < n; i++, idx++, v++)")), "{texts:?}");
        // a helper the function never calls is left alone
        assert!(texts.iter().all(|t| t.contains("v->x = 0;\n        v++;")), "{texts:?}");
    }

    #[test]
    fn a_step_that_reads_the_counter_stays_before_it() {
        let headers = |step: &str, last: &str| -> Vec<String> {
            kids(&format!("void f(s32 n, s32 v) {{\n    s32 i;\n    s32 k;\n\n    for (i = 0; i < n; {step}) {{\n        g(v);\n        {last};\n    }}\n}}\n"))
                .iter()
                .map(|t| t.split("i < n; ").nth(1).unwrap().split(") {").next().unwrap().to_string())
                .collect()
        };
        assert_eq!(headers("i++", "v += i"), ["v += i, i++"]);
        assert_eq!(headers("i += k", "k++"), ["k++, i += k"]);
        assert_eq!(headers("i++, k++", "v += k"), ["v += k, i++, k++"]);
        // both only read `k`
        assert_eq!(headers("i += k", "v += k"), ["i += k, v += k", "v += k, i += k"]);
        assert_eq!(headers("i++", "k++;\n        v += i"), ["k++, v += i, i++", "v += i, i++"]);
        // a call may read a global's step, never a local's
        assert_eq!(headers("i++", "v += g(k)").len(), 2);
        assert_eq!(headers("count++", "v += g(k)"), ["v += g(k), count++"]);
        // a variable the body declares is not the one the header would step
        assert!(kids("void f(s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        s32 v = i;\n        g(v);\n        v++;\n    }\n}\n").is_empty());
    }

    #[test]
    fn left_alone() {
        // a body with continue; not a step; no braces
        assert!(kids("void f(Rec *r, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        if (g()) continue;\n        r++;\n    }\n}\n").is_empty());
        assert!(kids("void f(Rec *r, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        g(r);\n    }\n}\n").is_empty());
        assert!(kids("void f(Rec *r, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++)\n        r++;\n}\n").is_empty());
    }
}
