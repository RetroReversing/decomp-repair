//! Rust-only repair: hoist a deferred store `v = E; <local updates>; target = v;` into
//! `target = E; <local updates>;` and drop the single-use temporary `v`.
//!
//! m2c and hand-tuned drafts often keep a computed expression (frequently containing a function
//! call) in a temporary local `v` across a run of loop-tail pointer/counter updates (`i += 0xC;
//! s1 += 0x1DC; p1 = ...; p2 = ...; p3 = ...;`) before storing `*tmp = v;`. Because the store is
//! separated from the computation by several statements and `E` contains a call, `single_use_inline`
//! cannot inline `v` downward and `temp_store_past_constant_stores` only handles intervening
//! constant stores.
//!
//! Under IDO 7.1 `-O2` (case: an N64 loop function, score 10 -> 0), keeping `v` as a user local
//! allocates the multiply result to `$f2` instead of the round-robin expression temporary `$f16`
//! (`$ft4`). Hoisting `*tmp = v;` above the non-aliasing local scalar/pointer updates and folding
//! `v` into `*tmp = E;` lets IDO keep the result in `$f16` while still scheduling the pointer
//! increments ahead of the delay-slot `swc1`.
use std::collections::HashSet;

use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "temp_store_past_local_updates",
    families: &["temp_store_past_local_updates"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "temp_store_past_local_updates";
const LIMIT: usize = 6;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_identifier(s: &str) -> bool {
    !s.is_empty() && !s.as_bytes()[0].is_ascii_digit() && s.chars().all(is_ident_char)
}

/// How many times `var` occurs in `text` as a whole identifier that is not a member (`p->v`, `s.v`).
fn mentions(text: &str, var: &str) -> usize {
    let b = text.as_bytes();
    let mut n = 0;
    let mut from = 0;
    while let Some(p) = text[from..].find(var) {
        let at = from + p;
        let end = at + var.len();
        let before = at == 0 || !is_ident_char(b[at - 1] as char);
        let after = end >= b.len() || !is_ident_char(b[end] as char);
        let member = at > 0 && (b[at - 1] == b'.' || (at > 1 && b[at - 1] == b'>' && b[at - 2] == b'-'));
        if before && after && !member {
            n += 1;
        }
        from = end;
    }
    n
}

/// `IND lhs = rhs;` split at the first top-level plain `=`: (indent, lhs, rhs).
fn plain_assignment(line: &str) -> Option<(&str, &str, &str)> {
    let t = line.trim_end();
    let body = t.strip_suffix(';')?;
    let indent = &line[..line.len() - line.trim_start().len()];
    let b = body.as_bytes();
    let mut depth = 0i32;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = if i + 1 < b.len() { b[i + 1] } else { b' ' };
                if next == b'='
                    || matches!(
                        prev,
                        b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^'
                    )
                {
                    return None;
                }
                let lhs = body[indent.len()..i].trim();
                let rhs = body[i + 1..].trim();
                if lhs.is_empty() || rhs.is_empty() || body.contains(';') || body.contains('{') || body.contains('}') {
                    return None;
                }
                return Some((indent, lhs, rhs));
            }
            _ => {}
        }
    }
    None
}

/// True if `expr` looks like it contains a function call (`ident(` other than `sizeof`).
fn has_call(expr: &str) -> bool {
    let b = expr.as_bytes();
    for i in 0..b.len() {
        if b[i] == b'(' {
            let mut j = i;
            while j > 0 && b[j - 1].is_ascii_whitespace() {
                j -= 1;
            }
            if j > 0 && is_ident_char(b[j - 1] as char) {
                let end = j;
                while j > 0 && is_ident_char(b[j - 1] as char) {
                    j -= 1;
                }
                let word = &expr[j..end];
                if word != "sizeof" && !word.as_bytes()[0].is_ascii_digit() {
                    return true;
                }
            }
        }
    }
    false
}

