//! Rust-only repair: a function-level pointer local that several sites reuse, split where a site sets it right before
//! its one use, and read at the other sites as an integer sum with the index first.
//!
//! ```text
//! s32 *p;                                     s32 *p;
//! ...                                         ...
//! p = tableA;                                 { u8 *p_site_1 = tableA;
//! q = i + (j * 0x44) + (u8 *) p;      ->      q = i + (j * 0x44) + p_site_1; }
//! ...                                         ...
//! if (c) { p = alt; } else { p = main; }      if (c) { p = alt; } else { p = main; }
//! r = k + (n * 4) + (u8 *) p;                 r = (u8 *)(k + (n * 4) + (s32) p);
//! ```
//!
//! m2c gives every table pointer of a long function one local. In GCC 2.8 that one pseudo spans every site, so the
//! global allocator keeps it out of the register the game's code uses there and builds the table's address in a
//! scratch register first (`lui $v0; addiu $a1, $v0, %lo(T)` where the game has `lui $a0; addiu $a0, $a0, %lo(T)`).
//! A site that sets the pointer just before its one use gets a block-local of its own (a local pseudo, tied to the
//! `%hi` temporary), and the sites that pick the table in an `if` keep the shared local but add it as the last operand
//! of an integer sum, so the `addu` has the index first (`addu $v1, $v1, $a0`) as the game's does. In a
//! 5,800-instruction N64 menu handler (SN GCC 2.8.1) neither edit moved the judge alone (3200); together they took it
//! to 3140, the message-log and name-table sites lining up with the game's.
//!
//! The local is declared at the top of the function as `TYPE *name;`. A split site is a statement `name = SYMBOL;`
//! followed in its block by one plain assignment that names the local once (as `(T *) name` or `name`) and nothing
//! after it in the block names the local. A sum site is an assignment `x = E + (T *) name;` with `E` free of
//! operators that bind looser than `+`. Children: both edits together, the splits alone, the sums alone.
use super::arm_flow_kit::{matching, skip_ws, units, word_at};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_site_local_split",
    families: &["pointer_site_local_split"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_site_local_split";
const LIMIT: usize = 6;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_alphabetic() || c == '_') && it.all(is_word)
}

