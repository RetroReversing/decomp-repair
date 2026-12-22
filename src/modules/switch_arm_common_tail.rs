//! Rust-only repair: the statement every arm and the default of a switch end with, written once after the switch.
//!
//! Fewer sets of the variable lower its allocation priority below the other long-lived values. An N64 service thread on
//! SN GCC 2.7.2: 635 -> 380.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_arm_common_tail",
    families: &["switch_arm_common_tail"],
    needs: &["source", "name"],
    order: 188,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_arm_common_tail";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    for m in re_m(r"^([ \t]*)switch \([^\n]*\) \{[ \t]*\n").find_all(&clean[part.opening..end]).iter().take(8) {
        let indent: String = clean[part.opening + m[2].unwrap()..part.opening + m[3].unwrap()].iter().collect();
        let start = part.opening + m[1].unwrap();
        // (start, end) of each line down to the switch's own closing brace
        let mut lines: Vec<(usize, usize)> = vec![];
        let mut from = start;
        let mut closing = None;
        for i in start..end {
            if clean[i] == '\n' {
                if clean[from..i].iter().collect::<String>() == format!("{indent}}}") {
                    closing = Some(i + 1);
                    break;
                }
                lines.push((from, i + 1));
                from = i + 1;
            }
        }
        let Some(after) = closing else { continue };
        let trimmed = |l: &(usize, usize)| clean[l.0..l.1].iter().collect::<String>().trim().to_string();
        // an arm ends at a `break;` one level inside the switch's labels
        let depth = |l: &(usize, usize)| clean[l.0..l.1].iter().take_while(|c| c.is_whitespace()).count();
        let labels: Vec<usize> = (0..lines.len()).filter(|&i| (trimmed(&lines[i]).starts_with("case ") || trimmed(&lines[i]).starts_with("default:"))).collect();
        let Some(label_depth) = labels.first().map(|&i| depth(&lines[i])) else { continue };
        let labels: Vec<usize> = labels.into_iter().filter(|&i| depth(&lines[i]) == label_depth).collect();
        if !labels.iter().any(|&i| trimmed(&lines[i]).starts_with("default:")) {
            continue;
        }
        let mut tails: Vec<usize> = vec![];
        let mut common: Option<String> = None;
        let mut every = true;
        for (k, &label) in labels.iter().enumerate() {
            let stop = labels.get(k + 1).copied().unwrap_or(lines.len());
            if stop == label + 1 {
                continue; // a label falling into the next
            }
            let Some(brk) = (label + 1..stop).rev().find(|&i| trimmed(&lines[i]) == "break;") else {
                every = false;
                break;
            };
            // the last statement before the break, past a closing brace of the arm's own block
            let mut last = brk - 1;
            while last > label && trimmed(&lines[last]) == "}" {
                last -= 1;
            }
            let text = trimmed(&lines[last]);
            if !text.ends_with(';') || common.as_ref().is_some_and(|c| *c != text) {
                every = false;
                break;
            }
            common = Some(text);
            tails.push(last);
        }
        let Some(common) = common.filter(|c| every && tails.len() > 1 && c.contains('=')) else { continue };
        let mut inner = vec![];
        for (i, line) in lines.iter().enumerate() {
            if !tails.contains(&i) {
                inner.extend_from_slice(&source[line.0..line.1]);
            }
        }
        let text: String = inner.iter().collect();
        // a default left with nothing but its break goes too
        let empty = format!("{}default:\n{}break;\n", " ".repeat(label_depth), " ".repeat(label_depth + 4));
        let text = text.replace(&empty, "");
        let mut child = source[..start].to_vec();
        child.extend(text.chars());
        child.extend(format!("{indent}}}\n{indent}{common}\n").chars());
        child.extend_from_slice(&source[after..]);
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arm_common_tail.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_leaves_the_arms() {
        let src = "void f(void) {\n    switch (s) {\n    default:\n        busy = 0;\n        break;\n    case 1:\n        g();\n        busy = 0;\n        break;\n    case 2:\n        busy = 0;\n        break;\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n    switch (s) {\n    case 1:\n        g();\n        break;\n    case 2:\n        break;\n    }\n    busy = 0;\n}\n");
    }
}
