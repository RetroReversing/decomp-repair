//! Rust-only repair: a `switch` on a narrow (`u8`/`s8`/`char`) parameter written as `switch (arg & 0xFF)`.
//!
//! m2c writes the selector of a byte parameter either bare or, in the repaired drafts, behind a chain of masks and
//! casts (`(u32)((unsigned long long)((arg & 0xFFFF) & 0xFFFF ...))`). IDO loads a bare `u8` parameter selector with
//! `lb` when the parameter was widened by the prototype; the explicit `& 0xFF` is what makes it `lbu`, the load the
//! target has. Case: an N64 state-change handler (IDO 7.1 -O2) whose selector `arg1` was `u8`; the saved best used the
//! mask chain and scored 15, `switch (arg1 & 0xFF)` plus the callee's `void` prototype matched it.
//!
//! The selector must mention no identifier but the parameter and integer type words, so no other value is dropped.
use super::aero_text::{match_close, text};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_u8_selector_mask",
    families: &["switch_u8_selector_mask"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_u8_selector_mask";
const TYPE_WORDS: [&str; 12] = ["u8", "s8", "u16", "s16", "u32", "s32", "int", "unsigned", "long", "char", "short", "signed"];

/// The narrow parameters of the function: names declared `u8`, `s8`, `char` or `unsigned char` in its parameter list.
fn narrow_params(clean: &[char], opening: usize, name: &[char]) -> Vec<String> {
    let head: Vec<char> = clean[..opening].to_vec();
    let pat = format!(r"\b{}\s*\(", name.iter().collect::<String>());
    let Some(at) = finditer(&re(&pat), &head, 0, head.len()).last().map(|m| m[1].unwrap()) else { return vec![] };
    let list = text(&head, at, head.len());
    let list = list.rsplit_once(')').map(|(l, _)| l.to_string()).unwrap_or(list);
    let mut out = vec![];
    for param in list.split(',') {
        let words: Vec<&str> = param.split_whitespace().collect();
        let Some((last, ty)) = words.split_last() else { continue };
        let narrow = matches!(ty.join(" ").as_str(), "u8" | "s8" | "char" | "unsigned char" | "signed char");
        if narrow && !last.contains('*') {
            out.push(last.to_string());
        }
    }
    out
}

/// The identifiers of `s`; number tokens (`0xFFu`) are skipped whole.
fn identifiers(s: &str) -> Vec<String> {
    let (mut out, mut word) = (vec![], String::new());
    let mut number = false;
    for c in s.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphanumeric() || c == '_' {
            if word.is_empty() {
                number = c.is_ascii_digit();
            }
            word.push(c);
        } else {
            if !word.is_empty() && !number {
                out.push(std::mem::take(&mut word));
            }
            word.clear();
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let params = narrow_params(clean, part.opening, name);
    if params.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for m in finditer(&re(r"\bswitch\s*\("), clean, part.opening, part.end) {
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else { continue };
        let selector = text(clean, open + 1, close);
        let idents = identifiers(&selector);
        let used: Vec<&String> = idents.iter().filter(|w| !TYPE_WORDS.contains(&w.as_str())).collect();
        let [only] = used.as_slice() else { continue };
        if !params.contains(only) {
            continue;
        }
        let wanted = format!("{only} & 0xFF");
        if selector.trim() == wanted {
            continue;
        }
        out.push((cs(FAMILY), edit(source, &[(open + 1, close, cs(&wanted))])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_u8_selector_mask.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn mask_chain_becomes_byte_mask() {
        let src = cs("void f(void *arg0, u8 arg1) {\n    switch ((u32) ((unsigned long long) ((arg1 & 0xFFFF) & 0xFFFF))) {\n    case 0:\n        break;\n    }\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert!(s(&res[0].1).contains("switch (arg1 & 0xFF) {"));
    }

    #[test]
    fn bare_byte_parameter_and_wide_parameter() {
        let src = cs("void f(void *arg0, u8 arg1, s32 arg2) {\n    switch (arg1) {\n    case 0:\n        break;\n    }\n    switch (arg2) {\n    case 1:\n        break;\n    }\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert!(s(&res[0].1).contains("switch (arg1 & 0xFF)") && s(&res[0].1).contains("switch (arg2)"));
    }
}
