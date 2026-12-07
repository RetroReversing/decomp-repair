//! field_pointer_temp_inline: m2c's locals for a field read only by the next statement, and for a call's result
//! that is stored to a field and passed on, written as the field itself.
//!
//! ```text
//! t = f();                                  F(p, s32 *, 4) = f();
//! F(p, s32 *, 4) = t;                       g(F(p, s32 *, 4), a);
//! g(t, a);                          ->      F(p, VEnt **, 0x27C)[4].fn(... F(p, VEnt **, 0x27C)[4].off, 1);
//! v = F(p, void **, 0x27C);
//! F(v, fnp *, 0x24)(F(v, s16 *, 0x20) + ..., 1);
//! ```
//!
//! Under IDO every declared local is a candidate of its own for the colouring, so m2c's holder for a vtable pointer
//! (read twice in one C++ virtual call: the entry's `this` adjustment and its function) took `$v1` where the
//! target's re-read of the field took `$v0`, on every virtual call. An N64 C++ actor constructor (IDO 7.1, 91
//! instructions) went 52 -> 0 with both kinds folded, and to 7 with either kind alone, so the combined child is
//! offered too. A matched sibling of the same class was written that way. A holder qualifies when it is assigned
//! once, from a plain field read (`M2C_FIELD(...)` of the holder's own type, or `a->b`), and every other occurrence is
//! in the next statement, which assigns nothing. A result holder qualifies when the statement after `t = call(...);`
//! is `FIELD = t;` and its other reads are in the next two statements, which assign nothing. Proposals; the byte judge
//! decides.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "field_pointer_temp_inline",
    families: &["field_pointer_temp_inline"],
    needs: &["source", "name"],
    order: 151,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "field_pointer_temp_inline";
const LIMIT: usize = 12;

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(ident_char)
}

/// The byte range of `name`'s body, braces included.
fn body_span(src: &str, name: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(off) = src[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if at > 0 && ident_char(src.as_bytes()[at - 1] as char) {
            continue;
        }
        let rest = src[at + name.len()..].trim_start();
        if !rest.starts_with('(') {
            continue;
        }
        let open_paren = src.len() - rest.len();
        let close = matching(src, open_paren, '(', ')')?;
        let after = src[close + 1..].trim_start();
        if !after.starts_with('{') {
            continue;
        }
        let open = src.len() - after.len();
        return matching(src, open, '{', '}').map(|end| (open, end + 1));
    }
    None
}

fn matching(src: &str, open: usize, a: char, b: char) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in src[open..].char_indices() {
        if c == a {
            depth += 1;
        } else if c == b {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

/// Whole-word occurrences of `word` (not member names).
fn occurrences(text: &str, word: &str) -> usize {
    let bytes = text.as_bytes();
    let mut n = 0;
    let mut from = 0;
    while let Some(off) = text[from..].find(word) {
        let at = from + off;
        from = at + word.len();
        let before = at > 0 && ident_char(bytes[at - 1] as char);
        let after = at + word.len() < bytes.len() && ident_char(bytes[at + word.len()] as char);
        let member = text[..at].trim_end().ends_with("->") || text[..at].trim_end().ends_with('.');
        if !before && !after && !member {
            n += 1;
        }
    }
    n
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut last = 0;
    let mut from = 0;
    while let Some(off) = text[from..].find(word) {
        let at = from + off;
        from = at + word.len();
        let before = at > 0 && ident_char(bytes[at - 1] as char);
        let after = at + word.len() < bytes.len() && ident_char(bytes[at + word.len()] as char);
        let member = text[..at].trim_end().ends_with("->") || text[..at].trim_end().ends_with('.');
        if !before && !after && !member {
            out.push_str(&text[last..at]);
            out.push_str(with);
            last = from;
        }
    }
    out.push_str(&text[last..]);
    out
}

/// `lhs = rhs;` split at its top-level plain `=` (no compound or comparison operator).
fn assignment(stmt: &str) -> Option<(String, String)> {
    let s = stmt.trim();
    let s = s.strip_suffix(';')?;
    let mut depth = 0i32;
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next == '=' || "=!<>+-*/%&|^".contains(prev) {
                    return None;
                }
                let lhs: String = chars[..i].iter().collect();
                let rhs: String = chars[i + 1..].iter().collect();
                return Some((lhs.trim().to_string(), rhs.trim().to_string()));
            }
            _ => {}
        }
    }
    None
}

