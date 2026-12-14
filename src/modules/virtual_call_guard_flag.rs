//! virtual_call_guard_flag: two m2c spellings that an SN GCC 2.8.1 virtual-call predicate needed changed together.
//!
//! 1. The this-adjustment of a virtual call is a byte count (an `s16` read from the vtable entry), but m2c adds it to
//!    the object pointer it typed `void **`, so C scales it: `sll $a0,$a0,2` before the `addu`. Written as a byte
//!    step, `(s8 *)P + (*(s16 *)...)`, the shift goes.
//! 2. An entry guard `if (A < B) { return K; }` compiles to `slti; bnez`; the target's `slti; xori; beqz` is the
//!    guard's value held in a flag first: `flag = A >= B; if (!flag) { return K; }`.
//!
//! Each step alone helps, so the family offers each, and also both in one child (the case needed both).
//!
//! Case: a 36-instruction SN GCC 2.8.1 `-O2` N64 predicate comparing two objects' virtual results: saved best 500;
//! the byte step alone 300, the flag alone 200, both 0. Why the flag gives `xori` is a hypothesis, not traced in the
//! compiler: the `>=` is computed into a pseudo as `slti; xori` and the `if` tests that pseudo.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "virtual_call_guard_flag",
    families: &["virtual_call_guard_flag"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "virtual_call_guard_flag";
const FLAG: &str = "__repair_flag";
const ADJUST: &str = "+ (*(s16 *)";

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Start of the operand that ends just before `end` (an identifier, or a balanced parenthesised expression).
fn operand_start(b: &[u8], end: usize) -> Option<usize> {
    let mut i = end;
    while i > 0 && b[i - 1] == b' ' {
        i -= 1;
    }
    if i == 0 {
        return None;
    }
    if b[i - 1] == b')' {
        let mut depth = 0i32;
        let mut j = i;
        while j > 0 {
            j -= 1;
            match b[j] {
                b')' => depth += 1,
                b'(' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j);
                    }
                }
                _ => {}
            }
        }
        return None;
    }
    let mut j = i;
    while j > 0 && is_ident(b[j - 1]) {
        j -= 1;
    }
    (j < i && !b[j].is_ascii_digit()).then_some(j)
}

/// Whether `name` is declared as a word-sized pointer (`T **name` or `void *name`), whose `+` C would scale.
fn scaled_pointer_local(src: &str, name: &str) -> bool {
    for line in src.lines() {
        let t = line.trim();
        let Some(decl) = t.strip_suffix(';') else { continue };
        let Some(star) = decl.rfind('*') else { continue };
        if decl[star + 1..].trim() != name {
            continue;
        }
        let ty = decl[..=star].trim();
        let stars = ty.chars().filter(|&c| c == '*').count();
        let base = ty.trim_end_matches(|c| c == '*' || c == ' ');
        if base.contains('(') || base.contains('=') {
            continue;
        }
        if stars >= 2 || base.ends_with("void") {
            return true;
        }
    }
    false
}

/// The this-adjustment rewrite: every `P + (*(s16 *)...)` whose `P` is a `void *`/`T **` local or a dereference of
/// a `T ***` cast, as a byte step.
fn byte_adjust(src: &str) -> Option<String> {
    let b = src.as_bytes();
    let mut inserts = Vec::new();
    let mut from = 0;
    while let Some(p) = src[from..].find(ADJUST) {
        let at = from + p;
        from = at + ADJUST.len();
        let Some(start) = operand_start(b, at) else { continue };
        let operand = src[start..at].trim_end();
        let scaled = if operand.starts_with('(') {
            let inner = operand.trim_start_matches('(');
            inner.starts_with("*(") && inner.contains("***)")
        } else {
            scaled_pointer_local(src, operand)
        };
        if scaled && !src[..start].trim_end().ends_with("(s8 *)") {
            inserts.push(start);
        }
    }
    if inserts.is_empty() {
        return None;
    }
    let mut out = src.to_string();
    for &at in inserts.iter().rev() {
        out.insert_str(at, "(s8 *)");
    }
    Some(out)
}

fn inverse(op: &str) -> Option<&'static str> {
    Some(match op {
        "<" => ">=",
        ">=" => "<",
        ">" => "<=",
        "<=" => ">",
        "==" => "!=",
        "!=" => "==",
        _ => return None,
    })
}

