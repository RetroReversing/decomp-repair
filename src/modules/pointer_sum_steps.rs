//! A pointer local assigned a whole sum in one statement, written as the steps that build it on the local itself:
//! `d = (s16 *) ((u8 *) (p + a->n) + a->off) + k * a->stride;` becomes
//! `d = p; d += a->n; d = (s16 *) ((u8 *) d + a->off); d += k * a->stride;`.
//!
//! An N64 game's two-animation blend (SN64 gcc 2.7.2 `-O2`, 206 instructions) keeps one animation's frame pointer in
//! `$s7` and the parameter in `$fp`; written as one expression, the frame pointer has three references and is spilled,
//! the parameter takes `$s7` and a loop cursor `$fp` (4828). Each step is one more set and one more use of the local,
//! so global.c's priority (`floor_log2 (refs) * refs / live`) rises from 0.095 to 0.182, just above the parameter's
//! 0.181: the target's registers come back, and with the other animation's pointer written the same way it was 180
//! (a parameter copy away from exact). Either pointer alone was 2415 or worse, so the child with every statement
//! stepped is offered beside one child per statement.
//!
//! The rewrite is exact C: the base is a pointer of the local's own element type, every `+`/`-` term is added in the
//! same units, and a byte step `(T *) ((U *) x + n)` stays a byte step on the local. A statement whose sum names the
//! local, calls a function or assigns is left alone.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "pointer_sum_steps";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn trim(t: &[char]) -> &[char] {
    let mut a = 0;
    let mut b = t.len();
    while a < b && t[a].is_whitespace() {
        a += 1;
    }
    while b > a && t[b - 1].is_whitespace() {
        b -= 1;
    }
    &t[a..b]
}

fn is_ident(t: &[char]) -> bool {
    !t.is_empty() && !t[0].is_ascii_digit() && t.iter().all(|&c| is_word(c))
}

/// The index of the bracket matching the opening one at `i`, or `None`.
fn matching(t: &[char], i: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in t.iter().enumerate().skip(i) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// `t` without the parentheses that wrap all of it.
fn unwrap(t: &[char]) -> &[char] {
    let mut t = trim(t);
    while t.first() == Some(&'(') && matching(t, 0) == Some(t.len() - 1) {
        t = trim(&t[1..t.len() - 1]);
    }
    t
}

/// Whether `word` occurs in `t` as a whole identifier.
fn mentions(t: &[char], word: &[char]) -> bool {
    let n = word.len();
    n > 0
        && t.len() >= n
        && (0..=t.len() - n).any(|i| {
            t[i..i + n] == *word && (i == 0 || !is_word(t[i - 1])) && (i + n == t.len() || !is_word(t[i + n]))
        })
}

/// The last binary `+` or `-` outside brackets, splitting `t` into `left op right` (C's left-associative sum), or
/// `None` when `t` has an operator of lower precedence outside brackets (then it is not a plain sum).
fn split_sum(t: &[char]) -> Option<(&[char], char, &[char])> {
    let mut depth = 0i32;
    let mut last = None;
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        let next = t.get(i + 1).copied();
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth > 0 => {}
            '-' if next == Some('>') => i += 1,
            '+' | '-' => {
                if next == Some(c) || next == Some('=') {
                    return None;
                }
                let prev = t[..i].iter().rev().find(|c| !c.is_whitespace()).copied();
                if prev.is_some_and(|p| is_word(p) || p == ')' || p == ']') {
                    last = Some(i);
                }
            }
            '?' | ':' | '|' | '^' | '&' | ',' | '=' | '<' | '>' | '!' => return None,
            _ => {}
        }
        i += 1;
    }
    let i = last?;
    Some((trim(&t[..i]), t[i], trim(&t[i + 1..])))
}

/// `(T *) x` with `x` one operand (a bracketed group or a name): the element type `T` (words joined by one space)
/// and `x`.
fn cast_of(t: &[char]) -> Option<(String, &[char])> {
    let t = trim(t);
    if t.first() != Some(&'(') {
        return None;
    }
    let close = matching(t, 0)?;
    let inside: String = t[1..close].iter().collect();
    let ty = inside.trim().strip_suffix('*')?.trim().to_string();
    let words: Vec<&str> = ty.split_whitespace().collect();
    if words.is_empty() || !words.iter().all(|w| is_ident(&cs(w))) {
        return None;
    }
    let rest = trim(&t[close + 1..]);
    let one_operand = is_ident(rest) || (rest.first() == Some(&'(') && matching(rest, 0) == Some(rest.len() - 1));
    one_operand.then(|| (words.join(" "), rest))
}

/// The element type `name` was declared with as a one-level pointer (`T *name` in a parameter list or a declaration)
/// in `clean[..before]`, the last declaration first.
fn pointer_type(clean: &[char], name: &[char], before: usize) -> Option<String> {
    let n = name.len();
    let mut found = None;
    let mut i = 0;
    while i + n <= before {
        let whole = clean[i..i + n] == *name
            && (i == 0 || !is_word(clean[i - 1]))
            && (i + n == clean.len() || !is_word(clean[i + n]));
        if whole {
            if let Some(ty) = declared_at(clean, i, n) {
                found = Some(ty);
            }
        }
        i += 1;
    }
    found
}

