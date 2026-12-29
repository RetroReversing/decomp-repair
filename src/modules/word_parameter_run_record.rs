//! word_parameter_run_record: a run of one-word parameters that the function hands on as they came is one record passed
//! by value.
//!
//! ```text
//! void walk(Node *n, s32 a2, ..., s32 a11, s32 px)     typedef struct { s32 a2; ... s32 a11; } walk_words_t;
//!     a2 += n->x;                                       void walk(Node *n, walk_words_t words, s32 px)
//!     walk(n->next, a2, ..., a11, px);                      words.a2 += n->x;
//!                                                           walk(n->next, words, px);
//! ```
//!
//! m2c writes such a record as its words, and a search then makes them `volatile` to keep them in memory. GCC copies a
//! record that goes on to a callee with its block move: four words loaded from the incoming argument area and then the
//! same four stored to the same places of the outgoing one. Only that copy in the target allows the change; a plain word
//! parameter is loaded and stored one at a time. Case: ten words through two recursive calls, 3425 -> 0 (SN GCC 2.8.1).
//!
//! The record starts at the first argument register the target stores in its home slot (a record's words that arrive in
//! registers are put back in memory) and ends with the last word the block copy covers.
//!
//! What keeps the meaning: o32 passes a record of words exactly where it passes the same words one by one, so callers
//! see no difference. Each word is a 32-bit integer or a pointer whose address is never taken, every call that passes one
//! of them passes the whole run in its place, and the function called is this one or one the file does not declare.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "word_parameter_run_record",
    families: &["word_parameter_run_record"],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "word_parameter_run_record";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// One instruction: mnemonic and operands.
fn listing(asm: &str) -> Vec<(&str, Vec<&str>)> {
    asm.lines()
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix("/*")?.split_once("*/")?.1.trim();
            let (op, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            Some((op, args.split(',').map(str::trim).filter(|a| !a.is_empty()).collect()))
        })
        .collect()
}

fn number(t: &str) -> Option<i64> {
    let (sign, t) = t.strip_prefix('-').map_or((1, t), |t| (-1, t));
    let v = t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())?;
    Some(sign * v)
}

/// `lw`/`sw` of a word of the stack: the register and the offset.
fn stack_word<'a>(i: &(&'a str, Vec<&'a str>), op: &str) -> Option<(&'a str, i64)> {
    let [register, place] = i.1[..] else { return None };
    (i.0 == op).then_some(())?;
    Some((register, number(place.strip_suffix("($sp)")?)?))
}

/// Four loads of consecutive incoming argument words and four stores of them to the same argument places: the argument
/// words (0 is `$a0`'s) the block copy starting at `at` covers.
fn block(code: &[(&str, Vec<&str>)], at: usize, frame: i64) -> Option<(usize, usize)> {
    let mut from = None;
    for k in 0..4 {
        let (register, incoming) = stack_word(code.get(at + k)?, "lw")?;
        let (stored, outgoing) = stack_word(code.get(at + 4 + k)?, "sw")?;
        let first = *from.get_or_insert(outgoing);
        if register != stored || outgoing != first + 4 * k as i64 || incoming != frame + outgoing {
            return None;
        }
    }
    let first = from?;
    (first >= 16 && first % 4 == 0).then(|| (first as usize / 4, first as usize / 4 + 4))
}

/// The run of argument words the target passes on as one record: `(first, past the last)`.
fn run(asm: &str) -> Option<(usize, usize)> {
    let code = listing(asm);
    let frame = code.iter().find_map(|i| match (i.0, &i.1[..]) {
        ("addiu", ["$sp", "$sp", k]) => number(k).filter(|&k| k < 0).map(|k| -k),
        _ => None,
    })?;
    let mut blocks: Vec<(usize, usize)> = (0..code.len()).filter_map(|at| block(&code, at, frame)).collect();
    blocks.sort();
    blocks.dedup();
    let (mut start, mut end) = *blocks.first()?;
    for &(a, b) in &blocks[1..] {
        if a == end {
            end = b;
        }
    }
    // The record's words that came in registers, stored to their homes before anything overwrites them.
    if start == 4 {
        let homes = ["$a0", "$a1", "$a2", "$a3"];
        if let Some(first) = (0..4).find(|&k| code.iter().any(|i| stack_word(i, "sw") == Some((homes[k], frame + 4 * k as i64)))) {
            if (first..4).all(|k| code.iter().any(|i| stack_word(i, "sw") == Some((homes[k], frame + 4 * k as i64)))) {
                start = first;
            }
        }
    }
    Some((start, end))
}

