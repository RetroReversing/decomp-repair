//! Rust-only repair: integer literals stored to memory through locals.
//!
//! `p->state = 0x17; p->frame = 0;` and `k = 0x17; p->state = k; p->frame = 0;` are one program, but agbcc gives a local
//! its own register choice and loads it where it is assigned, so the `movs` order and which register holds each constant
//! change. Of 151 near misses of one GBA game (agbcc `-mthumb-interwork -O2`), this alone made 36 exact, most from one
//! store through one local; the rest of the shapes (every store of a value through one local, two values assigned
//! together) matched the others. (Why the local moves the constant: not checked in the compiler source.)
//!
//! Children, in this order: each store through a local of its own, assigned just before it; every store of one value
//! through one local assigned before the first; two values' locals assigned together before the earliest store, in both
//! orders; every value at once. A shared local is only used when the first store's block holds the others with no label
//! between them, so it is always assigned on the way.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_store_local",
    families: &["constant_store_local"],
    needs: &["source", "name"],
    order: 20,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_store_local";
const SINGLES: usize = 16;
const VALUES: usize = 4;
const LIMIT: usize = 40;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A store `LHS = (casts) LITERAL;`: the statement's start, the literal's span and its text.
pub(super) struct Store {
    pub(super) start: usize,
    pub(super) at: (usize, usize),
    pub(super) value: String,
}

/// The literal at the end of a right-hand side, after any casts: its offset in `rhs`.
pub(super) fn literal(rhs: &str) -> Option<usize> {
    let mut rest = rhs.trim_start();
    while rest.starts_with('(') {
        let close = rest.find(')')?;
        let inner = rest[1..close].trim_end_matches(['*', ' ']);
        if inner.is_empty() || !inner.chars().all(|c| ident_char(c) || c == ' ') || inner.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        rest = rest[close + 1..].trim_start();
    }
    let digits = rest.trim_end().strip_prefix('-').unwrap_or(rest.trim_end()).trim_start();
    let digits = digits.trim_end_matches(['u', 'U', 'l', 'L']);
    let ok = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()),
        None => !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()),
    };
    ok.then(|| rhs.len() - rest.len())
}

/// Whether `lhs` writes memory (a dereference, a field or an element), not a variable or a declaration.
pub(super) fn memory(lhs: &str) -> bool {
    if lhs.starts_with('*') || lhs.starts_with('(') || lhs.starts_with("M2C_FIELD") {
        return !lhs.contains('?');
    }
    let word: String = lhs.chars().take_while(|&c| ident_char(c)).collect();
    if word.is_empty() || ["if", "else", "for", "while", "switch", "return", "case", "default", "do"].contains(&word.as_str()) {
        return false;
    }
    let rest = lhs[word.len()..].trim_start();
    (rest.starts_with("->") || rest.starts_with('.') || rest.starts_with('[')) && !lhs.contains('?')
}

/// Where the assignment's single `=` is in a statement, outside every bracket.
pub(super) fn assignment(statement: &[char]) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in statement.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let before = if i > 0 { statement[i - 1] } else { ' ' };
                if "=<>!+-*/%&|^".contains(before) || statement.get(i + 1) == Some(&'=') {
                    return None;
                }
                return Some(i);
            }
            _ => {}
        }
    }
    None
}