fn declared_at(clean: &[char], at: usize, n: usize) -> Option<String> {
    let after = clean[at + n..].iter().find(|c| !c.is_whitespace()).copied()?;
    if !matches!(after, ';' | ',' | '=' | ')' | '[') {
        return None;
    }
    let mut j = at;
    while j > 0 && clean[j - 1].is_whitespace() {
        j -= 1;
    }
    if j == 0 || clean[j - 1] != '*' {
        return None;
    }
    j -= 1;
    while j > 0 && clean[j - 1].is_whitespace() {
        j -= 1;
    }
    if j == 0 || !is_word(clean[j - 1]) {
        return None;
    }
    // The type's words, back to the `(`, `,`, `;`, `{` or `}` the declaration starts after.
    let mut k = j;
    while k > 0 && (is_word(clean[k - 1]) || clean[k - 1] == ' ' || clean[k - 1] == '\t' || clean[k - 1] == '\n') {
        k -= 1;
    }
    if k > 0 && !matches!(clean[k - 1], '(' | ',' | ';' | '{' | '}') {
        return None;
    }
    let ty: String = clean[k..j].iter().collect();
    let words: Vec<&str> = ty.split_whitespace().filter(|w| !matches!(*w, "register" | "static" | "const")).collect();
    let refused = ["return", "case", "goto", "sizeof", "else", "volatile", "extern", "typedef", "struct", "union", "enum"];
    if words.is_empty() || words.iter().any(|w| refused.contains(w)) {
        return None;
    }
    Some(words.join(" "))
}

/// The steps that leave `v` holding `e`, whose type is `ty *`: `v = base;`, then `v += term;` for each term of the
/// sum and `v = (ty *) ((U *) v + term);` for each byte step. `None` when `e` is not such a sum.
fn steps(e: &[char], v: &str, ty: &str, clean: &[char], at: usize) -> Option<Vec<String>> {
    let e = unwrap(e);
    if is_ident(e) {
        return (pointer_type(clean, e, at).as_deref() == Some(ty)).then(|| vec![format!("{v} = {};", st(e))]);
    }
    if let Some((left, op, right)) = split_sum(e) {
        let mut out = steps(left, v, ty, clean, at)?;
        out.push(format!("{v} {op}= {};", st(right)));
        return Some(out);
    }
    let (cast, inner) = cast_of(e)?;
    if cast != ty {
        return None;
    }
    let (left, op, right) = split_sum(unwrap(inner))?;
    let (byte, base) = cast_of(unwrap(left))?;
    if byte == ty {
        return None;
    }
    let mut out = steps(base, v, ty, clean, at)?;
    out.push(format!("{v} = ({ty} *) (({byte} *) {v} {op} {});", st(right)));
    Some(out)
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// A statement `v = e;` that can be written in steps: its span in the source and the replacement text.
struct Site {
    start: usize,
    end: usize,
    text: String,
    steps: usize,
}

fn sites(source: &[char], clean: &[char], open: usize, close: usize) -> Vec<Site> {
    let mut out = vec![];
    let mut i = open + 1;
    while i < close {
        // A statement starts after `;`, `{` or `}`: never the lone body of an `if`, `else` or loop header.
        let starts = is_word(clean[i]) && !is_word(clean[i - 1]) && {
            let prev = clean[..i].iter().rev().find(|c| !c.is_whitespace()).copied();
            matches!(prev, Some(';' | '{' | '}'))
        };
        if !starts {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < close && is_word(clean[j]) {
            j += 1;
        }
        let v = &clean[i..j];
        let mut k = j;
        while k < close && clean[k].is_whitespace() {
            k += 1;
        }
        if k + 1 >= close || clean[k] != '=' || clean[k + 1] == '=' {
            i = j;
            continue;
        }
        let Some(semi) = (k + 1..close).find(|&m| clean[m] == ';') else { break };
        let e = &clean[k + 1..semi];
        let calls = (1..e.len()).any(|m| e[m] == '(' && {
            let mut p = m;
            while p > 0 && e[p - 1].is_whitespace() {
                p -= 1;
            }
            p > 0 && is_word(e[p - 1]) && {
                let mut q = p;
                while q > 0 && is_word(e[q - 1]) {
                    q -= 1;
                }
                st(&e[q..p]) != "sizeof"
            }
        });
        let unsafe_text = calls || e.contains(&'=') || e.contains(&'{') || mentions(e, v);
        if !unsafe_text && is_ident(v) {
            if let Some(ty) = pointer_type(clean, v, i) {
                let name = st(v);
                // The source's own text for the terms (the clean copy blanks comments and strings in place).
                let original = &source[k + 1..semi];
                if let Some(list) = steps(original, &name, &ty, clean, i).filter(|l| l.len() > 2) {
                    let line_start = source[..i].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                    let indent: String = source[line_start..i].iter().take_while(|c| c.is_whitespace()).collect();
                    let n = list.len();
                    out.push(Site { start: i, end: semi + 1, text: list.join(&format!("\n{indent}")), steps: n });
                }
            }
        }
        i = semi + 1;
    }
    out
}

fn apply(source: &[char], chosen: &[&Site]) -> Text {
    let mut out = source.to_vec();
    let mut sorted: Vec<&&Site> = chosen.iter().collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.start));
    for site in sorted {
        out.splice(site.start..site.end, site.text.chars()).for_each(drop);
    }
    out
}

