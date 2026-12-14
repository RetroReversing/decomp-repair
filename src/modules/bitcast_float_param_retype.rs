//! bitcast_float_param_retype: an integer parameter (`s32`/`u32`/`int`) whose only uses in the
//! function body are pointer-bitcast float reads (`*(f32 *) &param` or `*(float *) &param`),
//! retyped directly to `f32`/`float` with the bitcast dereferences simplified to `param`.
//!
//! On MIPS O32 (e.g. IDO 7.1 `-O2`), float parameters after a leading pointer parameter arrive in
//! integer registers (`$a1`, `$a2`, `$a3`), so m2c or earlier attempts often declare them as `s32`
//! and read them via `*(f32 *) &arg1`. Under IDO 7.1, the pointer dereference changes expression
//! tree weight in commutative float additions (e.g. `add.s $f8, $f6, $f14` instead of
//! `add.s $f8, $f14, $f6`), which swapping C operands cannot fix. Retyping `s32 arg1` to `f32 arg1`
//! and replacing `*(f32 *) &arg1` with `arg1` closes the last 5-point regalloc diff (`5 -> 0`) on
//! an N64 orthographic matrix builder (`func_8022A848`).
use super::{cs, RustRepairMeta};

const FAMILY: &str = "bitcast_float_param_retype";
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

const INT_TYPES: &[&str] = &[
    "s32",
    "u32",
    "int",
    "unsigned int",
    "signed int",
    "long",
    "unsigned long",
    "M2C_UNK",
    "M2C_UNK32",
];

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
        .filter(|&i| {
            (i == 0 || !ident(b[i - 1] as char))
                && b.get(i + word.len()).is_none_or(|c| !ident(*c as char))
        })
        .collect()
}

/// If the use of `pname` at byte offset `at` in `s` is `*(f32 *)&pname` (or `*(float *)&pname`,
/// with optional whitespace), returns `(start, end, float_type)` covering the entire bitcast
/// expression, provided it is not the LHS of an assignment.
fn bitcast_span(s: &str, at: usize, len: usize) -> Option<(usize, usize, &'static str)> {
    let after = s[at + len..].trim_start();
    if after.starts_with('=') && !after.starts_with("==") {
        return None;
    }
    // Walk backwards past `&`
    let before_name = s[..at].trim_end();
    let before_amp = before_name.strip_suffix('&')?.trim_end();
    // Walk backwards past `)` of `(f32 *)`
    let before_rparen = before_amp.strip_suffix(')')?;
    let cast_open = before_rparen.rfind('(')?;
    let cast_inner = before_rparen[cast_open + 1..].trim();
    let ptr_base = cast_inner.strip_suffix('*')?.trim();
    let float_ty = match ptr_base {
        "f32" => "f32",
        "float" => "float",
        _ => return None,
    };
    let before_cast = before_rparen[..cast_open].trim_end();
    let before_star = before_cast.strip_suffix('*')?;
    let start = before_star.len();
    let end = at + len;
    Some((start, end, float_ty))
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
    let body = &src[open..=end];

    let mut out = vec![];
    let mut offset = paren + 1;
    for param in src[paren + 1..close].split(',') {
        let start = offset + (param.len() - param.trim_start().len());
        offset += param.len() + 1;
        let decl = param.trim();
        let Some(split) = decl.rfind(|c: char| !ident(c)) else { continue };
        let ty = decl[..split + 1].split_whitespace().collect::<Vec<_>>().join(" ");
        let pname = &decl[split + 1..];
        if pname.is_empty() || !INT_TYPES.contains(&ty.as_str()) {
            continue;
        }
        let uses = words(body, pname);
        if uses.is_empty() {
            continue;
        }
        let mut spans = Vec::with_capacity(uses.len());
        let mut float_ty: Option<&'static str> = None;
        let mut ok = true;
        for u in uses {
            if let Some((bs, be, fty)) = bitcast_span(body, u, pname.len()) {
                if let Some(prev) = float_ty {
                    if prev != fty {
                        ok = false;
                        break;
                    }
                } else {
                    float_ty = Some(fty);
                }
                spans.push((open + bs, open + be));
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let Some(fty) = float_ty else { continue };
        let mut child = src.clone();
        // Replace body occurrences in reverse order so offsets stay valid.
        for &(bs, be) in spans.iter().rev() {
            child.replace_range(bs..be, pname);
        }
        // Replace parameter declaration.
        child.replace_range(start..start + decl.len(), &format!("{fty} {pname}"));
        out.push((FAMILY.to_string(), cs(&child)));
        if out.len() >= LIMIT {
            return out;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bitcast_float_param_retype.variants" => {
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
    fn retypes_s32_param_read_only_via_f32_bitcast() {
        let src = "void f(void *arg0, s32 arg1, f32 arg2) {\n    f32 d = arg2 - *(f32 *) &arg1;\n    *(f32 *)arg0 = -(arg2 + *(f32 *)&arg1) / d;\n}\n";
        let res = run(src);
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(res[0].starts_with("void f(void *arg0, f32 arg1, f32 arg2) {"), "{}", res[0]);
        assert!(res[0].contains("f32 d = arg2 - arg1;"), "{}", res[0]);
        assert!(res[0].contains("-(arg2 + arg1) / d;"), "{}", res[0]);
    }

    #[test]
    fn skips_param_with_non_bitcast_use_or_assignment() {
        assert!(run("void f(s32 arg1) {\n    f32 x = *(f32 *)&arg1 + arg1;\n}\n").is_empty());
        assert!(run("void f(s32 arg1) {\n    *(f32 *)&arg1 = 1.0f;\n}\n").is_empty());
        assert!(run("void f(f32 arg1) {\n    f32 x = *(f32 *)&arg1;\n}\n").is_empty());
    }
}
