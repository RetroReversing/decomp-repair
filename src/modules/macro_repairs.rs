//! macro_repairs.py: bounded repairs outside opaque macro regions; never expand or rewrite directives.
//!
//! Conditional directives (`#if 0/1`, `#ifdef`, `#ifndef`, `#if [!]defined(X)`, `#elif`, `#else`, `#endif`) are evaluated
//! for a compile that defines only what the text itself `#define`s: the taken branch is what a family sees, the directive
//! lines and the branch not taken are masked to blanks and protected, so a child keeps every directive block verbatim.
//! Before, any such line made `prepare` decline and a function with an `#ifdef PORT` block got almost no repairs. A condition
//! it cannot evaluate (`#if VERSION > 2`) still declines.
//!
//! `variants` takes the Python's `generate` callable as a closure (`generate(masked) -> [(family, candidate)]`); the
//! differential test (tests/modgen/macro_repairs.py) gives both sides the same deterministic generator, built from a
//! list of `[family, old, new]` replace-first rules.
use super::csource::{blank, rfind_char};
use super::difflib::Matcher;
use super::{cs, rx};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const IDENT: &str = r"[A-Za-z_]\w*";

pub type Protected = Vec<(usize, usize)>;

fn contains(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.windows(p.len()).any(|w| w == &p[..])
}

fn find_char(t: &[char], ch: char, from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == ch)
}

/// The word after `#` on a directive line (`define`, `ifdef`, ...).
fn keyword(line: &[char]) -> Option<String> {
    let rest: String = line.iter().collect();
    let rest = rest.trim_start().strip_prefix('#')?.trim_start();
    let word: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    Some(word)
}

/// Whether an `#if`-family line is true for a compile that defines only what the text itself `#define`s (a build flag such as
/// a port's `PORT` is not set when the original compiler is run). `None`: a condition this reader does not evaluate, which
/// leaves the source unmasked as before.
fn condition(word: &str, line: &[char], defined: &BTreeSet<String>) -> Option<bool> {
    let text: String = line.iter().collect();
    let rest = text.trim_start().strip_prefix('#')?.trim_start().strip_prefix(word)?.trim();
    let name = |s: &str| -> Option<String> {
        let s = s.trim().trim_start_matches('(').trim_end_matches(')').trim();
        (!s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| s.to_string())
    };
    match word {
        "ifdef" => Some(defined.contains(&name(rest)?)),
        "ifndef" => Some(!defined.contains(&name(rest)?)),
        "if" | "elif" => {
            let (negated, rest) = match rest.strip_prefix('!') { Some(r) => (true, r.trim()), None => (false, rest) };
            let value = match rest {
                "0" => false,
                "1" => true,
                _ => defined.contains(&name(rest.strip_prefix("defined")?)?),
            };
            Some(value != negated)
        }
        _ => None,
    }
}

const COVERAGE: &str = "Macro repair coverage: conditional, multiline, included or token-pasting directives require preprocessing evidence; deterministic macro-region repairs skipped.";
const PROTECTED: &str = "Macro repair coverage: directives and macro-dependent statements are protected; only unaffected regions are eligible.";

/// `prepare(source, header='')`: `(masked or None, protected spans, coverage message)`.
pub fn prepare(source: &[char], header: &[char]) -> (Option<Vec<char>>, Protected, String) {
    let (masked, protected, _, message) = prepare_parts(source, header);
    (masked, protected, message)
}

