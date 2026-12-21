//! Rust-only repair: a call whose arguments a tree of `if`s chose into locals, written in each leaf of the tree with the
//! chosen values as its arguments.
//!
//! ```text
//! if (g & 0x20) {                      if (g & 0x20) {
//!     y = 1;                               if (g & 0x40) {
//!     if (g & 0x40) {                          f(D, 1);
//!         x = D;                           } else {
//!     } else {                                 f(D, 0);
//!         x = D;                           }
//!         y = 0;               ->      } else {
//!     }                                    if (p->c & 0x20) {
//! } else {                                     f(p->w, 1);
//!     y = 1;                               } else {
//!     if (p->c & 0x20) {                       f(p->w, 0);
//!         x = p->w;                        }
//!     } else {                         }
//!         x = p->w;
//!         y = 0;
//!     }
//! }
//! f(x, y);
//! ```
//!
//! The final jump pass cross-jumps the leaves' calls into one `jal`, which m2c reads back as one call after the tree
//! with a local per argument. The locals are what differs: `x` is copied to `$a0`, so it prefers `$a0`, and global.c's
//! `expand_preferences` gives that preference to a pseudo that dies in the insn setting `x` (the base pointer of
//! `x = p->w`). Written in the leaves, the load's destination is `$a0` itself, not an allocno, and the pointer takes the
//! first free register. A 163-instruction N64 menu loop (SN GCC 2.7.2, `-G0 -mips3 -O2`) was 20 with the pointer in
//! `$a0` where the target has `$v1`, through 61 attempts, and is 0 this way.
//!
//! `nested_assign_call_arms` takes such a tree for one argument with literal values; `joined_call_arm_split` and
//! `selected_argument_call_split` take one flat choice. This one takes several locals, any side-effect-free value, and a
//! default that a later leaf overwrites (`y = 1;` above). The first child splits the whole tree; when only one arm of
//! the outer `if` holds a tree of its own, or either could, a child per outer arm splits that arm and calls with the
//! locals at the end of the other. Proposals; the byte judge decides.
use super::arm_flow_kit::matching;
use super::integer_repair_support::{address_taken, edit, split_args, view, View};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "leaf_assigned_call_arguments",
    families: &["leaf_assigned_call_arguments"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "leaf_assigned_call_arguments";
const MAX_LEAVES: usize = 8;
const LIMIT: usize = 12;

type Span = (usize, usize);
type Values = Vec<(String, Span)>;

/// A run of assignments, then perhaps an `if` (which ends the run).
struct Block {
    sets: Values,
    branch: Option<Box<Branch>>,
    /// The statements' extent, without the braces around them.
    span: Span,
}

struct Branch {
    condition: Span,
    then: Block,
    other: Option<Block>,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn skip(clean: &[char], mut at: usize) -> usize {
    while clean.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

fn trim(clean: &[char], (mut a, mut b): Span) -> Span {
    while a < b && clean[a].is_whitespace() {
        a += 1;
    }
    while a < b && clean[b - 1].is_whitespace() {
        b -= 1;
    }
    (a, b)
}

fn word_at(clean: &[char], at: usize) -> &[char] {
    let mut end = at;
    while end < clean.len() && is_word(clean[end]) {
        end += 1;
    }
    &clean[at.min(end)..end]
}

fn is_keyword(clean: &[char], at: usize, keyword: &str) -> bool {
    word_at(clean, at).iter().copied().eq(keyword.chars())
}

/// The whole-word mentions of `name` in `clean[lo..hi]`, members (`.name`, `->name`) excepted.
fn mentions(clean: &[char], lo: usize, hi: usize, name: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut at = lo;
    while at < hi {
        if !is_word(clean[at]) {
            at += 1;
            continue;
        }
        let word = word_at(clean, at);
        let end = at + word.len();
        let before = clean[lo..at].iter().rposition(|c| !c.is_whitespace()).map(|k| lo + k);
        let member = before.is_some_and(|k| clean[k] == '.' || clean[k] == '>' && k > 0 && clean[k - 1] == '-');
        if !member && end <= hi && word.iter().copied().eq(name.chars()) {
            out.push((at, end));
        }
        at = end;
    }
    out
}

/// Whether evaluating `clean[span]` later, or once per leaf, is the same program: no call (m2c's own accessor macros
/// excepted), no assignment, step or comma operator, nothing volatile in the text.
fn pure(clean: &[char], (a, b): Span) -> bool {
    let text = &clean[a..b];
    let (mut at, mut depth) = (0, 0i32);
    while at < text.len() {
        let c = text[at];
        let next = text.get(at + 1).copied().unwrap_or(' ');
        if is_word(c) {
            let word: String = word_at(text, at).iter().collect();
            if word == "volatile" || word == "asm" || word == "__asm__" {
                return false;
            }
            at += word.chars().count();
            if text.get(skip(text, at)) == Some(&'(')
                && !matches!(word.as_str(), "sizeof" | "M2C_FIELD" | "M2C_BITWISE")
            {
                return false;
            }
            continue;
        }
        match c {
            '{' | '}' | ';' | '"' | '?' => return false,
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                // `(*g)(x)`, `t[i](x)`: a call through a pointer. A cast's `(T) (x)` has a type word or a star last.
                if text.get(skip(text, at + 1)) == Some(&'(') {
                    let last = text[..at].iter().rev().find(|k| !k.is_whitespace());
                    if c == ']' || !last.is_some_and(|&k| k == '*' || is_word(k)) || calls_through(text, at) {
                        return false;
                    }
                }
            }
            ',' if depth == 0 => return false,
            '+' | '-' if next == c => return false,
            '=' if next == '=' => at += 1,
            '=' => return false,
            '<' | '>' if next == c && text.get(at + 2) == Some(&'=') => return false,
            '<' | '>' | '!' if next == '=' => at += 1,
            _ => {}
        }
        at += 1;
    }
    depth == 0
}

/// Whether the parenthesis closing at `close` holds a dereference (`(*g)`), so a `(` after it is a call.
fn calls_through(text: &[char], close: usize) -> bool {
    let mut depth = 0i32;
    for at in (0..=close).rev() {
        depth += (text[at] == ')') as i32 - (text[at] == '(') as i32;
        if depth == 0 {
            return text.get(skip(text, at + 1)) == Some(&'*');
        }
    }
    true
}

/// `name = value;` at `at`: the name, the value's span and the end of the statement.
fn assignment(clean: &[char], at: usize) -> Option<(String, Span, usize)> {
    let name: String = word_at(clean, at).iter().collect();
    if !name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        return None;
    }
    let equals = skip(clean, at + name.chars().count());
    if clean.get(equals) != Some(&'=') || clean.get(equals + 1) == Some(&'=') {
        return None;
    }
    let stop = (equals..clean.len()).find(|&k| matches!(clean[k], ';' | '{' | '}'))?;
    let value = trim(clean, (equals + 1, stop));
    (clean[stop] == ';' && value.0 < value.1 && pure(clean, value)).then_some((name, value, stop + 1))
}

/// The branch whose `if` starts at `at`, and the end of it.
fn branch(clean: &[char], at: usize) -> Option<(Branch, usize)> {
    let open = skip(clean, at + 2);
    if clean.get(open) != Some(&'(') {
        return None;
    }
    let close = matching(clean, open)?;
    let condition = trim(clean, (open + 1, close));
    if !pure(clean, condition) {
        return None;
    }
    let (then, end) = arm(clean, skip(clean, close + 1))?;
    let after = skip(clean, end);
    if !is_keyword(clean, after, "else") {
        return Some((Branch { condition, then, other: None }, end));
    }
    let (other, end) = arm(clean, skip(clean, after + 4))?;
    Some((Branch { condition, then, other: Some(other) }, end))
}

/// An arm: a braced block, or the one statement an unbraced arm is.
fn arm(clean: &[char], at: usize) -> Option<(Block, usize)> {
    if clean.get(at) == Some(&'{') {
        let close = matching(clean, at)?;
        return Some((block(clean, at + 1, close)?, close + 1));
    }
    if is_keyword(clean, at, "if") {
        let (inner, end) = branch(clean, at)?;
        return Some((Block { sets: vec![], branch: Some(Box::new(inner)), span: (at, end) }, end));
    }
    let (name, value, end) = assignment(clean, at)?;
    Some((Block { sets: vec![(name, value)], branch: None, span: (at, end) }, end))
}

/// `clean[lo..hi]` read as assignments and a last `if`; `None` for anything else.
fn block(clean: &[char], lo: usize, hi: usize) -> Option<Block> {
    let mut out = Block { sets: vec![], branch: None, span: trim(clean, (lo, hi)) };
    let mut at = skip(clean, lo);
    while at < hi {
        if out.branch.is_some() {
            return None;
        }
        if is_keyword(clean, at, "if") {
            let (inner, end) = branch(clean, at)?;
            out.branch = Some(Box::new(inner));
            at = skip(clean, end);
        } else {
            let (name, value, end) = assignment(clean, at)?;
            out.sets.push((name, value));
            at = skip(clean, end);
        }
    }
    Some(out)
}

/// Every value and condition of the tree, and how many leaves it has.
fn parts(tree: &Block, names: &mut Vec<String>, spans: &mut Vec<Span>) -> usize {
    for (name, value) in &tree.sets {
        if !names.contains(name) {
            names.push(name.clone());
        }
        spans.push(*value);
    }
    let Some(inner) = &tree.branch else { return 1 };
    spans.push(inner.condition);
    parts(&inner.then, names, spans) + inner.other.as_ref().map_or(1, |b| parts(b, names, spans))
}

/// The type `name` is declared with (`T name;` or `T *name;`, once), as written.
fn declared_type(part: &View, name: &str) -> Option<(String, Span)> {
    let clean = &part.clean;
    let mut found = None;
    for (start, end) in mentions(clean, part.opening + 1, part.end, name) {
        if clean.get(skip(clean, end)) != Some(&';') {
            continue;
        }
        let from = (part.opening..start).rev().find(|&k| matches!(clean[k], ';' | '{' | '}'))? + 1;
        let text: String = clean[from..start].iter().collect();
        let plain = text.chars().all(|c| is_word(c) || c.is_whitespace() || c == '*');
        let words: Vec<&str> = text.split(|c: char| !is_word(c)).filter(|w| !w.is_empty()).collect();
        if !plain
            || words.is_empty()
            || words.iter().any(|w| matches!(*w, "return" | "goto" | "volatile" | "static" | "register" | "extern"))
        {
            continue;
        }
        if found.is_some() {
            return None; // a shadow
        }
        found = Some((text.split_whitespace().collect::<Vec<_>>().join(" "), (start, end)));
    }
    found
}

/// Whether an argument of this type passes as the value itself, with no conversion the local made.
fn word_sized(ty: &str) -> bool {
    ty.contains('*')
        || ty.split_whitespace().all(|w| matches!(w, "s32" | "u32" | "int" | "long" | "unsigned" | "signed" | "M2C_UNK" | "M2C_UNK32"))
}

fn small_literal(text: &str) -> bool {
    let value = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    };
    value.is_some_and(|v| v <= 0x7F)
}

