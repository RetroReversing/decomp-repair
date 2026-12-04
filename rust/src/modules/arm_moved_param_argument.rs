//! Rust-only repair: a parameter the target moves into an argument register before a call, passed to that call.
//!
//! m2c drafts `adds r0, r1, #0; bl g` as `g()` when nothing loads an argument register: the callee has no prototype,
//! and the move reads as dead. When the register holds one of the function's own parameters on the way from the entry,
//! the call took it (`g(arg1)`). m2c also types that parameter by the one use it saw (`strb` gives `s8 arg1`), and a
//! narrow parameter passed on is extended first (`lsls r0, r1, #24; lsrs r0, r0, #24`); the target's plain move says
//! the parameter is a whole word. The two edits only pay off together, so the first child makes both.
//!
//! A 21-instruction Thumb initialiser of a GBA game (agbcc's old compiler, `-mthumb-interwork -O2`): the draft was
//! 465, passing the argument alone 860, widening alone 465, both 360, and then `inferred_record_layout` exact. From a
//! saved best of 15 (the same two edits missing under parameter scaffolding) both are 120 and `statement_slide` exact.
//!
//! The evidence is the target's assembly, followed from the entry until a label or an unconditional jump: `r0`-`r3`
//! hold the parameters, a register move copies one, any other write or call ends it. A callee qualifies when every one
//! of its `bl`s is on that path, every call of it in the C has the same n (< 4) arguments, and the registers from the
//! n-th hold the same parameters at each `bl`, at least one of them written by a move (a register merely left alone is
//! no evidence). One child per count of arguments added; a prototype in the source with n parameters gains `s32`s.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_moved_param_argument",
    families: &["arm_moved_param_argument"],
    needs: &["source", "name", "asm"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_moved_param_argument";
const REGISTERS: usize = 4;
const LIMIT: usize = 12;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// What `r0`-`r12`, `lr` hold: the entry parameter's register number and whether a move put it there.
type State = [Option<(usize, bool)>; 16];

/// A call on the straight path from the entry: the callee and what `r0`-`r3` held.
struct Site {
    callee: String,
    held: [Option<(usize, bool)>; REGISTERS],
}

pub(super) fn register(word: &str) -> Option<usize> {
    match word {
        "sb" => Some(9),
        "sl" => Some(10),
        "fp" => Some(11),
        "ip" => Some(12),
        "sp" => Some(13),
        "lr" => Some(14),
        "pc" => Some(15),
        _ => word.strip_prefix('r')?.parse::<usize>().ok().filter(|&n| n < 16),
    }
}

/// The registers of a `{r4-r6, lr}` list.
pub(super) fn listed(operands: &str) -> Vec<usize> {
    let Some(inner) = operands.split_once('{').and_then(|(_, rest)| rest.split_once('}')).map(|p| p.0) else {
        return vec![];
    };
    let mut out = vec![];
    for piece in inner.split(',') {
        match piece.trim().split_once('-') {
            Some((a, b)) => {
                if let (Some(a), Some(b)) = (register(a.trim()), register(b.trim())) {
                    out.extend(a..=b);
                }
            }
            None => out.extend(register(piece.trim())),
        }
    }
    out
}

/// (op, operands) of an instruction line; `None` for a blank, a directive or the macro that opens the function.
pub(super) fn instruction(line: &str) -> Option<(String, String)> {
    let mut code = line.split('@').next().unwrap_or("");
    while let Some(start) = code.find("/*") {
        let end = code[start..].find("*/")?;
        code = &code[start + end + 2..];
    }
    let code = code.trim();
    if code.is_empty() || code.starts_with('.') || code.starts_with("thumb_func_start") || code.starts_with("arm_func_start") {
        return None;
    }
    let (op, rest) = code.split_once(char::is_whitespace).unwrap_or((code, ""));
    Some((op.to_ascii_lowercase(), rest.trim().to_string()))
}

/// The calls reached from the entry without crossing a label or an unconditional jump, and how often the whole
/// function calls each name.
fn sites(asm: &str) -> (Vec<Site>, Vec<(String, usize)>) {
    let mut totals: Vec<(String, usize)> = vec![];
    for (op, rest) in asm.lines().filter_map(instruction) {
        if op == "bl" {
            match totals.iter_mut().find(|(n, _)| *n == rest) {
                Some(found) => found.1 += 1,
                None => totals.push((rest, 1)),
            }
        }
    }
    let mut state: State = [None; 16];
    for (k, slot) in state.iter_mut().enumerate().take(REGISTERS) {
        *slot = Some((k, false));
    }
    let mut found = vec![];
    let mut started = false;
    for line in asm.lines() {
        let label = line.split('@').next().unwrap_or("").trim().ends_with(':');
        if label {
            if started {
                break;
            }
            continue;
        }
        let Some((op, rest)) = instruction(line) else { continue };
        started = true;
        let words: Vec<&str> = rest.split(',').map(str::trim).collect();
        if op == "bl" || op == "blx" || op == "swi" || op == "svc" {
            if op == "bl" {
                let mut held = [None; REGISTERS];
                held.copy_from_slice(&state[..REGISTERS]);
                found.push(Site { callee: rest.clone(), held });
            }
            for k in [0, 1, 2, 3, 12, 14] {
                state[k] = None;
            }
            continue;
        }
        if op == "b" || op == "bx" || (op == "pop" && listed(&rest).contains(&15)) {
            break;
        }
        // conditional branches fall through; stores, compares and pushes write no general register
        if (op.starts_with('b') && !op.starts_with("bic"))
            || op.starts_with("str")
            || ["cmp", "cmn", "tst", "push", "nop"].contains(&op.as_str())
        {
            continue;
        }
        if op.starts_with("ldm") || op.starts_with("stm") || op == "pop" {
            if op.starts_with("ldm") || op == "pop" {
                for k in listed(&rest) {
                    state[k] = None;
                }
            }
            if op != "pop" {
                if let Some(base) = words.first().and_then(|w| register(w.trim_end_matches('!'))) {
                    state[base] = None;
                }
            }
            continue;
        }
        let Some(target) = words.first().and_then(|w| register(w)) else { continue };
        let moves = (["mov", "movs", "cpy"].contains(&op.as_str()) && words.len() == 2)
            || (["add", "adds", "sub", "subs"].contains(&op.as_str())
                && words.len() == 3
                && ["#0", "#0x0", "#0x00"].contains(&words[2]));
        state[target] = if moves {
            words.get(1).and_then(|w| register(w)).and_then(|source| state[source]).map(|(p, _)| (p, true))
        } else {
            None
        };
    }
    (found, totals)
}

/// (type, name, type's span in the source) of the definition's parameters, up to the first one that can't be named.
fn parameters(t: &[char], opening: usize) -> Vec<(String, String, (usize, usize))> {
    let Some(close) = t[..opening].iter().rposition(|&c| c == ')') else { return vec![] };
    let mut depth = 0i64;
    let Some(open) = (0..=close).rev().find(|&i| {
        match t[i] {
            ')' => depth += 1,
            '(' => depth -= 1,
            _ => {}
        }
        depth == 0
    }) else {
        return vec![];
    };
    let mut out = vec![];
    let mut at = open + 1;
    for piece in t[open + 1..close].split(|&c| c == ',') {
        let text = s(piece);
        if text.contains(['(', '[']) {
            break;
        }
        let trimmed = text.trim_end();
        let name: String = trimmed.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let name: String = name.chars().rev().collect();
        let kind = trimmed[..trimmed.len() - name.len()].trim();
        if name.is_empty() || kind.is_empty() {
            break;
        }
        let lead = text.chars().take_while(|c| c.is_whitespace()).count();
        out.push((kind.to_string(), name, (at + lead, at + lead + kind.chars().count())));
        at += piece.len() + 1;
    }
    out
}

/// The word type a narrow parameter type is passed as (`None`: already a word, or not an integer).
fn widened(kind: &str) -> Option<&'static str> {
    let words: Vec<&str> = kind.split_whitespace().filter(|w| *w != "const" && *w != "register").collect();
    match words.join(" ").as_str() {
        "s8" | "s16" | "char" | "signed char" | "short" | "signed short" | "M2C_UNK8" | "M2C_UNK16" => Some("s32"),
        "u8" | "u16" | "unsigned char" | "unsigned short" => Some("u32"),
        _ => None,
    }
}

