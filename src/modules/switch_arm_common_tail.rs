//! Rust-only repair: the statement every arm and the default of a switch end with, written once after the switch.
//!
//! Fewer sets of the variable lower its allocation priority below the other long-lived values. An N64 service thread on
//! SN GCC 2.7.2: 635 -> 380.
//!
//! The lines reader wants a `break;` in every arm and a default. A switch it leaves alone is read as a tree (`moved`): arms may
//! return, be empty, fall into an empty one, or reach the shared statement by a `goto` to a label in front of another arm's.
//! KMC GCC 2.7.2, a flyer's path: 3175 -> 2025.
use super::c_tree::{bodies, bodies_mut, read, rewritten, E, S};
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

/// The labels, `break`s and shared statement of one switch, whose arms `whole` checks and `take` empties.
struct Tail {
    shared: S,
    /// Labels that stand in front of the shared statement: a jump to one is a `break`.
    labels: Vec<String>,
}

impl Tail {
    /// Whether what follows `at` leaves the switch at once: labels, then a `break` or the switch's end.
    fn leaves(&self, body: &[S], at: usize, top: bool) -> bool {
        match body[at..].iter().find(|s| !matches!(s, S::Case(_) | S::Default | S::Label(_))) {
            Some(s) => *s == S::Break,
            None => top,
        }
    }

    /// Counts the shared statement in front of the ways out; `None` when an arm that does something leaves without it.
    fn whole(&self, body: &[S], top: bool) -> Option<usize> {
        let mut found = 0;
        for (i, s) in body.iter().enumerate() {
            match s {
                S::Break => {
                    // an arm of nothing but its `break`, or one more way to it, skips the statement in the draft only
                    let before = body[..i].iter().rev().find(|s| !matches!(s, S::Case(_) | S::Default | S::Label(_)));
                    let empty = top && i > 0 && matches!(body[i - 1], S::Case(_) | S::Default) && before.is_none_or(|s| matches!(s, S::Break | S::Return(_) | S::Goto(_)));
                    if !empty && before != Some(&self.shared) {
                        return None;
                    }
                }
                s if *s == self.shared && self.leaves(body, i + 1, top) => found += 1,
                S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) | S::Switch(..) => {}
                s => {
                    for b in bodies(s) {
                        found += self.whole(b, false)?;
                    }
                }
            }
        }
        // the last arm runs off the end
        let last = body.iter().rev().find(|s| !matches!(s, S::Case(_) | S::Default | S::Label(_)));
        if top && !last.is_some_and(|s| matches!(s, S::Break | S::Return(_) | S::Goto(_)) || *s == self.shared) {
            return None;
        }
        Some(found)
    }

    fn take(&self, body: &mut Vec<S>, top: bool) {
        let mut at = 0;
        while at < body.len() {
            if body[at] == self.shared && self.leaves(body, at + 1, top) {
                body.remove(at);
                // the arm falls into what was behind it, all empty arms: its own `break` keeps it as short
                if !matches!(body.get(at), Some(S::Break) | None) {
                    body.insert(at, S::Break);
                }
                continue;
            }
            match &mut body[at] {
                S::Goto(l) if self.labels.contains(l) => body[at] = S::Break,
                S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) | S::Switch(..) => {}
                s => bodies_mut(s).into_iter().for_each(|b| self.take(b, false)),
            }
            at += 1;
        }
        body.retain(|s| !matches!(s, S::Label(l) if self.labels.contains(l)));
    }
}

/// How often `goto label` stands in `body`; with `near`, only where a `break` would leave this switch.
fn jumps(body: &[S], label: &str, near: bool) -> usize {
    body.iter()
        .map(|s| match s {
            S::Goto(l) => usize::from(l == label),
            S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) | S::Switch(..) if near => 0,
            s => bodies(s).into_iter().map(|b| jumps(b, label, near)).sum(),
        })
        .sum()
}