struct Site<'a> {
    source: &'a [char],
    clean: &'a [char],
    call: Span,
    /// Each mention of a chosen local in the call's arguments: its span, the local, and whether it is all of an argument.
    uses: Vec<(Span, String, bool)>,
    types: Vec<(String, String)>,
}

impl Site<'_> {
    fn text(&self, (a, b): Span) -> String {
        self.source[a..b].iter().collect()
    }

    /// The call with each local's value on this path in its place; `None` when a path leaves one unset.
    fn call_with(&self, values: &Values) -> Option<String> {
        let mut out = String::new();
        let mut at = self.call.0;
        for (span, name, whole) in &self.uses {
            let value = self.text(values.iter().rev().find(|(n, _)| n == name)?.1);
            let ty = &self.types.iter().find(|(n, _)| n == name)?.1;
            let atom = value.chars().all(is_word);
            out += &self.text((at, span.0));
            if !word_sized(ty) && !(small_literal(&value) && !matches!(ty.as_str(), "f32" | "f64" | "float" | "double")) {
                let cast = if atom { format!("({ty}) {value}") } else { format!("({ty}) ({value})") };
                out += &if *whole { cast } else { format!("({cast})") };
            } else if *whole || atom {
                out += &value;
            } else {
                out += &format!("({value})");
            }
            at = span.1;
        }
        Some(out + &self.text((at, self.call.1)))
    }

    fn render(&self, tree: &Block, mut values: Values, indent: &str) -> Option<String> {
        values.extend(tree.sets.iter().cloned());
        let Some(inner) = &tree.branch else { return Some(format!("{indent}{}", self.call_with(&values)?)) };
        let deeper = format!("{indent}    ");
        let then = self.render(&inner.then, values.clone(), &deeper)?;
        let other = match &inner.other {
            Some(tree) => self.render(tree, values, &deeper)?,
            None => format!("{deeper}{}", self.call_with(&values)?),
        };
        Some(two_arms(indent, &self.text(inner.condition), &then, &other))
    }

    /// An arm as it was, with the call at its end.
    fn kept(&self, tree: &Block, indent: &str) -> String {
        format!("{indent}{}\n{indent}{}", self.text(tree.span), self.text(self.call))
    }
}

