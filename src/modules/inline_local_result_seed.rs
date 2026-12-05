//! Seed a call's result variable with the operand a static inline helper loads into a local of its own.
//!
//! `v = look(x, n, 16, p);` with `static inline int look(..., char *p) { u8 b = *(volatile u8 *)(p + 1); return (s8)b *
//! (s8)T[x - (n - k)]; }` becomes `v = (s8)*(volatile u8 *)(p + 1); v = look_seed(x, n, 16, p, v);`, the helper taking the
//! operand as a parameter. The loaded operand then lives in the result's own pseudo, so the product lands in the
//! register the loaded byte had: an SN GCC 2.7.2 -O1 N64 table-lookup function (121 instructions) kept nine register
//! rows until this was written (45). The rewrite alone scored worse there (70), because the result variable gained a
//! longer life and lost its allocation priority to the index; what made it exact was the result variable's weight
//! ladder on top (`local_weight_ladder`, 70 -> 0). A greedy chain never takes the worse first step, so the family also
//! offers the rewrite with the result variable's ladders as single children. Allocation explanations here are
//! hypotheses read from the compiler's dumps, not from its source.
use super::local_weight_ladder;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "inline_local_result_seed";
/// Ladder children offered on top of each rewrite; the exact one in the motivating case was among the first few dozen.
const LADDERS: usize = 60;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 187,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(is_ident_char)
}

/// Every whole-word occurrence of `word` in `text` (byte offsets).
fn word_spans(text: &str, word: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut found = vec![];
    let mut start = 0;
    while let Some(at) = text[start..].find(word) {
        let i = start + at;
        let end = i + word.len();
        let before = i == 0 || !is_ident_char(bytes[i - 1] as char);
        let after = end >= bytes.len() || !is_ident_char(bytes[end] as char);
        if before && after {
            found.push(i);
        }
        start = end;
    }
    found
}

