//! goto_shared_call_inline: an arm that sets a variable and jumps to a shared call of it, written as its own call
//! with the constant, followed by a jump past the shared call.
//!
//! ```text
//! if (two == 0) {                      if (two == 0) {
//!     v = 4;                               stopSoundEffect(4);
//!     goto shared;               ->        goto shared_end;
//! }                                    }
//! ...                                  ...
//! if (k == 3) {                        if (k == 3) {
//! shared:                              shared:
//!     stopSoundEffect(v);                  stopSoundEffect(v);
//! }                                    shared_end:;
//!                                      }
//! ```
//!
//! m2c writes the cross-jump GCC's jump2 made (two arms' identical `li a0,4; jal` tails merged into one) as an
//! assignment and a goto to the one call left. The source had a call in each arm: the per-arm calls are separate
//! insns until jump2, so the arms keep their own `li $a0` and the merge lands where the target has it. A
//! 2011-instruction N64 player update (SN GCC 2.8.1, `-G0 -mips3 -O2 ... -mfp32`) went 1965 -> 1655 with both of its
//! arms rewritten (its sound-stop arms jumping into the `stopSoundEffect(two)` of a later `if`). Offered with every
//! such goto rewritten, with the end label after the call and after the block holding it, then each goto alone.
//! The assignment is dropped only when nothing between it and the goto reads the variable; the label stays while a
//! path still falls into it. Proposals; the byte judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "goto_shared_call_inline";
const LIMIT: usize = 16;
const LOOKBACK: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 178,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn is_constant(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    !s.is_empty()
        && (s.chars().all(|c| c.is_ascii_digit())
            || (s.starts_with("0x") && s.len() > 2 && s[2..].chars().all(|c| c.is_ascii_hexdigit())))
}

/// Word occurrences of `w` in `s` (byte offsets).
fn words(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w)
        .map(|(k, _)| k)
        .filter(|&k| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
        .collect()
}

/// `f(args);` with `v` one of the arguments: (callee, arguments).
fn shared_call(line: &str) -> Option<(String, Vec<String>)> {
    let t = line.trim().strip_suffix(");")?;
    let (callee, args) = t.split_once('(')?;
    if !is_ident(callee) || args.contains('(') || args.contains(')') {
        return None;
    }
    Some((callee.to_string(), args.split(',').map(|a| a.trim().to_string()).collect()))
}

/// The byte offset in `original` of byte offset `at` in `clean`, its comment-blanked copy (the same characters).
fn original_offset(clean: &str, original: &str, at: usize) -> usize {
    let chars = clean[..at].chars().count();
    original.char_indices().nth(chars).map_or(original.len(), |(b, _)| b)
}

