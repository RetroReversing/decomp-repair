//! Rust-only repair: m2c's scalar homes inside an address-taken out-vector folded into one array.
//!
//! `f32 sp20; f32 sp28;` with `&sp20` passed to a call that writes three floats: `f32 sp20[3]`, `sp20[2]`. An N64
//! function on KMC GCC 2.7.2: 350 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "out_vector_scalar_homes",
    families: &["out_vector_scalar_homes"],
    needs: &["source", "name"],
    order: 200,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "out_vector_scalar_homes";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    // (frame offset, declaration, type) of each scalar home
    let homes: Vec<(u64, Vec<Option<usize>>, String)> = re_m(r"^[ \t]+(f32|s32|u32|s16|u16) sp([0-9A-F]+);[^\n]*\n")
        .find_all(body)
        .into_iter()
        .filter_map(|m| {
            let offset = u64::from_str_radix(&body[m[4].unwrap()..m[5].unwrap()].iter().collect::<String>(), 16).ok()?;
            let kind = body[m[2].unwrap()..m[3].unwrap()].iter().collect();
            Some((offset, m, kind))
        })
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for (base, declaration, kind) in &homes {
        let size = if kind.ends_with("16") { 2 } else { 4 };
        let first = format!("sp{base:X}");
        if re(&format!(r"&{first}\s*[,)]")).find_all(body).is_empty() {
            continue;
        }
        let inside: Vec<_> = homes.iter().filter(|h| h.2 == *kind && h.0 > *base && h.0 - base <= 8 * size && (h.0 - base) % size == 0).collect();
        if inside.is_empty() {
            continue;
        }
        let top = inside.iter().map(|h| (h.0 - base) / size).max().unwrap_or(0);
        for length in [top + 1, (top + 2).max(3)] {
            let mut edits: Vec<(usize, usize, String)> = vec![];
            let past = homes.iter().map(|h| h.1[1].unwrap()).max().unwrap_or(0);
            for u in re(&format!(r"(&?)(?<![\w.>]){first}\b")).find_all(body).iter().filter(|u| u[0].unwrap() >= past) {
                let new = if u[2] == u[3] { format!("{first}[0]") } else { first.clone() };
                edits.push((u[0].unwrap(), u[1].unwrap(), new));
            }
            for home in &inside {
                let old = format!("sp{:X}", home.0);
                for u in re(&format!(r"(?<![\w.>]){old}\b")).find_all(body).iter().filter(|u| u[0].unwrap() >= past) {
                    edits.push((u[0].unwrap(), u[1].unwrap(), format!("{first}[{}]", (home.0 - base) / size)));
                }
                edits.push((home.1[0].unwrap(), home.1[1].unwrap(), String::new()));
            }
            edits.push((declaration[0].unwrap(), declaration[1].unwrap(), format!("    {kind} {first}[{length}];\n")));
            edits.sort_by_key(|e| std::cmp::Reverse(e.0));
            let mut child = source.to_vec();
            for (a, b, new) in edits {
                child.splice(part.opening + a..part.opening + b, new.chars());
            }
            if !out.iter().any(|o| o.1 == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "out_vector_scalar_homes.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_homes_are_elements() {
        let out = variants(&cs("void f(void) {\n    f32 sp28;\n    f32 sp20;\n\n    g(&sp20);\n    h(sp20, sp28);\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n    f32 sp20[3];\n\n    g(sp20);\n    h(sp20[0], sp20[2]);\n}\n");
    }
}
