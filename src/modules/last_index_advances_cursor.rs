//! Rust-only repair: a local pointer's last access `p[i] = v;` written as `p += i; *p = v;`.
//!
//! The two compile the same loads and stores but not the same registers: indexing puts the address in a new register
//! (`adds r2, r2, r3; str r0, [r2]`), advancing the cursor keeps it in the pointer's own (`adds r3, r3, r2;
//! str r0, [r3]`). A 16-instruction list-append function of a GBA game (agbcc's old compiler, `-mthumb-interwork -O2`)
//! that appends behind a count word went 10 to 0.
//!
//! Only for a pointer declared in the function and not named after that statement, so moving it changes nothing else.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "last_index_advances_cursor";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn literal(text: &str) -> String {
    escape(&cs(text)).into_iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body: Text = part.body().to_vec();
    // A statement that starts with `p[index] =`, the index a name or a number.
    let store = re(r"([;{}]\s*)([A-Za-z_]\w*)\s*\[\s*([A-Za-z_]\w*|0[xX][0-9a-fA-F]+|[1-9]\d*)\s*\]\s*=(?!=)([^;{}]*);");
    let base = part.opening + 1;
    let mut out = vec![];
    for found in store.find_all(&body) {
        if out.len() == LIMIT {
            break;
        }
        let pointer: String = group(&body, &found, 2).iter().collect();
        let index: String = group(&body, &found, 3).iter().collect();
        let value: String = group(&body, &found, 4).iter().collect();
        let (_, end) = span(&found, 0);
        let (start, _) = span(&found, 2);
        let word = re(&format!(r"(?<![\w.>]){}\b", literal(&pointer)));
        let declared = re(&format!(r"\*\s*{}\s*(?:=(?!=)|;)", literal(&pointer)));
        if declared.find_all(&body[..start].to_vec()).is_empty()
            || !word.find_all(&body[end..].to_vec()).is_empty()
            || !word.find_all(&cs(&value)).is_empty()
            || index == pointer
        {
            continue;
        }
        // Inside a loop the next pass would start from the moved pointer.
        if !re(r"\b(?:for|while|do|goto)\b").find_all(&body).is_empty() {
            continue;
        }
        let text = format!("{pointer} += {index};\n    *{pointer} ={value};");
        out.push((cs(FAMILY), edit(source, &[(base + start, base + end, cs(&text))])));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function] = args else {
        return None;
    };
    if name != "last_index_advances_cursor.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(function)), |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn advances_the_cursor_for_its_last_store() {
        let out = run("void f(int **t, int v) { int *list = t[0]; int n = (*list)++; list++; list[n] = v; }");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("list += n;") && out[0].contains("*list = v;"), "{}", out[0]);
    }

    #[test]
    fn declines_when_the_pointer_is_needed_again() {
        for source in [
            "void f(int *a, int n) { int *p = a; p[n] = 1; p[0] = 2; }",
            "void f(int *p, int n) { p[n] = 1; }",
            "void f(int *a, int n) { int *p = a; while (n) { p[n] = 1; n = 0; } }",
        ] {
            assert!(run(source).iter().all(|t| !t.contains("p += n;")), "{source}");
        }
    }
}
