//! Stage a backward packet cursor before writing and publishing the captured packet.
use super::compiler_phase_repairs::fresh;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER, NUMBER};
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

fn publish_captured_packet(part: &View, context: &[char]) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    // Recognize a complete append block. Only move its publication across the
    // private cursor step, two typed word stores and an optional scalar copy.
    let site = re_m(&format!(
        concat!(
            r"\{{[ \t]*\r?\n[ \t]*({id}) \*({id}) = \(\1 \*\)({id});\r?\n",
            r"([ \t]*\3 = \2 - 1;\r?\n)?",
            r"[ \t]*\2->w0 = ([^;{{}}\r\n]+);\r?\n",
            r"(?:[ \t]*({id}) = ({id});\r?\n)?",
            r"[ \t]*\2->w1 = \(u32\)\(\(void \*\)[ \t]*({id})\);\r?\n",
            r"([ \t]*({id}) = \2;\r?\n)",
            r"([ \t]*\3 = \2 - 1;\r?\n)?"
        ),
        id = IDENT,
    ));
    let macros = re_m(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*"
    ));
    let word_token = re(&format!(r"{NUMBER}|{IDENT}|<<|>>|[()|&+*\-]|[ \t]+|."));
    let stars = re(&format!(r"\*[ \t]*{NUMBER}(?=[ \t)]|$)"));
    let forbidden = re(r"\+\+|--|&&|\|\||\b(?!u32\b|s32\b)[A-Za-z_]\w*[ \t]*\(");
    let plain = |id: &str, expected: &str, prefix: &[char]| {
        re(&format!(r"(?m)^[ \t]*{expected}[ \t]*{id}[ \t]*;")).find_all(prefix).len() == 1
    };
    let integer = re_m(&format!(r"^[ \t]*({INTEGER})[ \t]+({IDENT})[ \t]*;"));
    let local_integer = |id: &[char]| {
        declarators(body, id).len() == 1
            && !complex_declarator(body, id)
            && finditer(&integer, body, 0, body.len()).iter().any(|m| {
                group(body, m, 2) == id
                    && scalar(group(body, m, 1), context, Some(&cs("mips")), &[]).is_some()
            })
            && re(&format!(r"(?&)\s*(?:\(\s*)*{}\b", text(id))).search(body, 0).is_none()
    };
    let definitions = finditer(&macros, context, 0, context.len());
    let u32_is_word = scalar(&cs("u32"), context, Some(&cs("mips")), &[]) == Some((32, false));
    if !u32_is_word {
        return vec![];
    }
    let mut edits = Vec::new();
    let mut copy_edits = Vec::new();
    let mut direct_edits = Vec::new();
    let mut early_edits = Vec::new();
    for m in finditer(&site, clean, part.opening, part.end) {
        let field = |n| text(group(clean, &m, n));
        let (start, _) = span(&m, 0);
        let kind = field(1);
        let packet = field(2);
        let cursor = field(3);
        let input = field(8);
        let sink = field(10);
        let has_copy = m[12].is_some();
        let step_early = m[8].is_some();
        let step_late = m[22].is_some();
        if step_early == step_late {
            continue;
        }
        let (publish_start, publish_end) = span(&m, 9);
        let (_, end) = span(&m, 0);
        let (previous_start, _) = span(&m, if step_early { 4 } else { 5 });
        let step_start = if step_early {
            previous_start
        } else {
            // The word expression starts after the left side of its store.
            clean[..previous_start].iter().rposition(|&ch| ch == '\n').unwrap() + 1
        };
        let word = group(clean, &m, 5);
        let kind_decl = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*u32\s+w0\s*(?:,\s*|;\s*u32\s+)w1\s*;\s*\}}\s*{kind}\s*;"
        ));
        let closed_ident = |value: &str| re(&format!(r"\b{value}\b"));
        let address = |value: &str| re(&format!(r"(?&)\s*(?:\(\s*)*{value}\b"));
        let packet_decl = cs(&packet);
        let cursor_decl = cs(&cursor);
        if sink == input
            || !plain(&sink, &format!(r"extern\s+(?:void|{kind})\s*\*"), context)
            || !plain(&input, &format!(r"extern\s+(?:void|{IDENT})\s*\*"), context)
            || kind_decl.find_all(context).len() != 1
            || re(&format!(r"\b(?:typedef|volatile|_Atomic)\b[^;{{}}]*\b(?:{kind}|u32|s32)\s*;"))
                .find_all(context).len() > 2
            || declarators(body, &cs(&sink)).len() != 0
            || declarators(body, &cs(&input)).len() != 0
            || complex_declarator(body, &cs(&sink))
            || complex_declarator(body, &cs(&input))
            || declarators(body, &cursor_decl).len() != 1
            || complex_declarator(body, &cursor_decl)
            || address(&cursor).search(body, 0).is_some()
            || !plain(&cursor, &format!(r"(?:void|{kind})\s*\*"), &clean[part.opening..start])
            || address(&packet).search(&clean[start..publish_end], 0).is_some()
            || (has_copy && (!local_integer(group(clean, &m, 6)) || !local_integer(group(clean, &m, 7))))
            || definitions.iter().any(|definition| {
                let token = text(group(context, definition, 1));
                let used = closed_ident(&token);
                let macro_body = group(context, definition, 0);
                used.search(&clean[start..publish_end], 0).is_some()
                    || (used.search(body, 0).is_some()
                        && ([&cursor_decl, &packet_decl].into_iter().any(|id| {
                            closed_ident(&text(id)).search(macro_body, 0).is_some()
                        }) || (has_copy && [6, 7].iter().any(|&n| {
                            closed_ident(&field(n)).search(macro_body, 0).is_some()
                        }))))
            })
            || forbidden.search(word, 0).is_some()
            || word.iter().filter(|c| **c == '*').count() != stars.find_all(word).len()
            || finditer(&word_token, word, 0, word.len()).iter().any(|token| {
                let value = group(word, token, 0);
                let first = value[0];
                if first.is_ascii_alphabetic() || first == '_' {
                    !matches!(text(value).as_str(), "u32" | "s32") && !local_integer(value)
                } else {
                    !(first.is_ascii_digit() || " ()|&+*-\t".contains(first)
                        || matches!(text(value).as_str(), "<<" | ">>"))
                }
            })
        {
            continue;
        }
        let mut reordered = part.source[publish_start..publish_end].to_vec();
        if step_late {
            reordered.extend_from_slice(&part.source[publish_end..end]);
        }
        reordered.extend_from_slice(&part.source[step_start..publish_start]);
        let change = (step_start, end, reordered);
        if has_copy {
            copy_edits.push(change.clone());
        } else {
            direct_edits.push(change.clone());
        }
        if step_early {
            early_edits.push(change.clone());
        }
        edits.push(change);
    }
    let mut sets = vec![
        edits.as_slice(),
        early_edits.as_slice(),
        copy_edits.as_slice(),
        direct_edits.as_slice(),
    ];
    sets.extend(edits.iter().take(12).map(std::slice::from_ref));
    sets.extend(edits.windows(3).take(12));
    sets.extend(early_edits.windows(3).take(12));
    let mut seen = std::collections::BTreeSet::new();
    sets.into_iter()
        .filter(|set| !set.is_empty() && seen.insert(set.iter().map(|one| one.0).collect::<Vec<_>>()))
        .map(|set| (cs(FAMILY), edit(&part.source, set)))
        .collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "[0].w0") && !contains(source, "->w0") {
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
    let mut children = publish_captured_packet(&part, &context);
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
        let address = re(&format!(r"(?&)\s*(?:\(\s*)*{cursor}\b"));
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
        return children;
    }
    children.push((cs(FAMILY), edit(source, &edits)));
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

    const CAPTURED: &str = "typedef unsigned int u32;
