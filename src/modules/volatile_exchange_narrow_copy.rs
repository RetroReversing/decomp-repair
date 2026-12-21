//! Rust-only repair: an exchange of a global word (read the old value, store a new one that is read again) written
//! through a `volatile` pointer, the new value passing through a narrow copy.
//!
//! ```text
//! v = *(u16 *)(tbl + i * 6);          v = *(u16 *)(tbl + i * 6);
//! old = gMask;                        { volatile s32 *exch_p; u16 exch_narrow; s32 exch_wide;
//! gMask = v;                      ->    exch_p = &gMask; exch_narrow = v; exch_wide = exch_narrow;
//! return v & ~old;                      old = *exch_p; *exch_p = exch_wide; }
//!                                     return v & ~old;
//! ```
//!
//! It is what an inlined `static s32 swap(volatile s32 *reg, u16 mask)` expands to. The symptom is one missing
//! `move rB,rA` between the global's `lui` and its `lw`, `rB` stored and `rA` used afterwards.
//!
//! Why (SN GCC 2.7.2 `-O1`, a 23-instruction event-mask setter of an N64 game stuck at 15 for 57 attempts, 15 -> 0;
//! the measurements are this function's, the reading of the passes follows GCC 2.7.2's public source):
//! - cse replaces a same-mode copy `m = v` by `v`, so no spelling with word locals keeps the move. The widening of a
//!   `u16` local is not a copy to cse; combine turns it into a plain move later, knowing the high bits are zero.
//! - combine would then fold that move into the store, but it runs with `volatile_ok` off and never recognises an
//!   insn whose memory is volatile, so a volatile store keeps its register.
//! - the pointer puts the global's `lui` before the copy; by name the copy comes first.
//!
//! Each part alone is no better (from the plain form at 105: no `volatile` 105, no narrow copy 105, by name instead of
//! through the pointer 60, no wide local 215), so they are offered as one child.
//!
//! It declines unless the program stays the same: the new value must come straight from a `u8`/`u16` read, since the
//! narrow copy would truncate any other word.
use super::arm_flow_kit::{is_label, matching, units};
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "volatile_exchange_narrow_copy",
    families: &["volatile_exchange_narrow_copy"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "volatile_exchange_narrow_copy";
const LIMIT: usize = 4;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn ident(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && s.chars().all(is_word)
}

/// The identifiers and single punctuation characters of `text`.
fn tokens(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut in_word = false;
    for c in text.chars() {
        if is_word(c) {
            match out.last_mut() {
                Some(last) if in_word => last.push(c),
                _ => out.push(c.to_string()),
            }
            in_word = true;
        } else {
            in_word = false;
            if !c.is_whitespace() {
                out.push(c.to_string());
            }
        }
    }
    out
}

fn has(tokens: &[String], word: &str) -> bool {
    tokens.iter().any(|t| t == word)
}

fn is(tokens: &[String], want: &[&str]) -> bool {
    tokens.len() == want.len() && tokens.iter().zip(want).all(|(a, b)| a == b)
}

fn word_type(t: &str) -> bool {
    matches!(t, "s32" | "u32" | "int" | "long")
}

fn narrow_type(t: &str) -> bool {
    matches!(t, "u8" | "u16")
}

/// `(s32) x` / `(u32) x` -> `x`: a cast to a word changes nothing here.
fn uncast(mut t: &[String]) -> &[String] {
    while t.len() > 3 && t[0] == "(" && word_type(&t[1]) && t[2] == ")" {
        t = &t[3..];
    }
    t
}

/// `lhs = rhs ;` with a plain local on the left, split into its two sides.
fn assignment(t: &[String]) -> Option<(&str, &[String])> {
    if t.len() < 4 || !ident(&t[0]) || t[1] != "=" || t[2] == "=" || t.last().map(String::as_str) != Some(";") {
        return None;
    }
    Some((&t[0], &t[2..t.len() - 1]))
}

/// The type every `T name`, `T name[` or `T name =` declaration of `name` in the file agrees on.
fn declared_type(file: &[String], name: &str) -> Option<String> {
    let mut found: Option<String> = None;
    for k in 1..file.len().saturating_sub(1) {
        if file[k] != name || !matches!(file[k + 1].as_str(), ";" | "[" | "," | ":" | "=") {
            continue;
        }
        // walk back over `T a, b, name` to the type
        let mut j = k;
        while j >= 2 && file[j - 1] == "," && ident(&file[j - 2]) {
            j -= 2;
        }
        let ty = &file[j - 1];
        if !ident(ty) && ty != "*" {
            continue; // a use, not a declaration
        }
        if matches!(ty.as_str(), "return" | "case" | "goto" | "else" | "do") {
            continue;
        }
        if ty == "*" || found.as_ref().is_some_and(|f| f != ty) || file[k + 1] == ":" {
            return None;
        }
        found = Some(ty.clone());
    }
    found
}

/// The end of the bracket opened at `t[0]`, one past it.
fn balanced(t: &[String]) -> Option<usize> {
    let mut depth = 0i32;
    for (k, x) in t.iter().enumerate() {
        match x.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The unsigned narrow type `rhs` reads from memory, when the whole expression is that one read: `*(u16 *) e`,
/// `T[i]` of a `u16` array, or a `u16` member.
fn narrow_read(file: &[String], rhs: &[String]) -> Option<String> {
    let mut t = uncast(rhs);
    while t.first().map(String::as_str) == Some("(") && balanced(t) == Some(t.len()) {
        t = uncast(&t[1..t.len() - 1]);
    }
    if t.len() > 5 && t[0] == "*" && t[1] == "(" {
        let k = if t[2] == "volatile" { 3 } else { 2 };
        if narrow_type(&t[k]) && t[k + 1] == "*" && t.get(k + 2).map(String::as_str) == Some(")") {
            let rest = &t[k + 3..];
            let whole = rest.len() == 1 && ident(&rest[0]) || rest.first()? == "(" && balanced(rest) == Some(rest.len());
            return whole.then(|| t[k].clone());
        }
        return None;
    }
    // a postfix chain: `name` or `( .. )`, then `[ .. ]`, `. member`, `-> member`
    let mut k = if t.first()? == "(" { balanced(t)? } else if ident(&t[0]) { 1 } else { return None };
    let mut last = if k == 1 { t[0].clone() } else { String::new() };
    let mut indexed = false;
    while k < t.len() {
        if t[k] == "[" {
            k += balanced(&t[k..])?;
            indexed = true;
        } else {
            k += if t[k] == "." { 1 } else if t[k] == "-" && t.get(k + 1)? == ">" { 2 } else { return None };
            last = t.get(k)?.clone();
            indexed = false;
            k += 1;
        }
    }
    if last.is_empty() || t.len() == 1 || t.len() > 1 && indexed && !ident(&last) {
        return None;
    }
    declared_type(file, &last).filter(|ty| narrow_type(ty))
}

struct Exchange {
    old: String,
    global: String,
    value: String,
}

/// `old = G; G = v;`, either side of it spelled `*p` with `p` in `aliases`.
fn exchange(first: &[String], second: &[String], aliases: &[(String, String)]) -> Option<Exchange> {
    let named = |t: &[String]| -> Option<String> {
        match t {
            [g] if ident(g) => Some(g.clone()),
            [star, p] if star == "*" => aliases.iter().find(|(a, _)| a == p).map(|(_, g)| g.clone()),
            _ => None,
        }
    };
    let (old, read) = assignment(first)?;
    let global = named(uncast(read))?;
    let eq = second.iter().position(|t| t == "=")?;
    if second.last()? != ";" || named(&second[..eq])? != global {
        return None;
    }
    let value = match uncast(&second[eq + 1..second.len() - 1]) {
        [v] if ident(v) => v.clone(),
        _ => return None,
    };
    (old != value && old != global && value != global).then(|| Exchange { old: old.to_string(), global, value })
}

/// A block that is only an exchange through a pointer of its own:
/// `{ T *p; do { p = &G; } while (0); old = G; *p = v; }`, the fence optional.
fn wrapped(list: &[Vec<String>]) -> Option<Exchange> {
    let [decl, set, first, second] = list else { return None };
    let p = decl.get(decl.len().checked_sub(2)?)?;
    if decl.len() < 4 || decl[decl.len() - 3] != "*" || !decl[..decl.len() - 3].iter().all(|t| ident(t)) || !ident(p) {
        return None;
    }
    let at = set.iter().position(|t| t == "&")?;
    let global = set.get(at + 1)?;
    let inner = [p.as_str(), "=", "&", global.as_str(), ";"];
    let mut fenced = vec!["do", "{"];
    fenced.extend(inner);
    fenced.extend(["}", "while", "(", "0", ")", ";"]);
    let mut braced = vec!["{"];
    braced.extend(inner);
    braced.push("}");
    if !(is(set, &inner) || is(set, &fenced) || is(set, &braced)) {
        return None;
    }
    exchange(first, second, &[(p.clone(), global.clone())])
}

fn fresh(file: &[String], base: &str) -> String {
    let mut name = base.to_string();
    let mut n = 2;
    while has(file, &name) {
        name = format!("{base}_{n}");
        n += 1;
    }
    name
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(body_end) = matching(clean, part.opening) else { return vec![] };
    let text = |a: usize, b: usize| tokens(&clean[a..b].iter().collect::<String>());
    let file = text(0, clean.len());
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for open in part.opening..body_end {
        if out.len() >= LIMIT {
            break;
        }
        if clean[open] != '{' {
            continue;
        }
        let Some(close) = matching(clean, open) else { continue };
        let Some(list) = units(clean, open + 1, close) else { continue };
        let words: Vec<Vec<String>> = list.iter().map(|&(a, b)| text(a, b)).collect();
        for k in 1..list.len() {
            let (start, mut stop) = list[k];
            let found = if clean[start] == '{' {
                units(clean, start + 1, stop - 1)
                    .and_then(|inner| wrapped(&inner.iter().map(|&(a, b)| text(a, b)).collect::<Vec<_>>()))
            } else if k + 1 < list.len() {
                stop = list[k + 1].1;
                exchange(&words[k], &words[k + 1], &[])
            } else {
                None
            };
            let Some(Exchange { old, global, value }) = found else { continue };
            // without a later read the new value needs one register only, and there is no copy to recover
            if !has(&text(stop, body_end), &value) {
                continue;
            }
            // the exchange is one of a global word, not of a local
            let head = text(0, part.opening);
            let Some(ty) = declared_type(&head, &global).filter(|t| word_type(t)) else { continue };
            let body = text(part.opening, body_end);
            if declared_type(&body, &global).is_some() || !declared_type(&body, &value).is_some_and(|t| word_type(&t)) {
                continue;
            }
            // the statement that gave the value: the nearest one above, in this block, that names it
            let source_of = (0..k).rev().find(|&i| has(&words[i], &value) || is_label(clean, list[i].0, list[i].1));
            let Some((lhs, rhs)) = source_of.and_then(|i| assignment(&words[i])) else { continue };
            if lhs != value {
                continue;
            }
            let Some(narrow) = narrow_read(&file, rhs) else { continue };
            let (p, n, w) = (fresh(&file, "exch_p"), fresh(&file, "exch_narrow"), fresh(&file, "exch_wide"));
            let block = format!(
                "{{ volatile {ty} *{p}; {narrow} {n}; s32 {w}; {p} = (volatile {ty} *) &{global}; {n} = {value}; \
                 {w} = {n}; {old} = *{p}; *{p} = {w}; }}"
            );
            out.push((cs(FAMILY), edit(source, &[(start, stop, cs(&block))])));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_exchange_narrow_copy.variants" => {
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

    const HEAD: &str = "extern s32 gMask;\nextern char gTable[];\nextern u16 gWords[];\ntypedef struct { u16 on, off; s32 all; } Row;\n";
    const BLOCK: &str = "{ volatile s32 *exch_p; u16 exch_narrow; s32 exch_wide; exch_p = (volatile s32 *) &gMask; \
                         exch_narrow = v; exch_wide = exch_narrow; old = *exch_p; *exch_p = exch_wide; }";

    fn setter(read: &str, swap: &str, tail: &str) -> String {
        format!("{HEAD}s32 f(u32 i) {{\n    s32 old;\n    s32 v;\n\n    v = 0;\n    v = {read};\n    {swap}\n    {tail}\n}}\n")
    }

    #[test]
    fn the_exchange_goes_through_a_volatile_pointer_and_a_narrow_copy() {
        let out = texts(&setter("*(u16 *)((i * 6) + gTable)", "old = gMask;\n    gMask = v;", "return v & ~old;"));
        assert_eq!(out, [setter("*(u16 *)((i * 6) + gTable)", BLOCK, "return v & ~old;")]);
    }

    #[test]
    fn a_fenced_pointer_block_is_replaced_whole() {
        // the spelling the search had left behind: a fence around the address, the old value still read by name
        for set in ["do { pg_ = &gMask; } while (0);", "{ pg_ = &gMask; }", "pg_ = &gMask;"] {
            let swap = format!("{{ s32 *pg_; {set}\n    old = gMask;\n    *pg_ = (s32) v; }}");
            let out = texts(&setter("*(u16 *)((i * 6) + gTable)", &swap, "return v & ~old;"));
            assert_eq!(out, [setter("*(u16 *)((i * 6) + gTable)", BLOCK, "return v & ~old;")]);
        }
    }

    #[test]
    fn array_elements_and_members_are_narrow_reads_too() {
        for read in ["gWords[i * 3]", "((Row *) gTable)[i].on", "((Row *) gTable)[i].off"] {
            let out = texts(&setter(read, "old = gMask;\n    gMask = v;", "return v & ~old;"));
            assert_eq!(out, [setter(read, BLOCK, "return v & ~old;")], "{read}");
        }
    }

    #[test]
    fn a_value_that_may_not_fit_the_narrow_copy_is_left_alone() {
        for read in ["*(s32 *)((i * 6) + gTable)", "*(s16 *)((i * 6) + gTable)", "*(u16 *)(gTable) + i", "gWords[i] << 4",
                     "((Row *) gTable)[i].all", "i", "g(gWords[i])"] {
            assert!(texts(&setter(read, "old = gMask;\n    gMask = v;", "return v & ~old;")).is_empty(), "{read}");
        }
        // assigned again, or reached by a jump, between the read and the exchange
        for between in ["v += i;", "if (i) { v = i; }", "again:"] {
            let swap = format!("{between}\n    old = gMask;\n    gMask = v;");
            assert!(texts(&setter("gWords[i]", &swap, "return v & ~old;")).is_empty(), "{between}");
        }
    }

    #[test]
    fn it_needs_an_exchange_of_one_global_word_and_a_later_read() {
        assert!(texts(&setter("gWords[i]", "old = gMask;\n    gMask = v;", "return old;")).is_empty());
        assert!(texts(&setter("gWords[i]", "old = gMask;\n    gOther = v;", "return v & ~old;")).is_empty());
        assert!(texts(&setter("gWords[i]", "gMask = v;\n    old = gMask;", "return v & ~old;")).is_empty());
    }

    #[test]
    fn the_value_may_be_declared_with_its_first_value() {
        let src = setter("gWords[i]", "old = gMask;\n    gMask = v;", "return v & ~old;").replace("    s32 v;\n\n    v = 0;\n", "    s32 v = 0;\n");
        assert!(src.contains("s32 v = 0;"));
        assert_eq!(texts(&src).len(), 1);
    }

    #[test]
    fn its_own_child_is_a_fixed_point() {
        let out = texts(&setter("gWords[i]", "old = gMask;\n    gMask = v;", "return v & ~old;"));
        assert!(texts(&out[0]).is_empty());
    }
}