/// True if `expr` may dereference memory (`->`, `[`, or a unary `*` not inside a pointer cast).
fn has_memory_read(expr: &str) -> bool {
    if expr.contains("->") || expr.contains('[') {
        return true;
    }
    let b = expr.as_bytes();
    for i in 0..b.len() {
        if b[i] != b'*' {
            continue;
        }
        // Pointer type in a cast: `(T *)` or `(T **)` -> next non-space char is `)` or `*`.
        let mut next = i + 1;
        while next < b.len() && b[next].is_ascii_whitespace() {
            next += 1;
        }
        if next < b.len() && (b[next] == b')' || b[next] == b'*') {
            continue;
        }
        // Binary multiplication: previous non-space char is ident char, `)`, or `]`.
        let mut prev = i;
        while prev > 0 && b[prev - 1].is_ascii_whitespace() {
            prev -= 1;
        }
        if prev > 0 && (is_ident_char(b[prev - 1] as char) || b[prev - 1] == b')' || b[prev - 1] == b']') {
            continue;
        }
        return true;
    }
    false
}

/// A pure local scalar/pointer update statement (`x += e;`, `x = e;`, `x++;`, `++x;`, etc.)
/// with no calls and no memory dereferences. Returns the modified identifier `x`.
fn pure_local_update(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    let body = trimmed.strip_suffix(';')?;
    if body.is_empty() || body.contains(';') || body.contains('{') || body.contains('}') {
        return None;
    }
    if let Some(x) = body.strip_suffix("++").or_else(|| body.strip_suffix("--")) {
        let x = x.trim();
        return is_identifier(x).then_some(x);
    }
    if let Some(x) = body.strip_prefix("++").or_else(|| body.strip_prefix("--")) {
        let x = x.trim();
        return is_identifier(x).then_some(x);
    }
    // Split on top-level `=` (plain or compound assignment).
    let b = body.as_bytes();
    let mut depth = 0i32;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                if i + 1 < b.len() && b[i + 1] == b'=' {
                    return None;
                }
                let mut lhs_end = i;
                if lhs_end > 0
                    && matches!(
                        b[lhs_end - 1],
                        b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^'
                    )
                {
                    lhs_end -= 1;
                } else if lhs_end >= 2
                    && ((b[lhs_end - 2] == b'<' && b[lhs_end - 1] == b'<')
                        || (b[lhs_end - 2] == b'>' && b[lhs_end - 1] == b'>'))
                {
                    lhs_end -= 2;
                } else if lhs_end > 0 && matches!(b[lhs_end - 1], b'!' | b'<' | b'>') {
                    return None;
                }
                let lhs = body[..lhs_end].trim();
                let rhs = body[i + 1..].trim();
                if !is_identifier(lhs) || rhs.is_empty() || has_call(rhs) || has_memory_read(rhs) {
                    return None;
                }
                return Some(lhs);
            }
            _ => {}
        }
    }
    None
}

