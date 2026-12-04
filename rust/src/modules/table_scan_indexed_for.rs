//! A guarded `do`/`while` that walks a table of records with a byte cursor, rewritten as the indexed `for` loop over
//! the record's first field that the cursor stood for:
//! `if (count != 0) { p = &table; do { ... f(p) ...; p += 0x18; } while (++i < count); }` becomes
//! `for (; i < count; i++) { ... f(((Entry *)&table)[i].name) ...; }`.
//!
//! m2c writes the strength-reduced cursor GCC made from the index; written that way the cursor is a user variable with
//! its own pseudo, and GCC keeps both it and the index live. Written as `table[i].name`, the loop optimiser makes the
//! same cursor itself (a giv of `i`), and the registers and the loop's entry test follow the original's. A name search
//! in an asset loader (SN64 GCC 2.8.1) went 1300 -> 1240 with it.
//!
//! The record type is the one the table is declared with (`extern Entry table[];`, in the source or the header); it is
//! offered only when that type's size (computed from its fields) is the cursor's step and its first field is an array
//! (the cursor is the record's address). The cursor must be read only as a value in the loop's body and be dead after
//! the loop, and the body may not `continue` (that would skip the step). One-line `#define`s in the function are
//! tolerated: a cursor a macro names is left alone.
use super::integer_repair_support::{defines_mention, view_with_defines};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "table_scan_indexed_for";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty())
}