struct Site {
    goto: usize,                   // line of `goto L;`
    assign: (usize, usize, usize), // (line, byte start, byte end) of `v = K;`
    call: String,                  // the call with the constant
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let mut output = Vec::new();
    let mut first: Vec<Vec<String>> = Vec::new();
    let mut later: Vec<Vec<String>> = Vec::new();
    for (li, line) in clean.iter().enumerate() {
        let Some(label) = line.trim().strip_suffix(':') else { continue };
        if !is_ident(label) || label == "default" {
            continue;
        }
        let Some(ci) = (li + 1..clean.len()).find(|&k| !clean[k].trim().is_empty()) else { continue };
        let Some((callee, args)) = shared_call(clean[ci]) else { continue };
        let end_label = format!("{label}_end");
        if !words(&body, &end_label).is_empty() {
            continue;
        }
        let goto = format!("goto {label};");
        let mut sites: Vec<Site> = Vec::new();
        for (gi, g) in clean.iter().enumerate() {
            if g.trim() != goto {
                continue;
            }
            // the nearest `v = K;` before it for an argument v, with no other mention of v in between
            let mut found = None;
            'back: for k in (gi.saturating_sub(LOOKBACK)..gi).rev() {
                for (ai, a) in args.iter().enumerate() {
                    if !is_ident(a) {
                        continue;
                    }
                    let l = clean[k];
                    for at in words(l, a) {
                        let rest = &l[at + a.len()..];
                        let Some(rhs) = rest.strip_prefix(" = ") else { continue };
                        let Some(semi) = rhs.find(';') else { continue };
                        let value = rhs[..semi].trim();
                        if !is_constant(value) {
                            continue;
                        }
                        let end = at + a.len() + 3 + semi + 1;
                        let after_on_line = &l[end..];
                        let between_lines = (k + 1..gi).any(|m| !words(clean[m], a).is_empty());
                        if !words(after_on_line, a).is_empty() || between_lines {
                            break 'back;
                        }
                        let mut call_args = args.clone();
                        call_args[ai] = value.to_string();
                        // `at`/`end` are offsets in the comment-blanked line; blanking keeps characters, not bytes, so a
                        // comment with a non-ASCII character before the assignment moves them in the original line
                        let (at, end) = (original_offset(l, lines[k], at), original_offset(l, lines[k], end));
                        found = Some(Site { goto: gi, assign: (k, at, end), call: format!("{callee}({});", call_args.join(", ")) });
                        break 'back;
                    }
                    if !words(clean[k], a).is_empty() {
                        break 'back;
                    }
                }
            }
            if let Some(s) = found {
                sites.push(s);
            }
        }
        if sites.is_empty() {
            continue;
        }
        // the line after the block holding the call: its closing `}` when the call ends that block
        let after_block = (ci + 1..clean.len()).find(|&k| !clean[k].trim().is_empty()).filter(|&k| clean[k].trim() == "}");
        let render = |chosen: &[&Site], end_after: usize| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            // an assignment is dropped once, and only when every goto it feeds is rewritten (two gotos may share one
            // `v = K;`: removing it for one left stale offsets for the other, and the other's path needs it)
            let mut dropped: Vec<(usize, usize, usize)> = chosen
                .iter()
                .map(|s| s.assign)
                .filter(|a| sites.iter().filter(|o| o.assign == *a).all(|o| chosen.iter().any(|c| c.goto == o.goto)))
                .collect();
            dropped.sort_unstable();
            dropped.dedup();
            for (k, l) in lines.iter().enumerate() {
                let mut l = l.to_string();
                // right to left, so an earlier span's offsets still hold
                for &(_, start, end) in dropped.iter().rev().filter(|a| a.0 == k) {
                    l = format!("{}{}", &l[..start], l[end..].trim_start());
                }
                if let Some(s) = chosen.iter().find(|s| s.goto == k) {
                    let indent: String = l.chars().take_while(|c| c.is_whitespace()).collect();
                    out.push(format!("{indent}{}", s.call));
                    out.push(format!("{indent}goto {end_label};"));
                    continue;
                }
                if l.trim().is_empty() && dropped.iter().any(|a| a.0 == k) && !lines[k].trim().is_empty() {
                    continue;
                }
                out.push(l);
                if k == end_after {
                    out.push(format!("{end_label}:;"));
                }
            }
            out
        };
        let all: Vec<&Site> = sites.iter().collect();
        if let Some(b) = after_block {
            first.push(render(&all, b));
        }
        first.push(render(&all, ci));
        if sites.len() > 1 {
            for s in &sites {
                later.push(render(&[s], after_block.unwrap_or(ci)));
            }
        }
    }
    // every label's whole rewrite before any single goto's
    for child_lines in first.into_iter().chain(later) {
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(child_lines.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        output.push((cs(FAMILY), child));
    }
    output.truncate(LIMIT);
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_shared_call_inline.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 a, s32 b) {\n    s32 v;\n    if (a == 1) {\n        if (b == 0) {\n            v = 4;\n            goto shared;\n        }\n        goto other;\n    }\n    v = 4; if (b == 2) {\n        goto shared;\n    }\nother:\n    g(1);\n    v = 0xA1;\n    if (a == 3) {\nshared:\n        stop(v);\n    }\n    h();\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn writes_each_arm_its_own_call_and_jumps_past_the_shared_one() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 4, "{}", t.join("\n--\n"));
        let first = &t[0];
        assert!(first.contains("        if (b == 0) {\n            stop(4);\n            goto shared_end;\n        }\n"), "{first}");
        assert!(first.contains("    if (b == 2) {\n        stop(4);\n        goto shared_end;\n    }\n"), "{first}");
        assert!(!first.contains("v = 4;"), "{first}");
        assert!(first.contains("shared:\n        stop(v);\n    }\nshared_end:;\n    h();\n"), "{first}");
        assert!(t[1].contains("        stop(v);\nshared_end:;\n    }\n"), "{}", t[1]);
    }

    #[test]
    fn keeps_an_assignment_read_before_the_goto() {
        let src = SOURCE.replace("            v = 4;\n            goto shared;", "            v = 4;\n            g(v);\n            goto shared;");
        let t = texts(&src);
        assert_eq!(t.len(), 2, "{}", t.join("\n--\n"));
        assert!(t[0].contains("            v = 4;\n            g(v);\n            goto shared;\n"), "{}", t[0]);
    }

    #[test]
    fn two_gotos_sharing_one_assignment_drop_it_once() {
        // panicked slicing the line a second time at the first removal's offsets
        let src = "void f(s32 a, s32 b) {\n    s32 v;\n    v = 4;\n    if (a) {\n        goto shared;\n    }\n    goto shared;\n    if (b) {\nshared:\n        stop(v);\n    }\n}\n";
        let t = texts(src);
        assert!(!t.is_empty());
        assert!(!t[0].contains("v = 4;"), "{}", t[0]);
        // a single goto rewritten keeps the assignment the other goto still needs
        let single = t.iter().filter(|c| c.matches("stop(4);").count() == 1).collect::<Vec<_>>();
        assert!(!single.is_empty() && single.iter().all(|c| c.contains("v = 4;")), "{}", t.join("\n--\n"));
    }

    #[test]
    fn a_non_ascii_comment_before_the_assignment_keeps_offsets() {
        let src = "void f(s32 a) {\n    s32 v;\n    if (a) {\n        /* \u{2192} */ v = 4;\n        goto shared;\n    }\n    if (a == 2) {\nshared:\n        stop(v);\n    }\n}\n";
        let t = texts(src);
        assert!(!t.is_empty());
        assert!(t[0].contains("        /* \u{2192} */ \n        stop(4);\n        goto shared_end;\n"), "{}", t[0]);
        assert!(!t[0].contains("v = 4;"), "{}", t[0]);
    }

    #[test]
    fn declines_without_a_shared_call() {
        assert!(texts("void f(s32 a) {\n    s32 v;\n    v = 1;\n    goto l;\nl:\n    v += 2;\n}\n").is_empty());
    }
}