/// A statement that writes nothing a field read could depend on before its own calls run: no assignment at all.
fn writes_nothing(stmt: &str) -> bool {
    let s = stmt.trim();
    if !s.ends_with(';') || s.contains("++") || s.contains("--") {
        return false;
    }
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '=' {
            let prev = if i > 0 { chars[i - 1] } else { ' ' };
            let next = chars.get(i + 1).copied().unwrap_or(' ');
            if !(next == '=' || prev == '=' || prev == '!' || prev == '<' || prev == '>') {
                return false;
            }
        }
    }
    true
}

/// A function call in `e` (a name followed by `(`, `M2C_FIELD` aside).
fn has_call(e: &str) -> bool {
    let t: Vec<char> = e.replace("M2C_FIELD", "").chars().collect();
    t.windows(2).any(|w| ident_char(w[0]) && w[1] == '(') || e.contains(")(")
}

/// A call-free `lhs = rhs;` whose left side is a plain local or a field that is not `read` itself.
fn quiet_store(stmt: &str, read: &str) -> bool {
    let Some((lhs, rhs)) = assignment(stmt) else { return false };
    if has_call(&rhs) || has_call(&lhs) {
        return false;
    }
    is_ident(&lhs) || (plain_field(&lhs) && norm_type(&lhs) != norm_type(read))
}

/// `M2C_FIELD(base, T *, off)` as a whole expression: `Some(T)`.
fn macro_field_type(expr: &str) -> Option<String> {
    let e = expr.trim();
    let inner = e.strip_prefix("M2C_FIELD")?.trim_start();
    if !inner.starts_with('(') || matching(inner, 0, '(', ')')? != inner.len() - 1 {
        return None;
    }
    let args = &inner[1..inner.len() - 1];
    let parts: Vec<&str> = args.split(',').collect();
    if parts.len() != 3 || parts[0].contains('(') {
        return None;
    }
    let ty = parts[1].trim().strip_suffix('*')?.trim().to_string();
    Some(ty)
}

/// A plain field read (no call in it): `M2C_FIELD(b, T *, off)` or `a->b`.
fn plain_field(expr: &str) -> bool {
    let e = expr.trim();
    if macro_field_type(e).is_some() {
        return true;
    }
    match e.split_once("->") {
        Some((a, b)) => is_ident(a.trim()) && is_ident(b.trim()),
        None => false,
    }
}

fn norm_type(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").replace(" *", "*")
}

struct Body {
    lines: Vec<String>,
    /// Local name -> (declaration line, declared type).
    decls: Vec<(String, usize, String)>,
}

fn parse(body: &str) -> Body {
    let lines: Vec<String> = body.split('\n').map(|l| l.to_string()).collect();
    let mut decls = vec![];
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        let Some(d) = t.strip_suffix(';') else { continue };
        if d.contains('=') || d.contains('(') || d.contains('[') || d.contains(',') {
            continue;
        }
        let Some(cut) = d.rfind(|c: char| c == ' ' || c == '*') else { continue };
        let name = d[cut + 1..].trim();
        let ty = d[..cut + 1].trim();
        if !is_ident(name) || ty.is_empty() || ["return", "goto", "break", "continue"].contains(&ty) {
            continue;
        }
        decls.push((name.to_string(), i, ty.to_string()));
    }
    Body { lines, decls }
}

/// One fold: line edits (index -> replacement, `None` deletes).
type Fold = Vec<(usize, Option<String>)>;

