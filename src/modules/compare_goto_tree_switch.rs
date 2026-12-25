//! compare_goto_tree_switch: m2c's binary-searched compare tree for a sparse `switch` whose default is shared by gotos,
//! written back as the `switch`. The tree splits the values with range tests (`t >= K`, `t < K`), tests each constant
//! with `!=`/`==`, and reaches the default from every remaining path: one `if (t != K) { L: ...; goto M; }` whose
//! fall-through is K's arm, bare `goto L;`s elsewhere, and `M:` on another case's arm, which the default runs too and
//! so gets a copy of. The arms go in the order their blocks have in the target, read from each constant's `beq`; the
//! default is last. One N64 function (IDO 5.3 `-O2`), 16 constants: 16689 to 11904 alone, and to 0 with the JSON rules.
//!
//! Not a JSON rule: the constants nest to an unknown depth, and the order of the arms is read from the target's
//! branch addresses.
use super::{cs, RustRepairMeta};
use std::collections::HashMap;

const FAMILY: &str = "compare_goto_tree_switch";
const MIN_CASES: usize = 4;
const MAX_DEPTH: usize = 40;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Debug, Clone)]
enum Item {
    /// a plain statement or a nested construct this module keeps as written
    Text(String),
    Label(String),
    Goto(String),
    If { condition: String, then: Vec<Item>, other: Option<Vec<Item>>, whole: String },
}

/// `code` with comments and the insides of string and character literals blanked, byte for byte.
fn blank(code: &str) -> Vec<u8> {
    let b = code.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        let end = if b[i..].starts_with(b"//") {
            b[i..].iter().position(|&c| c == b'\n').map_or(b.len(), |p| i + p)
        } else if b[i..].starts_with(b"/*") {
            code[i + 2..].find("*/").map_or(b.len(), |p| i + p + 4)
        } else if b[i] == b'"' || b[i] == b'\'' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b[i] {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            (j + 1).min(b.len())
        } else {
            i += 1;
            continue;
        };
        out[i..end].iter_mut().filter(|c| **c != b'\n').for_each(|c| *c = b' ');
        i = end;
    }
    out
}

struct Parser<'a> {
    code: &'a str,
    clean: Vec<u8>,
}

