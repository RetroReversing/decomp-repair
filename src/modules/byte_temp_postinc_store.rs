//! Rust-only repair: a byte read held in a temporary across a counter's increment, stored later, written as one
//! post-increment store (`dst = buf[pos++];`), optionally with the loop's `(a < b) != 0` test written plainly.
//!
//! m2c and the permuter's searches write a bit reader's refill as
//!
//! ```c
//! register u8 t;
//! ...
//! t = *((u8 *) (BASE + POS));
//! COUNT = 8;
//! POS = (s32) (POS + 1);
//! CUR = (s32) t;
//! ```
//!
//! Under IDO 5.3 `-O1` a `register` local is a home of its own (`$a2` in a leaf with two parameters) where the
//! original kept the byte in an expression temporary (`$t8`) and the constant 8 in the next one (`$t1`). The game's
//! source is one statement, `CUR = *((u8 *) (BASE + POS++));` before `COUNT = 8;`: ugen keeps the byte in a temporary
//! across the increment and `as1` puts the store in the loop branch's delay slot (hypothesis from the measured
//! bytes, IDO has no source to read).
//!
//! Alone the fold scored worse on a 53-instruction bit reader (35 -> 105) because its `do { } while ((n < k) != 0);`
//! then materialises the comparison in `$t2` (`slt $t2; bnez $t2`) where the target branches on `slt $at`; with the
//! test written `while (n < k);` both together are exact (35 -> 0), and the plain test alone is worse too (125). So
//! the family offers the fold, the fold with the plain loop test as one child, and the plain test alone.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "byte_temp_postinc_store";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_temp_postinc_store",
    families: &["byte_temp_postinc_store"],
    needs: &["source", "name"],
    order: 1510,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// One `;`-terminated statement of the body: `start..end` covers its text (without the `;`), `semi` is the `;`.
#[derive(Clone, Debug)]
struct Stmt {
    start: usize,
    end: usize,
    semi: usize,
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The statements of `clean[from..to]` at parenthesis depth 0. `{`, `}` and `:` (labels, cases) are boundaries
/// recorded as `None` so callers can tell straight-line runs apart.
fn statements(clean: &[char], from: usize, to: usize) -> Vec<Option<Stmt>> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    let mut i = from;
    while i < to {
        let c = clean[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 && (c == '{' || c == '}' || (c == ':' && start.is_some())) {
            out.push(None);
            start = None;
        } else if depth == 0 && c == ';' {
            if let Some(s) = start {
                out.push(Some(Stmt { start: s, end: i, semi: i }));
            }
            start = None;
        } else if start.is_none() && !c.is_whitespace() && c != ';' && c != '{' && c != '}' {
            start = Some(i);
        }
        i += 1;
    }
    out
}

fn text(clean: &[char], s: &Stmt) -> String {
    st(&clean[s.start..s.end]).trim().to_string()
}

/// The text with whitespace removed (one space kept between two identifier characters, so `u8 t` stays two
/// words), and for each kept char its index in the original.
fn squeeze(t: &str) -> (Vec<char>, Vec<usize>) {
    let chars: Vec<char> = t.chars().collect();
    let mut out = vec![];
    let mut idx = vec![];
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            let mut j = i;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if out.last().is_some_and(|&p| is_ident_char(p)) && j < chars.len() && is_ident_char(chars[j]) {
                out.push(' ');
                idx.push(i);
            }
            i = j;
            continue;
        }
        out.push(c);
        idx.push(i);
        i += 1;
    }
    (out, idx)
}

fn find_all(hay: &[char], needle: &[char]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return vec![];
    }
    (0..=hay.len() - needle.len()).filter(|&i| hay[i..i + needle.len()] == *needle).collect()
}

/// Occurrences of `needle` in `hay` (both squeezed) not glued to identifier characters on either side.
fn word_hits(hay: &[char], needle: &[char]) -> Vec<usize> {
    find_all(hay, needle)
        .into_iter()
        .filter(|&i| {
            let before = i == 0 || !is_ident_char(hay[i - 1]) || !is_ident_char(needle[0]);
            let j = i + needle.len();
            let after = j >= hay.len() || !is_ident_char(hay[j]) || !is_ident_char(needle[needle.len() - 1]);
            before && after
        })
        .collect()
}

fn mentions(hay: &str, needle: &str) -> bool {
    !word_hits(&squeeze(hay).0, &squeeze(needle).0).is_empty()
}

