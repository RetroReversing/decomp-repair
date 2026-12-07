//! A pointer local set to the address of a global record array's element, `r = &rows[(s16) i];`, written as the
//! integer sum `r = (void *) ((s16) i * (s32) sizeof(rows[0]) + (s32) rows);` (and with the base first).
//!
//! A KMC/SN GCC 2.7.2 `-O1` display-list helper (95 instructions, a 36-byte record table) kept its sign-extended
//! index in the register of the row pointer only when the address was spelled as the index product plus the base as
//! integers: `&rows[(s16) i]` multiplied straight into the pointer's register (35 -> 0). Hypothesis: the integer sum
//! expands to a separate multiply pseudo whose result dies into the final add, so local-alloc ties the index to the
//! pointer's quantity; not confirmed in the compiler source.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "record_address_int_sum",
    families: &["record_address_int_sum"],
    needs: &["source", "name"],
    order: 157,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "record_address_int_sum";
const LIMIT: usize = 8;

fn simple(index: &str) -> bool {
    let t = cs(index);
    !finditer(&re(r"^(?:\(\s*[A-Za-z_]\w*\s*\)\s*)?[A-Za-z_]\w*$"), &t, 0, t.len()).is_empty()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let name: String = name.iter().collect();
    // Only the named function's body: from its definition on.
    let head = re(&format!(r"\b{}\s*\([^;]*\)\s*\{{", regex_escape(&name)));
    let start = match finditer(&head, source, 0, source.len()).first() {
        Some(m) => m[0].unwrap(),
        None => return vec![],
    };
    let site = re(r"(?m)(?P<v>\b[A-Za-z_]\w*)\s*=\s*&\s*(?P<g>[A-Za-z_]\w*)\s*\[(?P<i>[^\[\];=]+)\]\s*;");
    let mut out = Vec::new();
    for m in finditer(&site, source, start, source.len()).into_iter().take(LIMIT) {
        let v: String = group(source, &m, 1).iter().collect();
        let g: String = group(source, &m, 2).iter().collect();
        let i: String = group(source, &m, 3).iter().collect::<String>().trim().to_string();
        if v == g || i.is_empty() {
            continue;
        }
        let idx = if simple(&i) { i.clone() } else { format!("({i})") };
        let size = format!("(s32) sizeof({g}[0])");
        let forms = [
            format!("{v} = (void *) ({idx} * {size} + (s32) {g});"),
            format!("{v} = (void *) ((s32) {g} + {idx} * {size});"),
        ];
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        for form in forms {
            let mut next: Vec<char> = source[..s].to_vec();
            next.extend(form.chars());
            next.extend_from_slice(&source[e..]);
            out.push((cs(FAMILY), next));
        }
    }
    out
}

fn regex_escape(t: &str) -> String {
    t.chars().map(|c| if c.is_alphanumeric() || c == '_' { c.to_string() } else { format!("\\{c}") }).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_address_int_sum.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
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
    fn record_address_becomes_index_first_integer_sum() {
        let src = "typedef struct { s16 v[18]; } Row;\nextern Row rows[];\nvoid f(s32 i) {\n    Row *r;\n    \
                   r = &rows[(s16)i];\n    g(r);\n}\n";
        let out = run(src);
        assert!(out.iter().any(|t| t.contains("r = (void *) ((s16)i * (s32) sizeof(rows[0]) + (s32) rows);")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("r = (void *) ((s32) rows + (s16)i * (s32) sizeof(rows[0]));")), "{out:?}");
    }

    #[test]
    fn compound_index_is_parenthesised_and_other_functions_untouched() {
        let src = "void h(void) { q = &rows[k]; }\nvoid f(s32 i) {\n    p = &rows[i + 1];\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("p = (void *) ((i + 1) * (s32) sizeof(rows[0]) + (s32) rows);"));
        assert!(out.iter().all(|t| t.contains("q = &rows[k];")));
    }
}
