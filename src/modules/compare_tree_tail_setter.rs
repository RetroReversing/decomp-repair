//! Rust-only repair: m2c's compare tree whose arms only choose a constant for one shared tail, written back as a
//! `switch` over a small `static inline` setter that takes the tail's pointer and the constant.
//!
//! GCC lays a small unsigned `switch` out as `== 1`, `< 1`, `== 2` and merges the arms' common tail, so m2c writes
//! `if (t != 1) { if (t >= 1) { if (t != 2) {} else { v = 4; goto L; } } else { v = 6; goto L; } } else { p = o->m18; v = 5; L: TAIL }`.
//! The draft is another program too: the jumping arms never load `p`, which in the target they all do. In the game each arm
//! called an inline setter, `set(o->m18, 4)`: the argument is loaded before the constant, which is where cross-jumping
//! merges from. The tail copied into the arms without the helper (930) and the helper called from the tree (1110) both miss.
//!
//! The tree is read by running it: each small selector value is walked through the tests, so any shape of tree works, and
//! a value no arm takes must reach an empty leaf. A local the search holds a tested constant in (`k = 1U; if (t >= k)`) is
//! read as the constant. Why no JSON rule: which `case` an arm is comes from evaluating the nested tests.
//!
//! Children: the setter with the constant as `u8` where the draft's local is a byte, else as that local's type; and the
//! tail in every arm.
//!
//! A 40-instruction GBA function (old_agbcc -mthumb-interwork -O2): 745 -> 280, then
//! `byte_mask_bitfield` 0.
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, re, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "compare_tree_tail_setter",
    families: &["compare_tree_tail_setter"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "compare_tree_tail_setter";
/// The largest constant a test may name: every value up to it is walked.
const MOST: i64 = 64;
type Span = (usize, usize);

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(word: &str) -> Option<i64> {
    let word = word.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    }
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// How often `name` stands in `t` as a word.
fn mentions(t: &[char], name: &str) -> usize {
    st(t).split(|c: char| !word(c)).filter(|w| *w == name).count()
}

/// One statement of a block: an `if` (its test, arm and `else`), a label, or anything up to its `;`.
enum Item {
    If { test: Span, then: Span, other: Option<Span>, end: usize },
    Label(String, usize),
    Plain(Span),
}

/// The statement at or after `at` and the position past it; `None` for one this repair doesn't read.
fn item(clean: &[char], mut at: usize, end: usize) -> Option<Option<Item>> {
    while at < end && clean[at].is_whitespace() {
        at += 1;
    }
    if at >= end {
        return Some(None);
    }
    let rest = &clean[at..end];
    if re(r"^if\s*\(").search(rest, 0).is_some() {
        let open = at + rest.iter().position(|&c| c == '(')?;
        let shut = close(clean, open, '(', ')')?;
        let block = |mut i: usize| -> Option<Span> {
            while i < end && clean[i].is_whitespace() {
                i += 1;
            }
            (clean.get(i) == Some(&'{')).then(|| close(clean, i, '{', '}').map(|e| (i + 1, e - 1)))?
        };
        let then = block(shut)?;
        let mut after = then.1 + 1;
        let mut other = None;
        if let Some(hit) = re(r"^\s*else\b").search(&clean[after..end], 0) {
            let from = after + hit[1].unwrap();
            other = Some(match block(from) {
                Some(span) => {
                    after = span.1 + 1;
                    span
                }
                None => match item(clean, from, end)?? {
                    Item::If { end: stop, .. } => {
                        after = stop;
                        (from, stop)
                    }
                    _ => return None,
                },
            });
        }
        return Some(Some(Item::If { test: (open + 1, shut - 1), then, other, end: after }));
    }
    if re(r"^(?:for|while|do|switch|else|case|default|return)\b|^[{}]").search(rest, 0).is_some() {
        return None;
    }
    if let Some(hit) = re(r"^([A-Za-z_]\w*)\s*:(?!:)").search(rest, 0) {
        return Some(Some(Item::Label(st(&rest[hit[2].unwrap()..hit[3].unwrap()]), at + hit[1].unwrap())));
    }
    let stop = at + rest.iter().position(|&c| c == ';')?;
    if clean[at..stop].iter().any(|&c| c == '{' || c == '}') {
        return None;
    }
    Some(Some(Item::Plain((at, stop + 1))))
}

/// An arm: the constant it chooses and the pointer it loads, if it says so.
#[derive(Clone, PartialEq, Debug)]
struct Arm {
    span: Span,
    value: String,
    pointer: Option<(String, String, String)>,
    label: String,
    tail: Option<Span>,
}

struct Tree<'a> {
    clean: &'a [char],
    selector: String,
}

