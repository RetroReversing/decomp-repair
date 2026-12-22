//! Rust-only repair: m2c's `switch` case that jumps into a later `else` arm's store, with the store written in the
//! case.
//!
//! IDO `-O1` merges no tails, so a case of its own `store; break;` is its own `lw; li; b; sw` in the target, which m2c
//! reads back as `v = K; goto L;` into `else { v = J; L: *p = v; }`. A 112-instruction N64 function went 884 -> 31 with
//! the stores written where they are and 0 with the locals that became unused dropped. A rule cannot say that the
//! switch ends its arm and that both arms fall to the same point, which is what makes `store; break;` the same program.
use super::integer_repair_support::view;
use super::pattern_repairs::{close, close_paren, re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_case_goto_else_tail",
    families: &["switch_case_goto_else_tail"],
    needs: &["source", "name"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_case_goto_else_tail";

/// The `{` of the innermost block around `pos`.
fn opener(clean: &[char], pos: usize) -> Option<usize> {
    let mut depth = 0usize;
    for i in (0..pos).rev() {
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(i),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn skip(clean: &[char], mut i: usize) -> usize {
    while clean.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    i
}

fn word(clean: &[char], at: usize, w: &str) -> bool {
    let n = w.chars().count();
    clean.get(at..at + n).is_some_and(|s| s.iter().copied().eq(w.chars()))
        && !clean.get(at + n).is_some_and(|&c| c.is_alphanumeric() || c == '_')
}

/// Whether the `else` chain that starts after the arm closing at `end` (exclusive) has the block opening at `target`.
fn chain_reaches(clean: &[char], mut end: usize, target: usize) -> bool {
    for _ in 0..16 {
        let mut at = skip(clean, end);
        if !word(clean, at, "else") {
            return false;
        }
        at = skip(clean, at + 4);
        if word(clean, at, "if") {
            let open = skip(clean, at + 2);
            let Some(after) = close_paren(clean, open) else { return false };
            at = skip(clean, after);
        }
        if clean.get(at) != Some(&'{') {
            return false;
        }
        if at == target {
            return true;
        }
        let Some(after) = close(clean, at, '{', '}').filter(|&e| e != 0) else { return false };
        end = after;
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean: &[char] = &part.clean;
    let body_end = part.end.min(clean.len());
    for label in re_m(r"^[ \t]*([A-Za-z_]\w*):[ \t]*$").find_all(clean) {
        let (start, stop) = (label[0].unwrap(), label[1].unwrap());
        if start <= part.opening || stop >= body_end {
            continue;
        }
        let lab: String = clean[label[2].unwrap()..label[3].unwrap()].iter().collect();
        if lab == "default" {
            continue;
        }
        let Some(arm) = opener(clean, start) else { continue };
        let head: String = clean[..arm].iter().collect();
        if !head.trim_end().ends_with("else") {
            continue;
        }
        let Some(arm_end) = close(clean, arm, '{', '}').filter(|&e| e != 0) else { continue };
        if word(clean, skip(clean, arm_end), "else") {
            continue;
        }
        // the label's run: plain statements up to the arm's end
        let run: String = clean[stop..arm_end - 1].iter().collect::<String>().trim().to_string();
        if run.is_empty() || run.contains(['{', '}', ':']) || re(r"\b(?:break|continue|return|goto|case)\b").search(&cs(&run), 0).is_some() {
            continue;
        }
        let gotos = re(&format!(r"\bgoto\s+{lab}\s*;")).find_all(clean);
        // `X = v;` alone takes the constant each path gives `v`
        let single = re(r"\A([^=;]+?)\s*=\s*([A-Za-z_]\w*)\s*;\Z").search(&cs(&run), 0).map(|m| {
            let r = cs(&run);
            (r[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>(), r[m[4].unwrap()..m[5].unwrap()].iter().collect::<String>())
        });
        // the `v = K;` right before `at`, as (its start, K)
        let constant = |at: usize, local: &str| {
            let before = &clean[..at];
            let found = re(&format!(r"(?<![\w.>]){local}\s*=\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\s*;\s*\Z")).search(before, 0)?;
            Some((found[0].unwrap(), before[found[2].unwrap()..found[3].unwrap()].iter().collect::<String>()))
        };
        let mut edits: Vec<(usize, usize, String)> = vec![];
        let mut every = !gotos.is_empty();
        for jump in &gotos {
            let (at, after) = (jump[0].unwrap(), jump[1].unwrap());
            let ok = opener(clean, at).is_some_and(|switch| {
                let head: String = clean[..switch].iter().collect();
                if re(r"\bswitch\s*\([^{};]*\)\s*\Z").search(&cs(&head), 0).is_none() {
                    return false;
                }
                let Some(switch_end) = close(clean, switch, '{', '}').filter(|&e| e != 0) else { return false };
                let next = skip(clean, switch_end);
                if clean.get(next) != Some(&'}') {
                    return false;
                }
                let Some(outer) = opener(clean, switch) else { return false };
                close(clean, outer, '{', '}') == Some(next + 1) && chain_reaches(clean, next + 1, arm)
            });
            if !ok {
                every = false;
                continue;
            }
            match single.as_ref().and_then(|(left, local)| constant(at, local).map(|c| (left, c))) {
                Some((left, (from, k))) => edits.push((from, after, format!("{left} = {k};\n            break;"))),
                None => edits.push((at, after, format!("{run}\n            break;"))),
            }
        }
        if edits.is_empty() {
            continue;
        }
        if every {
            match single.as_ref().and_then(|(left, local)| constant(start, local).map(|c| (left, c))) {
                Some((left, (from, k))) => edits.push((from, arm_end - 1, format!("{left} = {k};\n    "))),
                None => edits.push((start, stop, String::new())),
            }
        }
        edits.sort_by(|a, b| b.0.cmp(&a.0));
        let mut out: Text = source.to_vec();
        for (a, b, t) in edits {
            out.splice(a..b, t.chars());
        }
        return vec![(cs(FAMILY), drop_unused(&out, name, single.map(|s| s.1)))];
    }
    vec![]
}

/// Without the declarations of `local` and of pad arrays nothing reads.
fn drop_unused(source: &[char], name: &[char], local: Option<String>) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let body = &part.clean[part.opening..part.end.min(part.clean.len())];
    let mut cuts = vec![];
    for m in re_m(r"^[ \t]*[A-Za-z_]\w*[ \t]+\**([A-Za-z_]\w*)(?:\[[^\];]*\])?[ \t]*;[ \t]*\n").find_all(body) {
        let named: String = body[m[2].unwrap()..m[3].unwrap()].iter().collect();
        if local.as_ref() != Some(&named) && !named.starts_with("pad") {
            continue;
        }
        if re(&format!(r"(?<![\w.>]){named}\b")).find_all(body).len() == 1 {
            cuts.push((part.opening + m[0].unwrap(), part.opening + m[1].unwrap()));
        }
    }
    let mut out = source.to_vec();
    for &(a, b) in cuts.iter().rev() {
        out.drain(a..b);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_case_goto_else_tail.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 a, s32 *p) {\n    s32 v;\n    s32 padF[4];\n\n    if (a == 0) {\n        switch (*p) {\n        case 1:\n            v = 0x60;\n            goto block_1;\n        case 2:\n            *p = 0;\n            break;\n        }\n    } else if (a == 1) {\n        *p = 3;\n    } else {\n        v = 0x7F;\nblock_1:\n        *p = v;\n    }\n}\n";

    #[test]
    fn the_case_gets_its_own_store() {
        let out = variants(&cs(SRC), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("case 1:\n            *p = 0x60;\n            break;"), "{text}");
        assert!(text.contains("*p = 0x7F;") && !text.contains("block_1") && !text.contains("padF") && !text.contains("s32 v;"), "{text}");
    }

    #[test]
    fn a_switch_with_code_after_it_is_left() {
        let src = SRC.replace("        }\n    } else if", "        }\n        *p = 9;\n    } else if");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
