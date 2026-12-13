//! A local that only holds a snapshot of a scalar global, read through the global at each use instead.
//!
//! m2c names a global's value once when the compiler kept it in a register: `count = G; base = count;` and then
//! `base` in a loop. Written that way GCC 2.7.2 gives `base` a pseudo of its own, so the copy is a register move
//! ahead of the loop and the global's load is scheduled after the other loads of the prologue. The game read the
//! global by name: cse then folds every read into the first load's register and the move and the extra pseudo
//! disappear. On an SN64 GCC 2.7.2 N64 function of 1,768 instructions (a mesh slot table filled from a linked list,
//! then two passes over quads) this was the last step of a manual match, 390 -> 0: the target loaded the list head
//! before the global and set `sll`'s operand before the `move` m2c's copy made.
//!
//! The rewrite keeps the value identical: the global is scalar, not `volatile`, of the local's own type, and nothing
//! between the snapshot and the local's last use (the whole of any loop that uses it) stores to it or calls a
//! function that could.
use super::integer_repair_support::{edit, locals_for, refs, view, IDENT};
use super::pattern_repairs::{re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "global_snapshot_inline";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 172,
    lanes: &["beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

/// The file-scope scalar globals declared before `end` (`extern T a, b[], c;` gives `a` and `c`), with their type.
/// `volatile` ones are left out: the game meant every read.
fn scalar_globals(clean: &[char], end: usize) -> Vec<(String, String)> {
    let declaration = re_m(&format!(
        r"^[ \t]*extern[ \t]+((?:(?:const|signed|unsigned)[ \t]+)*{IDENT})[ \t]+([^;{{}}()]*);"
    ));
    let mut found = vec![];
    for hit in declaration.find_all(&clean[..end]) {
        let (type_start, type_end) = span(&hit, 1);
        let (list_start, list_end) = span(&hit, 2);
        let kind = text(&clean[type_start..type_end]);
        if kind.contains("volatile") || kind == "struct" || kind == "union" {
            continue;
        }
        for item in text(&clean[list_start..list_end]).split(',') {
            let item = item.trim();
            if !item.is_empty() && item.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
                found.push((item.to_string(), kind.clone()));
            }
        }
    }
    found
}

/// Where the bracket opened at `at` closes.
fn closing(clean: &[char], at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for (index, &ch) in clean.iter().enumerate().skip(at) {
        depth += (ch == left) as i64 - (ch == right) as i64;
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

/// The spans of the loops in `clean[from..to]`: from the keyword to the end of the braced body.
fn loops(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut found = vec![];
    for hit in re(r"\b(for|while|do)\b").find_all(&clean[from..to]) {
        let start = from + hit[0].unwrap();
        let mut at = from + hit[1].unwrap();
        if clean[start..at] != ['d', 'o'] {
            let Some(open) = (at..to).find(|&i| !clean[i].is_whitespace()) else { continue };
            if clean[open] != '(' {
                continue;
            }
            let Some(shut) = closing(clean, open, '(', ')') else { continue };
            at = shut + 1;
        }
        let Some(open) = (at..to).find(|&i| !clean[i].is_whitespace()) else { continue };
        if clean[open] == '{' {
            if let Some(shut) = closing(clean, open, '{', '}') {
                found.push((start, shut + 1));
            }
        }
    }
    found
}

/// The statement `[start, end)` with its line, when the line holds nothing else.
fn whole_line(clean: &[char], start: usize, end: usize) -> (usize, usize) {
    let line_start = clean[..start].iter().rposition(|&ch| ch == '\n').map_or(0, |i| i + 1);
    let line_end = clean[end..].iter().position(|&ch| ch == '\n').map_or(clean.len(), |i| end + i + 1);
    let blank = |chars: &[char]| chars.iter().all(|ch| ch.is_whitespace());
    if blank(&clean[line_start..start]) && blank(&clean[end..line_end]) {
        (line_start, line_end)
    } else {
        (start, end)
    }
}

/// `name = VALUE;` as a whole statement starting at `at`: VALUE's word, and the statement's end.
fn plain_copy(clean: &[char], at: usize, name: &str) -> Option<(String, usize)> {
    let copy = re(&format!(r"{name}[ \t]*=[ \t]*({IDENT})[ \t]*;"));
    let hit = copy.match_at(clean, at)?;
    let (start, end) = span(&hit, 1);
    let before = clean[..at].iter().rev().find(|ch| !ch.is_whitespace());
    matches!(before, Some(';' | '{' | '}')).then(|| (text(&clean[start..end]), hit[1].unwrap()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = part.body();
    if re(r"\b(?:goto|asm|__asm|__asm__|setjmp|longjmp)\b").search(body, 0).is_some() {
        return vec![];
    }
    let globals = scalar_globals(clean, part.opening);
    let locals = locals_for(&part);
    let local_type = |word: &str| {
        locals.iter().find(|decl| text(decl.name(&part)) == word).map(|decl| text(decl.type_(&part)))
    };
    let call = re(r"\b([A-Za-z_]\w*)[ \t\n]*\(");
    let keywords = ["if", "for", "while", "switch", "return", "sizeof", "do"];
    let mut output = vec![];
    for decl in &locals {
        let local = text(decl.name(&part));
        let kind = text(decl.type_(&part));
        let uses = refs(&part, decl);
        // its one assignment is a plain copy, `local = WORD;`; every other mention reads it
        let copies: Vec<_> = uses.iter().filter_map(|&(start, _)| plain_copy(clean, start, &local).map(|c| (start, c))).collect();
        if copies.len() != 1 {
            continue;
        }
        let (copy_start, (word, copy_end)) = copies[0].clone();
        let reads: Vec<(usize, usize)> = uses.iter().copied().filter(|&(start, _)| start != copy_start).collect();
        let written = re(&format!(
            r"\b{local}\b[ \t\n]*(?:=(?!=)|(?:[-+*/%&|^]|<<|>>)=|\+\+|--)|(?:\+\+|--)[ \t\n]*{local}\b"
        ));
        if reads.is_empty()
            || reads.iter().any(|&(start, _)| start < copy_end)
            || written.search(&clean[copy_end..part.end], 0).is_some()
        {
            continue;
        }
        // the copied value is the global itself, or a local just set from it in the same straight run
        let global = if globals.iter().any(|(g, _)| *g == word) {
            word.clone()
        } else {
            if local_type(&word).as_deref() != Some(kind.as_str()) {
                continue;
            }
            let run_start = clean[part.opening + 1..copy_start]
                .iter()
                .rposition(|&ch| matches!(ch, '{' | '}' | ':'))
                .map_or(part.opening + 1, |i| part.opening + 1 + i + 1);
            let setting = re(&format!(r"(?:^|[;{{}}])[ \t\n]*{word}[ \t]*=[ \t]*({IDENT})[ \t]*;"));
            let Some(last) = setting.find_all(&clean[run_start..copy_start]).pop() else { continue };
            let (start, end) = span(&last, 1);
            let source_word = text(&clean[run_start + start..run_start + end]);
            let after = &clean[run_start + last[1].unwrap()..copy_start];
            let changed = re(&format!(r"\b{word}\b[ \t\n]*(?:=(?!=)|(?:[-+*/%&|^]|<<|>>)=|\+\+|--)|(?:\+\+|--)[ \t\n]*{word}\b|&[ \t]*{word}\b"));
            if changed.search(after, 0).is_some() {
                continue;
            }
            source_word
        };
        let Some((_, global_type)) = globals.iter().find(|(g, _)| *g == global) else { continue };
        if *global_type != kind || global == local {
            continue;
        }
        // the stretch the snapshot must stay valid over: to the last read, and over every loop that reads it
        let mut end = reads.iter().map(|&(_, e)| e).max().unwrap();
        let spans = loops(clean, part.opening + 1, part.end - 1);
        loop {
            let wider = spans
                .iter()
                .filter(|&&(start, stop)| {
                    !(start < copy_start && copy_start < stop)
                        && reads.iter().any(|&(read, _)| start < read && read < stop)
                })
                .map(|&(_, stop)| stop)
                .max()
                .unwrap_or(end);
            if wider <= end {
                break;
            }
            end = wider;
        }
        let stretch = &clean[copy_end..end];
        let stored = re(&format!(
            r"\b{global}\b[ \t\n]*(?:=(?!=)|(?:[-+*/%&|^]|<<|>>)=|\+\+|--)|(?:\+\+|--)[ \t\n]*{global}\b|&[ \t]*{global}\b"
        ));
        let calls = call.find_all(stretch).into_iter().any(|hit| {
            let (start, stop) = span(&hit, 1);
            !keywords.contains(&text(&stretch[start..stop]).as_str())
        });
        if stored.search(stretch, 0).is_some() || calls {
            continue;
        }
        let mut edits = vec![];
        let (a, b) = whole_line(clean, decl.start, decl.end);
        edits.push((a, b, vec![]));
        let (a, b) = whole_line(clean, copy_start, copy_end);
        edits.push((a, b, vec![]));
        for &(start, stop) in &reads {
            edits.push((start, stop, cs(&global)));
        }
        output.push((cs(FAMILY), edit(source, &edits)));
        if output.len() == 8 {
            break;
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_snapshot_inline.variants" if args.len() == 2 => {
            let children = variants(&text_arg(args[0]), &text_arg(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

fn text_arg(arg: &str) -> Text {
    super::fmt::text(arg)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct Item { struct Item *next; s16 id; } Item;\nextern s16 gBase, gOther[];\nextern Item *gTable[];\nvoid f(Item *m) {\n    s16 count;\n    s16 base;\n    count = gBase;\n    base = count;\n    for (; m != 0; m = m->next) {\n        if (m->id + base >= count) {\n            count = base + m->id + 1;\n        }\n        gTable[m->id + base] = m;\n    }\n    gBase = count;\n}\n";

    fn child(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, text)| text.iter().collect()).collect()
    }

    #[test]
    fn reads_the_global_where_the_snapshot_was_read() {
        let children = child(SOURCE);
        assert_eq!(children.len(), 1, "{children:?}");
        let text = &children[0];
        assert!(!text.contains("s16 base;"), "{text}");
        assert!(!text.contains("base = count;"), "{text}");
        assert!(text.contains("    count = gBase;\n    for (; m != 0;"), "{text}");
        assert!(text.contains("if (m->id + gBase >= count)"), "{text}");
        assert!(text.contains("count = gBase + m->id + 1;"), "{text}");
        assert!(text.contains("gTable[m->id + gBase] = m;"), "{text}");
        assert!(text.contains("    gBase = count;\n}"), "{text}");
        assert!(child(text).is_empty(), "{text}");
    }

    #[test]
    fn a_direct_copy_of_the_global() {
        let source = SOURCE.replace("    base = count;\n", "").replace("    count = gBase;\n", "    count = gBase;\n    base = gBase;\n");
        let children = child(&source);
        assert_eq!(children.len(), 1);
        assert!(children[0].contains("gTable[m->id + gBase] = m;"));
    }

    #[test]
    fn declines_when_the_value_could_differ() {
        for source in [
            // a store to the global inside the loop that reads the snapshot, even after the last read
            SOURCE.replace("        gTable[m->id + base] = m;\n", "        gTable[m->id + base] = m;\n        gBase = 1;\n"),
            // a call could store it
            SOURCE.replace("        gTable[m->id + base] = m;\n", "        gTable[m->id + base] = m;\n        touch(m);\n"),
            SOURCE.replace("extern s16 gBase, gOther[];", "extern volatile s16 gBase;\nextern s16 gOther[];"),
            SOURCE.replace("    s16 base;", "    s32 base;"),
            SOURCE.replace("        gTable[m->id + base] = m;\n", "        gTable[m->id + base] = m;\n        base++;\n"),
            SOURCE.replace("    base = count;\n", "    count += 1;\n    base = count;\n"),
            SOURCE.replace("    base = count;\n", "    base = count;\n    m = (Item *)&base;\n"),
            SOURCE.replace("count = gBase;", "count = gOther;"),
        ] {
            assert!(child(&source).is_empty(), "{source}");
        }
    }
}
