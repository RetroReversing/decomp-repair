//! Rust-only repair: an argument register the target leaves alone from the entry to a call is the caller's own
//! parameter, passed on there.
//!
//! m2c drafts `str r1, [r2]; bl g` as `*p = 0; g();`: no instruction loads `r0`, so it sees no argument and, when the
//! function reads the register nowhere else, no parameter either (`void f(void)`). The compiler then takes `r0` for
//! the address and `r1` for the value, one register below the target, which kept `r0` for the call:
//! `void f(s32 arg0) { ...; g(arg0); }`. A 10-instruction Thumb leaf-caller of a GBA game (agbcc's old compiler,
//! `-mthumb-interwork -O2`) with three register rows went 15 -> 0 with that one child.
//!
//! `arm_moved_param_argument` reads a *move* into an argument register on the straight path from the entry; a register
//! merely left alone is no evidence there. Here it is the evidence, and the judge decides. The target's assembly is
//! followed over its branches: for each `bl`, the registers among `r0`-`r3` that no path from the entry has written or
//! lost to an earlier call. A callee qualifies when every one of its `bl`s is reached that way and every call of it in
//! the C has the same n (< 4) arguments:
//! - the registers from the n-th on that still hold the entry's values are passed after the C's arguments, one child
//!   per count;
//! - when the leading registers are untouched and the target sets the next n, the C's arguments belong in those
//!   later slots, and the leading parameters are passed before them (`g(1)` -> `g(arg0, 1)`).
//!
//! Where the C calls one callee with different numbers of arguments (`f(a, x); f(b, y, z);`), the longest call says how
//! many it takes. A shorter call whose missing registers are all untouched at its own `bl` passes this function's
//! parameters there, `f(a, x, z)`; calls and `bl`s are paired in order, and only declared parameters are passed. One
//! child for every short call at once. A 38-instruction Thumb function of a GBA game that fills two stack buffers with
//! the same callee (GCC 3.0 -Os): 630 -> 10, with the buffers sized and ordered.
//!
//! The function's signature gains `s32 argK` for the registers it did not declare, prototypes of the callee and of the
//! function itself in the source are extended to match, and the first child makes the change at every callee at once.
use super::arm_moved_param_argument::{arguments, instruction, listed, register};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_untouched_param_argument",
    families: &["arm_untouched_param_argument"],
    needs: &["source", "name", "asm"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_untouched_param_argument";
const REGISTERS: usize = 4;
const LIMIT: usize = 12;
const CONDITIONS: [&str; 17] =
    ["eq", "ne", "cs", "cc", "hs", "lo", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le", "al"];
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Where control goes after an instruction: the next one, a label, both or neither.
struct Step {
    /// The argument registers it writes, as bits.
    kills: u8,
    falls: bool,
    jumps: Option<String>,
    call: Option<String>,
}

fn bits(registers: impl IntoIterator<Item = usize>) -> u8 {
    registers.into_iter().filter(|&r| r < REGISTERS).fold(0, |m, r| m | (1 << r))
}

fn step(op: &str, rest: &str) -> Step {
    let op = op.trim_end_matches(".n").trim_end_matches(".w");
    let words: Vec<&str> = rest.split(',').map(str::trim).collect();
    let mut out = Step { kills: 0, falls: true, jumps: None, call: None };
    let conditional_call = op.len() == 4 && op.starts_with("bl") && CONDITIONS.contains(&&op[2..]);
    if op == "bl" || op == "blx" || op == "swi" || op == "svc" || conditional_call {
        out.kills = 0b1111;
        if op != "swi" && op != "svc" {
            // a conditional or register call is counted under a name no C call has, so it is never offered
            out.call = Some(if op == "bl" { rest.to_string() } else { format!("{op} {rest}") });
        }
        return out;
    }
    if op == "b" || op == "bal" {
        out.falls = false;
        out.jumps = Some(rest.to_string());
        return out;
    }
    if op.len() == 3 && op.starts_with('b') && CONDITIONS.contains(&&op[1..]) {
        out.jumps = Some(rest.to_string());
        return out;
    }
    if op.starts_with("bx") {
        out.falls = op != "bx";
        return out;
    }
    if op.starts_with("pop") || op.starts_with("ldm") {
        let loaded = listed(rest);
        out.falls = !(loaded.contains(&15) && (op == "pop" || op.starts_with("ldm")));
        out.kills = bits(loaded);
        if let Some(base) = words.first().filter(|w| w.ends_with('!')).and_then(|w| register(w.trim_end_matches('!'))) {
            out.kills |= bits([base]);
        }
        return out;
    }
    if op.starts_with("stm") {
        out.kills = bits(words.first().filter(|w| w.ends_with('!')).and_then(|w| register(w.trim_end_matches('!'))));
        return out;
    }
    // a load or store that moves its base register (`[r0], #4`, `[r0, #4]!`)
    if (op.starts_with("ldr") || op.starts_with("str")) && (rest.contains("],") || rest.ends_with('!')) {
        if let Some(inner) = rest.split_once('[').map(|p| p.1) {
            let base: String = inner.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            out.kills |= bits(register(&base));
        }
    }
    if op.starts_with("str") || op.starts_with("push") || ["cmp", "cmn", "tst", "teq", "nop"].contains(&op) {
        return out;
    }
    let Some(target) = words.first().and_then(|w| register(w)) else { return out };
    out.kills |= bits([target]);
    if op.contains("mull") || op.contains("mlal") {
        out.kills |= bits(words.get(1).and_then(|w| register(w)));
    }
    if target == 15 {
        out.falls = false;
    }
    out
}

/// Every reached `bl` with the argument registers still holding the entry's values there, and how often the whole
/// function makes each call.
fn sites(asm: &str) -> (Vec<(String, u8)>, Vec<(String, usize)>) {
    let mut steps: Vec<Step> = vec![];
    let mut labels: Vec<(String, usize)> = vec![];
    for line in asm.lines() {
        let code = line.split('@').next().unwrap_or("").trim();
        if let Some(label) = code.strip_suffix(':') {
            labels.push((label.trim_end_matches(':').to_string(), steps.len()));
            continue;
        }
        if let Some((op, rest)) = instruction(line) {
            if op.ends_with(':') {
                continue; // a literal pool word on its label's line
            }
            steps.push(step(&op, &rest));
        }
    }
    let mut totals: Vec<(String, usize)> = vec![];
    for call in steps.iter().filter_map(|s| s.call.as_ref()) {
        match totals.iter_mut().find(|(n, _)| n == call) {
            Some(found) => found.1 += 1,
            None => totals.push((call.clone(), 1)),
        }
    }
    let mut state: Vec<Option<u8>> = vec![None; steps.len()];
    let mut work = vec![];
    if !steps.is_empty() {
        state[0] = Some(0b1111);
        work.push(0usize);
    }
    while let Some(index) = work.pop() {
        let here = &steps[index];
        let after = state[index].unwrap_or(0) & !here.kills;
        let jumped = here.jumps.as_ref().and_then(|to| labels.iter().find(|(n, _)| n == to)).map(|l| l.1);
        for next in [here.falls.then_some(index + 1), jumped].into_iter().flatten() {
            if next >= steps.len() {
                continue;
            }
            let merged = state[next].map_or(after, |old| old & after);
            if state[next] != Some(merged) {
                state[next] = Some(merged);
                work.push(next);
            }
        }
    }
    let found = steps.iter().zip(&state).filter_map(|(step, held)| Some((step.call.clone()?, (*held)?))).collect();
    (found, totals)
}

/// The parentheses of the definition's parameter list and the parameters' names; `None` when one of them may not take
/// exactly one register (a double, a structure by value, a function pointer, varargs).
fn parameters(t: &[char], opening: usize) -> Option<((usize, usize), Vec<String>)> {
    let close = t[..opening].iter().rposition(|&c| c == ')')?;
    let open = t[..close].iter().rposition(|&c| c == '(')?;
    let inner = s(&t[open + 1..close]);
    if inner.contains([')', '[']) || inner.contains("...") {
        return None;
    }
    if inner.trim().is_empty() || inner.trim() == "void" {
        return Some(((open + 1, close), vec![]));
    }
    let mut names = vec![];
    for piece in inner.split(',') {
        let words: Vec<&str> = piece.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
        let name = *words.last()?;
        let wide = words.iter().any(|w| ["double", "f64", "u64", "s64"].contains(w))
            || words.iter().filter(|&&w| w == "long").count() > 1
            || (words.contains(&"struct") && !piece.contains('*'));
        if words.len() < 2 || wide {
            return None;
        }
        names.push(name.to_string());
    }
    Some(((open + 1, close), names))
}

/// Whether `body` writes the variable `name`.
fn written(body: &[char], name: &str) -> bool {
    let set = format!(r"(?:(?<![\w.>])\b{name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--))");
    re(&set).search(body, 0).is_some()
}

/// The parameters a call shorter than its callee's longest one is missing, as text to insert before its `)`: `held`
/// is what each `bl` still has of the entry's registers, in the order of the C's calls.
fn missing(t: &[char], calls: &[(usize, usize)], counts: &[usize], held: &[u8], params: &[String]) -> Vec<Edit> {
    let most = counts.iter().copied().max().unwrap_or(0);
    let mut out = vec![];
    for ((&(open, shut), &count), &mask) in calls.iter().zip(counts).zip(held) {
        if count == most || most > params.len() || !(count..most).all(|k| mask & (1 << k) != 0) {
            continue;
        }
        let given = s(&t[open..shut]);
        let passed = &params[count..most];
        // an argument the call already makes is not passed again
        if passed.iter().any(|p| given.split(',').any(|a| a.trim() == p)) {
            continue;
        }
        let lead = if count > 0 { ", " } else { "" };
        out.push((shut, shut, cs(&format!("{lead}{}", passed.join(", ")))));
    }
    out
}

/// One way for one callee to take the caller's parameters: the registers passed, before the C's arguments or after.
struct Offer {
    callee: String,
    /// Where each call's argument list opens and closes.
    calls: Vec<(usize, usize)>,
    present: usize,
    before: bool,
    counts: Vec<Vec<usize>>,
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let Some((list, params)) = parameters(t, part.opening) else { return vec![] };
    let body = &t[top..end];
    let (reached, totals) = sites(&s(asm));
    let mut offers: Vec<Offer> = vec![];
    let mut short: Vec<Edit> = vec![];
    for (callee, total) in &totals {
        let held: Vec<u8> = reached.iter().filter(|(n, _)| n == callee).map(|c| c.1).collect();
        if held.len() != *total || callee.contains(' ') {
            continue;
        }
        let word = s(&escape(&cs(callee)));
        let mut calls = vec![];
        let mut counts = vec![];
        for hit in re(&format!(r"(?<![\w.>])\b{word}\s*\(")).find_all(body) {
            let open = top + span(&hit, 0).1 - 1;
            let Some(after) = close_paren(t, open) else { continue };
            let shut = if t.get(after) == Some(&')') { after } else { after - 1 };
            counts.push(arguments(&t[open + 1..shut]));
            calls.push((open + 1, shut));
        }
        let Some(&present) = counts.first() else { continue };
        if calls.len() == *total && counts.iter().all(|&c| c <= REGISTERS) {
            let unwritten: Vec<String> = params.iter().take_while(|p| !written(body, p)).cloned().collect();
            short.extend(missing(t, &calls, &counts, &held, &unwritten));
        }
        if present >= REGISTERS || counts.iter().any(|&c| c != present) {
            continue;
        }
        let untouched = |k: usize| held.iter().all(|m| m & (1 << k) != 0);
        let run: Vec<usize> = (present..REGISTERS).take_while(|&k| untouched(k)).collect();
        if !run.is_empty() {
            let counts = (1..=run.len()).map(|n| run[..n].to_vec()).collect();
            offers.push(Offer { callee: callee.clone(), calls: calls.clone(), present, before: false, counts });
        }
        let lead = (0..REGISTERS).take_while(|&k| untouched(k)).count();
        let set = |k: usize| held.iter().all(|m| m & (1 << k) == 0);
        if present > 0 && lead > 0 && lead + present <= REGISTERS && (lead..lead + present).all(set) {
            offers.push(Offer { callee: callee.clone(), calls, present, before: true, counts: vec![(0..lead).collect()] });
        }
    }
    let own = s(name);
    let build = |chosen: &[(&Offer, &Vec<usize>)]| -> Option<Text> {
        let mut edits: Vec<Edit> = vec![];
        let highest = chosen.iter().flat_map(|(_, run)| run.iter()).max()? + 1;
        let mut names = params.clone();
        for k in names.len()..highest {
            let added = format!("arg{k}");
            // a name the function already uses for something else
            if re(&format!(r"\b{added}\b")).search(&part.clean[part.opening..part.end], 0).is_some() {
                return None;
            }
            names.push(added);
        }
        let extra = names.len() - params.len();
        if extra > 0 {
            let new: Vec<String> = names[params.len()..].iter().map(|n| format!("s32 {n}")).collect();
            if params.is_empty() {
                edits.push((list.0, list.1, cs(&new.join(", "))));
            } else {
                edits.push((list.1, list.1, cs(&format!(", {}", new.join(", ")))));
            }
        }
        // prototypes written before the definition
        let mut extend = |callee: &str, present: usize, count: usize, before: bool| {
            let word = s(&escape(&cs(callee)));
            let prototype = re_m(&format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t*]+)+{word}[ \t]*\(([^()]*)\)[ \t]*;"));
            for hit in prototype.find_all(&t[..list.0]) {
                let (a, b) = span(&hit, 1);
                let inner = s(group(t, &hit, 1));
                let inner = inner.trim();
                if inner.is_empty() || inner.contains("...") {
                    continue;
                }
                let words = vec!["s32"; count].join(", ");
                if inner == "void" {
                    if present == 0 {
                        edits.push((a, b, cs(&words)));
                    }
                } else if arguments(&cs(inner)) == present {
                    if before {
                        edits.push((a, a, cs(&format!("{words}, "))));
                    } else {
                        edits.push((b, b, cs(&format!(", {words}"))));
                    }
                }
            }
        };
        if extra > 0 {
            extend(&own, params.len(), extra, false);
        }
        for (offer, run) in chosen {
            extend(&offer.callee, offer.present, run.len(), offer.before);
        }
        for (offer, run) in chosen {
            let passed = run.iter().map(|&k| names[k].as_str()).collect::<Vec<_>>().join(", ");
            for &(open, shut) in &offer.calls {
                // an argument the call already makes is not passed again
                let given = s(&t[open..shut]);
                if run.iter().any(|&k| given.split(',').any(|a| a.trim() == names[k])) {
                    return None;
                }
                if offer.before {
                    edits.push((open, open, cs(&format!("{passed}, "))));
                } else if offer.present > 0 {
                    edits.push((shut, shut, cs(&format!(", {passed}"))));
                } else {
                    edits.push((shut, shut, cs(&passed)));
                }
            }
        }
        // a parameter the body writes is no longer the entry's value
        for &k in chosen.iter().flat_map(|(_, run)| run.iter()) {
            if k < params.len() {
                let passed = &params[k];
                if written(body, passed) {
                    return None;
                }
            }
        }
        Some(edit(source, &edits))
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut offer_child = |chosen: &[(&Offer, &Vec<usize>)]| {
        if let Some(child) = build(chosen) {
            if !out.iter().any(|(_, c)| c == &child) {
                out.push((cs(FAMILY), child));
            }
        }
    };
    // every callee at once, each taking its fewest parameters
    let mut all: Vec<(&Offer, &Vec<usize>)> = vec![];
    for offer in &offers {
        if !all.iter().any(|(o, _)| o.callee == offer.callee) {
            all.push((offer, &offer.counts[0]));
        }
    }
    if all.len() > 1 {
        offer_child(&all);
    }
    for count in 0..REGISTERS {
        for offer in &offers {
            if let Some(run) = offer.counts.get(count) {
                offer_child(&[(offer, run)]);
            }
        }
    }
    if !short.is_empty() {
        short.sort_by_key(|e| e.0);
        out.insert(0, (cs(FAMILY), edit(source, &short)));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_untouched_param_argument.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAF: &str = "\tthumb_func_start f\nf:\n\tpush {lr}\n\tldr r2, _0800CF14 @ =0x03000C28\n\tmovs r1, #0x00\n\tstr r1, [r2, #0x00]\n\tbl g\n\tpop {r0}\n\tbx r0\n_0800CF14: .4byte 0x03000C28\n";

    #[test]
    fn passes_the_register_left_alone_as_a_new_parameter() {
        let src = "M2C_UNK g();\n\nvoid f(void) {\n    *(s32 *)0x03000C28 = 0;\n    g();\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs(LEAF));
        assert_eq!(out.len(), 1);
        assert_eq!(s(&out[0].1), src.replace("f(void)", "f(s32 arg0)").replace("    g();", "    g(arg0);"));
    }

    #[test]
    fn follows_branches_and_extends_prototypes() {
        // the dispatcher tests r2 into r3 and passes r0-r2 to one of two callees
        let asm = "f:\n\tpush {lr}\n\tmovs r3, #0x10\n\ttst r3, r2\n\tbne _A\n\tbl g\n\tb _B\n_A:\n\tbl h\n_B:\n\tpop {r0}\n\tbx r0\n";
        let src = "void g(void);\nvoid f(s32 a, s32 b, s32 c);\n\nvoid f(s32 a, s32 b, s32 c) {\n    if (!(c & 0x10)) {\n        g();\n        return;\n    }\n    h();\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        // both callees together first, one parameter each
        assert_eq!(
            s(&out[0].1),
            src.replace("void g(void);", "void g(s32);").replace("        g();", "        g(a);").replace("    h();", "    h(a);")
        );
        assert!(out.iter().any(|(_, c)| s(c).contains("g(a, b, c);")));
        assert!(!out.iter().any(|(_, c)| s(c).contains("arg")));
    }

    #[test]
    fn puts_the_parameter_before_an_argument_written_for_a_later_slot() {
        let asm = "f:\n\tpush {lr}\n\tmovs r1, #1\n\tbl g\n\tpop {r0}\n\tbx r0\n";
        let out = variants(&cs("void f(void) {\n    g(1);\n}\n"), &cs("f"), &cs(asm));
        assert_eq!(out.len(), 1);
        assert_eq!(s(&out[0].1), "void f(s32 arg0) {\n    g(arg0, 1);\n}\n");
    }

    #[test]
    fn needs_the_register_untouched_on_every_route() {
        let src = "void f(void) {\n    g();\n}\n";
        let written = "f:\n\tmovs r0, #1\n\tbl g\n\tbx lr\n";
        assert!(variants(&cs(src), &cs("f"), &cs(written)).is_empty());
        let one_arm = "f:\n\tcmp r1, #0\n\tbeq _A\n\tmovs r0, #1\n_A:\n\tbl g\n\tbx lr\n";
        assert!(variants(&cs(src), &cs("f"), &cs(one_arm)).is_empty());
        let second = "f:\n\tbl h\n\tbl g\n\tbx lr\n";
        assert!(variants(&cs(src), &cs("f"), &cs(second)).is_empty());
        let wide = "void f(double a) {\n    g();\n}\n";
        assert!(variants(&cs(wide), &cs("f"), &cs("f:\n\tbl g\n\tbx lr\n")).is_empty());
    }

    const TWICE: &str = "f:\n\tpush {r4, r5, lr}\n\tadds r4, r1, #0\n\tadds r5, r2, #0\n\tadds r1, r0, #0\n\tldr r0, _P\n\tbl g\n\tldr r0, _Q\n\tadds r1, r4, #0\n\tadds r2, r5, #0\n\tbl g\n\tpop {r4, r5}\n\tpop {r0}\n\tbx r0\n";

    #[test]
    fn a_call_shorter_than_another_of_the_same_callee_takes_the_parameter() {
        let src = "void f(s32 a, s32 b, s32 c) {\n    g(&p, a);\n    g(&q, b, c);\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs(TWICE));
        assert_eq!(out.len(), 1);
        assert_eq!(s(&out[0].1), src.replace("g(&p, a)", "g(&p, a, c)"));
    }

    #[test]
    fn a_short_call_is_left_alone_without_the_evidence() {
        let src = "void f(s32 a, s32 b, s32 c) {\n    g(&p, a);\n    g(&q, b, c);\n}\n";
        // r2 is set before the first call
        let set = TWICE.replace("\tldr r0, _P\n", "\tldr r0, _P\n\tmovs r2, #1\n");
        assert!(variants(&cs(src), &cs("f"), &cs(&set)).is_empty());
        // the parameter is written in the body, is not declared, or the C has another number of calls
        let changed = src.replace("    g(&p", "    c = 1;\n    g(&p");
        assert!(variants(&cs(&changed), &cs("f"), &cs(TWICE)).is_empty());
        let undeclared = src.replace(", s32 c", "").replace("b, c)", "b, 4)");
        assert!(variants(&cs(&undeclared), &cs("f"), &cs(TWICE)).is_empty());
        let third = src.replace("}\n", "    g(&q, b, c);\n}\n");
        assert!(variants(&cs(&third), &cs("f"), &cs(TWICE)).is_empty());
        // the short call is the second one, after the first has spent the registers
        let second = "void f(s32 a, s32 b, s32 c) {\n    g(&p, a, c);\n    g(&q, b);\n}\n";
        assert!(variants(&cs(second), &cs("f"), &cs(TWICE)).is_empty());
    }
}
