//! A callee matched as `void f(void)` ignores its argument, so m2c drops it at every call: `f();`. A teardown function of
//! seventeen such calls loads `$a0` before each `jal` with a value nothing in the draft reads. This pairs the calls in the
//! C with the target's `jal`s in order, reads what reaches `$a0` (a word of the first parameter's record, a global, a
//! cursor stepped through the record in a counted loop) and writes all of them, with the prototype, in one child: any
//! one alone does not compile against the prototype. A rule cannot say this: each call's text is computed from the
//! target's code.
use super::integer_repair_support::{calls, edit, view};
use super::pattern_repairs::{re, slice};
use super::{cs, escape, RustRepairMeta};
use std::collections::HashMap;

type Text = Vec<char>;

pub const FAMILY: &str = "void_callee_loaded_argument";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 175,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

#[derive(Clone, Debug, PartialEq)]
enum Val {
    /// The first parameter's value plus a constant.
    Arg(i64),
    High(String),
    /// The word at this offset of the first parameter's record.
    Field(i64),
    Global(String),
    Unknown,
}

/// What one `jal` passes: the value in `$a0`, and the bytes its base register advances per turn of the loop around it.
#[derive(Clone, Debug)]
struct Passed {
    value: Val,
    stride: i64,
}

struct Ins {
    op: String,
    args: Vec<String>,
    label: Option<String>,
}

fn instructions(asm: &str) -> Vec<Ins> {
    let mut out = vec![];
    let mut label = None;
    for raw in asm.lines() {
        let mut line = raw.to_string();
        while let Some(a) = line.find("/*") {
            let Some(b) = line[a..].find("*/") else { break };
            line.replace_range(a..a + b + 2, " ");
        }
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some(name) = line.strip_suffix(':') {
            label = Some(name.to_string());
            continue;
        }
        let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let real = !op.is_empty() && op.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.');
        if !real || op.starts_with('.') || matches!(op, "glabel" | "endlabel" | "nonmatching" | "dlabel" | "jlabel" | "alabel") {
            continue;
        }
        let args = rest.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
        out.push(Ins { op: op.to_string(), args, label: label.take() });
    }
    out
}

fn immediate(text: &str) -> Option<i64> {
    let (sign, t) = match text.strip_prefix('-') {
        Some(t) => (-1, t),
        None => (1, text),
    };
    let v = match t.strip_prefix("0x") {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse().ok()?,
    };
    Some(sign * v)
}

fn writes_first(op: &str) -> bool {
    !(op.starts_with('b') && op != "break")
        && !matches!(
            op,
            "sb" | "sh" | "sw" | "sd" | "swl" | "swr" | "swc1" | "sdc1" | "j" | "jr" | "jal" | "jalr" | "nop" | "mult" | "multu" | "mtc1"
        )
}

fn step(i: &Ins, regs: &mut HashMap<String, Val>) {
    if !writes_first(&i.op) || i.args.is_empty() || i.args[0] == "$zero" {
        return;
    }
    let get = |r: &str, regs: &HashMap<String, Val>| regs.get(r).cloned().unwrap_or(Val::Unknown);
    let a: Vec<&str> = i.args.iter().map(String::as_str).collect();
    let value = match (i.op.as_str(), a.as_slice()) {
        ("move", [_, s]) => get(s, regs),
        ("addu" | "or" | "daddu", [_, s, "$zero"]) => get(s, regs),
        ("addu" | "or" | "daddu", [_, "$zero", s]) => get(s, regs),
        ("addiu", [_, s, n]) => match (get(s, regs), immediate(n)) {
            (Val::Arg(o), Some(n)) => Val::Arg(o + n),
            _ => Val::Unknown,
        },
        ("lui", [_, s]) => s.strip_prefix("%hi(").and_then(|s| s.strip_suffix(')')).map_or(Val::Unknown, |s| Val::High(s.into())),
        ("lw", [_, m]) => {
            let split = m.strip_suffix(')').and_then(|m| m.rsplit_once('('));
            match split {
                Some((off, base)) => match off.strip_prefix("%lo(").and_then(|s| s.strip_suffix(')')) {
                    Some(sym) if get(base, regs) == Val::High(sym.into()) => Val::Global(sym.into()),
                    Some(_) => Val::Unknown,
                    None => match (get(base, regs), immediate(off)) {
                        (Val::Arg(o), Some(n)) => Val::Field(o + n),
                        _ => Val::Unknown,
                    },
                },
                None => Val::Unknown,
            }
        }
        _ => Val::Unknown,
    };
    regs.insert(a[0].to_string(), value);
}

