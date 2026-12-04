//! Rust-only repair: a pointer that several loops in a row step through (`c += 0x58;` in one loop, `c += 0x50;` in
//! the next ones, each loop starting where the last one ended), handed on to a fresh local at a loop boundary
//! (`d = c;`, and `d` from there on).
//!
//! One variable for the whole chain is one pseudo for GCC, live from the first loop to the last, so the allocator gives
//! it one register for all of them; the game's own code started a new pointer for a later loop, which the target shows
//! as a register copy between the loops (`move $t0, $a2`) and a different register for the later loops' base. A
//! 1,440-instruction SN GCC 2.8.1 N64 byte-swapping loader (three 0x58-record loops, then three 0x50-record loops
//! through one cursor) needed two such copies, one before the first 0x50 loop and one before the last: 1420 -> 1175 and
//! 920 -> 795. A boundary is between two consecutive top-level statements that each step the pointer inside a loop;
//! every subset of the boundaries is offered (one child each, earliest first), since which loops the original grouped
//! is not visible in the source. Renaming every later use is the same program: the new local holds the old value
//! and the old one is never read again. Proposals; the byte judge decides.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_chain_cursor_split",
    families: &["loop_chain_cursor_split"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "loop_chain_cursor_split";
const LIMIT: usize = 16;
const FRESH: [&str; 8] = ["d", "e", "f", "g", "q", "cur", "next", "rec"];

fn ok(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn word_at(s: &str, i: usize, w: &str) -> bool {
    let b = s.as_bytes();
    s[i..].starts_with(w) && (i == 0 || !ok(b[i - 1])) && (i + w.len() >= b.len() || !ok(b[i + w.len()]))
}

fn has_word(s: &str, w: &str) -> bool {
    (0..s.len()).any(|i| s.is_char_boundary(i) && word_at(s, i, w))
}

fn rename(s: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        if s.is_char_boundary(i) && word_at(s, i, from) {
            out.push_str(to);
            i += from.len();
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_') && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn is_const(s: &str) -> bool {
    let s = s.trim().trim_end_matches(['u', 'U']);
    !s.is_empty() && (s.chars().all(|c| c.is_ascii_digit()) || (s.starts_with("0x") || s.starts_with("0X")) && s.len() > 2 && s[2..].chars().all(|c| c.is_ascii_hexdigit()))
}

/// Brace depth at the start of each line (strings and comments are not expected in a function's C here).
fn depths(lines: &[String]) -> Vec<i32> {
    let mut d = 0;
    let mut out = Vec::with_capacity(lines.len());
    for l in lines {
        out.push(d);
        d += l.matches('{').count() as i32 - l.matches('}').count() as i32;
    }
    out
}

/// The function body's top-level statements that open a block: (first line, last line).
fn constructs(lines: &[String], dep: &[i32]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut j = 0;
    while j < lines.len() {
        let opens = lines[j].matches('{').count() as i32 - lines[j].matches('}').count() as i32;
        if dep[j] == 1 && opens > 0 {
            let mut k = j + 1;
            while k < lines.len() && dep[k] > 1 {
                k += 1;
            }
            // k is the first line back at depth 1 (after the closing line); the construct ends on the line before,
            // or on k itself when that line closes it (`} while (...);`)
            let end = if k < lines.len() && lines[k].trim_start().starts_with('}') { k } else { k - 1 };
            out.push((j, end.min(lines.len() - 1)));
            j = end + 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Pointers stepped by a constant inside a loop of a top-level statement: name -> statements stepping it.
fn stepped(lines: &[String], dep: &[i32], cons: &[(usize, usize)]) -> Vec<(String, Vec<usize>)> {
    let mut names: Vec<(String, Vec<usize>)> = Vec::new();
    for (ci, &(a, b)) in cons.iter().enumerate() {
        let looped = (a..=b).any(|j| {
            let t = lines[j].trim_start();
            t.starts_with("for (") || t.starts_with("while (") || t.starts_with("do {") || t.starts_with("do\n")
        });
        if !looped {
            continue;
        }
        for j in a + 1..=b {
            if dep[j] < 2 {
                continue;
            }
            let t = lines[j].trim();
            let Some((p, k)) = t.strip_suffix(';').and_then(|s| s.split_once(" += ")) else { continue };
            let (p, k) = (p.trim(), k.trim());
            if !is_ident(p) || !is_const(k) {
                continue;
            }
            match names.iter_mut().find(|(n, _)| n == p) {
                Some((_, v)) => {
                    if v.last() != Some(&ci) {
                        v.push(ci)
                    }
                }
                None => names.push((p.to_string(), vec![ci])),
            }
        }
    }
    names.retain(|(_, v)| v.len() >= 2);
    names
}

/// The declaration line of `p` before line `before`, with the text to put the new name in it.
fn declare(lines: &[String], dep: &[i32], p: &str, q: &str, before: usize) -> Option<(usize, String)> {
    for j in 0..before {
        if dep[j] != 1 {
            continue;
        }
        let l = &lines[j];
        let t = l.trim();
        if !t.ends_with(';') || t.contains('(') || !has_word(t, p) || t.starts_with("return") {
            continue;
        }
        let first = t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
        if first.is_empty() || first == p || t.contains(&format!("{p} =")) && !t.contains(',') {
            continue;
        }
        // find p as a declarator: `*p` or ` p` followed by `,` `;` or ` =`
        let b = l.as_bytes();
        for i in 0..l.len() {
            if !l.is_char_boundary(i) || !word_at(l, i, p) {
                continue;
            }
            let after = l[i + p.len()..].trim_start();
            if !(after.starts_with(',') || after.starts_with(';')) {
                continue;
            }
            let star = i > 0 && b[i - 1] == b'*';
            let decl = if star { format!(", *{q}") } else { format!(", {q}") };
            let at = i + p.len();
            return Some((j, format!("{}{}{}", &l[..at], decl, &l[at..])));
        }
    }
    None
}

fn split_at(lines: &[String], p: &str, q: &str, boundary: usize) -> Option<Vec<String>> {
    // boundary: the index of the earlier construct's last line; insert `q = p;` after it, rename p after it
    let dep = depths(lines);
    let (dl, dtext) = declare(lines, &dep, p, q, boundary)?;
    let indent: String = lines[boundary + 1].chars().take_while(|c| c.is_whitespace()).collect();
    let mut out = Vec::with_capacity(lines.len() + 1);
    for (j, l) in lines.iter().enumerate() {
        if j == dl {
            out.push(dtext.clone());
        } else if j > boundary {
            out.push(rename(l, p, q));
        } else {
            out.push(l.clone());
        }
        if j == boundary {
            out.push(format!("{indent}{q} = {p};"));
        }
    }
    Some(out)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let dep = depths(&lines);
    let cons = constructs(&lines, &dep);
    let mut out = Vec::new();
    for (p, steps) in stepped(&lines, &dep, &cons) {
        if text.contains(&format!("&{p}")) {
            continue;
        }
        let bounds: Vec<usize> = steps.windows(2).map(|w| cons[w[0]].1).collect();
        let fresh: Vec<&str> = FRESH.iter().copied().filter(|n| !has_word(&text, n)).collect();
        let n = bounds.len().min(fresh.len()).min(4);
        for mask in 1u32..(1 << n) {
            let mut cur = lines.clone();
            let mut name = p.clone();
            let mut shift = 0;
            let mut used = 0;
            let mut good = true;
            for (bi, &b) in bounds.iter().enumerate().take(n) {
                if mask & (1 << bi) == 0 {
                    continue;
                }
                let q = fresh[used];
                match split_at(&cur, &name, q, b + shift) {
                    Some(next) => cur = next,
                    None => {
                        good = false;
                        break;
                    }
                }
                // the declaration line keeps the line count; the copy adds one line
                shift += 1;
                used += 1;
                name = q.to_string();
            }
            if good {
                out.push((cs(FAMILY), cs(&cur.join("\n"))));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "loop_chain_cursor_split.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void func(u8 *h, u32 n2, u32 n3, u32 n4) {\n    u8 *a,*c,*p;\n    u32 i;\n    c = h + 0x20;\n    if (n2) {\n        p = c;\n        do {\n            c += 0x58;\n            ++i;\n            p += 0x58;\n        } while (i < n2);\n    }\n    D_38 = c;\n    for (i = 0, p = c; i < n3; i++) {\n        c[0] = 1;\n        c += 0x50;\n    }\n    D_3C = c;\n    for (i = 0, p = c; i < n4; i++) {\n        c[0] = 2;\n        c += 0x50;\n    }\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn hands_the_cursor_on_at_each_loop_boundary() {
        let found = children(SOURCE);
        // two boundaries for c: three subsets
        assert_eq!(found.len(), 3);
        let first = &found[0];
        assert!(first.contains("    u8 *a,*c, *d,*p;\n"));
        assert!(first.contains("    }\n    d = c;\n    D_38 = d;\n    for (i = 0, p = d; i < n3; i++) {\n        d[0] = 1;\n        d += 0x50;"));
        assert!(first.contains("D_3C = d;"));
        // both boundaries: a second copy before the last loop
        let both = &found[2];
        assert!(both.contains("    d = c;\n    D_38 = d;"));
        assert!(both.contains("    e = d;\n    D_3C = e;\n    for (i = 0, p = e; i < n4; i++) {\n        e[0] = 2;\n        e += 0x50;"));
        assert!(both.contains("    u8 *a,*c, *d, *e,*p;\n"));
    }

    #[test]
    fn not_for_one_loop_or_an_address_taken_cursor() {
        let one = SOURCE.replace("        c += 0x50;\n    }\n}\n", "    }\n}\n").replace("        c += 0x50;\n    }\n    D_3C", "    }\n    D_3C");
        assert!(children(&one).is_empty());
        assert!(children(&SOURCE.replace("D_38 = c;", "D_38 = c; g(&c);")).is_empty());
    }
}