pub(super) fn stores(t: &[char], top: usize, end: usize) -> Vec<Store> {
    let mut found = vec![];
    let (mut depth, mut start) = (0i64, top);
    let mut i = top;
    while i < end {
        match t[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' if depth == 0 => {
                start = i + 1;
            }
            '}' if depth == 0 => {
                start = i + 1;
            }
            ';' if depth == 0 => {
                let mut a = start;
                while a < i && t[a].is_whitespace() {
                    a += 1;
                }
                if let Some(eq) = assignment(&t[a..i]) {
                    let lhs = s(&t[a..a + eq]);
                    let rhs = s(&t[a + eq + 1..i]);
                    if memory(lhs.trim()) {
                        if let Some(offset) = literal(&rhs) {
                            let value = rhs[offset..].trim().to_string();
                            let from = a + eq + 1 + rhs[..offset].chars().count();
                            let to = from + value.chars().count();
                            found.push(Store { start: a, at: (from, to), value });
                        }
                    }
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// Whether a local assigned just before `first` is assigned on every way to the stores up to `last`: `last` lies in
/// `first`'s block (or one inside it) and no label stands between them.
pub(super) fn reaches(t: &[char], first: &Store, last: &Store) -> bool {
    let mut depth = 0i64;
    for &c in &t[first.start..last.start] {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    let between = s(&t[first.start..last.start]);
    !between.split([';', '{', '}']).any(|piece| {
        let piece = piece.trim_start();
        let word: String = piece.chars().take_while(|&c| ident_char(c)).collect();
        let rest = piece[word.len()..].trim_start();
        word == "case" || word == "default" || (!word.is_empty() && rest.starts_with(':') && !rest.starts_with("::"))
    })
}

pub(super) fn indent(t: &[char], at: usize) -> String {
    let line = (0..at).rev().find(|&k| t[k] == '\n').map(|k| k + 1).unwrap_or(0);
    let lead: String = t[line..at].iter().collect();
    if lead.chars().all(char::is_whitespace) {
        format!("\n{lead}")
    } else {
        " ".to_string()
    }
}

/// The child with one local per group, all assigned (in the groups' order) before the earliest of their stores.
fn child(source: &[char], clean: &[char], top: usize, stores: &[Store], groups: &[Vec<usize>], names: &[String]) -> Option<Text> {
    let all: Vec<usize> = groups.iter().flatten().copied().collect();
    let first = *all.iter().min()?;
    let last = *all.iter().max()?;
    if all.len() > 1 && !reaches(clean, &stores[first], &stores[last]) {
        return None;
    }
    let lead = indent(clean, stores[first].start);
    let mut declare = String::new();
    let mut assign = String::new();
    let mut edits = vec![];
    for (group, name) in groups.iter().zip(names) {
        declare.push_str(&format!("\n    s32 {name};"));
        assign.push_str(&format!("{name} = {};{lead}", stores[group[0]].value));
        for &k in group {
            edits.push((stores[k].at.0, stores[k].at.1, cs(name)));
        }
    }
    edits.push((top, top, cs(&declare)));
    edits.push((stores[first].start, stores[first].start, cs(&assign)));
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let text = s(t);
    let words: std::collections::HashSet<&str> = text.split(|c| !ident_char(c)).collect();
    let names: Vec<String> = (0..64).map(|n| format!("lit{n}_")).filter(|w| !words.contains(w.as_str())).take(VALUES).collect();
    if names.len() < VALUES {
        return vec![];
    }
    let found = stores(t, top, end);
    let mut values: Vec<(&str, Vec<usize>)> = vec![];
    for (k, store) in found.iter().enumerate() {
        match values.iter_mut().find(|(v, _)| *v == store.value) {
            Some((_, group)) => group.push(k),
            None => values.push((&store.value, vec![k])),
        }
    }
    values.truncate(VALUES);
    let mut plans: Vec<Vec<Vec<usize>>> = (0..found.len().min(SINGLES)).map(|k| vec![vec![k]]).collect();
    plans.extend(values.iter().filter(|(_, g)| g.len() > 1).map(|(_, g)| vec![g.clone()]));
    for (i, (_, a)) in values.iter().enumerate() {
        for (j, (_, b)) in values.iter().enumerate() {
            if i != j {
                plans.push(vec![a.clone(), b.clone()]);
            }
        }
    }
    if values.len() > 2 {
        plans.push(values.iter().map(|(_, g)| g.clone()).collect());
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for plan in plans {
        if out.len() >= LIMIT {
            break;
        }
        if let Some(text) = child(source, t, top, &found, &plan, &names) {
            if !out.iter().any(|(_, seen)| *seen == text) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_store_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn stores_each_constant_and_both_through_locals() {
        let out = run("void f(T *p) {\n    p->a = 0x17;\n    p->b = 0;\n    p->c = (u8) 0;\n}\n");
        assert_eq!(out[0], "void f(T *p) {\n    s32 lit0_;\n    lit0_ = 0x17;\n    p->a = lit0_;\n    p->b = 0;\n    p->c = (u8) 0;\n}\n");
        assert!(out.contains(&"void f(T *p) {\n    s32 lit0_;\n    p->a = 0x17;\n    lit0_ = 0;\n    p->b = lit0_;\n    p->c = (u8) lit0_;\n}\n".to_string()), "{out:?}");
        assert!(out.contains(&"void f(T *p) {\n    s32 lit0_;\n    s32 lit1_;\n    lit0_ = 0;\n    lit1_ = 0x17;\n    p->a = lit1_;\n    p->b = lit0_;\n    p->c = (u8) lit0_;\n}\n".to_string()), "{out:?}");
    }

    #[test]
    fn a_shared_local_needs_one_block() {
        let out = run("void f(s32 *p) {\n    if (a) {\n        p[1] = 0;\n    }\n    p[2] = 0;\n}\n");
        assert_eq!(out.len(), 2, "{out:?}");
    }

    #[test]
    fn leaves_variables_declarations_and_conditionals() {
        assert!(run("void f(s32 *p) {\n    s32 x = 0;\n    x = 1;\n    if (x) p[0] = 2;\n    else p[1] = 3;\n    for (x = 0; x; x = 1) {}\n    x == 4;\n}\n").is_empty());
    }
}
