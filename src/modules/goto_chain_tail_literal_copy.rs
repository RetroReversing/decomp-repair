//! goto_chain_tail_literal_copy: a block that sets constants and jumps into a shared tail of stores and calls ending in
//! `return;`, written as its own copy of that whole tail with the constants in place.
//!
//! ```text
//!     func(a);                              func(a);
//!     arg = 2;                              p->flag = 0U;
//!     mode = 7;                    ->       p->mode = 7;
//!     goto tail;                            set_mode(p, 2);
//!     ...                                   p->state = 0U;
//! tail:                                     return;
//!     p->flag = 0U;                         ...
//! join:                                 tail:
//!     p->mode = mode;                       ...
//!     goto out;
//! out:
//!     set_mode(p, arg);
//!     p->state = 0U;
//!     return;
//! ```
//!
//! m2c writes GCC's cross-jumping (jump2 merging identical insn tails of several arms into one) as assignments plus
//! gotos through a chain of labels. `goto_shared_call_inline` copies a single call; here the shared tail runs through
//! several labels (a store, a joining label, a jump to the shared call and its own epilogue stores). Written once per
//! arm with literals (a hypothesis from that function's target, not read in jump.c), each arm keeps its own `li`/`sw` until jump2, so the tails the target kept separate stay
//! separate and the ones it merged merge again. An 1100-instruction N64 game-object state handler (SN GCC 2.8.1,
//! `-G0 -mips3 -O2`) had eight such arms (the app's judge on its saved source: 20920 -> 19650 for its best child).
//! The chain follows straight-line statements, labels and unconditional gotos until a `return;`; a variable the arm
//! sets to a constant and the tail only reads is written as that constant, and its assignment dropped. So is one set
//! to a sum of variables and constants (`var_a0 = obj + 4;`, every arm's same first argument) when nothing between
//! writes those variables: the same handler's eight `func(obj + 4, K)` arms went 5255 -> 4365 written out that way. Offered with
//! every arm of every tail rewritten, then each tail's arms, then each arm alone; each also with an exit run that
//! repeats a labelled `X; return;` elsewhere written as a jump to that label. Proposals; the byte judge decides.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "goto_chain_tail_literal_copy";
const LIMIT: usize = 16;
const LOOKBACK: usize = 8;
const MAX_TAIL: usize = 12;
const MAX_HOPS: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 179,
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
    let s = s.trim_end_matches(['U', 'u', 'L', 'l']);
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

/// `s` with the word `w` replaced by `by`; a value with an operator is parenthesised unless it stands alone as an
/// argument or the right side of an assignment.
fn replace_word(s: &str, w: &str, by: &str) -> String {
    let mut out = s.to_string();
    for at in words(s, w).into_iter().rev() {
        let before = s[..at].trim_end();
        let after = s[at + w.len()..].trim_start();
        let alone = (before.ends_with('(') || before.ends_with(',') || before.ends_with('=') && !before.ends_with("==") && !before.ends_with("!="))
            && (after.starts_with(',') || after.starts_with(')') || after.starts_with(';'));
        let value = if by.contains(' ') && !alone { format!("({by})") } else { by.to_string() };
        out.replace_range(at..at + w.len(), &value);
    }
    out
}

fn label_of(line: &str) -> Option<&str> {
    let l = line.trim().strip_suffix(':')?;
    (is_ident(l) && l != "default").then_some(l)
}

fn goto_of(line: &str) -> Option<&str> {
    let l = line.trim().strip_prefix("goto ")?.strip_suffix(';')?.trim();
    is_ident(l).then_some(l)
}

/// A plain statement a tail may hold: one `;`-ended line with no block, branch or jump.
fn plain(line: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('{') || t.contains('}') || t.contains('?') {
        return false;
    }
    let first = t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
    !matches!(first, "if" | "for" | "while" | "do" | "switch" | "case" | "default" | "goto" | "return" | "break" | "continue")
}

/// `v = K;` written alone on a line: (v, K).
fn constant_assignment(line: &str) -> Option<(&str, &str)> {
    let t = line.trim().strip_suffix(';')?;
    let (v, k) = t.split_once(" = ")?;
    (is_ident(v.trim()) && is_constant(k.trim())).then(|| (v.trim(), k.trim()))
}

