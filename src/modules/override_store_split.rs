//! override_store_split.py: a local set to a constant, overwritten under a test, and used once, written as an
//! `if`/`else` with the use in each arm. Public Python-named function: `variants(source, name)`. The typed `_scan`
//! `simple_statement_end` kernel answers as the pure Python `_statement_end` loop does, so the loop is ported.
//! The use may also be one braced block of plain statements (`block_use`), copied into each arm as it is.
use super::cs;
use super::csource::strip;
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, negate, re, rstrip, slice, slice_from};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Arm = (usize, usize, usize, usize);

const FAMILY: &str = "override_store_split";
const LIMIT: usize = 6;
const TYPES: &str = r"(?:const\s+|volatile\s+|unsigned\s+|signed\s+|struct\s+)*(?!(?:return|goto|else|case)\b)[A-Za-z_]\w*";
const WIDE: &str = r"(?:const\s+|volatile\s+)*(?:s32|u32|int|long|unsigned(?:\s+int|\s+long)?|signed(?:\s+int)?|M2C_UNK|M2C_UNK32|size_t|[A-Za-z_]\w*\s*\*)\s*\**\s*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn t_of(s: &str) -> Text {
    s.chars().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn fullmatch(pattern: &str, text: &[char]) -> bool {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0).is_some()
}
fn has(pattern: &str, t: &[char]) -> bool {
    re(pattern).search(t, 0).is_some()
}
fn lstrip_n(t: &[char]) -> usize {
    t.iter().take_while(|c| py_isspace(**c)).count()
}
fn keyword_at(clean: &[char], at: usize) -> bool {
    re(r"\s*(?:if|else|while|for|do|switch|case|default|goto|break|continue)\b").match_at(clean, at).is_some()
}

/// `_pure(text)`.
fn pure(text: &[char]) -> bool {
    let t = strip(text);
    if t.is_empty() || t.len() > 80 || has(r"(?:\+\+|--)|(?<![=!<>])=(?!=)|[-+*/%&|^]=|<<=|>>=", t) || has(r"[{};?]", t) {
        return false;
    }
    re(&format!(r"({IDENT})\s*\(")).find_all(t).iter().all(|m| {
        let n = st(group(t, m, 1));
        n == "M2C_FIELD" || n == "M2C_BITWISE" || n == "sizeof"
    })
}

/// `_negated(cond)`.
fn negated(cond: &[char]) -> Option<Text> {
    let cond = strip(cond);
    if let Some(f) = negate(cond) {
        if !f.is_empty() {
            return Some(f);
        }
    }
    if fullmatch(&format!(r"!\s*\(?{IDENT}\)?"), cond) {
        let a: Text = cond.iter().copied().skip_while(|c| *c == '!').collect();
        let b = strip(&a).to_vec();
        let c: Text = {
            let lead = b.iter().take_while(|c| **c == '(' || **c == ')').count();
            let trail = b.iter().rev().take_while(|c| **c == '(' || **c == ')').count();
            if lead >= b.len() { vec![] } else { b[lead..b.len() - trail].to_vec() }
        };
        return Some(c);
    }
    if fullmatch(&format!(r"{IDENT}|\({IDENT}\)"), cond) {
        return Some(t_of(&format!("!({})", st(cond))));
    }
    None
}

/// `_statement_end(clean, at)`.
fn statement_end(clean: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in at..clean.len() {
        let ch = clean[pos];
        if ch == '(' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == ']' {
            depth -= 1;
        } else if depth == 0 && (ch == '{' || ch == '}') {
            return None;
        } else if depth == 0 && ch == ';' {
            return Some(pos + 1);
        }
    }
    None
}

/// `_arm(clean, at)`: `(start, end, inner_start, inner_end)`.
fn arm(clean: &[char], at: usize) -> Option<Arm> {
    let start = at + lstrip_n(slice_from(clean, at));
    if clean.get(start) == Some(&'{') {
        let end = close(clean, start, '{', '}')?;
        return Some((start, end, start + 1, end - 1));
    }
    let end = statement_end(clean, start)?;
    if keyword_at(clean, start) { None } else { Some((start, end, start, end)) }
}

/// `_last_set(source, clean, arm, var)`: `(prefix text, value)`.
fn last_set(source: &[char], clean: &[char], a: Arm, var: &[char]) -> Option<(Text, Text)> {
    let (lo, hi) = (a.2, a.3);
    let v = esc(var);
    let region = slice(clean, lo, hi);
    let hit = re(&format!(r"\b{v}\s*=(?!=)\s*([^;{{}}]+);\s*\Z")).search(region, 0)?;
    if !pure(group(region, &hit, 1)) {
        return None;
    }
    let s0 = hit[0].unwrap();
    if has(&format!(r"\b{v}\b"), slice(clean, lo, lo + s0)) {
        return None;
    }
    Some((slice(source, lo, lo + s0).to_vec(), strip(group(region, &hit, 1)).to_vec()))
}

