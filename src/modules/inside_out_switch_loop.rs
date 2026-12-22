//! Rust-only repair: m2c's inside-out message loop, written back as an endless loop around a `switch` whose first arm
//! holds the code after the loop.
//!
//! ```text
//! do {                                      while (1) {
//! loop_1:                                       recv(&x);
//!     recv(&x);                                 switch (x) {
//!     if (x != 1) {                             case 1:
//!         switch (x) { case 2: ..; }    ->          if (G < 2) {
//!         goto loop_1;                                  TAIL
//!     }                                                 return;
//! } while (G >= 2);                                 }
//! TAIL                                              break;
//!                                               case 2: ..
//!                                               }
//!                                           }
//! ```
//!
//! IDO lays the first case's arm, with its way out of the function, ahead of the other arms, so m2c reads that arm as
//! the loop's exit (a 56-instruction message pump, IDO 5.3 `-O1`: 1653 -> 4). The other arms may be a `switch` on the
//! same value or an `if`/`else if` ladder of equality tests on it.
//!
//! Offered only when the loop is a statement of the function's own body, the label is used by that one `goto`, nothing
//! before the `if` leaves the loop, no arm continues it, and the code after the loop has no label another path reaches.
use super::csource::{blank, find, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, group, re, span};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "inside_out_switch_loop",
    families: &["inside_out_switch_loop"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "inside_out_switch_loop";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn skip(t: &[char], mut at: usize) -> usize {
    while at < t.len() && t[at].is_whitespace() {
        at += 1;
    }
    at
}

/// The index of the bracket closing the one at `open`, in blanked text.
fn closing(t: &[char], open: usize) -> Option<usize> {
    let (a, b) = match t.get(open)? {
        '{' => ('{', '}'),
        '(' => ('(', ')'),
        _ => return None,
    };
    let mut depth = 0usize;
    for (at, &c) in t.iter().enumerate().skip(open) {
        if c == a {
            depth += 1;
        } else if c == b {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

fn has(t: &[char], pattern: &str) -> bool {
    !finditer(&re(pattern), t, 0, t.len()).is_empty()
}

/// The lines of `t` moved so that the least indented one starts at `pad`.
fn indented(t: &[char], pad: &str) -> String {
    let text = s(t);
    let lines: Vec<&str> = text.lines().skip_while(|l| l.trim().is_empty()).collect();
    let margin = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    let mut out = String::new();
    for line in &lines {
        if line.trim().is_empty() {
            out.push('\n');
        } else {
            out.push_str(pad);
            out.push_str(line[margin..].trim_end());
            out.push('\n');
        }
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

/// The loop's test turned around: a single top-level comparison is flipped, anything else is wrapped in `!( )`.
fn negated(cond: &[char]) -> String {
    let text = s(cond);
    let chars: Vec<char> = text.chars().collect();
    let mut depth = 0i32;
    let mut found: Vec<(usize, usize, &str)> = vec![];
    let mut plain = true;
    let mut k = 0;
    while k < chars.len() {
        let c = chars[k];
        let next = chars.get(k + 1).copied().unwrap_or(' ');
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '-' if next == '>' => k += 1,
            '<' | '>' if next == c => k += 1,
            '&' | '|' if depth == 0 && next == c => plain = false,
            '?' if depth == 0 => plain = false,
            '<' | '>' | '=' | '!' if depth == 0 => {
                let two = next == '=';
                let flipped = match (c, two) {
                    ('<', false) => Some(">="),
                    ('<', true) => Some(">"),
                    ('>', false) => Some("<="),
                    ('>', true) => Some("<"),
                    ('=', true) => Some("!="),
                    ('!', true) => Some("=="),
                    _ => None,
                };
                if let Some(op) = flipped {
                    found.push((k, if two { 2 } else { 1 }, op));
                    if two {
                        k += 1;
                    }
                }
            }
            _ => {}
        }
        k += 1;
    }
    match found[..] {
        [(at, len, op)] if plain => {
            let head: String = chars[..at].iter().collect();
            let tail: String = chars[at + len..].iter().collect();
            format!("{head}{op}{tail}")
        }
        _ => format!("!({text})"),
    }
}

/// The `case` text of the arms inside `if (x != k)`: a `switch (x)`'s own cases, or an equality ladder on `x`.
fn arms(source: &[char], clean: &[char], from: usize, to: usize, x: &str, pad: &str) -> Option<String> {
    let start = skip(clean, from);
    if start >= to {
        return None;
    }
    let inner = format!("{pad}    ");
    let switch = re(r"switch\b\s*");
    if let Some(m) = switch.match_at(&clean[start..to], 0) {
        let open = start + m[1]?;
        let close = closing(clean, open)?;
        if s(strip(&clean[open + 1..close])) != x {
            return None;
        }
        let brace = skip(clean, close + 1);
        let end = closing(clean, brace)?;
        if clean.get(brace) != Some(&'{') || skip(clean, end + 1) < to {
            return None;
        }
        return Some(indented(&source[brace + 1..end], pad));
    }
    // An `if (x == K) {..} else if (x == L) {..} [else {..}]` ladder; a bare `break` in it would leave the do loop.
    if has(&clean[from..to], r"\bbreak\b") {
        return None;
    }
    let test = re(&format!(r"if\s*\(\s*(?P<v>{IDENT})\s*==\s*(?P<k>-?\w+)\s*\)\s*\{{"));
    let mut out = String::new();
    let mut at = start;
    loop {
        let m = test.match_at(&clean[at..to], 0)?;
        let tail = &clean[at..to];
        if s(group(tail, &m, test.names["v"])) != x {
            return None;
        }
        let k = s(group(tail, &m, test.names["k"]));
        let open = at + m[1]? - 1;
        let end = closing(clean, open)?;
        out.push_str(&format!("{pad}case {k}:\n{}{inner}break;\n", indented(&source[open + 1..end], &inner)));
        at = skip(clean, end + 1);
        if at >= to {
            return Some(out);
        }
        let other = re(r"else\b\s*");
        let e = other.match_at(&clean[at..to], 0)?;
        at += e[1]?;
        if clean.get(at) == Some(&'{') {
            let end = closing(clean, at)?;
            out.push_str(&format!("{pad}default:\n{}{inner}break;\n", indented(&source[at + 1..end], &inner)));
            return (skip(clean, end + 1) >= to).then_some(out);
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let none = Vec::new;
    let Some((begin, end)) = find(source, name) else { return none() };
    let clean = blank(source);
    let Some(body) = (begin..end).find(|&k| clean[k] == '{') else { return none() };
    let Some(body_end) = closing(&clean, body) else { return none() };
    let head = s(&clean[begin..body]);
    let void = has(&clean[begin..body], r"\bvoid\b[^*(]*\(") && !head.split('(').next().unwrap_or("").contains('*');
    let opening = re(&format!(r"\bdo\s*\{{\s*(?P<label>{IDENT})\s*:(?!:)"));
    let mut out = vec![];
    for m in finditer(&opening, &clean[body + 1..body_end], 0, usize::MAX) {
        let part = &clean[body + 1..body_end];
        let at = body + 1 + m[0].unwrap();
        let (from, to) = span(&m, opening.names["label"]);
        let label = s(&part[from..to]);
        // The loop must be a statement of the function's own body: the code after it then runs to the end.
        let depth = clean[body..at].iter().fold(0i32, |d, &c| d + (c == '{') as i32 - (c == '}') as i32);
        let Some(open) = (at..body_end).find(|&k| clean[k] == '{') else { continue };
        let Some(close) = closing(&clean, open) else { continue };
        let first = body + 1 + m[1].unwrap();
        if depth != 1 || has(&clean[body..body_end], &format!(r"\bgoto\s+{label}\s*;[\s\S]*\bgoto\s+{label}\s*;")) {
            continue;
        }
        let test = re(&format!(r"\bif\s*\(\s*(?P<v>{IDENT})\s*!=\s*(?P<k>-?\w+)\s*\)\s*\{{"));
        for t in finditer(&test, &clean[first..close], 0, usize::MAX) {
            let inside = &clean[first..close];
            let if_at = first + t[0].unwrap();
            let brace = first + t[1].unwrap() - 1;
            let Some(if_end) = closing(&clean, brace) else { continue };
            if skip(&clean, if_end + 1) < close || has(&clean[first..if_at], r"\b(?:break|continue|goto|return|case)\b|[{}]") {
                continue;
            }
            let (x, k) = (s(group(inside, &t, test.names["v"])), s(group(inside, &t, test.names["k"])));
            let jump = re(&format!(r"goto\s+{label}\s*;\s*$"));
            let Some(j) = finditer(&jump, &clean[brace + 1..if_end], 0, usize::MAX).into_iter().next() else { continue };
            let jump_at = brace + 1 + j[0].unwrap();
            if has(&clean[brace + 1..jump_at], r"\b(?:continue|goto)\b") {
                continue;
            }
            // `} while (cond);`
            let word = skip(&clean, close + 1);
            let loop_word = re(r"while\b\s*");
            let Some(w) = loop_word.match_at(&clean[word..body_end], 0) else { continue };
            let paren = word + w[1].unwrap();
            let Some(paren_end) = closing(&clean, paren) else { continue };
            let semi = skip(&clean, paren_end + 1);
            if clean.get(semi) != Some(&';') {
                continue;
            }
            let rest = &clean[semi + 1..body_end];
            if has(rest, &format!(r"\b(?:case|default|goto)\b|(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)")) {
                continue;
            }
            let returns = has(rest, r"(?:^|[;{}])\s*return\b[^;{}]*;\s*$");
            if !returns && !void {
                continue;
            }
            let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let pad = s(&source[line..at]);
            if !pad.chars().all(char::is_whitespace) {
                continue;
            }
            let (one, two, three) = (format!("{pad}    "), format!("{pad}        "), format!("{pad}            "));
            let Some(others) = arms(source, &clean, brace + 1, jump_at, &x, &one) else { continue };
            if has(&others.chars().collect::<Vec<_>>(), &format!(r"\bcase\s+{k}\s*:")) {
                continue;
            }
            let tail_text = &source[semi + 1..body_end];
            let mut tail = if strip(tail_text).is_empty() { String::new() } else { indented(tail_text, &three) };
            if !returns {
                tail.push_str(&format!("{three}return;\n"));
            }
            let exit = negated(strip(&source[paren + 1..paren_end]));
            let before = indented(&source[first..if_at], &one);
            let code = format!(
                "while (1) {{\n{before}{one}switch ({x}) {{\n{one}case {k}:\n{two}if ({exit}) {{\n{tail}{two}}}\n{two}break;\n{others}{one}}}\n{pad}}}\n"
            );
            let mut child: Text = source[..at].to_vec();
            child.extend(code.chars());
            child.extend_from_slice(&source[body_end..]);
            out.push((FAMILY.chars().collect(), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inside_out_switch_loop.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        let text: Text = source.chars().collect();
        variants(&text, &"f".chars().collect::<Text>()).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    const LADDER: &str = "void f(void) {
    s32 m;

    on = 1;
    do {
loop_1:
        recv(&m);
        if (m != 1) {
            switch (m) {
            case 2:
                count -= 1;
                break;
            case 4:
                count += 2;
                break;
            }
            goto loop_1;
        }
    } while ((u32) count >= 2U);
    stop();
    count += 1;
}
";

    #[test]
    fn moves_the_code_after_the_loop_into_the_first_arm() {
        assert_eq!(
            children(LADDER),
            vec!["void f(void) {
    s32 m;

    on = 1;
    while (1) {
        recv(&m);
        switch (m) {
        case 1:
            if ((u32) count < 2U) {
                stop();
                count += 1;
                return;
            }
            break;
        case 2:
            count -= 1;
            break;
        case 4:
            count += 2;
            break;
        }
    }
}
"
            .to_string()]
        );
    }

    #[test]
    fn an_equality_ladder_becomes_cases() {
        let source = "void f(void) {
    do {
loop_1:
        recv(&m);
        if (m != 1) {
            if (m == 2) {
                a();
            } else if (m == 4) {
                b();
            }
            goto loop_1;
        }
    } while (busy);
}
";
        let got = children(source);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("if (!(busy)) {\n                return;"), "{}", got[0]);
        assert!(got[0].contains("case 2:\n            a();\n            break;\n        case 4:\n            b();"), "{}", got[0]);
    }

    #[test]
    fn refuses_other_shapes() {
        for (from, to) in [
            ("stop();", "stop();\nout:"),
            ("switch (m) {", "switch (n) {"),
            ("recv(&m);", "recv(&m);\n        if (m == 0) break;"),
            ("count -= 1;", "continue;"),
            ("void f", "s32 f"),
        ] {
            let source = LADDER.replace(from, to);
            assert_ne!(source, LADDER);
            assert!(children(&source).is_empty(), "{to}");
        }
    }
}
