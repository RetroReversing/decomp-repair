//! Rust-only repair: a pointer cursor started at a symbol and stepped beside a loop counter, written as the symbol
//! indexed by the counter; with it, a base local set again to the same symbol after the loop is read as the symbol.
//!
//! ```text
//! v = (Rec *)&tbl; i = 0; p = (s32 *)buf;        v = (Rec *)&tbl; i = 0;
//! do {                                            do {
//!     v[i].ptr = p;                        ->         v[i].ptr = (s32 *)buf + i * 8;
//!     ...                                             ...
//!     do { i += 1; p += 8; } while (0);               i += 1;
//! } while (i < 9);                                } while (i < 9);
//! v = (Rec *)&tbl;                                ((Rec *)&tbl)->a = x;
//! v->a = x;
//! ```
//!
//! GCC's loop pass makes the stepped pointer itself from `buf + i * 32` (strength reduction): its start is a giv
//! the pass emits in the loop's preheader after the hoisted invariants. m2c reads it back as a user cursor set before
//! the loop, so its `lui/addiu` lands before the hoisted constants instead of last. The base local m2c sets again
//! after the loop is one more pseudo too, and takes the address registers the other way round. On an SN GCC 2.8.1
//! N64 init function (`-G0 -mips3 -O2 -mgas -meb -mcpu=VR4300 -mhard-float -mfp64`, ~70 instructions) the saved best
//! scored 300: the base read as the symbol gave 270, and the cursor as the index with it gave 0. Children: both
//! edits as one child, then each alone, then the index written in byte units (`(T *)(sym + i * 32)`).
//! (The preheader order is read from the judged output; the loop.c reading is a hypothesis.)
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_cursor_counter_index",
    families: &["symbol_cursor_counter_index"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "symbol_cursor_counter_index";

fn is_ident(t: &str) -> bool {
    let mut c = t.chars();
    matches!(c.next(), Some(f) if f == '_' || f.is_ascii_alphabetic()) && c.all(|x| x == '_' || x.is_ascii_alphanumeric())
}

fn word(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

/// Byte positions of whole-word `name` in `s`.
fn uses(s: &str, name: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = s[from..].find(name) {
        let at = from + i;
        let end = at + name.len();
        let before = at == 0 || !word(b[at - 1] as char);
        let after = end >= b.len() || !word(b[end] as char);
        if before && after {
            out.push(at);
        }
        from = end;
    }
    out
}

fn replace_word(s: &str, name: &str, with: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for at in uses(s, name) {
        out.push_str(&s[last..at]);
        out.push_str(with);
        last = at + name.len();
    }
    out.push_str(&s[last..]);
    out
}

/// `x = RHS;` on one line: (x, RHS).
fn assign(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    let (l, r) = t.split_once(" = ")?;
    let l = l.trim();
    (is_ident(l) && !r.contains(';')).then_some((l, r.trim()))
}

/// `(T *)SYM`, `(T *)&SYM` or `SYM`: (pointer type with its star, the symbol expression, the bare symbol).
fn symbol_cast(rhs: &str) -> Option<(String, String)> {
    let r = rhs.trim();
    let (ty, rest) = match r.strip_prefix('(') {
        Some(x) => {
            let close = x.find(')')?;
            (x[..close].trim().to_string(), x[close + 1..].trim())
        }
        None => (String::new(), r),
    };
    if !ty.is_empty() && !ty.ends_with('*') {
        return None;
    }
    let bare = rest.strip_prefix('&').unwrap_or(rest);
    is_ident(bare).then(|| (ty, rest.to_string()))
}

/// The declared pointer type of local `p` (`T *p;` in the function's declarations), with its star.
fn declared_pointer(body: &str, p: &str) -> Option<String> {
    for line in body.lines() {
        let t = line.trim();
        if let Some(d) = t.strip_suffix(';') {
            if let Some(ty) = d.strip_suffix(p) {
                let ty = ty.trim_end();
                if ty.ends_with('*') && !ty.contains('=') && !ty.contains('(') && is_ident(ty.split_whitespace().next()?) {
                    return Some(ty.to_string());
                }
            }
        }
    }
    None
}

/// `C += 1;`/`C++;` and `P += K;` (bare or fenced in one `do { } while (0);` line): (C, P, K).
fn step(line: &str) -> Option<(String, String, i64)> {
    let mut t = line.trim();
    if let Some(x) = t.strip_prefix("do {").and_then(|x| x.strip_suffix("} while (0);")) {
        t = x.trim();
    }
    let parts: Vec<&str> = t.split(';').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if parts.len() != 2 {
        return None;
    }
    let one = |s: &str| -> Option<(String, i64)> {
        if let Some(v) = s.strip_suffix("++") {
            return is_ident(v.trim()).then(|| (v.trim().to_string(), 1));
        }
        let (l, r) = s.split_once("+=")?;
        let l = l.trim();
        let k: i64 = r.trim().parse().ok()?;
        is_ident(l).then(|| (l.to_string(), k))
    };
    let (a, ka) = one(parts[0])?;
    let (b, kb) = one(parts[1])?;
    if ka == 1 && kb != 0 {
        Some((a, b, kb))
    } else if kb == 1 && ka != 0 {
        Some((b, a, ka))
    } else {
        None
    }
}

/// The two separate step lines `C += 1;` and `P += K;` (adjacent, either order) at `i`.
fn split_step(lines: &[&str], i: usize) -> Option<(String, String, i64)> {
    if i + 1 >= lines.len() {
        return None;
    }
    let joined = format!("{} {}", lines[i].trim(), lines[i + 1].trim());
    step(&joined)
}

fn element_size(ty: &str) -> Option<i64> {
    let base = ty.trim_end_matches('*').trim();
    Some(match base {
        "s8" | "u8" | "char" | "unsigned char" | "signed char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "f32" | "float" | "long" => 4,
        "s64" | "u64" | "f64" | "double" | "long long" => 8,
        _ if base.ends_with('*') => 4,
        _ => return None,
    })
}

/// The cursor edit on the body lines: Some((lines, used byte form)) for each spelling.
fn cursor_edit(lines: &[&str], bytes: bool) -> Option<Vec<String>> {
    let body = lines.join("\n");
    for (si, sl) in lines.iter().enumerate() {
        let (c, p, k, width) = if let Some((c, p, k)) = step(sl) {
            (c, p, k, 1)
        } else if let Some((c, p, k)) = split_step(lines, si) {
            (c, p, k, 2)
        } else {
            continue;
        };
        // the loop: the nearest `do {` above the step whose closing line tests the counter
        let close = (si + width..lines.len()).find(|&j| lines[j].trim().starts_with("} while ("))?;
        if !lines[close].contains(c.as_str()) {
            continue;
        }
        let top = (0..si).rev().find(|&j| lines[j].trim() == "do {")?;
        // the cursor's start before the loop: `P = (T *)SYM;`, and the counter's `C = 0;`
        let start = (0..top).rev().find(|&j| assign(lines[j]).is_some_and(|(l, _)| l == p))?;
        let (_, rhs) = assign(lines[start])?;
        let (cast, sym) = symbol_cast(rhs)?;
        let counter = (0..top).rev().find(|&j| assign(lines[j]).is_some_and(|(l, _)| l == c))?;
        if assign(lines[counter])?.1 != "0" {
            continue;
        }
        let ty = if cast.is_empty() { declared_pointer(&body, &p)? } else { cast };
        // the cursor is read only inside the loop, before its step, and written nowhere else
        let mut ok = true;
        for (j, l) in lines.iter().enumerate() {
            let decl = l.trim().strip_suffix(';').is_some_and(|d| d.ends_with(p.as_str()) && d.trim_end_matches(p.as_str()).trim_end().ends_with('*'));
            if uses(l, &p).is_empty() || decl || j == start || (j >= si && j < si + width) {
                continue;
            }
            if !(j > top && j < si) || l.contains(&format!("{p} =")) || l.contains(&format!("{p} +=")) || l.contains(&format!("&{p}")) {
                ok = false;
            }
            if j > top && j < si && l.contains(&format!("{c} =")) {
                ok = false;
            }
        }
        if !ok {
            continue;
        }
        let index = if bytes {
            let size = element_size(&ty)?;
            format!("({ty})({sym} + {c} * {})", k * size)
        } else {
            format!("(({ty}){sym} + {c} * {k})")
        };
        let mut out = vec![];
        for (j, l) in lines.iter().enumerate() {
            if j == start {
                continue;
            }
            if j == si {
                let indent: String = l.chars().take_while(|ch| ch.is_whitespace()).collect();
                out.push(format!("{indent}{c} += 1;"));
                continue;
            }
            if width == 2 && j == si + 1 {
                continue;
            }
            if j > top && j < si {
                out.push(replace_word(l, &p, &index));
            } else {
                out.push(l.to_string());
            }
        }
        return Some(out);
    }
    None
}

/// The base edit: a local set again to the expression it was set to earlier, and read only through `->`/`[` from
/// there to the end, is read as that expression.
fn base_edit(lines: &[String]) -> Option<Vec<String>> {
    for (i, l) in lines.iter().enumerate() {
        let Some((b, rhs)) = assign(l) else { continue };
        let Some((cast, _)) = symbol_cast(rhs) else { continue };
        if cast.is_empty() {
            continue;
        }
        let earlier = (0..i).any(|j| assign(&lines[j]).is_some_and(|(x, r)| x == b && r == rhs));
        if !earlier {
            continue;
        }
        let rest = &lines[i + 1..];
        let mut ok = rest.iter().any(|x| !uses(x, b).is_empty());
        for x in rest {
            for at in uses(x, b) {
                let after = x[at + b.len()..].trim_start();
                if !(after.starts_with("->") || after.starts_with('[')) {
                    ok = false;
                }
                let before = x[..at].trim_end();
                if before.ends_with('&') {
                    ok = false;
                }
            }
            if assign(x).is_some_and(|(y, _)| y == b) {
                ok = false;
            }
        }
        if !ok {
            continue;
        }
        let expr = format!("({rhs})");
        let mut out: Vec<String> = lines[..i].to_vec();
        out.extend(rest.iter().map(|x| replace_word(x, b, &expr)));
        return Some(out);
    }
    None
}

fn body_bounds(text: &str, name: &str) -> Option<(usize, usize)> {
    let at = uses(text, name).into_iter().find(|&a| text[a + name.len()..].trim_start().starts_with('('))?;
    let open = at + text[at..].find('{')?;
    if text[at..open].contains(';') {
        return None;
    }
    let mut depth = 0i32;
    for (i, ch) in text[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((open + 1, open + i));
                }
            }
            _ => {}
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some((a, b)) = body_bounds(&text, &name) else { return vec![] };
    let (head, body, tail) = (&text[..a], &text[a..b], &text[b..]);
    let lines: Vec<&str> = body.split('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |ls: &[String]| {
        let t = cs(&format!("{head}{}{tail}", ls.join("\n")));
        if t != source && !out.iter().any(|(_, x)| *x == t) {
            out.push((cs(FAMILY), t));
        }
    };
    let owned: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
    let cursor = cursor_edit(&lines, false);
    if let Some(c) = &cursor {
        if let Some(both) = base_edit(c) {
            push(&both);
        }
        push(c);
    }
    if let Some(bonly) = base_edit(&owned) {
        push(&bonly);
    }
    if let Some(c) = cursor_edit(&lines, true) {
        if let Some(both) = base_edit(&c) {
            push(&both);
        }
        push(&c);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_cursor_counter_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 arg0) {\n    s32 *var_a0;\n    Rec *var_v1;\n    s32 var_a1;\n\n    g(arg0);\n    var_v1 = (Rec *)&D_8008D8EC;\n    var_a1 = 0;\n    var_a0 = (s32 *)D_8008D9EC;\n    do {\n        var_v1[var_a1].fieldC = var_a0;\n        var_v1[var_a1].field0 = 5;\n        do { var_a1 += 1; var_a0 += 8; } while (0);\n    } while (var_a1 < 9);\n    var_v1 = (Rec *)&D_8008D8EC;\n    var_v1->field8 = (s32 *)D_8008CEEC;\n    var_v1[1].field0 = 7;\n    h(arg0);\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn indexes_the_cursor_and_reads_the_base_as_the_symbol_in_one_child() {
        let v = texts(SRC);
        let first = &v[0];
        assert!(first.contains("var_v1[var_a1].fieldC = ((s32 *)D_8008D9EC + var_a1 * 8);"));
        assert!(!first.contains("var_a0 = (s32 *)D_8008D9EC;"));
        assert!(first.contains("        var_a1 += 1;\n    } while (var_a1 < 9);"));
        assert!(first.contains("((Rec *)&D_8008D8EC)->field8 = (s32 *)D_8008CEEC;\n    ((Rec *)&D_8008D8EC)[1].field0 = 7;"));
        assert!(!first.contains("    var_v1 = (Rec *)&D_8008D8EC;\n    var_v1->"));
        assert!(v.iter().any(|t| t.contains("(s32 *)(D_8008D9EC + var_a1 * 32)")));
    }

    #[test]
    fn declines_a_cursor_read_after_the_loop() {
        let src = SRC.replace("    h(arg0);", "    h(var_a0);");
        assert!(texts(&src).iter().all(|t| t.contains("var_a0 = (s32 *)D_8008D9EC;")));
    }
}