fn mentions(text: &str, word: &str) -> bool {
    words(text).any(|w| w == word)
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn number(text: &str) -> Option<usize> {
    let t = text.trim_end_matches(['u', 'U']);
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

/// Size and alignment of a scalar field type, `None` for one this does not know.
fn scalar(kind: &str) -> Option<(usize, usize)> {
    if kind.ends_with('*') {
        return Some((4, 4));
    }
    match kind {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => Some((1, 1)),
        "u16" | "s16" | "short" | "unsigned short" => Some((2, 2)),
        "u32" | "s32" | "int" | "unsigned int" | "unsigned" | "f32" | "float" | "long" => Some((4, 4)),
        "u64" | "s64" | "f64" | "double" => Some((8, 8)),
        _ => None,
    }
}

/// `(size, first field's name, whether the first field is an array)` of the struct type `name` declared in `text` as
/// `typedef struct [tag] { ... } name;` or `struct name { ... };`.
fn record(text: &str, name: &str) -> Option<(usize, String, bool)> {
    let mut search = 0;
    while let Some(at) = text[search..].find("struct").map(|a| a + search) {
        search = at + 6;
        let open = at + text[at..].find('{')?;
        let close = open + text[open..].find('}')?;
        let head = &text[at + 6..open];
        let tail = &text[close + 1..];
        let tail_name = tail.trim_start().split(';').next().unwrap_or("").trim();
        let typedef = text[..at].trim_end().ends_with("typedef");
        let named = (typedef && tail_name == name) || (!typedef && head.trim() == name);
        if !named || head.contains(';') || head.contains('}') {
            continue;
        }
        let (mut size, mut align, mut first) = (0usize, 1usize, None);
        for decl in text[open + 1..close].split(';').map(str::trim).filter(|d| !d.is_empty()) {
            let split = decl.find(|c: char| c == ' ' || c == '*')?;
            let mut kind = decl[..split].trim().to_string();
            let mut rest = decl[split..].trim();
            if kind == "unsigned" || kind == "signed" {
                let (more, after) = rest.split_once(' ')?;
                kind = format!("{kind} {more}");
                rest = after.trim();
            }
            for item in rest.split(',').map(str::trim) {
                let pointer = item.starts_with('*');
                let item = item.trim_start_matches('*').trim();
                let (field, count) = match item.split_once('[') {
                    Some((f, n)) => (f.trim(), Some(number(n.trim_end_matches(']').trim())?)),
                    None => (item, None),
                };
                if !is_ident(field) {
                    return None;
                }
                let (s, a) = if pointer { (4, 4) } else { scalar(&kind)? };
                size = size.div_ceil(a) * a + s * count.unwrap_or(1);
                align = align.max(a);
                first.get_or_insert((field.to_string(), count.is_some()));
            }
        }
        let (field, array) = first?;
        return Some((size.div_ceil(align) * align, field, array));
    }
    None
}

/// The record type `table` is declared with: `extern T table[...];` or `T table[...];`.
fn table_type(text: &str, table: &str) -> Option<String> {
    for line in text.lines() {
        let t = line.trim().trim_start_matches("extern ").trim();
        let Some((kind, rest)) = t.split_once(' ') else { continue };
        let rest = rest.trim();
        if is_ident(kind) && rest.starts_with(table) && rest[table.len()..].trim_start().starts_with('[') {
            return Some(kind.to_string());
        }
    }
    None
}

/// `count` of a guard `if (count != 0) {`, `if (count > 0) {` or `if (count) {`.
fn guard(line: &str) -> Option<&str> {
    let inner = line.trim().strip_prefix("if (")?.strip_suffix(") {")?;
    let count = inner.strip_suffix(" != 0").or_else(|| inner.strip_suffix(" > 0")).unwrap_or(inner);
    is_ident(count).then_some(count)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let context: String = header.iter().chain(['\n'].iter()).chain(source.iter()).collect();
    let mut output = Vec::new();
    for k in 0..clean.len().saturating_sub(5) {
        let Some(count) = guard(clean[k]) else { continue };
        // `p = ADDRESS;`
        let Some((cursor, address)) = clean[k + 1].trim().strip_suffix(';').and_then(|t| t.split_once(" = ")) else { continue };
        if !is_ident(cursor) || clean[k + 2].trim() != "do {" || defines_mention(&defines, cursor) {
            continue;
        }
        let address = address.trim();
        let base = indent(clean[k + 2]);
        let Some(close) = (k + 3..clean.len()).find(|&j| indent(clean[j]) <= base && !clean[j].trim().is_empty()) else { continue };
        let Some(index) = clean[close]
            .trim()
            .strip_prefix("} while (++")
            .and_then(|t| t.strip_suffix(&format!(" < {count});")))
        else {
            continue;
        };
        if !is_ident(index) || indent(clean[close]) != base || clean.get(close + 1).map(|l| l.trim()) != Some("}") {
            continue;
        }
        let step_line = clean[close - 1].trim();
        let Some(step) = step_line.strip_prefix(&format!("{cursor} += ")).and_then(|s| s.strip_suffix(';')).and_then(number) else { continue };
        let inner = &clean[k + 3..close - 1];
        let assigned = inner.iter().any(|l| {
            let t = l.trim();
            t.contains("continue;")
                || words(t).next() == Some(cursor) && t[cursor.len()..].trim_start().starts_with(|c| "=+-*/&|^<>".contains(c))
                || t.contains(&format!("&{cursor}"))
                || t.contains(&format!("{cursor}++"))
                || t.contains(&format!("++{cursor}"))
                || t.contains(&format!("{cursor}--"))
                || t.contains(&format!("--{cursor}"))
                || t.contains(&format!("{cursor}["))
                || t.contains(&format!("*{cursor}"))
                || mentions(t, index) && !t.trim_start().starts_with("if") && t.contains(&format!("{index} ="))
        });
        if assigned || !inner.iter().any(|l| mentions(l, cursor)) {
            continue;
        }
        // the cursor is dead after the loop: its next mention assigns it
        let dead = clean[close + 2..].iter().find(|l| mentions(l, cursor)).is_none_or(|l| {
            let t = l.trim();
            t.starts_with(&format!("{cursor} = ")) && !t[cursor.len() + 3..].split(';').next().is_some_and(|r| mentions(r, cursor))
        });
        if !dead {
            continue;
        }
        // the table: the identifier in the address that is declared as an array of records
        let bare = address.trim_start_matches('&');
        let Some((kind, table)) = words(bare).find_map(|w| table_type(&context, w).map(|t| (t, w.to_string()))) else { continue };
        let Some((size, field, array)) = record(&context, &kind) else { continue };
        if size != step || !array || defines_mention(&defines, &table) && !address.contains(&table) {
            continue;
        }
        let reach = if address.starts_with('&') { address.to_string() } else { format!("&{address}") };
        let entry = format!("(({kind} *){reach})[{index}].{field}");
        let shift = base - indent(clean[k]);
        let mut all: Vec<String> = lines[..k].iter().map(|l| l.to_string()).collect();
        all.push(format!("{}for (; {index} < {count}; {index}++) {{", &lines[k][..indent(lines[k])]));
        for (j, line) in lines[k + 3..close - 1].iter().enumerate() {
            let dedent = indent(line).min(shift);
            let mut text = line[dedent..].to_string();
            if mentions(clean[k + 3 + j], cursor) {
                text = replace_word(&text, cursor, &entry);
            }
            all.push(text);
        }
        all.push(lines[k + 1 + close - k].to_string());
        all.extend(lines[close + 2..].iter().map(|l| l.to_string()));
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(all.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        output.push((cs(FAMILY), child));
    }
    output
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    while let Some(at) = rest.find(word) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + word.len()..].chars().next();
        out.push_str(&rest[..at]);
        if before.is_some_and(is_id) || after.is_some_and(is_id) {
            out.push_str(word);
        } else {
            out.push_str(with);
        }
        rest = &rest[at + word.len()..];
    }
    out.push_str(rest);
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_scan_indexed_for.variants" if args.len() == 3 => {
            let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef struct {\n    u8 name[12];\n    u8 width, height, depth, palette;\n    s32 pixels;\n    u8 hasMask, mask;\n    u8 reserved[2];\n} Entry;\nextern Entry sEntries[];\nextern u32 sCount;\n";
    const SOURCE: &str = "s32 f(u8 *arg0) {\n    u8 *p;\n    u32 i;\n    s32 found;\n    found = 0;\n    i = found;\n    if (sCount != 0) {\n        p = &sEntries;\n        do {\n            if (strCompare(p, arg0) == 0) {\n                found = 1;\n                break;\n            }\n            p += 0x18;\n        } while (++i < sCount);\n    }\n    return found;\n}\n";

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(HEADER)).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn walks_the_table_by_index() {
        let out = texts(SOURCE);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    for (; i < sCount; i++) {\n        if (strCompare(((Entry *)&sEntries)[i].name, arg0) == 0) {\n            found = 1;\n            break;\n        }\n    }\n    return found;"), "{}", out[0]);
    }

    #[test]
    fn tolerates_one_line_defines_in_the_body() {
        let out = texts(&SOURCE.replace("    s32 found;\n", "    s32 found;\n#define sp10 found\n"));
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("#define sp10 found\n"));
    }

    #[test]
    fn declines_a_step_that_is_not_the_record_size() {
        assert!(texts(&SOURCE.replace("p += 0x18;", "p += 0x10;")).is_empty());
    }

    #[test]
    fn declines_a_cursor_read_after_the_loop() {
        assert!(texts(&SOURCE.replace("    return found;", "    g(p);\n    return found;")).is_empty());
        assert!(texts(&SOURCE.replace("            if (strCompare", "            p[1] = 0;\n            if (strCompare")).is_empty());
    }
}
