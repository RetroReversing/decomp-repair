//! cast_only_param_narrow: a wide parameter that the body only ever reads through one narrowing cast
//! (`void f(s32 pos)` with every use written `(u8)pos`), declared with a narrower type.
//!
//! Every use truncates to the cast's width, so any parameter type at least that wide gives the same values; but the
//! declared type decides the mode GCC copies the incoming register into, and with it the order of the entry copies
//! and which pseudo the allocator sees. In a 548-instruction N64 path builder (SN GCC 2.7.2 `-O1`), `u8 id, s32 pos`
//! with `(u8)pos` everywhere copied `$a1` before `$a0` where the target copies `$a0` first; `s16 pos` (or `u16`)
//! matched those rows (70 -> 60), while `u8 pos` was far worse (1680). One child per type between the cast's width and
//! the declared one, plus the cast's own type.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "cast_only_param_narrow";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const WIDE: &[&str] = &["s32", "u32", "int", "unsigned int", "signed int"];

/// The cast type, its width, and the narrower parameter types to offer for it.
fn narrowings(cast: &str) -> Option<&'static [&'static str]> {
    match cast {
        "u8" | "unsigned char" => Some(&["s16", "u16", "u8"]),
        "s8" | "signed char" | "char" => Some(&["s16", "u16", "s8"]),
        "u16" | "unsigned short" => Some(&["u16"]),
        "s16" | "short" | "signed short" => Some(&["s16"]),
        _ => None,
    }
}

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn close_of(s: &str, open: usize) -> Option<usize> {
    let (o, c) = match s[open..].chars().next()? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, ch) in s[open..].char_indices() {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

fn words(s: &str, word: &str) -> Vec<usize> {
    let b = s.as_bytes();
    s.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| (i == 0 || !ident(b[i - 1] as char)) && b.get(i + word.len()).is_none_or(|c| !ident(*c as char)))
        .collect()
}

/// The cast written right before position `at` (`(u8)` or `( u8 )`), if any.
fn cast_before(s: &str, at: usize) -> Option<String> {
    let head = s[..at].trim_end();
    let inner = head.strip_suffix(')')?;
    let open = inner.rfind('(')?;
    let ty = inner[open + 1..].split_whitespace().collect::<Vec<_>>().join(" ");
    narrowings(&ty).map(|_| ty)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some((paren, close, open)) = words(&src, &fname).into_iter().find_map(|at| {
        let after = src[at + fname.len()..].trim_start();
        let paren = src.len() - after.len();
        if !after.starts_with('(') {
            return None;
        }
        let close = close_of(&src, paren)?;
        let rest = src[close + 1..].trim_start();
        rest.starts_with('{').then(|| (paren, close, src.len() - rest.len()))
    }) else {
        return vec![];
    };
    let Some(end) = close_of(&src, open) else { return vec![] };
    // The body, and every `#define` line up to its end (a macro the body calls can read the parameter too).
    let mut texts: Vec<String> = vec![src[open..=end].lines().filter(|l| !l.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n")];
    texts.extend(src[..=end].lines().filter(|l| l.trim_start().starts_with('#')).map(str::to_string));
    let mut out = vec![];
    let mut offset = paren + 1;
    for param in src[paren + 1..close].split(',') {
        let start = offset + (param.len() - param.trim_start().len());
        offset += param.len() + 1;
        let decl = param.trim();
        let Some(split) = decl.rfind(|c: char| !ident(c)) else { continue };
        let (ty, pname) = (decl[..split + 1].split_whitespace().collect::<Vec<_>>().join(" "), &decl[split + 1..]);
        if pname.is_empty() || !WIDE.contains(&ty.as_str()) {
            continue;
        }
        let casts: Vec<Option<String>> =
            texts.iter().flat_map(|t| words(t, pname).into_iter().map(move |u| cast_before(t, u))).collect();
        let Some(Some(first)) = casts.first().cloned() else { continue };
        if casts.iter().any(|c| c.as_deref() != Some(first.as_str())) {
            continue;
        }
        // Not an lvalue: a cast use is never assigned, and `&param` would need a cast before `&`.
        for narrow in narrowings(&first).unwrap() {
            let mut child = src.clone();
            child.replace_range(start..start + decl.len(), &format!("{narrow} {pname}"));
            out.push((FAMILY.to_string(), cs(&child)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_only_param_narrow.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn narrows_a_parameter_read_only_through_one_cast() {
        let res = run("void f(u8 id, s32 pos) {\n    if ((u8)pos) g(id, (u8) pos * 2);\n}\n");
        assert_eq!(res.len(), 3, "{res:?}");
        assert!(res[0].starts_with("void f(u8 id, s16 pos) {"), "{}", res[0]);
        assert!(res[1].starts_with("void f(u8 id, u16 pos) {"), "{}", res[1]);
        assert!(res[2].starts_with("void f(u8 id, u8 pos) {"), "{}", res[2]);
    }

    #[test]
    fn leaves_an_uncast_use_or_mixed_casts() {
        assert!(run("void f(s32 pos) {\n    g((u8)pos, pos);\n}\n").is_empty());
        assert!(run("void f(s32 pos) {\n    g((u8)pos, (s8)pos);\n}\n").is_empty());
        assert!(run("void f(s16 pos) {\n    g((u8)pos);\n}\n").is_empty());
        assert!(run("#define P() g(pos)\nvoid f(s32 pos) {\n    P();\n    g((u8)pos);\n}\n").is_empty());
    }

    #[test]
    fn reads_casts_in_macros_and_skips_body_defines() {
        let res = run("#define P() g((u8)pos * 2)\nvoid f(s32 pos) {\n    #define r buf.r\n    P();\n    r[0] = (u8)pos;\n}\n");
        assert_eq!(res.len(), 3, "{res:?}");
    }
}
