//! Rust-only repair: a signed narrowing cast on an argument of a call to an unprototyped function (`void f();`),
//! `f(obj, (s16) M2C_FIELD(p, u16 *, 0x4A), 0)`, written without the cast (or with the unsigned one).
//!
//! With no prototype the argument is promoted to `int` at the call, so `(s16)` makes KMC GCC 2.7.2 sign-extend it
//! (`lh`, or `sll; sra` of a register), where the target zero-extends (`lhu`, `andi 0xFFFF`). m2c writes the cast from
//! the callee's own `s16` parameter. On a 476-instruction N64 actor-steering function the seven casts on its
//! `setActorAnimation()` calls were each a few rows; dropped together they took it from 1890 to 590 (the library's
//! narrowing families only touch locals and call results, not argument casts). Families:
//! * `unprototyped_arg_sign_cast`: every `(s16)` / `(s8)` cast that starts an argument of a call to a function the
//!   file declares with an empty parameter list, removed (one child: one cast alone moves little);
//! * `unprototyped_arg_unsigned_cast`: the same casts written `(u16)` / `(u8)`.
//!
//! Hypothesis, not read in the compiler source: the callee narrows its parameter itself, so the callee sees the same
//! low bits either way; only the caller's extension changes.
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unprototyped_arg_sign_cast",
    families: &["unprototyped_arg_sign_cast", "unprototyped_arg_unsigned_cast"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// Names the source declares at file scope with an empty parameter list: `void f();`, `s32 g();`.
fn unprototyped(clean: &[char]) -> Vec<Text> {
    let rx = re_m(r"^[ \t]*(?:extern\s+)?[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*[\s*]+([A-Za-z_]\w*)\s*\(\s*\)\s*;");
    finditer(&rx, clean, 0, clean.len()).iter().map(|m| group(clean, m, 1).to_vec()).collect()
}

/// The index of the `)` closing the `(` at `open`, inside `[open, hi)`.
fn close(t: &[char], open: usize, hi: usize) -> Option<usize> {
    let mut d = 0i64;
    for (i, &c) in t.iter().enumerate().take(hi).skip(open) {
        if c == '(' {
            d += 1;
        } else if c == ')' {
            d -= 1;
            if d == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The casts to change: `(start, end, signed type)` of each `(s16)`/`(s8)` that begins an argument.
fn casts(clean: &[char], lo: usize, hi: usize, names: &[Text]) -> Vec<(usize, usize, Text)> {
    let cast = re(r"\(\s*(s16|s8|short|signed\s+char)\s*\)");
    let mut out = vec![];
    for name in names {
        let call = re(&format!(r"\b{}\s*\(", name.iter().collect::<String>()));
        for m in finditer(&call, clean, lo, hi) {
            let open = m[1].unwrap() - 1;
            let Some(end) = close(clean, open, hi) else { continue };
            let mut depth = 0i64;
            let mut i = open + 1;
            let mut start = true;
            while i < end {
                let c = clean[i];
                if start && !c.is_whitespace() {
                    start = false;
                    if c == '(' {
                        if let Some(cm) = finditer(&cast, clean, i, end).first() {
                            if cm[0].unwrap() == i {
                                let mut e = cm[1].unwrap();
                                while e < end && (clean[e] == ' ' || clean[e] == '\t') {
                                    e += 1;
                                }
                                out.push((i, e, group(clean, cm, 1).to_vec()));
                            }
                        }
                    }
                }
                if c == '(' {
                    depth += 1;
                } else if c == ')' {
                    depth -= 1;
                } else if c == ',' && depth == 0 {
                    start = true;
                }
                i += 1;
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let names = unprototyped(&clean[..part.opening]);
    if names.is_empty() {
        return vec![];
    }
    let found = casts(clean, part.opening + 1, part.end, &names);
    if found.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    let drop: Vec<Edit> = found.iter().map(|(s, e, _)| (*s, *e, vec![])).collect();
    out.push((cs("unprototyped_arg_sign_cast"), edit(source, &drop)));
    let unsigned: Vec<Edit> = found
        .iter()
        .map(|(s, e, k)| {
            let k: String = k.iter().collect();
            let u = if k == "s16" || k == "short" { "(u16) " } else { "(u8) " };
            (*s, *e, cs(u))
        })
        .collect();
    out.push((cs("unprototyped_arg_unsigned_cast"), edit(source, &unsigned)));
    out.into_iter().filter(|(_, t)| t[..] != source[..]).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unprototyped_arg_sign_cast.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(f, t)| (f.iter().collect(), t.iter().collect()))
            .collect()
    }

    const SRC: &str = "void anim();\nvoid f(void *a, u16 *p, s32 v) {\n    anim(a, (s16) p[3], 0);\n    if (v) {\n        anim(a, (s16) v, 0);\n    }\n}\n";

    #[test]
    fn every_cast_goes_in_one_child() {
        let out = run(SRC);
        assert_eq!(out[0].0, "unprototyped_arg_sign_cast");
        assert_eq!(out[0].1, "void anim();\nvoid f(void *a, u16 *p, s32 v) {\n    anim(a, p[3], 0);\n    if (v) {\n        anim(a, v, 0);\n    }\n}\n");
        assert_eq!(out[1].0, "unprototyped_arg_unsigned_cast");
        assert!(out[1].1.contains("anim(a, (u16) p[3], 0)") && out[1].1.contains("anim(a, (u16) v, 0)"));
    }

    #[test]
    fn a_prototyped_callee_is_left() {
        assert!(run(&SRC.replace("void anim();", "void anim(void *, s16, s32);")).is_empty());
    }

    #[test]
    fn a_cast_inside_an_argument_is_left() {
        let src = "void anim();\nvoid f(void *a, s32 v) {\n    anim(a, v + (s16) v, 0);\n}\n";
        assert!(run(src).is_empty());
    }
}