/// The spans of the comma separated items in the parentheses opening at `open`, trimmed, and where they close.
fn items(c: &[char], open: usize) -> Option<(usize, Vec<(usize, usize)>)> {
    let (mut depth, mut begin, mut out) = (0i32, open + 1, vec![]);
    let trimmed = |mut a: usize, mut b: usize| {
        while a < b && c[a].is_whitespace() {
            a += 1;
        }
        while b > a && c[b - 1].is_whitespace() {
            b -= 1;
        }
        (a, b)
    };
    for at in open..c.len() {
        match c[at] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    out.push(trimmed(begin, at));
                    return (c[at] == ')').then_some((at, out));
                }
            }
            ',' if depth == 1 => {
                out.push(trimmed(begin, at));
                begin = at + 1;
            }
            _ => {}
        }
    }
    None
}

/// A parameter of one word: its type without `volatile`, and its name.
fn word_parameter(text: &str) -> Option<(String, String)> {
    let pattern = cs(&format!(r"^((?:(?:const|volatile|register|struct|unsigned|signed)\s+)*{IDENT}(?:\s+|\s*(?:\*\s*(?:volatile\s+|const\s+)?)+))({IDENT})$"));
    let chars = cs(text);
    let m = re(&st(&pattern)).match_at(&chars, 0)?;
    let ty = st(group(&chars, &m, 1));
    let name = st(group(&chars, &m, 2));
    let pointer = ty.contains('*');
    let words: Vec<&str> = ty.split_whitespace().filter(|w| !matches!(*w, "volatile" | "register" | "const")).collect();
    let word = pointer || matches!(words[..], ["s32"] | ["u32"] | ["int"] | ["long"] | ["unsigned"] | ["signed"] | ["unsigned", "int"] | ["signed", "int"] | ["unsigned", "long"]);
    // `volatile` of the parameter itself goes; what a pointer points at keeps it.
    let ty = if pointer { ty.trim_end().to_string() } else { words.join(" ") };
    word.then_some((ty, name))
}

