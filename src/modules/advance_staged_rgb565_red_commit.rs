//! Commit a staged RGB565 red component before decoding the other components.
use std::collections::BTreeSet;

use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, macro_argument_mentions, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const INLINE_PAIRED: &str = "inline_paired_rgb565_captures";
const BEFORE_GREEN: &str = "commit_red_before_green_capture";
const FAMILY: &str = "advance_staged_rgb565_red_commit";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, BEFORE_GREEN, INLINE_PAIRED],
    needs: &["source", "name", "header"],
    order: 141,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0xF800) >> 8;") || !contains(source, "& 0x7E0) >> 3;") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b").search(part.body(), 0).is_some()
        || [
            ("u16", (16, false), r"unsigned\s+short(?:\s+int)?"),
            ("u32", (32, false), r"unsigned(?:\s+int)?"),
            ("s16", (16, true), r"(?:signed\s+)?short(?:\s+int)?"),
            ("s32", (32, true), r"(?:signed\s+)?int|signed"),
        ]
        .into_iter()
        .any(|(ty, width, primitive)| {
            let declared = re(&format!(r"\btypedef\s+(?:{primitive})\s+{ty}\s*;"));
            declared.find_all(&context).len() != 1
                || scalar(&cs(ty), &context, Some(&arch), &[]) != Some(width)
        })
    {
        return vec![];
    }
    let macro_names = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_names
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    if ["s16", "u16", "s32", "u32"]
        .iter()
        .any(|ty| macros.contains(&cs(ty)))
    {
        return vec![];
    }
    let local_type = |value: &[char], pos: usize| {
        let qualified = re(&format!(
            r"\bvolatile\b[^;{{}}\r\n]*\b{}\b",
            spelling(value)
        ));
        if macros.contains(value)
            || address_taken(part.body(), value)
            || qualified.search(part.body(), 0).is_some()
        {
            return None;
        }
        let (kind, stars) = declared(&part, value, pos, &header)?;
        (stars.is_empty() && ["s16", "u16", "s32", "u32"].iter().any(|ty| kind == cs(ty)))
            .then_some(kind)
    };

    let colors = re_m(&format!(
        concat!(
            r"^([ \t]*)({id}) = \(u32\) \(({id}) & 0xF800\) >> 8;\r?\n",
            r"(\1({id}) = \(u32\) \(\3 & 0x7E0\) >> 3;\r?\n)",
            r"\1({id}) = \(u16\) \5;\r?\n",
            r"\1({id}) = \(\3 & 0x1F\) \* 8;\r?\n",
        ),
        id = IDENT
    ));
    let plain = re_m(&format!(r"^([ \t]*)({IDENT}) = ([^\r\n;{{}}]+);\r?\n",));
    let decoded = re(&format!(
        concat!(
            r"^(?:\(u16\) {id}|{id}|\({id} & 0x1F\) \* 8|",
            r"\(u32\) \({id} & 0x(?:F800|7E0)\) >> [38]|",
            r"\(u16\) \(\(u32\) \({id} & 0x(?:F800|7E0)\) >> [38]\))\Z",
        ),
        id = IDENT
    ));
    let id = re(&format!(r"\b{IDENT}\b"));
    let mut children = vec![];
    for hit in finditer(&colors, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let indent = group(clean, &hit, 1);
        let red = group(clean, &hit, 2);
        let values = [2, 3, 5, 6, 7].map(|n| group(clean, &hit, n));
        if source[start..end] != clean[start..end]
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || values.iter().copied().collect::<BTreeSet<_>>().len() != values.len()
            || values
                .iter()
                .any(|value| local_type(value, start).is_none())
            || !local_type(red, start).is_some_and(|ty| ty == cs("u32"))
            || !local_type(values[1], start).is_some_and(|ty| ty == cs("u16"))
        {
            continue;
        }

        let mut stop = end;
        let mut written = BTreeSet::from([values[2], values[3], values[4]]);
        let commit_rhs = cs(&format!("(u16) {}", spelling(red)));
        for _ in 0..12 {
            let remaining = &clean[stop..part.end];
            let Some(line) = plain.match_at(remaining, 0) else {
                break;
            };
            if line[0] != Some(0) || group(remaining, &line, 1) != indent {
                break;
            }
            let lhs = group(remaining, &line, 2);
            let rhs = group(remaining, &line, 3);
            let finish = stop + span(&line, 0).1;
            if local_type(lhs, stop).is_none()
                || lhs == red
                || source[stop..finish] != clean[stop..finish]
            {
                break;
            }
            if rhs == commit_rhs {
                if !local_type(lhs, stop).is_some_and(|ty| ty == cs("u16"))
                    || written.contains(lhs)
                    || lhs == values[1]
                {
                    break;
                }
                let (move_to, _) = span(&hit, 4);
                let lhs_token = re(&format!(r"\b{}\b", spelling(lhs)));
                if lhs_token.search(&clean[move_to..stop], 0).is_none() {
                    // The commit reads an ordinary scalar. The intervening
                    // decodes cannot read its destination or change its input.
                    children.push((
                        cs(FAMILY),
                        edit(
                            source,
                            &[
                                (move_to, move_to, source[stop..finish].to_vec()),
                                (stop, finish, vec![]),
                            ],
                        ),
                    ));
                }
                break;
            }
            if decoded.search(rhs, 0).is_none()
                || id.find_all(rhs).iter().any(|word| {
                    let value = group(rhs, word, 0);
                    ![cs("u16"), cs("u32")].iter().any(|ty| ty == value)
                        && local_type(value, stop).is_none()
                })
            {
                break;
            }
            written.insert(lhs);
            stop = finish;
        }
        if children.len() == 8 {
            break;
        }
    }
    // In this schedule the red commit is already before blue, but it
    // can move ahead of the independent green capture and commit.
    let paired = re_m(&format!(
        concat!(
            r"^([ \t]*)({id}) = \(u32\) \(({id}) & 0xF800\) >> 8;\r?\n",
            r"(\1({id}) = \(u32\) \(\3 & 0x7E0\) >> 3;\r?\n)",
            r"\1({id}) = \(u16\) \5;\r?\n",
            r"(\1({id}) = \(u16\) \2;\r?\n)",
            r"\1{id} = \(\3 & 0x1F\) \* 8;\r?$",
        ),
        id = IDENT
    ));
    let mut paired_children = Vec::new();
    for hit in finditer(&paired, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let values = [2, 3, 5, 6, 8].map(|n| group(clean, &hit, n));
        if source[start..end] != clean[start..end]
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || values.iter().copied().collect::<BTreeSet<_>>().len() != values.len()
            || values
                .iter()
                .zip(["u32", "u16", "u32", "u16", "u16"])
                .any(|(value, ty)| local_type(value, start) != Some(cs(ty)))
        {
            continue;
        }
        let (green, _) = span(&hit, 4);
        let (red_lo, red_hi) = span(&hit, 7);
        paired_children.push((
            cs(BEFORE_GREEN),
            edit(
                source,
                &[
                    (green, green, source[red_lo..red_hi].to_vec()),
                    (red_lo, red_hi, vec![]),
                ],
            ),
        ));
        if paired_children.len() == 8 {
            break;
        }
    }
    children.extend(paired_children);

    // Each scalar can be replaced at its immediately following commit
    // when all its reads belong to such self-contained pairs.
    let adjacent = re_m(&format!(
        concat!(
            r"^([ \t]*)({id}) = (\(u32\) \(({id}) & 0xF800\) >> 8);\r?\n",
            r"\1({id}) = \(u16\) \2;(\r?\n)",
            r"\1({id}) = (\(u32\) \(\4 & 0x7E0\) >> 3);\r?\n",
            r"\1({id}) = \(u16\) \7;\r?\n",
            r"(\1{id}) = \(\4 & 0x1F\) \* 8;\r?$",
        ),
        id = IDENT
    ));
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*").find_all(&context);
    let private_stage = |value: &[char]| {
        let name = spelling(value);
        let word = re(&format!(r"\b{name}\b"));
        let declarations = super::loaded_byte_repairs::declarators(part.body(), value);
        let stages = re_m(&format!(
            concat!(
                r"^[ \t]*{name} = \(u32\) \({id} & 0x(?:F800\) >> 8|7E0\) >> 3);\r?\n",
                r"[ \t]*{id} = \(u16\) {name};\r?$",
            ),
            name = name,
            id = IDENT
        ));
        let pairs = stages.find_all(part.body());
        declarations.len() == 1
            && word.find_all(part.body()).len() == 2 * pairs.len() + 1
            && pairs.iter().all(|pair| {
                let at = part.opening + 1 + span(pair, 0).0;
                matches!(rstrip(&clean[..at]).last(), Some(';' | '{' | '}'))
            })
            && !definitions
                .iter()
                .any(|hit| word.search(group(&context, hit, 0), 0).is_some())
            && !macro_argument_mentions(&context, part.body(), &word)
    };
    let mut inline_children = Vec::new();
    for hit in finditer(&adjacent, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let values = [2, 4, 5, 7, 9].map(|n| group(clean, &hit, n));
        if source[start..end] != clean[start..end]
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || values.iter().copied().collect::<BTreeSet<_>>().len() != values.len()
            || values
                .iter()
                .zip(["u32", "u16", "u16", "u32", "u16"])
                .any(|(value, ty)| local_type(value, start) != Some(cs(ty)))
            || !private_stage(values[0])
            || !private_stage(values[3])
        {
            continue;
        }
        let newline = spelling(group(clean, &hit, 6));
        let indent = spelling(group(clean, &hit, 1));
        let red = spelling(group(clean, &hit, 3));
        let green = spelling(group(clean, &hit, 8));
        let red_dst = spelling(values[2]);
        let green_dst = spelling(values[4]);
        let (end_of_pair, _) = span(&hit, 10);
        inline_children.push((cs(INLINE_PAIRED), edit(source, &[(
            start,
            end_of_pair,
            cs(&format!("{indent}{red_dst} = (u16) ({red});{newline}{indent}{green_dst} = (u16) ({green});{newline}")),
        )])));
        if inline_children.len() == 8 {
            break;
        }
    }
    children.extend(inline_children);
    children
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "advance_staged_rgb565_red_commit.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str =
        "typedef short s16; typedef int s32; typedef unsigned short u16; typedef unsigned int u32;";
    const SOURCE: &str = r#"void f(void) {
