//! Disabled until the target establishes the original object and address scale.
//!
//! An unknown scalar declaration does not identify an array or establish its extent.
//! Retyping it also changes the scale of every pointer addition and every address use.

use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "extern_unk_byte_array",
    families: &["extern_unk_byte_array"],
    needs: &["source", "name"],
    order: 178,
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
        "extern_unk_byte_array.variants" => {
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
        let source = crate::modules::cs("typedef int M2C_UNK;\nextern M2C_UNK object;\nvoid f(int i) { use((i * 92) + &object); use(&object); }\n");
        assert!(variants(&source, &crate::modules::cs("f")).is_empty());
    }
}
