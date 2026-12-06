//! Rust-only repair: `int *__repair_homeN = &argN;` scaffolding replaced by a narrower parameter type.
//!
//! A repair that must read a narrow parameter through memory declares a home pointer to it (`int *__repair_home1 =
//! &arg1;`, reads `*__repair_home1`). Taking a parameter's address forces a stack home for it, so the frame grows
//! (0x48 against the target's 0x38). The game's C simply declared the parameter `u8` or `s16`: the callee reads it
//! with the narrow load and no address is taken. Case: an N64 UI handler (IDO 7.1 -O2) whose byte flag arrived as
//! `s32 arg1` behind a home pointer; narrowing it to `u8` and dropping the home cut the frame by 16 bytes and the
//! score from 142 to 23 (its twin followed).
//!
//! Every use of the home must be a dereference (`*home`, `(*home)` or `home[0]`); anything else keeps the scaffolding.
//! The narrow type is a guess, so the mask the reads carry (`& 0xFF`, `& 0xFFFF`) orders the variants.
use super::aero_text::{indent_of, is_ident, text};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "home_pointer_narrow_param",
    families: &["home_pointer_narrow_param"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "home_pointer_narrow_param";
const WIDE: [&str; 4] = ["s32", "int", "u32", "unsigned int"];

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_from = part.opening;
    let decl = re(r"[ \t]*(?:int|s32)\s*\*\s*(__repair_home\d+)\s*=\s*&\s*([A-Za-z_]\w*)\s*;[ \t]*\n?");
    let mut out = vec![];
    for m in finditer(&decl, clean, body_from, part.end) {
        let (home, param) = (text(clean, m[2].unwrap(), m[3].unwrap()), text(clean, m[4].unwrap(), m[5].unwrap()));
        let _ = (group(clean, &m, 0), is_ident(&home), indent_of(clean, m[0].unwrap()));
        // the parameter's own declaration in the signature
        let head = text(clean, 0, body_from);
        let sig_at = head.rfind(&format!("{}(", text(name, 0, name.len()))).unwrap_or(0);
        let ptn = re(&format!(r"\b({})\s+{}\b", WIDE.join("|"), param));
        let head_chars = cs(&head);
        let Some(pm) = finditer(&ptn, &head_chars, sig_at, head_chars.len()).last().cloned() else { continue };
        let (ts, te) = (pm[2].unwrap(), pm[3].unwrap());
        // every other mention of the home is a dereference
        let mention = re(&format!(r"(\(\s*\*\s*{h}\s*\)|\*\s*{h}\b|\b{h}\s*\[\s*0\s*\])|\b{h}\b", h = home));
        let mut edits = vec![(m[0].unwrap(), m[1].unwrap(), vec![])];
        let mut clean_uses = true;
        for u in finditer(&mention, clean, body_from, part.end) {
            if u[0].unwrap() >= m[0].unwrap() && u[1].unwrap() <= m[1].unwrap() {
                continue;
            }
            if u[2].is_none() {
                clean_uses = false;
                break;
            }
            edits.push((u[0].unwrap(), u[1].unwrap(), cs(&param)));
        }
        if !clean_uses || edits.len() < 2 {
            continue;
        }
        let body = text(clean, body_from, part.end);
        let mut order = vec!["u8", "s8", "u16", "s16"];
        if body.contains("0xFFFF") && !body.contains("0xFF)") && !body.contains("0xFF;") {
            order = vec!["u16", "s16", "u8", "s8"];
        }
        // the home dropped alone: right when every read is by value and the parameter's type was already the game's
        out.push((cs(FAMILY), edit(source, &edits)));
        for narrow in order {
            let mut all = edits.clone();
            all.push((ts, te, cs(narrow)));
            out.push((cs(FAMILY), edit(source, &all)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "home_pointer_narrow_param.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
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

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn home_is_dropped_and_parameter_narrowed() {
        let src = cs("void f(u8 *arg0, s32 arg1) {\nint *__repair_home1 = &arg1;\n\n    int temp;\n    temp = *__repair_home1 & 0xFF;\n    if (temp) {\n        g(arg0);\n    }\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 5);
        assert!(s(&res[0].1).contains("s32 arg1) {") && !s(&res[0].1).contains("__repair_home1"));
        let first = s(&res[1].1);
        assert!(first.contains("void f(u8 *arg0, u8 arg1)") && first.contains("temp = arg1 & 0xFF;") && !first.contains("__repair_home1"), "{first}");
    }

    #[test]
    fn parenthesised_deref_is_replaced_whole() {
        let src = cs("void f(s32 arg1) {\nint *__repair_home1 = &arg1;\n    g((*__repair_home1));\n}\n");
        let t: String = variants(&src, &cs("f"))[0].1.iter().collect();
        assert!(t.contains("g(arg1);"), "{t}");
    }

    #[test]
    fn home_used_otherwise_is_kept() {
        let src = cs("void f(s32 arg1) {\nint *__repair_home1 = &arg1;\n    g(__repair_home1);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
