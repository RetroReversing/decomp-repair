//! shift_term_multiset_local: a shifted term or a narrow `|` built through a local that is assigned more than once.
//!
//! KMC GCC 2.7.2's first scheduler (`sched.c`, `birthing_insn_p`) launches an insn whose destination pseudo is set
//! exactly once as soon as it is ready, so `x = (a * b >> 7) + (c << 16);` puts the `sll` after the `srl` and leaves
//! the product, its operands and the shifted byte in an order where local-alloc hands `$v0`/`$v1` the other way round.
//! Staged through a local set twice (`t = c; t <<= 16; x += t;`) the `sll` is no longer boosted and the target's
//! registers come back (an N64 sound function's parameter ramp, 10 -> 0, with `x = a * b >> 7;` split off first).
//! The same rule kept an `andi` the target has: `id = (w >> 24 << 8) | b7;` into a `u16` local is a single set whose
//! known zero bits let combine drop the truncation; `id = b7; id |= w >> 24 << 8;` is two sets and keeps it (533 -> 60).
//! Both are plain rewrites of one statement; every child is the same program.
use super::integer_repair_support::view;
use super::RustRepairMeta;
use super::cs;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shift_term_multiset_local",
    families: &["shift_term_staged_local", "narrow_or_two_step"],
    needs: &["source", "name"],
    order: 167,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const LIMIT: usize = 8;
const INT_TYPES: &[&str] = &["u32", "s32", "int", "unsigned int", "u16", "s16", "u8", "s8", "unsigned", "long", "u64", "s64"];
const NARROW: &[&str] = &["u16", "s16", "u8", "s8", "unsigned short", "short", "unsigned char", "char"];

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(x) if x.is_ascii_alphabetic() || x == '_') && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// The declared type of `var` in the body (`T var;` or `T a, var;` forms with one simple type), if any.
fn declared_type(body: &str, var: &str) -> Option<String> {
    for line in body.lines() {
        let l = line.trim();
        let Some(stmt) = l.strip_suffix(';') else { continue };
        for ty in INT_TYPES.iter().chain(NARROW.iter()) {
            if let Some(rest) = stmt.strip_prefix(ty) {
                if !rest.starts_with(' ') { continue; }
                if rest.split(',').any(|p| p.trim() == var) { return Some(ty.to_string()); }
            }
        }
    }
    None
}

/// Strip one pair of parentheses that encloses the whole text.
fn unwrap(s: &str) -> &str {
    let t = s.trim();
    if t.starts_with('(') && t.ends_with(')') {
        let mut depth = 0i32;
        for (i, c) in t.char_indices() {
            if c == '(' { depth += 1 } else if c == ')' { depth -= 1; if depth == 0 && i + 1 != t.len() { return t; } }
        }
        return t[1..t.len() - 1].trim();
    }
    t
}

/// The byte index of the last top-level binary `op` (a single char: `+` or `|`), skipping `++`, `+=`, `||`, `|=`.
fn last_top(s: &str, op: char) -> Option<usize> {
    let b: Vec<char> = s.chars().collect();
    let mut depth = 0i32;
    let mut found = None;
    let mut byte = 0usize;
    for (i, &c) in b.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '?' | ':' | ',' if depth == 0 => return None,
            _ => {}
        }
        if depth == 0 && c == op {
            let prev = if i > 0 { b[i - 1] } else { ' ' };
            let next = b.get(i + 1).copied().unwrap_or(' ');
            if prev != op && next != op && next != '=' && i > 0 && s[..byte].trim() != "" {
                // a binary operator follows an operand
                let p = s[..byte].trim_end();
                if p.ends_with(|x: char| x.is_ascii_alphanumeric() || x == '_' || x == ')' || x == ']') { found = Some(byte); }
            }
        }
        byte += c.len_utf8();
    }
    found
}

/// `Q << K` with a literal K at the top level: (Q, K).
fn shift_parts(term: &str) -> Option<(String, String)> {
    let t = unwrap(term);
    let mut depth = 0i32;
    let b: Vec<(usize, char)> = t.char_indices().collect();
    let mut at = None;
    for (n, &(i, c)) in b.iter().enumerate() {
        match c { '(' | '[' => depth += 1, ')' | ']' => depth -= 1, _ => {} }
        if depth == 0 && c == '<' && b.get(n + 1).map(|x| x.1) == Some('<') && b.get(n + 2).map(|x| x.1) != Some('=') {
            if at.is_some() { return None; }
            at = Some(i);
        }
    }
    let i = at?;
    let (q, k) = (t[..i].trim(), t[i + 2..].trim());
    let lit = k.chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == 'X') && k.chars().next()?.is_ascii_digit();
    if q.is_empty() || !lit { return None; }
    Some((q.to_string(), k.to_string()))
}

