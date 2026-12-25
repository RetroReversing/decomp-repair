//! Rust-only repair: a "remove one element" shift that walks a destination and a source cursor over each of several
//! arrays, written as the counter indexing the arrays:
//!
//! ```c
//! i = first;                              for (i = first; i < n; i++) {
//! if (i < n) {                                A[i] = *(A + (i + 1));
//!     t = A; d = t + i;                       B[i] = *(B + (i + 1));
//!     u = A; s = u + (i + 1);      ->     }
//!     ... the same for B ...
//!     do { *d = *s; s++; d++; i++; } while (i < n);
//! }
//! ```
//!
//! `do { } while (0)` wrappers around or inside the setup are dropped, and a cursor's net step is added up (`d += 2;
//! d--;`). A rule can't: each cursor has to be traced back to its array through the setup and the copies kept in order.
//! Case: an N64 game, SN GCC 2.8.1 -O2, four parallel record arrays.
use super::integer_repair_support::view;
use super::pattern_repairs::{close, finditer, group, re_m};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 191,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "paired_cursor_shift";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Each match as character positions and its groups.
fn all(text: &str, pattern: &str) -> Vec<(usize, usize, Vec<String>)> {
    let chars = cs(text);
    let pattern = re_m(pattern);
    finditer(&pattern, &chars, 0, chars.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(&chars, m, i))).collect()))
        .collect()
}

/// `text` without its `do {` ... `} while (0);` wrappers; None where one holds a `break` or `continue`.
fn unwrapped(text: &str) -> Option<String> {
    let mut text = cs(text);
    loop {
        let found = all(&s(&text), r"\bdo\s*\{").into_iter().find_map(|(start, end, _)| {
            let shut = close(&text, end - 1, '{', '}')?.checked_sub(1)?;
            let tail = s(&text[shut + 1..(shut + 40).min(text.len())]);
            let zero = all(&tail, r"\A\s*while\s*\(\s*0\s*\)\s*;").first().map(|m| m.1)?;
            Some((start, end, shut, shut + 1 + zero))
        });
        let Some((start, end, shut, after)) = found else { return Some(s(&text)) };
        if !all(&s(&text[end..shut]), r"\b(?:break|continue)\b").is_empty() {
            return None;
        }
        text = text[..start].iter().chain(&text[end..shut]).chain(&text[after..]).copied().collect();
    }
}

/// The body's copies as (destination, source) cursors, when it holds nothing but copies, cursor steps and the counter's,
/// with every cursor and the counter stepped by one in all.
fn copies(body: &str, counter: &str) -> Option<Vec<(String, String)>> {
    let (mut pairs, mut steps) = (Vec::new(), BTreeMap::<String, i64>::new());
    for piece in body.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        if let Some(m) = all(piece, r"\A\*\s*(\w+)(\+\+)?\s*=\s*\*\s*(\w+)(\+\+)?\Z").first() {
            let (d, s) = (m.2[0].clone(), m.2[2].clone());
            // A cursor stepped before its copy would read the next element.
            if steps.contains_key(&d) || steps.contains_key(&s) {
                return None;
            }
            for (name, post) in [(&d, &m.2[1]), (&s, &m.2[3])] {
                if !post.is_empty() {
                    *steps.entry(name.clone()).or_insert(0) += 1;
                }
            }
            pairs.push((d, s));
        } else if let Some(m) = all(piece, r"\A(\w+)\s*(\+\+|--)\Z").first() {
            *steps.entry(m.2[0].clone()).or_insert(0) += if m.2[1] == "++" { 1 } else { -1 };
        } else if let Some(m) = all(piece, r"\A(\w+)\s*([+-])=\s*(\d+)\Z").first() {
            let by: i64 = m.2[2].parse().ok()?;
            *steps.entry(m.2[0].clone()).or_insert(0) += if m.2[1] == "+" { by } else { -by };
        } else {
            return None;
        }
    }
    let mut stepped: Vec<&String> = pairs.iter().flat_map(|(d, s)| [d, s]).collect();
    let cursors = stepped.len();
    let counter = counter.to_string();
    stepped.push(&counter);
    stepped.sort();
    stepped.dedup();
    let whole = !pairs.is_empty() && stepped.len() == cursors + 1 && steps.len() == stepped.len();
    (whole && stepped.iter().all(|n| steps.get(*n) == Some(&1))).then_some(pairs)
}