/// Replace whole-word identifiers by their mapped text.
fn substitute(text: &str, map: &[(String, String)]) -> String {
    let mut out = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if is_ident_char(chars[i]) && (i == 0 || !is_ident_char(chars[i - 1])) {
            let mut j = i;
            while j < chars.len() && is_ident_char(chars[j]) {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            match map.iter().find(|(k, _)| *k == word) {
                Some((_, v)) => out.push_str(v),
                None => out.push_str(&word),
            }
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Whether `text` has an operator that binds looser than `*` outside brackets (a cast's parentheses are bracketed).
fn top_level_operator(text: &str) -> bool {
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' | '-' | '<' | '>' | '?' | '&' | '|' | '=' | ',' | '^' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// Split a comma list at depth 0.
fn split_top(text: &str) -> Vec<String> {
    let mut parts = vec![];
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in text.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    parts
}

/// The index just past the bracket that closes the one at `open`.
fn close_of(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let (o, c) = match bytes[open] {
        b'(' => (b'(', b')'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 0;
    for (k, &b) in bytes.iter().enumerate().skip(open) {
        if b == o {
            depth += 1;
        } else if b == c {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

struct Helper {
    name: String,
    ret: String,
    params: Vec<(String, String)>, // (declaration text, name)
    local: String,
    local_type: String,
    init: String,
    /// The return expression with the local's single use replaced by `@`.
    ret_expr: String,
    /// The cast the local's use carried (`(s8)`), applied to the seed instead.
    cast: String,
    end: usize,
}

/// `static inline T name(params) { L b = E; return R; }` with `b` used once in `R` (optionally under a cast).
fn helpers(source: &str) -> Vec<Helper> {
    let mut found = vec![];
    for start in word_spans(source, "static") {
        let rest = &source[start..];
        let Some(open) = rest.find('(') else { continue };
        let head: Vec<&str> = rest[..open].split_whitespace().collect();
        if head.len() < 4 || head[1] != "inline" || head.iter().any(|w| w.contains(';') || w.contains('{')) {
            continue;
        }
        let name = head[head.len() - 1].trim_start_matches('*').to_string();
        let ret = head[2..head.len() - 1].join(" ");
        if !is_ident(&name) {
            continue;
        }
        let open = start + open;
        let Some(close) = close_of(source, open) else { continue };
        let after = source[close..].trim_start();
        if !after.starts_with('{') {
            continue;
        }
        let body_open = close + (source[close..].len() - after.len());
        let Some(body_end) = close_of(source, body_open) else { continue };
        let body = source[body_open + 1..body_end - 1].trim();
        let mut params = vec![];
        let mut ok = true;
        for p in split_top(&source[open + 1..close - 1]) {
            let pname: String = p.chars().rev().take_while(|&c| is_ident_char(c)).collect::<Vec<_>>().into_iter().rev().collect();
            if !is_ident(&pname) || pname == p {
                ok = false;
                break;
            }
            params.push((p.clone(), pname));
        }
        if !ok {
            continue;
        }
        let stmts: Vec<&str> = body.split(';').map(str::trim).filter(|s| !s.is_empty()).collect();
        if stmts.len() != 2 || !stmts[1].starts_with("return") {
            continue;
        }
        let Some(eq) = stmts[0].find('=') else { continue };
        let decl = stmts[0][..eq].trim();
        let init = stmts[0][eq + 1..].trim().to_string();
        let local: String = decl.chars().rev().take_while(|&c| is_ident_char(c)).collect::<Vec<_>>().into_iter().rev().collect();
        if !is_ident(&local) || local == decl || params.iter().any(|(_, n)| *n == local) {
            continue;
        }
        let ret_expr = stmts[1]["return".len()..].trim().to_string();
        let uses = word_spans(&ret_expr, &local);
        if uses.len() != 1 || !word_spans(&init, &local).is_empty() {
            continue;
        }
        let at = uses[0];
        // A cast written right before the use, `(s8)b`, moves onto the seed.
        let before = ret_expr[..at].trim_end();
        let mut cast = String::new();
        let mut cut = at;
        if before.ends_with(')') {
            if let Some(o) = before.rfind('(') {
                let inner = &before[o + 1..before.len() - 1];
                if !inner.is_empty() && inner.split_whitespace().all(|w| is_ident(w.trim_end_matches('*')) || w.chars().all(|c| c == '*')) {
                    cast = before[o..].to_string();
                    cut = o;
                }
            }
        }
        let expr = format!("{}@{}", &ret_expr[..cut], &ret_expr[at + local.len()..]);
        found.push(Helper { name, ret, params, local_type: decl[..decl.len() - local.len()].trim().to_string(), local, init, ret_expr: expr, cast, end: body_end });
    }
    found
}

/// The function body's span (after its `{` to its `}`).
fn function_body(source: &str, name: &str) -> Option<(usize, usize)> {
    for at in word_spans(source, name) {
        let rest = &source[at + name.len()..];
        let trimmed = rest.trim_start();
        if !trimmed.starts_with('(') {
            continue;
        }
        let open = at + name.len() + (rest.len() - trimmed.len());
        let close = close_of(source, open)?;
        let after = source[close..].trim_start();
        if after.starts_with('{') {
            let body = close + (source[close..].len() - after.len());
            return Some((body, close_of(source, body)?));
        }
    }
    None
}

fn rewrite(source: &str, name: &str) -> Vec<String> {
    let mut out = vec![];
    let Some((body_start, body_end)) = function_body(source, name) else { return out };
    for h in helpers(source) {
        if h.end > body_start {
            continue;
        }
        let call = format!("{}(", h.name);
        for at in word_spans(&source[body_start..body_end], &h.name) {
            let at = body_start + at;
            if !source[at..].starts_with(&call) {
                continue;
            }
            // `v = helper(args);` as its own statement: after `;`, `{`, `}`, a label's `:`, or an unbraced `if (..)`/`else`.
            let Some(eq) = source[..at].trim_end().strip_suffix('=').map(|t| t.len()) else { continue };
            if source[..eq].ends_with(|c: char| "=!<>+-*/%&|^".contains(c)) {
                continue;
            }
            let before_eq = source[..eq].trim_end();
            let var_start = before_eq.len() - before_eq.chars().rev().take_while(|&c| is_ident_char(c)).count();
            let var = &before_eq[var_start..];
            if !is_ident(var) {
                continue;
            }
            let lead = source[..var_start].trim_end();
            let braced = lead.ends_with(')') || lead.ends_with("else");
            if !(braced || lead.ends_with(';') || lead.ends_with('{') || lead.ends_with('}') || lead.ends_with(':')) {
                continue;
            }
            let stmt_start = var_start;
            let open = at + h.name.len();
            let Some(close) = close_of(source, open) else { continue };
            if !source[close..].trim_start().starts_with(';') {
                continue;
            }
            let args = split_top(&source[open + 1..close - 1]);
            if args.len() != h.params.len() {
                continue;
            }
            let map: Vec<(String, String)> = h
                .params
                .iter()
                .zip(&args)
                .map(|((_, p), a)| (p.clone(), if is_ident(a) || a.chars().all(|c| c.is_ascii_digit()) { a.clone() } else { format!("({a})") }))
                .collect();
            let seed = format!("{}{}", h.cast, substitute(&h.init, &map));
            let new_name = format!("{}_seed", h.name);
            // The seed is the operand after its cast; without a cast it keeps the local's own type.
            let ty = if h.cast.is_empty() { h.local_type.clone() } else { "s32".to_string() };
            let mut params: Vec<String> = h.params.iter().map(|(d, _)| d.clone()).collect();
            params.push(format!("{ty} {}", h.local));
            // The motivating product matched only with the seeded operand second (`T[i] * b`; `b * T[i]` left 5): mult's
            // operand order decides which of its inputs shares the product's register. Offer both orders of a product.
            let mut bodies = vec![h.ret_expr.replacen('@', &h.local, 1)];
            if let Some(rest) = h.ret_expr.strip_prefix("@") {
                if let Some(other) = rest.trim_start().strip_prefix('*') {
                    if !top_level_operator(other) {
                        bodies.push(format!("{} * {}", other.trim(), h.local));
                    }
                }
            }
            let semi = close + source[close..].find(';').unwrap() + 1;
            let mut args2 = args.clone();
            args2.push(var.to_string());
            let mut stmt = format!("{var} = {seed}; {var} = {new_name}({});", args2.join(", "));
            if braced {
                stmt = format!("{{ {stmt} }}");
            }
            for body in bodies {
                let helper = format!("static inline {} {}({}) {{ return {}; }}\n", h.ret, new_name, params.join(", "), body);
                let mut text = String::new();
                text.push_str(&source[..h.end]);
                text.push('\n');
                text.push_str(&helper);
                text.push_str(&source[h.end..stmt_start]);
                text.push_str(&stmt);
                text.push_str(&source[semi..]);
                out.push(text);
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let source: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut result: Vec<(String, Vec<char>)> = vec![];
    for child in rewrite(&source, &name) {
        let chars = cs(&child);
        result.push((FAMILY.to_string(), chars.clone()));
        for (_, laddered) in local_weight_ladder::variants(&chars, &cs(&name)).into_iter().take(LADDERS) {
            if !result.iter().any(|(_, t)| *t == laddered) {
                result.push((FAMILY.to_string(), laddered));
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inline_local_result_seed.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern volatile u8 table[];
static inline int look(s32 x, s32 n, int k, char *p) { u8 b = *(volatile u8 *)(p + 1); return (s8)b * (s8)table[x - (n - k)]; }
s16 f(char *p, s32 x, s32 len) {
    u32 val;
    val = 0;
    if (x > 3) val = look(x, len, 16, p);
    return (s16)val;
}";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn seeds_the_result_with_the_helpers_operand() {
        let out = texts(SRC);
        assert!(!out.is_empty());
        let first = &out[0];
        assert!(first.contains(
            "static inline int look_seed(s32 x, s32 n, int k, char *p, s32 b) { return b * (s8)table[x - (n - k)]; }"
        ));
        assert!(first.contains("{ val = (s8)*(volatile u8 *)(p + 1); val = look_seed(x, len, 16, p, val); }"));
    }

    #[test]
    fn offers_the_result_ladder_with_the_rewrite() {
        let out = texts(SRC);
        assert!(out.iter().all(|t| t.contains("look_seed(x, len, 16, p, val)")));
        assert!(out.iter().any(|t| t.contains("{ return (s8)table[x - (n - k)] * b; }")));
        assert!(out.iter().any(|t| t.contains("{ return (s8)table[x - (n - k)] * b; }") && t.contains("do {")));
    }

    #[test]
    fn declines_helpers_that_use_the_local_twice_or_have_no_local() {
        assert!(texts(&SRC.replace("return (s8)b *", "return (s8)b * b *")).is_empty());
        assert!(texts(&SRC.replace("u8 b = *(volatile u8 *)(p + 1); return (s8)b", "return (s8)p[1]")).is_empty());
    }
}
