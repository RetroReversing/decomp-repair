//! Offer the reverse order for two adjacent texture-coordinate stores to a known vertex record.
//! The two values must be independent scalar locals, so neither store can affect the other's value.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, Decl, View, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, rstrip, span};
use super::vertex_texture_scalar_stores::{scalar_texture_layout, texture_cursors};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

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


/// Repeated simple declarations in disjoint blocks still name a single
/// scalar at this store. Reject unknown or overlapping bindings.
fn available_in_disjoint_blocks(
    part: &View, context: &[char], value: &[char], pair: (usize, usize),
) -> bool {
    let (at, end_of_pair) = pair;
    let body = part.body();
    let declared = declarators(body, value);
    // The recognized helper call is already known to be an expression.
    // Keep its parenthesized argument out of the declarator scan.
    if declared.len() < 2
        || complex_declarator(&part.clean[part.opening + 1..at], value)
        || complex_declarator(&part.clean[end_of_pair..part.end], value)
    {
        return false;
    }
    let spelling: String = value.iter().collect();
    let plain = re_m(&format!(r"^[ \t]*(s16|u16|s32|u32)[ \t]+({spelling})[ \t]*;"));
    let hits = finditer(&plain, &part.clean, part.opening + 1, part.end);
    if hits.iter().map(|hit| span(hit, 2).0 - part.opening - 1).collect::<Vec<_>>() != declared {
        return false;
    }
    let mut visible = 0;
    for hit in &hits {
        let (start, end) = span(hit, 0);
        let ty: String = group(&part.clean, hit, 1).iter().collect();
        if !matches!(rstrip(&part.clean[..start]).last(), Some(';' | '{' | '}'))
            || re(&format!(r"\btypedef\b[^;{{}}]*\bvolatile\b[^;{{}}]*\b{ty}\s*;"))
                .search(context, 0).is_some()
        {
            return false;
        }
        let Some(block) = super::c_scan::enclosing_block(&part.clean, start as isize, part.opening as isize)
            .filter(|&block| block >= 0)
        else {
            return false;
        };
        let Some(close) = close(&part.clean, block as usize, '{', '}') else {
            return false;
        };
        if end < at && at < close {
            visible += 1;
        }
    }
    visible == 1
}

pub(super) fn shift_normalizer_pattern() -> crate::pyre::Regex {
    re(&format!(
        concat!(
            r"\bstatic\s+(?:__inline__|inline)\s+s16\s+({id})\s*\(\s*s32\s+({id})\s*\)\s*\{{\s*",
            r"(\2\s*=\s*\(s32\)\s*\(\s*\(u32\)\s*\2\s*<<\s*16\s*\)\s*;\s*",
            r"\2\s*>>=\s*16\s*;\s*return\s+\2\s*;)\s*\}}"
        ), id = IDENT,
    ))
}

pub(super) fn normalizers(context: &[char], macros: &BTreeSet<Text>) -> BTreeSet<Text> {
    let arch = cs("mips");
    if re_m(r"^[ \t]*#[ \t]*include\b").search(context, 0).is_some()
        || scalar(&cs("s16"), context, Some(&arch), &[]) != Some((16, true))
        || scalar(&cs("s32"), context, Some(&arch), &[]) != Some((32, true))
        || scalar(&cs("u32"), context, Some(&arch), &[]) != Some((32, false))
    {
        return BTreeSet::new();
    }

    // An arbitrary inline function can read or modify the other coordinate.
    let mut definitions = shift_normalizer_pattern().find_all(context);
    if scalar(&cs("u16"), context, Some(&arch), &[]) == Some((16, false)) {
        let cast = re(&format!(
            concat!(
                r"\bstatic\s+(?:__inline__|inline)\s+s16\s+({id})\s*\(\s*s32\s+({id})\s*\)\s*\{{\s*",
                r"return\s+\(s16\)\s*\(u16\)\s*\2\s*;\s*\}}"
            ), id = IDENT,
        ));
        definitions.extend(cast.find_all(context));
    }
    let tokens = re(IDENT);
    definitions.iter().filter_map(|hit| {
        let definition = group(context, hit, 0);
        if tokens.find_all(definition).iter().any(|word| macros.contains(group(definition, word, 0))) {
            return None;
        }
        Some(group(context, hit, 1).to_vec())
    }).collect()
}


