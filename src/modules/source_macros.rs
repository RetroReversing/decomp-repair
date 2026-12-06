//! The C of one function with its own preprocessor lines applied, so a C parser that knows no preprocessor (the
//! permuter's) can read it. Agents keep helpers as macros of their own (`#define W(p, o) ...`) and m2c's drafts bring
//! their `M2C_FIELD` block: on a GBA game the permuter could not read 23 of 26 near misses for that, and three more
//! were C++ compiler functions written as C inside `extern "C"`. Callers keep the original C for the compiler and use
//! this only to read it; the expanded C compiles to the same code as the original (checked on every one of those).
//!
//! `own_macros(text)`: its `#define` macros expanded where it uses them (an argument's own macros first, `##`
//! pasted), its `#ifdef`/`#ifndef`/`#else`/`#endif` blocks kept or left out by what it defines itself, `#undef`
//! applied, the lines themselves gone. `None` for what this doesn't do (`#` stringizing, `#if` expressions,
//! `#include`, a call that runs past its line, a macro that keeps growing): the C then stays unread, as before.
//!
//! `without_extern_c(text)`: `extern "C"` taken out (a block's braces with it), and whether there was one, so the
//! caller can wrap what it writes from the C in `extern "C" { ... }` again for a C++ compiler.

use std::collections::HashMap;

const MAX_EXPANSIONS: usize = 10_000; // per line: a macro that keeps growing is given up on
const MAX_DEPTH: usize = 50;

type Macros = HashMap<String, (Option<Vec<String>>, String)>;

fn is_word_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic()
}
fn is_word(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

/// A preprocessor line's directive word and the rest, or None for a line of C.
fn directive(line: &str) -> Option<(String, String)> {
    let t = line.trim_start_matches([' ', '\t']);
    let t = t.strip_prefix('#')?;
    let t = t.trim_start_matches([' ', '\t']);
    let end = t.find(|c: char| !is_word(c)).unwrap_or(t.len());
    Some((t[..end].to_string(), t[end..].trim().to_string()))
}

/// `NAME(params) body` or `NAME body` of a `#define`: (name, params or None, body).
fn definition(rest: &str) -> Option<(String, Option<Vec<String>>, String)> {
    let end = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
    if end == 0 || !is_word_start(rest.chars().next()?) {
        return None;
    }
    let name = rest[..end].to_string();
    let after = &rest[end..];
    if let Some(inner) = after.strip_prefix('(') {
        let close = inner.find(')')?;
        let params: Vec<String> =
            inner[..close].split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
        Some((name, Some(params), inner[close + 1..].trim().to_string()))
    } else {
        Some((name, None, after.trim().to_string()))
    }
}

/// Whether a body stringizes (`#x`), which this doesn't do; `##` is fine.
fn stringizes(body: &str) -> bool {
    let b: Vec<char> = body.chars().collect();
    (0..b.len()).any(|i| b[i] == '#' && (i == 0 || b[i - 1] != '#') && b.get(i + 1) != Some(&'#'))
}

pub fn own_macros(text: &str) -> Option<String> {
    let mut macros: Macros = HashMap::new();
    let mut active: Vec<bool> = Vec::new();
    let mut out = String::new();
    for line in text.lines() {
        let Some((word, rest)) = directive(line) else {
            if active.iter().all(|&a| a) {
                out.push_str(&expand(line, &macros, 0)?);
                out.push('\n');
            }
            continue;
        };
        match word.as_str() {
            "ifdef" | "ifndef" => active.push(macros.contains_key(rest.as_str()) == (word == "ifdef")),
            "else" if !active.is_empty() => {
                let last = active.len() - 1;
                active[last] = !active[last];
            }
            "endif" if !active.is_empty() => {
                active.pop();
            }
            _ if !active.iter().all(|&a| a) => {}
            "define" => {
                let (name, params, body) = definition(&rest)?;
                if stringizes(&body) {
                    return None;
                }
                macros.insert(name, (params, body));
            }
            "undef" => {
                macros.remove(rest.as_str());
            }
            "" => {}
            _ => return None,
        }
    }
    Some(out)
}

/// A function-like macro's arguments from the `(` at or after `at` (split at commas outside parentheses), and the
/// index just past its `)`. Ok(None): no `(` follows, the name alone. Err: the call runs past the line.
fn arguments(line: &[char], at: usize) -> Result<Option<(Vec<String>, usize)>, ()> {
    let mut i = at;
    while i < line.len() && (line[i] == ' ' || line[i] == '\t') {
        i += 1;
    }
    if i >= line.len() || line[i] != '(' {
        return Ok(None);
    }
    let (mut depth, mut args, mut start) = (0i32, Vec::new(), i + 1);
    for (j, &c) in line.iter().enumerate().skip(i) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    args.push(line[start..j].iter().collect());
                    return Ok(Some((args, j + 1)));
                }
            }
            ',' if depth == 1 => {
                args.push(line[start..j].iter().collect());
                start = j + 1;
            }
            _ => {}
        }
    }
    Err(())
}