typedef signed int s32;
typedef struct { u32 w0, w1; } Command;
extern void *published;
extern void *vertices;
void emit(void) {
    void *cursor;
    int bucket;
    int page;
    int opcode;
    {
        Command *previous = (Command *)cursor;
        cursor = previous - 1;
        previous->w0 = (u32)((s32)((opcode * 0x10) | 0x04000000));
        bucket = page;
        previous->w1 = (u32)((void *)vertices);
        published = previous;
    }
}";

    #[test]
    fn publishes_captured_packet_before_advancing_the_private_cursor() {
        let result = children(CAPTURED, "");
        assert_eq!(result.len(), 1);
        assert!(text(&result[0].1).contains(concat!(
            "Command *previous = (Command *)cursor;\n",
            "        published = previous;\n",
            "        cursor = previous - 1;\n",
            "        previous->w0 = (u32)((s32)((opcode * 0x10) | 0x04000000));\n",
            "        bucket = page;\n",
            "        previous->w1 = (u32)((void *)vertices);",
        )));
        assert_eq!(children(&CAPTURED.replace("        bucket = page;\n", ""), "").len(), 1);
        let late = CAPTURED.replace("        cursor = previous - 1;\n", "")
            .replace("        published = previous;\n", "        published = previous;\n        cursor = previous - 1;\n");
        assert_eq!(children(&late, ""), result);
        let double = CAPTURED.replace("        published = previous;\n", "        published = previous;\n        cursor = previous - 1;\n");
        assert!(children(&double, "").is_empty());
    }

    #[test]
    fn keeps_publication_after_observations_or_unproven_store_shapes() {
        for source in [
            CAPTURED.replace("((void *)vertices)", "((void *)published)"),
            CAPTURED.replace("opcode * 0x10", "makeOpcode()"),
            CAPTURED.replace("opcode * 0x10", "opcode++"),
            CAPTURED.replace("opcode * 0x10", "*opcode"),
            CAPTURED.replace("int opcode;", "volatile int opcode;"),
            CAPTURED.replace("int page;", "volatile int page;"),
            CAPTURED.replace("void *published;", "void *volatile published;"),
            CAPTURED.replace("int page;", "int page;\n    observe(&page);"),
            CAPTURED.replace("void *cursor;", "void *cursor;\n    observe(&cursor);"),
            CAPTURED.replace("u32 w0, w1;", "u32 w0; volatile u32 w1;"),
            CAPTURED.replace("int bucket;", "int bucket;\n    { int bucket; }"),
        ] {
            assert!(children(&source, "").is_empty(), "{source}");
        }
        assert!(children(CAPTURED, "#define vertices published").is_empty());
        assert!(children(CAPTURED, "#define w0 other_word").is_empty());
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
