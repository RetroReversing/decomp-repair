//! Compatibility entry for the retired proximity-based global rebasing repair.

use super::wave5_l_util::*;
type Text = Vec<char>;

/// Numeric symbol addresses establish proximity, not shared object identity.
/// A pointer derived from one global cannot access an independently declared
/// global by offset. Even a sized array cannot prove that a separate symbol
/// denotes one of its elements.
pub fn variants(_source: &[char], _name: &[char], _header: &[char]) -> Vec<(String, Text)> {
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_read_via_base.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]), &text(a[2]))))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::registry::{self, Context};
    use crate::value::Value;

    #[test]
    fn a_nearby_scalar_cannot_serve_as_the_base_of_a_distinct_global() {
        let source = "extern u16 D_80000100;
extern u16 D_80000114;
u32 f(void) {
    return D_80000100 + D_80000114;
}
";
        assert!(registry::run("global_read_via_base", &Context::new(source, "f")).unwrap().is_empty());
    }

    #[test]
    fn a_sized_array_does_not_establish_a_separate_symbols_identity() {
        let source = "u32 f(void) {
    return D_80000100[0] + D_80000114;
}
";
        let header = "extern u16 D_80000100[16];
extern u16 D_80000114;";
        let context = Context::new(source, "f").with("header", Value::str(header));
        assert!(registry::run("global_read_via_base", &context).unwrap().is_empty());
    }
}
