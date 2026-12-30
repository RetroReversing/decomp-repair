//! Rust-only repair: several pointers walking one array beside a counter, written as subscripts of that array.
//!
//! `p = A; q = A + 3; i = 0; loop: { f(*p++); f(*q++); i++; } if (i < 3) { goto loop; }` becomes
//! `for (i = 0; i < 3; i++) { f(A[i]); f(A[i + 3]); }`. The walkers kept as locals are set before the counter is
//! cleared, the subscripted loop's own pointers after it. KMC GCC 2.7.2: 145 -> 0.
//!
//! The program is the same: the loop body has no brace and no jump, so every walker steps once in every iteration and
//! holds `A + K + i` wherever it is read; the walkers are named nowhere else and their address is never taken; the
//! counter is set to 0 on the way in and only steps at the end; `A` is a declared array of the walkers' own type.
//! A rule can't say it: any number of walkers, each checked for one unconditional step and no other use.
use super::integer_repair_support::{address_taken, view};
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "parallel_walkers_subscripted",
    families: &["parallel_walkers_subscripted"],
    needs: &["source", "name"],
    order: 303,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "parallel_walkers_subscripted";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|[1-9][0-9]*";

struct Loop {
    start: usize,
    end: usize,
    counter: String,
    bound: String,
    body: (usize, usize),
    stepped_in_head: bool,
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn found(text: &[char], pattern: &str) -> Vec<(usize, usize)> {
    re(pattern).find_all(text).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

fn loops(text: &[char]) -> Vec<Loop> {
    let test = format!(r"\(\s*(\w+)\s*<\s*({NUMBER})\s*\)");
    let shapes = [
        format!(r"\bdo\s*\{{([^{{}}]*)\}}\s*while\s*{test}\s*;"),
        format!(r"\b(\w+)\s*:\s*\{{([^{{}}]*)\}}\s*if\s*{test}\s*\{{\s*goto\s+(\w+)\s*;\s*\}}"),
        format!(r"\b(\w+)\s*:(?!:)([^{{}}:?]*?)\bif\s*{test}\s*\{{\s*goto\s+(\w+)\s*;\s*\}}"),
        format!(r"\bfor\s*\(\s*(\w+)\s*=\s*0\s*;\s*(\w+)\s*<\s*({NUMBER})\s*;\s*(?:(\w+)\s*\+\+|\+\+\s*(\w+)|(\w+)\s*\+=\s*1)\s*\)\s*\{{([^{{}}]*)\}}"),
    ];
    let mut out = vec![];
    for (shape, pattern) in shapes.iter().enumerate() {
        for m in re(pattern).find_all(text) {
            let part = |k: usize| m[2 * k].zip(m[2 * k + 1]);
            let word = |k: usize| part(k).map(|(a, b)| st(&text[a..b])).unwrap_or_default();
            let (counter, bound, body, head) = match shape {
                0 => (word(2), word(3), part(1), false),
                1 | 2 => {
                    // the label is this loop's alone
                    let label = word(1);
                    if word(5) != label || found(text, &format!(r"\bgoto\s+{label}\s*;")).len() != 1 {
                        continue;
                    }
                    (word(3), word(4), part(2), false)
                }
                _ => {
                    let counter = word(1);
                    let stepped = [word(4), word(5), word(6)].concat();
                    if word(2) != counter || stepped != counter {
                        continue;
                    }
                    (counter, word(3), part(7), true)
                }
            };
            let Some(body) = body else { continue };
            out.push(Loop { start: m[0].unwrap(), end: m[1].unwrap(), counter, bound, body, stepped_in_head: head });
        }
    }
    out
}

/// The `name = value;` statements that run straight into the loop: (name, value, start, end with its line).
fn run_up(text: &[char], at: usize) -> Vec<(String, String, usize, usize)> {
    let statement = re(r"^\s*([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}=?]+?)\s*;\s*$");
    let mut out = vec![];
    let mut end = at;
    loop {
        let trimmed = text[..end].iter().rposition(|c| !c.is_whitespace()).map_or(0, |p| p + 1);
        if trimmed == 0 || text[trimmed - 1] != ';' {
            break;
        }
        let start = text[..trimmed - 1].iter().rposition(|&c| matches!(c, ';' | '{' | '}' | ':')).map_or(0, |p| p + 1);
        let piece = &text[start..trimmed];
        let Some(m) = statement.match_at(piece, 0) else { break };
        let value = |k: usize| st(&piece[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
        out.push((value(1), value(2), start, trimmed));
        end = start;
    }
    out
}

/// `text` without `start..end`, and without the line it leaves empty.
fn without(text: &mut Text, start: usize, end: usize) {
    let mut from = start;
    while from > 0 && matches!(text[from - 1], ' ' | '\t') {
        from -= 1;
    }
    let mut to = end;
    while to < text.len() && matches!(text[to], ' ' | '\t') {
        to += 1;
    }
    if (from == 0 || text[from - 1] == '\n') && text.get(to) == Some(&'\n') {
        to += 1;
    } else {
        from = start;
        to = end;
    }
    text.drain(from..to);
}

/// The body's statements with `walker` read as `element`, or None when it does more with it than walk.
fn subscripted(body: &[String], walker: &str, element: &str) -> Option<Vec<String>> {
    let named = format!(r"(?<![\w.>]){walker}\b");
    let step = re(&format!(r"^\s*(?:{walker}\s*\+\+|\+\+\s*{walker}|{walker}\s*\+=\s*1)\s*$"));
    // (a `*` after a name, a number or a bracket multiplies)
    let post = format!(r"(?<![\w\)\]\s])\s*\*\s*{walker}\s*\+\+");
    let read = format!(r"(?<![\w\)\]\s])\s*\*\s*{walker}\b(?!\s*(?:\+\+|--|\[|\.|->|\())");
    let steps: Vec<usize> = (0..body.len()).filter(|&i| step.match_at(&cs(&body[i]), 0).is_some()).collect();
    let mentions: usize = body.iter().map(|s| found(&cs(s), &named).len()).sum();
    let (pattern, skip) = match steps.as_slice() {
        [] if mentions == 1 => (post, None),
        [at] => (read, Some(*at)),
        _ => return None,
    };
    let mut out = vec![];
    let mut taken = usize::from(skip.is_some());
    for (i, statement) in body.iter().enumerate() {
        if skip == Some(i) {
            out.push(String::new());
            continue;
        }
        let mut text = cs(statement);
        let hits = found(&text, &pattern);
        if skip.is_some_and(|at| i > at) && !hits.is_empty() {
            return None;
        }
        taken += hits.len();
        for &(a, b) in hits.iter().rev() {
            let star = a + text[a..b].iter().position(|&c| c == '*')?;
            text.splice(star..b, element.chars());
        }
        out.push(st(&text));
    }
    (taken == mentions).then_some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = part.clean[part.opening..end].to_vec();
    for found_loop in loops(&body) {
        let Some(child) = rewritten(source, &part.clean, part.opening, &body, &found_loop) else { continue };
        return vec![(cs(FAMILY), child)];
    }
    vec![]
}

fn rewritten(source: &[char], clean: &[char], offset: usize, body: &[char], each: &Loop) -> Option<Text> {
    let counter = &each.counter;
    // (the run-up is read from the blanked text; a loop whose own text holds a comment or a string is left alone)
    if source[offset + each.start..offset + each.end] != body[each.start..each.end] {
        return None;
    }
    let declared = |kind: &str, local: &str| re_m(&format!(r"^[ \t]*{kind}[ \t]*{local}[ \t]*;[ \t]*\n")).search(body, 0).map(|m| (m[0].unwrap(), m[1].unwrap()));
    declared(r"(?:s32|u32|int|s16|u16)\s", counter)?;
    if address_taken(body, &cs(counter)) {
        return None;
    }
    let inside = st(&body[each.body.0..each.body.1]);
    if re(r"\b(?:goto|continue|break|return|if|else|for|while|do|switch|case|asm)\b|\?|:|&&|\|\||\#").search(&cs(&inside), 0).is_some() {
        return None;
    }
    let mut statements: Vec<String> = inside.split(';').map(str::to_string).collect();
    let tail = statements.pop()?;
    if !tail.trim().is_empty() {
        return None;
    }
    let counted = format!(r"(?<![\w.>]){counter}\b");
    if !each.stepped_in_head {
        let last = statements.pop()?;
        re(&format!(r"^\s*(?:{counter}\s*\+\+|\+\+\s*{counter}|{counter}\s*\+=\s*1)\s*$")).match_at(&cs(&last), 0)?;
    }
    if statements.iter().any(|s| !found(&cs(s), &counted).is_empty()) {
        return None;
    }
    let run = run_up(body, each.start);
    // (nothing on the way in may read the counter: its `= 0` moves into the loop's head)
    if run.iter().any(|r| !found(&cs(&r.1), &counted).is_empty()) {
        return None;
    }
    let cleared = run.iter().find(|r| &r.0 == counter);
    if !each.stepped_in_head && cleared.map(|r| r.1.as_str()) != Some("0") {
        return None;
    }
    let mut gone: Vec<(usize, usize)> = cleared.filter(|r| r.1 == "0").map(|r| (r.2, r.3)).into_iter().collect();
    let mut arrays: Vec<String> = vec![];
    for (walker, value, start, stop) in &run {
        let from = re(&format!(r"^(?:&\s*([A-Za-z_]\w*)\s*\[\s*({NUMBER}|0)\s*\]|([A-Za-z_]\w*)(?:\s*\+\s*({NUMBER}))?)$"));
        let text = cs(value);
        let Some(m) = from.match_at(&text, 0) else { continue };
        let word = |k: usize| m[2 * k].zip(m[2 * k + 1]).map(|(a, b)| st(&text[a..b]));
        let (Some(array), shift) = (word(1).or_else(|| word(3)), word(2).or_else(|| word(4))) else { continue };
        let Some(declaration) = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*)[ \t]*\*[ \t]*{walker}[ \t]*;[ \t]*\n")).search(body, 0) else { continue };
        let kind = st(&body[declaration[2].unwrap()..declaration[3].unwrap()]);
        if re_m(&format!(r"^[ \t]*extern[ \t]+{kind}[ \t]+{array}[ \t]*\[[^\]\n]*\][ \t]*;")).search(clean, 0).is_none()
            || declared(r"[A-Za-z_][\w \t\*]*[ \t\*]", &array).is_some() // (a local of its name)
            || address_taken(body, &cs(walker))
        {
            continue;
        }
        // its declaration, this value and the loop are all that names it
        let named = format!(r"(?<![\w.>]){walker}\b");
        let in_loop = found(&body[each.start..each.end], &named).len();
        if found(body, &named).len() != in_loop + 2 {
            continue;
        }
        let index = match shift.as_deref() {
            None | Some("0") => counter.clone(),
            Some(k) => format!("{counter} + {k}"),
        };
        let Some(next) = subscripted(&statements, walker, &format!("{array}[{index}]")) else { continue };
        statements = next;
        arrays.push(array);
        gone.push((*start, *stop));
        gone.push((declaration[0].unwrap(), declaration[1].unwrap()));
    }
    // two walkers of one array: one alone is the single-pointer rules' work
    if !arrays.iter().any(|a| arrays.iter().filter(|b| *b == a).count() > 1) {
        return None;
    }
    let line = body[..each.start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let pad: String = body[line..each.start].iter().take_while(|c| matches!(c, ' ' | '\t')).collect();
    let written: String = statements.iter().filter(|s| !s.trim().is_empty()).map(|s| format!("{pad}    {};\n", s.trim())).collect();
    let head = format!("for ({counter} = 0; {counter} < {}; {counter}++) {{\n{written}{pad}}}", each.bound);
    let mut edits: Vec<(usize, usize, String)> = gone.into_iter().map(|(a, b)| (a, b, String::new())).collect();
    edits.push((each.start, each.end, head));
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut child = source.to_vec();
    for (a, b, text) in edits {
        if text.is_empty() && child[offset + b - 1] == '\n' {
            child.drain(offset + a..offset + b); // a declaration's whole line
        } else if text.is_empty() {
            // the run-up's spans start right after the statement before: keep its line break
            let skip = child[offset + a..offset + b].iter().take_while(|c| c.is_whitespace()).count();
            without(&mut child, offset + a + skip, offset + b);
        } else {
            child.splice(offset + a..offset + b, text.chars());
        }
    }
    Some(child)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parallel_walkers_subscripted.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "extern s32 Table[];\nvoid f(void) {\n    s32 *p;\n    s32 *q;\n    s32 n;\n\n";

    fn run(rest: &str) -> Vec<String> {
        variants(&cs(&format!("{HEAD}{rest}}}\n")), &cs("f")).iter().map(|c| st(&c.1)).collect()
    }

    #[test]
    fn two_walkers_of_one_array_become_subscripts() {
        let want = "extern s32 Table[];\nvoid f(void) {\n    s32 n;\n\n    for (n = 0; n < 3; n++) {\n        g(Table[n]);\n        g(Table[n + 3]);\n    }\n}\n";
        for rest in [
            "    p = Table;\n    q = Table + 3;\n    n = 0;\n    loop_0: {\n        g(*p++);\n        g(*q++);\n        n++;\n    } if (n < 3) { goto loop_0; }\n",
            "    p = Table;\n    q = &Table[3];\n    n = 0;\n    do {\n        g(*p);\n        g(*q);\n        p++;\n        q += 1;\n        n += 1;\n    } while (n < 3);\n",
            "    p = Table;\n    q = Table + 3;\n    for (n = 0; n < 3; n++) {\n        g(*p++);\n        g(*q++);\n    }\n",
        ] {
            assert_eq!(run(rest), vec![want.to_string()], "{rest}");
        }
    }

    #[test]
    fn a_walker_used_any_other_way_stays() {
        let loop_ = |body: &str, after: &str| format!("    p = Table;\n    q = Table + 3;\n    n = 0;\n    do {{\n{body}        n++;\n    }} while (n < 3);\n{after}");
        let plain = "        g(*p++);\n        g(*q++);\n";
        assert_eq!(run(&loop_(plain, "")).len(), 1);
        for (body, after) in [
            (plain, "    g(*q);\n"),
            ("        g(*p++);\n        g(*q++, *q);\n", ""),
            ("        g(*p++);\n        if (c) g(*q++);\n", ""),
            ("        g(*p++);\n        c && g(*q++);\n", ""),
            ("        g(*p++);\n        q++;\n        g(*q);\n", ""),
            ("        g(*p++);\n        g(q[1]);\n        q++;\n", ""),
            ("        g(*p++);\n        g(a * q++);\n", ""),
            ("        g(*p++);\n        g(*q++);\n        h(&q);\n", ""),
            ("        g(*p++);\n        g(*q++);\n        h(n);\n", ""),
            ("        g(*p++);\n    back:\n        g(*q++);\n", ""),
        ] {
            assert!(run(&loop_(body, after)).is_empty(), "{body}{after}");
        }
        assert!(run("    p = Table;\n    q = Table + 3;\n    n = 1;\n    do {\n        g(*p++);\n        g(*q++);\n        n++;\n    } while (n < 3);\n").is_empty());
        assert!(run("    n = 0;\n    p = Table;\n    s = n;\n    q = Table + 3;\n    do {\n        g(*p++);\n        g(*q++);\n        n++;\n    } while (n < 3);\n").is_empty());
        assert!(run("    n = 0;\n    p = Table;\n    h();\n    q = Table + 3;\n    do {\n        g(*p++);\n        g(*q++);\n        n++;\n    } while (n < 3);\n").is_empty());
    }
}