u16 packed;
u16 packedOther;
u32 red;
u32 green;
u16 redOut;
u16 greenOut;
u16 blue;
s16 otherGreen;
u16 copy;
red = (u32) (packed & 0xF800) >> 8;
green = (u32) (packed & 0x7E0) >> 3;
greenOut = (u16) green;
blue = (packed & 0x1F) * 8;
otherGreen = (u16) ((u32) (packedOther & 0x7E0) >> 3);
copy = greenOut;
redOut = (u16) red;
consume(redOut, greenOut, blue);
}"#;

    fn proposals(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn folds_each_adjacent_capture_into_its_halfword_commit() {
        let source = SOURCE
            .replace("redOut = (u16) red;\n", "")
            .replace("green = (u32)", "redOut = (u16) red;\ngreen = (u32)")
            .replace(
                "consume(redOut, greenOut, blue);",
                concat!(
                    "consume(redOut, greenOut, blue);\n",
                    "green = (u32) (packedOther & 0x7E0) >> 3;\n",
                    "greenOut = (u16) green;",
                ),
            );
        let expected = source
            .replace(
                "red = (u32) (packed & 0xF800) >> 8;\nredOut = (u16) red;",
                "redOut = (u16) ((u32) (packed & 0xF800) >> 8);",
            )
            .replace(
                "green = (u32) (packed & 0x7E0) >> 3;\ngreenOut = (u16) green;",
                "greenOut = (u16) ((u32) (packed & 0x7E0) >> 3);",
            );
        let propose = |input: &str| {
            proposals(input)
                .into_iter()
                .filter_map(|(family, child)| (family == cs(INLINE_PAIRED)).then_some(child))
                .collect::<Vec<_>>()
        };
        assert_eq!(propose(&source), [cs(&expected)]);
        for (before, after) in [
            ("copy = greenOut;", "copy = green;"),
            ("copy = greenOut;", "copy = red;"),
            ("copy = greenOut;", "escape(&red);\ncopy = greenOut;"),
            ("u32 red;", "volatile u32 red;"),
            ("greenOut = (u16) green;", "packed = (u16) green;"),
            (
                "green = (u32) (packedOther",
                "if (condition)\ngreen = (u32) (packedOther",
            ),
        ] {
            assert!(
                propose(&source.replace(before, after)).is_empty(),
                "{after}"
            );
        }
    }

    #[test]
    fn commits_red_before_the_green_pair_when_both_precede_blue() {
        let source = SOURCE
            .replace("redOut = (u16) red;\n", "")
            .replace("blue = (packed", "redOut = (u16) red;\nblue = (packed");
        let expected = source
            .replace("redOut = (u16) red;\n", "")
            .replace("green = (u32)", "redOut = (u16) red;\ngreen = (u32)");
        let propose = |input: &str| {
            proposals(input)
                .into_iter()
                .filter_map(|(family, child)| (family == cs(BEFORE_GREEN)).then_some(child))
                .collect::<Vec<_>>()
        };
        assert_eq!(propose(&source), [cs(&expected)]);
        for (from, to) in [
            ("u16 redOut;", "volatile u16 redOut;"),
            ("greenOut = (u16) green;", "redOut = (u16) green;"),
            ("red = (u32)", "if (enabled)\nred = (u32)"),
            ("redOut = (u16) red;", "redOut = (u16) red; use(&redOut);"),
            ("green = (u32) (packed", "green = (u32) (packedOther"),
        ] {
            assert!(propose(&source.replace(from, to)).is_empty(), "{to}");
        }
    }

    #[test]
    fn commits_before_the_independent_green_and_blue_decodes() {
        let children = proposals(SOURCE);
        assert_eq!(children.len(), 1);
        let child = spelling(&children[0].1);
        let expected = SOURCE
            .replace("redOut = (u16) red;\n", "")
            .replace("green = (u32)", "redOut = (u16) red;\ngreen = (u32)");
        assert_eq!(child, expected);
        let repeated = SOURCE.replace(
            "red = (u32)",
            "{\ns16 otherGreen;\notherGreen = 0;\n}\nred = (u32)",
        );
        assert_eq!(proposals(&repeated).len(), 1);
        let mixed_header = format!("{HEADER} typedef volatile u16 vu16;");
        assert_eq!(variants(&cs(SOURCE), &cs("f"), &cs(&mixed_header)).len(), 1);
        let volatile_half = HEADER.replace(
            "typedef unsigned short u16;",
            "typedef volatile unsigned short Half; typedef Half u16;",
        );
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(&volatile_half)).is_empty());
        for (from, to) in [
            ("u16 redOut;", "volatile u16 redOut;"),
            ("red = (u32)", "volatile u16 extra, redOut;\nred = (u32)"),
            ("copy = greenOut;", "copy = redOut;"),
            ("copy = greenOut;", "copy = getColor();"),
            (
                "copy = greenOut;",
                "red = (u32) (packedOther & 0xF800) >> 8;",
            ),
            ("copy = greenOut;", "use(&redOut);"),
            ("red = (u32)", "if (ready)\nred = (u32)"),
            ("blue = (packed &", "blue = (packedOther &"),
        ] {
            assert!(
                proposals(&SOURCE.replace(from, to)).is_empty(),
                "{from} => {to}"
            );
        }
    }
}