/// `arms` without the statement they end with, and that statement.
fn moved(arms: &[S], all: &[S]) -> Option<(Vec<S>, S)> {
    let ends = |i: usize| {
        let next = arms[i + 1..].iter().find(|s| !matches!(s, S::Case(_) | S::Default | S::Label(_)));
        next.is_none_or(|s| *s == S::Break)
    };
    let shared = (0..arms.len()).filter(|&i| ends(i)).map(|i| &arms[i]).find(|s| matches!(s, S::Expr(E::Call(..) | E::Asg(..))))?;
    let mut labels = vec![];
    for (i, s) in arms.iter().enumerate() {
        if s == shared && ends(i) {
            labels.extend(arms[..i].iter().rev().map_while(|s| if let S::Label(l) = s { Some(l.clone()) } else { None }));
        }
    }
    // a jump from outside, or from a loop inside, is not a `break` here
    if labels.iter().any(|l| jumps(all, l, false) != jumps(arms, l, true)) {
        return None;
    }
    let tail = Tail { shared: shared.clone(), labels };
    if tail.whole(arms, true)? < 2 {
        return None;
    }
    let mut left = arms.to_vec();
    tail.take(&mut left, true);
    Some((left, tail.shared))
}

/// One child per switch of `body` (`all` is the function's) whose arms give their last statement up.
fn trees(body: &[S], all: &[S]) -> Vec<Vec<S>> {
    let mut out = vec![];
    for (i, s) in body.iter().enumerate() {
        if let S::Switch(on, arms) = s {
            if let Some((left, shared)) = moved(arms, all) {
                let mut new = body.to_vec();
                new.splice(i..=i, [S::Switch(on.clone(), left), shared]);
                out.push(new);
            }
        }
        for (k, b) in bodies(s).into_iter().enumerate() {
            for inner in trees(b, all) {
                let mut new = body.to_vec();
                *bodies_mut(&mut new[i])[k] = inner;
                out.push(new);
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out = lines_read(source, name);
    if out.is_empty() && source.windows(6).any(|w| w.iter().copied().eq("switch".chars())) {
        if let Some((unit, func)) = read(source, &[], &name.iter().collect::<String>()) {
            out.extend(trees(&func.body, &func.body).into_iter().take(4).map(|body| (cs(FAMILY), rewritten(source, &unit, &func, &body))));
        }
    }
    out
}

fn lines_read(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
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

    #[test]
    fn an_arm_may_return_be_empty_or_jump_to_the_tail() {
        let arms = "case 5:\n        if (a) {\n            g(1);\n            return;\n        }\n        return;\n    case 0:\n        g(2);\n        done(p, 0);\n        break;\n    case 1:\n        g(3);\n        join_1:\n        done(p, 0);\n        break;\n    case 3:\n        if (b) {\n            g(4);\n            goto join_1;\n        }\n        done(p, 0);\n    case 6:\n        break;\n    ";
        let src = |arms: &str| format!("void f(s32 s, s32 a, s32 b, s32 *p) {{\n    switch (s) {{\n    {arms}}}\n}}\n");
        let made = |arms: &str| variants(&cs(&src(arms)), &cs("f")).iter().map(|v| v.1.iter().collect::<String>()).collect::<Vec<_>>();
        let out = made(arms);
        assert_eq!(out.len(), 1);
        let flat = out[0].split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.ends_with("case 0: g(2); break; case 1: g(3); break; case 3: if (b) { g(4); break; } break; case 6: break; } done(p, 0); }"), "{flat}");
        // an arm that does something and leaves without the statement, and a jump to it out of a loop, keep the switch
        assert!(made(&arms.replace("g(2);\n        done(p, 0);", "g(2);")).is_empty());
        assert!(made(&arms.replace("goto join_1;", "while (b) { goto join_1; }")).is_empty());
        assert!(made(&arms.replace("goto join_1;", "break;")).is_empty());
    }
}
