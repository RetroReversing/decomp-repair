//! Offer the reverse order for two adjacent texture-coordinate stores to a known vertex record.
//! The two values must be independent scalar locals, so neither store can affect the other's value.
use super::integer_repair_support::{edit, locals_for, view, Decl, View, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reorder_vertex_texture_halfwords";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 124,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn available(
    part: &View, decls: &[Decl], source: &[char], header: &[char], value: &[char], at: usize,
) -> bool {
    let spelling: String = value.iter().collect();
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{spelling}\b"));
    if define.search(source, 0).is_some() || define.search(header, 0).is_some() {
        return false;
    }
    decls.iter().any(|decl| {
        if decl.name(part) != value || decl.start >= at {
            return false;
        }
        let ty: String = super::csource::strip(decl.type_(part)).iter().collect();
        if !matches!(ty.as_str(), "s16" | "u16" | "s32" | "u32") {
            return false;
        }
        let volatile_alias = re(&format!(r"\btypedef\b[^;{{}}]*\bvolatile\b[^;{{}}]*\b{ty}\s*;"));
        if volatile_alias.search(&part.clean[..part.opening], 0).is_some()
            || volatile_alias.search(header, 0).is_some()
        {
            return false;
        }
        let scope = super::c_scan::enclosing_block(&part.clean, decl.start as isize, part.opening as isize);
        scope.filter(|&pos| pos >= 0)
            .and_then(|pos| close(&part.clean, pos as usize, '{', '}'))
            .is_some_and(|end| at < end)
    })
}

pub fn variants(source: &[char], function: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->s") || !contains(source, "->t") {
        return vec![];
    }
    let Some(part) = view(source, function) else { return vec![] };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    if contains(&clean[..part.opening], "##") || contains(&header, "##")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bs16\s*;")
            .search(&[&clean[..part.opening], &header].concat(), 0).is_some()
    {
        return vec![];
    }
    let declarations = locals_for(&part);
    let cursors = texture_cursors(source, clean, &header, part.opening, part.end);
    let mut out = vec![];
    for cursor in cursors {
        let pattern = re_m(&format!(concat!(
            r"^([ \t]*{cursor}[ \t]*->[ \t]*([st])[ \t]*=[ \t]*\(s16\)[ \t]*({id});[ \t]*)(\r?\n)",
            r"([ \t]*{cursor}[ \t]*->[ \t]*([st])[ \t]*=[ \t]*\(s16\)[ \t]*({id});[ \t]*)$"
        ), cursor=cursor, id=IDENT));
        for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
            let (first, second) = (span(&hit, 1), span(&hit, 5));
            if group(clean, &hit, 2) == group(clean, &hit, 6)
                || !available(&part, &declarations, source, &header, group(clean, &hit, 3), first.0)
                || !available(&part, &declarations, source, &header, group(clean, &hit, 7), second.0)
            {
                continue;
            }
            out.push((cs(FAMILY), edit(source, &[
                (first.0, first.1, source[second.0..second.1].to_vec()),
                (second.0, second.1, source[first.0..first.1].to_vec()),
            ])));
            if out.len() == 32 { return out; }
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else { return None };
    if method != "reorder_vertex_texture_halfwords.variants" { return None; }
    Some(list(&variants(&text(source), &text(function), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef short s16; typedef unsigned short u16;\n        typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;\n        extern Vertex *out;";
    const FIRST: &str = "    out->s = (s16) coordS;";
    const SECOND: &str = "    out->t = (s16) coordT;";

    fn fixture() -> String {
        format!("void f(void) {{\n    s16 coordS;\n    s16 coordT;\n    coordS = 7;\n    coordT = 8;\n{FIRST}\n{SECOND}\n}}\n")
    }

    #[test]
    fn swaps_only_the_two_texture_halfword_writes() {
        let source = fixture();
        let expected = source.replace(&format!("{FIRST}\n{SECOND}"), &format!("{SECOND}\n{FIRST}"));
        assert_eq!(variants(&cs(&source), &cs("f"), &cs(HEADER)), vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn keeps_same_member_or_effectful_writes_in_order() {
        for source in [
            fixture().replace("out->t", "out->s"),
            fixture().replace("(s16) coordT;", "(s16) next_coord();"),
            fixture().replace(SECOND, &format!("{SECOND}\n    check(&coordT);")),
            fixture().replace("s16 coordT;", "volatile s16 coordT;"),
            fixture().replace("coordT = 8;", "coordT = 8;\n    draw();").replace(FIRST, &format!("{FIRST}\n    draw();")),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }
}
