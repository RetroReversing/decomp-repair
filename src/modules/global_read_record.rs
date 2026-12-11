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
        "global_read_record.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::variants;
    use crate::modules::cs;

    #[test]
    fn preserves_the_declared_external_object_types() {
        let source = cs("extern int counter;\nextern int entries[];\nint f(int i) { return entries[i] + counter; }\n");
        assert!(variants(&source, &cs("f"), &[]).is_empty());
    }
}