/// `(lhs, rhs)` of a plain `lhs = rhs` (not `==`, `<=`, `>=`, `!=` or a compound assignment).
fn assignment(t: &str) -> Option<(String, String)> {
    let chars: Vec<char> = t.chars().collect();
    let mut depth = 0i32;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next == '=' || "=<>!+-*/%&|^".contains(prev) {
                    return None;
                }
                let lhs = st(&chars[..i]).trim().to_string();
                let rhs = st(&chars[i + 1..]).trim().to_string();
                if lhs.is_empty() || rhs.is_empty() {
                    return None;
                }
                return Some((lhs, rhs));
            }
            _ => {}
        }
    }
    None
}

/// The text inside one pair of parentheses that wraps all of `t`, if any.
fn unwrap_parens(t: &str) -> Option<&str> {
    let t = t.trim();
    if !t.starts_with('(') || !t.ends_with(')') {
        return None;
    }
    let mut depth = 0i32;
    for (i, c) in t.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i != t.len() - 1 {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(&t[1..t.len() - 1])
}

/// `(type)` at the start of `t` (a plain integer cast), and the rest.
fn strip_cast(t: &str) -> &str {
    let t = t.trim();
    if !t.starts_with('(') {
        return t;
    }
    if let Some(close) = t.find(')') {
        let inner = t[1..close].trim();
        if !inner.is_empty()
            && inner.split_whitespace().all(|w| {
                matches!(w, "u8" | "s8" | "u16" | "s16" | "u32" | "s32" | "int" | "unsigned" | "signed" | "char" | "short" | "long")
            })
        {
            return t[close + 1..].trim();
        }
    }
    t
}

/// The lvalue `X` a statement increments by one: `X++`, `++X`, `X += 1`, `X = X + 1`, `X = (s32) (X + 1)`.
fn increment_of(t: &str) -> Option<String> {
    let t = t.trim();
    if let Some(x) = t.strip_suffix("++") {
        return Some(x.trim().to_string());
    }
    if let Some(x) = t.strip_prefix("++") {
        return Some(x.trim().to_string());
    }
    if let Some(at) = t.find("+=") {
        let (x, one) = (t[..at].trim(), t[at + 2..].trim());
        if matches!(one, "1" | "1U" | "1u") {
            return Some(x.to_string());
        }
        return None;
    }
    let (lhs, rhs) = assignment(t)?;
    let mut body = strip_cast(&rhs).to_string();
    while let Some(inner) = unwrap_parens(&body) {
        body = inner.trim().to_string();
    }
    let sq = st(&squeeze(&body).0);
    let x = st(&squeeze(&lhs).0);
    for form in [
        format!("{x}+1"),
        format!("1+{x}"),
        format!("{x}+1U"),
        format!("{x}+1u"),
        format!("({x})+1"),
        format!("1+({x})"),
    ] {
        if sq == form {
            return Some(lhs);
        }
    }
    None
}

/// Whether `x++` already applies to all of `x`: a name, subscripts and member accesses only (`st[1]`, `p->n`).
fn postfix_ready(x: &str) -> bool {
    let chars: Vec<char> = x.chars().collect();
    if chars.first().map_or(true, |&c| !is_ident_char(c)) {
        return false;
    }
    let mut depth = 0i32;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            _ if depth > 0 => {}
            '.' => {}
            '-' if chars.get(i + 1) == Some(&'>') => {}
            '>' if i > 0 && chars[i - 1] == '-' => {}
            _ if is_ident_char(c) => {}
            _ => return false,
        }
    }
    depth == 0
}

fn has_call(t: &str) -> bool {
    let chars: Vec<char> = t.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c != '(' {
            continue;
        }
        let mut j = i;
        while j > 0 && chars[j - 1].is_whitespace() {
            j -= 1;
        }
        let end = j;
        while j > 0 && is_ident_char(chars[j - 1]) {
            j -= 1;
        }
        if j < end {
            let word = st(&chars[j..end]);
            if !matches!(word.as_str(), "sizeof" | "if" | "while" | "for" | "switch" | "return") {
                return true;
            }
        }
    }
    false
}

const KEYWORDS: [&str; 11] = ["if", "else", "while", "for", "do", "switch", "return", "goto", "case", "break", "continue"];

fn starts_with_keyword(t: &str) -> bool {
    let first: String = t.chars().take_while(|&c| is_ident_char(c)).collect();
    KEYWORDS.contains(&first.as_str())
}

/// The declaration statement of local `name` (`register u8 name`, `u8 name`, `s32 name`, ...).
fn is_declaration_of(t: &str, name: &str) -> bool {
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.len() < 2 || *words.last().unwrap() != name {
        return false;
    }
    words[..words.len() - 1].iter().all(|w| {
        matches!(
            *w,
            "register" | "u8" | "s8" | "u16" | "s16" | "u32" | "s32" | "int" | "unsigned" | "signed" | "char" | "short" | "long"
        )
    })
}

