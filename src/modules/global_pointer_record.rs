//! Preserve externally declared object types. A one-member struct has a
//! different C type from its scalar member, even at the same address.

pub fn variants(_source: &[char], _name: &[char], _header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    // Keep the legacy entry point available. A declaration alone cannot
    // establish that another translation unit defines a compatible record.
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_pointer_record.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::variants;
    use crate::modules::cs;

    #[test]
    fn preserves_the_declared_external_object_types() {
        let source = cs("extern s32 counter;\nextern s32 *base;\nvoid f(void) {\n    counter += 1;\n    M2C_FIELD(base, s32 *, 0) = 1;\n    M2C_FIELD(base, s32 *, 4) = 2;\n}\n");
        assert!(variants(&source, &cs("f"), &[]).is_empty());
    }
}