fn rewrite(body: &str, global: &str) -> Option<(String, String, String)> {
    let looped = all(body, r"\bdo\s*\{([^{}]*)\}\s*while\s*\(\s*(\w+)\s*<\s*(\w+)\s*\)\s*;");
    for (start, end, g) in looped {
        let (inner, counter, limit) = (&g[0], &g[1], &g[2]);
        let Some(pairs) = copies(inner, counter) else { continue };
        let chars = cs(body);
        let head = s(&chars[..start]);
        // `i = first; if (i < n) {` (or `if (first < n)`), then only the setup up to the loop.
        let guard = format!(r"\b{counter}\s*=\s*(\w+)\s*;\s*if\s*\(\s*(\w+)\s*<\s*{limit}\s*\)\s*\{{([^{{}}]*)\Z");
        let Some((from, _, g)) = all(&head, &guard).into_iter().next() else { continue };
        let (first, tested, setup) = (&g[0], &g[1], &g[2]);
        if tested != first && tested != counter {
            continue;
        }
        let Some(tail) = all(&s(&chars[end..]), r"\A\s*\}").first().map(|m| m.1) else { continue };
        // Every setup statement is `x = ARRAY;` or `cursor = x + i;` / `x + (i + 1);`.
        let (mut alias, mut at) = (BTreeMap::<String, String>::new(), BTreeMap::<String, (String, u8)>::new());
        let mut read = true;
        for piece in setup.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            let cursor = format!(r"\A(\w+)\s*=\s*(\w+)\s*\+\s*(?:{counter}|(\(\s*{counter}\s*\+\s*1\s*\)))\Z");
            if let Some(m) = all(piece, &cursor).first() {
                let array = alias.get(&m.2[1]).unwrap_or(&m.2[1]).clone();
                read &= at.insert(m.2[0].clone(), (array, u8::from(!m.2[2].is_empty()))).is_none();
            } else if let Some(m) = all(piece, r"\A(\w+)\s*=\s*(\w+)\Z").first() {
                let array = alias.get(&m.2[1]).unwrap_or(&m.2[1]).clone();
                alias.insert(m.2[0].clone(), array);
            } else {
                read = false;
            }
        }
        let mut lines = String::new();
        for (d, src) in &pairs {
            match (at.get(d), at.get(src)) {
                (Some((a, 0)), Some((b, 1))) if a == b && !all(global, &format!(r"\bextern\b[^;()=]*\b{a}\s*\[")).is_empty() => {
                    lines.push_str(&format!("        {a}[{counter}] = *({a} + ({counter} + 1));\n"));
                }
                _ => read = false,
            }
        }
        if !read || at.len() != 2 * pairs.len() {
            continue;
        }
        // The cursors and aliases go; none may be read outside the replaced stretch.
        let kept = format!("{}\u{1}{}", s(&chars[..from]), s(&chars[end + tail..]));
        let mut out = format!(
            "{}for ({counter} = {first}; {counter} < {limit}; {counter}++) {{\n{lines}    }}{}",
            s(&chars[..from]),
            s(&chars[end + tail..])
        );
        let mut gone = true;
        for name in at.keys().chain(alias.keys()) {
            let declaration = format!(r"^[ \t]*[A-Za-z_]\w*[ \t]*\**[ \t]*\b{name}[ \t]*;[ \t]*\n");
            let rest = match all(&kept, &declaration).first() {
                Some(m) => cs(&kept)[..m.0].iter().chain(&cs(&kept)[m.1..]).collect(),
                None => kept.clone(),
            };
            gone &= all(&rest, &format!(r"(?<![\w.>]){name}\b")).is_empty();
            if let Some(m) = all(&out, &declaration).first() {
                out = cs(&out)[..m.0].iter().chain(&cs(&out)[m.1..]).collect();
            } else {
                gone = false;
            }
        }
        if gone {
            return Some((out, counter.clone(), first.clone()));
        }
    }
    None
}