fn two_arms(indent: &str, condition: &str, then: &str, other: &str) -> String {
    format!("{indent}if ({condition}) {{\n{then}\n{indent}}} else {{\n{other}\n{indent}}}")
}

/// The assignments that end right before `at`: their values, and where the first starts.
fn defaults(clean: &[char], opening: usize, at: usize) -> (Values, usize) {
    let (mut out, mut first) = (vec![], at);
    loop {
        let Some(last) = (opening + 1..first).rev().find(|&k| !clean[k].is_whitespace()) else { break };
        if clean[last] != ';' {
            break;
        }
        let Some(before) = (opening..last).rev().find(|&k| matches!(clean[k], ';' | '{' | '}')) else { break };
        let start = skip(clean, before + 1);
        match assignment(clean, start) {
            Some((name, value, end)) if end == last + 1 => {
                out.insert(0, (name, value));
                first = start;
            }
            _ => break,
        }
    }
    (out, first)
}

/// `[x = ]f(args);` at `at`: the statement's span and its arguments'.
fn call_statement(clean: &[char], at: usize) -> Option<(Span, Span)> {
    let mut from = at;
    let first = word_at(clean, at);
    let equals = skip(clean, at + first.len());
    if !first.is_empty() && clean.get(equals) == Some(&'=') && clean.get(equals + 1) != Some(&'=') {
        from = skip(clean, equals + 1);
    }
    let callee: String = word_at(clean, from).iter().collect();
    if callee.is_empty() || matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof" | "do" | "else") {
        return None;
    }
    let open = skip(clean, from + callee.chars().count());
    if clean.get(open) != Some(&'(') {
        return None;
    }
    let close = matching(clean, open)?;
    let end = skip(clean, close + 1);
    (clean.get(end) == Some(&';')).then_some(((at, end + 1), (open + 1, close)))
}

