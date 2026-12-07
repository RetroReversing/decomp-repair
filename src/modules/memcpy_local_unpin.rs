//! memcpy_local_unpin: locals pinned to the stack by hand (`volatile`, loaded with `__builtin_memcpy(&x, &E, 8)`,
//! read back a byte at a time through `((u8 *) (&x))[7]`), written as the plain locals they stand for (`x = E;`,
//! `(u8) x`).
//!
//! GCC 2.7.2 spills 64-bit pseudos it has no register pair left for, and the spill looks like a stack variable: the
//! value stored after it is made, reloaded for every use, its low byte read with `lbu` from the slot. Agents copied
//! that with `volatile` and address-taking, which keeps the slots but changes the code around them (an addressable
//! local is never a pseudo, so it is reloaded where reload would have inherited a register, and the spill order no
//! longer decides the slots). An N64 game's time-to-digits function (SN GCC 2.7.2 `sn-n64-272-0001 -G0 -mips3 -O1`)
//! had two such locals: unpinned together (each alone, or the `volatile` alone, was worse) it went 230 -> 0, the
//! compiler spilling both by itself.
//!
//! Only locals that are pinned this way are touched: a `volatile` (or not) local of the function that is the
//! destination of a `memcpy`/`__builtin_memcpy` of its own size, or read through a `u8` cast of its address at its
//! low (big-endian) byte. Children: all of them at once, then each alone.

use super::{cs, RustRepairMeta};

const FAMILY: &str = "memcpy_local_unpin";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "memcpy_local_unpin",
    families: &["memcpy_local_unpin"],
    needs: &["source", "name"],
    order: 1508,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn size_of(ty: &str) -> Option<usize> {
    match ty.split_whitespace().collect::<Vec<_>>().join(" ").as_str() {
        "s64" | "u64" | "long long" | "unsigned long long" | "f64" | "double" => Some(8),
        "s32" | "u32" | "int" | "unsigned int" | "f32" | "float" | "long" | "unsigned long" => Some(4),
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        _ => None,
    }
}

fn matching(s: &str, open: usize, o: u8, c: u8) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &ch) in s.as_bytes().iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn occurrences(s: &str, id: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = s[from..].find(id) {
        let at = from + p;
        let end = at + id.len();
        if (at == 0 || !is_ident(b[at - 1] as char)) && (end >= b.len() || !is_ident(b[end] as char)) {
            out.push(at);
        }
        from = at + id.len().max(1);
    }
    out
}

fn body(src: &str, name: &str) -> Option<(usize, usize)> {
    for at in occurrences(src, name) {
        let rest = &src[at + name.len()..];
        let t = rest.trim_start();
        if !t.starts_with('(') {
            continue;
        }
        let open = at + name.len() + (rest.len() - t.len());
        let close = matching(src, open, b'(', b')')?;
        let after = &src[close + 1..];
        let a = after.trim_start();
        if a.starts_with('{') {
            let brace = close + 1 + (after.len() - a.len());
            return Some((brace + 1, matching(src, brace, b'{', b'}')?));
        }
    }
    None
}

/// Remove spaces so `((u8 *) (&x))[7]` and `((u8*)&x)[7]` compare alike.
fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Local declarations of the body: (line index, volatile, type, name).
fn locals(lines: &[String]) -> Vec<(usize, bool, String, String)> {
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        let Some(t) = t.strip_suffix(';') else { continue };
        if t.contains(|c: char| matches!(c, '=' | '(' | ',' | '[' | '*')) {
            continue;
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        if words.len() < 2 {
            continue;
        }
        let vol = words[0] == "volatile";
        let rest: Vec<&str> = words.iter().copied().filter(|w| *w != "volatile").collect();
        let name = rest[rest.len() - 1];
        let ty = rest[..rest.len() - 1].join(" ");
        if size_of(&ty).is_some() && name.chars().all(is_ident) {
            out.push((i, vol, ty, name.to_string()));
        }
    }
    out
}