impl Parser<'_> {
    fn space(&self, mut at: usize) -> usize {
        while at < self.clean.len() && self.clean[at].is_ascii_whitespace() {
            at += 1;
        }
        at
    }

    fn word(&self, at: usize, word: &str) -> bool {
        let end = at + word.len();
        self.clean[at.min(self.clean.len())..].starts_with(word.as_bytes())
            && self.clean.get(end).is_none_or(|c| !(c.is_ascii_alphanumeric() || *c == b'_'))
    }

    /// The position after the bracket that closes the one at `at`.
    fn close(&self, at: usize) -> Option<usize> {
        let mut depth = 0i32;
        for (i, &c) in self.clean.iter().enumerate().skip(at) {
            depth += match c {
                b'(' | b'{' | b'[' => 1,
                b')' | b'}' | b']' => -1,
                _ => 0,
            };
            if depth == 0 {
                return Some(i + 1);
            }
        }
        None
    }

    /// The end of the statement that starts at `at`.
    fn statement_end(&self, at: usize, depth: usize) -> Option<usize> {
        if depth > MAX_DEPTH {
            return None;
        }
        if self.clean.get(at) == Some(&b'{') {
            return self.close(at);
        }
        if self.word(at, "if") || self.word(at, "for") || self.word(at, "while") || self.word(at, "switch") {
            let open = self.clean[at..].iter().position(|&c| c == b'(')? + at;
            let mut end = self.statement_end(self.space(self.close(open)?), depth + 1)?;
            if self.word(at, "if") {
                let next = self.space(end);
                if self.word(next, "else") {
                    end = self.statement_end(self.space(next + 4), depth + 1)?;
                }
            }
            return Some(end);
        }
        if self.word(at, "do") {
            let body = self.statement_end(self.space(at + 2), depth + 1)?;
            return self.statement_end(self.space(body), depth + 1);
        }
        let mut i = at;
        while i < self.clean.len() {
            match self.clean[i] {
                b';' => return Some(i + 1),
                b'(' | b'{' | b'[' => i = self.close(i)?,
                b'}' => return None,
                _ => i += 1,
            }
        }
        None
    }

    /// The label at `at` (`name:`), and the position after it.
    fn label(&self, at: usize) -> Option<(String, usize)> {
        let mut end = at;
        while end < self.clean.len() && (self.clean[end].is_ascii_alphanumeric() || self.clean[end] == b'_') {
            end += 1;
        }
        let colon = self.space(end);
        let name = &self.code[at..end];
        (end > at && self.clean.get(colon) == Some(&b':') && !matches!(name, "case" | "default")).then(|| (name.to_string(), colon + 1))
    }

    fn block(&self, from: usize, to: usize, depth: usize) -> Option<Vec<Item>> {
        let mut items = vec![];
        let mut at = self.space(from);
        while at < to {
            if let Some((name, next)) = self.label(at) {
                items.push(Item::Label(name));
                at = self.space(next);
                continue;
            }
            let end = self.statement_end(at, depth)?;
            items.push(self.item(at, end, depth)?);
            at = self.space(end);
        }
        Some(items)
    }

    fn arm(&self, at: usize, end: usize, depth: usize) -> Option<Vec<Item>> {
        if self.clean.get(at) == Some(&b'{') {
            self.block(at + 1, end - 1, depth + 1)
        } else {
            Some(vec![self.item(at, end, depth + 1)?])
        }
    }

    fn item(&self, at: usize, end: usize, depth: usize) -> Option<Item> {
        let text = self.code[at..end].to_string();
        if self.word(at, "goto") {
            return Some(Item::Goto(text[4..].trim_end_matches(';').trim().to_string()));
        }
        if !self.word(at, "if") {
            return Some(Item::Text(text));
        }
        let open = self.clean[at..].iter().position(|&c| c == b'(')? + at;
        let shut = self.close(open)?;
        let start = self.space(shut);
        let then_end = self.statement_end(start, depth + 1)?;
        let then = self.arm(start, then_end, depth)?;
        let next = self.space(then_end);
        let other = if next < end && self.word(next, "else") {
            let start = self.space(next + 4);
            Some(self.arm(start, self.statement_end(start, depth + 1)?, depth)?)
        } else {
            None
        };
        Some(Item::If { condition: self.code[open + 1..shut - 1].trim().to_string(), then, other, whole: text })
    }
}

fn number(text: &str) -> Option<i64> {
    let t = text.trim();
    let (negative, t) = t.strip_prefix('-').map_or((false, t), |r| (true, r.trim()));
    let t = t.trim_end_matches(['u', 'U', 'l', 'L']);
    let value = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => t.parse().ok()?,
    };
    Some(if negative { -value } else { value })
}

/// `t OP K`, outer parentheses dropped.
fn comparison<'a>(text: &'a str, var: &str) -> Option<(&'a str, &'a str, i64)> {
    let mut t = text.trim();
    while t.starts_with('(') && t.ends_with(')') {
        t = t[1..t.len() - 1].trim();
    }
    let rest = t.strip_prefix(var)?.strip_prefix(' ')?;
    let (op, literal) = rest.split_once(' ')?;
    Some((op, literal.trim(), number(literal)?))
}

/// What a condition on `var` says: the constants it singles out (`!=` joined by `&&`, or `==` by `||`), or a range.
enum Test {
    Cases { values: Vec<(i64, String)>, equal: bool },
    Range,
}

fn test(condition: &str, var: &str) -> Option<Test> {
    if let Some((op, literal, value)) = comparison(condition, var) {
        return match op {
            "==" | "!=" => Some(Test::Cases { values: vec![(value, literal.to_string())], equal: op == "==" }),
            "<" | "<=" | ">" | ">=" => Some(Test::Range),
            _ => None,
        };
    }
    for (joint, wanted) in [(" && ", "!="), (" || ", "==")] {
        let values: Option<Vec<_>> = condition
            .split(joint)
            .map(|part| comparison(part, var).filter(|c| c.0 == wanted).map(|c| (c.2, c.1.to_string())))
            .collect();
        if let Some(values) = values.filter(|v| v.len() > 1) {
            return Some(Test::Cases { values, equal: wanted == "==" });
        }
    }
    None
}