fn at_site(source: &[char], part: &View, at: usize) -> Option<Vec<Vec<char>>> {
    let clean = &part.clean;
    let (tree, end) = branch(clean, at)?;
    let (call, arguments) = call_statement(clean, skip(clean, end))?;
    let (mut names, mut spans) = (vec![], vec![]);
    let tree = Block { sets: vec![], branch: Some(Box::new(tree)), span: (at, end) };
    let leaves = parts(&tree, &mut names, &mut spans);
    // One local chosen by one `if` is `joined_call_arm_split`'s and `selected_argument_call_split`'s.
    if names.is_empty() || leaves > MAX_LEAVES || names.len() < 2 && leaves < 3 {
        return None;
    }
    // Only the defaults for these locals are taken, from the last one back to the first other statement.
    let (mut before, mut start) = defaults(clean, part.opening, at);
    while before.first().is_some_and(|(n, _)| !names.contains(n)) {
        let (_, value) = before.remove(0);
        start = skip(clean, (value.1..at).find(|&k| clean[k] == ';')? + 1);
    }
    if before.iter().any(|(n, _)| !names.contains(n)) {
        return None;
    }
    spans.extend(before.iter().map(|(_, value)| *value));

    let mut types = vec![];
    for name in &names {
        let (ty, declaration) = declared_type(part, name)?;
        let word = cs(name);
        // A local with another life, one whose address is taken, or one a value or condition reads keeps its
        // assignments.
        if address_taken(part.body(), &word)
            || spans.iter().any(|&(a, b)| !mentions(clean, a, b, name).is_empty())
            || mentions(clean, part.opening, part.end, name)
                .iter()
                .any(|&m| m != declaration && !(start <= m.0 && m.1 <= call.1))
            || !mentions(clean, call.0, arguments.0, name).is_empty()
            || mentions(clean, arguments.0, arguments.1, name).is_empty()
        {
            return None;
        }
        types.push((name.clone(), ty));
    }
    let whole: Vec<Span> = split_args(&clean[arguments.0..arguments.1])
        .into_iter()
        .map(|(a, b)| trim(clean, (arguments.0 + a, arguments.0 + b)))
        .collect();
    let mut uses: Vec<(Span, String, bool)> = names
        .iter()
        .flat_map(|name| mentions(clean, arguments.0, arguments.1, name).into_iter().map(|m| (m, name.clone(), whole.contains(&m))))
        .collect();
    uses.sort();
    let site = Site { source, clean, call, uses, types };

    let line = (0..start).rev().find(|&k| site.clean[k] == '\n').map_or(0, |k| k + 1);
    let indent: String = source[line..start].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    let mut texts = vec![];
    texts.extend(site.render(&tree, before.clone(), &indent));
    // The outer arms one at a time: with a default above the tree the kept arm would need it too.
    if let (true, Some(Branch { condition, then, other: Some(other) })) = (before.is_empty(), tree.branch.as_deref()) {
        let deeper = format!("{indent}    ");
        for split_then in [true, false] {
            if if split_then { then } else { other }.branch.is_none() {
                continue;
            }
            let one = if split_then { site.render(then, vec![], &deeper) } else { Some(site.kept(then, &deeper)) };
            let two = if split_then { Some(site.kept(other, &deeper)) } else { site.render(other, vec![], &deeper) };
            if let (Some(one), Some(two)) = (one, two) {
                texts.push(two_arms(&indent, &site.text(*condition), &one, &two));
            }
        }
    }
    Some(texts.into_iter().map(|t| edit(source, &[(start, call.1, cs(t.trim_start()))])).collect())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut at = part.opening + 1;
    while at < part.end {
        if !is_word(clean[at]) {
            at += 1;
            continue;
        }
        let found = is_keyword(clean, at, "if")
            && clean[part.opening..at].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|c| matches!(c, ';' | '{' | '}'));
        if found {
            for child in at_site(source, &part, at).unwrap_or_default() {
                if child != source && !out.iter().any(|(_, t)| *t == child) {
                    out.push((cs(FAMILY), child));
                }
            }
        }
        at += word_at(clean, at).len();
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "leaf_assigned_call_arguments.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const TREE: &str = "\
typedef struct { char pad[0xC]; u16 c; s32 w; } Rec;
void f(void) {
    M2C_UNK y;
    s32 x;

    if (g & 0x20) {
        y = 1;
        if (g & 0x40) {
            x = D;
        } else {
            x = D;
            y = 0;
        }
    } else {
        y = 1;
        if ((((Rec *) p)->c) & 0x20) {
            x = (((Rec *) p)->w);
        } else {
            x = (((Rec *) p)->w);
            y = 0;
        }
    }
    show(x, y);
    after();
}
";

    #[test]
    fn calls_in_every_leaf_with_the_values_of_its_path() {
        let out = texts(TREE);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains(
            "    if (g & 0x20) {
        if (g & 0x40) {
            show(D, 1);
        } else {
            show(D, 0);
        }
    } else {
        if ((((Rec *) p)->c) & 0x20) {
            show((((Rec *) p)->w), 1);
        } else {
            show((((Rec *) p)->w), 0);
        }
    }
    after();
"
        ));
    }

    #[test]
    fn splits_one_outer_arm_and_keeps_the_other() {
        let out = texts(TREE);
        assert!(out[1].contains("show(D, 1);") && !out[1].contains("show((((Rec *) p)->w), 1);"));
        assert_eq!(out[1].matches("show(x, y);").count(), 1);
        assert!(out[2].contains("show((((Rec *) p)->w), 0);") && !out[2].contains("show(D, 0);"));
        assert_eq!(out[2].matches("show(x, y);").count(), 1);
    }

    #[test]
    fn a_default_above_the_tree_reaches_the_leaf_without_an_else() {
        let out = texts("void f(void) {\n    s32 x;\n    u8 y;\n    k = 3;\n    x = 0;\n    y = b;\n    if (g) {\n        x = 5;\n        y = 2;\n    }\n    r = show(x, y + 1);\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("k = 3;\n    if (g) {\n        r = show(5, 2 + 1);\n    } else {\n        r = show(0, ((u8) b) + 1);\n    }\n}"), "{}", out[0]);
    }

    #[test]
    fn declines_what_moving_the_values_would_change() {
        for (from, to) in [
            ("after();", "after(x);"),                    // the local is read again
            ("if (g & 0x40)", "if (next() & 0x40)"),      // a condition with a call
            ("x = D;", "x = next();"),                    // a value with a call
            ("x = D;", "x = (*hook)(3);"),                // and through a pointer
            ("x = D;", "x = D++;"),                       // or a step
            ("x = D;", "x = D; count = 1;"),              // another effect in a leaf
            ("if (g & 0x40)", "if (y & 0x40)"),           // a condition that reads a chosen local
            ("s32 x;", "volatile s32 x;"),
            ("after();", "after(&x);"),
        ] {
            assert!(TREE.contains(from));
            assert!(texts(&TREE.replace(from, to)).is_empty(), "{to}");
        }
    }

    #[test]
    fn an_arm_with_a_path_that_leaves_a_local_unset_is_only_kept() {
        let out = texts(&TREE.replace("x = D;\n            y = 0;", "y = 0;"));
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("y = 0;\n        }\n        show(x, y);\n    } else {"), "{}", out[0]);
        assert!(out[0].contains("show((((Rec *) p)->w), 0);"));
    }

    #[test]
    fn leaves_one_flat_choice_to_its_own_families() {
        assert!(texts("void f(void) {\n    s32 x;\n    if (g) {\n        x = D;\n    } else {\n        x = E;\n    }\n    show(x);\n}\n").is_empty());
    }
}
