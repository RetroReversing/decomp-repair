//! nonvoid_no_return.py: a `void` function whose target keeps `$v0` live at its exit, declared `s32` with no return.
//! Complete for every argument (`asm` and `header` accept `None`, read as empty).
use super::csource::{find, rfind_char, splitlines};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "nonvoid_no_return";

pub const BRANCHES: [&str; 10] = ["beq", "bne", "beqz", "bnez", "bgez", "bgtz", "blez", "bltz", "bc1f", "bc1t"];
const WRITERS: [&str; 26] = [
    "lui", "addiu", "addi", "ori", "addu", "add", "or", "move", "li", "andi", "xori", "slti", "sltiu", "slt", "sltu", "subu", "sub", "sll",
    "srl", "sra", "negu", "nor", "and", "xor", "daddiu", "daddu",
];
const FLOW_EXTRA: [&str; 12] = ["jal", "jalr", "j", "jr", "b", "bal", "beql", "bnel", "beqzl", "bnezl", "bc1fl", "bc1tl"];

fn in_flow(op: &str) -> bool {
    FLOW_EXTRA.contains(&op) || BRANCHES.contains(&op)
}

pub type Item = (String, String);

pub fn items(asm: &[char]) -> Vec<Item> {
    let row = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    let label = re(r"^\s*([.\w$]+):\s*$");
    let mut out = vec![];
    for line in splitlines(asm) {
        let t = strip(line);
        let text: String = t.iter().collect();
        if t.is_empty()
            || ["glabel", "endlabel", ".size", ".type", ".set"].iter().any(|p| text.starts_with(p))
            || (text.starts_with("/*") && text.ends_with("*/"))
        {
            continue;
        }
        if let Some(l) = label.match_at(line, 0) {
            out.push(("label".to_string(), grp(line, &l, 1).unwrap().iter().collect()));
            continue;
        }
        if let Some(h) = row.match_at(line, 0) {
            if !text.starts_with('.') {
                out.push((
                    grp(line, &h, 1).unwrap().iter().collect(),
                    strip(grp(line, &h, 2).unwrap()).iter().collect(),
                ));
            }
        }
    }
    out
}

fn v0_start(args: &str) -> bool {
    let a = cs(args);
    re(r"\$v0\b").match_at(&a, 0).is_some()
}

pub fn writes_v0(op: &str, args: &str) -> bool {
    WRITERS.contains(&op) && v0_start(args)
}

fn reaches_exit(items: &[Item], label: &str) -> bool {
    let Some(at) = items.iter().position(|(op, args)| op == "label" && args == label) else { return false };
    for (op, args) in &items[at + 1..] {
        if op == "label" {
            continue;
        }
        if op == "jr" && args == "$ra" {
            return true;
        }
        if in_flow(op) || (v0_start(args) && !["sw", "sh", "sb", "swc1", "sdc1", "sd"].contains(&op.as_str())) {
            return false;
        }
    }
    false
}

const LIKELY: [&str; 8] = ["beql", "bnel", "beqzl", "bnezl", "bgezl", "bgtzl", "blezl", "bltzl"];

/// Two branch-likely delay slots that load the same constant into `$v0`: with `$v0` live at the exit, the delay-slot pass
/// could not load it once before both branches (1798624372-bb2d, KMC GCC 2.7.2).
fn loaded_twice(items: &[Item]) -> bool {
    let constant = |(op, args): &Item| (op == "addiu" || op == "ori") && args.starts_with("$v0, $zero,") || op == "li" && v0_start(args);
    let slots: Vec<&Item> = items.windows(2).filter(|w| LIKELY.contains(&w[0].0.as_str()) && constant(&w[1])).map(|w| &w[1]).collect();
    slots.iter().enumerate().any(|(i, slot)| slots[i + 1..].contains(slot))
}

/// `live_at_exit(asm)`.
pub fn live_at_exit(asm: &[char]) -> bool {
    let items = items(asm);
    if items.len() < 3 {
        return false;
    }
    if loaded_twice(&items) {
        return true;
    }
    for i in 0..items.len() - 2 {
        let (op, args) = &items[i];
        if !BRANCHES.contains(&op.as_str()) || items[i + 1] != ("nop".to_string(), String::new()) {
            continue;
        }
        let following = &items[i + 2];
        if following.0 == "label" || !writes_v0(&following.0, &following.1) {
            continue;
        }
        let target = args.split(',').last().unwrap().trim_matches(|c: char| crate::scan::py_isspace(c));
        if reaches_exit(&items, target) {
            return true;
        }
    }
    false
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(String, Text)> {
    if !live_at_exit(asm) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let fstart = find(source, name).unwrap().0;
    let top = (rfind_char(source, '\n', fstart) + 1) as usize;
    let nm: String = escape(name).iter().collect();
    let region = rstrip(slice(&part.clean, top, part.opening));
    let Some(head) = re(&format!(r"([^;{{}}]*?)\b{nm}\s*\([^()]*\)\s*$")).search(region, 0) else { return vec![] };
    let result_text = grp(region, &head, 1).unwrap();
    let Some(void) = re(r"\bvoid\s*$").search(result_text, 0) else { return vec![] };
    if fullmatch(&[&cs(r"\s*(?:(?:static|inline|extern)\s+)*")], 0, &result_text[..void[0].unwrap()]).is_none() {
        return vec![];
    }
    if re(&format!(r"\bvoid\s+{nm}\s*\(")).search(header, 0).is_some()
        || re(r"\breturn\s*[^;\s]").search(slice(&part.clean, part.opening, part.end), 0).is_some()
    {
        return vec![];
    }
    let at = top + head[2].unwrap() + void[0].unwrap();
    let mut edits: Vec<Edit> = vec![(at, at + 4, cs("s32"))];
    let before = slice(&part.clean, 0, top + head[2].unwrap());
    let proto = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?void(?=\s+{nm}\s*\([^;{{}}]*\)\s*;)"));
    for p in finditer(&proto, before, 0, before.len()) {
        edits.push((p[1].unwrap() - 4, p[1].unwrap(), cs("s32")));
    }
    let text = edit(source, &edits);
    if text != source { vec![(FAMILY.to_string(), text)] } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "nonvoid_no_return.live_at_exit" => Some(b(live_at_exit(&opt_text(a[0])))),
        "nonvoid_no_return.variants" => {
            let header = a.get(3).map_or(vec![], |h| opt_text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &opt_text(a[2]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: &str = "glabel f\n    slti $v0, $v1, 3\n    beql $v0, $zero, .L1\n     addiu $v0, $zero, 3\n    bgtzl $v1, .L2\n     addiu $v0, $zero, 3\n    jr $ra\n     nop\n";

    #[test]
    fn a_constant_loaded_in_two_likely_slots_is_live_at_the_exit() {
        let src = "void f(s32 a) {\n    g(a);\n}\n";
        let kids = variants(&cs(src), &cs("f"), &cs(TARGET), &[]);
        assert_eq!(kids[0].1.iter().collect::<String>(), "s32 f(s32 a) {\n    g(a);\n}\n");
        // another constant in the second slot, or a branch that always runs its slot, is no sign
        assert!(!live_at_exit(&cs(&TARGET.replacen("$zero, 3", "$zero, 4", 1))));
        assert!(!live_at_exit(&cs(&TARGET.replace("beql", "beq"))));
    }
}
