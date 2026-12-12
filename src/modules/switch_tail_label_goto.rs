//! Rust-only repair: switch arms that end with a copy of the statements at a label of the same switch, written as a
//! `goto` to that label.
//!
//! m2c gives each arm that reaches a shared tail its own copy of it when the tail is short (`script += 2; break;`)
//! and keeps one labelled copy for the arms it reaches by `goto`:
//!
//! ```c
//! case 4:  value = g(a); goto block_46;
//! case 5:  h(a); script += 2; break;
//! ...
//! case 20: if (value >= 0) { script += 2; break; }
//!          script += relative;
//! block_46:
//!          script += 2; break;
//! ```
//!
//! GCC 2.7.2 lays the shared tail out where its single copy is and reorg steals its first instruction into every
//! `j` that reaches it, while separate copies are cross-jumped into whichever copy comes first and the tail moves
//! there (a 1,000-instruction N64 actor function, SN GCC 2.7.2: the default arm's branch, the tail and two rows of
//! jumps differed, 762 -> 302 with every copy written as `goto block_46;`). Only arms whose `break` leaves the same
//! switch as the label's are rewritten; an arm of a switch nested in that switch qualifies when its switch is followed
//! by nothing but `break;`. Children: every copy for a label at once (the shape that matched; one copy alone scored
//! worse there), then each copy alone.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re_m, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "switch_tail_label_goto";
const LIMIT: usize = 6;
const MAX_STATEMENTS: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_tail_label_goto",
    families: &["switch_tail_label_goto"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Switch,
    Loop,
    Block,
}