/// The line declaring `var` as a plain local (`T v;`, `T *v;`), if there is exactly one.
fn declaration(lines: &[String], var: &str) -> Option<usize> {
    let mut found = None;
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        let Some(d) = t.strip_suffix(';') else { continue };
        if d.contains('=') || d.contains('(') || d.contains('[') {
            continue;
        }
        let name = d.trim_end().rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("");
        if name == var && d.len() > var.len() && mentions(d, var) == 1 {
            if found.is_some() {
                return None;
            }
            found = Some(i);
        }
    }
    found
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let a = part.opening + 1;
    let Some(b) = (a..part.end.min(source.len())).rev().find(|&i| source[i] == '}') else {
        return vec![];
    };
    if part.clean[a..b] != source[a..b] {
        return vec![];
    }
    let body: String = source[a..b].iter().collect();
    let lines: Vec<String> = body.split('\n').map(str::to_string).collect();
    let mut out = vec![];
    for i in 0..lines.len() {
        let Some((indent, var, value)) = plain_assignment(&lines[i]) else { continue };
        if !is_identifier(var) || mentions(value, var) != 0 || mentions(&body, var) != 3 {
            continue;
        }
        let mut modified: HashSet<&str> = HashSet::new();
        let mut k = i + 1;
        while k < lines.len() {
            let Some(lhs) = pure_local_update(&lines[k]) else { break };
            if mentions(&lines[k], var) != 0 {
                break;
            }
            modified.insert(lhs);
            k += 1;
        }
        if k == i + 1 || k >= lines.len() {
            continue;
        }
        let Some((_, target, read)) = plain_assignment(&lines[k]) else { continue };
        if read != var || mentions(target, var) != 0 || has_call(target) || target.contains("++") || target.contains("--") {
            continue;
        }
        if modified.iter().any(|&m| mentions(target, m) != 0) {
            continue;
        }
        // If target is a plain identifier rather than a memory store, ensure no intervening line reads it.
        if is_identifier(target) && lines[i + 1..k].iter().any(|l| mentions(l, target) != 0) {
            continue;
        }
        let Some(decl) = declaration(&lines, var) else { continue };
        // a narrow temporary cuts the value on its way to the store: the destination must cut as much
        let held = lines[decl].trim_start();
        let narrow = ["s8 ", "u8 ", "s16 ", "u16 ", "char ", "short "].iter().any(|t| held.trim_start_matches("unsigned ").trim_start_matches("signed ").starts_with(t));
        if narrow && !held.contains('*') {
            let bits = if held.contains("16 ") || held.contains("short ") { 16 } else { 8 };
            if !dest_type(&source.iter().collect::<String>(), target).is_some_and(|d| d.0 <= bits) {
                continue;
            }
        }
        if decl >= i {
            continue;
        }
        let mut new = lines.clone();
        new[i] = format!("{indent}{target} = {value};");
        new.remove(k);
        new.remove(decl);
        let mut child: Vec<char> = source[..a].to_vec();
        child.extend(new.join("\n").chars());
        child.extend_from_slice(&source[b..]);
        out.push((cs(FAMILY), child));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

/// (bits, unsigned) of the integer `dest` is written as, where its spelling or a declaration says it.
pub(super) fn dest_type(code: &str, dest: &str) -> Option<(u32, bool)> {
    const T: &str = r"(?:(?:unsigned|signed)\s+)?(?:s8|u8|s16|u16|s32|u32|char|short|int)";
    let code: Vec<char> = code.chars().collect();
    let dest: Vec<char> = dest.trim().chars().collect();
    let text = |s: &[char], a: usize, b: usize| s[a..b].iter().collect::<String>();
    let of = |spelled: String| {
        let unsigned = spelled.starts_with("unsigned") || spelled.starts_with('u') && !spelled.starts_with("unsigned") || spelled == "char";
        let bits = match spelled.split_whitespace().last()? {
            "s8" | "u8" | "char" => 8,
            "s16" | "u16" | "short" => 16,
            _ => 32,
        };
        Some((bits, unsigned))
    };
    let spelled_at = [
        format!(r"\*\s*\(\s*({T})\s*\*\s*\)\s*(?:\w+|\(.*\))\Z"),
        format!(r"\*\s*\(\s*\(\s*({T})\s*\*\s*\)[^()]*(?:\([^()]*\)[^()]*)*\)\Z"),
        format!(r"M2C_FIELD\(.*,\s*({T})\s*\*\s*,[^,()]*\)\Z"),
    ];
    for pattern in spelled_at {
        if let Some(m) = re(&pattern).match_at(&dest, 0) {
            return of(text(&dest, m[2].unwrap(), m[3].unwrap()));
        }
    }
    // through a name: `*p`, `*(p + k)`, `p[k]`, or the plain name
    let named = re(r"(?:\*\s*([A-Za-z_]\w*)(?:\+\+)?|\*\s*\(\s*([A-Za-z_]\w*)\s*\+[^()]*\)|([A-Za-z_]\w*)\s*\[[^\[\]]*\]|([A-Za-z_]\w*))\Z");
    let m = named.match_at(&dest, 0)?;
    let (name, shape) = (1..5).find_map(|k| Some((text(&dest, m[2 * k]?, m[2 * k + 1]?), k)))?;
    let declared = if shape == 4 {
        format!(r"[;{{(,]\s*(?:extern\s+)?({T})\s+{name}\s*[;,)=]")
    } else {
        format!(r"[;{{(,]\s*(?:extern\s+)?({T})\s*(?:\*\s*{name}\s*[;,)=]|\s{name}\s*\[)")
    };
    let lead = [&['\n', ';'][..], &code].concat();
    let found = re(&declared).search(&lead, 0)?;
    of(text(&lead, found[2].unwrap(), found[3].unwrap()))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "temp_store_past_local_updates.variants" => {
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
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn hoists_temp_store_past_loop_pointer_updates() {
        let src = "\
void f(u8 *arg0, f32 half) {
    s32 i;
    u8 *s1;
    f32 *p1;
    f32 *p2;
    f32 *p3;
    f32 *tmp;
    f32 v3;

    for (;;) {
        tmp = p3;
        v3 = *(f32 *)(arg0 + 0x138C) * (g() + half);
        i += 0xC;
        s1 += 0x1DC;
        p1 = (f32 *)((u8 *)p1 + 0xC);
        p2 = (f32 *)((u8 *)p2 + 0xC);
        p3 = (f32 *)((u8 *)p3 + 0xC);
        *tmp = v3;
        if (i == 0x78) break;
    }
}
";
        let expected = "\
void f(u8 *arg0, f32 half) {
    s32 i;
    u8 *s1;
    f32 *p1;
    f32 *p2;
    f32 *p3;
    f32 *tmp;

    for (;;) {
        tmp = p3;
        *tmp = *(f32 *)(arg0 + 0x138C) * (g() + half);
        i += 0xC;
        s1 += 0x1DC;
        p1 = (f32 *)((u8 *)p1 + 0xC);
        p2 = (f32 *)((u8 *)p2 + 0xC);
        p3 = (f32 *)((u8 *)p3 + 0xC);
        if (i == 0x78) break;
    }
}
";
        assert_eq!(run(src), vec![expected.to_string()]);
    }

    #[test]
    fn refuses_when_target_pointer_is_modified_in_between() {
        let src = "\
void f(f32 *p3) {
    f32 v3;
    v3 = g();
    p3 = (f32 *)((u8 *)p3 + 0xC);
    *p3 = v3;
}
";
        assert!(run(src).is_empty());
    }

    #[test]
    fn refuses_when_intervening_line_reads_memory() {
        let src = "\
void f(f32 *tmp, f32 *p) {
    f32 x;
    f32 v3;
    v3 = g();
    x = *p;
    *tmp = v3;
}
";
        assert!(run(src).is_empty());
    }

    #[test]
    fn refuses_when_temp_used_twice() {
        let src = "\
void f(f32 *tmp) {
    s32 i;
    f32 v3;
    v3 = g();
    i += 4;
    *tmp = v3;
    h(v3);
}
";
        assert!(run(src).is_empty());
    }
    #[test]
    fn a_narrow_temporary_stays() {
        let src = |t: &str| format!("void f(s32 *p) {{\n    {t} v;\n    s32 i;\n\n    do {{\n        v = g(i);\n        i += 1;\n        *p = v;\n    }} while (i < 8);\n}}\n");
        assert!(!variants(&cs(&src("s32")), &cs("f")).is_empty());
        assert!(variants(&cs(&src("s16")), &cs("f")).is_empty());
    }
    #[test]
    fn a_narrow_temporary_goes_where_the_destination_cuts_as_much() {
        let made = |dest: &str| {
            let src = format!("extern s16 D_2[];\nvoid f(s32 *w, u8 *b) {{\n    u16 v;\n    s32 i;\n\n    do {{\n        v = g(i);\n        i += 1;\n        {dest} = v;\n    }} while (i < 8);\n}}\n");
            !variants(&cs(&src), &cs("f")).is_empty()
        };
        for dest in ["*b", "*(u16 *)w", "D_2[0]", "*(b + 4)"] {
            assert!(made(dest), "{dest}");
        }
        for dest in ["*w", "*(s32 *)b", "w[1]", "D_9"] {
            assert!(!made(dest), "{dest}");
        }
    }
}
