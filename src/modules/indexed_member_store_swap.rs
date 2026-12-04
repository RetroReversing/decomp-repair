//! Two neighbouring stores to different members of one indexed record (`G[i].a = x; G[i].b = y;`), written in the
//! other order.
//!
//! Why: an N64 game built with SN GCC 2.8.1 fills a message-log entry `sMessageLog[D_800728CC]` member by member and
//! clears its `active` word only after the last copied word (`.data[6] = src[10]; .active = 0;`); m2c printed the clear
//! first, 210 away, and no store-order family took it: their stores are through locals, casts or a record pointer, not
//! an indexed global. The two stores are independent (different members, no call), so the order is the compiler's
//! to read: the judge decides which one the game had.

use super::pattern_repairs::{group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "indexed_member_store_swap",
    families: &["indexed_member_store_swap"],
    needs: &["source", "name"],
    order: 157,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "indexed_member_store_swap";
const LIMIT: usize = 12;

/// One store statement on its own line: (base with its index, member path, value).
fn store(line: &str) -> Option<(String, String, String)> {
    let shape = re(r"^\s*([A-Za-z_]\w*\s*\[[^\]\[;=]+\])\s*\.\s*([A-Za-z_]\w*(?:\s*\[\s*\d+\s*\])?)\s*=\s*([^=;][^;]*);\s*$");
    let text = cs(line.trim_end_matches('\n'));
    let m = shape.match_at(&text, 0)?;
    let part = |k| group(&text, &m, k).iter().filter(|c| !c.is_whitespace()).collect::<String>();
    let value: String = group(&text, &m, 3).iter().collect();
    Some((part(1), part(2), value))
}

/// A value that calls something, or reads the record itself, keeps its place.
fn movable(value: &str, base: &str) -> bool {
    let call = re(r"[A-Za-z_]\w*\s*\(");
    let v = cs(value);
    let name: String = base.chars().take_while(|c| *c == '_' || c.is_alphanumeric()).collect();
    call.search(&v, 0).is_none() && !value.split(|c: char| !(c == '_' || c.is_alphanumeric())).any(|w| w == name)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for i in 0..lines.len().saturating_sub(1) {
        let (Some(a), Some(b)) = (store(lines[i]), store(lines[i + 1])) else { continue };
        if a.0 != b.0 || a.1 == b.1 || !movable(&a.2, &a.0) || !movable(&b.2, &b.0) {
            continue;
        }
        let mut next = String::with_capacity(text.len());
        for (k, l) in lines.iter().enumerate() {
            next.push_str(if k == i { lines[i + 1] } else if k == i + 1 { lines[i] } else { l });
        }
        // the last line may lack its newline: keep the text's own ending
        if !lines[i + 1].ends_with('\n') {
            next = text[..text.len() - lines[i + 1].len() - lines[i].len()].to_string()
                + lines[i + 1].trim_end_matches('\n') + "\n" + lines[i].trim_end_matches('\n');
        }
        out.push((cs(FAMILY), cs(&next)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indexed_member_store_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn swaps_the_clear_after_the_last_copy() {
        let src = "void f(void) {\n    sMessageLog[D_800728CC].data[5] = D_8006E0F0[9];\n    sMessageLog[D_800728CC].active = 0;\n    sMessageLog[D_800728CC].data[6] = D_8006E0F0[10];\n}\n";
        let out = run(src);
        assert!(out.iter().any(|t| t.contains("data[6] = D_8006E0F0[10];\n    sMessageLog[D_800728CC].active = 0;\n}")));
        assert!(out.iter().all(|t| t.len() == src.len()));
    }

    #[test]
    fn keeps_calls_other_records_and_self_reads_in_place() {
        assert!(run("void f(void) {\n    a[i].x = g();\n    a[i].y = 0;\n}\n").is_empty());
        assert!(run("void f(void) {\n    a[i].x = 1;\n    b[i].y = 0;\n}\n").is_empty());
        assert!(run("void f(void) {\n    a[i].x = 1;\n    a[i].y = a[i].x;\n}\n").is_empty());
        assert!(run("void f(void) {\n    a[i].x = 1;\n    a[i].x = 2;\n}\n").is_empty());
    }
}
