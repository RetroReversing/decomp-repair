//! Inline a destructive right shift of a dead unsigned local into the following store.
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::integer_repair_support::{edit, integer, locals_for, view, IDENT, NUMBER};
use super::jutil::{named, named_span};
use super::pattern_repairs::{re, re_m, span};
use super::target_guarded_record_byte_offset::plain_alias;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "terminal_unsigned_shift_store";
const C_LITERAL: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9][0-9]*)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "flags"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    if flags.iter().any(|f| super::wave25a_util::bad_flag(f)) {
        return vec![];
    }
    let raw = blank(source);
    let context = blank(&[header, &['\n'], source].concat());
    if !plain_alias(&context, "u32", r"unsigned(?:\s+int)?")
        || !plain_alias(&context, "u16", r"unsigned\s+short(?:\s+int)?")
        || re(r"\b(?:asm|__asm__|__COUNTER__|__LINE__)\b").search(&context, 0).is_some()
    {
        return vec![];
    }
    let (Some(masked), protected, _) = super::macro_repairs::prepare(source, header) else { return vec![] };
    let Some(part) = view(&masked, name) else { return vec![] };
    let raw_body = &raw[part.opening + 1..part.end - 1];
    // A pair of equivalent port/target conditions may surround live code.
    // Both branches must have identical statement and brace structure.
    let port_test = re_m(&format!(concat!(
        r"^[ \t]*#ifdef PORT[ \t]*\n[ \t]*",
        r"(?P<test>if\s*\(\s*\(|\}}\s*while\s*\(\s*\()\s*uintptr_t\s*(?P<expr>\)\s*{id}\s*&\s*{number}\s*\)\s*[{{;])[ \t]*\n",
        r"[ \t]*#else[ \t]*\n[ \t]*(?P=test)\s*u32\s*(?P=expr)[ \t]*\n[ \t]*#endif[ \t]*(?:\n|\Z)"
    ), id=IDENT, number=NUMBER));
    if raw_body.iter().filter(|&&c| c == '#').count() != port_test.find_all(raw_body).len() * 3 {
        return vec![];
    }

    let body = part.body();
    if re(r"\b(?:volatile|static|extern)\b").search(raw_body, 0).is_some() {
        return vec![];
    }
    let shape = re_m(&format!(concat!(
        r"^[ \t]*if\s*\(\s*!\s*\(\s*(?P<value>{id})\s*&\s*{number}\s*\)\s*\)\s*\{{",
        r"[ \t]*\n(?P<delete>[ \t]+(?P=value)\s*>>=\s*(?P<count>{literal})\s*;[ \t]*\n)",
        r"[ \t]*\*\(\s*u16\s*\*\s*\)\s*(?P<ptr>{id})\s*=\s*(?P<rhs>(?P=value))\s*;",
        r"(?:\s*(?P=ptr)\s*\[\s*{number}\s*\]\s*=\s*{number}\s*;)?",
        r"\s*return\s+{id}\s*;\s*\}}"
    ), id=IDENT, number=NUMBER, literal=C_LITERAL));
    let locals = locals_for(&part);
    let base = part.opening + 1;
    let mut result = vec![];
    for hit in shape.find_all(body) {
        let g = |key| named(&shape, body, &hit, key).unwrap();
        let (value, count) = (g("value"), g("count"));
        if !integer(count).is_some_and(|n| (0..32).contains(&n)) {
            continue;
        }
        let (start, end) = span(&hit, 0);
        let s = |t: &[char]| t.iter().collect::<String>();
        let v = s(value);
        let word = re(&format!(r"\b{v}\b"));
        if word.find_all(raw_body).len() != word.find_all(body).len()
            || protected.iter().any(|&(a, b)| base + start < b && a < base + end)
        {
            continue;
        }
        if !locals.iter().any(|d| d.name(&part) == value && d.type_(&part) == cs("u32")
            && d.end <= base + start && block_path(&part, d.start) == vec![part.opening])
        {
            continue;
        }
        // Count only explicit, non-escaping uses of the scalar. A hidden macro use,
        // address-taking expression, or shadow declaration disqualifies the rewrite.
        let reference = re_m(&format!(concat!(
            r"\bu32\s+(?P<decl>{v})\s*;|^[ \t]*(?P<assign>{v})\s*=(?!=)|",
            r"\bif\s*\(\s*!\s*\(\s*(?P<mask>{v})\s*&\s*{number}\s*\)\s*\)|",
            r"\*\(\s*u(?:16|32)\s*\*\s*\)\s*{id}\s*=\s*(?P<store>{v})(?:\s*>>\s*{number})?\s*;"
        ), v=v, id=IDENT, number=NUMBER));
        let mut known: BTreeSet<usize> = reference.find_all(body).iter().filter_map(|m| {
            ["decl", "assign", "mask", "store"].into_iter()
                .find_map(|key| named_span(&reference, m, key).map(|(start, _)| start))
        }).collect();
        let (shift_start, shift_end) = named_span(&shape, &hit, "delete").unwrap();
        if let Some(m) = word.search(&body[shift_start..shift_end], 0) {
            known.insert(shift_start + m[0].unwrap());
        }
        if !word.find_all(body).iter().all(|m| {
            let pos = m[0].unwrap();
            known.contains(&pos)
                && !protected.iter().any(|&(a, b)| a <= base + pos && base + pos < b)
        }) {
            continue;
        }
        let (rhs_start, rhs_end) = named_span(&shape, &hit, "rhs").unwrap();
        let replacement = cs(&format!("{v} >> {}", s(count)));
        result.push((cs(FAMILY), edit(source, &[
            (base + shift_start, base + shift_end, vec![]),
            (base + rhs_start, base + rhs_end, replacement),
        ])));
    }
    result
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "terminal_unsigned_shift_store.variants" {
        return None;
    }
    let flags = args.get(3).filter(|s| s.starts_with('[')).map(|s| items(s)).unwrap_or_default();
    let flags: Vec<_> = flags.iter().map(|s| text(s)).collect();
    let out = variants(&text(args[0]), &text(args[1]), &text(args[2]), &flags);
    Some(list(&out, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned int u32; typedef unsigned short u16;";
    const SOURCE: &str = "char *f(char *p, char *s) {
    u32 x;
    x = *(u32 *)s;
    if (!(x & 0xFF00)) {
        x >>= 16;
        *(u16 *)p = x;
        p[2] = 0;
        return p;
    }
    *(u32 *)p = x;
    return p;
}
";

    fn proposals(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER), &[])
    }

    #[test]
    fn inlines_the_shift_without_rewriting_the_fallthrough_store() {
        let found = proposals(SOURCE);
        assert_eq!(found.len(), 1);
        let child: String = found[0].1.iter().collect();
        assert!(child.contains("*(u16 *)p = x >> 16;\n        p[2] = 0;"));
        assert!(child.contains("*(u32 *)p = x;"));
        assert!(!child.contains(">>="));
    }

    #[test]
    fn preserves_port_conditionals_but_declines_a_conditional_scalar_binding() {
        let port = "#ifdef PORT\n    if ((uintptr_t)p & 3) {\n#else\n    if ((u32)p & 3) {\n#endif\n        p++;\n    }";
        let source = SOURCE.replace("    x = ", &format!("{port}\n    x = "));
        let found = proposals(&source);
        assert_eq!(found.len(), 1);
        assert!(found[0].1.iter().collect::<String>().contains(port));

        let conditional = SOURCE.replace("    u32 x;", "#ifdef PORT\n    u16 x;\n#else\n    u32 x;\n#endif");
        assert!(proposals(&conditional).is_empty());
    }

    #[test]
    fn declines_escaped_volatile_and_live_shift_results() {
        for source in [
            SOURCE.replace("x = *(u32 *)s;", "x = *(u32 *)s;\n    use(&(x));"),
            SOURCE.replace("x = *(u32 *)s;", "x = *(u32 *)s;\n    SAVE(x);").replace("char *f", "#define SAVE(v) use(&(v))\nchar *f"),
            SOURCE.replace("u32 x;", "volatile u32 x;"),
            SOURCE.replace("p[2] = 0;", "p[2] = x;"),
            SOURCE.replace("x >>= 16;", "x >>= 32;"),
        ] {
            assert!(proposals(&source).is_empty(), "{source}");
        }
    }
}