/// Every `jal` of each callee, in text order, with what it passes.
fn passes(asm: &str) -> HashMap<String, Vec<Passed>> {
    let code = instructions(asm);
    // Loops: a branch back to a label above it.
    let mut loops = vec![];
    for (at, i) in code.iter().enumerate() {
        if i.op.starts_with('b') {
            if let Some(to) = i.args.last() {
                if let Some(top) = code[..at].iter().position(|x| x.label.as_deref() == Some(to.as_str())) {
                    loops.push((top, at + 1));
                }
            }
        }
    }
    let mut regs = HashMap::from([("$a0".to_string(), Val::Arg(0))]);
    let mut out: HashMap<String, Vec<Passed>> = HashMap::new();
    let mut loaded_from: Option<String> = None;
    let mut at = 0;
    while at < code.len() {
        let i = &code[at];
        let call = matches!(i.op.as_str(), "jal" | "jalr");
        let now: Vec<usize> = if call { (at + 1..code.len().min(at + 2)).collect() } else { vec![at] };
        for &n in &now {
            let x = &code[n];
            if x.args.first().map(String::as_str) == Some("$a0") && writes_first(&x.op) {
                loaded_from = x.args.get(1).and_then(|m| m.strip_suffix(')')).and_then(|m| m.rsplit_once('(')).map(|p| p.1.to_string());
            }
            step(x, &mut regs);
        }
        if call {
            if i.op == "jal" {
                let stride = loops
                    .iter()
                    .find(|(top, end)| *top <= at && at <= *end)
                    .and_then(|&(top, end)| {
                        let base = loaded_from.as_deref()?;
                        code[top..=end.min(code.len() - 1)].iter().find_map(|x| match x.args.as_slice() {
                            [d, s, n] if x.op == "addiu" && d == base && s == base => immediate(n),
                            _ => None,
                        })
                    })
                    .unwrap_or(0);
                if let Some(callee) = i.args.first() {
                    let value = regs.get("$a0").cloned().unwrap_or(Val::Unknown);
                    out.entry(callee.clone()).or_default().push(Passed { value, stride });
                }
            }
            let clobbered = ["$at", "$v0", "$v1", "$a0", "$a1", "$a2", "$a3", "$ra"];
            for r in clobbered.iter().map(|r| r.to_string()).chain((0..10).map(|n| format!("$t{n}"))) {
                regs.insert(r, Val::Unknown);
            }
            loaded_from = None;
            at += 2;
        } else {
            at += 1;
        }
    }
    out
}