fn temp_name(body: &str) -> String {
    for n in ["term", "shifted", "part", "term2"] {
        let used = body.match_indices(n).any(|(i, _)| {
            let before = body[..i].chars().last().map_or(false, |c| c.is_ascii_alphanumeric() || c == '_');
            let after = body[i + n.len()..].chars().next().map_or(false, |c| c.is_ascii_alphanumeric() || c == '_');
            !before && !after
        });
        if !used { return n.to_string(); }
    }
    "term3".to_string()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    // Offsets stay in chars: `clean` blanks a comment's characters to one-byte spaces, so a byte offset taken from
    // the source cut the cleaned text out of bounds (a comment with an accent panicked the Deep Permuter's lane).
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    if lo > hi || hi > part.clean.len() || part.clean.len() != source.len() { return vec![]; }
    let body: String = part.clean[lo..hi].iter().collect();
    let body = body.as_str();
    if body.contains("volatile") { return vec![]; }
    let tmp = temp_name(body);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut offset = lo;
    for line in body.split_inclusive('\n') {
        let start = offset;
        offset += line.chars().count();
        let text = line.trim_end_matches('\n');
        let indent: String = text.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let stmt = text.trim();
        let Some(stmt) = stmt.strip_suffix(';') else { continue };
        if stmt.contains(';') || stmt.contains('{') || stmt.contains('}') { continue; }
        let (lhs, op, rhs) = if let Some(i) = stmt.find("+=") {
            (stmt[..i].trim(), "+=", stmt[i + 2..].trim())
        } else if let Some(i) = stmt.find('=') {
            if stmt[i + 1..].starts_with('=') || i == 0 || "!<>|&^*/%-+".contains(stmt[..i].chars().last().unwrap()) { continue; }
            (stmt[..i].trim(), "=", stmt[i + 1..].trim())
        } else { continue };
        if !is_ident(lhs) { continue; }
        let Some(ty) = declared_type(body, lhs) else { continue };
        let rewritten: Option<(&str, String)> = if op == "+=" {
            shift_parts(rhs).map(|(q, k)| ("shift_term_staged_local",
                format!("{indent}{{\n{indent}  u32 {tmp} = {q};\n{indent}  {tmp} <<= {k};\n{indent}  {lhs} += {tmp};\n{indent}}}")))
        } else if let Some(p) = last_top(rhs, '+') {
            let (first, last) = (rhs[..p].trim(), rhs[p + 1..].trim());
            match shift_parts(last) {
                Some((q, k)) if !first.is_empty() => Some(("shift_term_staged_local", format!(
                    "{indent}{lhs} = {};\n{indent}{{\n{indent}  u32 {tmp} = {q};\n{indent}  {tmp} <<= {k};\n{indent}  {lhs} += {tmp};\n{indent}}}",
                    unwrap(first)))),
                _ => None,
            }
        } else if NARROW.contains(&ty.as_str()) {
            last_top(rhs, '|').and_then(|p| {
                let (first, last) = (rhs[..p].trim(), rhs[p + 1..].trim());
                let mentions = |s: &str| s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| w == lhs);
                if first.is_empty() || last.is_empty() || mentions(rhs) { return None; }
                Some(("narrow_or_two_step", format!("{indent}{lhs} = {};\n{indent}{lhs} |= {};", unwrap(last), unwrap(first))))
            })
        } else { None };
        let Some((family, new)) = rewritten else { continue };
        let end = start + text.chars().count();
        let mut next: Text = source[..start].to_vec();
        next.extend(new.chars());
        next.extend_from_slice(&source[end..]);
        out.push((cs(family), next));
        if out.len() >= LIMIT { break; }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shift_term_multiset_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (f.iter().collect(), t.iter().collect())).collect()
    }

    #[test]
    fn stages_the_shifted_term_through_a_twice_set_local() {
        let src = "int f(int *v, unsigned char *n)\n{\n  u32 scaled;\n  scaled = ((u32) (v[12] * n[2]) >> 7) + (n[1] << 16);\n  return scaled;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "shift_term_staged_local");
        assert!(out[0].1.contains("  scaled = (u32) (v[12] * n[2]) >> 7;\n  {\n    u32 term = n[1];\n    term <<= 16;\n    scaled += term;\n  }\n"), "{}", out[0].1);
    }

    #[test]
    fn stages_a_compound_shift() {
        let src = "int f(unsigned char *n)\n{\n  u32 x;\n  x = 3;\n  x += n[1] << 16;\n  return x;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].1.contains("u32 term = n[1];\n    term <<= 16;\n    x += term;"), "{}", out[0].1);
    }

    #[test]
    fn splits_a_narrow_or_into_two_sets() {
        let src = "int f(unsigned char *n, u32 w)\n{\n  u16 id;\n  id = ((w >> 24) << 8) | n[7];\n  return id;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "narrow_or_two_step");
        assert!(out[0].1.contains("  id = n[7];\n  id |= (w >> 24) << 8;\n"), "{}", out[0].1);
    }

    #[test]
    fn keeps_char_offsets_past_a_comment_with_wide_characters() {
        // `clean` blanks the comment's accents and dash to one-byte spaces: byte offsets of the source ran past its end.
        let src = "int f(unsigned char *n)\n{\n  /* d\u{e9}j\u{e0} vu \u{2014} x */\n  u32 x;\n  x = 3;\n  x += n[1] << 16;\n  return x;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].1.contains("/* d\u{e9}j\u{e0} vu \u{2014} x */\n  u32 x;\n  x = 3;\n  {\n    u32 term = n[1];\n    term <<= 16;\n    x += term;\n  }\n  return x;"), "{}", out[0].1);
    }

    #[test]
    fn leaves_wide_ors_floats_and_self_references_alone() {
        assert!(run("int f(u32 a, u32 b)\n{\n  u32 m;\n  m = a | b;\n  return m;\n}\n").is_empty());
        assert!(run("int f(u32 a)\n{\n  f32 x;\n  x = a + (a << 2);\n  return x;\n}\n").is_empty());
        assert!(run("int f(u32 a)\n{\n  u16 m;\n  m = 1;\n  m = m | a;\n  return m;\n}\n").is_empty());
    }
}