/// `[__builtin_]memcpy([(void *)]&x, &E, N);` on one line: E.
fn memcpy_source(line: &str, x: &str, size: usize) -> Option<String> {
    let t = line.trim();
    let t = t.strip_prefix("__builtin_memcpy").or_else(|| t.strip_prefix("memcpy"))?.trim_start();
    if !t.starts_with('(') || !t.ends_with(");") {
        return None;
    }
    let args = &t[1..t.len() - 2];
    let mut depth = 0i32;
    let mut parts = vec![String::new()];
    for c in args.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth == 0 {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    if parts.len() != 3 {
        return None;
    }
    let dest = squash(&parts[0]);
    let dest = dest.strip_prefix("(void*)").unwrap_or(&dest);
    if dest != format!("&{x}") && dest != format!("(&{x})") {
        return None;
    }
    let n = squash(&parts[2]);
    if n != size.to_string() && n != format!("sizeof({x})") && n != "sizeof(*&x)".replace('x', x) {
        return None;
    }
    let src = parts[1].trim();
    let src = src.strip_prefix("(void *)").or_else(|| src.strip_prefix("(void*)")).unwrap_or(src).trim();
    let e = src.strip_prefix('&')?.trim();
    if e.is_empty() {
        return None;
    }
    Some(e.to_string())
}

/// The spellings of a low-byte read of `x` (size `size`) through its address.
fn byte_reads(x: &str, size: usize) -> Vec<String> {
    let k = size - 1;
    vec![format!("((u8*)(&{x}))[{k}]"), format!("((u8*)&{x})[{k}]"), format!("((u8*)(&{x}))[{k}]")]
}

/// Replace every low-byte read of `x` in `line` (comparing without spaces); `None` when there is none.
fn replace_byte_reads(line: &str, x: &str, size: usize) -> Option<String> {
    let pats = byte_reads(x, size);
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut hit = false;
    'outer: while i < chars.len() {
        if chars[i] == '(' {
            // the longest squashed prefix starting here
            let mut sq = String::new();
            let mut j = i;
            while j < chars.len() && sq.len() < 64 {
                if !chars[j].is_whitespace() {
                    sq.push(chars[j]);
                }
                j += 1;
                if pats.iter().any(|p| *p == sq) {
                    out.push_str(&format!("(u8) {x}"));
                    i = j;
                    hit = true;
                    continue 'outer;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    hit.then_some(out)
}

/// Unpin `x` in `lines`; false when it is not pinned this way.
fn unpin(lines: &mut [String], decl: usize, vol: bool, ty: &str, x: &str) -> bool {
    let size = size_of(ty).unwrap();
    let mut changed = false;
    for i in 0..lines.len() {
        if i == decl {
            continue;
        }
        if let Some(e) = memcpy_source(&lines[i], x, size) {
            let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
            lines[i] = format!("{indent}{x} = {e};");
            changed = true;
        } else if let Some(l) = replace_byte_reads(&lines[i], x, size) {
            lines[i] = l;
            changed = true;
        }
    }
    if !changed {
        return false;
    }
    // what is left must not take the address any more
    if lines.iter().enumerate().any(|(i, l)| i != decl && squash(l).contains(&format!("&{x}")) && !squash(l).contains(&format!("&&{x}"))) {
        return false;
    }
    if vol {
        let indent: String = lines[decl].chars().take_while(|c| c.is_whitespace()).collect();
        lines[decl] = format!("{indent}{ty} {x};");
    }
    true
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some((lo, hi)) = body(&src, &name) else { return vec![] };
    let lines: Vec<String> = src[lo..hi].split('\n').map(String::from).collect();
    let rebuild = |l: &[String]| -> Vec<char> { format!("{}{}{}", &src[..lo], l.join("\n"), &src[hi..]).chars().collect() };
    let decls = locals(&lines);
    let mut singles: Vec<Vec<String>> = Vec::new();
    let mut all = lines.clone();
    let mut count = 0;
    for (decl, vol, ty, x) in &decls {
        let mut one = lines.clone();
        if unpin(&mut one, *decl, *vol, ty, x) {
            singles.push(one);
            if unpin(&mut all, *decl, *vol, ty, x) {
                count += 1;
            }
        }
    }
    let mut out: Vec<Vec<char>> = Vec::new();
    if count > 1 {
        out.push(rebuild(&all));
    }
    for one in &singles {
        let t = rebuild(one);
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "memcpy_local_unpin.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| {
            assert_eq!(f, cs(FAMILY));
            t.iter().collect()
        }).collect()
    }

    // The time-to-digits function (SN GCC 2.7.2 -O1): 230 -> 0 with both locals unpinned.
    const DIGITS: &str = "void f(S *s)
{
  volatile s64 n;
  volatile s64 q1;
  s64 q2;

  __builtin_memcpy((void *)&n, &s->unk8, 8);
  q1 = n / 10;
  n -= q1 * 10;
  q2 = q1 / 10;
  q1 -= q2 * 10;
  s->out[5] = q2;
  s->out[6] = ((u8 *) (&q1))[7];
  s->out[7] = ((u8 *) (&n))[7];
}
";

    #[test]
    fn unpins_the_hand_spilled_locals() {
        let out = texts(DIGITS);
        assert_eq!(out.len(), 3);
        assert_eq!(
            out[0],
            "void f(S *s)
{
  s64 n;
  s64 q1;
  s64 q2;

  n = s->unk8;
  q1 = n / 10;
  n -= q1 * 10;
  q2 = q1 / 10;
  q1 -= q2 * 10;
  s->out[5] = q2;
  s->out[6] = (u8) q1;
  s->out[7] = (u8) n;
}
"
        );
        assert!(out[1].contains("  s64 n;\n  volatile s64 q1;\n") && out[1].contains("  n = s->unk8;\n"));
        assert!(out[2].contains("  volatile s64 n;\n  s64 q1;\n") && out[2].contains("(u8) q1;"));
    }

    #[test]
    fn leaves_other_locals_alone() {
        // a byte that is not the low one
        assert!(texts("void f(u8 *o) {\n  volatile u32 x;\n  x = 3;\n  o[0] = ((u8 *) &x)[0];\n}\n").is_empty());
        // a copy of another size
        assert!(texts("void f(u32 *p) {\n  u32 x;\n  memcpy(&x, p, 2);\n  g(x);\n}\n").is_empty());
        // the address is still taken elsewhere
        assert!(texts("void f(u8 *o) {\n  u32 x;\n  x = 3;\n  h(&x);\n  o[0] = ((u8 *) &x)[3];\n}\n").is_empty());
    }
}