/// The kind of the block a `{` at `open` starts: the keyword before its parenthesised head, or `do`.
fn kind_at(clean: &[char], lo: usize, open: usize) -> Kind {
    let mut i = open;
    while i > lo && clean[i - 1].is_whitespace() {
        i -= 1;
    }
    let word_before = |end: usize| -> String {
        let mut s = end;
        while s > lo && (clean[s - 1].is_alphanumeric() || clean[s - 1] == '_') {
            s -= 1;
        }
        st(&clean[s..end])
    };
    if i > lo && clean[i - 1] == ')' {
        let mut depth = 0i64;
        let mut j = i;
        while j > lo {
            j -= 1;
            match clean[j] {
                ')' => depth += 1,
                '(' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        while j > lo && clean[j - 1].is_whitespace() {
            j -= 1;
        }
        return match word_before(j).as_str() {
            "switch" => Kind::Switch,
            "for" | "while" => Kind::Loop,
            _ => Kind::Block,
        };
    }
    if word_before(i) == "do" {
        Kind::Loop
    } else {
        Kind::Block
    }
}

/// The `{` of the innermost switch or loop around `pos` (what a `break` there leaves), with its kind.
fn breakable(clean: &[char], lo: usize, pos: usize) -> Option<(usize, Kind)> {
    let mut stack: Vec<(usize, Kind)> = vec![];
    for i in lo..pos.min(clean.len()) {
        match clean[i] {
            '{' => stack.push((i, kind_at(clean, lo, i))),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.into_iter().rev().find(|&(_, k)| k != Kind::Block)
}

fn close_of(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The non-blank characters of `clean[lo..hi]` and where each one is.
fn squeezed(clean: &[char], lo: usize, hi: usize) -> (Vec<char>, Vec<usize>) {
    let (mut chars, mut at) = (vec![], vec![]);
    for (i, &c) in clean.iter().enumerate().take(hi).skip(lo) {
        if !c.is_whitespace() {
            chars.push(c);
            at.push(i);
        }
    }
    (chars, at)
}

fn starts_statement(clean: &[char], lo: usize, at: usize) -> bool {
    let mut i = at;
    while i > lo && clean[i - 1].is_whitespace() {
        i -= 1;
    }
    i > lo && matches!(clean[i - 1], ';' | '{' | '}' | ':')
}

/// Per label: the copies of its tail that can jump to it, as edits.
fn sites(source: &[char], name: &[char]) -> Vec<(usize, Vec<Edit>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end);
    let label = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:(?!:)"));
    let labels = finditer(&label, clean, lo, hi);
    let (flat, at) = squeezed(clean, lo, hi);
    let mut out = vec![];
    for (n, hit) in labels.iter().enumerate() {
        let name = st(group(clean, hit, 1));
        if name == "default" {
            continue;
        }
        // Stacked labels share one body: use the last of the stack.
        if labels.get(n + 1).is_some_and(|next| {
            clean[hit[1].unwrap()..next[0].unwrap()].iter().all(|c| c.is_whitespace())
        }) {
            continue;
        }
        let body_start = hit[1].unwrap();
        let Some(rel) = st(&clean[body_start..hi]).find("break;").map(|b| st(&clean[body_start..hi])[..b].chars().count())
        else {
            continue;
        };
        let body_end = body_start + rel + "break;".len();
        let body = &clean[body_start..body_end];
        let statements = body.iter().filter(|&&c| c == ';').count();
        if statements < 2 || statements > MAX_STATEMENTS || body.iter().any(|c| matches!(c, '{' | '}' | ':' | '?')) {
            continue;
        }
        let text = st(body);
        if text.contains("goto") || text.contains("return") || text.contains("case") {
            continue;
        }
        let Some((target, Kind::Switch)) = breakable(clean, lo, hit[0].unwrap()) else { continue };
        let (needle, _) = squeezed(body, 0, body.len());
        let mut edits: Vec<Edit> = vec![];
        let mut k = 0;
        while k + needle.len() <= flat.len() {
            if flat[k..k + needle.len()] != needle[..] {
                k += 1;
                continue;
            }
            let (s, e) = (at[k], at[k + needle.len() - 1] + 1);
            k += needle.len();
            if s == body_start + body.iter().position(|c| !c.is_whitespace()).unwrap_or(0) || !starts_statement(clean, lo, s) {
                continue;
            }
            let leaves = match breakable(clean, lo, s) {
                Some((t, _)) if t == target => true,
                // An arm of a switch nested in the label's switch: its `break` lands on that switch's end, which must
                // itself be followed by only `break;` of the label's switch.
                Some((inner, Kind::Switch)) => close_of(clean, inner).is_some_and(|close| {
                    let after: String = st(&clean[close + 1..hi]).chars().filter(|c| !c.is_whitespace()).take(6).collect();
                    after == "break;" && breakable(clean, lo, close + 1).is_some_and(|(t, _)| t == target)
                }),
                _ => false,
            };
            if leaves {
                edits.push((s, e, cs(&format!("goto {name};"))));
            }
        }
        if !edits.is_empty() {
            out.push((hit[0].unwrap(), edits));
        }
    }
    out
}

/// `variants(source, name)`: every copy of a label's tail as a jump to it, then each copy alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |out: &mut Vec<(Text, Text)>, family: String, edits: &[Edit]| {
        let next = edit(source, edits);
        if next != source && !out.iter().any(|(_, t)| *t == next) {
            out.push((cs(&family), next));
        }
    };
    let all = sites(source, name);
    // The copies above the label first: m2c keeps the labelled copy where the arms that jump to it end, and a copy
    // written after it is one GCC can keep apart (on the actor function the arm after the label was kept: 302 with
    // the copies above it jumping, 607 with every copy jumping).
    for (at, edits) in &all {
        let before: Vec<Edit> = edits.iter().filter(|e| e.0 < *at).cloned().collect();
        if !before.is_empty() {
            push(&mut out, FAMILY.to_string(), &before);
        }
        push(&mut out, format!("{FAMILY}_all"), edits);
    }
    for (_, edits) in &all {
        if edits.len() > 1 {
            for e in edits.iter().take(LIMIT) {
                push(&mut out, format!("{FAMILY}_one"), std::slice::from_ref(e));
            }
        }
    }
    out.truncate(LIMIT * 2);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_tail_label_goto.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void f(u16 *script, s32 op, s32 sub, s32 value) {
    do {
        switch (op) {
        case 4:
            switch (sub) {
            case 0:
                g(1);
                script += 2;
                break;
            case 1:
                value = h(2);
                goto block_46;
            case 2:
                g(3);
                script += 2;
                break;
            }
            break;
        case 9:
            if (value >= 0) {
                script += 2;
                break;
            }
            script += script[1];
block_46:
            script += 2;
            break;
        case 10:
            while (value) {
                script += 2;
                break;
            }
            break;
        }
    } while (op);
}
";

    fn texts(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (st(&f), st(&t))).collect()
    }

    #[test]
    fn copies_that_leave_the_same_switch_jump_to_the_label() {
        let out = texts(DRAFT);
        assert_eq!(out[0].0, FAMILY);
        let all = &out[0].1;
        assert!(all.contains("g(1);\n                goto block_46;\n            case 1:"));
        assert!(all.contains("g(3);\n                goto block_46;\n            }"));
        assert!(all.contains("if (value >= 0) {\n                goto block_46;\n            }"));
        // The label's own copy stays, and the loop's `break` (which leaves the loop) is not a copy.
        assert!(all.contains("block_46:\n            script += 2;\n            break;"));
        assert!(all.contains("while (value) {\n                script += 2;\n                break;"));
        assert_eq!(out.iter().filter(|(f, _)| f == "switch_tail_label_goto_one").count(), 3);
    }

    #[test]
    fn copies_after_the_label_only_in_the_all_child() {
        let src = DRAFT.replace("        case 10:", "        case 11:\n            g(5);\n            script += 2;\n            break;\n        case 10:");
        let out = texts(&src);
        assert_eq!(out[0].0, FAMILY);
        assert!(out[0].1.contains("g(5);\n            script += 2;"));
        assert!(out[0].1.contains("g(1);\n                goto block_46;"));
        assert_eq!(out[1].0, "switch_tail_label_goto_all");
        assert!(out[1].1.contains("g(5);\n            goto block_46;"));
    }

    #[test]
    fn nested_switch_not_followed_by_break_is_left() {
        let src = DRAFT.replace("            }\n            break;\n        case 9:", "            }\n            value = 1;\n            break;\n        case 9:");
        let out = texts(&src);
        assert!(!out[0].1.contains("g(1);\n                goto block_46;"));
        assert!(out[0].1.contains("if (value >= 0) {\n                goto block_46;"));
    }

    #[test]
    fn no_label_no_children() {
        assert!(texts(&DRAFT.replace("block_46:\n", "").replace("goto block_46;", "break;")).is_empty());
    }
}
