//! Reorder independent scalar and record assignments or exchange the default inputs in a guarded extrema update.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "order_depth_extrema_commits";
const INVERT: &str = "invert_depth_extrema_defaults";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, INVERT],
    needs: &["source", "name", "header"],
    order: 140,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " < ") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header[..], &['\n'], &clean[..]].concat();
    if contains(&context, "##") || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || ["s16", "s32"].into_iter().zip([16,32]).any(|(ty,bits)|
            scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, true)))
    {
        return vec![];
    }
    let macros: BTreeSet<_> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context).iter().map(|hit| group(&context, hit, 1).to_vec()).collect();
    let pattern = re_m(&format!(concat!(
        r"^([ \t]*)({id}) = ({id});[ \t]*\r?\n",
        r"\1({id})\.({id}) = ({id});[ \t]*\r?\n",
        r"\1if \(\3 < \6\) \{{[ \t]*\r?\n",
        r"(?:([ \t]*\4\.\5 = \3;[ \t]*\r?\n)([ \t]*\2 = \6;[ \t]*\r?\n)",
        r"|([ \t]*)(\2 = \6;[ \t]*\r?\n)[ \t]*\4\.\5 = \3;[ \t]*(\r?\n))",
        r"\1\}}"
    ), id = IDENT));
    let identifiers = re(IDENT);
    let records = re_m(&format!(
        r"^[ \t]*(?:struct|union)[ \t]*\{{([^{{}}]+)\}}[ \t]+({IDENT})[ \t]*;"
    ));
    let all_records = finditer(&records, clean, part.opening + 1, part.end);
    let mut output = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let dst = group(clean, &hit, 2);
        let left = group(clean, &hit, 3);
        let owner = group(clean, &hit, 4);
        let member = group(clean, &hit, 5);
        let right = group(clean, &hit, 6);
        let objects = [dst, left, owner, right];
        if objects.into_iter().collect::<BTreeSet<_>>().len() != 4
            || source[start..end] != clean[start..end]
            || identifiers.find_all(&clean[start..end]).iter()
                .any(|word| macros.contains(group(&clean[start..end], word, 0)))
            || objects.into_iter().any(|obj| address_taken(part.body(), obj))
        {
            continue;
        }
        let dst_type = declared(&part, dst, start, &header);
        let left_type = declared(&part, left, start, &header);
        if dst_type != Some((cs("s32"), vec![])) || left_type != declared(&part, right, start, &header)
            || !matches!(left_type, Some((ty, stars)) if stars.is_empty()
                && (ty == cs("s16") || ty == cs("s32")))
        {
            continue;
        }

        // Restrict the member to a unique ordinary record in this function's
        // outer block; neither a qualified object nor a pointer member can fit.
        let matching: Vec<_> = all_records.iter().filter(|record| group(clean, record, 2) == owner).collect();
        let [record] = matching.as_slice() else { continue };
        let (record_start, record_end) = span(record, 0);
        let member: String = member.iter().collect();
        let fields = group(clean, record, 1);
        let member_decl = re(&format!(r"(?:^|;)\s*s32\s+{member}\s*;"));
        if record_end > start
            || enclosing_block(clean, record_start as isize, part.opening as isize) != Some(part.opening as isize)
            || member_decl.find_all(fields).len() != 1
            || ["s16", "s32"].iter().any(|ty| macros.contains(&cs(ty)))
            || !declarators(part.body(), owner).is_empty()
            || complex_declarator(part.body(), owner)
        {
            continue;
        }
        if hit[14].is_some() {
            let (lo, mid) = span(&hit, 7);
            let (_, hi) = span(&hit, 8);
            let swapped = source[mid..hi].iter().chain(&source[lo..mid]).copied().collect();
            output.push((cs(FAMILY), edit(source, &[(lo, hi, swapped)])));
        } else {
            // Both branch orientations select the same extrema for equal inputs.
            let spell = |value: &[char]| value.iter().collect::<String>();
            let indent = spell(group(clean, &hit, 1));
            let inner = spell(group(clean, &hit, 9));
            let newline = spell(group(clean, &hit, 11));
            let (dst, left, owner, right) = (spell(dst), spell(left), spell(owner), spell(right));
            let inverted = format!(concat!(
                "{indent}{owner}.{member} = {left};{newline}",
                "{indent}{dst} = {right};{newline}",
                "{indent}if ({right} < {left}) {{{newline}",
                "{inner}{dst} = {left};{newline}",
                "{inner}{owner}.{member} = {right};{newline}",
            ), indent=indent, inner=inner, owner=owner, member=member, left=left,
               right=right, dst=dst, newline=newline);
            let (_, hi) = span(&hit, 11);
            output.push((cs(INVERT), edit(source, &[(start, hi, cs(&inverted))])));
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list,s,text,tuple};
    if name != "order_depth_extrema_commits.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = concat!(
        "void depth(s16 left, s16 right) {\n",
        "    s32 maximum;\n    union { s32 *header; s32 depth; } local;\n",
        "    maximum = left;\n    local.depth = right;\n    if (left < right) {\n",
        "        local.depth = left;\n        maximum = right;\n    }\n",
        "    consume(maximum, local.depth);\n}\n",
    );

    fn run(source: &str) -> Vec<(Text,Text)> {
        variants(&cs(source), &cs("depth"), &cs("typedef short s16; typedef int s32;"))
    }

    #[test]
    fn reorders_the_two_extrema_assignments() {
        let result=INPUT.replace(
            "        local.depth = left;\n        maximum = right;",
            "        maximum = right;\n        local.depth = left;",
        );
        assert_eq!(run(INPUT), vec![(cs(FAMILY),cs(&result))]);
    }

    #[test]
    fn exchanges_the_default_extrema_and_reverses_the_comparison() {
        let source=INPUT.replace(
            "        local.depth = left;\n        maximum = right;",
            "        maximum = right;\n        local.depth = left;",
        );
        let expected=source.replace(
            "    maximum = left;\n    local.depth = right;\n    if (left < right) {\n        maximum = right;\n        local.depth = left;",
            "    local.depth = left;\n    maximum = right;\n    if (right < left) {\n        maximum = left;\n        local.depth = right;",
        );
        assert_eq!(run(&source), vec![(cs(INVERT),cs(&expected))]);
    }

    #[test]
    fn leaves_aliases_and_qualified_storage_alone() {
        for (old,new) in [
            ("    union", "    volatile union"),
            ("s32 depth;", "volatile s32 depth;"),
            ("consume(maximum, local.depth);","consume(maximum, &local.depth);"),
            ("maximum = right;", "maximum = local.depth;"),
            ("local.depth = left;","local.depth = right;"),
        ] {
            assert!(run(&INPUT.replace(old,new)).is_empty(), "{new}");
        }
    }
}