/// Every whole word of `body` that is a parameter replaced by its argument.
fn substitute(body: &str, given: &HashMap<&str, String>) -> String {
    let b: Vec<char> = body.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if is_word(b[i]) {
            let s = i;
            while i < b.len() && is_word(b[i]) {
                i += 1;
            }
            let w: String = b[s..i].iter().collect();
            match given.get(w.as_str()) {
                Some(a) => out.push_str(a),
                None => out.push_str(&w),
            }
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// `a ## b` pasted into `ab`.
fn paste(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    while let Some(at) = rest.find("##") {
        out.push_str(rest[..at].trim_end());
        rest = rest[at + 2..].trim_start();
    }
    out.push_str(rest);
    out
}

/// One line with the macros expanded, again in what they expand to (never a macro inside its own expansion).
fn expand(line: &str, macros: &Macros, depth: usize) -> Option<String> {
    if macros.is_empty() {
        return Some(line.to_string());
    }
    if depth > MAX_DEPTH {
        return None;
    }
    let l: Vec<char> = line.chars().collect();
    let (mut out, mut i, mut count) = (String::new(), 0usize, 0usize);
    while i < l.len() {
        let c = l[i];
        // a string or character literal is passed over whole: no macro is expanded inside one
        if c == '"' || c == '\'' {
            let s = i;
            i += 1;
            while i < l.len() && l[i] != c {
                i += if l[i] == '\\' { 2 } else { 1 };
            }
            i = (i + 1).min(l.len());
            out.extend(&l[s..i]);
            continue;
        }
        if !is_word_start(c) || (i > 0 && is_word(l[i - 1])) {
            out.push(c);
            i += 1;
            continue;
        }
        let s = i;
        while i < l.len() && is_word(l[i]) {
            i += 1;
        }
        let w: String = l[s..i].iter().collect();
        let Some((params, body)) = macros.get(&w) else {
            out.push_str(&w);
            continue;
        };
        let mut body = body.clone();
        if let Some(params) = params {
            let Some((args, end)) = arguments(&l, i).ok()? else {
                out.push_str(&w); // the name alone, not a call: left as it is
                continue;
            };
            if args.len() != params.len() && !(params.is_empty() && args.len() == 1 && args[0].trim().is_empty()) {
                return None;
            }
            // (as the preprocessor does: an argument's own macros first, M2C_FIELD(M2C_FIELD(p, ...), ...))
            let mut expanded = Vec::new();
            for a in &args {
                expanded.push(expand(a, macros, depth + 1)?.trim().to_string());
            }
            let given: HashMap<&str, String> = params.iter().map(|p| p.as_str()).zip(expanded).collect();
            body = substitute(&body, &given);
            i = end;
        }
        count += 1;
        if count > MAX_EXPANSIONS {
            return None;
        }
        let mut inner = macros.clone();
        inner.remove(&w);
        out.push_str(&expand(&paste(&body), &inner, depth + 1)?);
    }
    Some(out)
}

/// `extern "C"` (and `extern "C++"`) at `at`: the index after it and whether a block's `{` follows.
fn extern_c_at(t: &[char], at: usize) -> Option<(usize, bool)> {
    let word: Vec<char> = "extern".chars().collect();
    if t.len() < at + word.len() || t[at..at + word.len()] != word[..] || (at > 0 && is_word(t[at - 1])) {
        return None;
    }
    let mut i = at + word.len();
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    let lit: Vec<char> = "\"C\"".chars().collect();
    let lit2: Vec<char> = "\"C++\"".chars().collect();
    if t.len() >= i + lit.len() && t[i..i + lit.len()] == lit[..] {
        i += lit.len();
    } else if t.len() >= i + lit2.len() && t[i..i + lit2.len()] == lit2[..] {
        i += lit2.len();
    } else {
        return None;
    }
    let mut j = i;
    while j < t.len() && t[j].is_whitespace() {
        j += 1;
    }
    Some(if j < t.len() && t[j] == '{' { (j + 1, true) } else { (i, false) })
}

pub fn without_extern_c(text: &str) -> (String, bool) {
    let t: Vec<char> = text.chars().collect();
    let (mut out, mut closes, mut depth, mut i, mut found) = (String::new(), Vec::new(), 0i32, 0usize, false);
    while i < t.len() {
        if let Some((next, block)) = extern_c_at(&t, i) {
            found = true;
            if block {
                closes.push(depth); // the block's own brace: its closing one goes too
            }
            i = next;
            continue;
        }
        match t[i] {
            '{' => depth += 1,
            '}' => {
                if closes.last() == Some(&depth) {
                    closes.pop();
                    i += 1;
                    continue;
                }
                depth -= 1;
            }
            _ => {}
        }
        out.push(t[i]);
        i += 1;
    }
    if found { (out, true) } else { (text.to_string(), false) }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "source_macros.own_macros" => {
            let src: String = text(a[0]).into_iter().collect();
            Some(opt(own_macros(&src), |t| s(&t.chars().collect::<Vec<_>>())))
        }
        "source_macros.without_extern_c" => {
            let src: String = text(a[0]).into_iter().collect();
            let (t, found) = without_extern_c(&src);
            Some(tuple(&[s(&t.chars().collect::<Vec<_>>()), b(found)]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agents_own_helper_macro_is_expanded_with_its_arguments_first() {
        let src = "#define W(p, o) (*(u16 *)((u8 *)(p) + (o)))\nvoid f(u8 *p) {\n    W(p, W(p, 2)) = 1;\n}\n";
        assert_eq!(own_macros(src).unwrap(),
                   "void f(u8 *p) {\n    (*(u16 *)((u8 *)(p) + ((*(u16 *)((u8 *)(p) + (2)))))) = 1;\n}\n");
    }

    #[test]
    fn pasting_ifdef_undef_and_literals() {
        let src = "#define CAT(a, b) a ## b\n#define ON\n#ifdef ON\nint CAT(x, 1);\n#else\nint gone;\n#endif\n\
                   #ifndef ON\nint gone2;\n#endif\n#undef ON\n#ifdef ON\nint gone3;\n#endif\nchar *s = \"CAT(a,b)\";\n";
        assert_eq!(own_macros(src).unwrap(), "int x1;\nchar *s = \"CAT(a,b)\";\n");
    }

    #[test]
    fn a_name_alone_stays_and_a_macro_never_expands_inside_itself() {
        let src = "#define F(x) F(x + 1)\n#define G 3\nint a = F(G); int (*p)(int) = F;\n";
        assert_eq!(own_macros(src).unwrap(), "int a = F(3 + 1); int (*p)(int) = F;\n");
    }

    #[test]
    fn what_it_cannot_do_is_none() {
        assert!(own_macros("#define S(x) #x\nchar *a = S(b);\n").is_none());
        assert!(own_macros("#if 1\nint a;\n#endif\n").is_none());
        assert!(own_macros("#include \"x.h\"\nint a;\n").is_none());
        assert!(own_macros("#define F(a, b) a\nint x = F(1);\n").is_none());
        assert!(own_macros("#define F(a) a\nint x = F(1,\n 2);\n").is_none());
    }

    #[test]
    fn extern_c_blocks_and_lines_are_taken_out() {
        let (t, found) = without_extern_c("extern \"C\" {\nvoid f(void) { if (1) { g(); } }\n}\n");
        assert!(found);
        assert_eq!(t, "\nvoid f(void) { if (1) { g(); } }\n\n");
        let (t, found) = without_extern_c("extern \"C\" void g(void);\nextern int h;\n");
        assert!(found);
        assert_eq!(t, " void g(void);\nextern int h;\n");
        assert_eq!(without_extern_c("int x;\n"), ("int x;\n".to_string(), false));
    }

    #[test]
    fn dispatch_answers_in_the_wire_format() {
        let src = super::super::fmt::wire("#define A 1\nint x = A;\n");
        assert_ne!(dispatch("source_macros.own_macros", &[&src]).unwrap(), "none");
        let none = super::super::fmt::wire("#if 1\n#endif\n");
        assert_eq!(dispatch("source_macros.own_macros", &[&none]).unwrap(), "none");
    }
}
