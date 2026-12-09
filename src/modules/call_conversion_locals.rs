//! call_conversion_locals: call arguments rounded through an integer (`(f32) (s32) (e)`) computed into integer locals
//! before the call (`ix = (s32) (e); ... f((f32) ix, ...)`), the locals shared by every such call of the function.
//!
//! The case (SN64 GCC 2.8.1, `-O2 -mfp64`, a 1,060-instruction N64 frame update, 470 -> 0): two projection blocks each
//! call one function with `(f32) (s32) (x * k + c), (f32) (s32) (y * k + c)`. The target converts the second argument
//! through `$v1` (`trunc.w.s; mfc1 $v1; mtc1 $v1, $f14`), every spelling inside the call through `$v0`. Locals set
//! once per call (block-scoped, or both conversions in one statement) changed nothing: cse and the first scheduler put
//! each conversion beside its use and the two block-local values share `$v0`. One `ix`/`iy` pair shared by both calls
//! makes each a value set in two blocks (a global pseudo for global.c), and the two take `$v0` and `$v1`. Observed on
//! one function; the shared and the per-call forms are both offered.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_conversion_locals",
    families: &["call_conversion_locals"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_conversion_locals";
const LIMIT: usize = 4;
const INTS: &[&str] = &["s32", "u32", "int", "s16", "u16", "s8", "u8"];
const FLOATS: &[&str] = &["f32", "f64", "float", "double"];

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

/// Top-level comma split of an argument list.
fn split_args(args: &str) -> Option<Vec<String>> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in args.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    (depth == 0).then(|| {
        out.push(cur.trim().to_string());
        out
    })
}

/// `(F) (I) rest` with F a float type and I an integer type: (F, I, rest).
fn rounded(arg: &str) -> Option<(String, String, String)> {
    let cast = |t: &str| -> Option<(String, String)> {
        let t = t.trim_start().strip_prefix('(')?;
        let close = t.find(')')?;
        Some((t[..close].trim().to_string(), t[close + 1..].trim_start().to_string()))
    };
    let (f, rest) = cast(arg)?;
    let (i, rest) = cast(&rest)?;
    (FLOATS.contains(&f.as_str()) && INTS.contains(&i.as_str()) && !rest.is_empty()).then_some((f, i, rest))
}

/// A one-line call statement with rounded arguments: (line index, indent, callee, args, [(arg index, F, I, rest)]).
type Call = (usize, String, String, Vec<String>, Vec<(usize, String, String, String)>);

fn calls(lines: &[&str]) -> Vec<Call> {
    let mut out = vec![];
    for (n, line) in lines.iter().enumerate() {
        let t = line.trim();
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let Some(open) = t.find('(') else { continue };
        let callee = t[..open].trim();
        if !is_ident(callee) || ["if", "while", "for", "switch", "return", "sizeof"].contains(&callee) {
            continue;
        }
        let Some(inner) = t.strip_suffix(");").map(|s| &s[open + 1..]) else { continue };
        let Some(args) = split_args(inner) else { continue };
        let found: Vec<_> = args.iter().enumerate()
            .filter_map(|(k, a)| rounded(a).map(|(f, i, r)| (k, f, i, r)))
            .collect();
        if !found.is_empty() {
            out.push((n, indent, callee.to_string(), args, found));
        }
    }
    out
}