fn local_unsigned_member(part: &View, base: &[char], member: &[char], ty: &str, at: usize) -> bool {
    let clean = &part.clean;
    let base_name: String = base.iter().collect();
    let member_name: String = member.iter().collect();
    let declaration = re_m(&format!(
        r"^[ \t]*struct\s*\{{\s*{ty}\s+{member_name}\s*;\s*\}}\s*{base_name}\s*;"
    ));
    let declarations = finditer(&declaration, clean, part.opening + 1, part.end);
    let [decl] = declarations.as_slice() else { return false };
    let (start, end) = span(decl, 0);
    let scope = super::c_scan::enclosing_block(clean, start as isize, part.opening as isize);
    if end >= at
        || !scope.is_some_and(|open| open >= 0 && close(clean, open as usize, '{', '}').is_some_and(|end| at < end))
        || address_taken(part.body(), base)
        || re(&format!(r"(?&)\s*(?:\(\s*)*{base_name}\s*\.")).search(part.body(), 0).is_some()
    {
        return false;
    }
    let base_word = re(&format!(r"\b{base_name}\b"));
    let member_use = re(&format!(r"\s*\.\s*{member_name}\b"));
    // With no escape, shadow or other use of the record, a store through
    // the vertex pointer cannot change the member read by the other write.
    finditer(&base_word, clean, part.opening + 1, part.end).iter().all(|hit| {
        let (lo, hi) = span(hit, 0);
        start <= lo && hi <= end || member_use.match_at(clean, hi).is_some()
    })
}

fn swap_stores(source: &[char], first: (usize, usize), second: (usize, usize)) -> (Text, Text) {
    (cs(FAMILY), edit(source, &[
        (first.0, first.1, source[second.0..second.1].to_vec()),
        (second.0, second.1, source[first.0..first.1].to_vec()),
    ]))
}

