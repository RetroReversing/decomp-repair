//! Rust-only repair: a mid-struct global named by m2c, read as its declared neighbour plus an offset.
//!
//! m2c (and the project's symbol list) names an address inside a structure as a global of its own (`D_80280B8C`)
//! while the target's relocation is the structure's base symbol plus the field offset (`D_80280B68 + 0x24`): the
//! field is loaded through the base (`lui; lw 0x24(base)`) and the linker folds nothing. `global_read_via_base`
//! already does this when the base is also mentioned in the body; here the base is only *declared* (in the source's
//! header part or the project header), which is the usual case, because the body never named it.
//! Cases: an N64 record loader (IDO 7.1 -O2) read a table pointer as `D_80280B8C` and scored 465; written through
//! `D_80280B68 + 0x24` it went to 20, and as an indexed pointer to 0. A menu predicate read `D_80348BA2` the same way
//! (`D_80348B50 + 0x52`).
//!
//! For each scalar global used in the body, with each declared neighbour below it within `REACH`, the children
//! are: the read spelled through the base with its own type; and, for integer-typed globals that the body adds
//! to, the value as a `char *` view of a pointer read (`(char *)*(T **)(base + off)`), the 20-point form. The
//! nearest base comes first.
use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_value_via_declared_base",
    families: &["symbol_value_via_declared_base"],
    needs: &["source", "name", "header"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "symbol_value_via_declared_base";
const REACH: u64 = 0x100;
const SCALARS: [&str; 12] = ["s8", "u8", "s16", "u16", "s32", "u32", "int", "char", "short", "long", "unsigned", "signed"];
const LIMIT: usize = 12;

/// (name, type text, is an array) of every `D_XXXXXXXX` declaration in `t`.
fn declared(t: &[char]) -> Vec<(String, String, bool)> {
    let ext = re_m(r"^[ \t]*(?:extern[ \t]+)?((?:(?:const|volatile|unsigned|signed)[ \t]+)*[A-Za-z_]\w*)[ \t]+(D_[0-9A-Fa-f]{8})[ \t]*(\[[^\]\n]*\])?[ \t]*;");
    let mut out: Vec<(String, String, bool)> = vec![];
    for m in finditer(&ext, t, 0, t.len()) {
        let ty = text(t, m[2].unwrap(), m[3].unwrap());
        let n = text(t, m[4].unwrap(), m[5].unwrap());
        if ["return", "goto", "typedef"].contains(&ty.as_str()) || out.iter().any(|d| d.0 == n) {
            continue;
        }
        out.push((n, ty.split_whitespace().collect::<Vec<_>>().join(" "), m[6].is_some()));
    }
    out
}

fn address(n: &str) -> u64 {
    u64::from_str_radix(&n[2..], 16).unwrap_or(0)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut known = declared(&clean[..part.opening]);
    for d in declared(header) {
        if !known.iter().any(|k| k.0 == d.0) {
            known.push(d);
        }
    }
    let body = &clean[part.opening..part.end];
    let mut out = vec![];
    for (sym, ty, array) in known.clone() {
        let scalar = ty.split_whitespace().all(|w| SCALARS.contains(&w));
        if array || !scalar {
            continue;
        }
        // reads of the symbol as a value: not `&sym`, not `sym[`, not a member
        let mut uses = vec![];
        for m in finditer(&re(&format!(r"\b{sym}\b")), body, 0, body.len()) {
            let (a, b) = (part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
            let before = clean[..a].iter().rposition(|c| !c.is_whitespace()).map(|p| clean[p]);
            let after = clean[b..].iter().find(|c| !c.is_whitespace()).copied();
            if before == Some('&') || before == Some('.') || after == Some('[') {
                continue;
            }
            uses.push((a, b));
        }
        if uses.is_empty() {
            continue;
        }
        let mut bases: Vec<(u64, String, bool)> = known
            .iter()
            .filter(|k| k.0 != sym && address(&k.0) < address(&sym) && address(&sym) - address(&k.0) <= REACH)
            .map(|k| (address(&sym) - address(&k.0), k.0.clone(), k.2))
            .collect();
        bases.sort();
        for (off, base, base_array) in bases.into_iter().take(2) {
            let start = if base_array { base.clone() } else { format!("&{base}") };
            let plain = format!("(*({ty} *)((s8 *){start} + 0x{off:X}))");
            let edits: Vec<_> = uses.iter().map(|&(a, b)| (a, b, cs(&plain))).collect();
            out.push((cs(FAMILY), edit(source, &edits)));
            // an integer used as an address: the pointer the field holds, viewed as bytes
            let added = uses.iter().any(|&(_, b)| clean[b..].iter().find(|c| !c.is_whitespace()) == Some(&'+'));
            if added && matches!(ty.as_str(), "int" | "s32" | "u32") {
                let ptr = format!("((char *)(*({ty} **)((s8 *){start} + 0x{off:X})))");
                let edits: Vec<_> = uses.iter().map(|&(a, b)| (a, b, cs(&ptr))).collect();
                out.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_value_via_declared_base.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]), &text_of(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern int D_80280B8C;\nextern char D_80280B68[];\nu8 *f(s32 a) {\n    return *((s32 *) (D_80280B8C + (a * 4)));\n}\n";

    #[test]
    fn mid_struct_symbol_goes_through_declared_base() {
        let res = variants(&cs(SRC), &cs("f"), &[]);
        let t: Vec<String> = res.iter().map(|r| r.1.iter().collect()).collect();
        assert!(t[0].contains("(*(int *)((s8 *)D_80280B68 + 0x24))"), "{}", t[0]);
        assert!(t[1].contains("((char *)(*(int **)((s8 *)D_80280B68 + 0x24)))"), "{}", t[1]);
    }

    #[test]
    fn base_declared_in_the_header_is_found() {
        let src = "extern u16 D_80348BA2;\nvoid f(void) {\n    g(D_80348BA2 & 0x40);\n}\n";
        let res = variants(&cs(src), &cs("f"), &cs("extern char D_80348B50[];\n"));
        assert!(res.iter().any(|r| r.1.iter().collect::<String>().contains("(*(u16 *)((s8 *)D_80348B50 + 0x52))")));
    }
}
