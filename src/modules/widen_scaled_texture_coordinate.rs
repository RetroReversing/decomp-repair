//! Keep a masked and scaled texture coordinate in a word until the halfword store.
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "widen_scaled_texture_coordinate";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 115,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0xFF") || !contains(source, "->t = ") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
        || scalar(&cs("s16"), &context, Some(&arch), &[]) != Some((16, true))
        || scalar(&cs("s32"), &context, Some(&arch), &[]) != Some((32, true))
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|s32)\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }

    let declaration = re_m(&format!(r"^[ \t]*(s16)[ \t]+({IDENT})[ \t]*;[ \t]*\r?$"));
    let macros = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macro_definitions = finditer(&macros, &context, 0, context.len());
    let mut out = Vec::new();
    for decl in finditer(&declaration, clean, part.opening, part.end) {
        let local: String = group(clean, &decl, 2).iter().collect();
        let token = re(&format!(r"\b{local}\b"));
        let reads = re_m(&format!(
            r"^[ \t]*{IDENT}->[st] = \(s16\) ({local});[ \t]*\r?$"
        ));
        let writes = re_m(&format!(
            r"^[ \t]*({local}) = \(\({IDENT} & 0xFF\) \* (?:0x10|16)\);[ \t]*\r?$"
        ));
        let mentions = finditer(&token, clean, part.opening, part.end);
        let loads = finditer(&writes, clean, part.opening, part.end);
        // Each definition lies in 0..4080. Any other use could observe the wider
        // object, so require the explicit halfword store at every read.
        if loads.len() < 2 {
            continue;
        }
        let stores = finditer(&reads, clean, part.opening, part.end);
        if stores.len() != loads.len()
            || mentions.len() != 1 + loads.len() + stores.len()
            || macro_definitions
                .iter()
                .any(|m| token.search(group(&context, m, 0), 0).is_some())
        {
            continue;
        }
        let (a, b) = span(&decl, 1);
        out.push((cs(FAMILY), edit(source, &[(a, b, cs("s32"))])));
        if out.len() >= 12 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "widen_scaled_texture_coordinate.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed short s16;\ntypedef signed int s32;\n";
    const FUNCTION: &str = concat!(
        "void f(void) {\ns16 texture;\n",
        "if (choose) {\ntexture = ((a & 0xFF) * 0x10);\nout->t = (s16) texture;\n}\n",
        "else {\ntexture = ((b & 0xFF) * 0x10);\nout->t = (s16) texture;\n}\n}\n",
    );

    #[test]
    fn widens_shared_texture_offset_before_halfword_stores() {
        let expected = FUNCTION.replace("s16 texture;", "s32 texture;");
        assert_eq!(
            variants(&cs(FUNCTION), &cs("f"), &cs(HEADER)),
            vec![(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn requires_a_bounded_value_and_explicit_halfword_uses() {
        for input in [
            FUNCTION.replace("a & 0xFF", "a & 0xFFFF"),
            FUNCTION.replace("if (choose)", "use(&texture);\nif (choose)"),
            FUNCTION.replace("out->t = (s16) texture", "emit(texture)"),
        ] {
            assert!(variants(&cs(&input), &cs("f"), &cs(HEADER)).is_empty());
        }
    }
}
