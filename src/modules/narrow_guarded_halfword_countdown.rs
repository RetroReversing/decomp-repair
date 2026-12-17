//! Change the countdown comparison after a guarded signed-halfword load.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::loop_storage_shapes::fresh;
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{close, contains, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "narrow_guarded_halfword_countdown";
const WHILE: &str = "narrow_guarded_halfword_while";
const WORD: &str = "widen_guarded_countdown_test";
const SIGNED_WHILE: &str = "widen_signed_halfword_while_countdown";
const SPLIT: &str = "split_guard_from_word_countdown";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, WHILE, WORD, SPLIT, SIGNED_WHILE],
    needs: &["source", "name", "header"],
    order: 130,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "M2C_FIELD")
        || !(contains(source, " - 1;") || contains(source, " -= 1;")) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let context = [&clean[..part.opening], &['\n'], &super::csource::blank(header)].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b").search(&context, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s8|s16|s32|u32)\s*;")
            .search(&context, 0).is_some()
        || [("s8", (8, true)), ("s16", (16, true)), ("s32", (32, true)), ("u32", (32, false))]
            .into_iter().any(|(name, layout)| scalar(&cs(name), &context, Some(&arch), &[]) != Some(layout))
    {
        return vec![];
    }
    let define = re_m(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*"
    ));
    let definitions = define.find_all(&context);
    let fields: Vec<_> = definitions.iter().filter(|m| group(&context, m, 1) == cs("M2C_FIELD")).collect();
    let hidden_transfer = re(r"\b(?:continue|goto|case|default|asm|__asm|__asm__)\b");
    if fields.len() != 1
        || group(&context, fields[0], 0) != cs(FIELD)
        || definitions.iter().any(|m| hidden_transfer.search(group(&context, m, 0), 0).is_some())
    {
        return vec![];
    }

    let head = re_m(&format!(concat!(
        r"^([ \t]*)({id}) = \(u32\)\((M2C_FIELD\({id}, s16 \*, (?:[0-9]+|0x[0-9A-Fa-f]+)\))\);\r?\n",
        r"(?:[ \t]*{id}[ \t]+(?:\+=|=)[ \t]+[^;{{}}\r\n]+;\r?\n){{0,6}}?",
        r"[ \t]*if \((\2) > 0\) \{{\r?\n[ \t]*do \{{"
    ), id = IDENT));
    let setup = format!(r"(?:[ \t]*{IDENT}[ \t]+(?:\+=|=)[ \t]+[^;{{}}\r\n]+;\r?\n){{0,6}}?");
    let copied_head = re_m(&format!(concat!(
        r"^[ \t]*({id}) = M2C_FIELD\({id}, s16 \*, (?:[0-9]+|0x[0-9A-Fa-f]+)\);\r?\n",
        r"{setup}[ \t]*({id}) = \(u32\) \1;\r?\n{setup}",
        r"[ \t]*if \(\1 > 0\) \{{\r?\n{setup}[ \t]*do \{{"
    ), id = IDENT, setup = setup));
    let plain_head = re_m(&format!(concat!(
        r"^[ \t]*({id}) = M2C_FIELD\({id}, s16 \*, (?:[0-9]+|0x[0-9A-Fa-f]+)\);\r?\n",
        r"{setup}(([ \t]*)if \(\1 > 0\) \{{\r?\n[ \t]*do \{{)"
    ), id = IDENT, setup = setup));
    let guard_close = re(r"\r?\n[ \t]*\}");
    let alternative = re(r"\s*else\b");
    let direct_step = re_m(&format!(r"^([ \t]*){IDENT} = {IDENT} - 1;\r?\n[ \t]*{IDENT} = {IDENT};"));
    let transfer = re(r"\b(?:continue|case|default|asm|__asm|__asm__)\b");
    let label = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:"));
    let body = part.body();
    if re(r"\bgoto\s*\*|&&\s*[A-Za-z_]\w*\s*[,;]")
        .search(body, 0).is_some()
    {
        return vec![];
    }
    let base = part.opening + 1;
    let mut out = Vec::new();
    let mut widened = Vec::new();
    let body_directives = re_m(r"^[ \t]*#").search(body, 0).is_some();
    let has_external_entry = |open, end| {
        let loop_body = &clean[open + 1..end];
        label.find_all(loop_body).iter().any(|hit| {
            let target: String = group(loop_body, hit, 1).iter().collect();
            let jump = re(&format!(r"\bgoto\s+{target}\s*;"));
            let name = re(&format!(r"\b{target}\b"));
            jump.search(loop_body, 0).is_none()
                || name.search(&clean[part.opening + 1..open], 0).is_some()
                || name.search(&clean[end..part.end], 0).is_some()
                || definitions.iter().any(|def| name.search(group(&context, def, 0), 0).is_some())
        })
    };
    let entries = head.find_all(body).into_iter().map(|entry| (entry, false, false))
        .chain(copied_head.find_all(body).into_iter().map(|entry| (entry, true, false)))
        .chain(plain_head.find_all(body).into_iter().map(|entry| (entry, false, true)));
    for (entry, copied, while_form) in entries {
        let (start, open_end) = span(&entry, 0);
        let start = base + start;
        let open = base + open_end - 1;
        let loaded = group(body, &entry, if copied || while_form { 1 } else { 2 });
        let counter = if copied { group(body, &entry, 2) } else { loaded };
        let count_name: String = counter.iter().collect();
        let loaded_name: String = loaded.iter().collect();
        let count_word = re(&format!(r"\b{count_name}\b"));
        let loaded_word = re(&format!(r"\b{loaded_name}\b"));
        let Some(end) = close(clean, open, '{', '}') else { continue };
        let after_init = clean[start..open].iter().position(|&c| c == '\n').map(|i| start + i + 1);
        let Some(after_init) = after_init else { continue };
        if !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || count_word.find_all(&clean[after_init..open]).len() != 1
            || (copied && (loaded == counter
                || loaded_word.find_all(&clean[after_init..open]).len() != 2
                || declared(&part, loaded, start, header) != Some((cs("s32"), vec![]))))
        {
            continue;
        }
        let tail = re_m(&format!(concat!(
            r"^[ \t]*({id}) = {count} - 1;\r?\n",
            r"(?:[ \t]*{id} \+= (?:[0-9]+|0x[0-9A-Fa-f]+);\r?\n)?",
            r"[ \t]*{count} = \1;\r?\n[ \t]*\}} while \(((?:\(s16\) )?)\1 > 0\);"
        ), id = IDENT, count = count_name));
        let region = &clean[open + 1..part.end];
        let Some(step) = tail.search(region, 0) else { continue };
        let (tail_start, tail_end) = span(&step, 0);
        let (test_start, test_end) = span(&step, 2);
        let narrow_test = test_end > test_start;
        let tail_start = open + 1 + tail_start;
        let tail_end = open + 1 + tail_end;
        let test_start = open + 1 + test_start;
        let test_end = open + 1 + test_end;
        if test_start <= end || tail_start >= end || tail_end >= part.end
            || clean[tail_start..test_start].iter().position(|&token| token == '}')
                .map(|offset| tail_start + offset + 1) != Some(end)
            || transfer.search(&clean[open + 1..end], 0).is_some()
            || count_word.search(&clean[open + 1..tail_start], 0).is_some()
            || count_word.find_all(&clean[tail_start..tail_end]).len() != 2
            || clean[tail_start..tail_end] != source[tail_start..tail_end]
        {
            continue;
        }
        if has_external_entry(open, end) {
            continue;
        }
        // The entry guard bounds the count to 1..32767. Each back edge reaches this one decrement.
        let temporary = group(region, &step, 1);
        let temporary_name: String = temporary.iter().collect();
        let temporary_word = re(&format!(r"\b{temporary_name}\b"));
        if temporary == counter
            || temporary_word.find_all(&clean[tail_start..tail_end]).len() != 3
            || temporary_word.search(&clean[open + 1..tail_start], 0).is_some()
            || [loaded, counter, temporary].iter().any(|value| address_taken(body, value))
            || declared(&part, counter, start, header) != Some((cs("s32"), vec![]))
            || declared(&part, temporary, tail_start, header) != Some((cs("s32"), vec![]))
            || definitions.iter().any(|m| {
                let text = group(&context, m, 0);
                count_word.search(text, 0).is_some()
                    || loaded_word.search(text, 0).is_some()
                    || temporary_word.search(text, 0).is_some()
                    || group(&context, m, 1) == cs("s16")
            })
        {
            continue;
        }
        if narrow_test {
            if while_form || body_directives || widened.len() >= 16 {
                continue;
            }
            let widen = (test_start, test_end, vec![]);
            widened.push((cs(WORD), edit(source, std::slice::from_ref(&widen))));
            if copied {
                continue;
            }
            let Some(block) = super::c_scan::enclosing_block(clean, start as isize, part.opening as isize)
                .and_then(|offset| usize::try_from(offset).ok()) else { continue };
            if block == part.opening || source[start..open] != clean[start..open] {
                continue;
            }
            let brace_line = re(r"^[ \t]*\r?\n");
            let Some(line_end) = brace_line.match_at(&clean[block + 1..start], 0)
                .and_then(|matched| matched[1]) else {
                continue;
            };
            let insert = block + 1 + line_end;
            let indent: String = group(body, &entry, 1).iter().collect();
            let expression: String = group(body, &entry, 3).iter().collect();
            let (guard_start, guard_end) = span(&entry, 4);
            let guard_start = base + guard_start;
            let guard_end = base + guard_end;
            let newline = if clean[after_init - 2] == '\r' { "\r\n" } else { "\n" };
            let seed: String = fresh(source, &context, &cs("faceLoopSeed")).into_iter().collect();
            let init = format!("{indent}{seed} = {expression};{newline}{indent}{count_name} = (u32){seed};{newline}");
            widened.push((cs(SPLIT), edit(source, &[
                (insert, insert, cs(&format!("{indent}s32 {seed};{newline}"))),
                (start, after_init, cs(&init)),
                (guard_start, guard_end, cs(&seed)),
                widen,
            ])));
        } else if out.len() >= 12 {
            continue;
        } else if while_form {
            let (head_start, head_end) = span(&entry, 2);
            let head_start = base + head_start;
            let head_end = base + head_end;
            let step_source = &clean[tail_start..tail_end];
            let Some(step_indent) = direct_step.match_at(step_source, 0) else { continue };
            let Some(guard_end) = guard_close.match_at(clean, tail_end)
                .and_then(|hit| hit[1]) else { continue };
            if alternative.match_at(clean, guard_end).is_some()
                || temporary_word.find_all(body).len() != 4
                || clean[head_start..head_end] != source[head_start..head_end]
            {
                continue;
            }
            let mut head = group(body, &entry, 3).to_vec();
            head.extend(cs(&format!("while ((s16) {count_name} > 0) {{")));
            let mut decrement = group(step_source, &step_indent, 1).to_vec();
            decrement.extend(cs(&format!("{count_name} -= 1;")));
            out.push((cs(WHILE), edit(source, &[
                (head_start, head_end, head),
                (tail_start, tail_end, decrement),
            ])));
        } else {
            out.push((cs(FAMILY), edit(source, &[(test_start, test_start, cs("(s16) "))])));
        }
    }
    if !body_directives {
        let bounded_while = re_m(&format!(concat!(
            r"^[ \t]*({id}) = M2C_FIELD\({id}, s16 \*, (?:[0-9]+|0x[0-9A-Fa-f]+)\);\r?\n",
            r"{setup}[ \t]*while \(((?:\(s16\))) \1 > 0\) \{{"
        ), id = IDENT, setup = setup));
        for entry in bounded_while.find_all(body).iter().take(16) {
            let (from, end_of_header) = span(entry, 0);
            let start = base + from;
            let open = base + end_of_header - 1;
            let Some(end) = close(clean, open, '{', '}') else { continue };
            let counter = group(body, entry, 1);
            let count_name: String = counter.iter().collect();
            let count = re(&format!(r"\b{count_name}\b"));
            let step = re_m(&format!(r"^[ \t]*{count_name} -= 1;\r?\n[ \t]*\Z"));
            let loop_body = &clean[open + 1..end - 1];
            if !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || source[start..end] != clean[start..end]
                || count.find_all(&clean[start..open]).len() != 2
                || count.find_all(loop_body).len() != 1
                || step.search(loop_body, 0).is_none()
                || transfer.search(loop_body, 0).is_some()
                || has_external_entry(open, end)
                || declared(&part, counter, start, header) != Some((cs("s32"), vec![]))
                || address_taken(body, counter)
                || super::integer_repair_support::macro_argument_mentions(&context, body, &count)
                || definitions.iter().any(|m| {
                    let text = group(&context, m, 0);
                    count.search(text, 0).is_some()
                        || group(&context, m, 1) == cs("s32")
                })
            {
                continue;
            }
            // The entry test admits 1..32767. No iteration changes the count
            // except to subtract one before testing again.
            let (lo, hi) = span(entry, 2);
            widened.push((cs(SIGNED_WHILE), edit(source, &[(base + lo, base + hi, cs("(s32)"))])));
        }
    }
    out.extend(widened);
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else { return None };
    if method != "narrow_guarded_halfword_countdown.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, code)| tuple(&[s(family), s(code)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TYPES: &str = "typedef signed char s8; typedef short s16; typedef int s32; typedef unsigned int u32;";
    const SAMPLE: &str = concat!(
        "void f(s8 *cursor) {\ns32 remaining;\ns32 next;\n",
        "remaining = (u32)(M2C_FIELD(cursor, s16 *, 2));\n",
        "cursor += 4;\nif (remaining > 0) {\ndo {\nread(cursor);\n",
        "cursor += 16;\nnext = remaining - 1;\nremaining = next;\n",
        "} while (next > 0);\n}\n}\n",
    );

    fn proposals(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(&format!("{TYPES}\n{FIELD}")))
    }

    #[test]
    fn widens_a_signed_halfword_count_with_a_single_decrement() {
        let source = concat!(
            "void f(s8 *cursor) {\ns32 remaining;\n",
            "remaining = M2C_FIELD(cursor, s16 *, 2);\ncursor += 4;\n",
            "while ((s16) remaining > 0) {\nread(cursor);\ncursor += 12;\n",
            "remaining -= 1;\n}\n}\n"
        );
        assert_eq!(proposals(source), [(cs(SIGNED_WHILE), cs(&source.replace(
            "while ((s16) remaining", "while ((s32) remaining",
        )))]);
        for invalid in [
            source.replace("s32 remaining;", "u32 remaining;"),
            source.replace("s16 *, 2", "u16 *, 2"),
            source.replace("read(cursor);", "remaining = 0x10000;"),
            source.replace("read(cursor);", "read(&remaining);"),
            source.replace("cursor += 4;", "goto update;\ncursor += 4;")
                .replace("remaining -= 1;", "update:\nremaining -= 1;"),
        ] {
            assert!(proposals(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn narrows_only_the_test_of_the_bounded_decrement() {
        let output = proposals(SAMPLE);
        assert_eq!(output, vec![(cs(FAMILY), cs(&SAMPLE.replace("while (next", "while ((s16) next")))]);
    }

    #[test]
    fn allows_an_internal_jump_and_rejects_entry_from_outside() {
        let inner = SAMPLE.replace("read(cursor);", "if (ready()) { goto update; }\nread(cursor);\nupdate:");
        assert_eq!(proposals(&inner).len(), 1);
        let outside = inner.replace("cursor += 4;", "if (ready()) { goto update; }\ncursor += 4;");
        assert!(proposals(&outside).is_empty());
    }

    #[test]
    fn narrows_a_count_copied_from_the_guarded_signed_halfword() {
        let source = SAMPLE
            .replace("s32 remaining;", "s32 loaded;\ns32 remaining;")
            .replace("remaining = (u32)(M2C_FIELD(cursor, s16 *, 2));",
                "loaded = M2C_FIELD(cursor, s16 *, 2);")
            .replace("if (remaining > 0) {", "remaining = (u32) loaded;\nif (loaded > 0) {\ncursor += 2;");
        assert_eq!(proposals(&source),
            vec![(cs(FAMILY), cs(&source.replace("while (next", "while ((s16) next")))]);
        for modified in [
            source.replace("if (loaded > 0)", "if (remaining > 0)"),
            source.replace("remaining = (u32) loaded;", "remaining = (u32) loaded;\nloaded = 1;"),
            source.replace("cursor += 2;", "remaining = 0x10000;"),
            source.replace("cursor += 2;", "read(&loaded);"),
        ] {
            assert!(proposals(&modified).is_empty(), "{modified}");
        }
    }

    #[test]
    fn rewrites_the_plain_signed_load_as_a_bounded_while() {
        let plain = SAMPLE.replace("(u32)(M2C_FIELD(cursor, s16 *, 2))", "M2C_FIELD(cursor, s16 *, 2)");
        let expected = plain.replace("if (remaining > 0) {\ndo {", "while ((s16) remaining > 0) {")
            .replace("next = remaining - 1;\nremaining = next;\n} while (next > 0);", "remaining -= 1;");
        assert_eq!(proposals(&plain), vec![(cs(WHILE), cs(&expected))]);
        for modified in [
            plain.replace("} while (next > 0);", "} while (next > 0);\nread(cursor);"),
            plain.replace("} while (next > 0);\n}\n}", "} while (next > 0);\n}\nread(next);\n}"),
            plain.replace("} while (next > 0);\n}", "} while (next > 0);\n} else { read(cursor); }"),
            plain.replace("remaining = next;", "cursor += 16;\nremaining = next;"),
            plain.replace("do {", "read(cursor);\ndo {"),
        ] {
            assert!(proposals(&modified).is_empty(), "{modified}");
        }
    }

    #[test]
    fn widens_the_test_and_can_capture_the_signed_guard_separately() {
        let word = SAMPLE.replace("\nremaining = (u32)", "\n{\nremaining = (u32)")
            .replace("while (next > 0);", "while (next > 0);\n}");
        let narrow = word.replace("while (next", "while ((s16) next");
        let split = word.replace("{\nremaining = (u32)(M2C_FIELD(cursor, s16 *, 2));",
            "{\ns32 faceLoopSeed;\nfaceLoopSeed = M2C_FIELD(cursor, s16 *, 2);\nremaining = (u32)faceLoopSeed;")
            .replace("if (remaining > 0)", "if (faceLoopSeed > 0)");
        assert_eq!(proposals(&narrow), vec![(cs(WORD), cs(&word)), (cs(SPLIT), cs(&split))]);
        assert!(proposals(&narrow.replace("read(cursor);", "remaining += 12;")).is_empty());
    }

    #[test]
    fn rejects_a_macro_that_hides_a_back_edge() {
        let source = SAMPLE.replace("read(cursor);", "CHECK();");
        let header = format!("{TYPES}\n{FIELD}\n#define CHECK() continue");
        assert!(variants(&cs(&source), &cs("f"), &cs(&header)).is_empty());
    }

    #[test]
    fn requires_a_signed_halfword_and_a_single_guarded_back_edge() {
        for source in [
            SAMPLE.replace("s16 *", "u16 *"),
            SAMPLE.replace("remaining > 0", "remaining >= 0"),
            SAMPLE.replace("read(cursor);", "if (ready()) { continue; }"),
            SAMPLE.replace("read(cursor);", "ready: read(cursor);"),
            SAMPLE.replace("read(cursor);", "remaining += 12;"),
            SAMPLE.replace("read(cursor);", "read(&next);"),
            SAMPLE.replace("cursor += 4;", "remaining += 0x10000;"),
        ] {
            assert!(proposals(&source).is_empty(), "{source}");
        }
    }
}
