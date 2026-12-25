//! m2c's `void` function with bare `return;`s whose target sets `$v0` to a constant on every way into the epilogue:
//! the function returns those constants. Each `return;` takes the constant of one edge, in address order.
//!
//! ```text
//! void f(s32 a) {                s32 f(s32 a) {
//!     if (a) { x = 0; return; }      if (a) { x = 0; return 1; }
//!     y = 0;                         y = 0;
//! }                                  return 0;
//!                                }
//! ```
//!
//! An N64 function of this shape kept six returns, three set beside the jump, one inherited from the `beqz $v0`
//! that reached its arm: no rule can pair the n-th `return;` with the n-th edge. Refused when any edge's `$v0` is not
//! a known constant (then the function may really be `void`), or the returns don't count up to the edges. One child.

use super::csource::{find, rfind_char};
use super::integer_repair_support::{edit, view};
use super::nonvoid_no_return::{items, Item};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_returns_constants",
    families: &["void_returns_constants"],
    needs: &["source", "name", "asm", "header"],
    order: 66,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "void_returns_constants";

fn parts(args: &str) -> Vec<&str> {
    args.split(',').map(str::trim).collect()
}

fn is_branch(op: &str) -> bool {
    op.starts_with('b') && op != "break"
}

fn unconditional(op: &str) -> bool {
    matches!(op, "j" | "b" | "jr")
}

fn likely(op: &str) -> bool {
    is_branch(op) && op.ends_with('l') && !matches!(op, "bal" | "bgezal" | "bltzal")
}

/// The constant `op args` leaves in `$v0`: `None` when it does not write `$v0`, `Some(None)` when what it writes is unknown.
fn written(op: &str, args: &str) -> Option<Option<i64>> {
    let p = parts(args);
    if p.first() != Some(&"$v0") || is_branch(op) || matches!(op, "sw" | "sh" | "sb" | "sd" | "swl" | "swr" | "mtc1") {
        return None;
    }
    let number = |t: &str| {
        let (sign, digits) = t.strip_prefix('-').map_or((1, t), |d| (-1, d));
        match digits.strip_prefix("0x") {
            Some(hex) => i64::from_str_radix(hex, 16).ok(),
            None => digits.parse::<i64>().ok(),
        }
        .map(|v| sign * v)
    };
    Some(match (op, p.as_slice()) {
        ("addiu" | "ori" | "daddiu", [_, "$zero", k]) => number(k),
        ("li", [_, k]) => number(k),
        ("addu" | "daddu" | "or", [_, "$zero", "$zero"]) => Some(0),
        ("move", [_, "$zero"]) => Some(0),
        _ => None,
    })
}

struct Flow<'a> {
    items: &'a [Item],
}

impl Flow<'_> {
    fn delayed(&self, i: usize) -> bool {
        i > 0 && {
            let op = self.items[i - 1].0.as_str();
            is_branch(op) || matches!(op, "j" | "jr" | "jal" | "jalr")
        }
    }

    /// `$v0` when the branch at `i` is taken: its delay slot, then what led to it.
    fn taken(&self, i: usize, seen: &mut Vec<usize>) -> Option<i64> {
        let (op, args) = &self.items[i];
        if let Some((o, a)) = self.items.get(i + 1) {
            if let Some(v) = written(o, a) {
                return v;
            }
        }
        let p = parts(args);
        if matches!(op.as_str(), "beqz" | "beqzl") && p.first() == Some(&"$v0") {
            return Some(0);
        }
        if matches!(op.as_str(), "beq" | "beql") && p.len() == 3 && p[..2].contains(&"$v0") && p[..2].contains(&"$zero") {
            return Some(0);
        }
        self.before(i, seen)
    }

    /// `$v0` on arriving at item `i`, the same along every way there.
    fn before(&self, i: usize, seen: &mut Vec<usize>) -> Option<i64> {
        let mut at = i;
        while at > 0 {
            at -= 1;
            let (op, args) = &self.items[at];
            if op == "label" {
                return self.label(at, seen);
            }
            if matches!(op.as_str(), "jal" | "jalr") || unconditional(op) {
                return None;
            }
            // a likely branch's delay slot does not run when it falls through
            if self.delayed(at) && likely(&self.items[at - 1].0) {
                continue;
            }
            if let Some(v) = written(op, args) {
                return v;
            }
            if is_branch(op) {
                let p = parts(args);
                if matches!(op.as_str(), "bnez" | "bnezl") && p.first() == Some(&"$v0") {
                    return Some(0);
                }
            }
        }
        None
    }

    fn label(&self, at: usize, seen: &mut Vec<usize>) -> Option<i64> {
        if seen.contains(&at) {
            return None;
        }
        seen.push(at);
        let name = self.items[at].1.as_str();
        let mut values = vec![];
        for (j, (op, args)) in self.items.iter().enumerate() {
            if (is_branch(op) || op == "j") && parts(args).last() == Some(&name) {
                values.push(self.taken(j, seen)?);
            }
        }
        if at >= 2 && !unconditional(&self.items[at - 2].0) {
            values.push(self.before(at, seen)?);
        }
        // a label only a jump table reaches has no edge to read
        let first = *values.first()?;
        values.iter().all(|&v| v == first).then_some(first)
    }
}