/// The number of top-level arguments between a call's parentheses.
pub(super) fn arguments(inner: &[char]) -> usize {
    if inner.iter().all(|c| c.is_whitespace()) {
        return 0;
    }
    let mut depth = 0i64;
    1 + inner
        .iter()
        .filter(|&&c| {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
            c == ',' && depth == 0
        })
        .count()
}

/// One callee that can take parameters: where its calls close, how many arguments they have, and for each count of
/// added arguments the parameters passed.
struct Offer {
    callee: String,
    closes: Vec<usize>,
    present: usize,
    added: Vec<Vec<usize>>,
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let params = parameters(t, part.opening);
    if params.is_empty() {
        return vec![];
    }
    let body = &t[top..end];
    let body_text = s(body);
    let (calls, totals) = sites(&s(asm));
    let mut offers: Vec<Offer> = vec![];
    for (callee, total) in &totals {
        let here: Vec<&Site> = calls.iter().filter(|c| &c.callee == callee).collect();
        if here.len() != *total || !body_text.contains(callee.as_str()) {
            continue;
        }
        let word = s(&escape(&cs(callee)));
        let mut closes = vec![];
        let mut counts = vec![];
        for hit in re(&format!(r"(?<![\w.>])\b{word}\s*\(")).find_all(body) {
            let open = top + span(&hit, 0).1 - 1;
            let Some(after) = close_paren(t, open) else { continue };
            let shut = if t.get(after) == Some(&')') { after } else { after - 1 };
            counts.push(arguments(&t[open + 1..shut]));
            closes.push(shut);
        }
        let Some(&present) = counts.first() else { continue };
        if present >= REGISTERS || counts.iter().any(|&c| c != present) {
            continue;
        }
        let (mut run, mut moved, mut added) = (vec![], false, vec![]);
        for k in present..REGISTERS {
            let Some((p, _)) = here[0].held[k] else { break };
            if p >= params.len() || here.iter().any(|c| c.held[k].map(|h| h.0) != Some(p)) {
                break;
            }
            let passed = &params[p].1;
            // a parameter the body writes before the call is no longer the entry's value
            let written = re(&format!(r"(?:(?<![\w.>])\b{passed}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{passed}\b|\b{passed}\s*(?:\+\+|--))"));
            if !written.find_all(body).is_empty() {
                break;
            }
            run.push(p);
            moved |= here.iter().all(|c| c.held[k].is_some_and(|h| h.1));
            if moved {
                added.push(run.clone());
            }
        }
        if !added.is_empty() {
            offers.push(Offer { callee: callee.clone(), closes, present, added });
        }
    }
    let build = |chosen: &[(&Offer, &Vec<usize>)], widen: bool| -> Option<Text> {
        let mut edits: Vec<Edit> = vec![];
        let mut passed: Vec<usize> = vec![];
        for (offer, run) in chosen {
            let list = run.iter().map(|&p| params[p].1.as_str()).collect::<Vec<_>>().join(", ");
            let list = if offer.present > 0 { format!(", {list}") } else { list };
            edits.extend(offer.closes.iter().map(|&k| (k, k, cs(&list))));
            let word = s(&escape(&cs(&offer.callee)));
            let prototype = re_m(&format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t*]+)+{word}[ \t]*\(([^()]*)\)[ \t]*;"));
            for hit in prototype.find_all(&t[..part.opening]) {
                let (a, b) = span(&hit, 1);
                let inner = s(group(t, &hit, 1));
                let inner = inner.trim();
                if inner.is_empty() || inner.contains("...") {
                    continue;
                }
                let words = vec!["s32"; run.len()].join(", ");
                if inner == "void" && offer.present == 0 {
                    edits.push((a, b, cs(&words)));
                } else if arguments(&cs(inner)) == offer.present {
                    edits.push((b, b, cs(&format!(", {words}"))));
                }
            }
            passed.extend(run.iter().copied());
        }
        passed.sort_unstable();
        passed.dedup();
        if widen {
            let wide: Vec<Edit> =
                passed.iter().filter_map(|&p| widened(&params[p].0).map(|w| (params[p].2 .0, params[p].2 .1, cs(w)))).collect();
            if wide.is_empty() {
                return None;
            }
            edits.extend(wide);
        }
        Some(edit(source, &edits))
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut offer_child = |chosen: &[(&Offer, &Vec<usize>)]| {
        for widen in [true, false] {
            if let Some(child) = build(chosen, widen) {
                if !out.iter().any(|(_, c)| c == &child) {
                    out.push((cs(FAMILY), child));
                }
            }
        }
    };
    if offers.len() > 1 {
        let all: Vec<(&Offer, &Vec<usize>)> = offers.iter().map(|o| (o, &o.added[0])).collect();
        offer_child(&all);
    }
    for offer in &offers {
        for run in &offer.added {
            offer_child(&[(offer, run)]);
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_moved_param_argument.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "\tthumb_func_start f\nf:\n\tpush {r4, r5, lr}\n\tadds r4, r0, #0x0\n\tadds r0, r1, #0x0\n\tmovs r5, #0x00\n\tstrb r0, [r4, #0x00]\n\tbl g\n\tstr r0, [r4, #0x04]\n\tpop {r4, r5}\n\tpop {r0}\n\tbx r0\n";

    #[test]
    fn passes_the_moved_parameter_and_widens_it_together() {
        let src = "s32 g();\n\nvoid f(void *arg0, s8 arg1) {\n    *(s8 *)arg0 = arg1;\n    *(s32 *)((s8 *)arg0 + 4) = g();\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs(ASM));
        let passed = src.replace("= g();", "= g(arg1);");
        assert_eq!(s(&out[0].1), passed.replace("s8 arg1)", "s32 arg1)"));
        assert_eq!(s(&out[1].1), passed);
        // r1 was only left alone: passing it too is offered after
        assert_eq!(s(&out[2].1), src.replace("= g();", "= g(arg1, arg1);").replace("s8 arg1)", "s32 arg1)"));
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn extends_a_prototype_and_follows_a_saved_copy() {
        let asm = "f:\n\tpush {r4, r5, lr}\n\tadds r4, r0, #0\n\tadds r5, r1, #0\n\tbl g\n\tadds r0, r4, #0\n\tadds r1, r5, #0\n\tbl h\n\tbx lr\n";
        let src = "void h(void *);\n\nvoid f(void *a, s32 b) {\n    g();\n    h(a);\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        assert_eq!(out.len(), 1);
        assert_eq!(s(&out[0].1), src.replace("void h(void *);", "void h(void *, s32);").replace("h(a);", "h(a, b);"));
    }

    #[test]
    fn needs_a_move_and_every_call_on_the_entry_path() {
        let untouched = "f:\n\tpush {lr}\n\tbl g\n\tbx lr\n";
        assert!(variants(&cs("void f(s32 a) {\n    g();\n}\n"), &cs("f"), &cs(untouched)).is_empty());
        let later = "f:\n\tadds r0, r1, #0\n\tbl g\n_L:\n\tbl g\n\tbx lr\n";
        assert!(variants(&cs("void f(s32 a, s32 b) {\n    g();\n}\n"), &cs("f"), &cs(later)).is_empty());
        let overwritten = "f:\n\tadds r0, r1, #0\n\tadds r0, #4\n\tbl g\n\tbx lr\n";
        assert!(variants(&cs("void f(s32 a, s32 b) {\n    g();\n}\n"), &cs("f"), &cs(overwritten)).is_empty());
    }
}