#[derive(Default)]
struct Tree {
    cases: Vec<(Vec<(i64, String)>, Vec<Item>)>,
    /// the default's own statements, and the labels that only reach it
    default: Option<Vec<Item>>,
    default_labels: Vec<String>,
    gotos: Vec<String>,
}

fn walk(items: &[Item], var: &str, tree: &mut Tree, depth: usize) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    if let Some(Item::If { condition, then, other, .. }) = items.first() {
        if let Some(found) = test(condition, var) {
            // without an `else`, what follows the `if` is its false side, which holds only when the true side left
            let rest = &items[1..];
            if other.is_some() && !rest.is_empty() {
                return None;
            }
            let other: &[Item] = other.as_deref().unwrap_or(rest);
            match found {
                Test::Range => {
                    walk(then, var, tree, depth + 1)?;
                    walk(other, var, tree, depth + 1)?;
                }
                Test::Cases { values, equal } => {
                    let (arm, more): (&[Item], &[Item]) = if equal { (then, other) } else { (other, then) };
                    if arm.is_empty() {
                        return None;
                    }
                    tree.cases.push((values, arm.to_vec()));
                    walk(more, var, tree, depth + 1)?;
                }
            }
            return Some(());
        }
    }
    // a leaf no test names a value for: the default
    match items {
        [Item::Goto(label)] => tree.gotos.push(label.clone()),
        [] => return None,
        _ => {
            if tree.default.is_some() {
                return None;
            }
            let labels = items.iter().take_while(|i| matches!(i, Item::Label(_))).count();
            tree.default_labels.extend(items[..labels].iter().filter_map(|i| match i {
                Item::Label(l) => Some(l.clone()),
                _ => None,
            }));
            tree.default = Some(items[labels..].to_vec());
        }
    }
    Some(())
}

/// The listing's instructions (mnemonic, operands), and each local label's place among them.
fn listing(asm: &str) -> (Vec<(String, Vec<String>)>, HashMap<String, usize>) {
    let (mut code, mut labels) = (vec![], HashMap::new());
    for line in asm.lines() {
        let line = match line.rfind("*/") {
            Some(at) => &line[at + 2..],
            None => line,
        }
        .trim();
        if let Some(label) = line.strip_suffix(':') {
            labels.insert(label.to_string(), code.len());
        } else if !line.is_empty() && !line.starts_with("glabel") && !line.starts_with('.') {
            let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            code.push((op.to_string(), rest.split(", ").map(|a| a.trim().to_string()).collect()));
        }
    }
    (code, labels)
}

/// Where the block of the case each value is compared for starts: the target of its `beq`, or the instruction after
/// its `bne` when it falls through.
fn places(asm: &str, values: &[i64]) -> HashMap<i64, usize> {
    let (code, labels) = listing(asm);
    let mut held: HashMap<String, i64> = HashMap::new();
    let mut found = HashMap::new();
    // the registers the tree's value is compared in: a `beqz` of any other register says nothing about case 0
    let mut compared: Vec<String> = vec![];
    let mut zeros: Vec<(String, usize)> = vec![];
    let immediate = |text: &str| -> Option<i64> {
        let t = text.trim_start_matches('(').trim_end_matches(')');
        if let Some((value, _)) = t.split_once(" >> ") {
            return number(value).map(|v| v & 0xffff_0000);
        }
        if let Some((value, _)) = t.split_once(" & ") {
            return number(value).map(|v| v & 0xffff);
        }
        number(t)
    };
    for (at, (op, args)) in code.iter().enumerate() {
        let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
        match op.as_str() {
            "beq" | "beql" | "bne" | "bnel" | "beqz" | "beqzl" | "bnez" | "bnezl" => {
                let zero = op.ends_with('z') || op.ends_with("zl");
                let target = labels.get(arg(if zero { 1 } else { 2 }));
                let place = |target: usize| if op.starts_with("beq") { target } else { at + 2 };
                if zero {
                    if let Some(&target) = target {
                        zeros.push((arg(0).to_string(), place(target)));
                    }
                } else if let Some(&target) = target {
                    let of = |r: &str| held.get(r).copied().filter(|v| values.contains(v));
                    for (constant, other) in [(1, 0), (0, 1)] {
                        if let Some(value) = of(arg(constant)) {
                            compared.push(arg(other).to_string());
                            found.entry(value).or_insert_with(|| place(target));
                            break;
                        }
                    }
                }
            }
            "lui" => match immediate(arg(1)) {
                Some(v) => {
                    held.insert(arg(0).to_string(), if arg(1).contains(">>") { v } else { v << 16 });
                }
                None => {
                    held.remove(arg(0));
                }
            },
            "ori" | "addiu" | "li" => {
                let (base, value) = if op == "li" { (Some(0), immediate(arg(1))) } else {
                    let base = if arg(1) == "$zero" { Some(0) } else { held.get(arg(1)).copied() };
                    (base, immediate(arg(2)))
                };
                match (base, value) {
                    (Some(b), Some(v)) => held.insert(arg(0).to_string(), if op == "ori" { b | v } else { b + v }),
                    _ => held.remove(arg(0)),
                };
            }
            "sw" | "sb" | "sh" | "swc1" => {}
            _ => {
                held.remove(arg(0));
            }
        }
    }
    if let Some(&(_, place)) = zeros.iter().find(|z| values.contains(&0) && compared.contains(&z.0)) {
        found.insert(0, place);
    }
    found
}