fn line_span(text: &[char], at: usize) -> (usize, usize) {
    let start = text[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let end = text[at..].iter().position(|&c| c == '\n').map_or(text.len(), |p| at + p + 1);
    (start, end)
}

fn hex(n: i64) -> String {
    if n < 0 { format!("-0x{:X}", -n) } else { format!("0x{n:X}") }
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let asm: String = asm.iter().collect();
    let targets = passes(&asm);
    if targets.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let signature = re(&format!(r"\b{}\s*\(\s*[^(){{}};,]*?\b([A-Za-z_]\w*)\s*[,)]", escape(name).iter().collect::<String>()));
    let parameter: Option<Text> = signature
        .search(slice(clean, 0, part.opening), 0)
        .map(|m| slice(clean, m[2].unwrap(), m[3].unwrap()).to_vec())
        .filter(|p| p.iter().collect::<String>() != "void");
    let body = slice(clean, part.opening + 1, part.end.saturating_sub(1));
    let base = part.opening + 1;

    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut externs: Vec<String> = vec![];
    let mut callees: Vec<&String> = targets.keys().collect();
    callees.sort();
    for callee in callees {
        let passed = &targets[callee];
        let word: String = escape(&cs(callee)).iter().collect();
        let prototype = re(&format!(r"\bvoid\s+{word}\s*\(\s*(void)\s*\)\s*;"));
        let Some(declared) = prototype.search(slice(clean, 0, part.opening), 0) else { continue };
        let sites = calls(&part, &cs(callee));
        let mentions = re(&format!(r"\b{word}\b")).find_all(body).len();
        if sites.len() != passed.len() || mentions != sites.len() || sites.iter().any(|&(a, b)| clean[a..b].iter().any(|c| !c.is_whitespace())) {
            continue;
        }
        if passed.iter().all(|p| !matches!(p.value, Val::Field(_) | Val::Global(_))) {
            continue;
        }
        let mut mine: Vec<(usize, usize, Text)> = vec![];
        let mut mine_externs = vec![];
        let mut mine_zeroed = vec![];
        let complete = sites.iter().zip(passed).all(|(&(open, close), p)| {
            let text = match (&p.value, &parameter) {
                (Val::Field(offset), Some(param)) => {
                    let param: String = param.iter().collect();
                    if p.stride == 0 {
                        format!("*(void **)((char *){param} + {})", hex(*offset))
                    } else {
                        // The counted loop m2c wrote around the call, its counter the element's index.
                        let shape = re(&format!(
                            r"\bdo\s*\{{\s*(?:([A-Za-z_]\w*)\s*\+=\s*1\s*;\s*{word}\s*\(\s*\)\s*;|{word}\s*\(\s*\)\s*;\s*([A-Za-z_]\w*)\s*\+=\s*1\s*;)\s*\}}\s*while\s*\(\s*([A-Za-z_]\w*)\s*<\s*(\w+)\s*\)\s*;"
                        ));
                        let hit = shape.find_all(body).into_iter().find(|m| base + m[0].unwrap() < open && open < base + m[1].unwrap());
                        let Some(m) = hit else { return false };
                        let group = |n: usize| match (m[2 * n], m[2 * n + 1]) {
                            (Some(a), Some(b)) => Some(body[a..b].iter().collect::<String>()),
                            _ => None,
                        };
                        let (Some(counter), Some(tested), Some(bound)) = (group(1).or_else(|| group(2)), group(3), group(4)) else {
                            return false;
                        };
                        if counter != tested {
                            return false;
                        }
                        let (start, end) = (base + m[0].unwrap(), base + m[1].unwrap());
                        let line = line_span(source, start).0;
                        let indent: String = source[line..start].iter().take_while(|c| c.is_whitespace()).collect();
                        let loop_text = format!(
                            "for ({counter} = 0; {counter} < {bound}; {counter}++) {{\n{indent}    {callee}(*(void **)((char *){param} + {counter} * {} + {}));\n{indent}}}",
                            p.stride,
                            hex(*offset)
                        );
                        mine.push((start, end, cs(&loop_text)));
                        mine_zeroed.push((start, counter));
                        return true;
                    }
                }
                (Val::Global(symbol), _) => {
                    let known = re(&format!(r"\b{}\b", escape(&cs(symbol)).iter().collect::<String>()));
                    if known.search(slice(clean, 0, part.opening), 0).is_none() {
                        mine_externs.push(format!("extern void *{symbol};\n"));
                        symbol.clone()
                    } else {
                        format!("(void *){symbol}")
                    }
                }
                (Val::Arg(0), Some(param)) => param.iter().collect(),
                _ => return false,
            };
            mine.push((open, close, cs(&text)));
            true
        });
        if !complete {
            continue;
        }
        // The loop's own `V = 0;` above is now the `for`'s.
        for (start, counter) in mine_zeroed {
            let zero = re(&format!(r"(?<![\w.>]){counter}\s*=\s*0\s*;"));
            if let Some(m) = zero.find_all(slice(clean, base, start)).last() {
                let (from, to) = line_span(source, base + m[0].unwrap());
                let alone = clean[from..base + m[0].unwrap()].iter().all(|c| c.is_whitespace())
                    && clean[base + m[1].unwrap()..to].iter().all(|c| c.is_whitespace());
                if alone {
                    mine.push((from, to, vec![]));
                }
            }
        }
        mine.push((declared[2].unwrap(), declared[3].unwrap(), cs("void *")));
        edits.extend(mine);
        externs.extend(mine_externs);
    }
    if edits.is_empty() {
        return vec![];
    }
    externs.sort();
    externs.dedup();
    if !externs.is_empty() {
        let start = line_span(source, part.opening).0;
        edits.push((start, start, cs(&externs.concat())));
    }
    edits.sort();
    edits.dedup();
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_callee_loaded_argument.variants" => {
            let asm = a.get(2).map_or(vec![], |x| if *x == "none" { vec![] } else { text(x) });
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n addu $s2, $a0, $zero\n lui $v0, %hi(D_8)\n lw $a0, %lo(D_8)($v0)\n jal g\n  addu $s0, $zero, $zero\n addu $s1, $s2, $zero\n.L1:\n lw $a0, 0x7C($s1)\n addiu $s1, $s1, 0x4\n jal g\n  addiu $s0, $s0, 0x1\n slti $v0, $s0, 0x4\n bnez $v0, .L1\n  nop\n lw $a0, 0xDC($s2)\n jal g\n  nop\n jal h\n  addu $a0, $s2, $zero\n jr $ra\n  nop\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn restores_every_argument_and_the_prototype_in_one_child() {
        let src = "void g(void);\nvoid h(void *);\nvoid f(void *arg0) {\n    s32 i;\n\n    g();\n    i = 0;\n    do {\n        i += 1;\n        g();\n    } while (i < 4);\n    g();\n    h(arg0);\n}\n";
        let out = run(src, ASM);
        assert_eq!(out.len(), 1);
        let want = "void g(void *);\nvoid h(void *);\nextern void *D_8;\nvoid f(void *arg0) {\n    s32 i;\n\n    g(D_8);\n    for (i = 0; i < 4; i++) {\n        g(*(void **)((char *)arg0 + i * 4 + 0x7C));\n    }\n    g(*(void **)((char *)arg0 + 0xDC));\n    h(arg0);\n}\n";
        assert_eq!(out[0], want);
    }

    #[test]
    fn leaves_a_callee_alone_when_a_call_has_no_known_value_or_the_counts_differ() {
        let src = "void g(void);\nvoid f(void *arg0) {\n    g();\n    g();\n}\n";
        assert!(run(src, ASM).is_empty());
        assert!(run(src, "jal g\n nop\n jal g\n nop\n").is_empty());
    }
}