fn named_variants(source: &[char], function: &[char], header: &[char]) -> Vec<(Text, Text)> {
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
    for cursor in &cursors {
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
            out.push(swap_stores(source, first, second));
            if out.len() == 32 { return out; }
        }
    }
    let context = [header.as_slice(), &['\n'], &clean[..part.opening]].concat();
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context).iter().map(|hit| group(&context, hit, 1).to_vec()).collect();
    if macros.contains(&cs("s")) || macros.contains(&cs("t")) {
        return out;
    }
    if !macros.contains(&cs("u16"))
        && !macros.contains(&cs("s16"))
        && scalar(&cs("u16"), &context, Some(&cs("mips")), &[]) == Some((16, false))
        && re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;").search(&context, 0).is_none()
    {
        // A halfword held in a local record can serve as a coordinate
        // once the preceding color phase has finished with that field.
        let value = format!(r"(?:\(s16\)[ \t]*)?({IDENT})(?:[ \t]*\.[ \t]*({IDENT}))?");
        for cursor in &cursors {
            if macros.contains(&cs(cursor)) {
                continue;
            }
            let pattern = re_m(&format!(concat!(
                r"^([ \t]*{cursor}[ \t]*->[ \t]*([st])[ \t]*=[ \t]*{value};[ \t]*)\r?\n",
                r"([ \t]*{cursor}[ \t]*->[ \t]*([st])[ \t]*=[ \t]*{value};[ \t]*)$"
            ), cursor=cursor, value=value));
            for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
                let (first, second) = (span(&hit, 1), span(&hit, 5));
                if group(clean, &hit, 2) == group(clean, &hit, 6)
                    || !matches!(rstrip(&clean[..first.0]).last(), Some(';' | '{' | '}'))
                    || source[first.0..first.1] != clean[first.0..first.1]
                    || source[second.0..second.1] != clean[second.0..second.1]
                {
                    continue;
                }
                let inputs_are_independent = |base: usize, member: usize, at: usize| {
                    let base = group(clean, &hit, base);
                    if macros.contains(base) || address_taken(part.body(), base) {
                        return false;
                    }
                    if hit[2 * member].is_none() {
                        return available(&part, &declarations, source, &header, base, at);
                    }
                    let member = group(clean, &hit, member);
                    !macros.contains(member) && local_unsigned_member(&part, base, member, "u16", at)
                };
                if (hit[8].is_some() || hit[16].is_some())
                    && inputs_are_independent(3, 4, first.0)
                    && inputs_are_independent(7, 8, first.0)
                {
                    out.push(swap_stores(source, first, second));
                    if out.len() == 32 { return out; }
                }
            }
        }
    }
    let helpers = normalizers(&context, &macros);
    if helpers.is_empty() {
        return out;
    }
    let expr = format!(r"(?:({IDENT})[ \t]*\([ \t]*({IDENT})[ \t]*\)|(?:\(s16\)[ \t]*)?({IDENT}))");
    for cursor in &cursors {
        if macros.contains(&cs(cursor)) {
            continue;
        }
        let pattern = re_m(&format!(concat!(
            r"^([ \t]*{cursor}[ \t]*->[ \t]*([st])[ \t]*=[ \t]*{expr};[ \t]*)\r?\n",
            r"([ \t]*{cursor}[ \t]*->[ \t]*([st])[ \t]*=[ \t]*{expr};[ \t]*)$"
        ), cursor = cursor, expr = expr));
        for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
            let (first, second) = (span(&hit, 1), span(&hit, 6));
            if group(clean, &hit, 2) == group(clean, &hit, 7)
                || !matches!(rstrip(&clean[..first.0]).last(), Some(';' | '{' | '}'))
                || source[first.0..first.1] != clean[first.0..first.1]
                || source[second.0..second.1] != clean[second.0..second.1]
            {
                continue;
            }
            let present = |capture: usize| hit[2 * capture].is_some();
            let value = |helper: usize, arg: usize, plain: usize| {
                if present(helper) {
                    helpers.contains(group(clean, &hit, helper))
                        .then(|| group(clean, &hit, arg))
                } else {
                    Some(group(clean, &hit, plain))
                }
            };
            if !present(3) && !present(8) {
                continue;
            }
            let (Some(left), Some(right)) = (value(3, 4, 5), value(8, 9, 10)) else { continue };
            if available(&part, &declarations, source, &header, left, first.0)
                && available(&part, &declarations, source, &header, right, second.0)
            {
                out.push(swap_stores(source, first, second));
                if out.len() == 32 { return out; }
            }
        }
    }
    if macros.contains(&cs("ba"))
        || scalar(&cs("u8"), &context, Some(&cs("mips")), &[]) != Some((8, false))
    {
        return out;
    }
    // Keep the S and BA statements in order, and move the plain T store
    // ahead of both. Each input must come from independent local storage.
    for cursor in cursors {
        if macros.contains(&cs(&cursor)) {
            continue;
        }
        let run = re_m(&format!(concat!(
            r"^([ \t]*{cursor}[ \t]*->[ \t]*s[ \t]*=[ \t]*({id})\([ \t]*({id})[ \t]*\);[ \t]*)\r?\n",
            r"([ \t]*{cursor}[ \t]*->[ \t]*ba[ \t]*=[ \t]*\(s16\)[ \t]*\([ \t]*({id})[ \t]*\.[ \t]*({id})",
            r"[ \t]*\+[ \t]*\(\(s32\)[ \t]*\([ \t]*({id})[ \t]*<<[ \t]*(?:0x10|16)[ \t]*\)[ \t]*>>[ \t]*8\)\);[ \t]*)\r?\n",
            r"([ \t]*{cursor}[ \t]*->[ \t]*t[ \t]*=[ \t]*(?:\(s16\)[ \t]*)?({id});[ \t]*)$"
        ), cursor = cursor, id = IDENT));
        for hit in finditer(&run, clean, part.opening + 1, part.end) {
            let (first, color, last) = (span(&hit, 1), span(&hit, 4), span(&hit, 8));
            let base = group(clean, &hit, 5);
            let member = group(clean, &hit, 6);
            if !matches!(rstrip(&clean[..first.0]).last(), Some(';' | '{' | '}'))
                || source[first.0..last.1] != clean[first.0..last.1]
                || !helpers.contains(group(clean, &hit, 2))
                || macros.contains(base)
                || macros.contains(member)
                || !local_unsigned_member(&part, base, member, "u8", color.0)
                || !available(&part, &declarations, source, &header, group(clean, &hit, 3), first.0)
                || !available(&part, &declarations, source, &header, group(clean, &hit, 7), color.0)
                || !available(&part, &declarations, source, &header, group(clean, &hit, 9), first.0)
            {
                continue;
            }
            let reordered = [
                &source[last.0..last.1],
                &source[first.1..color.0],
                &source[first.0..color.1],
            ].concat();
            out.push((cs(FAMILY), edit(source, &[(first.0, last.1, reordered)])));
            if out.len() == 32 { return out; }
        }
    }
    out
}