/// At most two children: the counted loop, and the same loop counting on the value the counter started from.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return Vec::new() };
    let body = s(&source[part.opening..part.end]);
    let Some(body) = unwrapped(&body) else { return Vec::new() };
    let before = s(&source[..part.opening]);
    let Some((out, counter, first)) = rewrite(&body, &before) else { return Vec::new() };
    let after = s(&source[part.end..]);
    let mut children = vec![out.clone()];
    // The starting value is a parameter and the counter has no other use: count on the parameter itself.
    let header = before.rsplit(['}', ';']).next().unwrap_or("");
    let parameter = !all(header, &format!(r"\b{first}\s*[,)]")).is_empty();
    let declaration = format!(r"^[ \t]*(?:s32|u32|int)[ \t]+{counter}[ \t]*;[ \t]*\n");
    if let (true, Some(m)) = (parameter, all(&out, &declaration).first()) {
        let without: String = cs(&out)[..m.0].iter().chain(&cs(&out)[m.1..]).collect();
        let head = format!("for ({counter} = {first}; ");
        if without.matches(&head).count() == 1 && all(&without, &format!(r"\b{first}\b")).len() == 1 {
            let mut named = without.replace(&head, "for (; ");
            for (start, end, _) in all(&named, &format!(r"(?<![\w.>]){counter}\b")).into_iter().rev() {
                let chars = cs(&named);
                named = format!("{}{first}{}", s(&chars[..start]), s(&chars[end..]));
            }
            children.push(named);
        }
    }
    children.into_iter().map(|child| (cs(FAMILY), cs(&format!("{before}{child}{after}")))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "paired_cursor_shift.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern Row rows[];\nextern Cell cells[];\nextern s32 count;\n\nvoid f(s32 at) {\n    Row *t1;\n    Row *d1;\n    Row *s1;\n    Cell *d2;\n    Cell *s2;\n    s32 n;\n\n    count = count - 1;\n    n = at; do { if (at < count) {\n        do {\n        t1 = rows;\n        d1 = t1 + n;\n    } while (0);\n        s1 = t1 + (n + 1);\n        d2 = cells + n;\n        s2 = cells + (n + 1);\n        do {\n            *d1 = *s1;\n            *d2 = *s2;\n            s2++;\n            d1 += 2; d1--; d2++; s1++;\n            n++;\n        } while (n < count);\n    } } while (0);\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|x| s(&x.1)).collect()
    }

    #[test]
    fn paired_cursors_become_an_indexed_shift() {
        let out = children(SOURCE);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("for (n = at; n < count; n++) {\n        rows[n] = *(rows + (n + 1));\n        cells[n] = *(cells + (n + 1));\n    }"), "{}", out[0]);
        assert!(out[1].contains("for (; at < count; at++) {") && out[1].contains("rows[at] = *(rows + (at + 1));"), "{}", out[1]);
        for gone in ["d1", "s2", "t1", "do "] {
            assert!(!out[0].contains(gone), "{gone}: {}", out[0]);
        }
    }

    #[test]
    fn a_cursor_stepped_by_two_or_read_later_is_left_alone() {
        assert!(children(&SOURCE.replace("d1 += 2; d1--;", "d1 += 2;")).is_empty());
        assert!(children(&SOURCE.replace("    } } while (0);\n}", "    } } while (0);\n    count = d1->x;\n}")).is_empty());
        assert!(children("void f(s32 a) {\n}\n").is_empty());
    }
}
