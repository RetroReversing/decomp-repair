//! Rust-only repair: a sum the function has just stored into a field and uses again, read back from that field, with
//! the other places that spell the sum out reading the local that already holds it:
//!
//! ```text
//! end = a + n;                                 end = a + n;
//! do {                                         do {
//!     if (r->at + r->len >= (a + n)) {             if (r->at + r->len >= (end)) {
//!         b->at = end;                    ->           b->at = end;
//!         b->cur = end;                                b->cur = end;
//!         b->len = r->at + r->len - end;               b->len = r->at + r->len - b->at;
//! ```
//!
//! Case: an 82-instruction N64 free-list allocator (SN GCC 2.7.2 build 0004, `-G0 -mips3 -O2`), 70 -> 0. The target
//! copies the sum's saved register just before the subtraction (`move $a0, $s3; ...; subu $v0, $v0, $a0`) and compares
//! with the saved register itself. Either half alone scores 105, worse than the start, so the pair is one child here.
//!
//! What the dumps show (`-da`): cse replaces a read of the field stored *last* with the stored register, so nothing is
//! left to copy (`b->cur` here: 105). It keeps the load of a field with another store after it. That load stays in
//! every dump up to `.lreg`, and in `.greg` it has become the move from the register the store left the value in. The
//! second spelling of the sum in the loop's test is a second value moved out of the loop, with a register of its own.
//!
//! `stored_field_reread` reads a field back in a later assignment to a local, at the function's top level only; here
//! the use is another field's store inside a loop. A stored sum with no local (`b->at = a + n; ... - (a + n)`) is read
//! back the same way. Proposals; the byte judge decides (a store in between through another pointer could alias the field).
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_sum_readback",
    families: &["stored_sum_readback"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stored_sum_readback";
const LIMIT: usize = 10;

/// `dst = value;` on its own: the spans of both sides. `run` numbers the straight stretch of statements it is in.
struct Assignment {
    dst: (usize, usize),
    value: (usize, usize),
    run: usize,
}

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn squeezed(chars: &[char]) -> String {
    chars.iter().filter(|c| !c.is_whitespace()).collect()
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_name(chars: &[char]) -> bool {
    chars.first().is_some_and(|c| is_word(*c) && !c.is_ascii_digit()) && chars.iter().all(|c| is_word(*c))
}

fn names(chars: &[char]) -> Vec<String> {
    finditer(&re(&format!(r"\b{IDENT}")), chars, 0, chars.len()).iter().map(|hit| text(group(chars, hit, 0))).collect()
}

/// A sum of plain names and numbers: no memory read, call or cast, so it has one value while its names keep theirs.
fn is_sum(chars: &[char]) -> bool {
    let sum = re(&format!(r"^(?:{IDENT}|\d\w*)(?:\s*[-+]\s*(?:{IDENT}|\d\w*))+$"));
    sum.search(chars, 0).is_some() && !names(chars).is_empty()
}

/// The top-level `=` of a plain assignment in `clean[start..end]`; `None` for a compound one, a comparison, a comma or a
/// declaration's initializer.
fn split(clean: &[char], start: usize, end: usize) -> Option<((usize, usize), (usize, usize))> {
    let mut depth = 0i32;
    let mut found = None;
    for i in start..end {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => return None,
            '=' if clean.get(i + 1) == Some(&'=') || clean[i - 1] == '=' => {}
            '=' if matches!(clean[i - 1], '<' | '>' | '!') && !(clean[i - 1] == clean[i - 2]) => {}
            '=' if depth > 0 || found.is_some() || "+-*/%&|^<>".contains(clean[i - 1]) => return None,
            '=' => found = Some(i),
            '+' | '-' if clean.get(i + 1) == Some(&clean[i]) => return None,
            _ => {}
        }
    }
    let at = found?;
    let dst = (start, start + rstrip(&clean[start..at]).len());
    let from = (at + 1..end).find(|&i| !clean[i].is_whitespace())?;
    let mut value = (from, from + rstrip(&clean[from..end]).len());
    // `x = (a + b);` stores the sum too.
    while clean[value.0] == '(' && close_paren(clean, value.0) == Some(value.1) {
        value = (value.0 + 1, value.1 - 1);
    }
    let left = &clean[dst.0..dst.1];
    // A label can be jumped to, and an `else` arm is not always run.
    if left.contains(&':') || re(r"^(?:else|do)\b").search(left, 0).is_some() {
        return None;
    }
    let field = left.first() == Some(&'*') || left.contains(&'[') || text(left).contains("->") || left.contains(&'.')
        || text(left).starts_with("M2C_FIELD(");
    (is_name(left) || field).then_some((dst, value))
}

fn calls(chars: &[char]) -> bool {
    finditer(&re(&format!(r"\b({IDENT})\s*\(")), chars, 0, chars.len())
        .iter()
        .any(|hit| !matches!(text(group(chars, hit, 1)).as_str(), "M2C_FIELD" | "sizeof"))
}

/// The plain assignments of `clean[opening + 1..end]`. A brace, a label, a call or any other statement ends a run.
fn assignments(clean: &[char], opening: usize, end: usize) -> Vec<Assignment> {
    let mut out = vec![];
    let (mut run, mut depth, mut start) = (0usize, 0i32, opening + 1);
    for i in opening + 1..end {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' => {
                run += 1;
                start = i + 1;
            }
            ';' if depth == 0 => {
                let from = (start..i).find(|&at| !clean[at].is_whitespace()).unwrap_or(i);
                let one = (from < i && !calls(&clean[from..i])).then(|| split(clean, from, i)).flatten();
                match one {
                    Some((dst, value)) => out.push(Assignment { dst, value, run }),
                    None => run += 1,
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

/// Where `clean[lo..hi]` spells `what` (a name or a sum) as a whole operand: a neighbouring `+`, `-`, `*`, cast or `->`
/// would take part of a sum.
fn spelled(clean: &[char], lo: usize, hi: usize, what: &[char]) -> Vec<(usize, usize)> {
    let tokens = re(r"\w+|[-+]");
    let shape: Vec<String> = finditer(&tokens, what, 0, what.len())
        .iter()
        .map(|hit| text(group(what, hit, 0)))
        .map(|token| if token == "+" { r"\+".to_string() } else { token })
        .collect();
    let sum = shape.len() > 1;
    finditer(&re(&format!(r"(?<![\w.])(?<!->){}(?!\w)", shape.join(r"\s*"))), clean, lo, hi)
        .iter()
        .map(|hit| span(hit, 0))
        .filter(|&(a, b)| {
            let before = clean[lo..a].iter().rev().find(|c| !c.is_whitespace());
            let after = clean[b..].iter().find(|c| !c.is_whitespace());
            !sum || before.map_or(true, |c| "(,=<>|&^?:".contains(*c)) && after.is_some_and(|c| "),;=<>!|&^?:".contains(*c))
        })
        .collect()
}

/// Whether `name` is set anywhere in `clean[lo..hi]`.
fn set_in(clean: &[char], lo: usize, hi: usize, name: &str) -> usize {
    let set = format!(
        r"(?<![\w.])(?<!->)(?:{name}\s*(?:[-+*/%|&^]|<<|>>)?=(?!=)|{name}\s*(?:\+\+|--)|(?:\+\+|--)\s*{name}\b)"
    );
    finditer(&re(&set), clean, lo, hi).len()
}

/// The edits that make every later spelling of a local's sum read the local: `name = <sum>;` is its only assignment, each
/// spelling is inside the block it is set in with no label between, and nothing sets the sum's names again.
fn shared(clean: &[char], opening: usize, end: usize, one: &Assignment) -> Vec<Edit> {
    let name = &clean[one.dst.0..one.dst.1];
    let value = &clean[one.value.0..one.value.1];
    let body = &clean[opening + 1..end];
    if !is_name(name) || !is_sum(value) || set_in(clean, opening, end, &text(name)) != 1 || address_taken(body, name) {
        return vec![];
    }
    // A narrow, floating or 64-bit local does not hold the sum the other spelling computes.
    let word_type = r"(?:[su]32|(?:unsigned\s+|signed\s+)?(?:int|long)|unsigned)";
    let declared = re(&format!(r"\b{word_type}\s+(?:\w+\s*,\s*)*{}\s*[,;]", text(name)));
    if finditer(&declared, clean, opening, one.dst.0).is_empty() {
        return vec![];
    }
    if names(value).iter().any(|word| set_in(clean, one.dst.0, end, word) > 0 || address_taken(body, &cs(word))) {
        return vec![];
    }
    let mut depth = 0i32;
    let mut stop = one.value.1;
    while stop < end {
        match clean[stop] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            break;
        }
        stop += 1;
    }
    let label = re(&format!(r"[;{{}}]\s*(?:case\b[^;{{}}]*|{IDENT}\s*):"));
    if let Some(hit) = finditer(&label, clean, one.value.1, stop).first() {
        stop = span(hit, 0).0;
    }
    spelled(clean, one.value.1, stop, value).into_iter().map(|(a, b)| (a, b, name.to_vec())).collect()
}

/// Each `(stored value, edits)` that reads a stored field back in a later statement of the same straight stretch.
fn read_backs(source: &[char], clean: &[char], list: &[Assignment]) -> Vec<(Vec<char>, Vec<Edit>)> {
    let mut out = vec![];
    for (at, store) in list.iter().enumerate() {
        let field = &clean[store.dst.0..store.dst.1];
        let value = &clean[store.value.0..store.value.1];
        if is_name(field) || !(is_name(value) || is_sum(value)) {
            continue;
        }
        let mut held = names(field);
        held.extend(names(value));
        for later in list[at + 1..].iter().take_while(|later| later.run == store.run) {
            let used = spelled(clean, later.value.0, later.value.1, value);
            // `x = value;` alone is the same store again, not a use of it.
            if squeezed(&clean[later.value.0..later.value.1]) != squeezed(value) && !used.is_empty() {
                let mut read = source[store.dst.0..store.dst.1].to_vec();
                if read[0] == '*' {
                    // `x / *p` would open a comment.
                    read = [vec!['('], read, vec![')']].concat();
                }
                out.push((value.to_vec(), used.into_iter().map(|(a, b)| (a, b, read.clone())).collect()));
            }
            let dst = &clean[later.dst.0..later.dst.1];
            if squeezed(dst) == squeezed(field) || held.contains(&text(dst)) {
                break;
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(end) = close(clean, part.opening, '{', '}').map(|past| past - 1) else {
        return vec![];
    };
    let list = assignments(clean, part.opening, end);
    let sums: Vec<(&[char], Vec<Edit>)> = list
        .iter()
        .map(|one| (&clean[one.dst.0..one.dst.1], shared(clean, part.opening, end, one)))
        .filter(|(_, edits)| !edits.is_empty())
        .collect();
    let backs = read_backs(source, clean, &list);
    let mut children: Vec<Vec<Edit>> = vec![];
    // The pair first: each half alone can be worse than the source it starts from.
    for (value, back) in &backs {
        for (_, sum) in sums.iter().filter(|(local, _)| *local == &value[..]) {
            // The later statement may itself spell the sum out beside the local; the spans never overlap.
            children.push([sum.clone(), back.clone()].concat());
        }
    }
    // Then stored sums before stored names: a parameter stored and read all over would fill the limit.
    let (whole, plain): (Vec<_>, Vec<_>) = backs.into_iter().partition(|(value, _)| !is_name(value));
    children.extend(whole.into_iter().chain(plain).map(|(_, back)| back));
    children.extend(sums.into_iter().map(|(_, sum)| sum));
    children.truncate(LIMIT);
    children
        .into_iter()
        .map(|mut edits| {
            edits.sort();
            (cs(FAMILY), edit(source, &edits))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stored_sum_readback.variants" || a.len() < 2 {
        return None;
    }
    Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "u32 take(u32 a, s32 n) {\n    u32 end;\n    Node *r;\n    Node *b;\n\n    n = n + 3;\n    r = list;\n    end = a + n;\n    do {\n        if ((a >= r->at) && ((r->at + r->len) >= (a + n))) {\n            b = make();\n            b->at = end;\n            b->cur = end;\n            b->len = (s32) ((r->at + r->len) - end);\n            r->len = a - r->at;\n            return b->cur;\n        }\n        r = r->next;\n    } while (r != 0);\n    return 0;\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("take")).into_iter().map(|(_, child)| text(&child)).collect()
    }

    #[test]
    fn reads_the_field_back_and_shares_the_sum_in_one_child() {
        let found = children(SOURCE);
        let pair = SOURCE.replace(">= (a + n)", ">= (end)").replace("r->len) - end", "r->len) - b->at");
        assert_eq!(found[0], pair);
        // the last store's field, and each half on its own
        assert_eq!(found[1], pair.replace("- b->at)", "- b->cur)"));
        assert!(found.contains(&SOURCE.replace("r->len) - end", "r->len) - b->at")));
        assert!(found.contains(&SOURCE.replace(">= (a + n)", ">= (end)")));
        assert_eq!(found.len(), 5);
    }

    #[test]
    fn a_sum_with_no_local_is_read_back_too() {
        let source = "void take(Node *b, u32 a, s32 n) {\n    b->at = a + n;\n    b->len = b->top - (a + n);\n}\n";
        assert_eq!(children(source), vec![source.replace("- (a + n)", "- (b->at)")]);
        let wrapped = source.replace("at = a + n;", "at = (a + n);");
        assert_eq!(children(&wrapped), vec![wrapped.replace("- (a + n)", "- (b->at)")]);
        // `- a + n` is not the sum
        assert!(children(&source.replace("(a + n)", "a + n")).is_empty());
    }

    #[test]
    fn a_stored_sum_comes_before_a_stored_parameter() {
        let source = "void take(Node *b, Node *c, u32 a, s32 n) {\n    c->at = a;\n    b->at = a + n;\n    b->cur = a + n;\n    b->len = b->top - (a + n);\n}\n";
        assert_eq!(children(source)[0], source.replace("- (a + n)", "- (b->at)"));
    }

    #[test]
    fn a_dereference_keeps_its_own_parentheses() {
        let source = "void take(s32 *p, s32 *q, s32 v) {\n    *p = v;\n    *q = 100 /v;\n}\n";
        assert_eq!(children(source), vec![source.replace("/v", "/(*p)")]);
    }

    #[test]
    fn nothing_when_the_value_the_field_or_its_base_may_have_changed() {
        let source = "void take(Node *b, u32 v) {\n    b->at = v;\n    KEEP\n    b->len = b->top - v;\n}\n";
        assert_eq!(children(&source.replace("KEEP", "b->cur = 0;")).len(), 1);
        for between in ["b->at = 0;", "b = b->next;", "v = 3;", "v += 3;", "v++;", "touch();", "again:", "if (b->cur) b->cur = 0; else", "if (v) { b->cur = 0; }"] {
            assert!(children(&source.replace("KEEP", between)).is_empty(), "{between}");
        }
    }

    #[test]
    fn a_sum_is_shared_only_while_it_holds() {
        let sums = |source: &str| children(source).iter().any(|child| child.contains("(end)"));
        assert!(sums(SOURCE));
        assert!(!sums(&SOURCE.replace("r = r->next;", "r = r->next; a = a + 4;")));
        assert!(!sums(&SOURCE.replace("r = r->next;", "r = r->next; end = 0;")));
        assert!(!sums(&SOURCE.replace("r = r->next;", "r = r->next; move(&n);")));
        assert!(!sums(&SOURCE.replace("    do {", "    again:\n    do {")));
        assert!(!sums(&SOURCE.replace("u32 end;", "u16 end;")));
    }
}