impl Tree<'_> {
    /// `l = r` of a plain statement, `l` with the type of a declaration that sets it.
    fn assignment(&self, span: Span) -> Option<(String, String)> {
        let text = st(&self.clean[span.0..span.1 - 1]);
        let (l, r) = text.split_once('=')?;
        let l = l.trim();
        (!l.is_empty() && l.chars().all(word) && !r.starts_with('=')).then(|| (l.to_string(), r.trim().to_string()))
    }

    /// Whether a test holds for a selector value, and the constant it compares with.
    fn test(&self, span: Span, known: &[(String, i64)], at: i64) -> Option<(bool, i64)> {
        let text = st(&self.clean[span.0..span.1]);
        let (l, op, r) = ["==", "!=", "<=", ">=", "<", ">"].iter().find_map(|op| text.split_once(op).map(|(l, r)| (l.trim(), *op, r.trim())))?;
        if l != self.selector {
            return None;
        }
        let k = number(r).or_else(|| known.iter().rev().find(|(n, _)| n == r).map(|(_, v)| *v)).filter(|k| (0..=MOST).contains(k))?;
        let holds = match op {
            "==" => at == k,
            "!=" => at != k,
            "<=" => at <= k,
            ">=" => at >= k,
            "<" => at < k,
            _ => at > k,
        };
        Some((holds, k))
    }

    /// The arm the block at `span` ends in for the selector value `at` (`None`: it does nothing). `most` collects the
    /// constants tested, `held` the locals that held one. The outer `None`: a block this repair doesn't read.
    fn walk(&self, span: Span, at: i64, known: &mut Vec<(String, i64)>, most: &mut i64, held: &mut Vec<String>) -> Option<Option<Arm>> {
        let mut position = span.0;
        let mut arm = Arm { span, value: String::new(), pointer: None, label: String::new(), tail: None };
        let mut declared: Vec<(String, String)> = vec![];
        let mut set: Vec<(String, String)> = vec![];
        while let Some(next) = item(self.clean, position, span.1)? {
            match next {
                Item::If { test, then, other, end } => {
                    // the tests are the last statement of their block, behind constants only
                    if !self.clean[end..span.1].iter().all(|c| c.is_whitespace()) || !declared.is_empty() {
                        return None;
                    }
                    for (name, value) in set.drain(..) {
                        known.push((name.clone(), number(&value)?));
                        held.push(name);
                    }
                    let (holds, k) = self.test(test, known, at)?;
                    *most = (*most).max(k);
                    return match (holds, other) {
                        (true, _) => self.walk(then, at, known, most, held),
                        (false, Some(other)) => self.walk(other, at, known, most, held),
                        (false, None) => Some(None),
                    };
                }
                Item::Label(name, end) => {
                    arm.label = name;
                    arm.tail = Some((end, span.1));
                    break;
                }
                Item::Plain(span_) => {
                    position = span_.1;
                    let text = st(&self.clean[span_.0..span_.1 - 1]);
                    if let Some(label) = text.strip_prefix("goto ") {
                        if !self.clean[span_.1..span.1].iter().all(|c| c.is_whitespace()) {
                            return None;
                        }
                        arm.label = label.trim().to_string();
                        break;
                    }
                    if let Some(pair) = self.assignment(span_) {
                        set.push(pair);
                    } else {
                        let text = text.trim();
                        let cut = text.rfind(|c: char| !word(c))? + 1;
                        let (kind, name) = (text[..cut].trim(), &text[cut..]);
                        if name.is_empty() || kind.is_empty() || !kind.chars().all(|c| word(c) || c == ' ' || c == '*') {
                            return None;
                        }
                        declared.push((kind.to_string(), name.to_string()));
                    }
                }
            }
        }
        if arm.label.is_empty() {
            return (set.is_empty() && declared.is_empty()).then_some(None);
        }
        for (name, value) in set {
            if number(&value).is_some() {
                if !arm.value.is_empty() {
                    return None;
                }
                arm.value = format!("{name}={value}");
            } else {
                if arm.pointer.is_some() {
                    return None;
                }
                let kind = declared.iter().find(|d| d.1 == name).map(|d| d.0.clone()).unwrap_or_default();
                arm.pointer = Some((name, value, kind));
            }
        }
        if arm.value.is_empty() || declared.iter().any(|d| arm.pointer.as_ref().is_none_or(|p| p.0 != d.1)) {
            return None;
        }
        Some(Some(arm))
    }
}