pub fn variants(source: &[char], function: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut out = named_variants(source, function, header);
    if out.len() == 32 || !contains(source, "*(s16") {
        return out;
    }
    let Some(part) = view(source, function) else { return out };
    let clean = &part.clean;
    if !scalar_texture_layout(clean, header, part.opening) {
        return out;
    }
    let header = super::csource::blank(header);
    let declarations = locals_for(&part);
    let cursors = texture_cursors(source, clean, &header, part.opening, part.end);
    for cursor in &cursors {
        for (offset, other) in [(8, 't'), (10, 's')] {
            let raw = format!(r"\*\(s16[ \t]*\*\)[ \t]*\(\(u8[ \t]*\*\)[ \t]*{cursor}[ \t]*\+[ \t]*{offset}[ \t]*\)");
            let named = format!(r"{cursor}[ \t]*->[ \t]*{other}");
            for (first_store, second_store) in [(&raw, &named), (&named, &raw)] {
                let pattern = re_m(&format!(concat!(
                    r"^([ \t]*{first_store}[ \t]*=[ \t]*(?:\(s16\)[ \t]*)?({id});[ \t]*)\r?\n",
                    r"([ \t]*{second_store}[ \t]*=[ \t]*(?:\(s16\)[ \t]*)?({id});[ \t]*)$"
                ), first_store=first_store, second_store=second_store, id=IDENT));
                for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
                    let (first, second) = (span(&hit, 1), span(&hit, 3));
                    if !matches!(rstrip(&clean[..first.0]).last(), Some(';' | '{' | '}'))
                        || source[first.0..first.1] != clean[first.0..first.1]
                        || source[second.0..second.1] != clean[second.0..second.1]
                        || [2, 4].into_iter().any(|n| {
                            let value = group(clean, &hit, n);
                            address_taken(part.body(), value)
                                || !available(&part, &declarations, source, &header, value, first.0)
                        })
                    {
                        continue;
                    }
                    out.push(swap_stores(source, first, second));
                    if out.len() == 32 { return out; }
                }
            }
        }
    }
    // Mixed member/offset stores can also use the same proven narrowing
    // helper as a pair of member stores. A body directive can redefine
    // that helper or change which statements are adjacent.
    if re_m(r"^[ \t]*#").search(part.body(), 0).is_some() {
        return out;
    }
    let context = [header.as_slice(), &['\n'], &clean[..part.opening]].concat();
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context).iter().map(|hit| group(&context, hit, 1).to_vec()).collect();
    let helpers = normalizers(&context, &macros);
    if helpers.is_empty() {
        return out;
    }
    for cursor in &cursors {
        if macros.contains(&cs(cursor)) {
            continue;
        }
        for (offset, field) in [(8, 't'), (10, 's')] {
            let raw = format!(
                r"\*\(s16[ \t]*\*\)[ \t]*\(\(u8[ \t]*\*\)[ \t]*{cursor}[ \t]*\+[ \t]*{offset}[ \t]*\)[ \t]*=[ \t]*(?:\(s16\)[ \t]*)?({IDENT})"
            );
            let named = format!(
                r"{cursor}[ \t]*->[ \t]*{field}[ \t]*=[ \t]*({IDENT})[ \t]*\([ \t]*({IDENT})[ \t]*\)"
            );
            for (first_store, second_store, helper, inputs) in [
                (&raw, &named, 4, [2, 5]),
                (&named, &raw, 2, [3, 5]),
            ] {
                let pattern = re_m(&format!(
                    r"^([ \t]*{first_store};[ \t]*)\r?\n([ \t]*{second_store};[ \t]*)$"
                ));
                let second_capture = if helper == 4 { 3 } else { 4 };
                for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
                    let (first, second) = (span(&hit, 1), span(&hit, second_capture));
                    if !matches!(rstrip(&clean[..first.0]).last(), Some(';' | '{' | '}'))
                        || source[first.0..second.1] != clean[first.0..second.1]
                        || !helpers.contains(group(clean, &hit, helper))
                        || inputs.into_iter().any(|n| {
                            let value = group(clean, &hit, n);
                            macros.contains(value)
                                || address_taken(part.body(), value)
                                || !(available(&part, &declarations, source, &header, value, first.0)
                                    || available_in_disjoint_blocks(&part, &context, value, (first.0, second.1)))
                        })
                    {
                        continue;
                    }
                    out.push(swap_stores(source, first, second));
                    if out.len() == 32 { return out; }
                }
            }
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

    #[test]
    fn swaps_a_local_record_halfword_with_a_plain_coordinate() {
        let record = "    out->t = (s16) texture.value;";
        let source = fixture().replace("    s16 coordT;", "    struct { u16 value; } texture;")
            .replace("    coordT = 8;", "    texture.value = 8;")
            .replace(SECOND, record);
        let expected = source.replace(&format!("{FIRST}\n{record}"), &format!("{record}\n{FIRST}"));
        assert_eq!(variants(&cs(&source), &cs("f"), &cs(HEADER)), vec![(cs(FAMILY), cs(&expected))]);
        assert_eq!(variants(&cs(&expected), &cs("f"), &cs(HEADER)), vec![(cs(FAMILY), cs(&source))]);
        for changed in [
            source.replace("texture.value = 8;", "texture.value = 8;\n    escape(&texture.value);"),
            source.replace("coordS = 7;", "coordS = 7;\n    escape(&coordS);"),
            source.replace("u16 value;", "volatile u16 value;"),
            source.replace("texture.value = 8;", "texture.value = 8;\n    use_record(texture);"),
            source.replace("    out->s", "    if (coordS)\n    out->s"),
            format!("#define value another_member\n{source}"),
        ] {
            assert!(variants(&cs(&changed), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

    #[test]
    fn swaps_a_raw_coordinate_store_with_the_other_named_coordinate() {
        let raw = "    *(s16 *)((u8 *)out + 8) = (s16) coordS;";
        let source = fixture().replace(FIRST, raw);
        let header = format!("typedef unsigned char u8;\n{HEADER}");
        let expected = source.replace(&format!("{raw}\n{SECOND}"), &format!("{SECOND}\n{raw}"));
        assert_eq!(variants(&cs(&source), &cs("f"), &cs(&header)), vec![(cs(FAMILY), cs(&expected))]);
        assert_eq!(variants(&cs(&expected), &cs("f"), &cs(&header)), vec![(cs(FAMILY), cs(&source))]);
        for changed in [
            source.replace("out + 8", "out + 10"),
            source.replace("out + 8", "out + 6"),
            source.replace("out + 8", "other + 8"),
            source.replace("coordS = 7;", "coordS = 7;\n    escape(&coordS);"),
            source.replace("    *(s16 *)", "    if (coordS)\n    *(s16 *)"),
        ] {
            assert!(variants(&cs(&changed), &cs("f"), &cs(&header)).is_empty());
        }
        let changed_layout = header.replace("s16 x, y, z;", "s16 x, y, z, w;");
        assert!(variants(&cs(&source), &cs("f"), &cs(&changed_layout)).is_empty());
    }

    const NARROWER: &str = "typedef signed int s32; typedef unsigned int u32;\nstatic __inline__ s16 halfword(s32 v) { v = (s32)((u32)v << 16); v >>= 16; return v; }\n";

    #[test]
    fn swaps_a_normalized_coordinate_with_a_plain_halfword_store() {
        let first = "    out->s = halfword(coordS);";
        let second = "    out->t = coordT;";
        let source = format!("{NARROWER}{}", fixture().replace(FIRST, first).replace(SECOND, second));
        let expected = source.replace(&format!("{first}\n{second}"), &format!("{second}\n{first}"));
        assert_eq!(variants(&cs(&source), &cs("f"), &cs(HEADER)), vec![(cs(FAMILY), cs(&expected))]);
        assert_eq!(variants(&cs(&expected), &cs("f"), &cs(HEADER)), vec![(cs(FAMILY), cs(&source))]);
    }

    #[test]
    fn swaps_a_normalized_member_and_the_other_raw_texture_halfword() {
        let header = format!("typedef unsigned char u8;\n{HEADER}");
        for (first, second) in [
            ("    out->s = halfword(coordS);", "    *(s16 *)((u8 *)out + 10) = coordT;"),
            ("    out->t = halfword(coordT);", "    *(s16 *)((u8 *)out + 8) = coordS;"),
        ] {
            let source = format!("{NARROWER}{}", fixture().replace(FIRST, first).replace(SECOND, second));
            let expected = source.replace(&format!("{first}\n{second}"), &format!("{second}\n{first}"));
            assert_eq!(variants(&cs(&source), &cs("f"), &cs(&header)), vec![(cs(FAMILY), cs(&expected))]);
            assert_eq!(variants(&cs(&expected), &cs("f"), &cs(&header)), vec![(cs(FAMILY), cs(&source))]);
            for changed in [
                source.replace("return v;", "return external(v);"),
                source.replace("coordT = 8;", "coordT = 8;\n    escape(&coordT);"),
                source.replace("s16 coordS;", "volatile s16 coordS;"),
                source.replace("((u8 *)out", "((u8 *)other"),
                source.replace(first, &format!("    if (coordT)\n{first}")),
                source.replace(second, &format!("    /* pair boundary */\n{second}")),
                format!("#define coordT alias\n{source}"),
                source.replace(first, &format!("#define halfword(v) effect(v)\n{first}")),
            ] {
                assert!(variants(&cs(&changed), &cs("f"), &cs(&header)).is_empty(), "{changed}");
            }
            let wrong_layout = header.replace("s16 x, y, z;", "s16 x, y, z, w;");
            assert!(variants(&cs(&source), &cs("f"), &cs(&wrong_layout)).is_empty());
        }
    }

    #[test]
    fn resolves_a_repeated_coordinate_local_in_its_own_block() {
        let header = format!("typedef unsigned char u8;\n{HEADER}");
        let first = "    out->s = halfword(coordS);";
        let second = "    *(s16 *)((u8 *)out + 10) = coordT;";
        let source = format!(
            "{NARROWER}void f(void) {{\n    s16 coordT;\n    coordT = 8;\n    {{\n    u16 coordS;\n    coordS = 0;\n    }}\n    {{\n    u16 coordS;\n    coordS = 7;\n{first}\n{second}\n    }}\n}}\n"
        );
        let expected = source.replace(&format!("{first}\n{second}"), &format!("{second}\n{first}"));
        assert_eq!(variants(&cs(&source), &cs("f"), &cs(&header)), vec![(cs(FAMILY), cs(&expected))]);
        for changed in [
            source.replace("u16 coordS;\n    coordS = 7;", "volatile u16 coordS;\n    coordS = 7;"),
            source.replace("s16 coordT;", "s16 coordT;\n    u16 coordS;"),
            source.replace("coordS = 7;", "coordS = 7;\n    escape(&coordS);"),
        ] {
            assert!(variants(&cs(&changed), &cs("f"), &cs(&header)).is_empty(), "{changed}");
        }
    }

    #[test]
    fn rejects_changed_helpers_and_conditional_or_escaped_stores() {
        let source = format!("{NARROWER}{}", fixture().replace(FIRST, "    out->s = halfword(coordS);").replace(SECOND, "    out->t = coordT;"));
        for changed in [
            source.replace("return v;", "return v + external;"),
            source.replace("v >>= 16;", "draw(); v >>= 16;"),
            source.replace("    out->s", "    if (coordT)\n    out->s"),
            source.replace("    coordT = 8;", "    coordT = 8;\n    escape(&coordT);"),
            format!("#define halfword(x) side_effect(x)\n{source}"),
        ] {
            assert!(variants(&cs(&changed), &cs("f"), &cs(HEADER)).is_empty());
        }
    }


    #[test]
    fn moves_t_before_normalized_s_and_an_independent_color_store() {
        let first = "    out->s = halfword(coordS);";
        let color = "    out->ba = (s16) (alpha.value + ((s32) (blue << 0x10) >> 8));";
        let last = "    out->t = coordT;";
        let source = format!(
            "typedef unsigned char u8;\n{NARROWER}{}",
            fixture().replace("    s16 coordT;", "    s16 coordT;\n    struct { u8 value; } alpha;\n    u16 blue;")
                .replace("    coordT = 8;", "    coordT = 8;\n    alpha.value = 7;\n    blue = 3;")
                .replace(FIRST, &format!("{first}\n{color}"))
                .replace(SECOND, last)
        );
        let expected = source.replace(&format!("{first}\n{color}\n{last}"), &format!("{last}\n{first}\n{color}"));
        assert_eq!(variants(&cs(&source), &cs("f"), &cs(HEADER)), vec![(cs(FAMILY), cs(&expected))]);

        for unsafe_source in [
            source.replace("alpha.value = 7;", "alpha.value = 7;\n    escape(&(alpha.value));"),
            source.replace("    u16 blue;", "    volatile u16 blue;"),
            source.replace("struct { u8 value; } alpha;", "struct { volatile u8 value; } alpha;"),
            source.replace("alpha.value +", "get_alpha() +"),
            source.replace("    out->s", "    if (coordT)\n    out->s"),
            format!("#define alpha hide_access\n{source}"),
        ] {
            assert!(variants(&cs(&unsafe_source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

}
