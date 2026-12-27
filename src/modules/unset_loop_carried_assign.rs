//! Rust-only repair: m2c's `unset_<register>` placeholders for values a loop carries, assigned where the target
//! writes their register.
//!
//! A loop that compares with the previous pass's value, or remembers the best index, writes that register only after
//! the reads and carries it round the back edge. m2c sees the read first, declares `unset_t0` and never sets it:
//!
//! ```text
//! loop:                                   loop:
//!     if (d < min) { min = d; }               if (d < min) { min = d; unset_t3 = i; }
//!     if (unset_f10 <= lim) ...       ->      if (unset_f10 <= lim) ...
//!     if (n < count) goto loop;               unset_f10 = d;
//!     return unset_t3;                        if (n < count) goto loop;
//! ```
//!
//! The target says where: the one instruction that writes the placeholder's register is a copy (`move $t3, $a1`,
//! `mov.s $ft3, $fv1`). In the straight run that ends in a backward branch (its delay slot included) the assignment
//! goes before the loop's back edge; beside another register copy that one statement of the draft spells
//! (`mov.s $ft2, $fv1` for `var_ft2 = temp_fv1_3;`) it goes next to that statement. The value is the draft's variable
//! of the source register (`var_a1`, `temp_fv1_3`) last assigned above that place. Case: an N64 nearest-point search
//! under KMC GCC 2.7.2 -O2, three placeholders, 4610 -> 4515 (and the chain after it 3320 -> 2925).
//!
//! One child, with every placeholder it can place. Declines when a register is written more than once or not by a
//! copy, when the backward branches and the loops of the draft do not pair off by count, or when no variable of the
//! source register is assigned above the place.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unset_loop_carried_assign",
    families: &["unset_loop_carried_assign"],
    needs: &["source", "name", "asm"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unset_loop_carried_assign";

/// One instruction of the listing, with the labels that stand before it.
struct Ins {
    op: String,
    args: Vec<String>,
    labelled: bool,
}

/// The listing as instructions, and where each label points (the index of the instruction after it).
fn listing(asm: &[char]) -> (Vec<Ins>, Vec<(String, usize)>) {
    let (mut out, mut labels, mut pending) = (vec![], vec![], false);
    for raw in asm.iter().collect::<String>().lines() {
        let mut code = raw.split('#').next().unwrap_or("").to_string();
        while let Some(start) = code.find("/*") {
            match code[start..].find("*/") {
                Some(end) => code.replace_range(start..start + end + 2, " "),
                None => code.truncate(start),
            }
        }
        let code = code.trim();
        if code.is_empty() {
            continue;
        }
        let first = code.split_whitespace().next().unwrap_or("");
        if code.ends_with(':') {
            labels.push((code.trim_end_matches(':').trim().to_string(), out.len()));
            pending = true;
            continue;
        }
        if matches!(first, "glabel" | "alabel" | "dlabel" | "jlabel") {
            labels.push((code.split_whitespace().nth(1).unwrap_or("").to_string(), out.len()));
            pending = true;
            continue;
        }
        if code.starts_with('.') || matches!(first, "endlabel" | "enddlabel" | "nonmatching") {
            continue;
        }
        let (op, rest) = code.split_once(char::is_whitespace).unwrap_or((code, ""));
        out.push(Ins { op: op.to_ascii_lowercase(), args: rest.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect(), labelled: pending });
        pending = false;
    }
    (out, labels)
}

const FLOATS: [&str; 32] = [
    "fv0", "fv0f", "fv1", "fv1f", "ft0", "ft0f", "ft1", "ft1f", "ft2", "ft2f", "ft3", "ft3f", "fa0", "fa0f", "fa1", "fa1f", "ft4", "ft4f", "ft5", "ft5f", "fs0", "fs0f",
    "fs1", "fs1f", "fs2", "fs2f", "fs3", "fs3f", "fs4", "fs4f", "fs5", "fs5f",
];

/// A register as the draft's variable names spell it: `t3` of `$t3`, `ft3` of `$ft3`, `$f10` and m2c's `f10`.
fn register(text: &str) -> Option<String> {
    let r = text.strip_prefix('$').unwrap_or(text);
    if let Some(n) = r.strip_prefix('f').and_then(|n| n.parse::<usize>().ok()) {
        return FLOATS.get(n).map(|s| s.to_string());
    }
    (!r.is_empty() && r.chars().all(|c| c.is_ascii_alphanumeric())).then(|| r.to_string())
}

fn is_float(reg: &str) -> bool {
    FLOATS.contains(&reg)
}

fn branches(op: &str) -> bool {
    op.starts_with('b') && op != "break" || matches!(op, "j" | "jr" | "jal" | "jalr")
}

/// The register an instruction writes, when it writes one.
fn written(ins: &Ins) -> Option<String> {
    let op = ins.op.as_str();
    let store = matches!(op, "sw" | "sh" | "sb" | "sd" | "swl" | "swr" | "sdl" | "sdr" | "swc1" | "sdc1");
    if store || branches(op) || op.starts_with("c.") || matches!(op, "nop" | "mult" | "multu" | "div" | "divu" | "dmult" | "dmultu" | "ddiv" | "ddivu" | "mthi" | "mtlo" | "mtc0" | "syscall" | "break") {
        return None;
    }
    let at = if matches!(op, "mtc1" | "dmtc1" | "ctc1") { 1 } else { 0 };
    register(ins.args.get(at)?.strip_prefix('$').map(|_| ins.args[at].as_str())?)
}

/// `(to, from)` of a register copy.
fn copy(ins: &Ins) -> Option<(String, String)> {
    let a = &ins.args;
    let from = match (ins.op.as_str(), a.len()) {
        ("move" | "mov.s" | "mov.d", 2) => &a[1],
        ("addu" | "or" | "daddu", 3) if a[2] == "$zero" => &a[1],
        ("addu" | "or" | "daddu", 3) if a[1] == "$zero" => &a[2],
        _ => return None,
    };
    if from == "$zero" || !from.starts_with('$') || !a[0].starts_with('$') {
        return None;
    }
    Some((register(&a[0])?, register(from)?))
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Where `name` stands whole in `clean[from..to]`.
fn mentions(clean: &[char], name: &[char], from: usize, to: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut i = from;
    while i + name.len() <= to {
        if clean[i..i + name.len()] == *name && (i == 0 || !word(clean[i - 1])) && (i + name.len() >= clean.len() || !word(clean[i + name.len()])) {
            out.push(i);
            i += name.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the mention ending at `end` is written: `=`, a compound assignment, `++`/`--` either side, or `&name`.
fn is_written(clean: &[char], start: usize, end: usize) -> bool {
    let after: String = clean[end..(end + 4).min(clean.len())].iter().collect::<String>().trim_start().to_string();
    let before: String = clean[start.saturating_sub(3)..start].iter().collect::<String>().trim_end().to_string();
    after.starts_with('=') && !after.starts_with("==")
        || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>=", "%=", "++", "--"].iter().any(|op| after.starts_with(op))
        || before.ends_with("++")
        || before.ends_with("--")
        || before.ends_with('&') && !before.ends_with("&&")
}

fn plainly_assigned(clean: &[char], end: usize) -> bool {
    let after: String = clean[end..(end + 4).min(clean.len())].iter().collect::<String>().trim_start().to_string();
    after.starts_with('=') && !after.starts_with("==")
}

/// The start of the statement holding `at`: after the `;`, `{`, `}` or `:` of a label before it, outside parentheses.
fn statement_start(clean: &[char], open: usize, at: usize) -> usize {
    let mut depth = 0i32;
    let mut i = at;
    while i > open + 1 {
        match clean[i - 1] {
            ')' => depth += 1,
            '(' => depth -= 1,
            ';' | '{' | '}' if depth <= 0 => break,
            _ => {}
        }
        i -= 1;
    }
    while i < at && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn closing(clean: &[char], open: usize, pair: (char, char)) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        if c == pair.0 {
            depth += 1;
        } else if c == pair.1 {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn block_open(clean: &[char], open: usize, at: usize) -> usize {
    let mut depth = 0usize;
    for i in (open..at).rev() {
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return i,
            '{' => depth -= 1,
            _ => {}
        }
    }
    open
}

fn indent_of(clean: &[char], at: usize) -> String {
    let line = (0..at).rev().find(|&k| clean[k] == '\n').map_or(0, |k| k + 1);
    clean[line..at].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

/// Whether a statement may be put at `at`: not the arm of a brace-less `if`/`else`/`do`, and not behind a label's `:`.
fn boundary(clean: &[char], open: usize, at: usize) -> bool {
    let before: String = clean[open + 1..at].iter().collect();
    let tail = before.trim_end();
    tail.is_empty() || tail.ends_with([';', '{', '}'])
}

/// The last `jump` (`goto name;`) in `clean[from..end]`.
fn last_jump(clean: &[char], from: usize, end: usize, jump: &str) -> Option<usize> {
    let jump: Vec<char> = jump.chars().collect();
    (from..=end.checked_sub(jump.len())?).rev().find(|&k| clean[k..k + jump.len()] == *jump)
}

/// Where a statement goes to run once per pass just before each loop's back edge, the loops in the order they end:
/// `(place, text before the statement, text after it)`.
fn latches(clean: &[char], open: usize, end: usize) -> Option<Vec<(usize, String, String)>> {
    let mut out: Vec<(usize, usize, String, String)> = vec![];
    // goto loops: a label, and the last `goto` back to it
    let mut i = open + 1;
    while i < end {
        if !word(clean[i]) || word(clean[i - 1]) {
            i += 1;
            continue;
        }
        let stop = (i..end).find(|&k| !word(clean[k])).unwrap_or(end);
        let name: Vec<char> = clean[i..stop].to_vec();
        let ident: String = name.iter().collect();
        let after = (stop..end).find(|&k| !clean[k].is_whitespace()).unwrap_or(end);
        let label = after < end && clean[after] == ':' && clean.get(after + 1) != Some(&':') && !matches!(ident.as_str(), "default" | "case") && {
            let before: String = clean[open + 1..i].iter().collect();
            before.trim_end().ends_with([';', '{', '}', ':']) || before.trim().is_empty()
        };
        if label {
            let jump = format!("goto {ident};");
            if let Some(g) = last_jump(clean, after, end, &jump) {
                let holder = block_open(clean, open, g);
                let close = closing(clean, holder, ('{', '}'))?;
                let alone: String = clean[holder + 1..close].iter().collect();
                let header = if holder > open { statement_start(clean, open, holder) } else { g };
                // (a `goto` straight in the function's body has no holder: `header` is the `goto` itself, past `holder`; an
                // app's crash report: a slice that starts after its end)
                let head: String = if holder > open { clean[header..holder].iter().collect() } else { String::new() };
                let place = if holder > open && alone.trim() == jump && head.starts_with("if") && head.trim_end().ends_with(')') { header } else { g };
                if !boundary(clean, open, place) {
                    return None;
                }
                out.push((g, place, String::new(), format!("\n{}", indent_of(clean, place))));
            }
        }
        // do, for and while loops with a braced body: the end of the body
        if matches!(ident.as_str(), "do" | "for" | "while") {
            let mut body = after;
            if ident != "do" {
                if after >= end || clean[after] != '(' {
                    return None;
                }
                let paren = closing(clean, after, ('(', ')'))?;
                body = (paren + 1..end).find(|&k| !clean[k].is_whitespace()).unwrap_or(end);
            }
            if body < end && clean[body] == '{' {
                let close = closing(clean, body, ('{', '}'))?;
                let fence = ident == "do" && {
                    let rest: String = clean[close + 1..end].iter().filter(|c| !c.is_whitespace()).collect();
                    rest.starts_with("while(0)")
                };
                if !fence {
                    let line = (0..close).rev().find(|&k| clean[k] == '\n').map_or(0, |k| k + 1);
                    let own_line = clean[line..close].iter().all(|c| c.is_whitespace());
                    let inner = format!("{}    ", indent_of(clean, close));
                    out.push(if own_line { (close, line, inner, "\n".to_string()) } else { (close, close, " ".to_string(), " ".to_string()) });
                }
            } else if ident != "while" || body >= end || clean[body] != ';' {
                return None; // a loop without braces: not placed
            }
        }
        i = stop;
    }
    out.sort_by_key(|l| l.0);
    Some(out.into_iter().map(|(_, place, pre, post)| (place, pre, post)).collect())
}

/// The draft's variable of `reg` (`var_a1`, `temp_fv1_3`) with the last plain assignment above `place`.
fn holder_of(clean: &[char], open: usize, place: usize, reg: &str) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for prefix in ["var_", "temp_"] {
        let stem: Vec<char> = format!("{prefix}{reg}").chars().collect();
        let mut i = open + 1;
        while i + stem.len() <= place {
            if clean[i..i + stem.len()] == *stem && !word(clean[i - 1]) {
                let stop = (i..place).find(|&k| !word(clean[k])).unwrap_or(place);
                let name: String = clean[i..stop].iter().collect();
                let suffix = &name[stem.len()..];
                let whole = suffix.is_empty() || suffix.starts_with('_') && suffix[1..].chars().all(|c| c.is_ascii_digit()) && suffix.len() > 1;
                if whole && plainly_assigned(clean, stop) && best.as_ref().map_or(true, |b| i > b.0) {
                    best = Some((i, name));
                }
                i = stop.max(i + 1);
            } else {
                i += 1;
            }
        }
    }
    best.map(|b| b.1)
}

/// The one statement `X = Y;` whose sides are variables of the registers `to` and `from`: `(start, after its ;)`.
fn copy_statement(clean: &[char], open: usize, end: usize, to: &str, from: &str) -> Option<(usize, usize)> {
    let named = |name: &str, reg: &str| {
        ["var_", "temp_"].iter().any(|p| {
            name.strip_prefix(&format!("{p}{reg}")).is_some_and(|s| s.is_empty() || s.starts_with('_') && s.len() > 1 && s[1..].chars().all(|c| c.is_ascii_digit()))
        })
    };
    let mut found = vec![];
    let mut at = open + 1;
    while at < end {
        let stop = (at..end).find(|&k| matches!(clean[k], ';' | '{' | '}')).unwrap_or(end);
        let statement: String = clean[at..stop].iter().collect();
        if stop < end && clean[stop] == ';' {
            if let Some((left, right)) = statement.split_once('=') {
                if named(left.trim(), to) && named(right.trim(), from) {
                    let lead = statement.len() - statement.trim_start().len();
                    found.push((at + lead, stop + 1));
                }
            }
        }
        at = stop + 1;
    }
    (found.len() == 1).then(|| found[0])
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, open) = (&part.clean, part.opening);
    let end = part.end.min(source.len()).min(clean.len());
    let prefix: Vec<char> = cs("unset_");
    // the placeholders: declared, read, never written
    let mut unset: Vec<(String, String)> = vec![];
    let mut i = open + 1;
    while i + prefix.len() < end {
        if clean[i..i + prefix.len()] == *prefix && !word(clean[i - 1]) {
            let stop = (i..end).find(|&k| !word(clean[k])).unwrap_or(end);
            let local: String = clean[i..stop].iter().collect();
            if !unset.iter().any(|u| u.0 == local) {
                if let Some(reg) = register(&local[prefix.len()..]) {
                    unset.push((local, reg));
                }
            }
            i = stop;
        } else {
            i += 1;
        }
    }
    unset.retain(|(local, _)| {
        let at = mentions(clean, &cs(local), open + 1, end);
        at.len() >= 2 && !at.iter().any(|&p| is_written(clean, p, p + local.len()))
    });
    if unset.is_empty() {
        return vec![];
    }
    let (code, labels) = listing(asm);
    let target = |ins: &Ins| ins.args.last().and_then(|l| labels.iter().find(|(n, _)| n == l)).map(|l| l.1);
    let back: Vec<usize> = (0..code.len()).filter(|&b| branches(&code[b].op) && !matches!(code[b].op.as_str(), "jr" | "jal" | "jalr") && target(&code[b]).is_some_and(|t| t <= b)).collect();
    let Some(loops) = latches(clean, open, end) else { return vec![] };
    // (place, order in the listing, text)
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for (local, reg) in &unset {
        let writes: Vec<usize> = (0..code.len()).filter(|&k| written(&code[k]).as_deref() == Some(reg.as_str())).collect();
        let [k] = writes[..] else { continue };
        let Some((_, from)) = copy(&code[k]) else { continue };
        if is_float(&from) != is_float(reg) {
            continue;
        }
        // the straight run that ends in a backward branch, its delay slot included
        let latch = back.iter().position(|&b| {
            let start = (0..=b).rev().find(|&j| code[j].labelled || j >= 2 && branches(&code[j - 2].op) || j == 0).unwrap_or(0);
            k >= start && k <= b + 1 && !(start..b).any(|j| j != k && branches(&code[j].op))
        });
        let (place, pre, post) = if let Some(nth) = latch {
            if loops.len() != back.len() {
                continue;
            }
            loops[nth].clone()
        } else {
            // beside another copy that one statement spells
            let beside = |j: usize| copy(&code[j]).filter(|(to, _)| to != reg).and_then(|(to, src)| copy_statement(clean, open, end, &to, &src));
            let straight = |a: usize, b: usize| !code[b].labelled && !branches(&code[a].op) && !(a >= 1 && branches(&code[a - 1].op));
            if let Some((_, after)) = (k > 0 && straight(k - 1, k)).then(|| beside(k - 1)).flatten() {
                (after, format!("\n{}", indent_of(clean, after)), String::new())
            } else if let Some((start, _)) = (k + 1 < code.len() && straight(k, k + 1)).then(|| beside(k + 1)).flatten() {
                if !boundary(clean, open, start) {
                    continue;
                }
                (start, String::new(), format!("\n{}", indent_of(clean, start)))
            } else {
                continue;
            }
        };
        let Some(value) = holder_of(clean, open, place, &from) else { continue };
        edits.push((place, k, format!("{pre}{local} = {value};{post}")));
    }
    if edits.is_empty() {
        return vec![];
    }
    edits.sort_by_key(|e| (e.0, e.1));
    let mut out: Vec<char> = vec![];
    let mut done = 0;
    for (place, _, text) in &edits {
        out.extend_from_slice(&source[done..*place]);
        out.extend(text.chars());
        done = *place;
    }
    out.extend_from_slice(&source[done..]);
    vec![(cs(FAMILY), out)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unset_loop_carried_assign.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(s32 arg0) {\n    f32 unset_f10;\n    s32 unset_t3;\n    f32 temp_fv1;\n    f32 var_ft2;\n    s32 var_a1;\n    s32 var_a2;\n\n    var_ft2 = 9.0f;\n    var_a1 = 0;\n    var_a2 = 0;\nloop_2:\n    temp_fv1 = g(var_a1);\n    if (temp_fv1 < var_ft2) {\n        var_ft2 = temp_fv1;\n    }\n    if (unset_f10 <= temp_fv1) {\n        var_a2 += 1;\n    }\n    var_a1 += 1;\n    if (var_a1 < arg0) {\n        goto loop_2;\n    }\n    return unset_t3 + var_a2;\n}\n";
    const ASM: &str = "glabel f\n    addu $a1, $zero, $zero\n  .L1:\n    jal g\n     nop\n    mov.s $fv1, $fv0\n    c.lt.s $fv1, $ft2\n    nop\n    bc1f .L2\n     nop\n    mov.s $ft2, $fv1\n    addu $t3, $a1, $zero\n  .L2:\n    c.le.s $ft3, $fv1\n    nop\n    bc1f .L3\n     nop\n    addiu $a2, $a2, 1\n  .L3:\n    addiu $a1, $a1, 1\n    slt $v0, $a1, $a0\n    bnez $v0, .L1\n     mov.s $ft3, $fv1\n    jr $ra\n     addu $v0, $t3, $a2\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn placeholders_are_assigned_where_the_target_writes_their_register() {
        let r = run(SRC, ASM);
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(r[0].contains("        var_ft2 = temp_fv1;\n        unset_t3 = var_a1;\n    }"), "{}", r[0]);
        assert!(r[0].contains("    var_a1 += 1;\n    unset_f10 = temp_fv1;\n    if (var_a1 < arg0) {\n        goto loop_2;"), "{}", r[0]);
    }

    #[test]
    fn a_do_loop_takes_it_at_the_end_of_its_body() {
        let src = SRC.replace("loop_2:\n", "do {\n").replace("    if (var_a1 < arg0) {\n        goto loop_2;\n    }\n", "    } while (var_a1 < arg0);\n");
        let r = run(&src, ASM);
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(r[0].contains("    var_a1 += 1;\n        unset_f10 = temp_fv1;\n    } while (var_a1 < arg0);"), "{}", r[0]);
    }

    #[test]
    fn a_goto_straight_in_the_body_is_a_loop_too() {
        let src = SRC.replace("    if (var_a1 < arg0) {\n        goto loop_2;\n    }\n", "    if (var_a1 >= arg0) {\n        return unset_t3;\n    }\n    goto loop_2;\n");
        let r = run(&src, ASM);
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(r[0].contains("    unset_f10 = temp_fv1;\n    goto loop_2;"), "{}", r[0]);
    }

    #[test]
    fn declines_without_the_copy_or_when_already_set() {
        // the register written by something other than one copy
        assert!(run(SRC, &ASM.replace("mov.s $ft3, $fv1", "add.s $ft3, $fv1, $fv0").replace("addu $t3, $a1, $zero", "addiu $t3, $a1, 1")).is_empty());
        // set by the draft: no placeholder
        let set = SRC.replace("    var_a2 = 0;\n", "    var_a2 = 0;\n    unset_f10 = 0.0f;\n    unset_t3 = 0;\n");
        assert!(run(&set, ASM).is_empty());
        // no listing
        assert!(run(SRC, "").is_empty());
    }
}
