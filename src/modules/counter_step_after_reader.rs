//! counter_step_after_reader.py: a counter stepped before the call that reads it, where the target passes the value it had
//! before the step. `variants(source, name, asm)` answers `None` (`ni`) only where `counter_companion_repairs` or
//! `m2c_join_ladder` hand back.
use super::counter_companion_repairs::variants as companions;
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{calls, edit, integer, split_args, view, IDENT};
use super::m2c_join_ladder::variants as join_ladders;
use super::pattern_repairs::{group, lstrip, re, re_m, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "counter_step_after_reader";
const COMBINED: &str = "counter_step_after_reader_companion";
const CHAIN: &str = "m2c_goto_arm_chain";
const NO_WRITE: [&str; 12] = ["s", "b", "j", "mtc", "ctc", "mult", "div", "nop", "c.", "break", "teq", "trunc"];

fn step_pattern() -> String {
    let num = r"(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";
    format!(r"(?<![\w.>])(?:({IDENT})\s*\+=\s*({num})|({IDENT})\s*=\s*\3\s*\+\s*({num})|({IDENT})\s*\+\+)\s*;")
}

type Insn = (String, Vec<String>);

fn instructions(asm: &[char]) -> Vec<Insn> {
    let insn = re(r"^\s*(?:/\*[^*\n]*\*/\s*)?([a-z][\w.]*)\s*([^\n#/]*)");
    let mut found = vec![];
    for line in super::csource::splitlines(asm) {
        if let Some(hit) = insn.match_at(line, 0) {
            let op: String = group(line, &hit, 1).iter().collect();
            if op == "glabel" || op == "endlabel" {
                continue;
            }
            let args: Vec<String> = group(line, &hit, 2)
                .split(|&c| c == ',')
                .map(|p| strip(p))
                .filter(|p| !p.is_empty())
                .map(|p| p.iter().collect())
                .collect();
            found.push((op, args));
        }
    }
    found
}

fn writes(op: &str, args: &[String], register: &str) -> bool {
    let stores = ["sb", "sh", "sw", "sd", "swl", "swr", "swc1", "sdc1"].contains(&op);
    if stores || args.is_empty() || args[0] != register {
        return false;
    }
    ["sll", "sra", "srl", "slt", "sub", "seb", "seh"].iter().any(|p| op.starts_with(p))
        || !NO_WRITE.iter().any(|p| op.starts_with(p))
}

/// `int(text, 0)` as far as an assembler operand can spell it; `None` where Python raises `ValueError`.
fn int_literal(text: &str) -> Option<i128> {
    let (neg, rest) = match text.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let lower = rest.to_ascii_lowercase();
    let value = if let Some(h) = lower.strip_prefix("0x") {
        i128::from_str_radix(h, 16).ok()?
    } else if let Some(o) = lower.strip_prefix("0o") {
        i128::from_str_radix(o, 8).ok()?
    } else if let Some(b) = lower.strip_prefix("0b") {
        i128::from_str_radix(b, 2).ok()?
    } else {
        if lower.len() > 1 && lower.starts_with('0') && lower.chars().any(|c| c != '0') {
            return None;
        }
        if !lower.chars().all(|c| c.is_ascii_digit()) || lower.is_empty() {
            return None;
        }
        lower.parse::<i128>().ok()?
    };
    Some(if neg { -value } else { value })
}

fn copied_before_step(insns: &[Insn], callee: &str, argument: usize, step: Option<i128>) -> bool {
    let wanted = format!("$a{argument}");
    for (at, (op, args)) in insns.iter().enumerate() {
        if op != "addiu" || args.len() != 3 || args[0] != args[1] {
            continue;
        }
        match (int_literal(&args[2]), step) {
            (Some(v), Some(s)) if v == s => {}
            _ => continue,
        }
        let register = &args[0];
        let mut copied = false;
        for (before_op, before) in insns[at.saturating_sub(8)..at].iter().rev() {
            if ["move", "addu", "daddu", "or"].contains(&before_op.as_str())
                && before.len() >= 2
                && before[0] == wanted
                && before[1] == *register
                && (before.len() == 2 || (before.len() == 3 && before[2] == "$zero"))
            {
                copied = true;
                break;
            }
            if before_op.starts_with("jal") || writes(before_op, before, register) || writes(before_op, before, &wanted) {
                break;
            }
        }
        if !copied {
            continue;
        }
        let hi = (at + 24).min(insns.len());
        for later in (at + 1)..hi {
            let (after_op, after) = &insns[later];
            if after_op == "jal" {
                let slot = insns.get(later + 1);
                if after.first().map(|s| s.as_str()) == Some(callee) && !slot.map_or(false, |(o, a)| writes(o, a, &wanted)) {
                    return true;
                }
                break;
            }
            if writes(after_op, after, &wanted) {
                break;
            }
        }
    }
    false
}

struct Step {
    start: usize,
    end: usize,
    name: Text,
    amount: Option<i128>,
}

fn run_before(clean: &[char], opening: usize, position: usize) -> Vec<Step> {
    let mut steps = vec![];
    let mut end = position;
    let pat = step_pattern();
    loop {
        let text = rstrip(slice(clean, opening, end));
        let upto = text.len().saturating_sub(1);
        let a = rfind_char(text, ';', upto);
        let b = rfind_char(text, '{', text.len());
        let c = rfind_char(text, '}', text.len());
        let start = (a.max(b).max(c) + 1) as usize;
        let rest = slice_from(text, start);
        let Some(hit) = fullmatch(&[&cs(&pat)], 0, strip(rest)) else {
            steps.reverse();
            return steps;
        };
        let stripped = strip(rest);
        let g = |k: usize| group(stripped, &hit, k);
        let has = |k: usize| hit[2 * k].is_some();
        let begin = opening + start + (rest.len() - lstrip(rest).len());
        let name = if has(1) { g(1) } else if has(3) { g(3) } else { g(5) }.to_vec();
        let k = if has(2) { Some(g(2)) } else if has(4) { Some(g(4)) } else { None };
        let amount = match k {
            Some(k) => integer(k),
            None => integer(&cs("1")),
        };
        steps.push(Step { start: begin, end: opening + text.len(), name, amount });
        end = opening + start;
    }
}

fn is_local(clean: &[char], opening: usize, end: usize, name: &[char]) -> bool {
    let region = slice(clean, opening, end);
    let n = escape(name).iter().collect::<String>();
    re_m(&format!(r"^[ \t]*[A-Za-z_][\w ]*?[ \t*]+{n}[ \t]*;")).search(region, 0).is_some()
        && re(&format!(r"(?<!&)&\s*{n}\b")).search(region, 0).is_none()
}

fn py_slice(t: &[char], a: isize, b: isize) -> &[char] {
    let n = t.len() as isize;
    let fix = |x: isize| if x < 0 { (x + n).max(0) } else { x.min(n) } as usize;
    let (a, b) = (fix(a), fix(b));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let insns = instructions(asm);
    let mut result: Vec<(String, Text)> = vec![];
    let body = part.body();
    let mut callees: Vec<Text> = vec![];
    for m in re(&format!(r"(?<![\w.>])({IDENT})\s*\(")).find_all(body) {
        let c = group(body, &m, 1).to_vec();
        if !callees.contains(&c) {
            callees.push(c);
        }
    }
    for callee in callees {
        let callee_s: String = callee.iter().collect();
        if ["if", "while", "for", "switch", "sizeof", "return"].contains(&callee_s.as_str()) {
            continue;
        }
        let statement = re(&format!(r"(?:{IDENT}\s*=\s*)?{callee_s}\s*$"));
        for (start, end) in calls(&part, &callee) {
            let head = (rfind_char(clean, ';', start).max(rfind_char(clean, '{', start)).max(rfind_char(clean, '}', start)) + 1) as isize;
            let paren = rfind_char(clean, '(', start);
            let lead = py_slice(clean, head, paren);
            let tail = re(r"\s*\)\s*;").match_at(slice_from(clean, end), 0);
            let Some(tail) = tail else { continue };
            if statement.match_at(strip(lead), 0).is_none() {
                continue;
            }
            let first = head as usize + lead.len() - lstrip(lead).len();
            let steps = run_before(clean, part.opening + 1, first);
            let mut names: Vec<&Text> = steps.iter().map(|s| &s.name).collect();
            let total = names.len();
            names.sort();
            names.dedup();
            if steps.is_empty() || names.len() != total {
                continue;
            }
            let inside = slice(clean, start, end);
            let arguments: Vec<Text> = split_args(inside).iter().map(|&(a, b)| strip(slice(inside, a, b)).to_vec()).collect();
            let mut read: Vec<(usize, usize)> = vec![];
            for (index, text) in arguments.iter().take(4).enumerate() {
                for (si, step) in steps.iter().enumerate() {
                    let n = escape(&step.name).iter().collect::<String>();
                    if fullmatch(&[&cs(&format!(r"(?:\(\s*\w+\s*\)\s*)?{n}"))], 0, text).is_some() {
                        read.push((index, si));
                    }
                }
            }
            if read.is_empty() {
                continue;
            }
            let mut joined = inside.to_vec();
            joined.extend_from_slice(lead);
            let mut skip = false;
            for (si, step) in steps.iter().enumerate() {
                let n = escape(&step.name).iter().collect::<String>();
                let count = re(&format!(r"\b{n}\b")).find_all(&joined).len();
                if count != read.iter().filter(|&&(_, s)| s == si).count() {
                    skip = true;
                    break;
                }
            }
            if skip || !steps.iter().all(|s| is_local(clean, part.opening, part.end, &s.name)) {
                continue;
            }
            if !read.iter().all(|&(index, si)| copied_before_step(&insns, &callee_s, index, steps[si].amount)) {
                continue;
            }
            let stop = end + tail[1].unwrap();
            let line = (rfind_char(source, '\n', first) + 1) as usize;
            let indent_raw = slice(source, line, first);
            let indent: Text = if strip(indent_raw).is_empty() { indent_raw.to_vec() } else { vec![] };
            let mut moved: Text = vec![];
            for s in &steps {
                moved.push('\n');
                moved.extend_from_slice(&indent);
                moved.extend_from_slice(slice(source, s.start, s.end));
            }
            let mut edits: Vec<Edit> = vec![(stop, stop, moved)];
            for s in &steps {
                let (a, b) = (s.start, s.end);
                let line = (rfind_char(source, '\n', a) + 1) as usize;
                if strip(slice(source, line, a)).is_empty() && source.get(b) == Some(&'\n') {
                    edits.push((line, b + 1, vec![]));
                } else {
                    edits.push((a, b, vec![]));
                }
            }
            let child = edit(source, &edits);
            let key = (FAMILY.to_string(), child.clone());
            if !result.contains(&key) {
                result.push(key);
                for (_, combined) in companions(&child, name)?.into_iter().take(1) {
                    let rejoined: Vec<Text> = join_ladders(&combined, name, &[])?.into_iter().filter(|(f, _)| f == CHAIN).map(|(_, t)| t).collect();
                    result.push((COMBINED.to_string(), rejoined.into_iter().next().unwrap_or(combined)));
                }
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_step_after_reader.variants" => Some(match variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