/// `prepare` plus the protected spans an edit may stand on both sides of: conditional directive lines and the branches the
/// compile never takes. They change no statement of the compiled text, so a repair whose edits lie before and after an
/// `#ifdef` block is still one coherent edit (a counter's declaration above the block and its loop below it); a `#define`
/// line or a statement a macro touches keeps blocking such an edit as before.
fn prepare_parts(source: &[char], header: &[char]) -> (Option<Vec<char>>, Protected, Protected, String) {
    let none = || (None, vec![], vec![], COVERAGE.to_string());
    let clean = blank(source);
    let line_re = rx(&[&cs(r"(?m)^[ \t]*#[^\n]*(?:\n|$)")], 0);
    let lines: Vec<(usize, usize)> = line_re.find_all(&clean).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
    let define = rx(&[&cs(&format!(r"(?:[ \t]*#[ \t]*define[ \t]+({IDENT})(?:\([^\n)]*\))?[^\n]*\n?)\Z"))], 0);
    let banned = rx(&[&cs(r"\b(?:volatile|restrict|asm|__asm__)\b")], 0);
    let ident = rx(&[&cs(IDENT)], 0);
    let mut definitions: Vec<(Vec<char>, BTreeSet<Vec<char>>)> = vec![]; // insertion-ordered dict
    // Text the compiler never sees (the branch of an `#ifdef` that is not taken); masked and protected like the directives.
    let mut inactive: Protected = vec![];
    let mut conditional: Protected = vec![];
    for (which, text) in [header, source].into_iter().enumerate() {
        let b = blank(text);
        let found: Vec<(usize, usize)> = line_re.find_all(&b).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        // (the enclosing text is compiled, a branch was already taken, this branch is compiled)
        let mut stack: Vec<(bool, bool, bool)> = vec![];
        for (n, &(ls, le)) in found.iter().enumerate() {
            let line = &b[ls..le];
            let active = stack.last().is_none_or(|t| t.2);
            if which == 1 && keyword(line).is_some_and(|w| matches!(w.as_str(), "if" | "ifdef" | "ifndef" | "elif" | "else" | "endif")) { conditional.push((ls, le)); }
            match keyword(line) {
                Some(word) if matches!(word.as_str(), "if" | "ifdef" | "ifndef" | "elif" | "else" | "endif") => {
                    if line.contains(&'\\') { return none(); }
                    let known: BTreeSet<String> = definitions.iter().map(|(k, _)| k.iter().collect()).collect();
                    let parent = if word == "elif" || word == "else" || word == "endif" { stack.last().map_or(true, |t| t.0) } else { active };
                    let cond = |parent: bool| if parent { condition(&word, line, &known) } else { Some(false) };
                    match word.as_str() {
                        "endif" => { if stack.pop().is_none() { return none(); } }
                        "else" => match stack.last_mut() {
                            Some(t) => { t.2 = t.0 && !t.1; t.1 = true; }
                            None => return none(),
                        },
                        "elif" => {
                            let Some(&(parent, taken, _)) = stack.last() else { return none() };
                            let Some(c) = (if taken { Some(false) } else { cond(parent) }) else { return none() };
                            *stack.last_mut().unwrap() = (parent, taken || c, parent && !taken && c);
                        }
                        _ => {
                            let Some(c) = cond(parent) else { return none() };
                            stack.push((parent, c, parent && c));
                        }
                    }
                }
                _ if !active => {}
                Some(word) if word == "define" => {
                    let hit = define.match_at(line, 0);
                    let ok = hit.as_ref().is_some_and(|_| {
                        let ls: Vec<char> = line.iter().copied().skip_while(|c| py_isspace(*c)).collect();
                        !line.contains(&'\\') && !ls.iter().skip(1).any(|c| *c == '#') && banned.search(line, 0).is_none()
                    });
                    if !ok {
                        return none();
                    }
                    let h = hit.unwrap();
                    let name = line[h[2].unwrap()..h[3].unwrap()].to_vec();
                    let mut set: BTreeSet<Vec<char>> = ident.find_all(line).iter().map(|m| line[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
                    set.remove(&name);
                    set.remove(&cs("define"));
                    if let Some(e) = definitions.iter_mut().find(|(k, _)| *k == name) { e.1 = set; } else { definitions.push((name, set)); }
                }
                _ => return none(),
            }
            if which == 1 && !stack.last().is_none_or(|t| t.2) {
                inactive.push((le, found.get(n + 1).map_or(b.len(), |next| next.0)));
            }
        }
        if !stack.is_empty() { return none(); }
    }
    let mut names: BTreeSet<Vec<char>> = definitions.iter().map(|(k, _)| k.clone()).collect();
    loop {
        let mut expanded = names.clone();
        if !names.is_empty() {
            for n in &names {
                if let Some((_, d)) = definitions.iter().find(|(k, _)| k == n) {
                    expanded.extend(d.iter().cloned());
                }
            }
        }
        let changed = expanded != names;
        names = expanded;
        if !changed { break; }
    }
    let mut protected: Protected = lines.clone();
    protected.extend(inactive.iter().copied());
    for hit in ident.find_all(&clean) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if !names.contains(&clean[hs..he]) { continue; }
        let start = ";{}\n".chars().map(|c| rfind_char(&clean, c, hs)).max().unwrap() + 1;
        let stops: Vec<usize> = ";{}\n".chars().filter_map(|c| find_char(&clean, c, he)).collect();
        let end = match stops.iter().min() { Some(p) => p + 1, None => clean.len() };
        protected.push((start as usize, end));
    }
    let mut masked = source.to_vec();
    let mut hidden = lines.clone();
    hidden.extend(inactive.iter().copied());
    for &(s, e) in hidden.iter() {
        let repl: Vec<char> = source[s..e].iter().map(|c| if *c == '\n' { '\n' } else { ' ' }).collect();
        masked.splice(s..e, repl);
    }
    inactive.extend(conditional);
    (Some(masked), protected, inactive, PROTECTED.to_string())
}

/// `variants(source, name, generate, header='')`: at most 24 candidates, edits kept clear of protected spans.
pub fn variants(source: &[char], generate: &dyn Fn(&[char]) -> Vec<(String, Vec<char>)>, header: &[char]) -> Vec<(String, Vec<char>)> {
    let (masked, protected, soft, _) = prepare_parts(source, header);
    let Some(masked) = masked else { return vec![] };
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for (family, candidate) in generate(&masked) {
        if contains(&blank(&candidate), "#") { continue; }
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
        let mut broke = false;
        for (tag, a, b, c, d) in Matcher::new(&masked, &candidate).opcodes() {
            if tag == "equal" { continue; }
            if protected.iter().any(|&(s, e)| (a < e && b > s) || (a == b && s <= a && a <= e)) {
                broke = true;
                break;
            }
            edits.push((a, b, candidate[c..d].to_vec()));
        }
        if !broke {
            if !edits.is_empty() {
                let lo = edits.iter().map(|e| e.0).min().unwrap();
                let hi = edits.iter().map(|e| e.1).max().unwrap();
                if protected.iter().filter(|p| !soft.iter().any(|q| q.0 <= p.0 && p.1 <= q.1)).any(|&(s, e)| lo < e && hi > s) { continue; }
            }
            let mut text = source.to_vec();
            for (a, b, v) in edits.iter().rev() {
                text.splice(*a..*b, v.iter().copied());
            }
            if !edits.is_empty() && !out.iter().any(|(f, t)| *f == family && *t == text) {
                out.push((family, text));
            }
        }
        if out.len() >= 24 { break; }
    }
    out
}

/// `diagnostic(source)`: the coverage message when the source has directives, else `''`.
pub fn diagnostic(source: &[char]) -> String {
    if rx(&[&cs(r"(?m)^[ \t]*#")], 0).search(&blank(source), 0).is_some() { prepare(source, &[]).2 } else { String::new() }
}

/// Test generator shared with the Python stand-in: each rule `[family, old, new]` yields `(family, text.replace(old, new, 1))`.
pub fn rules_generate(rules: &[(String, Vec<char>, Vec<char>)], text: &[char]) -> Vec<(String, Vec<char>)> {
    rules.iter().map(|(f, old, new)| {
        let at = if old.is_empty() { Some(0) } else { (0..=text.len().saturating_sub(old.len())).find(|&i| i + old.len() <= text.len() && text[i..i + old.len()] == old[..]) };
        let t = match at {
            Some(i) => { let mut t = text[..i].to_vec(); t.extend_from_slice(new); t.extend_from_slice(&text[i + old.len()..]); t }
            None => text.to_vec(),
        };
        (f.clone(), t)
    }).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "macro_repairs.prepare" => {
            let (m, p, msg) = prepare(&text(a[0]), &text(a[1]));
            Some(tuple(&[opt(m, |v| s(&v)), list(&p, |(x, y)| tuple(&[x.to_string(), y.to_string()])), s(&cs(&msg))]))
        }
        "macro_repairs.variants" => {
            let rules: Vec<(String, Vec<char>, Vec<char>)> = items(a[2]).iter().map(|r| {
                let p = items(r);
                (text(p[0]).iter().collect(), text(p[1]), text(p[2]))
            }).collect();
            let gen = |t: &[char]| rules_generate(&rules, t);
            Some(list(&variants(&text(a[0]), &gen, &text(a[3])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "macro_repairs.diagnostic" => Some(s(&cs(&diagnostic(&text(a[0]))))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::for_init_to_declaration;

    fn run(src: &str) -> Vec<String> {
        let name = cs("f");
        let generate = |masked: &[char]| -> Vec<(String, Vec<char>)> {
            for_init_to_declaration::variants(masked, &name).into_iter().map(|(f, t)| (f.iter().collect(), t)).collect()
        };
        variants(&cs(src), &generate, &[]).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const HEAD: &str = "void f(s32 n, s32 c, s32 d) {\n    int j;\n    s32 z0;\n";
    const TAIL: &str = "    if (c) {\n        for (j = 0; j < n; j++) {\n            a[j] = 0;\n        }\n    } else {\n        g();\n    }\n}\n";

    #[test]
    fn plain_source_gets_a_child() {
        let src = format!("{HEAD}{TAIL}");
        assert!(run(&src).iter().any(|c| c.contains("int j = 0;")), "{:?}", run(&src));
    }

    #[test]
    fn an_ifdef_block_keeps_every_family_running_and_is_restored_verbatim() {
        let block = "#ifdef PORT\n    port_hook(1);\n#else\n    orig_hook(1);\n#endif\n";
        let src = format!("{HEAD}{block}{TAIL}");
        let out = run(&src);
        assert!(!out.is_empty(), "directives made the family skip");
        for child in &out {
            assert!(child.contains(block), "a child lost or changed the directive block: {child}");
        }
        assert!(out.iter().any(|c| c.contains("int j = 0;")), "{out:?}");
    }

    #[test]
    fn the_branch_not_compiled_is_never_read_or_edited() {
        // PORT is not defined: the `#else` arm is the compiled one, the `#ifdef` arm (an unbalanced brace) is hidden
        let src = "void f(void) {\n    s32 i;\n#ifdef PORT\n    if (x) {\n#else\n    if (y) {\n#endif\n        i = 0;\n    }\n    for (; i < 4; i++) {\n        g(i);\n    }\n}\n";
        let (masked, protected, _) = prepare(&cs(src), &[]);
        let masked: String = masked.expect("an #ifdef is evaluated").iter().collect();
        assert!(masked.contains("if (y) {") && !masked.contains("if (x) {") && !masked.contains('#'), "{masked}");
        assert_eq!(masked.len(), src.len());
        assert!(protected.iter().any(|&(s, e)| src[s..e].contains("if (x) {")));
        for child in run(src) {
            assert!(child.contains("#ifdef PORT\n    if (x) {\n#else\n    if (y) {\n#endif\n"), "{child}");
        }
    }

    #[test]
    fn a_define_makes_its_ifdef_arm_the_compiled_one() {
        let src = "#define PORT 1\nvoid f(void) {\n#ifdef PORT\n    a();\n#else\n    b();\n#endif\n}\n";
        let masked: String = prepare(&cs(src), &[]).0.unwrap().iter().collect();
        assert!(masked.contains("a();") && !masked.contains("b();"), "{masked}");
    }

    #[test]
    fn nested_if_zero_and_elif_chains_are_evaluated() {
        let src = "void f(void) {\n#if 0\n    a();\n#elif defined(PORT)\n    b();\n#elif !defined(PORT)\n    c();\n#endif\n}\n";
        let masked: String = prepare(&cs(src), &[]).0.unwrap().iter().collect();
        assert!(masked.contains("c();") && !masked.contains("a();") && !masked.contains("b();"), "{masked}");
    }

    #[test]
    fn a_condition_it_cannot_evaluate_still_declines() {
        let src = "void f(void) {\n#if VERSION > 2\n    a();\n#endif\n}\n";
        assert!(prepare(&cs(src), &[]).0.is_none());
        assert!(prepare(&cs("void f(void) {\n#ifdef A\n    a();\n}\n"), &[]).0.is_none());
        assert!(prepare(&cs("void f(void) {\n#endif\n}\n"), &[]).0.is_none());
    }
}
