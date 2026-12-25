//! Rust-only repair: m2c's counted loops left as a label and a `goto` back to it, inside an `if (n > 0)`, nested or not,
//! with the loop's tail spread over temporaries (`t = c + 1; off += 0x24; c = t; if (t >= n) { n = ...; goto end; }
//! goto loop;`), written as `for (c = 0; c < n; c++)`. A `goto` to a label just before the tail is `continue`, and a
//! byte offset stepped beside the counter is `c * stride`. Seen in an N64 flight game's triple record scan (IDO 5.3 -O2,
//! 134 instructions, m2c's draft 7945). A `goto` to a label inside the last test, ahead of what the loop does on its way
//! out, is `break`, and the counter set there again follows the loop when it is read next.
//!
//! Rule capability considered: the existing goto rules take one label at a time with a two-statement tail; this walks
//! the statement tree, follows the tail's temporaries to the counter and its bound, converts innermost first and turns
//! the gotos of a whole body into `continue`, which no site pattern can say.
use super::integer_repair_support::{edit, view};
use super::m2c_unrolled_remainder_reroll::{lex, number, parse_body, Ex, Kind, Stmt};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_goto_counted_loops",
    families: &["m2c_goto_counted_loops"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_goto_counted_loops";

fn plain(e: &Ex) -> &Ex {
    match e {
        Ex::Cast(_, a) => plain(a),
        _ => e,
    }
}

fn id(e: &Ex) -> Option<&str> {
    match plain(e) {
        Ex::Id(v) => Some(v),
        _ => None,
    }
}

struct Conversion {
    /// Spans (relative to the body text) replaced by new text.
    edits: Vec<(usize, usize, String)>,
}

/// `text[s.start..s.end]`.
fn slice(text: &[char], a: usize, b: usize) -> String {
    text[a..b].iter().collect()
}

fn gotos<'a>(stmts: &'a [Stmt], inner_loop: bool, out: &mut Vec<(&'a str, &'a Stmt, bool)>) {
    for s in stmts {
        match &s.kind {
            Kind::Goto(l) => out.push((l, s, inner_loop)),
            Kind::If(_, a, b) => {
                gotos(a, inner_loop, out);
                if let Some(b) = b {
                    gotos(b, inner_loop, out);
                }
            }
            Kind::Block(a) => gotos(a, inner_loop, out),
            Kind::Do(a, _) | Kind::Other(a) => gotos(a, true, out),
            _ => {}
        }
    }
}

/// The plain assignments `name = value` in a list, the last one per name winning.
fn assignment<'a>(stmts: &'a [Stmt], name: &str) -> Option<(&'a Stmt, &'a Ex)> {
    stmts.iter().rev().find_map(|s| match &s.kind {
        Kind::Expr(Ex::Assign(op, l, r)) if op == "=" && id(l) == Some(name) => Some((s, r.as_ref())),
        _ => None,
    })
}