fn pointer_folds(b: &Body) -> Vec<Fold> {
    let mut out = vec![];
    for (v, decl, ty) in &b.decls {
        let total: usize = b.lines.iter().map(|l| occurrences(l, v)).sum();
        for i in 0..b.lines.len() {
            let Some((lhs, rhs)) = assignment(&b.lines[i]) else { continue };
            if lhs != *v || !plain_field(&rhs) || occurrences(&rhs, v) > 0 {
                continue;
            }
            if let Some(fty) = macro_field_type(&rhs) {
                if norm_type(&fty) != norm_type(ty) {
                    continue;
                }
            }
            // The first later statement that reads it; the ones before it must be plain stores with no call that
            // leave the read field alone (m2c hoists the read above them).
            let Some(next) = (i + 1..b.lines.len()).find(|&k| occurrences(&b.lines[k], v) > 0) else { continue };
            let between_ok = (i + 1..next).all(|k| {
                let l = b.lines[k].trim();
                l.is_empty() || (!l.contains('{') && !l.contains('}') && quiet_store(l, &rhs))
            });
            let uses = occurrences(&b.lines[next], v);
            if !between_ok || total != 2 + uses || !writes_nothing(&b.lines[next]) {
                continue;
            }
            let with = if rhs.starts_with("M2C_FIELD") { rhs.clone() } else { format!("({rhs})") };
            out.push(vec![(*decl, None), (i, None), (next, Some(replace_word(&b.lines[next], v, &with)))]);
        }
    }
    out
}

fn result_folds(b: &Body) -> Vec<Fold> {
    let mut out = vec![];
    for (v, decl, _) in &b.decls {
        let total: usize = b.lines.iter().map(|l| occurrences(l, v)).sum();
        for i in 0..b.lines.len() {
            let Some((lhs, rhs)) = assignment(&b.lines[i]) else { continue };
            if lhs != *v || !has_call(&rhs) || occurrences(&rhs, v) > 0 {
                continue;
            }
            let rest: Vec<usize> = (i + 1..b.lines.len()).filter(|&k| !b.lines[k].trim().is_empty()).take(3).collect();
            let Some(&store) = rest.first() else { continue };
            let Some((field, val)) = assignment(&b.lines[store]) else { continue };
            if val != *v || !plain_field(&field) || occurrences(&field, v) > 0 {
                continue;
            }
            let later = &rest[1..];
            let uses: usize = later.iter().map(|&k| occurrences(&b.lines[k], v)).sum();
            if total != 3 + uses || later.iter().any(|&k| occurrences(&b.lines[k], v) > 0 && !writes_nothing(&b.lines[k])) {
                continue;
            }
            // Nothing between the store and the last read may write: the reads see the stored value.
            let last = later.iter().rev().find(|&&k| occurrences(&b.lines[k], v) > 0).copied();
            if let Some(last) = last {
                if later.iter().any(|&k| k < last && !writes_nothing(&b.lines[k])) {
                    continue;
                }
            }
            let indent: String = b.lines[i].chars().take_while(|c| c.is_whitespace()).collect();
            let mut fold: Fold = vec![(*decl, None), (i, Some(format!("{indent}{field} = {rhs};"))), (store, None)];
            for &k in later {
                if occurrences(&b.lines[k], v) > 0 {
                    fold.push((k, Some(replace_word(&b.lines[k], v, &field))));
                }
            }
            out.push(fold);
        }
    }
    out
}

