//! A typed display-list cursor advanced by one packet after capture can use a post-increment.
//! SN GCC 2.7.2 then keeps separate quantities for the captured packet and the advance.

use super::csource::{blank, find};
use super::integer_repair_support::{address_taken, edit, view_with_defines, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "typed_command_post_increment",
    families: &["typed_command_post_increment"],
    needs: &["source", "name", "header"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

type Child = (Vec<char>, Vec<char>);

fn safe_macro(context: &[char], cursor: &str, packet: &str) -> bool {
    let definition = re_m(&format!(
        r"^[ \t]*#\s*(?:define|undef)[ \t]+(?:{cursor}|{packet})\b[^\n]*"
    ));
    let alias = re(&format!(
        r"^\s*#\s*define[ \t]+{cursor}[ \t]+\(\s*\*\s*\(\s*Gfx\s*\*\s*volatile\s*\*\s*\)\s*&\s*{cursor}\s*\)\s*\Z"
    ));
    definition
        .find_all(context)
        .iter()
        .all(|m| alias.match_at(group(context, m, 0), 0).is_some())
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<Child> {
    let Some((part, _)) = view_with_defines(source, name) else {
        return vec![];
    };
    let Some((function_start, _)) = find(source, name) else {
        return vec![];
    };
    let Some((function_start, _)) = find(source, name) else {
        return vec![];
    };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let context = blank(&context);
    let site = re_m(&format!(
        r"^([ \t]+)({IDENT})\s*=\s*({IDENT})\s*;\s*\3\s*=\s*\(\s*Gfx\s*\*\s*\)\s*\2\s*\+\s*1\s*;"
    ));
    let clean = &part.clean;
    let text = |chars: &[char]| chars.iter().collect::<String>();
    let mut children = Vec::new();
    for hit in finditer(&site, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        if clean[start..end] != source[start..end]
            || !matches!(
                clean[..start].iter().rev().find(|c| !c.is_whitespace()),
                Some(';' | '{' | '}')
            )
        {
            continue;
        }
        let (indent, packet, cursor) = (
            text(group(clean, &hit, 1)),
            text(group(clean, &hit, 2)),
            text(group(clean, &hit, 3)),
        );
        if packet == cursor || !safe_macro(&context, &cursor, &packet) {
            continue;
        }
        let global_cursor = re_m(&format!(r"^[ \t]*extern[ \t]+Gfx\s*\*\s*{cursor}\s*;"));
        let local_packet = re_m(&format!(r"^[ \t]*s32\s*\*\s*{packet}\s*;"));
        let declaration_like = |name: &str| {
            re(&format!(
                r"\b{IDENT}(?:\s+|\s*\*+\s*){name}\s*(?:;|=|,|\[|\))"
            ))
        };
        let body = &clean[part.opening..part.end];
        let signature = &clean[function_start..part.opening];
        if global_cursor.search(&context, 0).is_none()
            || finditer(&local_packet, clean, part.opening + 1, start).len() != 1
            || declaration_like(&cursor).search(body, 0).is_some()
            || re(&format!(r"\b{cursor}\b")).search(signature, 0).is_some()
            || declaration_like(&packet).find_all(body).len() != 1
            || address_taken(body, &cs(&packet))
        {
            continue;
        }
        let replacement = cs(&format!("{indent}{packet} = (s32 *){cursor}++;"));
        children.push((
            cs(REPAIR_META.module),
            edit(source, &[(start, end, replacement)]),
        ));
        if children.len() == 8 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "typed_command_post_increment.variants" => {
            let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
            Some(list(&children, |(family, child)| {
                tuple(&[s(family), s(child)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern Gfx *cursor;
void draw(void) {
    s32 *packet;
#define cursor (*(Gfx *volatile *)&cursor)
    packet = cursor;
    cursor = (Gfx *)packet + 1;
    packet[0] = 0xF3000000;
    packet[1] = width();
}";

    fn run(s: &str) -> Vec<String> {
        variants(&cs(s), &cs("draw"), &[])
            .into_iter()
            .map(|(_, c)| c.into_iter().collect())
            .collect()
    }

    #[test]
    fn accepts_the_canonical_volatile_cursor_alias() {
        let out = run(SOURCE);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("packet = (s32 *)cursor++;"));
        assert!(out[0].contains("packet[1] = width();"));
    }

    #[test]
    fn skips_cursor_macros_with_side_effects_and_unknown_pointee_types() {
        assert!(run(&SOURCE.replace("(*(Gfx *volatile *)&cursor)", "bank[next++]")).is_empty());
        assert!(run(&SOURCE.replace("extern Gfx *cursor;", "extern u8 *cursor;")).is_empty());
        assert!(run(&SOURCE.replace("draw(void)", "draw(void *cursor)")).is_empty());
    }
}
