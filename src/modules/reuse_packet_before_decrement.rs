//! Publish the captured pre-decrement pointer after writing a two-word packet.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "reuse_packet_before_decrement";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 122,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->w0") || !contains(source, "->w1") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let packet = re_m(&format!(concat!(
        r"^([ \t]*)\{{[ \t]*\r?\n",
        r"([ \t]*)({id})[ \t]*\*[ \t]*({id}) = \(\3 \*\)({id});\r?\n",
        r"[ \t]*\5 = \(\3 \*\)\5 - 1;\r?\n",
        r"([ \t]*\4->w0 = [^;{{}}\n]+;\r?\n[ \t]*\4->w1 = [^;{{}}\n]+;)\r?\n",
        r"[ \t]*\}}\r?\n[ \t]*({id}) = \(\3 \*\)\5 \+ 1;"
    ), id = IDENT));
    let mut edits: Vec<Edit> = vec![];
    for matched in finditer(&packet, clean, part.opening + 1, part.end) {
        let indent = text(group(clean, &matched, 1));
        let inner = text(group(clean, &matched, 2));
        let kind = text(group(clean, &matched, 3));
        let old = text(group(clean, &matched, 4));
        let cursor = text(group(clean, &matched, 5));
        let stores = text(group(source, &matched, 6));
        let published = text(group(clean, &matched, 7));
        let type_decl = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*(?:u32|unsigned\s+int)\s+w0\s*(?:,\s*|;\s*(?:u32|unsigned\s+int)\s+)w1\s*;\s*\}}\s*{kind}\s*;"
        ));
        let cursor_decl = re_m(&format!(r"^[ \t]*(?:void|{kind})\s*\*\s*{cursor}\s*;"));
        let publish_decl = re_m(&format!(r"^[ \t]*extern\s+(?:void|{kind})\s*\*\s*{published}\s*;"));
        let address = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{cursor}\b"));
        let macros = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+(?:{old}|{cursor}|{published}|{kind}|w0|w1)\b"));
        if old == cursor || published == cursor || published == old
            || type_decl.find_all(&context).len() != 1
            || publish_decl.find_all(&context).len() != 1
            || cursor_decl.find_all(part.body()).len() != 1
            || address.search(part.body(), 0).is_some()
            || macros.search(&context, 0).is_some()
        {
            continue;
        }
        let (start, finish) = span(&matched, 0);
        edits.push((start, finish, cs(&format!(
            "{indent}{{\n{inner}{kind} *{old} = ({kind} *){cursor};\n\
             {inner}{cursor} = {old} - 1;\n{stores}\n{inner}{published} = {old};\n{indent}}}"
        ))));
    }
    if edits.is_empty() {
        vec![]
    } else {
        vec![(cs(FAMILY), edit(source, &edits))]
    }
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "reuse_packet_before_decrement.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &text(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "typedef struct { u32 w0, w1; } Packet;
extern void *current;
void emit(void) {
void *cursor;
cursor = tail;
{
Packet *second = (Packet *)cursor;
cursor = (Packet *)cursor - 1;
second->w0 = command;
second->w1 = payload;
}
current = (Packet *)cursor + 1;
save(cursor);
}";

    #[test]
    fn publishes_the_already_captured_packet_after_both_writes() {
        let source = BODY.replace("u32 w0, w1;", "u32 w0; u32 w1;");
        let result = variants(&cs(&source), &cs("emit"), &[]);
        assert_eq!(result.len(), 1);
        let c = text(&result[0].1);
        assert!(c.contains("cursor = second - 1;"));
        assert!(c.contains("second->w1 = payload;\ncurrent = second;\n}"));
    }

    #[test]
    fn leaves_an_address_taken_cursor_alone() {
        let source = BODY.replace("u32 w0, w1;", "u32 w0; u32 w1;")
            .replace("cursor = tail;", "cursor = tail;\nwatch(&cursor);");
        assert!(variants(&cs(&source), &cs("emit"), &[]).is_empty());
    }
}