/// The constant `$v0` holds on each jump into the epilogue, by address, and on the way that falls into it, if there
/// is one and it is known. An unknown value there is a source that runs off its end (after a loop that never leaves
/// that way), which gets no `return`.
fn edges(asm: &[char]) -> Option<(Vec<i64>, Option<i64>)> {
    let items = items(asm);
    let ret = items.iter().rposition(|(op, args)| op == "jr" && args == "$ra")?;
    let restore = |(op, args): &Item| {
        op == "label" || op == "nop" || (matches!(op.as_str(), "lw" | "ld" | "lwc1" | "ldc1") && args.ends_with("($sp)"))
    };
    let mut start = ret;
    while start > 0 && restore(&items[start - 1]) {
        start -= 1;
    }
    let exits: Vec<&str> = items[start..ret].iter().filter(|(op, _)| op == "label").map(|(_, a)| a.as_str()).collect();
    if exits.is_empty() {
        return None;
    }
    let first_label = start + items[start..ret].iter().position(|(op, _)| op == "label")?;
    let flow = Flow { items: &items };
    let mut out = vec![];
    for (j, (op, args)) in items[..first_label].iter().enumerate() {
        if (is_branch(op) || op == "j") && exits.contains(&parts(args).last()?) {
            out.push(flow.taken(j, &mut vec![])?);
        }
    }
    let falls = first_label >= 2 && !unconditional(&items[first_label - 2].0);
    let fallen = if falls { flow.before(first_label, &mut vec![]) } else { None };
    Some((out, fallen))
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((fstart, _)) = find(source, name) else { return vec![] };
    let top = (rfind_char(source, '\n', fstart) + 1) as usize;
    let nm: String = escape(name).iter().collect();
    let region = rstrip(slice(&part.clean, top, part.opening));
    let Some(head) = re(&format!(r"\bvoid(\s+){nm}\s*\([^()]*\)\s*$")).search(region, 0) else { return vec![] };
    let at = top + head[0].unwrap();
    if re(&format!(r"\bvoid\s+{nm}\s*\(")).search(header, 0).is_some()
        || re(r"\breturn\s*[^;\s]").search(slice(&part.clean, part.opening, part.end), 0).is_some()
    {
        return vec![];
    }
    let returns = finditer(&re(r"\breturn(\s*);"), &part.clean, part.opening, part.end);
    if returns.is_empty() {
        return vec![];
    }
    let Some((mut values, fallen)) = edges(asm) else { return vec![] };
    let closing = rfind_char(&part.clean[..part.end], '}', part.end);
    if closing < 0 {
        return vec![];
    }
    let closing = closing as usize;
    let ends_in_return =
        returns.last().is_some_and(|r| part.clean[r[1].unwrap()..closing].iter().all(|c| c.is_whitespace()));
    let extra = match fallen {
        Some(v) if !ends_in_return && returns.len() == values.len() => Some(v),
        Some(v) if ends_in_return && returns.len() == values.len() + 1 => {
            values.push(v);
            None
        }
        _ if returns.len() == values.len() => None,
        _ => return vec![],
    };
    let mut edits: Vec<Edit> = vec![(at, at + 4, cs("s32"))];
    let proto = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?void(?=\s+{nm}\s*\([^;{{}}]*\)\s*;)"));
    for p in finditer(&proto, slice(&part.clean, 0, top), 0, top) {
        edits.push((p[1].unwrap() - 4, p[1].unwrap(), cs("s32")));
    }
    for (r, v) in returns.iter().zip(&values) {
        let after_word = r[0].unwrap() + "return".len();
        edits.push((after_word, after_word, cs(&format!(" {v}"))));
    }
    if let Some(v) = extra {
        edits.push((closing, closing, cs(&format!("    return {v};\n"))));
    }
    edits.sort_by_key(|e| e.0);
    vec![(FAMILY.to_string(), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "void_returns_constants.variants" => {
            let header = a.get(3).map_or(vec![], |h| opt_text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &opt_text(a[2]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n  beqz $a0, .L1\n  nop\n  sw $zero, 0($a1)\n  j .L9\n  addiu $v0, $zero, 1\n.L1:\n  lw $v0, 0($a1)\n  beqz $v0, .L9\n  nop\n  sw $zero, 4($a1)\n  addu $v0, $zero, $zero\n.L9:\n  lw $ra, 0x10($sp)\n  jr $ra\n  nop\n";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm), &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn each_return_takes_its_edge() {
        let source = "void f(s32 a, s32 *p) {\n    if (a) {\n        *p = 0;\n        return;\n    }\n    if (!*p) {\n        return;\n    }\n    p[1] = 0;\n}\n";
        let out = run(source, ASM);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "s32 f(s32 a, s32 *p) {\n    if (a) {\n        *p = 0;\n        return 1;\n    }\n    if (!*p) {\n        return 0;\n    }\n    p[1] = 0;\n    return 0;\n}\n"
        );
    }

    #[test]
    fn refuses_an_unknown_value_or_a_wrong_count() {
        let source = "void f(s32 a, s32 *p) {\n    if (a) {\n        return;\n    }\n    p[1] = 0;\n}\n";
        assert!(run(source, ASM).is_empty());
        let called = ASM.replace("addiu $v0, $zero, 1", "nop").replace("sw $zero, 0($a1)", "jal g\n  nop");
        assert!(run("void f(void) {\n    return;\n    return;\n}\n", &called).is_empty());
    }
}