/// Every whole-word occurrence of `word` in `clean[lo..hi]` (not after `.` or `->`).
fn occurrences(clean: &[char], lo: usize, hi: usize, word: &str) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    let mut i = lo;
    while i + w.len() <= hi {
        if clean[i..i + w.len()] == w[..]
            && (i == 0 || !is_word(clean[i - 1]) && clean[i - 1] != '.' && !(i >= 2 && clean[i - 2] == '-' && clean[i - 1] == '>'))
            && (i + w.len() >= clean.len() || !is_word(clean[i + w.len()]))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// `TYPE *name;` (one star, plain type words): (type, name).
fn pointer_decl(text: &str) -> Option<(String, String)> {
    let t = text.trim();
    let t = t.strip_suffix(';')?.trim();
    let star = t.find('*')?;
    if t[star + 1..].contains('*') || t.contains('=') || t.contains('[') || t.contains(',') || t.contains('(') {
        return None;
    }
    let ty = t[..star].trim();
    let name = t[star + 1..].trim();
    if !ident(name) || ty.is_empty() || !ty.split_whitespace().all(ident) {
        return None;
    }
    if ty.split_whitespace().any(|w| matches!(w, "return" | "goto" | "case" | "extern" | "static")) {
        return None;
    }
    Some((ty.split_whitespace().collect::<Vec<_>>().join(" "), name.to_string()))
}

/// A cast `(T *)` that ends right before `at` (white space allowed): (start of the `(`, `T`).
fn cast_before(clean: &[char], at: usize) -> Option<(usize, String)> {
    let mut j = at;
    while j > 0 && clean[j - 1].is_whitespace() {
        j -= 1;
    }
    if j == 0 || clean[j - 1] != ')' {
        return None;
    }
    let close = j - 1;
    let mut k = close;
    while k > 0 && clean[k - 1] != '(' {
        if matches!(clean[k - 1], ')' | ';' | '{' | '}') {
            return None;
        }
        k -= 1;
    }
    if k == 0 {
        return None;
    }
    let inner: String = clean[k..close].iter().collect();
    let inner = inner.trim();
    let ty = inner.strip_suffix('*')?.trim();
    if ty.is_empty() || ty.contains('*') || !ty.split_whitespace().all(ident) {
        return None;
    }
    Some((k - 1, ty.split_whitespace().collect::<Vec<_>>().join(" ")))
}

/// A plain assignment statement `lhs = rhs;` (no compound operator, no braces): the index of its `=`.
fn assignment_eq(clean: &[char], a: usize, b: usize) -> Option<usize> {
    if clean[b - 1] != ';' || clean[a..b].iter().any(|&c| c == '{' || c == '}') {
        return None;
    }
    let w = word_at(clean, a);
    if matches!(w.as_str(), "if" | "return" | "goto" | "while" | "for" | "do" | "switch" | "case" | "else") {
        return None;
    }
    let mut depth = 0i32;
    for i in a..b {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > a { clean[i - 1] } else { ' ' };
                if clean.get(i + 1) == Some(&'=') || "=!<>+-*/%&|^".contains(prev) {
                    return None;
                }
                return Some(i);
            }
            _ => {}
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(body_end) = matching(clean, part.opening) else { return vec![] };
    let Some(top) = units(clean, part.opening + 1, body_end) else { return vec![] };
    let text: String = source.iter().collect();
    let mut out = vec![];
    for &(da, db) in &top {
        let decl: String = clean[da..db].iter().collect();
        let Some((ptype, pname)) = pointer_decl(&decl) else { continue };
        let all = occurrences(clean, part.opening + 1, body_end, &pname);
        if all.len() < 4 {
            continue;
        }
        let mut n = 1;
        let mut split_edits: Vec<Edit> = vec![];
        let mut split_spans: Vec<(usize, usize)> = vec![];
        // Split sites: in every block, `p = SYM;` then one assignment naming p once, p unnamed after it.
        for k in part.opening..body_end {
            if clean[k] != '{' {
                continue;
            }
            let Some(close) = matching(clean, k) else { continue };
            let Some(list) = units(clean, k + 1, close) else { continue };
            for i in 0..list.len().saturating_sub(1) {
                let (a, b) = list[i];
                if word_at(clean, a) != pname {
                    continue;
                }
                let eq = skip_ws(clean, a + pname.chars().count());
                if clean.get(eq) != Some(&'=') || clean.get(eq + 1) == Some(&'=') || clean[b - 1] != ';' {
                    continue;
                }
                let rhs: String = clean[eq + 1..b - 1].iter().collect();
                let rhs = rhs.trim().to_string();
                if !ident(&rhs) || rhs == pname {
                    continue;
                }
                let (na, nb) = list[i + 1];
                if assignment_eq(clean, na, nb).is_none() {
                    continue;
                }
                let uses = occurrences(clean, na, nb, &pname);
                if uses.len() != 1 || !occurrences(clean, nb, close, &pname).is_empty() {
                    continue;
                }
                let at = uses[0];
                while text.contains(&format!("{pname}_site_{n}")) {
                    n += 1;
                }
                let local = format!("{pname}_site_{n}");
                n += 1;
                let (from, ty) = match cast_before(clean, at) {
                    Some((c, t)) => (c, t),
                    None => (at, ptype.clone()),
                };
                let mut stmt: String = source[na..from].iter().collect();
                stmt.push_str(&local);
                stmt.extend(source[at + pname.chars().count()..nb].iter());
                let block = format!("{{ {ty} *{local} = {rhs}; {stmt} }}");
                split_edits.push((a, nb, cs(&block)));
                split_spans.push((a, nb));
            }
        }
        // Sum sites: `x = E + (T *) p;` outside the split sites.
        let mut sum_edits: Vec<Edit> = vec![];
        for &at in &all {
            if split_spans.iter().any(|&(s, e)| s <= at && at < e) {
                continue;
            }
            let Some((cast, ty)) = cast_before(clean, at) else { continue };
            let after = skip_ws(clean, at + pname.chars().count());
            if clean.get(after) != Some(&';') {
                continue;
            }
            let mut j = cast;
            while j > 0 && clean[j - 1].is_whitespace() {
                j -= 1;
            }
            if j == 0 || clean[j - 1] != '+' || (j >= 2 && clean[j - 2] == '+') {
                continue;
            }
            let plus = j - 1;
            // Statement start: back to the previous `;`, `{` or `}`.
            let mut s = plus;
            while s > 0 && !matches!(clean[s - 1], ';' | '{' | '}') {
                s -= 1;
            }
            let s = skip_ws(clean, s);
            let Some(eq) = assignment_eq(clean, s, after + 1) else { continue };
            let e_text: String = clean[eq + 1..plus].iter().collect();
            if e_text.trim().is_empty() || e_text.chars().any(|c| "?:<>&|^=!,".contains(c)) {
                continue;
            }
            let src_e: String = source[eq + 1..plus].iter().collect();
            let repl = format!(" ({ty} *)({} + (s32) {pname})", src_e.trim());
            sum_edits.push((eq + 1, after, cs(&repl)));
        }
        let mut sets: Vec<Vec<Edit>> = vec![];
        if !split_edits.is_empty() && !sum_edits.is_empty() {
            sets.push(split_edits.iter().chain(sum_edits.iter()).cloned().collect());
        }
        if !split_edits.is_empty() {
            sets.push(split_edits.clone());
        }
        if !sum_edits.is_empty() {
            sets.push(sum_edits.clone());
        }
        for edits in sets {
            let child = edit(source, &edits);
            if child != source {
                out.push((cs(FAMILY), child));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_site_local_split.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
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

    const SOURCE: &str = "void f(void) {\n    s32 *p;\n    u8 *q;\n    if (a) {\n        p = logT;\n        q = i + (j * 0x44) + (u8 *) p;\n        *q = 1;\n    }\n    if (b) {\n        if (c) {\n            p = altT;\n        } else {\n            p = mainT;\n        }\n        q = k + (n * 4) + (u8 *) p;\n        *q = 2;\n    }\n}\n";

    #[test]
    fn both_edits_then_each_alone() {
        let out = texts(SOURCE);
        assert_eq!(out.len(), 3);
        assert_eq!(
            out[0],
            "void f(void) {\n    s32 *p;\n    u8 *q;\n    if (a) {\n        { u8 *p_site_1 = logT; q = i + (j * 0x44) + p_site_1; }\n        *q = 1;\n    }\n    if (b) {\n        if (c) {\n            p = altT;\n        } else {\n            p = mainT;\n        }\n        q = (u8 *)(k + (n * 4) + (s32) p);\n        *q = 2;\n    }\n}\n"
        );
        assert!(out[1].contains("p_site_1") && !out[1].contains("(s32) p"));
        assert!(!out[2].contains("p_site_1") && out[2].contains("q = (u8 *)(k + (n * 4) + (s32) p);"));
    }

    #[test]
    fn other_shapes_stay() {
        // the pointer read again after the site, or too few uses to be a shared local
        assert!(texts("void f(void) {\n    s32 *p;\n    if (a) {\n        p = logT;\n        q = (u8 *) p;\n        *p = 1;\n    }\n}\n").is_empty());
        assert!(texts("void f(void) {\n    s32 *p;\n    p = logT;\n    q = i + (u8 *) p;\n}\n").is_empty());
    }
}