fn rewrite(lines: &[&str], chosen: &[&Call], names: &dyn Fn(usize, usize) -> String) -> Vec<String> {
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    for (ci, (n, indent, callee, args, found)) in chosen.iter().enumerate() {
        let mut pre = String::new();
        let mut args = args.clone();
        for (slot, (k, f, i, rest)) in found.iter().enumerate() {
            let v = names(ci, slot);
            pre.push_str(&format!("{indent}{v} = ({i}) {rest};\n"));
            args[*k] = format!("({f}) {v}");
        }
        out[*n] = format!("{pre}{indent}{callee}({});\n", args.join(", "));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(body) = lines.iter().position(|l| l.trim_end().ends_with('{')) else { return vec![] };
    let found = calls(&lines);
    if found.is_empty() {
        return vec![];
    }
    let taken = |n: &str| {
        let b = text.as_bytes();
        text.match_indices(n).any(|(s, _)| {
            let e = s + n.len();
            (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
        })
    };
    let base = |slot: usize| ["ix", "iy", "iz", "iw"].get(slot).map(|s| s.to_string()).unwrap_or(format!("ir{slot}"));
    let mut fresh = |stem: String| -> String {
        let mut v = stem.clone();
        let mut k = 2;
        while taken(&v) {
            v = format!("{stem}_{k}");
            k += 1;
        }
        v
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |rewritten: Vec<String>, decls: Vec<(String, String)>| {
        let mut all = rewritten;
        let d: String = decls.iter().map(|(t, v)| format!("    {t} {v};\n")).collect();
        all[body] = format!("{}{}", all[body], d);
        let whole = format!("{pre}{}{post}", all.concat());
        if whole != src && !out.iter().any(|(_, c): &(Vec<char>, Vec<char>)| c.iter().collect::<String>() == whole) {
            out.push((cs(FAMILY), cs(&whole)));
        }
    };
    // one set of locals shared by every call (two or more): each local set in several blocks
    let width = found.iter().map(|c| c.4.len()).max().unwrap_or(0);
    let shared: Vec<String> = (0..width).map(|k| fresh(base(k))).collect();
    let types: Vec<String> = (0..width)
        .map(|k| found.iter().find_map(|c| c.4.get(k).map(|x| x.2.clone())).unwrap_or_else(|| "s32".into()))
        .collect();
    if found.len() > 1 {
        let all: Vec<&Call> = found.iter().collect();
        let rewritten = rewrite(&lines, &all, &|_, slot| shared[slot].clone());
        push(rewritten, shared.iter().cloned().zip(types.iter().cloned()).map(|(v, t)| (t, v)).collect());
    }
    // each call alone
    for call in found.iter().take(LIMIT - 1) {
        let rewritten = rewrite(&lines, &[call], &|_, slot| shared[slot].clone());
        let decls = call.4.iter().enumerate().map(|(slot, x)| (x.2.clone(), shared[slot].clone())).collect();
        push(rewritten, decls);
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_conversion_locals.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    f32 a;\n    if (p) {\n        g((f32) (s32) (a * k + c), (f32) (s32) (b * k), 3.0f, sp);\n    }\n    if (q) {\n        g((f32) (s32) (d * k + c), (f32) (s32) (e * k), 3.0f, sp);\n    }\n}\n";

    #[test]
    fn shares_one_pair_of_locals_between_the_calls() {
        let k = kids(SRC);
        assert_eq!(k.len(), 3, "{k:?}");
        let both = &k[0];
        assert!(both.starts_with("void f(void) {\n    s32 ix;\n    s32 iy;\n    f32 a;\n"), "{both}");
        assert!(both.contains("        ix = (s32) (a * k + c);\n        iy = (s32) (b * k);\n        g((f32) ix, (f32) iy, 3.0f, sp);\n"), "{both}");
        assert!(both.contains("        ix = (s32) (d * k + c);\n        iy = (s32) (e * k);\n        g((f32) ix, (f32) iy, 3.0f, sp);\n"), "{both}");
        assert!(k[1].contains("g((f32) ix, (f32) iy, 3.0f, sp);\n") && k[1].contains("g((f32) (s32) (d * k + c)"));
    }

    #[test]
    fn a_name_in_use_gets_another() {
        let k = kids(&SRC.replace("f32 a;", "f32 ix;"));
        assert!(k[0].contains("    s32 ix_2;\n"), "{}", k[0]);
    }

    #[test]
    fn calls_without_rounding_are_left_alone() {
        assert!(kids("void f(void) {\n    g((f32) a, (s32) b);\n}\n").is_empty());
    }
}