/// Apply folds that touch disjoint lines; `None` when two collide.
fn apply(b: &Body, folds: &[&Fold]) -> Option<String> {
    let mut lines: Vec<Option<String>> = b.lines.iter().cloned().map(Some).collect();
    let mut touched = std::collections::BTreeSet::new();
    for f in folds {
        for (k, new) in f.iter() {
            if !touched.insert(*k) {
                return None;
            }
            lines[*k] = new.clone();
        }
    }
    Some(lines.into_iter().flatten().collect::<Vec<_>>().join("\n"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some((start, end)) = body_span(&src, &name) else { return vec![] };
    let b = parse(&src[start..end]);
    let pointers = pointer_folds(&b);
    let results = result_folds(&b);
    let mut sets: Vec<Vec<&Fold>> = vec![];
    if !pointers.is_empty() && !results.is_empty() {
        sets.push(pointers.iter().chain(results.iter()).collect());
    }
    if pointers.len() > 1 {
        sets.push(pointers.iter().collect());
    }
    if results.len() > 1 {
        sets.push(results.iter().collect());
    }
    for f in pointers.iter().chain(results.iter()) {
        sets.push(vec![f]);
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for set in sets {
        let Some(body) = apply(&b, &set) else { continue };
        let text = format!("{}{}{}", &src[..start], body, &src[end..]);
        if text != src && !out.iter().any(|(_, t)| t.iter().collect::<String>() == text) {
            out.push((cs(FAMILY), cs(&text)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_pointer_temp_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void *arg0, s32 arg1) {
    s32 temp_v0;
    void *temp_v0_2;
    void *temp_v0_3;

    temp_v0 = g();
    M2C_FIELD(arg0, s32 *, 4) = temp_v0;
    h(temp_v0, arg1);
    temp_v0_2 = M2C_FIELD(arg0, void **, 0x27C);
    M2C_FIELD(temp_v0_2, P *, 0x24)(M2C_FIELD(temp_v0_2, s16 *, 0x20) + (s8 *)arg0, 1);
    temp_v0_3 = M2C_FIELD(arg0, void **, 0x1A0);
    M2C_FIELD(temp_v0_3, P *, 0xB4)(M2C_FIELD(temp_v0_3, s16 *, 0xB0) + (s8 *)arg0, 5);
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn folds_both_kinds_together_first() {
        let out = texts(SRC);
        let all = &out[0];
        assert!(all.contains("    M2C_FIELD(arg0, s32 *, 4) = g();\n    h(M2C_FIELD(arg0, s32 *, 4), arg1);"));
        assert!(all.contains(
            "M2C_FIELD(M2C_FIELD(arg0, void **, 0x27C), P *, 0x24)(M2C_FIELD(M2C_FIELD(arg0, void **, 0x27C), s16 *, 0x20)"
        ));
        assert!(all.contains("M2C_FIELD(M2C_FIELD(arg0, void **, 0x1A0), P *, 0xB4)"));
        assert!(!all.contains("temp_v0"));
        // Both pointers alone, then each fold alone.
        assert_eq!(out.len(), 5);
    }

    #[test]
    fn leaves_a_holder_read_later_or_of_another_type() {
        let src = "void f(void *arg0) {
    void *t;
    s32 *u;

    t = M2C_FIELD(arg0, void **, 0x27C);
    k(t);
    k(t);
    u = M2C_FIELD(arg0, void **, 0x10);
    k(u);
}
";
        assert!(texts(src).is_empty());
    }

    #[test]
    fn folds_a_read_hoisted_above_plain_stores() {
        let src = "void f(void *arg0) {
    void *t;
    void *q;

    t = M2C_FIELD(arg0, void **, 0x27C);
    q = (s8 *)arg0 + 0x1A4;
    M2C_FIELD(arg0, void **, 0xC) = q;
    M2C_FIELD(t, P *, 0x24)(M2C_FIELD(t, s16 *, 0x20) + q, 1);
}
";
        let out = texts(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("M2C_FIELD(M2C_FIELD(arg0, void **, 0x27C), P *, 0x24)"));
    }

    #[test]
    fn leaves_a_result_read_after_a_store() {
        let src = "void f(void *arg0) {
    s32 t;

    t = g();
    M2C_FIELD(arg0, s32 *, 4) = t;
    M2C_FIELD(arg0, s32 *, 8) = 0;
    h(t);
}
";
        assert!(texts(src).is_empty());
    }
}