/// The type a local or parameter is declared with in `region`.
fn declared(region: &[char], name: &str) -> Option<String> {
    let name = st(&escape(&cs(name)));
    let pattern = re(&format!(r"(?<=[;{{(,])\s*((?:(?:const|volatile|unsigned|signed|struct|union|register)\s+)*[A-Za-z_]\w*[\s*]*?)\s*(?<!\w){name}\s*(?=[;,)=])"));
    let hit = pattern.search(region, 0)?;
    let kind = st(&region[hit[2].unwrap()..hit[3].unwrap()]).trim().to_string();
    (!matches!(kind.as_str(), "return" | "goto" | "else")).then_some(kind)
}

/// The edit that drops `T name;` where it has a line of its own.
fn undeclare(clean: &[char], span: Span, name: &str) -> Option<Edit> {
    let name = st(&escape(&cs(name)));
    let pattern = super::pattern_repairs::re_m(&format!(r"^[ \t]*(?:(?:unsigned|signed|struct|union)\s+)?[A-Za-z_]\w*[ \t*]+{name}[ \t]*;[ \t]*\n"));
    let hit = finditer(&pattern, clean, span.0, span.1).into_iter().next()?;
    Some((hit[0].unwrap(), hit[1].unwrap(), vec![]))
}

fn children(source: &[char], clean: &[char], name: &str, start: usize, body: Span, at: usize) -> Option<Vec<Vec<char>>> {
    let Item::If { test, end, .. } = item(clean, at, body.1)?? else { return None };
    let first = st(&clean[test.0..test.1]);
    let selector: String = first.trim().chars().take_while(|&c| word(c)).collect();
    if selector.is_empty() || selector.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let region = &clean[start..body.1];
    let unsigned = declared(region, &selector)?.trim_start_matches("register ").starts_with('u');
    let tree = Tree { clean, selector: selector.clone() };
    let (mut most, mut held) = (0, vec![]);
    let mut cases: Vec<(i64, Arm)> = vec![];
    let mut value = 0;
    while value <= most + 2 {
        if let Some(arm) = tree.walk((at, end), value, &mut vec![], &mut most, &mut held)? {
            cases.push((value, arm));
        }
        value += 1;
    }
    // Every value above the constants, and a negative one, does nothing.
    let far = if unsigned { [0x7fff_ffff, 0xffff_ffff] } else { [0x7fff_ffff, -1] };
    for value in far {
        if tree.walk((at, end), value, &mut vec![], &mut most, &mut held)?.is_some() {
            return None;
        }
    }
    let mut arms: Vec<&Arm> = vec![];
    for (value, arm) in &cases {
        if *value > most {
            return None;
        }
        if !arms.iter().any(|a| a.span == arm.span) {
            arms.push(arm);
        }
    }
    let label = &arms.first()?.label;
    let tails: Vec<Span> = arms.iter().filter_map(|a| a.tail).collect();
    let ([tail], true) = (&tails[..], arms.len() > 1 && arms.iter().all(|a| a.label == *label)) else { return None };
    // The label only serves these arms.
    if mentions(&clean[body.0..body.1], label) != arms.len() {
        return None;
    }
    let chosen: Vec<(&str, &str)> = arms.iter().map(|a| a.value.split_once('=').unwrap()).collect();
    let local = chosen[0].0;
    let (pointer, load, inner) = arms.iter().find_map(|a| a.pointer.clone())?;
    if chosen.iter().any(|c| c.0 != local) || arms.iter().filter_map(|a| a.pointer.as_ref()).any(|p| p.0 != pointer || p.1 != load) || re(r"(?<!\w)(?!M2C_FIELD\b)[A-Za-z_]\w*\s*\(").search(&cs(&load), 0).is_some() {
        return None;
    }
    let text = st(&source[tail.0..tail.1]);
    let blanked = &clean[tail.0..tail.1];
    if re(r"\b(?:goto|return|break|continue|case|default)\b|\b[A-Za-z_]\w*\s*:(?!:)").search(blanked, 0).is_some() {
        return None;
    }
    let assigned = |n: &str| re(&format!(r"(?<![\w.>*]){0}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{0}\b|\b{0}\s*(?:\+\+|--)|(?<!&)&\s*{0}\b", st(&escape(&cs(n)))));
    if assigned(&pointer).search(blanked, 0).is_some() || assigned(local).search(blanked, 0).is_some() {
        return None;
    }
    let outside = |n: &str| mentions(&clean[body.0..at], n) + mentions(&clean[end..body.1], n);
    let kind = if inner.is_empty() { declared(region, &pointer)? } else { inner.clone() };
    let local_kind = declared(region, local)?;
    // Both are the tree's own: nothing reads them after it.
    let mut own = vec![local.to_string()];
    if inner.is_empty() {
        own.push(pointer.clone());
    }
    held.sort();
    held.dedup();
    own.extend(held);
    if own.iter().any(|n| outside(n) != 1) || !inner.is_empty() && outside(&pointer) != 0 {
        return None;
    }
    let mut edits: Vec<Edit> = own.iter().map(|n| undeclare(clean, (body.0 + 1, at), n)).collect::<Option<_>>()?;
    let indent: String = clean[..at].iter().rev().take_while(|&&c| c == ' ' || c == '\t').collect();
    let lines = |t: &str, pad: &str| -> String {
        t.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| format!("{pad}{l}\n")).collect()
    };
    // The tail reads the pointer again through its member: in the helper all of them are the argument.
    let taken = text.replace(&load, &pointer);
    let mut helper = format!("{name}_set");
    while mentions(source, &helper) > 0 {
        helper.push('_');
    }
    let foreign = |t: &str| {
        re(r"(?<![\w.>])[A-Za-z_]\w*").find_all(&cs(t)).iter().any(|m| {
            let chars = cs(t);
            let n = st(&chars[m[0].unwrap()..m[1].unwrap()]);
            n != pointer && n != local && n != selector && declared(&clean[body.0..body.1], &n).or_else(|| declared(&clean[start..body.0], &n)).is_some()
        })
    };
    let mut line = start;
    while line > 0 && source[line - 1] != '\n' {
        line -= 1;
    }
    let mut out = vec![];
    let written = |arm: &dyn Fn(&str) -> String| {
        let mut cases_text = String::new();
        for arm_ in &arms {
            for (value, _) in cases.iter().filter(|c| c.1.span == arm_.span) {
                cases_text.push_str(&format!("{indent}case {value}:\n"));
            }
            cases_text.push_str(&arm(arm_.value.split_once('=').unwrap().1));
            cases_text.push_str(&format!("{indent}    break;\n"));
        }
        cs(&format!("switch ({selector}) {{\n{cases_text}{indent}}}"))
    };
    if !foreign(&taken) && mentions(&cs(&taken), &selector) == 0 {
        let byte = matches!(local_kind.as_str(), "s8" | "u8" | "char");
        let parameter = if byte { "u8" } else { &local_kind };
        let gap = if kind.ends_with('*') { "" } else { " " };
        let definition = format!("static inline void {helper}({kind}{gap}{pointer}, {parameter} {local}) {{\n{}}}\n\n", lines(&taken, "    "));
        let mut with = edits.clone();
        with.push((line, line, cs(&definition)));
        with.push((at, end, written(&|value| format!("{indent}    {helper}({load}, {value});\n"))));
        out.push(edit(source, &with));
    }
    let word_of = |n: &str| re(&format!(r"(?<![\w.>]){}\b", st(&escape(&cs(n)))));
    edits.push((at, end, written(&|value| {
        let plain = super::csource::sub(&word_of(&pointer), &cs(&text), &cs(&load));
        lines(&st(&super::csource::sub(&word_of(local), &plain, &cs(value))), &format!("{indent}    "))
    })));
    out.push(edit(source, &edits));
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bgoto\b").search(part.body(), 0).is_none() {
        return vec![];
    }
    let Some((start, _)) = find(source, name) else { return vec![] };
    for hit in finditer(&re(r"\bif\s*\("), &part.clean, part.opening, part.end) {
        if let Some(texts) = children(source, &part.clean, &st(name), start, (part.opening, part.end), hit[0].unwrap()) {
            return texts.into_iter().map(|t| (cs(FAMILY), t)).collect();
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_tree_tail_setter.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| st(t)).collect()
    }

    const DRAFT: &str = "void f(Rec *o) {\n    s8 v;\n    u32 k;\n    u32 t;\n\n    t = g();\n    if (t != 1) {\n        k = 1U;\n        if (t >= k) {\n            if (t != 2) {\n\n            } else {\n                v = 4;\n                goto block_7;\n            }\n        } else {\n            v = 6;\n            goto block_7;\n        }\n    } else {\n        Item *p;\n        p = o->m18;\n        v = 5;\nblock_7:\n        p->m8 = v;\n        o->m18->m9 = 0;\n    }\n    o->m2B = 0xA;\n}\n";

    #[test]
    fn writes_the_tree_as_a_switch_over_a_setter() {
        let out = run(DRAFT);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            "static inline void f_set(Item *p, u8 v) {\n    p->m8 = v;\n    p->m9 = 0;\n}\n\nvoid f(Rec *o) {\n    u32 t;\n\n    t = g();\n    switch (t) {\n    case 0:\n        f_set(o->m18, 6);\n        break;\n    case 1:\n        f_set(o->m18, 5);\n        break;\n    case 2:\n        f_set(o->m18, 4);\n        break;\n    }\n    o->m2B = 0xA;\n}\n"
        );
        assert!(out[1].contains("    case 2:\n        o->m18->m8 = 4;\n        o->m18->m9 = 0;\n        break;\n") && !out[1].contains("f_set"), "{}", out[1]);
    }

    #[test]
    fn leaves_other_trees_alone() {
        // signed: a negative selector takes the first arm too
        assert!(run(&DRAFT.replace("u32 t;", "s32 t;")).is_empty());
        // a value past the constants reaches an arm
        assert!(run(&DRAFT.replace("if (t != 2)", "if (t == 2)")).is_empty());
        // the constant is read after the tree, or the label is another jump's too
        assert!(run(&DRAFT.replace("= 0xA;", "= v;")).is_empty());
        assert!(run(&DRAFT.replace("    t = g();\n", "    t = g();\n    if (t) goto block_7;\n")).is_empty());
        // the pointer comes from a call
        assert!(run(&DRAFT.replace("p = o->m18", "p = h(o)")).is_empty());
    }
}