/// The arm's statements at `indent`, each as written in the draft, re-indented from their own first line.
fn written(items: &[Item], indent: &str) -> String {
    let mut out = String::new();
    for item in items {
        let text = match item {
            Item::Text(t) => t.clone(),
            Item::If { whole, .. } => whole.clone(),
            Item::Label(l) => format!("{l}:"),
            Item::Goto(l) => format!("goto {l};"),
        };
        let lines: Vec<&str> = text.lines().collect();
        // the first line lost its indentation in the cut; the closing brace shows what the rest had
        let cut = lines.iter().skip(1).filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
        for (i, line) in lines.iter().enumerate() {
            let line = if i == 0 { line.trim_start() } else { &line[cut.min(line.len() - line.trim_start().len())..] };
            out.push_str(&format!("{indent}{line}\n"));
        }
    }
    out
}

fn leaves(items: &[Item]) -> bool {
    match items.last() {
        Some(Item::Goto(_)) => true,
        Some(Item::Text(t)) => t.starts_with("return") || t == "continue;",
        _ => false,
    }
}

/// The `switch` for the tree rooted at the `if` `root`, or `None` when it is not one.
fn switch(root: &Item, var: &str, asm: &str, indent: &str) -> Option<String> {
    let mut tree = Tree::default();
    walk(std::slice::from_ref(root), var, &mut tree, 0)?;
    if tree.cases.iter().map(|c| c.0.len()).sum::<usize>() < MIN_CASES {
        return None;
    }
    let mut default = tree.default.take()?;
    if tree.gotos.iter().any(|g| !tree.default_labels.contains(g)) {
        return None;
    }
    let mut join = None;
    if let Some(Item::Goto(label)) = default.last() {
        join = Some(label.clone());
        default.pop();
    }
    if let Some(label) = join {
        // the arm the default jumps into: copied into it, its label dropped
        let arm = tree.cases.iter_mut().find(|c| matches!(c.1.first(), Some(Item::Label(l)) if *l == label))?;
        arm.1.remove(0);
        default.extend(arm.1.clone());
    }
    let nested_label = |items: &[Item]| items.iter().any(|i| matches!(i, Item::Label(_)));
    if nested_label(&default) || tree.cases.iter().any(|c| nested_label(&c.1)) {
        return None;
    }
    let values: Vec<i64> = tree.cases.iter().flat_map(|c| c.0.iter().map(|v| v.0)).collect();
    let mut unique = values.clone();
    unique.sort_unstable();
    unique.dedup();
    if unique.len() != values.len() {
        return None;
    }
    let found = places(asm, &values);
    let inner = format!("{indent}        ");
    // arms that read the same are one arm with several labels
    let mut arms: Vec<(usize, Vec<String>, String, bool)> = vec![];
    for (labels, body) in &tree.cases {
        let text = written(body, &inner);
        let place = labels.iter().filter_map(|l| found.get(&l.0).copied()).min().unwrap_or(usize::MAX);
        let names = labels.iter().map(|l| l.1.clone());
        match arms.iter_mut().find(|a| a.2 == text) {
            Some(arm) => {
                arm.0 = arm.0.min(place);
                arm.1.extend(names);
            }
            None => arms.push((place, names.collect(), text, leaves(body))),
        }
    }
    arms.sort_by_key(|a| a.0);
    let mut out = format!("switch ({var}) {{\n");
    for (_, mut names, text, left) in arms {
        names.sort_by_key(|n| number(n));
        for name in names {
            out.push_str(&format!("{indent}    case {name}:\n"));
        }
        out.push_str(&text);
        if !left {
            out.push_str(&format!("{inner}break;\n"));
        }
    }
    out.push_str(&format!("{indent}    default:\n{}", written(&default, &inner)));
    if !leaves(&default) {
        out.push_str(&format!("{inner}break;\n"));
    }
    out.push_str(&format!("{indent}    }}"));
    Some(out)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Vec<char>)> {
    let code: String = source.iter().collect();
    let asm: String = asm.iter().collect();
    let name: String = name.iter().collect();
    let parser = Parser { code: &code, clean: blank(&code) };
    let clean = String::from_utf8_lossy(&parser.clean).into_owned();
    // the function's body: the brace after `name(...)`
    let body = clean.match_indices(&format!("{name}(")).find_map(|(at, _)| {
        let open = parser.space(parser.close(at + name.len())?);
        (parser.clean.get(open) == Some(&b'{')).then_some(open)
    });
    let Some(open) = body else { return vec![] };
    let Some(end) = parser.close(open) else { return vec![] };
    for (found, _) in clean[open..end].match_indices("if (") {
        let at = open + found;
        // an `else if` belongs to the chain above it
        if clean[..at].trim_end().ends_with("else") {
            continue;
        }
        let head = &clean[at + 4..end];
        let var: String = head.trim_start_matches('(').chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if var.is_empty() || !head.trim_start_matches('(')[var.len()..].starts_with([' ']) {
            continue;
        }
        let Some(stop) = parser.statement_end(at, 0) else { continue };
        // the tree has no code after its arms, and `goto` is what tells it from a plain chain
        if !clean[at..stop].contains("goto ") {
            continue;
        }
        let Some(root) = parser.item(at, stop, 0) else { continue };
        let line = code[..at].rfind('\n').map_or(0, |p| p + 1);
        let indent: String = code[line..at].chars().take_while(|c| c.is_whitespace()).collect();
        if let Some(text) = switch(&root, &var, &asm, &indent) {
            let child = format!("{}{text}{}", &code[..at], &code[stop..]);
            return vec![(FAMILY.to_string(), cs(&child))];
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_goto_tree_switch.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 t) {
    s32 v;
    if (t >= 0x101U) {
        if ((t != 0x200) && (t != 0x300)) {
            goto block_9;
        }
        v = 1;
    } else if (t != 0) {
        if (t != 0x10) {
            if (t != 0x100) {
block_9:
                log(t);
                goto block_10;
            }
            v = 2;
        } else {
            v = 3;
        }
    } else {
block_10:
        v = 4;
    }
    use(v);
}
";

    const ASM: &str = "glabel f
    beqz $t9, .L1
    beqz $v0, .L4
    addiu $at, $zero, 0x10
    beq $v0, $at, .L3
    addiu $at, $zero, 0x100
    beq $v0, $at, .L2
    addiu $at, $zero, 0x200
    beq $v0, $at, .L1
    addiu $at, $zero, 0x300
    beq $v0, $at, .L1
    nop
.L1:
    nop
.L2:
    nop
.L3:
    nop
.L4:
    nop
";

    #[test]
    fn a_goto_compare_tree_becomes_a_switch_in_block_order() {
        let out = variants(&cs(SRC), &cs("f"), &cs(ASM));
        let text: String = out[0].1.iter().collect();
        let want = "    switch (t) {
        case 0x200:
        case 0x300:
            v = 1;
            break;
        case 0x100:
            v = 2;
            break;
        case 0x10:
            v = 3;
            break;
        case 0:
            v = 4;
            break;
        default:
            log(t);
            v = 4;
            break;
        }
    use(v);";
        assert!(text.contains(want), "{text}");
    }

    #[test]
    fn a_plain_if_chain_is_left_alone() {
        let src = "void f(s32 t) {\n    if (t != 1) {\n        g();\n    } else {\n        h();\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f"), &cs(ASM)).is_empty());
    }
}