/// One child per statement written in steps (the longest sums first), then one with every such statement.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if part.source.len() != part.clean.len() {
        return vec![];
    }
    let close = part.end.saturating_sub(1);
    let mut found = sites(source, &part.clean, part.opening, close);
    if found.is_empty() {
        return vec![];
    }
    found.sort_by_key(|s| (std::cmp::Reverse(s.steps), s.start));
    let mut out = vec![];
    if found.len() > 1 {
        let all: Vec<&Site> = found.iter().collect();
        out.push((cs(FAMILY), apply(source, &all)));
    }
    for site in found.iter().take(LIMIT - out.len()) {
        out.push((cs(FAMILY), apply(source, &[site])));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_sum_steps.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    // No `\` line continuations here: they would drop the statements' indentation.
    const BLEND: &str = concat!(
        "typedef struct { u16 n; u16 off; u16 stride; s16 idx[1]; } A;\n",
        "void f(A *a, A *b, s32 ta, s32 tb) {\n    s16 *ia = a->idx;\n    s16 *ib = b->idx;\n    s16 *da;\n",
        "    u8 *bits;\n    s16 *db;\n    s32 fa = ta >> 16;\n    s32 fb = tb >> 16;\n\n",
        "    da = (s16 *) ((u8 *) (ia + a->n) + a->off) + fa * a->stride;\n",
        "    bits = (u8 *) a + (a->n * 2 + 0xC);\n",
        "    db = (s16 *) ((u8 *) (ib + b->n) + b->off) + fb * b->stride;\n    use(da, db, bits);\n}\n"
    );

    #[test]
    fn writes_both_frame_pointers_in_steps_together_and_alone() {
        let out = run(BLEND);
        let a_steps = "    da = ia;\n    da += a->n;\n    da = (s16 *) ((u8 *) da + a->off);\n    da += fa * a->stride;\n";
        let b_steps = "    db = ib;\n    db += b->n;\n    db = (s16 *) ((u8 *) db + b->off);\n    db += fb * b->stride;\n";
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains(a_steps) && out[0].contains(b_steps), "{}", out[0]);
        assert!(out[1].contains(a_steps) && out[1].contains("db = (s16 *) ((u8 *) (ib + b->n)"), "{}", out[1]);
        assert!(out[2].contains(b_steps) && out[2].contains("da = (s16 *) ((u8 *) (ia + a->n)"), "{}", out[2]);
        // The byte pointer's sum starts from the record, not an `u8 *`, so it stays one expression.
        assert!(out.iter().all(|c| c.contains("bits = (u8 *) a + (a->n * 2 + 0xC);")));
    }

    #[test]
    fn plain_sums_and_differences_step_in_the_pointer_s_units() {
        let out = run("void f(s32 *p, s32 i, s32 k) {\n    s32 *q;\n    q = p + i - k * 2;\n    g(q);\n}\n");
        assert_eq!(out, vec!["void f(s32 *p, s32 i, s32 k) {\n    s32 *q;\n    q = p;\n    q += i;\n    q -= k * 2;\n    g(q);\n}\n"]);
    }

    #[test]
    fn leaves_sums_it_cannot_rewrite_exactly() {
        // The base is another type's pointer: stepping the local would scale by the wrong size.
        assert!(run("void f(u8 *p, s32 i, s32 k) {\n    s32 *q;\n    q = (s32 *) (p + i) + k;\n    g(q);\n}\n").is_empty());
        // The local is read in its own sum, a call is in it, or the statement is the lone body of an `if`.
        assert!(run("void f(s32 *p, s32 i) {\n    s32 *q = p;\n    q = q + i + 1;\n    g(q);\n}\n").is_empty());
        assert!(run("void f(s32 *p, s32 i) {\n    s32 *q;\n    q = p + h(i) + 1;\n    g(q);\n}\n").is_empty());
        assert!(run("void f(s32 *p, s32 i) {\n    s32 *q;\n    if (i) q = p + i + 1;\n    g(q);\n}\n").is_empty());
        // An integer sum is not a pointer step, and one term alone is no chain.
        assert!(run("void f(s32 i, s32 k) {\n    s32 n;\n    n = i + k + 1;\n    g(n);\n}\n").is_empty());
        assert!(run("void f(s32 *p, s32 i) {\n    s32 *q;\n    q = p + i;\n    g(q);\n}\n").is_empty());
    }
}