/// `variants(source, name, asm)`: the run the target copies as a block, as one record.
pub fn variants(source: &[char], name: &[char], asm: &str) -> Vec<(Text, Text)> {
    let none = vec![];
    let Some((start, end)) = run(asm) else { return none };
    let Some(part) = view(source, name) else { return none };
    let c = &part.clean;
    let function = st(name);
    let words = format!("{function}_words");
    let record = format!("{function}_words_t");
    let text = st(c);
    if re(&format!(r"\b(?:{}|{})\b", st(&escape(&cs(&words))), st(&escape(&cs(&record))))).search(&cs(&text), 0).is_some() {
        return none;
    }
    let mention = re(&format!(r"(?<![\w.>]){}\s*\(", st(&escape(name))));
    let mut definition = None;
    let mut prototypes = vec![];
    let mut calls = vec![];
    for found in finditer(&mention, c, 0, c.len()) {
        let (at, stop) = span(&found, 0);
        let Some((close, parameters)) = items(c, stop - 1) else { return none };
        let after = (close + 1..c.len()).find(|&i| !c[i].is_whitespace()).map(|i| c[i]);
        if stop - 1 < part.opening && after == Some('{') {
            definition = Some((at, parameters));
        } else if at > part.opening && at < part.end {
            calls.push(parameters);
        } else if after == Some(';') {
            prototypes.push((at, parameters));
        } else {
            return none;
        }
    }
    let Some((head, parameters)) = definition else { return none };
    if parameters.len() < end {
        return none;
    }
    let mut members = vec![];
    for &(a, b) in &parameters[..end] {
        // A float or a wider value before the run would shift the words.
        match word_parameter(&st(&c[a..b])) {
            Some(member) => members.push(member),
            None => return none,
        }
    }
    let members = &members[start..];
    let names: Vec<&str> = members.iter().map(|m| m.1.as_str()).collect();
    let body = (part.opening + 1, part.end - 1);
    for n in &names {
        // Its address, or a local or member of another record by the same name.
        let taken = re(&format!(r"(?<![\w&\])])(?<![\w\])]\s)&\s*{n}\b|(?:^|[;{{}}])\s*(?!return\b)(?:{IDENT}\s+)+\**\s*{n}\b"));
        if taken.search(&c[body.0..body.1], 0).is_some() {
            return none;
        }
    }
    let whole = |arguments: &[(usize, usize)]| arguments.len() >= end && names.iter().enumerate().all(|(k, n)| st(&c[arguments[start + k].0..arguments[start + k].1]) == *n);
    let replaced = |list: &[(usize, usize)], with: &str| -> Edit { (list[start].0, list[end - 1].1, cs(with)) };
    let mut edits: Vec<Edit> = vec![];
    // Calls that hand the run on.
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let mut passed: Vec<(usize, usize)> = vec![];
    for found in finditer(&call, c, body.0, body.1) {
        let callee = st(group(c, &found, 1));
        if matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof") {
            continue;
        }
        let Some((_, arguments)) = items(c, span(&found, 0).1 - 1) else { return none };
        if !whole(&arguments) {
            continue;
        }
        if callee != function {
            let declared = re(&format!(r"(?<![\w.>]){}\s*\(", st(&escape(&cs(&callee)))));
            if finditer(&declared, c, 0, part.opening).len() > 0 {
                return none;
            }
        }
        edits.push(replaced(&arguments, &words));
        passed.push((arguments[start].0, arguments[end - 1].1));
    }
    // A call of this function must be one of those.
    if passed.is_empty() || !calls.iter().all(|a| whole(a)) {
        return none;
    }
    for n in &names {
        let uses = re(&format!(r"(?<![\w.>]){n}\b"));
        for m in finditer(&uses, c, body.0, body.1) {
            let (a, b) = span(&m, 0);
            if !passed.iter().any(|&(x, y)| a >= x && a < y) {
                edits.push((a, b, cs(&format!("{words}.{n}"))));
            }
        }
    }
    let parameter = format!("{record} {words}");
    edits.push(replaced(&parameters, &parameter));
    for (_, list) in &prototypes {
        if list.len() != parameters.len() {
            return none;
        }
        edits.push(replaced(list, &parameter));
    }
    // The record, before the first line that names it.
    let first = prototypes.iter().map(|p| p.0).chain([head]).min().unwrap_or(head);
    let line = (0..first).rev().find(|&i| c[i] == '\n').map_or(0, |i| i + 1);
    let fields: String = members.iter().map(|(ty, n)| if ty.ends_with('*') { format!("    {ty}{n};\n") } else { format!("    {ty} {n};\n") }).collect();
    edits.push((line, line, cs(&format!("typedef struct {{\n{fields}}} {record};\n\n"))));
    edits.sort_by_key(|e| (e.0, e.1));
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_parameter_run_record.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &st(&text(a[2]))), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void walk(Node *n, s32 unused, volatile s32 a, volatile s32 b, volatile s32 c, volatile s32 d, volatile s32 e, volatile s32 f, s32 px);\n\nvoid walk(Node *n, s32 unused, volatile s32 a, volatile s32 b, volatile s32 c, volatile s32 d, volatile s32 e, volatile s32 f, s32 px) {\n    if (n->next != 0) {\n        a += n->x;\n        walk(n->next, unused, a, b, c, d, e, f, px);\n    }\n}\n";

    fn asm(copies: bool, home: bool) -> String {
        let mut rows = vec!["addiu $sp, $sp, -0x50".to_string()];
        if home {
            rows.extend(["sw $a2, 0x58($sp)".into(), "sw $a3, 0x5C($sp)".into()]);
        }
        for k in 0..4 {
            rows.push(format!("lw $t{k}, {:#x}($sp)", 0x60 + 4 * k));
            if !copies {
                rows.push(format!("sw $t{k}, {:#x}($sp)", 0x10 + 4 * k));
            }
        }
        if copies {
            rows.extend((0..4).map(|k| format!("sw $t{k}, {:#x}($sp)", 0x10 + 4 * k)));
        }
        rows.iter().map(|r| format!("/* 0 80000000 0 */  {r}\n")).collect()
    }

    fn kids(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("walk"), asm).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_copied_run_becomes_a_record() {
        let k = kids(SRC, &asm(true, true));
        assert_eq!(k.len(), 1);
        assert!(k[0].starts_with("typedef struct {\n    s32 a;\n    s32 b;\n"), "{}", k[0]);
        assert!(k[0].contains("s32 f;\n} walk_words_t;\n\nvoid walk(Node *n, s32 unused, walk_words_t walk_words, s32 px);"), "{}", k[0]);
        assert!(k[0].contains("walk_words.a += n->x;\n        walk(n->next, unused, walk_words, px);"), "{}", k[0]);
    }

    #[test]
    fn without_the_block_copy_nothing() {
        assert!(kids(SRC, &asm(false, true)).is_empty());
        // Only the stack words, when the registers are not put in memory: the run is another one.
        assert!(kids(SRC, &asm(true, false))[0].contains("volatile s32 b, walk_words_t walk_words, s32 px)"));
    }

    #[test]
    fn other_uses_are_left_alone() {
        let asm = asm(true, true);
        assert!(kids(&SRC.replace("a += n->x;", "g(&a);"), &asm).is_empty());
        assert!(kids(&SRC.replace("unused, a, b, c,", "unused, b, a, c,"), &asm).is_empty());
        assert!(kids(&SRC.replace("volatile s32 d", "f32 d"), &asm).is_empty());
        assert!(kids(&format!("void other(Node *n);\n{}", SRC.replace("walk(n->next, unused", "other(n->next, unused")), &asm).is_empty());
    }
}