/// Try the `if` at `list[at]`; `before` are the statements ahead of it in the same list.
fn convert(text: &[char], list: &[Stmt], at: usize) -> Option<Conversion> {
    let guard = &list[at];
    let Kind::If(cond, then, None) = &guard.kind else {
        return None;
    };
    let last = then.last()?;
    let Kind::Goto(label) = &last.kind else {
        return None;
    };
    let top = then.iter().position(|s| matches!(&s.kind, Kind::Label(l) if l == label))?;
    let exit = &then[then.len().checked_sub(2)?];
    let Kind::If(test, leave, None) = &exit.kind else {
        return None;
    };
    let Some(Stmt { kind: Kind::Goto(end), .. }) = leave.last() else {
        return None;
    };
    // The exit leaves to a label after the guard.
    let end_at = list[at + 1..].iter().position(|s| matches!(&s.kind, Kind::Label(l) if l == end));
    let between = |k: usize| list[at + 1..at + 1 + k].iter().all(|s| matches!(s.kind, Kind::Label(_)));
    if !end_at.is_some_and(between) {
        return None;
    }
    let Ex::Bin(ge, seen, bound) = test else {
        return None;
    };
    if ge != ">=" {
        return None;
    }
    let seen = id(seen)?.to_string();
    // The tail: walk back from the exit test over the statements that move the counter and the offsets.
    let tail_end = then.len() - 2;
    let mut tail_start = tail_end;
    let mut steps: Vec<(String, i64)> = Vec::new();
    let mut counter: Option<String> = None;
    let mut temp: Option<String> = None;
    for k in (top + 1..tail_end).rev() {
        let Kind::Expr(Ex::Assign(op, l, r)) = &then[k].kind else {
            break;
        };
        let Some(name) = id(l).map(str::to_string) else {
            break;
        };
        let plus_one = |v: &str| matches!(r.as_ref(), Ex::Bin(p, a, b) if p == "+" && id(a) == Some(v) && number(b) == Some(1));
        if op == "+=" && number(r) == Some(1) && name == seen {
            counter = Some(name);
        } else if op == "=" && Some(&name) == temp.as_ref() && counter.as_ref().is_some_and(|c| plus_one(c)) {
            // `t = c + 1`, above `c = t`.
        } else if op == "=" && id(r) == Some(&seen) && name != seen {
            counter = Some(name);
            temp = Some(seen.clone());
        } else if op == "=" && name == seen {
            let Ex::Bin(p, a, b) = r.as_ref() else {
                break;
            };
            if p != "+" || number(b) != Some(1) {
                break;
            }
            match id(a) {
                Some(c) if counter.as_deref().is_none_or(|x| x == c) => counter = Some(c.to_string()),
                _ => break,
            }
            temp = Some(seen.clone());
        } else if op == "+=" && number(r).is_some() {
            steps.push((name, number(r)?));
        } else {
            break;
        }
        tail_start = k;
    }
    let counter = counter?;
    // The counter and the offsets start at zero ahead of the loop, here or before the guard.
    let inits = &then[..top];
    let zeroed = |name: &str| {
        assignment(inits, name).or_else(|| assignment(&list[..at], name)).filter(|(_, r)| number(r) == Some(0)).map(|(s, _)| s)
    };
    let counter_init = zeroed(&counter)?;
    let mut remove: Vec<&Stmt> = vec![counter_init];
    for (off, _) in &steps {
        remove.push(zeroed(off)?);
    }
    // The bound: a variable is read back from what the set-up gave it.
    // A variable the body or what follows still reads is set above anyway, and stays the limit.
    let reads = |from: usize, to: usize, name: &str| lex(&text[from..to]).iter().any(|t| t.text == name);
    let kept = id(bound).is_some_and(|n| reads(then[top].end, exit.start, n) || reads(guard.end, text.len(), n));
    let bound_text = match id(bound).filter(|_| !kept) {
        Some(n) => match assignment(inits, n).or_else(|| assignment(&list[..at], n)) {
            Some((s, _)) => {
                let eq = (s.start..s.end).find(|&k| text[k] == '=')?;
                slice(text, eq + 1, s.end - 1).trim().to_string()
            }
            // A parameter.
            None => n.to_string(),
        },
        // The limit as the exit writes it, its cast with it.
        None => {
            let t = slice(text, exit.start, exit.end);
            let open = t.find(">=")? + 2;
            let close = t.find(") {")?;
            t.get(open..close)?.trim().to_string()
        }
    };
    let bound_text = if kept { bound_text } else { bound_text.trim_start_matches("(s32)").trim().to_string() };
    // The guard is `n > 0`, which a for says itself.
    let guard_redundant = matches!(cond, Ex::Bin(gt, a, z) if gt == ">" && number(z) == Some(0)
        && (id(a) == id(bound) && id(bound).is_some() || plain(a) == plain(bound)));
    // Labels right before the tail are where `continue` goes.
    let mut body_end = tail_start;
    let mut continues = BTreeSet::new();
    while body_end > top + 1 {
        let Kind::Label(l) = &then[body_end - 1].kind else {
            break;
        };
        continues.insert(l.clone());
        body_end -= 1;
    }
    let body = &then[top + 1..body_end];
    let from = then[top].end;
    let to = if body_end == 0 { from } else { then[body_end - 1].end };
    let mut inner: Vec<char> = text[from..to].to_vec();
    let mut found = Vec::new();
    gotos(body, false, &mut found);
    // A label ahead of the exit's own statements goes with the loop's foot: a jump to it is `break`, and what it ran on
    // into then follows the loop.
    let landed = leave.iter().position(|s| !matches!(s.kind, Kind::Label(_)))?;
    let foot: BTreeSet<&str> = leave.iter().filter_map(|s| if let Kind::Label(l) = &s.kind { Some(l.as_str()) } else { None }).collect();
    let breaks: BTreeSet<&str> = leave[..landed].iter().filter_map(|s| if let Kind::Label(l) = &s.kind { Some(l.as_str()) } else { None }).collect();
    let mut inside: Vec<(usize, usize, Vec<char>)> = Vec::new();
    for (l, s, nested) in &found {
        let with = if continues.contains(*l) {
            "continue;"
        } else if breaks.contains(l) {
            "break;"
        } else if foot.contains(l) {
            return None;
        } else {
            continue;
        };
        // From an inner loop neither word reaches this one, and the label goes away.
        if *nested {
            return None;
        }
        inside.push((s.start - from, s.end - from, cs(with)));
    }
    let own = &leave[landed..leave.len() - 1];
    let again = own.iter().all(|s| matches!(&s.kind, Kind::Expr(Ex::Assign(op, l, r)) if op == "=" && id(l) == Some(&counter) && number(r).is_some()));
    if found.iter().any(|(l, _, _)| breaks.contains(l)) && !again {
        return None;
    }
    // The counter set again on the way out is kept when what follows reads it.
    let read_next = {
        let rest: Vec<char> = text[guard.end..].to_vec();
        let toks = lex(&rest);
        toks.iter().position(|t| t.text == counter).is_some_and(|k| toks.get(k + 1).is_none_or(|n| n.text != "="))
    };
    let after: Vec<String> = if again && read_next { own.iter().map(|s| slice(text, s.start, s.end)).collect() } else { vec![] };
    if !inside.is_empty() {
        inside.sort();
        inner = edit(&inner, &inside);
    }
    let mut inner: String = inner.iter().collect();
    for (off, k) in &steps {
        inner = replace_word(&inner, off, &format!("({counter} * {k:#x})"));
    }
    let line = text[..guard.start].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
    let indent: String = text[line..guard.start].iter().take_while(|c| c.is_whitespace()).collect();
    let mut inits_text = String::new();
    for s in inits {
        if !remove.iter().any(|r| r.start == s.start) && !(id(bound).is_some() && !kept && assigns(s, id(bound))) {
            inits_text.push_str(&format!("{}\n{indent}", slice(text, s.start, s.end)));
        }
    }
    let head = format!("for ({counter} = 0; {counter} < {bound_text}; {counter}++) {{");
    let mut new_loop = format!("{head}{}\n{indent}}}", inner.trim_end());
    for s in &after {
        new_loop.push_str(&format!("\n{indent}{s}"));
    }
    let replacement = if guard_redundant {
        format!("{inits_text}{new_loop}")
    } else {
        let cond_text = slice(text, guard.start, then[0].start);
        let open = cond_text.find('(')?;
        let close = cond_text.rfind(')')?;
        format!("if ({}) {{\n{indent}    {inits_text}{new_loop}\n{indent}}}", &cond_text[open + 1..close])
    };
    let mut edits = vec![(guard.start, guard.end, replacement)];
    for r in &remove {
        if r.end <= guard.start {
            edits.push((r.start, r.end, String::new()));
        }
    }
    Some(Conversion { edits })
}

