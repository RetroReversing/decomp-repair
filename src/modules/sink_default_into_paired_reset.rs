//! Keep a default byte with the repeated setup of both branches.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "sink_default_into_paired_reset";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 125,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " = -1;") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let assignment = re_m(&format!(
        concat!(
            r"^([ \t]*)({id}) = (0x[0-9a-fA-F]{{1,2}});[ \t]*\r?\n",
            r"[ \t]*if \(({id}) == (?:0x[0-9a-fA-F]+|\d+)\) \{{[ \t]*\r?\n"
        ), id = IDENT
    ));
    let right_arm = re(r"^\s*else\s*\{");
    let simple = re_m(&format!(r"^[ \t]*{IDENT}(?:\.{IDENT})? = [a-zA-Z_0-9 \t()+\-]+;[ \t]*\r?\n"));
    let reset = re_m(&format!(r"^[ \t]*({IDENT}) = -1;[ \t]*\r?\n"));
    let label = re_m(&format!(r"^[ \t]*({IDENT})\s*:"));
    let mut edits: Vec<Edit> = vec![];
    for candidate in finditer(&assignment, clean, part.opening + 1, part.end) {
        let (start, begin) = span(&candidate, 0);
        let local = string(group(clean, &candidate, 2));
        let literal = string(group(clean, &candidate, 3));
        let flag = string(group(clean, &candidate, 4));
        if local == flag {
            continue;
        }
        let decl = re_m(&format!(r"^[ \t]*u8 {local};"));
        let escaped = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{local}\b"));
        let macro_mentions = re_m(&format!(r"^[ \t]*#[ \t]*define\b[^\n]*\b{local}\b"));
        if decl.find_all(part.body()).len() != 1
            || escaped.search(part.body(), 0).is_some()
            || macro_mentions.search(clean, 0).is_some()
            || macro_mentions.search(header, 0).is_some()
        {
            continue;
        }
        let first_open = start + clean[start..begin].iter().rposition(|&ch| ch == '{').unwrap();
        let Some(first_end) = close(clean, first_open, '{', '}') else { continue };
        let Some(else_) = right_arm.search(&clean[first_end..part.end], 0) else { continue };
        let second_open = first_end + span(&else_, 0).1 - 1;
        let Some(second_end) = close(clean, second_open, '{', '}') else { continue };
        let reads_local = re(&format!(r"\b{local}\b"));
        let has_default = re_m(&format!(r"^[ \t]*{IDENT} = {literal};"));
        let setup = |lo: usize, hi: usize| -> Option<(usize, String)> {
            let body = &clean[lo..hi];
            let matched_reset = reset.search(body, 0)?;
            let (reset_start, reset_end) = span(&matched_reset, 0);
            let setup = &body[..reset_end];
            let statements = simple.find_all(setup);
            if statements.len() < 4
                || setup.iter().any(|&ch| matches!(ch, '{' | '}' | ':'))
                || reads_local.search(setup, 0).is_some()
                || has_default.find_all(&body[..reset_start]).len() < 2
            {
                return None;
            }
            let mut covered = 0;
            for statement in statements {
                let (start, end) = span(&statement, 0);
                if !setup[covered..start].iter().all(|ch| ch.is_whitespace()) {
                    return None;
                }
                covered = end;
            }
            if !setup[covered..].iter().all(|ch| ch.is_whitespace()) {
                return None;
            }
            for mark in label.find_all(body) {
                let name = string(group(body, &mark, 1));
                let jump = re(&format!(r"\bgoto\s+{name}\s*;"));
                if jump.find_all(part.body()).len() != jump.find_all(body).len() {
                    return None;
                }
            }
            let reset_name = string(group(body, &matched_reset, 1));
            Some((lo + reset_end, reset_name))
        };
        let Some((first_at, first_reset)) = setup(begin, first_end - 1) else { continue };
        let mut second_body = second_open + 1;
        if clean.get(second_body) == Some(&'\r') { second_body += 1; }
        if clean.get(second_body) == Some(&'\n') { second_body += 1; }
        let Some((second_at, second_reset)) = setup(second_body, second_end - 1) else { continue };
        if first_reset != second_reset {
            continue;
        }
        let line_end = clean[start..begin].iter().position(|&ch| ch == '\n').unwrap() + start + 1;
        let indent = string(group(clean, &candidate, 1));
        let add = cs(&format!("{indent}{local} = {literal};\n"));
        edits.extend([(start, line_end, vec![]), (first_at, first_at, add.clone()), (second_at, second_at, add)]);
    }
    if edits.is_empty() { vec![] } else { vec![(cs(FAMILY), edit(source, &edits))] }
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "sink_default_into_paired_reset.variants" { return None; }
    let [source, function, header] = args else { return None };
    Some(list(&variants(&text(source), &text(function), &text(header)), |(family, code)| tuple(&[s(family), s(code)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void prepare(s32 mode) {
u8 opacity;
opacity = 0x98;
if (mode == 0x60) {
first = 0x98;
second = 0x98;
bucket = base + 1;
last = 0x98;
previous = -1;
prepare_bucket(bucket);
} else {
first = 0x98;
second = 0x98;
bucket = base;
last = 0x98;
previous = -1;
prepare_bucket(bucket);
}
emit(opacity);
}";

    #[test]
    fn keeps_the_default_after_each_branch_reset() {
        let result = variants(&cs(SOURCE), &cs("prepare"), &[]);
        assert_eq!(result.len(), 1);
        let output = string(&result[0].1);
        assert!(output.contains("u8 opacity;\nif (mode"));
        assert_eq!(output.matches("previous = -1;\nopacity = 0x98;").count(), 2);
    }

    #[test]
    fn preserves_an_early_read() {
        let source = SOURCE.replace("bucket = base + 1;", "bucket = opacity;");
        assert!(variants(&cs(&source), &cs("prepare"), &[]).is_empty());
    }
}