/// `int(value, 0)`, `None` where Python raises or the value does not fit an `i128`.
fn int_base0(text: &[char]) -> Option<i128> {
    let mut t = text;
    let mut neg = false;
    if matches!(t.first(), Some('+') | Some('-')) {
        neg = t[0] == '-';
        t = &t[1..];
    }
    let (base, digits): (u32, &[char]) = if t.len() >= 2 && t[0] == '0' && matches!(t[1], 'x' | 'X') {
        (16, &t[2..])
    } else if t.len() >= 2 && t[0] == '0' && matches!(t[1], 'o' | 'O') {
        (8, &t[2..])
    } else if t.len() >= 2 && t[0] == '0' && matches!(t[1], 'b' | 'B') {
        (2, &t[2..])
    } else {
        (10, t)
    };
    let prefixed = base != 10;
    let mut d = digits;
    if prefixed && d.first() == Some(&'_') {
        d = &d[1..];
    }
    if d.is_empty() || d.first() == Some(&'_') || d.last() == Some(&'_') || d.windows(2).any(|w| w == ['_', '_']) {
        return None;
    }
    let clean: Text = d.iter().copied().filter(|c| *c != '_').collect();
    if clean.iter().any(|c| c.to_digit(base).is_none() || !c.is_ascii()) {
        return None;
    }
    if base == 10 && clean.len() > 1 && clean[0] == '0' && clean.iter().any(|c| *c != '0') {
        return None;
    }
    let n = i128::from_str_radix(&st(&clean), base).ok()?;
    Some(if neg { -n } else { n })
}

/// `_holds(kind, values)`.
fn holds(kind: &[char], values: &[Text]) -> bool {
    let k = strip(kind);
    if !k.is_empty() {
        let mut padded = k.to_vec();
        padded.push(' ');
        if fullmatch(WIDE, &padded) {
            return true;
        }
    }
    let bounds: Option<(i128, i128)> = match st(k).as_str() {
        "s8" | "char" => Some((-128, 127)),
        "u8" => Some((0, 255)),
        "s16" | "short" => Some((-32768, 32767)),
        "u16" => Some((0, 65535)),
        _ => None,
    };
    let Some((lo, hi)) = bounds else { return false };
    values.iter().all(|v| int_base0(v).is_some_and(|n| lo <= n && n <= hi))
}

fn atomic(value: &[char]) -> bool {
    fullmatch(&format!(r"{IDENT}|(?:0[xX][0-9a-fA-F]+|\d+\.?\d*[fFuUlL]*)"), value)
}

/// A braced one-line block as the use: `{ Gfx *g = gfx++; g->w0 = ..; g->w1 = v | K; }`, a display-list command as
/// an N64 game's GBI macros expand. Its statements are plain (no nested braces, no control-flow keyword, no label) and
/// it reads the local exactly once, never as something it writes. SN GCC 2.7.2 `-O2` (a 201-instruction N64
/// scene-effect dispatcher): with the command after the join, cse shared the cursor's `%hi` across it where the
/// target, whose two arms jump2 cross-jumped after cse, re-materialises it (1775); with the command in each arm, 0.
fn block_use(clean: &[char], at: usize, var: &[char]) -> Option<(usize, (usize, usize, usize, bool))> {
    let end = close(clean, at, '{', '}')?;
    let inner = slice(clean, at + 1, end - 1);
    if inner.iter().any(|c| matches!(c, '{' | '}' | '?'))
        || has(r"\b(?:if|else|while|for|do|switch|case|default|goto|break|continue|return|asm)\b", inner)
        || has(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)"), inner)
        || !rstrip(inner).ends_with(&[';'])
    {
        return None;
    }
    let v = esc(var);
    let names = re(&format!(r"\b{v}\b")).find_all(inner);
    if names.len() != 1 {
        return None;
    }
    let (ms, me) = (names[0][0].unwrap(), names[0][1].unwrap());
    // read, never written or addressed: `v = `, `v += `, `v++`, `++v`, `&v` would change what the copy means
    if re(r"\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)").match_at(inner, me).is_some() {
        return None;
    }
    let lead = rstrip(&inner[..ms]);
    if lead.ends_with(&['+', '+']) || lead.ends_with(&['-', '-']) {
        return None;
    }
    if lead.last() == Some(&'&') {
        // `a & v` reads it; `= &v`, `(&v`, `, &v` take its address
        let operand = rstrip(&lead[..lead.len() - 1]).last().copied();
        if !operand.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ')' || c == ']') {
            return None;
        }
    }
    Some((end, (at, ms + at + 1, me + at + 1, false)))
}

