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
const LIKELY: [&str; 10] = ["beql", "bnel", "beqzl", "bnezl", "bgezl", "bgtzl", "blezl", "bltzl", "bc1fl", "bc1tl"];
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

/// Two branch-likely delay slots that load one constant into `$v0`: reorg kept a copy of the load in each instead of
/// hoisting it once before the branches, which it does when `$v0` is free past them.
fn constant_in_two_likely_slots(items: &[Item]) -> bool {
    let load = re(r"^\$v0\s*,\s*(?:\$(?:zero|0)\s*,\s*)?-?(?:0x[0-9A-Fa-f]+|\d+)$");
    let mut seen: Vec<&Item> = vec![];
    for pair in items.windows(2) {
        if !LIKELY.contains(&pair[0].0.as_str()) {
            continue;
        }
        let slot = &pair[1];
        if ["li", "addiu"].contains(&slot.0.as_str()) && load.match_at(&cs(&slot.1), 0).is_some() {
            if seen.contains(&slot) {
                return true;
            }
            seen.push(slot);
        }
    }
    false
}

/// `live_at_exit(asm)`.
pub fn live_at_exit(asm: &[char]) -> bool {
    let items = items(asm);
    if items.len() < 3 {
        return false;
    }
    if constant_in_two_likely_slots(&items) {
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

    fn offered(asm: &str) -> usize {
        variants(&cs("void step(int x) {\n    other(x);\n}\n"), &cs("step"), &cs(asm), &cs("")).len()
    }

    #[test]
    fn one_constant_in_two_likely_delay_slots() {
        let twice = "slti $v0, $v1, 3\nbeql $v0, $zero, .La\naddiu $v0, $zero, 0x3\nbgtzl $v1, .Lb\naddiu $v0, $zero, 0x3\njr $ra\nnop\n";
        assert_eq!(offered(twice), 1);
        assert_eq!(offered(&twice.replacen("addiu $v0, $zero, 0x3", "addiu $v0, $zero, 0x4", 1)), 0);
        assert_eq!(offered(&twice.replace("bgtzl", "bgtz")), 0);
        assert_eq!(offered(&twice.replace("addiu $v0, $zero, 0x3", "addiu $v0, $v1, 0x3")), 0);
    }
}
