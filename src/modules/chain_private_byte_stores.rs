//! Try chaining four equal literal stores to private byte locals and fields.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, macro_argument_mentions, view};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "chain_private_byte_stores";
const ID: &str = r"[A-Za-z_][A-Za-z_0-9]*";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 139,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " = 0x") || !contains(source, "struct { u8 ") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    if body.contains(&'#')
        || contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || re(r"\b(?:typedef|_Atomic|asm|__asm|__asm__|typeof|__typeof__)\b").search(body, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu8\s*;").search(&context, 0).is_some()
        || scalar(&cs("u8"), &context, Some(&cs("mips")), &[]) != Some((8, false))
    {
        return vec![];
    }
    let defines = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\\r?\n)*");
    let definitions = defines.find_all(&context);
    let stores = re_m(&format!(concat!(
        r"^([ \t]*)({id}) = (0x[0-9a-fA-F]{{1,2}});\r?\n",
        r"\1({id})\.({id}) = \3;\r?\n",
        r"\1({id}) = \3;\r?\n",
        r"\1({id})\.({id}) = \3;",
    ), id = ID));
    let mut children = Vec::new();
    for hit in finditer(&stores, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        if source[start..end] != clean[start..end]
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
        {
            continue;
        }
        let token = |i| group(clean, &hit, i).iter().collect::<String>();
        let names = [token(2), token(4), token(6), token(7)];
        let fields = [None, Some(token(5)), None, Some(token(8))];
        if names.iter().collect::<BTreeSet<_>>().len() != names.len() {
            continue;
        }
        let sensitive = re(&format!(
            r"\b(?:u8|{}|{})\b", names.join("|"),
            fields.iter().flatten().cloned().collect::<Vec<_>>().join("|"),
        ));
        if definitions.iter().any(|def| sensitive.search(group(&context, def, 0), 0).is_some()) {
            continue;
        }
        let private = names.iter().zip(&fields).all(|(local, field)| {
            let ty = field.as_ref().map_or_else(|| "u8".into(), |field| format!(r"struct\s*\{{\s*u8\s+{field}\s*;\s*\}}"));
            let decl = re_m(&format!(r"^[ \t]*{ty}[ \t]+({local});[ \t]*\r?$"));
            let hits = finditer(&decl, clean, part.opening + 1, start);
            let [decl] = hits.as_slice() else { return false };
            let pos = span(decl, 1).0;
            let prior = rstrip(&clean[..span(decl, 0).0]);
            if !matches!(prior.last(), Some(';' | '{' | '}'))
                || enclosing_block(clean, pos as isize, part.opening as isize) != Some(part.opening as isize)
            {
                return false;
            }
            let local_chars = cs(local);
            let extra = declarators(body, &local_chars).len();
            // The declarator helper sees a scalar declaration, while an
            // anonymous struct's closing brace precedes the record name.
            extra == usize::from(field.is_none())
                && !complex_declarator(body, &local_chars)
                && re(&format!(r"(?&)\s*(?:\(\s*)*{local}\b")).search(body, 0).is_none()
                && !macro_argument_mentions(&context, body, &re(&format!(r"\b{local}\b")))
                && (field.is_none() || re(&format!(r"\}}\s*{local}\b")).find_all(body).len() == 1)
        });
        if !private {
            continue;
        }
        // All four independent objects get the same representable byte.
        // Reversing their stores through a chain can change scheduling.
        let chain = format!("{}{} = {}.{} = {} = {}.{} = {};", token(1), names[0],
            names[1], token(5), names[2], names[3], token(8), token(3));
        children.push((cs(FAMILY), edit(source, &[(start, end, cs(&chain))])));
        if children.len() == 8 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "chain_private_byte_stores.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chains_equal_literal_stores_to_four_distinct_private_bytes() {
        let src = "void draw(void) {\nu8 a;\nstruct { u8 value; } b;\nu8 c;\nstruct { u8 value; } d;\nif (flag) {\na = 0xAB;\nb.value = 0xAB;\nc = 0xAB;\nd.value = 0xAB;\n}\n}";
        let header = cs("typedef unsigned char u8;");
        let run = |s: &str| variants(&cs(s), &cs("draw"), &header);
        let expected = src.replace("a = 0xAB;\nb.value = 0xAB;\nc = 0xAB;\nd.value = 0xAB;",
            "a = b.value = c = d.value = 0xAB;");
        assert_eq!(run(src), [(cs(FAMILY), cs(&expected))]);
        for invalid in [
            src.replace("u8 a;", "static u8 a;"),
            src.replace("u8 a;", "volatile u8 a;"),
            src.replace("b.value = 0xAB;", "b.value = 0xBC;"),
            src.replace("c = 0xAB;", "a = 0xAB;"),
            src.replace("if (flag)", "use(&(b.value));\nif (flag)"),
            src.replace("a = 0xAB;", "if (flag)\na = 0xAB;"),
        ] {
            assert!(run(&invalid).is_empty(), "{invalid}");
        }
    }
}