/// `_use(clean, at, var)`: `(end, (before, mark start, mark end, direct))`.
fn use_of(clean: &[char], at: usize, var: &[char]) -> Option<(usize, (usize, usize, usize, bool))> {
    if clean.get(at) == Some(&'{') {
        return block_use(clean, at, var);
    }
    let end = statement_end(clean, at)?;
    if keyword_at(clean, at) || re(&format!(r"{IDENT}\s*:(?!:)")).match_at(slice(clean, at, end), 0).is_some() {
        return None;
    }
    let text = slice(clean, at, end);
    let v = esc(var);
    let names = re(&format!(r"\b{v}\b")).find_all(text);
    if names.len() != 1 {
        return None;
    }
    let mark = &names[0];
    let direct = fullmatch(&format!(r"return\s+{v}\s*;"), text) || fullmatch(&format!(r"[^;=]*?[^;=<>!+\-*/%&|^]=\s*{v}\s*;"), text);
    Some((end, (at, mark[0].unwrap() + at, mark[1].unwrap() + at, direct)))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let shut = close_paren(clean, hit[1].unwrap() - 1);
        let cond: Text = match shut {
            Some(s) => strip(slice(clean, hit[1].unwrap(), s - 1)).to_vec(),
            None => vec![],
        };
        let then = shut.and_then(|s| arm(clean, s));
        let Some(then) = then else { continue };
        if !pure(&cond) {
            continue;
        }
        let orelse = re(r"\s*else\b").match_at(clean, then.1);
        let mut start = hit[0].unwrap();
        let (var, arms, stop, used, mut kind): (Text, [Option<(Text, Text)>; 2], usize, Text, Option<Text>);
        if let Some(oe) = &orelse {
            let Some(other) = arm(clean, oe[1].unwrap()) else { continue };
            let then_text = slice(clean, then.2, then.3);
            let Some(last) = re(&format!(r"\b({IDENT})\s*=(?!=)\s*[^;{{}}]+;\s*\Z")).search(then_text, 0) else { continue };
            var = group(then_text, &last, 1).to_vec();
            arms = [last_set(source, clean, then, &var), last_set(source, clean, other, &var)];
            stop = other.1;
            let mut u = then_text.to_vec();
            u.extend_from_slice(slice(clean, other.2, other.3));
            used = u;
            kind = None;
        } else {
            let before = rstrip(slice(clean, 0, hit[0].unwrap()));
            let prev_re = re(&format!(r"((?:{TYPES}[\s*]+)?)({IDENT})\s*=(?!=)\s*([^;{{}}]+);\Z"));
            let Some(prev) = prev_re.search(before, 0) else { continue };
            let ps = prev[0].unwrap();
            // the statement before it ends, or it heads a `case`/`default` (the switch arm a command block often sits in)
            let lead = rstrip(&before[..ps]);
            let labelled = lead.last() == Some(&':')
                && has(&format!(r"(?:^|[;{{}}])\s*(?:case\b[^;{{}}?:]*|default\s*|{IDENT}\s*):\Z"), lead);
            if !(matches!(lead.last(), Some(';') | Some('{') | Some('}')) || labelled) || !pure(group(before, &prev, 3)) {
                continue;
            }
            var = group(before, &prev, 2).to_vec();
            arms = [last_set(source, clean, then, &var), Some((vec![], strip(group(before, &prev, 3)).to_vec()))];
            start = ps;
            stop = then.1;
            let mut u = slice(clean, ps, prev[1].unwrap()).to_vec();
            u.extend_from_slice(slice(clean, then.2, then.3));
            used = u;
            kind = Some(group(before, &prev, 1).to_vec());
        }
        if arms.iter().any(|a| a.is_none()) || has(&format!(r"\b{}\b", esc(&var)), &cond) {
            continue;
        }
        let arms: Vec<(Text, Text)> = arms.into_iter().flatten().collect();
        let at = stop + lstrip_n(slice_from(clean, stop));
        let Some((end, template)) = use_of(clean, at, &var) else { continue };
        let mine = re(&format!(r"\b{}\b", esc(&var)));
        let mut used_all = used.clone();
        used_all.extend_from_slice(slice(clean, at, end));
        let extra = mine.find_all(body).len() as i64 - mine.find_all(&used_all).len() as i64;
        let mut edits: Vec<(usize, usize)> = vec![(start, end)];
        if extra == 1 {
            let v = esc(&var);
            let lone = re(&format!(r"(?:^|(?<=[;{{}}]))\s*({TYPES}[\s*]+){v}\s*;")).find_all(body);
            if lone.len() == 1 && part.opening + lone[0][1].unwrap() <= start {
                edits.push((part.opening + lone[0][0].unwrap(), part.opening + lone[0][1].unwrap()));
                kind = Some(group(body, &lone[0], 1).to_vec());
            } else if !has(&format!(r"(?:^|[;{{}}])\s*{TYPES}[\s*]+[^;(){{}}=]*\b{v}\b[^;(){{}}=]*;"), body) {
                continue;
            }
        } else if extra != 0 {
            continue;
        }
        let values: Vec<Text> = arms.iter().map(|a| a.1.clone()).collect();
        if !holds(kind.as_deref().unwrap_or(&[]), &values) {
            continue;
        }
        let indent: Text = {
            let head = &source[..start];
            let n = head.iter().rev().take_while(|c| **c == ' ' || **c == '\t').count();
            head[head.len() - n..].to_vec()
        };
        let indent_s = st(&indent);
        for flip in [false, true] {
            let (test, order): (Text, Vec<&(Text, Text)>) = if flip {
                match negated(&cond) {
                    Some(t) if !t.is_empty() => (t, vec![&arms[1], &arms[0]]),
                    _ => continue,
                }
            } else {
                (cond.clone(), vec![&arms[0], &arms[1]])
            };
            let mut blocks: Vec<String> = vec![];
            for (prefix, value) in order {
                let vtext = if template.3 || atomic(value) { st(value) } else { format!("({})", st(value)) };
                let use_ = format!("{}{}{}", st(slice(source, template.0, template.1)), vtext, st(slice(source, template.2, end)));
                blocks.push(format!("{{{}\n{indent_s}    {use_}\n{indent_s}}}", st(rstrip(prefix))));
            }
            let text = format!("if ({}) {} else {}", st(&test), blocks[0], blocks[1]);
            let mut es: Vec<(usize, usize, Text)> = vec![(edits[0].0, edits[0].1, t_of(&text))];
            es.extend(edits[1..].iter().map(|&(a, b)| (a, b, vec![])));
            out.push((FAMILY.to_string(), edit(source, &es)));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "override_store_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const COMMAND: &str = "void f(void) {\n    u32 c;\n    switch (m) {\n    case 1:\n        c = 0x800000;\n        if (frame & 1) {\n            c = 0xFF0000;\n        }\n        { Gfx_ *g = gfx++; g->w0 = 0xFA000000; g->w1 = c | 0xFF; }\n        { Gfx_ *g = gfx++; g->w0 = 0xFC11B223; g->w1 = 0xFF67CFE7; }\n        break;\n    }\n}\n";

    #[test]
    fn a_braced_command_block_is_the_use() {
        let out = kids(COMMAND);
        assert!(!out.is_empty(), "{out:#?}");
        let c = &out[0];
        assert!(c.contains("    u32 c;\n") == false, "{c}");
        assert!(
            c.contains("        if (frame & 1) {\n            { Gfx_ *g = gfx++; g->w0 = 0xFA000000; g->w1 = 0xFF0000 | 0xFF; }\n        } else {\n            { Gfx_ *g = gfx++; g->w0 = 0xFA000000; g->w1 = 0x800000 | 0xFF; }\n        }\n        { Gfx_ *g = gfx++; g->w0 = 0xFC11B223;"),
            "{c}"
        );
        // only the one use moves: the next command stays after the join
        assert_eq!(c.matches("0xFC11B223").count(), 1, "{c}");
    }

    #[test]
    fn a_block_that_writes_or_branches_is_no_use() {
        for block in [
            "{ Gfx_ *g = gfx++; c = 1; g->w1 = 2; }",
            "{ Gfx_ *g = gfx++; g->w1 = c; g->w0 = c; }",
            "{ Gfx_ *g = gfx++; if (g) g->w1 = c; }",
            "{ Gfx_ *g = gfx++; { g->w1 = c; } }",
            "{ Gfx_ *g = gfx++; h(&c); }",
            "{ Gfx_ *g = gfx++; g->w1 = c++; }",
        ] {
            let src = COMMAND.replace("{ Gfx_ *g = gfx++; g->w0 = 0xFA000000; g->w1 = c | 0xFF; }", block);
            assert!(kids(&src).is_empty(), "{block}: {:#?}", kids(&src));
        }
    }

    #[test]
    fn a_statement_use_still_splits() {
        let src = "void f(void) {\n    u32 c;\n    c = 1;\n    if (x) {\n        c = 2;\n    }\n    g(c);\n}\n";
        let out = kids(src);
        assert!(out.iter().any(|c| c.contains("if (x) {\n        g(2);\n    } else {\n        g(1);\n    }")), "{out:#?}");
    }
}
