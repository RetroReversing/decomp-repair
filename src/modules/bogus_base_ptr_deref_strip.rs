//! Rust-only repair: strip a spurious `*` dereference on a `__base_D_...` pointer offset.
//!
//! An integer pointee plus a literal offset is an integer expression. For a
//! byte-pointer initializer, offer the alternative that offsets the base
//! address. Keep real pointer loads and compound assignments intact.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re};
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "bogus_base_ptr_deref_strip",
    families: &["bogus_base_ptr_deref_strip"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "bogus_base_ptr_deref_strip";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let Some((start, _)) = find(source, name) else { return vec![] };
    let pat = re(&format!(
        r"\b(char|s8|u8)\s*\*\s*{IDENT}\s*=\s*(\(\s*\*\s*(__base_{IDENT})\s*\)\s*\+)\s*{NUMBER}\s*;"
    ));
    let mut out = vec![];

    for m in finditer(&pat, clean, part.opening, part.end) {
        let base = to_string(group(clean, &m, 3));
        let declaration = re(&format!(
            r"\b((?:{IDENT}[ \t]+)*{IDENT})\s*(\*+)\s*{base}\s*(?=[=;,)\[])"
        ));
        let declarations = finditer(&declaration, clean, start, part.end);
        let [decl] = declarations.as_slice() else { continue };
        if decl[0].unwrap() >= m[0].unwrap()
            || group(clean, decl, 2) != ['*']
            || !matches!(to_string(group(clean, decl, 1)).as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "char" | "short" | "int")
        {
            continue;
        }
        let destination_type = to_string(group(clean, &m, 1));
        out.push((cs(FAMILY), edit(source, &[(
            m[4].unwrap(), m[5].unwrap(), cs(&format!("({destination_type} *){base} +")),
        )])));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bogus_base_ptr_deref_strip.variants" => {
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
    fn strips_bogus_deref_on_base_ptr() {
        let src = cs(
            "void func(s16 *__base_D_1) {\n    char *p = (*__base_D_1) + 0x400;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("(char *)__base_D_1 + 0x400;")));
    }
    #[test]
    fn compound_update_preserves_the_indirect_store() {
        let src = cs("void f(u16 *__base_counter, int delta) {
    (*__base_counter) += delta;
}
");
        assert!(variants(&src, &cs("f")).is_empty());
    }

    #[test]
    fn preserves_a_pointer_loaded_through_a_pointer_to_pointer() {
        let src = cs("void f(char **__base_slot) {
    char *p = (*__base_slot) + 4;
    use(p);
}
");
        assert!(variants(&src, &cs("f")).is_empty());
    }

    #[test]
    fn preserves_integer_reads_and_handles_a_local_base() {
        let src = cs("void f(void) {
    s16 *__base_table = &table;
    int count = (*__base_table) + 8;
    u8 *p = (*__base_table) + 4;
    consume(p, count);
}
");
        let children = variants(&src, &cs("f"));
        assert_eq!(children.len(), 1);
        let result = to_string(&children[0].1);
        assert!(result.contains("int count = (*__base_table) + 8;"));
        assert!(result.contains("u8 *p = (u8 *)__base_table + 4;"));
    }

}
