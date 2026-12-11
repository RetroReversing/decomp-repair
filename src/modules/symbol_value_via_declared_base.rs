//! Compatibility entry for the retired declared-neighbour rebasing repair.

use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_value_via_declared_base",
    families: &["symbol_value_via_declared_base"],
    needs: &["source", "name", "header"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// A declaration and a nearby address cannot establish that a separately
/// named global aliases a subobject. This entry stays callable for clients
/// that still request the family.
pub fn variants(_source: &[char], _name: &[char], _header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_value_via_declared_base.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::registry::{self, Context};
    use crate::value::Value;

    #[test]
    fn header_only_neighbor_does_not_supply_storage_for_a_distinct_global() {
        let source = "extern s32 D_80000124;
s32 f(s32 i) {
    return D_80000124 + i;
}
";
        for header in ["extern u8 D_80000100[2];", "extern u8 D_80000100[64];", "extern u8 D_80000100[];"] {
            let context = Context::new(source, "f").with("header", Value::str(header));
            assert!(registry::run("symbol_value_via_declared_base", &context).unwrap().is_empty());
        }
    }
}