fn assigns(s: &Stmt, name: Option<&str>) -> bool {
    matches!(&s.kind, Kind::Expr(Ex::Assign(op, l, _)) if op == "=" && id(l) == name)
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let toks = lex(&chars);
    let mut edits = Vec::new();
    for t in &toks {
        if t.text == word {
            edits.push((t.start, t.end, cs(with)));
        }
    }
    edit(&chars, &edits).into_iter().collect()
}

/// The innermost convertible guard, deepest first.
fn find(text: &[char], list: &[Stmt]) -> Option<Conversion> {
    for (k, s) in list.iter().enumerate() {
        let found = match &s.kind {
            Kind::If(_, a, b) => find(text, a).or_else(|| b.as_ref().and_then(|b| find(text, b))),
            Kind::Block(a) | Kind::Do(a, _) | Kind::Other(a) => find(text, a),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
        if let Some(c) = convert(text, list, k) {
            return Some(c);
        }
    }
    None
}

/// Labels nothing jumps to any more would sit before a brace.
fn drop_labels(body: &str) -> String {
    let chars: Vec<char> = body.chars().collect();
    let toks = lex(&chars);
    let targets: BTreeSet<&str> = toks.windows(2).filter(|w| w[0].text == "goto").map(|w| w[1].text.as_str()).collect();
    let mut edits = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        let boundary = i == 0 || matches!(toks[i - 1].text.as_str(), ";" | "{" | "}" | ":");
        let label = toks.get(i + 1).is_some_and(|n| n.text == ":")
            && boundary
            && t.text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && !matches!(t.text.as_str(), "case" | "default");
        if label && !targets.contains(t.text.as_str()) {
            edits.push((t.start, toks[i + 1].end, Vec::new()));
        }
    }
    let out: String = edit(&chars, &edits).into_iter().collect();
    out.split('\n').filter(|l| !l.is_empty() || !body.contains('\n')).collect::<Vec<_>>().join("\n")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut current = source.to_vec();
    let mut changed = false;
    for _ in 0..16 {
        let Some(part) = view(&current, name) else {
            break;
        };
        let Some((body, _)) = parse_body(&part.clean, part.opening, part.end) else {
            break;
        };
        let text: Vec<char> = part.clean[part.opening..part.end].to_vec();
        let Some(conversion) = find(&text, &body) else {
            break;
        };
        let mut edits: Vec<(usize, usize, Vec<char>)> = conversion
            .edits
            .into_iter()
            .map(|(a, b, t)| (part.opening + a, part.opening + b, cs(&t)))
            .collect();
        edits.sort();
        current = edit(&current, &edits);
        changed = true;
    }
    if !changed {
        return vec![];
    }
    let Some(part) = view(&current, name) else {
        return vec![];
    };
    let cleaned: String = current[part.opening..part.end].iter().collect();
    let mut child: Vec<char> = current[..part.opening].to_vec();
    child.extend(drop_labels(&cleaned).chars());
    child.extend_from_slice(&current[part.end..]);
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_goto_counted_loops.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NESTED: &str = "s32 f(s32 *list, s32 total) {
    s32 sp64;
    s32 sp60;
    s32 sp44;
    s32 temp_t6;
    s32 temp_t1_2;

    sp64 = 0;
    if (total > 0) {
loop_1:
        sp60 = 0;
        if (list[sp64] > 0) {
            sp44 = 0;
loop_3:
            if (g(sp44) != 0) {
                goto block_28;
            }
            h(sp44);
block_28:
            temp_t6 = sp60 + 1;
            sp44 += 0x24;
            sp60 = temp_t6;
            if (temp_t6 >= list[sp64]) {
                goto block_32;
            }
            goto loop_3;
        }
block_32:
        temp_t1_2 = sp64 + 1;
        sp64 = temp_t1_2;
        if (temp_t1_2 >= total) {
            goto block_33;
        }
        goto loop_1;
    }
block_33:
    return 0;
}
";

    #[test]
    fn nested_goto_loops_become_for_loops_with_continue() {
        let out = variants(&cs(NESTED), &cs("f"));
        let child: String = out[0].1.iter().collect();
        assert!(child.contains("for (sp64 = 0; sp64 < total; sp64++) {"), "{child}");
        assert!(child.contains("for (sp60 = 0; sp60 < list[sp64]; sp60++) {"), "{child}");
        assert!(child.contains("continue;") && child.contains("h((sp60 * 0x24));"), "{child}");
        assert!(!child.contains("goto") && !child.contains("loop_"), "{child}");
    }

    const LAST_PASS: &str = "s32 f(s32 n) {
    s32 i;
    s32 k;

    k = g();
    n = m->count;
    i = 0;
    if (n > 0) {
loop_2:
        if (h(i) != 0) {
            k += 1;
            if ((i + 1) == n) {
                goto block_22;
            }
            goto block_21;
        }
block_21:
        i += 1;
        if (i >= n) {
block_22:
            i = 0;
            goto block_23;
        }
        goto loop_2;
    }
