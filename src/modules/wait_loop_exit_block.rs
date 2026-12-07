//! A wait loop followed by a loop that runs once it ends (`do { BODY } while (C); for (...) { ... }`) written with
//! the following loop inside the wait loop's exit (`while (1) { BODY if (!(C)) { for (...) { ... } break; } }`).
//!
//! Why (a hypothesis read from the output, not traced in the compiler): GCC 2.7.2's loop pass hoists the invariants
//! of an inner loop to the start of the outermost loop that holds it. With the second loop nested in the first, the
//! table address the second loop indexes is loaded once before the wait loop, into a saved register, and the wait
//! loop's own invariants compete with it, so fewer of them are hoisted; written one after the other, each loop hoists
//! its own and the registers and the frame differ.
//!
//! Case: a 352-instruction KMC GCC 2.7.2 `-O2 -g` N64 task function that waits for an animation frame and then finds
//! a free slot in an 8-entry table: the target loads the table's address before the wait loop and keeps one wait-loop
//! table and the constant 7 inside it. The two loops one after the other scored 2323 (two more saved registers, a
//! larger frame); the slot search inside the wait loop's exit 900.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "wait_loop_exit_block",
    families: &["wait_loop_exit_block"],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "wait_loop_exit_block";
const MAX_CHILDREN: usize = 4;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn has_word(text: &str, word: &str) -> bool {
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(p) = text[from..].find(word) {
        let at = from + p;
        let end = at + word.len();
        if (at == 0 || !is_ident(b[at - 1] as char)) && (end >= b.len() || !is_ident(b[end] as char)) {
            return true;
        }
        from = end;
    }
    false
}

fn indent(l: &str) -> &str {
    &l[..l.len() - l.trim_start().len()]
}

/// Brace depth change of a line, ignoring string and character literals.
fn depth(l: &str) -> i32 {
    let (mut d, mut quote) = (0, None::<char>);
    let mut chars = l.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == '\\' {
                    chars.next();
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '{' => d += 1,
                '}' => d -= 1,
                '/' if chars.clone().next() == Some('/') => break,
                _ => {}
            },
        }
    }
    d
}

/// The line that closes the block opened on line `open` (a line ending in `{`), if the block is balanced.
fn close(lines: &[&str], open: usize) -> Option<usize> {
    let mut d = 0;
    for (j, l) in lines.iter().enumerate().skip(open) {
        d += depth(l);
        if d == 0 {
            return Some(j);
        }
    }
    None
}

/// `} while (C);` -> `C`
fn tail_condition(l: &str) -> Option<String> {
    let s = l.trim().strip_prefix('}')?.trim_start().strip_prefix("while")?.trim_start();
    let inner = s.strip_suffix(';')?.trim_end().strip_prefix('(')?.strip_suffix(')')?;
    // the outer parentheses must be one pair
    let mut d = 0;
    for c in inner.chars() {
        d += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if d < 0 {
            return None;
        }
    }
    (d == 0 && !inner.trim().is_empty()).then(|| inner.trim().to_string())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let text: String = source.iter().collect();
    let head: String = source[..fs].iter().collect();
    let body: String = source[fs..fe].iter().collect();
    let tail: String = source[fe..].iter().collect();
    let lines: Vec<&str> = body.split('\n').collect();
    let mut out = vec![];
    for i in 0..lines.len() {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        if lines[i].trim() != "do {" {
            continue;
        }
        let ind = indent(lines[i]);
        let Some(end) = close(&lines, i) else { continue };
        if indent(lines[end]) != ind {
            continue;
        }
        let Some(cond) = tail_condition(lines[end]) else { continue };
        // a `continue` in the body would skip the test once the loop is `while (1)`
        if lines[i + 1..end].iter().any(|l| has_word(l, "continue")) {
            continue;
        }
        // blank lines between the two loops are dropped
        let mut next = end + 1;
        while lines.get(next).is_some_and(|l| l.trim().is_empty()) {
            next += 1;
        }
        let Some(first) = lines.get(next) else { continue };
        let t = first.trim_start();
        let opens = (t.starts_with("for (") || t.starts_with("while (")) && t.ends_with('{');
        if !opens || indent(first) != ind {
            continue;
        }
        let Some(stop) = close(&lines, next) else { continue };
        let mut new: Vec<String> = lines[..i].iter().map(|l| l.to_string()).collect();
        new.push(format!("{ind}while (1) {{"));
        new.extend(lines[i + 1..end].iter().map(|l| l.to_string()));
        new.push(format!("{ind}    if (!({cond})) {{"));
        for l in &lines[next..=stop] {
            new.push(if l.trim().is_empty() { l.to_string() } else { format!("        {l}") });
        }
        new.push(format!("{ind}        break;"));
        new.push(format!("{ind}    }}"));
        new.push(format!("{ind}}}"));
        new.extend(lines[stop + 1..].iter().map(|l| l.to_string()));
        let child = format!("{head}{}{tail}", new.join("\n"));
        if child != text {
            out.push((cs(FAMILY), cs(&child)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wait_loop_exit_block.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = concat!(
        "void f(struct A *a) {\n    u16 i;\n\n",
        "    do {\n        wait(1);\n        s = a->anim;\n    } while (s->seq != g(7) || s->frame != 7);\n",
        "    for (i = 0; i < 8; i++) {\n        if (T[i] == NULL) {\n            T[i] = a;\n            break;\n        }\n    }\n",
        "    h(0x51);\n}\n"
    );

    #[test]
    fn nests_the_following_loop_in_the_exit() {
        let out = texts(SRC);
        assert_eq!(out.len(), 1, "{out:?}");
        let want = concat!(
            "    while (1) {\n        wait(1);\n        s = a->anim;\n",
            "        if (!(s->seq != g(7) || s->frame != 7)) {\n",
            "            for (i = 0; i < 8; i++) {\n                if (T[i] == NULL) {\n                    T[i] = a;\n",
            "                    break;\n                }\n            }\n",
            "            break;\n        }\n    }\n    h(0x51);\n}\n"
        );
        assert!(out[0].ends_with(want), "{}", out[0]);
    }

    #[test]
    fn leaves_a_body_with_continue_or_no_following_loop_alone() {
        let spaced = SRC.replace("    for (i = 0;", "\n    for (i = 0;");
        assert_eq!(texts(&spaced), texts(SRC));
        let with_continue = SRC.replace("wait(1);", "if (x) continue;");
        assert!(texts(&with_continue).is_empty());
        let no_loop = SRC.replace("    for (i = 0; i < 8; i++) {", "    if (i) {");
        assert!(texts(&no_loop).is_empty());
    }
}
