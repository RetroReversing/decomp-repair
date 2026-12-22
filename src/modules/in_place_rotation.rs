//! Rust-only repair: m2c's loaded temporaries of a rotation pair back to the in-place rotation through one `f32`.
//!
//! `tx = M; ty = N; ... M = tx*c + ty*s; N = ty*c - tx*s;` was written `rot = M*c + N*s; N = N*c - M*s; M = rot;`, one
//! temporary for every pair (KMC GCC 2.7.2, a 43-instruction N64 matrix rotation).
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "in_place_rotation",
    families: &["in_place_rotation"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "in_place_rotation";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body: String = part.clean[part.opening..end].iter().collect();
    let lines: Vec<&str> = body.split('\n').collect();
    // `t = <lvalue>;` loads: temp -> what it holds
    let load = re(r"\A\s*(temp_\w+)\s*=\s*(\(\*\(f32 \*\)\(.*\)\)|[^;=]+?(?:->|\.|\])\w*)\s*;\s*\Z");
    let mut held: Vec<(String, String, usize)> = vec![];
    for (i, line) in lines.iter().enumerate() {
        let t = cs(line);
        if let Some(m) = load.match_at(&t, 0) {
            let part_of = |k: usize| t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
            held.push((part_of(1), part_of(2), i));
        }
    }
    if held.len() < 2 {
        return vec![];
    }
    let mut edited: Vec<Option<String>> = lines.iter().map(|l| Some(l.to_string())).collect();
    let mut spent: Vec<usize> = vec![];
    let mut temps: Vec<String> = vec![];
    // each store of a sum or difference of two products: line, target, the sum?, its two (temporary, factor) terms
    let store = re(r"\A\s*([^=]+?) = (?:\(f32\) )?\(?\((?:\(f32\) )?(\w+) \* (\w+)\) ([+-]) \((?:\(f32\) )?(\w+) \* (\w+)\)\)?;\s*\Z");
    let mut stores: Vec<(usize, String, bool, [(String, String); 2])> = vec![];
    for (i, line) in lines.iter().enumerate() {
        let t = cs(line);
        let Some(m) = store.match_at(&t, 0) else { continue };
        let part_of = |k: usize| t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
        let term = |a: String, b: String| if held.iter().any(|h| h.0 == a) { (a, b) } else { (b, a) };
        stores.push((i, part_of(1).trim().to_string(), part_of(4) == "+", [term(part_of(2), part_of(3)), term(part_of(5), part_of(6))]));
    }
    let value = |temp: &str| held.iter().find(|h| h.0 == temp).map(|h| h.1.as_str());
    for (i, first, sum, terms) in &stores {
        if spent.contains(i) {
            continue;
        }
        // the partner store: the other formula, of the other element
        let Some((j, second, _, others)) = stores.iter().find(|s| s.0 > *i && !spent.contains(&s.0) && s.2 != *sum && terms.iter().any(|t| value(&t.0) == Some(s.1.as_str()))) else { continue };
        let ((m, m_terms), (n, n_terms)) = if *sum { ((first, terms), (second, others)) } else { ((second, others), (first, terms)) };
        // `M*c + N*s` and `N*c - M*s`: each formula's own element leads it
        let own = |target: &str, t: &(String, String)| value(&t.0) == Some(target);
        let mut plus = m_terms.clone();
        if own(m, &plus[1]) {
            plus.swap(0, 1);
        }
        let minus = n_terms.clone();
        if !own(m, &plus[0]) || !own(n, &plus[1]) || !own(n, &minus[0]) || !own(m, &minus[1]) {
            continue;
        }
        let product = |t: &(String, String)| format!("({} * {})", value(&t.0).unwrap_or(""), t.1);
        let indent: String = lines[*i].chars().take_while(|c| c.is_whitespace()).collect();
        edited[*i] = Some(format!("{indent}rot = {} + {};\n{indent}{n} = {} - {};\n{indent}{m} = rot;", product(&plus[0]), product(&plus[1]), product(&minus[0]), product(&minus[1])));
        edited[*j] = None;
        spent.extend([*i, *j]);
        temps.extend(terms.iter().map(|t| t.0.clone()));
    }
    if temps.is_empty() {
        return vec![];
    }
    for h in held.iter().filter(|h| temps.contains(&h.0)) {
        edited[h.2] = None;
    }
    let declaration = re(r"\A\s*f32\s+(\w+)\s*;\s*\Z");
    let mut declared = false;
    for slot in edited.iter_mut() {
        let Some(line) = slot else { continue };
        let t = cs(line);
        if let Some(m) = declaration.match_at(&t, 0) {
            let word: String = t[m[2].unwrap()..m[3].unwrap()].iter().collect();
            if temps.contains(&word) {
                *slot = if declared { None } else { Some("    f32 rot;".to_string()) };
                declared = true;
            }
        }
    }
    let joined = edited.into_iter().flatten().collect::<Vec<_>>().join("\n");
    if !declared {
        return vec![];
    }
    let mut child = source.to_vec();
    child.splice(part.opening..end, joined.chars());
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "in_place_rotation.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_rotates_in_place() {
        let src = "void f(M *m, f32 s, f32 c) {\n    f32 temp_a;\n    f32 temp_b;\n\n    temp_a = m->x;\n    temp_b = m->y;\n    m->x = (temp_a * c) + (temp_b * s);\n    m->y = (temp_b * c) - (temp_a * s);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("rot = (m->x * c) + (m->y * s);\n    m->y = (m->y * c) - (m->x * s);\n    m->x = rot;") && text.contains("f32 rot;") && !text.contains("temp_"), "{text}");
    }
}