block_23:
    if (k > 0) {
        do {
            i += 1;
        } while (i < k);
    }
    return i;
}
";

    #[test]
    fn a_jump_into_the_last_test_is_a_break() {
        let out = variants(&cs(LAST_PASS), &cs("f"));
        let child: String = out[0].1.iter().collect();
        assert!(child.contains("if ((i + 1) == n) {\n                break;"), "{child}");
        // The limit's local is read in the body too, so the loop keeps it.
        assert!(child.contains("for (i = 0; i < n; i++) {") && child.contains("n = m->count;"), "{child}");
        assert!(child.contains("    }\n    i = 0;\n") && !child.contains("goto") && !child.contains("block_22"), "{child}");
        // From an inner loop a break would leave only that one: no child with a jump to a label that is gone.
        let inner = LAST_PASS.replace("if ((i + 1) == n) {\n                goto block_22;\n            }", "do {\n                if (k == n) {\n                    goto block_22;\n                }\n            } while (h(k));");
        assert!(variants(&cs(&inner), &cs("f")).is_empty());
    }

    #[test]
    fn nothing_without_the_shape() {
        assert!(variants(&cs("void f(s32 n) {\n    if (n > 0) {\nl:\n        n--;\n        goto l;\n    }\n}\n"), &cs("f")).is_empty());
    }
}
