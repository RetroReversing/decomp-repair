//! Rust-only repair: a float constant stored in one arm held in another local of the same type, idle there.
//!
//! Which local carries it decides the register. An N64 handler on KMC GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "branch_constant_idle_local",
    families: &["branch_constant_idle_local"],
    needs: &["source", "name"],
    order: 220,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "branch_constant_idle_local";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let floats: Vec<String> = re_m(r"^[ \t]+f32 ([A-Za-z_]\w*(?:, *[A-Za-z_]\w*)*);")
        .find_all(body)
        .iter()
        .flat_map(|m| text(m[2].unwrap(), m[3].unwrap()).split(',').map(|n| n.trim().to_string()).collect::<Vec<_>>())
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for set in re_m(r"^[ \t]+([A-Za-z_]\w*) = -?\d+\.\d*f?;[ \t]*\n").find_all(body).iter().take(8) {
        let held = text(set[2].unwrap(), set[3].unwrap());
        if !floats.contains(&held) {
            continue;
        }
        // the reads that follow in the same block
        let indent: String = body[set[0].unwrap()..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
        let Some(close) = re_m(&format!(r"^(?!{indent})[ \t]*\}}")).search(body, set[1].unwrap()) else { continue };
        let word = re(&format!(r"(?<![\w.>]){held}\b"));
        let uses: Vec<_> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= set[0].unwrap() && u[1].unwrap() <= close[0].unwrap()).collect();
        for other in &floats {
            if *other == held || !re(&format!(r"(?<![\w.>]){other}\b")).find_all(&body[set[0].unwrap()..close[0].unwrap()]).is_empty() {
                continue;
            }
            let mut child = source.to_vec();
            for u in uses.iter().rev() {
                child.splice(part.opening + u[0].unwrap()..part.opening + u[1].unwrap(), other.chars());
            }
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(24);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_constant_idle_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_idle_local_takes_the_constant() {
        let out = variants(&cs("void f(void) {\n    f32 k;\n    f32 g;\n\n    if (x) {\n        k = 100.0f;\n        y = k;\n    } else {\n        g = 1.0f;\n    }\n}\n"), &cs("f"));
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>().contains("g = 100.0f;\n        y = g;")), "{}", out.len());
    }
}
