//! Rust-only repair: m2c's search loop with everything in one negated test, `for (;;) { r = 0; if (i < n() && ((o = *p, A != 1) || !(B) ||
//! (g(t), X == -1.0f) || (r = 1, !(Z)))) { p += 4; i += 1; continue; } break; } return r;`, written as the `for` it came from:
//! `for (i = 0; i < n(); i++) { o = *p; if (A == 1 && B) { g(t); if (X != -1.0f && Z) return 1; } p += 4; } return 0;`.
//! Each `||` term is a condition turned round, what a comma runs before one a statement in front of it, and the result set in the test the
//! value returned from inside. Seen in an N64 game's collision walk (KMC GCC 2.7.2 -O2: 635, this child 0).
//!
//! Rule capability considered: a site pattern has a fixed number of parts; here the number of terms is open, each may carry statements, and
//! these decide how deep the tests nest.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "comma_search_loop_for",
    families: &["comma_search_loop_for"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "comma_search_loop_for";

fn text_of(t: &[char]) -> String {
    t.iter().collect()
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn identifier(t: &str) -> bool {
    t.chars().all(word) && t.starts_with(|c: char| c.is_alphabetic() || c == '_')
}

fn number(t: &str) -> bool {
    let digits = t.strip_prefix('-').unwrap_or(t);
    digits.starts_with(|c: char| c.is_ascii_digit()) && digits.chars().all(|c| c.is_ascii_alphanumeric())
}

fn mentions(t: &str, name: &str) -> bool {
    t.split(|c| !word(c)).any(|w| w == name)
}

/// The place after the bracket that closes the one at `at`.
fn closed(t: &[char], at: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, c) in t.iter().enumerate().skip(at) {
        match c {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn blank_from(t: &[char], mut at: usize) -> usize {
    while t.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

/// `t` cut at every `by` outside brackets.
fn split(t: &str, by: &str) -> Vec<String> {
    let (chars, by) = (t.chars().collect::<Vec<_>>(), by.chars().collect::<Vec<_>>());
    let (mut out, mut from, mut at, mut depth) = (Vec::new(), 0, 0, 0i32);
    while at < chars.len() {
        match chars[at] {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth -= 1,
            _ if depth == 0 && chars[at..].starts_with(&by) => {
                out.push(text_of(&chars[from..at]).trim().to_string());
                at += by.len();
                from = at;
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    out.push(text_of(&chars[from..]).trim().to_string());
    out
}

/// `t` without the parentheses around all of it.
fn bare(t: &str) -> String {
    let mut t = t.trim().to_string();
    loop {
        let chars: Vec<char> = t.chars().collect();
        if chars.first() != Some(&'(') || closed(&chars, 0) != Some(chars.len()) {
            return t;
        }
        t = text_of(&chars[1..chars.len() - 1]).trim().to_string();
    }
}

/// The test that holds when `t` does not. Only `==` and `!=` are turned round: `!(a < b)` is not `a >= b` of a float.
fn negated(t: &str) -> String {
    let t = bare(t);
    if let Some(rest) = t.strip_prefix('!') {
        let rest = rest.trim();
        let chars: Vec<char> = rest.chars().collect();
        if identifier(rest) || chars.first() == Some(&'(') && closed(&chars, 0) == Some(chars.len()) {
            return bare(rest);
        }
    }
    let plain = ["&&", "||", "?", "&", "|", "^", ","].iter().all(|by| split(&t, by).len() == 1);
    for (from, to) in [("!=", "=="), ("==", "!=")] {
        let sides = split(&t, from);
        if plain && sides.len() == 2 {
            return format!("{} {to} {}", sides[0], sides[1]);
        }
    }
    format!("!({t})")
}

/// A test as one operand of `&&`.
fn operand(t: &str) -> String {
    if ["||", "?", ","].iter().any(|by| split(t, by).len() > 1) { format!("({t})") } else { t.to_string() }
}

/// (the local, what it is set to) of `x = value`.
fn set(t: &str) -> Option<(String, String)> {
    let at = t.find('=')?;
    let (name, value) = (t[..at].trim(), &t[at + 1..]);
    (identifier(name) && !value.starts_with('=')).then(|| (name.to_string(), value.trim().to_string()))
}

/// The local `t` adds one to.
fn stepped(t: &str) -> Option<String> {
    let tight: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let name = tight.trim_start_matches("++").split(|c| !word(c)).next()?.to_string();
    let forms = [format!("{name}++"), format!("++{name}"), format!("{name}+=1"), format!("{name}={name}+1")];
    (identifier(&name) && forms.contains(&tight)).then_some(name)
}

/// The simple statements of a block, or None when it holds anything else.
fn simple(t: &str) -> Option<Vec<String>> {
    let mut list = split(t, ";");
    if !list.pop()?.is_empty() {
        return None;
    }
    let other = ["if", "for", "while", "do", "switch", "goto", "return", "break", "continue", "else", "case", "default"];
    list.iter().all(|s| !s.is_empty() && !s.contains(['{', '}', ':']) && !other.iter().any(|w| mentions(s, w))).then_some(list)
}

struct Found {
    start: usize,
    end: usize,
    text: String,
}

/// The `for` for the endless loop whose body is `t[open + 1..close - 1]`; `start`: where its head begins, `floor`: the function's brace.
fn rewritten(t: &[char], floor: usize, start: usize, open: usize) -> Option<Found> {
    let close = closed(t, open)?;
    let body = text_of(&t[open + 1..close - 1]);
    let at = body.find("if")?;
    let head = simple(body[..at].trim()).or_else(|| body[..at].trim().is_empty().then(Vec::new))?;
    let result = match head.as_slice() {
        [] => None,
        [one] => Some(set(one).filter(|(_, v)| number(&bare(v)))?),
        _ => return None,
    };
    let rest: Vec<char> = body[at + 2..].chars().collect();
    let from = blank_from(&rest, 0);
    if rest.get(from) != Some(&'(') {
        return None;
    }
    let end = closed(&rest, from)?;
    let block = blank_from(&rest, end);
    if rest.get(block) != Some(&'{') {
        return None;
    }
    let after = closed(&rest, block)?;
    let tail: String = rest[after..].iter().filter(|c| !c.is_whitespace()).collect();
    let steps = text_of(&rest[block + 1..after - 1]);
    let steps = simple(steps.trim().strip_suffix("continue;")?.trim())?;
    if tail != "break;" {
        return None;
    }
    let test = split(&bare(&text_of(&rest[from..end])), "&&");
    let [bound, terms] = test.as_slice() else {
        return None;
    };
    let bound = bare(bound);
    let counter = split(&bound, "<").first()?.clone();
    if !identifier(&counter) || split(&bound, "<").len() != 2 || steps.iter().filter(|s| mentions(s, &counter)).count() != 1 {
        return None;
    }
    let own = steps.iter().position(|s| stepped(s).as_deref() == Some(counter.as_str()))?;
    let terms = split(&bare(terms), "||");
    if terms.len() < 2 || terms.iter().any(|term| mentions(term, "continue")) {
        return None;
    }
    // Each term: the statements a comma runs before it, the test that goes on.
    let (mut nest, mut given): (Vec<(Vec<String>, Vec<String>)>, Option<String>) = (Vec::new(), None);
    for term in &terms {
        let mut parts = split(&bare(term), ",");
        let last = parts.pop()?;
        let mut before = Vec::new();
        for part in parts {
            let part = bare(&part);
            match (set(&part), &result) {
                (Some((name, value)), Some((held, _))) if name == *held => given = Some(value).filter(|v| number(&bare(v))),
                _ => before.push(part),
            }
        }
        if result.as_ref().is_some_and(|(held, _)| mentions(&last, held) || before.iter().any(|s| mentions(s, held))) {
            return None;
        }
        if nest.is_empty() || !before.is_empty() {
            nest.push((before, Vec::new()));
        }
        nest.last_mut()?.1.push(operand(&negated(&last)));
    }
    let line = t[..start].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
    let near = t[line..start].iter().all(|c| c.is_whitespace());
    let pad = if near { text_of(&t[line..start]) } else { "    ".to_string() };
    // The result: what the function returns right after the loop, and nothing else.
    let mut leave = "break;".to_string();
    let mut over = String::new();
    if let Some((held, first)) = &result {
        let found = given.as_ref()?;
        let mut next = close;
        loop {
            next = blank_from(t, next);
            if t.get(next) != Some(&'}') {
                break;
            }
            next += 1;
        }
        let returned: String = t[next..].iter().take_while(|&&c| c != ';').collect();
        let value = returned.strip_prefix("return").filter(|v| !v.starts_with(word))?;
        if bare(value) != *held {
            return None;
        }
        leave = format!("return {found};");
        over = format!("\n{pad}return {first};");
    }
    // The counter's first value, from the statements right before the loop.
    let (mut begin, mut first, mut kept) = (start, String::new(), Vec::new());
    let mut at = start;
    while let Some(stop) = t[floor..at].iter().rposition(|c| !c.is_whitespace()).map(|k| k + floor) {
        if t[stop] != ';' {
            break;
        }
        let from = t[floor..stop].iter().rposition(|c| matches!(c, ';' | '{' | '}')).map_or(floor, |k| k + floor + 1);
        let statement = text_of(&t[from..stop]).trim().to_string();
        let Some((name, value)) = set(&statement).filter(|_| simple(&format!("{statement};")).is_some()) else {
            break;
        };
        if name == counter {
            if kept.iter().any(|s: &String| value.split(|c| !word(c)).any(|w| set(s).is_some_and(|(n, _)| n == w))) || value.contains('(') {
                break;
            }
            begin = blank_from(t, from);
            first = format!("{counter} = {value}");
            break;
        }
        if mentions(&value, &counter) {
            break;
        }
        kept.push(statement);
        at = from;
    }
    if first.is_empty() {
        kept.clear();
    }
    let mut out: String = kept.iter().rev().map(|s| format!("{s};\n{pad}")).collect();
    out += &format!("for ({first}; {bound}; {counter}++) {{\n");
    let mut inner = format!("{pad}    ");
    let depth = nest.len();
    for (before, tests) in &nest {
        for s in before {
            out += &format!("{inner}{s};\n");
        }
        out += &format!("{inner}if ({}) {{\n", tests.join(" && "));
        inner += "    ";
    }
    out += &format!("{inner}{leave}\n");
    for _ in 0..depth {
        inner.truncate(inner.len() - 4);
        out += &format!("{inner}}}\n");
    }
    for (k, s) in steps.iter().enumerate() {
        if k != own {
            out += &format!("{inner}{s};\n");
        }
    }
    out += &format!("{pad}}}{over}");
    Some(Found { start: begin, end: close, text: out })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    // (a literal is blank in `clean`: a body that holds one keeps its loop)
    let t = &part.clean[..part.end];
    let mut edits = Vec::new();
    for head in ["for", "while"] {
        for at in part.opening..part.end {
            if !t[at..].starts_with(&cs(head)) || word(t[at - 1]) {
                continue;
            }
            let from = blank_from(t, at + head.len());
            let Some(to) = (t.get(from) == Some(&'(')).then(|| closed(t, from)).flatten() else {
                continue;
            };
            let test: String = t[from + 1..to - 1].iter().filter(|c| !c.is_whitespace()).collect();
            let open = blank_from(t, to);
            if !matches!((head, test.as_str()), ("for", ";;") | ("while", "1")) || t.get(open) != Some(&'{') {
                continue;
            }
            if let Some(found) = rewritten(t, part.opening + 1, at, open).filter(|f| source[f.start..f.end] == t[f.start..f.end]) {
                edits.push((found.start, found.end, cs(&found.text)));
            }
        }
    }
    edits.sort();
    if edits.is_empty() || edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return vec![];
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_search_loop_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALK: &str = "s32 f(s32 *p, f32 *t) {
    s16 i;
    s32 r;
    s32 *o;

    r = 0;
    if (p != 0) {
        i = 0;
        p = items();
        for (;;)
        {
            r = 0;
            if ((i < count()) && ((o = *p, (o[1] != 1)) || !(o[2] & 2) || (near(t, o, 1), (t[1] == -1.0f)) || !(t[1] <= t[2]) || (r = 1, !(t[3] <= t[0])))) {
                p += 1;
                i += 1;
                continue;
            }
            break;
        }
    }
    return r;
}
";

    fn child(source: &str) -> Option<String> {
        variants(&cs(source), &cs("f")).pop().map(|(_, t)| t.iter().collect())
    }

    #[test]
    fn one_negated_test_becomes_the_statements_of_a_for() {
        let made = child(WALK).unwrap();
        let want = "        p = items();
        for (i = 0; i < count(); i++) {
            o = *p;
            if (o[1] == 1 && o[2] & 2) {
                near(t, o, 1);
                if (t[1] != -1.0f && t[1] <= t[2] && t[3] <= t[0]) {
                    return 1;
                }
            }
            p += 1;
        }
        return 0;
    }
    return r;
";
        assert!(made.contains(want), "{made}");
        assert!(!made.contains("i = 0;\n"), "{made}");
    }

    #[test]
    fn without_a_result_the_loop_is_left() {
        let made = child(&WALK.replace("            r = 0;\n", "").replace("r = 1, ", "").replace("return r;", "return i;")).unwrap();
        assert!(made.contains("                    break;\n") && !made.contains("return 0;"), "{made}");
    }

    #[test]
    fn a_smaller_float_is_not_the_opposite_of_a_larger_one() {
        assert_eq!(negated("a < b"), "!(a < b)");
        assert_eq!(negated("(a != b)"), "a == b");
        assert_eq!(negated("!(a < b)"), "a < b");
        assert_eq!(negated("a & b != 0"), "!(a & b != 0)");
        assert_eq!(negated("!(a) + (b)"), "!(!(a) + (b))");
    }

    #[test]
    fn nothing_where_the_result_is_used_or_the_counter_steps_otherwise() {
        assert!(child(&WALK.replace("    return r;", "    g(r);\n    return r;")).is_none());
        assert!(child(&WALK.replace("i += 1;", "i += 2;")).is_none());
        assert!(child(&WALK.replace("            break;", "            g(1);\n            break;")).is_none());
        assert!(child(&WALK.replace("near(t, o, 1)", "near(t, o, r)")).is_none());
    }
}
