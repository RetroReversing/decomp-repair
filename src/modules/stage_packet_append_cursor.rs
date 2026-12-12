//! Stage a backward packet cursor before writing and publishing the captured packet.
use super::compiler_phase_repairs::fresh;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_packet_append_cursor";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 123,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "[0].w0") || !contains(source, "[0].w1") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    if body.contains(&'#')
        || re(r"\b(?:asm|__asm|__asm__|setjmp|sigsetjmp|typedef)\b")
            .search(body, 0)
            .is_some()
    {
        return vec![];
    }
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    if contains(&context, "##") {
        return vec![];
    }
    let site = re_m(&format!(
        concat!(
            r"^([ \t]*)\(\(({id}) \*\)({id})\)\[0\]\.w0 = ([^;{{}}\r\n]+);\r?\n",
            r"(?:[ \t]*({id}) = ([^;{{}}\r\n]+);\r?\n)?",
            r"[ \t]*\(\(\2 \*\)\3\)\[0\]\.w1 = ([^;{{}}\r\n]+);\r?\n",
            r"[ \t]*({id}) = \3;\r?\n",
            r"[ \t]*({id}) = ([^;{{}}\r\n]+);\r?\n",
            r"[ \t]*({id})\[({id})\]\.packet = \3 - 8;"
        ),
        id = IDENT,
    ));
    let packet = fresh(source, header, "appendPacket");
    let u32_is_word = scalar(&cs("u32"), &context, Some(&cs("mips")), &[]) == Some((32, false));
    let directives = re_m(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*"
    ));
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let mut edits: Vec<Edit> = vec![];
    let mut delayed: Vec<Edit> = vec![];
    for matched in finditer(&site, clean, part.opening + 1, part.end) {
        let field = |n: usize| {
            if matched[2 * n].is_some() {
                text(group(source, &matched, n))
            } else {
                String::new()
            }
        };
        let indent = field(1);
        let kind = field(2);
        let cursor = field(3);
        let publication = field(8);
        let count = field(9);
        let bucket = field(11);
        let slot = field(12);
        let kind_decl = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*(?:u32|unsigned\s+int)\s+w0\s*(?:,\s*|;\s*(?:u32|unsigned\s+int)\s+)w1\s*;\s*\}}\s*{kind}\s*;"
        ));
        let cursor_decl = re_m(&format!(r"^[ \t]*void\s*\*\s*{cursor}\s*;"));
        let publication_decl = re_m(&format!(
            r"^[ \t]*extern\s+(?:void|{kind})\s*\*\s*{publication}\s*;"
        ));
        let address = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{cursor}\b"));
        let cursor_name = re(&format!(r"\b{cursor}\b"));
        let cursor_chars = cs(&cursor);
        let (start, finish) = span(&matched, 0);
        let fragment = &clean[start..finish];
        if cursor == publication
            || cursor == count
            || cursor == bucket
            || cursor == slot
            || cursor == field(5)
            || finditer(&kind_decl, &context, 0, context.len())
                .iter()
                .filter(|declaration| {
                    u32_is_word || !contains(group(&context, declaration, 0), "u32")
                })
                .count()
                != 1
            || publication_decl.find_all(&context).len() != 1
            || cursor_decl.find_all(body).len() != 1
            || declarators(body, &cursor_chars).len() != 1
            || complex_declarator(body, &cursor_chars)
            || address.search(body, 0).is_some()
            || !clean[..start]
                .iter()
                .rev()
                .find(|ch| !ch.is_whitespace())
                .is_some_and(|ch| matches!(ch, '{' | '}' | ';'))
            || [4, 6, 7, 10].into_iter().any(|n| {
                matched[2 * n].is_some() && call.search(group(clean, &matched, n), 0).is_some()
            })
            || cursor_name.find_all(fragment).len() != 4
            || finditer(&directives, &context, 0, context.len())
                .iter()
                .any(|definition| {
                    let macro_name = text(group(&context, definition, 1));
                    let use_macro = re(&format!(r"\b{macro_name}\b"));
                    use_macro.search(fragment, 0).is_some()
                        || (cursor_name
                            .search(group(&context, definition, 0), 0)
                            .is_some()
                            && use_macro.search(body, 0).is_some())
                })
        {
            continue;
        }
        // The bucket gets the advanced cursor; the surrounding code still sees the incoming value.
        let inner = if indent.is_empty() {
            String::new()
        } else {
            format!("{indent}    ")
        };
        let capture = format!("{indent}{{\n{inner}{kind} *{packet} = ({kind} *){cursor};\n");
        let advance = format!("{inner}{cursor} = {packet} - 1;\n");
        let mut publish = format!("{inner}{packet}->w0 = {};\n", field(4));
        if !field(5).is_empty() {
            publish.push_str(&format!("{inner}{} = {};\n", field(5), field(6)));
        }
        publish.push_str(&format!(
            "{inner}{packet}->w1 = {};\n{inner}{publication} = {packet};\n",
            field(7),
        ));
        let finish_packet = format!(
            "{inner}{count} = {};\n{inner}{bucket}[{slot}].packet = {cursor};\n\
             {inner}{cursor} = {packet};\n{indent}}}",
            field(10),
        );
        edits.push((
            start,
            finish,
            cs(&format!("{capture}{advance}{publish}{finish_packet}")),
        ));
        delayed.push((
            start,
            finish,
            cs(&format!("{capture}{publish}{advance}{finish_packet}")),
        ));
    }
    if edits.is_empty() {
        return vec![];
    }
    let mut children = vec![(cs(FAMILY), edit(source, &edits))];
    if edits.len() > 1 {
        children.extend(
            edits
                .iter()
                .take(12)
                .map(|one| (cs(FAMILY), edit(source, std::slice::from_ref(one)))),
        );
    }
    children.push((cs(FAMILY), edit(source, &delayed)));
    if delayed.len() > 1 {
        children.extend(
            delayed
                .iter()
                .take(4)
                .map(|one| (cs(FAMILY), edit(source, std::slice::from_ref(one)))),
        );
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "stage_packet_append_cursor.variants" {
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

    const BODY: &str = "typedef unsigned int u32;
typedef struct { u32 w0, w1; } Command;
typedef struct { void *packet; } Bucket;
extern void *published;
extern Bucket buckets[];
void emit(void) {
void *cursor;
int selected;
cursor = incoming;
((Command *)cursor)[0].w0 = opcode;
selected = selector;
((Command *)cursor)[0].w1 = (u32)vertices;
published = cursor;
count = nextCount;
buckets[selected].packet = cursor - 8;
observed = cursor;
}";

    fn children(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("emit"), &cs(header))
    }

    #[test]
    fn stages_backward_cursor_and_preserves_store_order_and_the_following_value() {
        let result = children(BODY, "");
        assert_eq!(result.len(), 2);
        assert!(text(&result[0].1).contains(concat!(
            "Command *appendPacket = (Command *)cursor;\n",
            "cursor = appendPacket - 1;\n",
            "appendPacket->w0 = opcode;\n",
            "selected = selector;\n",
            "appendPacket->w1 = (u32)vertices;\n",
            "published = appendPacket;\n",
            "count = nextCount;\n",
            "buckets[selected].packet = cursor;\n",
            "cursor = appendPacket;\n}\nobserved = cursor;",
        )));
        assert!(text(&result[1].1).contains(concat!(
            "appendPacket->w0 = opcode;\n",
            "selected = selector;\n",
            "appendPacket->w1 = (u32)vertices;\n",
            "published = appendPacket;\n",
            "cursor = appendPacket - 1;\n",
            "count = nextCount;\n",
            "buckets[selected].packet = cursor;\n",
            "cursor = appendPacket;\n}\nobserved = cursor;",
        )));
        let without_selector = BODY.replace("selected = selector;\n", "");
        assert_eq!(children(&without_selector, "").len(), 2);
    }

    #[test]
    fn protects_escaped_shadowed_or_observed_cursors_and_macro_stores() {
        for source in [
            BODY.replace(
                "cursor = incoming;",
                "cursor = incoming;\ninspect(&cursor);",
            ),
            BODY.replace(
                "cursor = incoming;",
                "cursor = incoming;\n{ void *cursor = incoming; }",
            ),
            BODY.replace("= opcode;", "= (u32)cursor;"),
            BODY.replace("= opcode;", "= makeOpcode();"),
            BODY.replace(
                "((Command *)cursor)[0].w0",
                "if (enabled)\n((Command *)cursor)[0].w0",
            ),
            BODY.replace("void *cursor;", "void *volatile cursor;"),
            BODY.replace("cursor - 8;", "cursor - 4;"),
            BODY.replace("u32 w0, w1;", "u16 w0, w1;"),
            BODY.replace("unsigned int u32", "unsigned short u32"),
        ] {
            assert!(children(&source, "").is_empty(), "{source}");
        }
        assert!(children(BODY, "#define opcode (u32)cursor").is_empty());
        let escaped = BODY.replace(
            "cursor = incoming;",
            "cursor = incoming;\ninspect(CURSOR_ADDRESS);",
        );
        assert!(children(
            &escaped,
            concat!("#define CURSOR_ADDRESS \\", "\n (&cursor)")
        )
        .is_empty());
    }
}