/// `v = E;` with E a sum or difference of plain variables and constants (`temp_s1 + 4`): (v, E, E's variables).
/// m2c writes an argument the arms all compute the same way (`var_a0 = obj + 4; goto call;`) as a variable too.
fn pure_assignment(line: &str) -> Option<(&str, &str, Vec<String>)> {
    let t = line.trim().strip_suffix(';')?;
    let (v, e) = t.split_once(" = ")?;
    let (v, e) = (v.trim(), e.trim());
    if !is_ident(v) || e.is_empty() || !e.chars().all(|c| c.is_ascii_alphanumeric() || " _+-".contains(c)) {
        return None;
    }
    let terms: Vec<&str> = e.split(|c| c == '+' || c == '-').map(|x| x.trim()).collect();
    if terms.iter().any(|x| !(is_ident(x) || is_constant(x))) {
        return None;
    }
    let vars: Vec<String> = terms.iter().filter(|x| is_ident(x)).map(|x| x.to_string()).collect();
    (!vars.is_empty() && !vars.iter().any(|x| x == v)).then(|| (v, e, vars))
}

/// Whether `line` writes `w` (`w = `, `w += `, `w++`, `++w`, `&w` handed out).
fn writes_word(line: &str, w: &str) -> bool {
    words(line, w).iter().any(|&at| {
        let after = line[at + w.len()..].trim_start();
        let before = line[..at].trim_end();
        (after.starts_with('=') && !after.starts_with("==")) || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>=", "++", "--"].iter().any(|o| after.starts_with(o))
            || before.ends_with("++") || before.ends_with("--") || before.ends_with('&') && !before.ends_with("&&")
    })
}

/// The statements reached from the label at line `start` through labels and gotos up to `return;`, or None.
fn tail_from(clean: &[&str], labels: &[(String, usize)], start: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    let mut k = start + 1;
    let mut hops = 0;
    while k < clean.len() {
        let l = clean[k];
        if l.trim().is_empty() || label_of(l).is_some() {
            k += 1;
            continue;
        }
        if let Some(g) = goto_of(l) {
            hops += 1;
            if hops > MAX_HOPS {
                return None;
            }
            k = labels.iter().find(|(n, _)| n == g)?.1 + 1;
            continue;
        }
        if l.trim() == "return;" {
            out.push(k);
            return Some(out);
        }
        if !plain(l) || out.len() >= MAX_TAIL {
            return None;
        }
        out.push(k);
        k += 1;
    }
    None
}

struct Site {
    label: String,
    goto: usize,
    dropped: Vec<usize>,
    copy: Vec<String>,
}

