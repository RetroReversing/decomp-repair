//! Rust-only repair: a pointer-walk loop (`while (f(p, ...)) { p += K; ... }`) written with an index local declared
//! and zeroed at the top of the function (`s32 i = 0;` ... `while (f(p + i * K, ...)) { i++; ... }`).
//!
//! When the index is used only for that address, loop strength reduction turns `p + i * K` back into a walked
//! pointer and drops the index, but GCC keeps the index's zeroing at the function's entry: the target then sets a
//! saved register to zero right after the entry code and never reads it again (`move $s3, $zero`), and saves that
//! register in the prologue. A 2,433-instruction SN GCC 2.8.1 N64 menu renderer had exactly that dead zero; this
//! rewrite of its credits-row loop took it from 6000 to 5731. Only offered when the walked pointer appears once in the
//! loop condition as a whole call argument and nowhere else in the loop body. Proposals; the byte judge decides.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_index_walk_local",
    families: &["dead_index_walk_local"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "dead_index_walk_local";
const LIMIT: usize = 4;

fn word_at(s: &str, i: usize, w: &str) -> bool {
    let b = s.as_bytes();
    let ok = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s[i..].starts_with(w) && (i == 0 || !ok(b[i - 1])) && (i + w.len() >= b.len() || !ok(b[i + w.len()]))
}

fn count_word(s: &str, w: &str) -> Vec<usize> {
    (0..s.len()).filter(|&i| s.is_char_boundary(i) && word_at(s, i, w)).collect()
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_') && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let idx = ["i", "idx", "k", "row"].into_iter().find(|n| count_word(&text, n).is_empty());
    let Some(idx) = idx else { return Vec::new() };
    let mut out = Vec::new();
    for w in 0..lines.len().saturating_sub(1) {
        let head = lines[w].trim();
        let Some(cond) = head.strip_prefix("while (").and_then(|r| r.strip_suffix(") {")) else { continue };
        let step = lines[w + 1].trim();
        let Some((p, k)) = step.strip_suffix(';').and_then(|s| s.split_once(" += ")) else { continue };
        let (p, k) = (p.trim(), k.trim());
        if !is_ident(p) || !k.chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == 'X') {
            continue;
        }
        // the condition names p once, as a whole call argument
        let at = count_word(cond, p);
        if at.len() != 1 {
            continue;
        }
        let a = at[0];
        let before = cond[..a].trim_end();
        let after = cond[a + p.len()..].trim_start();
        if !(before.ends_with('(') || before.ends_with(',')) || !(after.starts_with(',') || after.starts_with(')')) {
            continue;
        }
        // the body (to the matching brace) uses p only in the step
        let mut depth = 1i32;
        let mut end = None;
        for (j, l) in lines.iter().enumerate().skip(w + 1) {
            depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
            if depth <= 0 {
                end = Some(j);
                break;
            }
        }
        let Some(end) = end else { continue };
        if (w + 2..=end).any(|j| !count_word(lines[j], p).is_empty()) {
            continue;
        }
        // p's own declaration, where the index is declared after it
        let decl = (0..w).find(|&j| {
            let t = lines[j].trim();
            t.ends_with(&format!(" {p};")) && !t.contains('=') && !t.contains('(')
        });
        let Some(decl) = decl else { continue };
        let indent: String = lines[decl].chars().take_while(|c| c.is_whitespace()).collect();
        let mut new: Vec<String> = Vec::new();
        for (j, l) in lines.iter().enumerate() {
            if j == w {
                let lead: String = l.chars().take_while(|c| c.is_whitespace()).collect();
                new.push(format!("{lead}while ({}{p} + {idx} * {k}{}) {{", &cond[..a], &cond[a + p.len()..]));
            } else if j == w + 1 {
                let lead: String = l.chars().take_while(|c| c.is_whitespace()).collect();
                new.push(format!("{lead}{idx}++;"));
            } else {
                new.push(l.to_string());
            }
            if j == decl {
                new.push(format!("{indent}s32 {idx} = 0;"));
            }
        }
        out.push((cs(FAMILY), cs(&new.join("\n"))));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "dead_index_walk_local.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void func(void) {\n    s32 var_s0;\n    s32 n;\n    var_s0 = table[screen];\n    count = 0;\n    while (strCompare(var_s0, &end) != 0) {\n        var_s0 += 0x48;\n        count += 1;\n    }\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn indexes_the_walk_from_a_zeroed_local() {
        let found = children(SOURCE);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("    s32 var_s0;\n    s32 i = 0;\n"));
        assert!(found[0].contains("while (strCompare(var_s0 + i * 0x48, &end) != 0) {\n        i++;\n        count += 1;"));
    }

    #[test]
    fn not_when_the_pointer_is_read_in_the_body() {
        assert!(children(&SOURCE.replace("count += 1;", "count += *var_s0;")).is_empty());
        assert!(children(&SOURCE.replace("strCompare(var_s0, &end)", "strCompare(var_s0->name, &end)")).is_empty());
    }
}
