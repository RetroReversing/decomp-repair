//! Rust-only repair: rewrite pointer element address `p = &base[idx];` or `p = base + idx;`
//! as an unsigned base-first integer sum `p = (T *)((u32)base + (u32)idx * sizeof(T));`.
//!
//! Under IDO 5.3 `-O2`, `&arg0[i]` and `arg0 + i` emit `addu dst, offset, base` (scaled index
//! first), and signed `(T *)(i * 4 + (s32)arg0)` can perturb register allocation / spilling.
//! Casting both operands to `u32` with the base first emits `addu dst, base, offset` with
//! identical register allocation (score 5 -> 0 on Aero Fighters Assault `func_802A1B60` and
//! its sibling cluster).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_index_u32_base_first",
    families: &["pointer_index_u32_base_first"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_index_u32_base_first";
const LIMIT: usize = 6;
const SIZES: [(&str, usize); 14] = [
    ("s16", 2),
    ("u16", 2),
    ("short", 2),
    ("unsigned short", 2),
    ("s32", 4),
    ("u32", 4),
    ("int", 4),
    ("unsigned int", 4),
    ("f32", 4),
    ("float", 4),
    ("s64", 8),
    ("u64", 8),
    ("f64", 8),
    ("double", 8),
];

fn type_pattern() -> String {
    let mut v: Vec<String> = SIZES.iter().map(|(t, _)| t.replace(' ', r"\s+")).collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.chars().count()));
    v.join("|")
}

fn squeeze(t: &[char]) -> String {
    let mut out = String::new();
    let mut gap = false;
    for &c in t {
        if py_isspace(c) {
            gap = true;
        } else {
            if gap {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        }
    }
    if gap {
        out.push(' ');
    }
    out
}

fn size_of(spelling: &str) -> usize {
    SIZES.iter().find(|(t, _)| *t == spelling).map(|x| x.1).unwrap()
}

fn element(clean: &[char], glob: &str, ty: &str) -> Option<(usize, String)> {
    let decl = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?({ty})[ \t]*(\*?)[ \t]*{glob}[ \t]*(\[[^\]]*\])?[ \t]*(?:=[^;]*)?;"
    ));
    for hit in decl.find_all(clean) {
        if span(&hit, 2).0 != span(&hit, 2).1 || hit[6].is_some() {
            let sp = squeeze(group(clean, &hit, 1));
            return Some((size_of(&sp), sp));
        }
    }
    let arg = re(&format!(r"[(,][ \t]*({ty})[ \t]*\*[ \t]*{glob}[ \t]*[,)]"));
    if let Some(hit) = arg.find_all(clean).first() {
        let sp = squeeze(group(clean, hit, 1));
        return Some((size_of(&sp), sp));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end.min(clean.len())];
    let ty = type_pattern();
    let index = format!(r"(?:{IDENT}|\d+)(?:\s*[-+*]\s*(?:{IDENT}|\d+))?");
    let assign = re_m(&format!(
        r"^([ \t]*)((?:{IDENT}[ \t]*\*[ \t]*)?)({IDENT})\s*=\s*(?:(?&)\s*({IDENT})\s*\[\s*({index})\s*\]|({IDENT})\s*\+\s*({index}))\s*;"
    ));

    let mut found: Vec<(usize, usize, Vec<char>)> = vec![];
    for hit in assign.find_all(body) {
        let glob: String = if hit[8].is_some() {
            group(body, &hit, 4)
        } else {
            group(body, &hit, 6)
        }
        .iter()
        .collect();
        let idx_t = if hit[10].is_some() {
            group(body, &hit, 5)
        } else {
            group(body, &hit, 7)
        };
        let idx_s: String = idx_t.iter().collect();
        let idx = idx_s.trim_matches(|c: char| py_isspace(c)).to_string();
        let Some((size, spelling)) = element(clean, &glob, &ty) else {
            continue;
        };
        if !idx.is_empty() && idx.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let lhs: String = group(body, &hit, 3).iter().collect();
        if re(&format!(r"\b{lhs}\b")).search(&cs(&idx), 0).is_some() || lhs == glob {
            continue;
        }
        let scaled = if idx.contains(['-', '+', '*']) {
            format!("(u32)({idx}) * {size}")
        } else {
            format!("(u32){idx} * {size}")
        };
        let indent: String = group(body, &hit, 1).iter().collect();
        let decl: String = group(body, &hit, 2).iter().collect();
        let text = format!("{indent}{decl}{lhs} = ({spelling} *)((u32){glob} + {scaled});");
        let (h0, h1) = span(&hit, 0);
        found.push((part.opening + h0, part.opening + h1, cs(&text)));
    }
    found.truncate(LIMIT);
    found
        .iter()
        .map(|one| (cs(FAMILY), edit(source, std::slice::from_ref(one))))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_index_u32_base_first.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_string(slice: &[char]) -> String {
        slice.iter().collect()
    }

    #[test]
    fn rewrites_indexed_address_to_u32_base_first() {
        let src = cs(
            "s32 func(s32 *arg0, u8 i) {\n\
             \x20   s32 *sp2C;\n\
             \x20   sp2C = &arg0[i];\n\
             \x20   return *sp2C;\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert_eq!(to_string(&res[0].0), FAMILY);
        assert!(to_string(&res[0].1).contains("sp2C = (s32 *)((u32)arg0 + (u32)i * 4);"));
    }

    #[test]
    fn rewrites_pointer_add_to_u32_base_first() {
        let src = cs(
            "u16 func(u16 *base, s32 k) {\n\
             \x20   u16 *p;\n\
             \x20   p = base + k;\n\
             \x20   return *p;\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("p = (u16 *)((u32)base + (u32)k * 2);"));
    }

    #[test]
    fn skips_constant_index() {
        let src = cs(
            "s32 func(s32 *arg0) {\n\
             \x20   s32 *p;\n\
             \x20   p = &arg0[3];\n\
             \x20   return *p;\n\
             }\n",
        );
        assert!(variants(&src, &cs("func")).is_empty());
    }
}