/// Span to delete for a whole statement: its line's leading indentation through the `;` and the newline after it.
fn removal(source: &[char], s: &Stmt) -> (usize, usize) {
    let mut a = s.start;
    while a > 0 && (source[a - 1] == ' ' || source[a - 1] == '\t') {
        a -= 1;
    }
    let line_start = a == 0 || source[a - 1] == '\n';
    let mut b = s.semi + 1;
    if line_start {
        while b < source.len() && (source[b] == ' ' || source[b] == '\t') {
            b += 1;
        }
        if b < source.len() && source[b] == '\n' {
            b += 1;
        }
        (a, b)
    } else {
        (s.start, s.semi + 1)
    }
}

/// `while (REL != 0)` where `REL` is a parenthesised comparison: spans of the whole condition and the comparison.
fn plain_loop_tests(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize, String)> {
    let mut out = vec![];
    let body = &clean[from..to];
    let mut i = 0;
    while i + 5 <= body.len() {
        let is_while = body[i..i + 5] == ['w', 'h', 'i', 'l', 'e']
            && (i == 0 || !is_ident_char(body[i - 1]))
            && (i + 5 >= body.len() || !is_ident_char(body[i + 5]));
        if !is_while {
            i += 1;
            continue;
        }
        let mut j = i + 5;
        while j < body.len() && body[j].is_whitespace() {
            j += 1;
        }
        if j >= body.len() || body[j] != '(' {
            i += 1;
            continue;
        }
        let open = j;
        let mut depth = 0i32;
        let mut close = None;
        for (k, &c) in body.iter().enumerate().skip(open) {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close else { break };
        let cond = st(&body[open + 1..close]);
        let trimmed = cond.trim_end();
        if let Some(rest) = trimmed.strip_suffix('0') {
            let rest = rest.trim_end();
            if let Some(rel) = rest.strip_suffix("!=") {
                let rel = rel.trim();
                if let Some(inner) = unwrap_parens(rel) {
                    let (sq, _) = squeeze(inner);
                    let mut d = 0i32;
                    let mut relational = false;
                    for (k, &c) in sq.iter().enumerate() {
                        match c {
                            '(' | '[' => d += 1,
                            ')' | ']' => d -= 1,
                            '<' | '>' if d == 0 => {
                                let next = sq.get(k + 1).copied().unwrap_or(' ');
                                let prev = if k > 0 { sq[k - 1] } else { ' ' };
                                if next != c && prev != c {
                                    relational = true;
                                }
                            }
                            '=' if d == 0 && k > 0 && (sq[k - 1] == '=' || sq[k - 1] == '!') => relational = true,
                            _ => {}
                        }
                    }
                    if relational {
                        out.push((from + open + 1, from + close, rel.to_string()));
                    }
                }
            }
        }
        i = close + 1;
    }
    out
}

/// The fold edits of one site: `T = RHS; ... X++ ...; DEST = (cast) T;` -> `DEST = RHS[X++]; ...`.
fn fold_sites(source: &[char], clean: &[char], from: usize, to: usize) -> Vec<(Vec<(usize, usize, Text)>, Vec<(usize, usize, Text)>)> {
    let stmts = statements(clean, from, to);
    let all: Vec<&Stmt> = stmts.iter().flatten().collect();
    let mut sites = vec![];
    for (i, s1) in stmts.iter().enumerate() {
        let Some(s1) = s1 else { continue };
        let t1 = text(clean, s1);
        if starts_with_keyword(&t1) {
            continue;
        }
        let Some((temp, rhs)) = assignment(&t1) else { continue };
        if !temp.chars().all(is_ident_char) || temp.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        if has_call(&rhs) || mentions(&rhs, &temp) {
            continue;
        }
        // `temp` must be a declared local named exactly three times: its declaration, this set and one use.
        let Some(decl) = all.iter().find(|s| is_declaration_of(&text(clean, s), &temp)) else { continue };
        let uses = all.iter().filter(|s| mentions(&text(clean, s), &temp)).count();
        if uses != 3 {
            continue;
        }
        // The straight-line run after `s1`.
        let mut run: Vec<&Stmt> = vec![];
        for s in stmts.iter().skip(i + 1) {
            match s {
                Some(s) => run.push(s),
                None => break,
            }
        }
        let Some(k3) = run.iter().position(|s| mentions(&text(clean, s), &temp)) else { continue };
        let t3 = text(clean, run[k3]);
        let Some((dest, use_rhs)) = assignment(&t3) else { continue };
        if strip_cast(&use_rhs) != temp || mentions(&dest, &temp) || has_call(&dest) {
            continue;
        }
        let between = &run[..k3];
        let (rhs_sq, rhs_idx) = squeeze(&rhs);
        let mut inc: Option<(usize, String, usize)> = None;
        let mut ok = true;
        for (k, s) in between.iter().enumerate() {
            let t = text(clean, s);
            if starts_with_keyword(&t) || has_call(&t) || mentions(&t, &dest) {
                ok = false;
                break;
            }
            if let Some(x) = increment_of(&t) {
                let (x_sq, _) = squeeze(&x);
                let hits = word_hits(&rhs_sq, &x_sq);
                if hits.len() == 1 && inc.is_none() && !mentions(&dest, &x) {
                    inc = Some((k, x, hits[0]));
                    continue;
                }
            }
            // Any other statement: a plain store that neither reads nor writes what the moved read uses.
            let Some((lhs, _)) = assignment(&t) else {
                ok = false;
                break;
            };
            if mentions(&rhs, &lhs) || mentions(&dest, &lhs) {
                ok = false;
                break;
            }
        }
        let Some((k2, x, hit)) = inc else { continue };
        if !ok {
            continue;
        }
        // The other statements must not read the counter once its increment moved up.
        if between.iter().enumerate().any(|(k, s)| k != k2 && mentions(&text(clean, s), &x)) {
            continue;
        }
        let x_len = squeeze(&x).0.len();
        let (mut a, mut b) = (rhs_idx[hit], rhs_idx[hit + x_len - 1] + 1);
        let rhs_chars: Vec<char> = rhs.chars().collect();
        // A counter already in its own parentheses (`(*(s32 *) p)`) takes the `++` outside them.
        let (mut pa, mut pb) = (a, b);
        while pa > 0 && rhs_chars[pa - 1].is_whitespace() {
            pa -= 1;
        }
        while pb < rhs_chars.len() && rhs_chars[pb].is_whitespace() {
            pb += 1;
        }
        if pa > 0 && pb < rhs_chars.len() && rhs_chars[pa - 1] == '(' && rhs_chars[pb] == ')' {
            a = pa - 1;
            b = pb + 1;
        }
        let x_raw = st(&rhs_chars[a..b]);
        let x_post = if postfix_ready(&x_raw) || unwrap_parens(&x_raw).is_some() {
            format!("{x_raw}++")
        } else {
            format!("({x_raw})++")
        };
        let new_rhs = format!("{}{}{}", st(&rhs_chars[..a]), x_post, st(&rhs_chars[b..]));
        let cast = if use_rhs.trim() != temp { use_rhs.trim()[..use_rhs.trim().len() - temp.len()].trim().to_string() } else { String::new() };
        let mut common: Vec<(usize, usize, Text)> = vec![];
        let (ra, rb) = removal(source, between[k2]);
        common.push((ra, rb, vec![]));
        let (ua, ub) = removal(source, run[k3]);
        common.push((ua, ub, vec![]));
        let (da, db) = removal(source, decl);
        common.push((da, db, vec![]));
        let plain = format!("{dest} = {new_rhs}");
        let mut a_edits = common.clone();
        a_edits.push((s1.start, s1.end, cs(&plain)));
        let mut b_edits = common;
        if !cast.is_empty() {
            b_edits.push((s1.start, s1.end, cs(&format!("{dest} = {cast} {new_rhs}"))));
        }
        sites.push((a_edits, b_edits));
    }
    sites
}

/// `variants(source, name)`: the fold, the fold with the plain loop test, and the plain test alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let tests: Vec<(usize, usize, Text)> =
        plain_loop_tests(clean, from, to).into_iter().map(|(a, b, rel)| (a, b, cs(&rel))).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |cand: Text, out: &mut Vec<(Text, Text)>| {
        if cand != source && out.len() < LIMIT && !out.iter().any(|(_, t)| *t == cand) {
            out.push((cs(FAMILY), cand));
        }
    };
    for (plain, casted) in fold_sites(source, clean, from, to) {
        push(edit(source, &plain), &mut out);
        if !tests.is_empty() {
            let mut both = plain.clone();
            both.extend(tests.iter().cloned());
            push(edit(source, &both), &mut out);
        }
        if casted.len() > 3 {
            push(edit(source, &casted), &mut out);
            if !tests.is_empty() {
                let mut both = casted.clone();
                both.extend(tests.iter().cloned());
                push(edit(source, &both), &mut out);
            }
        }
    }
    if !tests.is_empty() {
        push(edit(source, &tests), &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_temp_postinc_store.variants" => {
            Some(list(&variants(&text_of(a[0]), &text_of(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Text {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The saved best of a 53-instruction IDO 5.3 -O1 bit reader (35), shortened to the loop.
    const SEED: &str = "s32 f(void *arg0, s32 arg1)
{
  s32 sp4;
  register u8 temp_t8;
  sp4 = 0;
  if ((*((s32 *) (((char *) arg0) + 0x10))) < arg1)
  {
    do
    {
      sp4 |= (*((s32 *) (((char *) arg0) + 0x14))) << (arg1 - (*((s32 *) (((char *) arg0) + 0x10))));
      arg1 -= *((s32 *) (((char *) arg0) + 0x10));
      temp_t8 = *((u8 *) ((*((s32 *) (((char *) arg0) + 0xC))) + (*((s32 *) (((char *) arg0) + 8)))));
      *((s32 *) (((char *) arg0) + 0x10)) = 8;
      *((s32 *) (((char *) arg0) + 8)) = (s32) ((*((s32 *) (((char *) arg0) + 8))) + 1);
      *((s32 *) (((char *) arg0) + 0x14)) = (s32) temp_t8;
    }
    while (((*((s32 *) (((char *) arg0) + 0x10))) < arg1) != 0);
  }
  return sp4;
}
";

    /// The exact source (0) the fold and the plain test reach together.
    const EXACT: &str = "s32 f(void *arg0, s32 arg1)
{
  s32 sp4;
  sp4 = 0;
  if ((*((s32 *) (((char *) arg0) + 0x10))) < arg1)
  {
    do
    {
      sp4 |= (*((s32 *) (((char *) arg0) + 0x14))) << (arg1 - (*((s32 *) (((char *) arg0) + 0x10))));
      arg1 -= *((s32 *) (((char *) arg0) + 0x10));
      *((s32 *) (((char *) arg0) + 0x14)) = *((u8 *) ((*((s32 *) (((char *) arg0) + 0xC))) + (*((s32 *) (((char *) arg0) + 8)))++));
      *((s32 *) (((char *) arg0) + 0x10)) = 8;
    }
    while (((*((s32 *) (((char *) arg0) + 0x10))) < arg1));
  }
  return sp4;
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| {
            assert_eq!(st(&f), FAMILY);
            st(&t)
        }).collect()
    }

    #[test]
    fn offers_the_fold_with_the_plain_loop_test_as_one_child() {
        let out = texts(SEED);
        assert!(out.iter().any(|t| t == EXACT), "{out:#?}");
    }

    #[test]
    fn offers_each_half_alone_too() {
        let out = texts(SEED);
        assert!(out.iter().any(|t| t.contains("8)))++));") && t.contains("!= 0);")));
        assert!(out.iter().any(|t| t.contains("temp_t8") && t.contains("< arg1));")));
        assert!(out.iter().any(|t| t.contains("= (s32) *((u8 *)")));
    }

    #[test]
    fn plain_counters_and_buffers() {
        let src = "s32 f(u8 *buf, s32 *st) {
    u8 t;
    t = buf[st[1]];
    st[2] = 8;
    st[1] = st[1] + 1;
    st[3] = t;
    return 0;
}
";
        let out = texts(src);
        assert!(out.iter().any(|t| t.contains("st[3] = buf[st[1]++];\n    st[2] = 8;\n    return 0;")), "{out:#?}");
    }

    #[test]
    fn leaves_reads_of_the_counter_and_calls_alone() {
        // The counter is read between the read and its increment: moving the increment up changes it.
        let reads = "s32 f(u8 *buf, s32 *st) {
    u8 t;
    t = buf[st[1]];
    st[2] = st[1];
    st[1] = st[1] + 1;
    st[3] = t;
    return 0;
}
";
        assert!(texts(reads).is_empty());
        let call = "s32 f(u8 *buf, s32 *st) {
    u8 t;
    t = buf[st[1]];
    g();
    st[1] = st[1] + 1;
    st[3] = t;
    return 0;
}
";
        assert!(texts(call).is_empty());
        // The temporary is read twice: it cannot go.
        let twice = "s32 f(u8 *buf, s32 *st) {
    u8 t;
    t = buf[st[1]];
    st[1] = st[1] + 1;
    st[3] = t;
    return t;
}
";
        assert!(texts(twice).is_empty());
    }
}