/// Split `cond` at its one top-level relational operator.
fn compare(cond: &str) -> Option<(&str, &'static str, &str)> {
    let b = cond.as_bytes();
    let mut depth = 0i32;
    let mut found = None;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'&' | b'|' | b'?' | b',' if depth == 0 => return None,
            b'<' | b'>' | b'=' | b'!' if depth == 0 => {
                let two = b.get(i + 1) == Some(&b'=');
                if b.get(i + 1) == Some(&b[i]) && b[i] != b'=' {
                    return None; // a shift
                }
                if (b[i] == b'=' || b[i] == b'!') && !two {
                    i += 1;
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                let len = if two { 2 } else { 1 };
                found = Some((i, len));
                i += len;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    let (at, len) = found?;
    let op = inverse(&cond[at..at + len])?;
    Some((cond[..at].trim(), op, cond[at + len..].trim()))
}

/// Byte range of the closing `)` for the `(` at `open`.
fn closing(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The function body's opening brace for `name`.
fn body_open(src: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(p) = src[from..].find(name) {
        let at = from + p;
        from = at + name.len();
        let b = src.as_bytes();
        if at > 0 && is_ident(b[at - 1]) {
            continue;
        }
        let rest = src[from..].trim_start();
        if !rest.starts_with('(') {
            continue;
        }
        let open = src.len() - rest.len();
        let close = closing(b, open)?;
        let after = src[close + 1..].trim_start();
        if after.starts_with('{') {
            return Some(src.len() - after.len());
        }
    }
    None
}

/// The first statement of the body when it is `if (A REL B) { return K; }` with a constant `K`: the guard rewritten
/// through a flag local declared first in the body.
fn guard_flag(src: &str, name: &str) -> Option<String> {
    if src.contains(FLAG) {
        return None;
    }
    let open = body_open(src, name)?;
    let b = src.as_bytes();
    // Skip the declarations: lines ending in `;` that start with a type word and have no `(` call or `=`.
    let mut pos = open + 1;
    loop {
        let rest = &src[pos..];
        let trimmed = rest.trim_start();
        let line_start = src.len() - trimmed.len();
        if trimmed.starts_with("if") && !trimmed[2..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            pos = line_start;
            break;
        }
        let end = line_start + trimmed.find(';')?;
        let stmt = &src[line_start..end];
        let first = stmt.split_whitespace().next()?;
        let is_decl = !stmt.contains('=') && !stmt.contains('{') && stmt.split_whitespace().count() >= 2
            && first.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && first != "return";
        if !is_decl {
            return None;
        }
        pos = end + 1;
    }
    let cond_open = pos + src[pos..].find('(')?;
    let cond_close = closing(b, cond_open)?;
    let cond = &src[cond_open + 1..cond_close];
    let (lhs, inv, rhs) = compare(cond)?;
    let after = src[cond_close + 1..].trim_start();
    let brace = after.starts_with('{');
    let body = if brace { after[1..].trim_start() } else { after };
    let ret = body.strip_prefix("return")?;
    let semi = ret.find(';')?;
    let value = ret[..semi].trim();
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    let mut end = src.len() - ret.len() + semi + 1;
    if brace {
        let tail = src[end..].trim_start();
        if !tail.starts_with('}') {
            return None;
        }
        end = src.len() - tail.len() + 1;
    }
    let indent: String = {
        let line = src[..pos].rfind('\n').map_or(0, |n| n + 1);
        src[line..pos].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
    };
    let lhs = if lhs.contains(' ') && !lhs.starts_with('(') { format!("({lhs})") } else { lhs.to_string() };
    let rhs = if rhs.contains(' ') && !rhs.starts_with('(') { format!("({rhs})") } else { rhs.to_string() };
    let replacement = format!(
        "{FLAG} = {lhs} {inv} {rhs};\n{indent}if (!{FLAG}) {{\n{indent}    return {value};\n{indent}}}"
    );
    let mut out = String::with_capacity(src.len() + 64);
    out.push_str(&src[..=open]);
    out.push_str(&format!("\n{indent}s32 {FLAG};"));
    out.push_str(&src[open + 1..pos]);
    out.push_str(&replacement);
    out.push_str(&src[end..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut texts: Vec<String> = Vec::new();
    let adjusted = byte_adjust(&src);
    let flagged = guard_flag(&src, &name);
    if let (Some(a), Some(_)) = (&adjusted, &flagged) {
        if let Some(both) = guard_flag(a, &name) {
            texts.push(both);
        }
    }
    texts.extend(adjusted);
    texts.extend(flagged);
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for t in texts {
        let t = cs(&t);
        if t != source && !out.iter().any(|(_, c)| *c == t) {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "virtual_call_guard_flag.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The saved best of the 36-instruction SN GCC 2.8.1 predicate (m2c's spelling, shortened to its shape).
    const SRC: &str = "extern s32 D_80081AD0;
extern s32 D_8008B3E8;

s32 func_80016CF0(void) {
  s32 temp_s0;
  void **temp_v0;
  void *temp_v1_2;
  if (D_8008B3E8 < 6)
  {
    return 0;
  }
  temp_v0 = (*(void ***)((s8 *)(*(void **)((s8 *)&D_80081AD0 + 0)) + 0x44));
  temp_v1_2 = *temp_v0;
  temp_s0 = (*(s16 *)((s8 *)((*(void *(**)(void *, s32))((s8 *)temp_v1_2 + 0x44))(temp_v0 + (*(s16 *)((s8 *)temp_v1_2 + 0x40)), 9)) + 4));
  return temp_s0 == (*(s16 *)((s8 *)((*(void *(**)(void *, s32))((s8 *)(*((*(void ***)((s8 *)(*(void **)((s8 *)&D_80081AD0 + 4)) + 0x44)))) + 0x44))(((*(void ***)((s8 *)(*(void **)((s8 *)&D_80081AD0 + 4)) + 0x44))) + (*(s16 *)((s8 *)(*((*(void ***)((s8 *)(*(void **)((s8 *)&D_80081AD0 + 4)) + 0x44)))) + 0x40)), 9)) + 4));
  return 0;
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_80016CF0"))
            .into_iter()
            .map(|(f, t)| {
                assert_eq!(f, cs(FAMILY));
                t.iter().collect()
            })
            .collect()
    }

    #[test]
    fn offers_both_steps_together_then_each() {
        let out = texts(SRC);
        assert_eq!(out.len(), 3);
        let both = &out[0];
        assert!(both.contains("s32 func_80016CF0(void) {\n  s32 __repair_flag;\n  s32 temp_s0;"));
        assert!(both.contains(
            "  __repair_flag = D_8008B3E8 >= 6;\n  if (!__repair_flag) {\n      return 0;\n  }\n  temp_v0 ="
        ));
        assert!(both.contains("((s8 *)temp_v0 + (*(s16 *)"));
        assert!(both.contains("((s8 *)((*(void ***)((s8 *)(*(void **)((s8 *)&D_80081AD0 + 4)) + 0x44))) + (*(s16 *)"));
        assert!(!out[1].contains(FLAG) && out[1].contains("(s8 *)temp_v0 +"));
        assert!(out[2].contains(FLAG) && !out[2].contains("(s8 *)temp_v0 +"));
    }

    #[test]
    fn leaves_byte_pointers_and_other_guards_alone() {
        let byte = "s32 f(void) {\n  s8 *p;\n  return g(p + (*(s16 *)((s8 *)q + 0x40)));\n}\n";
        assert!(texts(byte).is_empty());
        let not_first = "s32 func_80016CF0(s32 a) {\n  s32 b;\n  b = a;\n  if (b < 6) {\n    return 0;\n  }\n  return b;\n}\n";
        assert!(texts(not_first).is_empty());
        let and_guard = "s32 func_80016CF0(s32 a) {\n  if (a < 6 && a) {\n    return 0;\n  }\n  return a;\n}\n";
        assert!(texts(and_guard).is_empty());
        let shift = "s32 func_80016CF0(s32 a) {\n  if (a << 2) {\n    return 0;\n  }\n  return a;\n}\n";
        assert!(texts(shift).is_empty());
    }

    #[test]
    fn rewrites_a_plain_entry_guard() {
        let src = "s32 func_80016CF0(s32 a) {\n    s32 b;\n    if (a != 3) return -1;\n    return a;\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    s32 __repair_flag;\n    s32 b;\n    __repair_flag = a == 3;\n    if (!__repair_flag) {\n        return -1;\n    }\n    return a;"));
    }
}
