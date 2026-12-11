//! Disabled until the target establishes the original object and address scale.
//!
//! A cast to a byte pointer changes the scale of subsequent additions. A computed
//! offset and an unknown external declaration do not establish the target scale.

use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unk_symbol_byte_offset",
    families: &["unk_symbol_byte_offset"],
    needs: &["source", "name"],
    order: 179,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(_source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    // Keep the family name available to existing registry clients.
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unk_symbol_byte_offset.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_word_scaled_external_address_arithmetic() {
        let source = crate::modules::cs("typedef int M2C_UNK;\nextern M2C_UNK object;\nvoid f(int i) { use((i * 92) + &object); use(i + (M2C_UNK *)((s8 *)&object + 8)); }\n");
        assert!(variants(&source, &crate::modules::cs("f")).is_empty());
    }
}