/// Labels whose own statements are `X...; return;` with no other label inside: (label, normalised run).
fn exit_runs(clean: &[&str], labels: &[(String, usize)]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut starts: Vec<usize> = Vec::new();
    for (name, at) in labels {
        let mut run = Vec::new();
        let mut k = at + 1;
        while k < clean.len() && (clean[k].trim().is_empty() || label_of(clean[k]).is_some()) {
            k += 1;
        }
        // of several labels on one exit (m2c's `case` labels above its block label), jump to the last
        if let Some(i) = starts.iter().position(|&s| s == k) {
            starts.remove(i);
            out.remove(i);
        }
        let start = k;
        while k < clean.len() && run.len() < 3 {
            let t = clean[k].trim();
            if t == "return;" {
                if !run.is_empty() {
                    run.push(t.to_string());
                    out.push((name.clone(), run));
                    starts.push(start);
                }
                break;
            }
            if !plain(t) {
                break;
            }
            run.push(t.to_string());
            k += 1;
        }
    }
    out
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
    let labels: Vec<(String, usize)> =
        clean.iter().enumerate().filter_map(|(k, l)| label_of(l).map(|n| (n.to_string(), k))).collect();
    let mut sites: Vec<Site> = Vec::new();
    for (gi, g) in clean.iter().enumerate() {
        let Some(target) = goto_of(g) else { continue };
        let Some(&(_, at)) = labels.iter().find(|(n, _)| n == target).map(|x| x) else { continue };
        let Some(tail) = tail_from(&clean, &labels, at) else { continue };
        // the arm's constants: `v = K;` lines just above the goto, the variable not otherwise mentioned before it
        let mut consts: Vec<(String, String, usize)> = Vec::new();
        for k in (gi.saturating_sub(LOOKBACK)..gi).rev() {
            let l = clean[k];
            if label_of(l).is_some() || goto_of(l).is_some() || !plain(l) && !l.trim().is_empty() {
                break;
            }
            if let Some((v, c)) = constant_assignment(l) {
                let later = (k + 1..gi).any(|m| !words(clean[m], v).is_empty());
                if !later && !consts.iter().any(|(n, _, _)| n == v) {
                    consts.push((v.to_string(), c.to_string(), k));
                }
            } else if let Some((v, e, vars)) = pure_assignment(l) {
                // the value is the same at the goto: neither it nor its variables are touched in between
                let later = (k + 1..gi).any(|m| !words(clean[m], v).is_empty() || vars.iter().any(|x| writes_word(clean[m], x)));
                if !later && !consts.iter().any(|(n, _, _)| n == v) {
                    consts.push((v.to_string(), e.to_string(), k));
                }
            }
        }
        let indent: String = lines[gi].chars().take_while(|c| c.is_whitespace()).collect();
        let mut dropped = Vec::new();
        let mut copy: Vec<String> = tail.iter().map(|&k| clean[k].trim().to_string()).collect();
        let mut substituted = false;
        for (v, c, k) in &consts {
            let reads = copy.iter().any(|l| !words(l, v).is_empty());
            let writes = copy.iter().any(|l| l.trim_start().starts_with(&format!("{v} ")) && l.contains(" = ") && l.trim_start()[v.len()..].trim_start().starts_with('='));
            // a value's own variables must keep their value through the tail up to its use
            let operands_written = copy.iter().any(|l| {
                c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).filter(|x| is_ident(x)).any(|x| writes_word(l, x))
            });
            if !reads || writes || operands_written {
                continue;
            }
            copy = copy.iter().map(|l| replace_word(l, v, c)).collect();
            dropped.push(*k);
            substituted = true;
        }
        if !substituted {
            continue;
        }
        let copy = copy.into_iter().map(|l| format!("{indent}{l}")).collect();
        sites.push(Site { label: target.to_string(), goto: gi, dropped, copy });
    }
    if sites.is_empty() {
        return vec![];
    }
    let exits = exit_runs(&clean, &labels);
    // the copy with an ending that repeats another label's `X; return;` written as a jump to that label
    let exit_form = |copy: &[String], own: &str| -> Option<Vec<String>> {
        let trimmed: Vec<String> = copy.iter().map(|l| l.trim().to_string()).collect();
        for (label, run) in &exits {
            if label == own || run.len() > trimmed.len() || run.len() == trimmed.len() {
                continue;
            }
            if trimmed[trimmed.len() - run.len()..] == run[..] {
                let indent: String = copy[0].chars().take_while(|c| c.is_whitespace()).collect();
                let mut out: Vec<String> = copy[..copy.len() - run.len()].to_vec();
                out.push(format!("{indent}goto {label};"));
                return Some(out);
            }
        }
        None
    };
    let render = |chosen: &[&Site], exit: bool| -> Option<String> {
        let mut out: Vec<String> = Vec::new();
        let mut any_exit = false;
        for (k, l) in lines.iter().enumerate() {
            if chosen.iter().any(|s| s.dropped.contains(&k)) {
                continue;
            }
            if let Some(s) = chosen.iter().find(|s| s.goto == k) {
                let alt = if exit { exit_form(&s.copy, &s.label) } else { None };
                any_exit |= alt.is_some();
                out.extend(alt.unwrap_or_else(|| s.copy.clone()));
                continue;
            }
            out.push(l.to_string());
        }
        (!exit || any_exit).then(|| out.join("\n"))
    };
    let mut groups: Vec<Vec<&Site>> = vec![sites.iter().collect()];
    let mut seen_labels: Vec<&str> = Vec::new();
    for s in &sites {
        if !seen_labels.contains(&s.label.as_str()) {
            seen_labels.push(&s.label);
        }
    }
    if seen_labels.len() > 1 {
        for l in &seen_labels {
            groups.push(sites.iter().filter(|s| s.label == *l).collect());
        }
    }
    if sites.len() > 1 {
        for s in &sites {
            groups.push(vec![s]);
        }
    }
    let mut bodies: Vec<String> = Vec::new();
    for (gi, g) in groups.iter().enumerate() {
        for exit in [false, true] {
            // the exit form of each single arm only after every whole rewrite
            if exit && gi > 0 && g.len() == 1 && groups.len() > 2 {
                continue;
            }
            if let Some(b) = render(g, exit) {
                if !bodies.contains(&b) {
                    bodies.push(b);
                }
            }
        }
    }
    bodies
        .into_iter()
        .take(LIMIT)
        .map(|b| {
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(b.chars());
            child.extend(source[part.end - 1..].iter());
            (cs(FAMILY), child)
        })
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_chain_tail_literal_copy.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 *p, s32 a) {\n    s32 arg;\n    s32 mode;\n    if (a == 1) {\n        goto done;\n    }\n    if (a == 2) {\n        g(a);\n        arg = 2;\n        mode = 7;\n        goto tail;\n    }\n    g(0);\n    arg = 0;\n    mode = 5;\ntail:\n    p[1] = 0;\njoin:\n    p[0] = mode;\n    goto out;\nout:\n    set_mode(p, arg);\n    p[2] = 0;\n    return;\ndone:\n    p[2] = 0;\n    return;\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn copies_the_whole_tail_with_the_arm_constants() {
        let t = texts(SOURCE);
        let first = &t[0];
        assert!(
            first.contains("        g(a);\n        p[1] = 0;\n        p[0] = 7;\n        set_mode(p, 2);\n        p[2] = 0;\n        return;\n    }\n"),
            "{first}"
        );
        assert!(!first.contains("mode = 7;"), "{first}");
        assert!(first.contains("tail:\n    p[1] = 0;\njoin:\n    p[0] = mode;\n"), "{first}");
    }

    #[test]
    fn offers_the_exit_run_as_a_jump_to_its_label() {
        let t = texts(SOURCE);
        assert!(
            t.iter().any(|c| c.contains("        p[0] = 7;\n        set_mode(p, 2);\n        goto done;\n    }\n")),
            "{}",
            t.join("\n--\n")
        );
    }

    #[test]
    fn writes_a_shared_address_argument_in_each_arm() {
        let src = "void f(u8 *o, s32 a) {\n    void *va0;\n    s32 va1;\n    if (a == 1) {\n        o[0x14] = 1;\n        va0 = o + 4;\n        va1 = 3;\n        goto call;\n    }\n    if (a == 2) {\n        va0 = o + 4;\n        va1 = 0;\n        o += 8;\n        goto call;\n    }\n    va0 = o + 4;\n    va1 = 2;\ncall:\n    g(va0, va1);\n    h(va0 + 1);\nout:\n    o[0x7A] = 0;\n    return;\n}\n";
        let t = texts(src);
        assert!(t[0].contains("        o[0x14] = 1;\n        g(o + 4, 3);\n        h((o + 4) + 1);\n        o[0x7A] = 0;\n        return;\n    }\n"), "{}", t[0]);
        // an operand written between the value and the goto keeps the variable
        assert!(t[0].contains("        va0 = o + 4;\n        o += 8;\n        g(va0, 0);\n"), "{}", t[0]);
    }

    #[test]
    fn the_exit_jump_names_the_last_label_on_the_exit() {
        let src = SOURCE.replace("done:\n", "case_a:\ndone:\n").replace("        goto done;\n", "        goto case_a;\n");
        let t = texts(&src);
        assert!(t.iter().any(|c| c.contains("        set_mode(p, 2);\n        goto done;\n")), "{}", t.join("\n--\n"));
        assert!(t.iter().all(|c| !c.contains("set_mode(p, 2);\n        goto case_a;")), "{}", t.join("\n--\n"));
    }

    #[test]
    fn declines_a_tail_with_a_branch() {
        let src = SOURCE.replace("    set_mode(p, arg);\n", "    if (a) {\n        set_mode(p, arg);\n    }\n");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn declines_when_the_tail_writes_the_variable() {
        let src = SOURCE.replace("    p[0] = mode;\n", "    mode = 3;\n    p[0] = mode;\n").replace("set_mode(p, arg)", "set_mode(p, 1)");
        assert!(texts(&src).is_empty(), "{}", texts(&src).join("\n--\n"));
    }
}
