//! Rust-only repair: m2c's `v = K << 0x10;` induction variable written back as the counter it was made from.
//!
//! GCC 2.7.2 reduces the `y << 16` of an `s32 y` passed as `s16` to a variable of its own and drops `y`. m2c writes
//! that variable, and no spelling of it gives the target (a menu drawer: 360 -> 0 with the init at the top). The counter
//! is `v = K;`, every `v >> 0x10` is `v`, and `v += S << 16` is `v += S;`: offered only when `v` is named no other way.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shifted_step_to_counter",
    families: &["shifted_step_to_counter"],
    needs: &["source", "name"],
    order: 207,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shifted_step_to_counter";

fn number(text: &str) -> Option<u32> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean[part.opening..part.end.min(part.clean.len())];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let start = re_m(r"^[ \t]*([A-Za-z_]\w*) = ([^;\n]+?) << (?:0x10|16);");
    let mut out: Vec<(Text, Text)> = vec![];
    for m in start.find_all(body) {
        let (var, first) = (text(m[2].unwrap(), m[3].unwrap()), text(m[4].unwrap(), m[5].unwrap()));
        let word = re(&format!(r"(?<![\w.>]){var}\b"));
        let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_]\w* {var};"));
        let shift = re(&format!(r"(?<![\w.>]){var} >> (?:0x10|16)\b"));
        let step = re_m(&format!(r"^[ \t]*{var} \+= (0x[0-9A-Fa-f]+|\d+);"));
        let shifts: Vec<(usize, usize)> = finditer(&shift, body, 0, body.len()).iter().map(|h| span(h, 0)).collect();
        let steps = step.find_all(body);
        if shifts.is_empty() || steps.is_empty() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(part.opening + m[4].unwrap(), part.opening + m[1].unwrap() - 1, cs(&first))];
        edits.extend(shifts.iter().map(|&(a, b)| (part.opening + a, part.opening + b, cs(&var))));
        let mut known = 1 + shifts.len() + steps.len() + declaration.find_all(body).len();
        for s in &steps {
            let Some(value) = number(&text(s[2].unwrap(), s[3].unwrap())).filter(|v| v & 0xFFFF == 0 && *v != 0) else {
                known = 0;
                break;
            };
            edits.push((part.opening + s[2].unwrap(), part.opening + s[3].unwrap(), cs(&((value as i32) >> 16).to_string())));
        }
        // the initialisation may itself have been counted as a step or shift; every other mention must be one of these
        if known == 0 || word.find_all(body).len() != known {
            continue;
        }
        edits.sort_by_key(|e| e.0);
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shifted_step_to_counter.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    s32 v;\n    v = 0x8C << 0x10;\n    do {\n        t = v >> 0x10;\n        g(t, v >> 0x10);\n        v += 0xF0000;\n    } while (h());\n}\n";

    #[test]
    fn the_shifted_variable_is_the_counter() {
        let got = variants(&cs(SRC), &cs("f"));
        assert_eq!(got[0].1.iter().collect::<String>(), "void f(void) {\n    s32 v;\n    v = 0x8C;\n    do {\n        t = v;\n        g(t, v);\n        v += 15;\n    } while (h());\n}\n");
    }

    #[test]
    fn another_reading_of_the_variable_keeps_it() {
        assert!(variants(&cs(&SRC.replace("h()", "v")), &cs("f")).is_empty());
        assert!(variants(&cs(&SRC.replace("0xF0000", "0xF0001")), &cs("f")).is_empty());
    }
}
