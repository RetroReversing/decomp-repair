//! Put a return local's early default in the else arm, after independent setup.
//! Its lifetime no longer spans a guard load that cannot observe the default.

use super::arm_flow_kit::{has_label, keyword_at, line_indent, matching, skip_ws, units};
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, Edit};
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "return_default_after_setup",
    families: &["return_default_after_setup"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn setup_statement(clean: &[char], at: (usize, usize), mentions: &Regex) -> bool {
    let (a, b) = at;
    let stmt = &clean[a..b];
    let assign = re(&format!(r"^{IDENT}\s*=(?!=)[^;{{}}]+;$"));
    assign.match_at(stmt, 0).is_some() && mentions.search(stmt, 0).is_none()
}

fn line_start(source: &[char], at: usize) -> Option<usize> {
    let start = source[..at]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1);
    source[start..at]
        .iter()
        .all(|c| matches!(c, ' ' | '\t'))
        .then_some(start)
}

fn default_edit(
    source: &[char],
    clean: &[char],
    at: (usize, usize),
    default: &Regex,
    mentions: &Regex,
) -> Option<(String, Edit)> {
    let (a, b) = at;
    let stmt = &clean[a..b];
    if let Some(m) = default.match_at(stmt, 0) {
        let (lo, hi) = match line_start(source, a) {
            Some(line) if source.get(b) == Some(&'\n') => (line, b + 1),
            _ => (a, b),
        };
        return Some((text(group(stmt, &m, 1)), (lo, hi, vec![])));
    }
    if !keyword_at(clean, a, "do") {
        return None;
    }
    let opening = skip_ws(clean, a + 2);
    if clean.get(opening) != Some(&'{') {
        return None;
    }
    let closing = matching(clean, opening)?;
    let suffix: String = clean[closing + 1..b]
        .iter()
        .filter(|c| !c.is_whitespace())
        .collect();
    if suffix != "while(0);" {
        return None;
    }
    let inside = units(clean, opening + 1, closing)?;
    let (&(lo, hi), rest) = inside.split_first()?;
    if !rest
        .iter()
        .all(|&span| setup_statement(clean, span, mentions))
    {
        return None;
    }
    let m = default.match_at(&clean[lo..hi], 0)?;
    // Keep comments outside the moved lines. Decline wrappers with comments
    // that the line-by-line expansion would otherwise discard.
    let raw = text(&source[a..b]);
    if raw.contains("/*") || raw.contains("//") {
        return None;
    }
    let indent = text(&line_indent(source, a));
    let replacement: Vec<_> = rest
        .iter()
        .map(|&(start, end)| text(strip(&source[start..end])))
        .collect();
    let mut end = b;
    while matches!(source.get(end), Some(' ' | '\t')) {
        end += 1;
    }
    if replacement.is_empty() && source.get(end) == Some(&'\n') {
        if let Some(line) = line_start(source, a) {
            return Some((text(group(&clean[lo..hi], &m, 1)), (line, end + 1, vec![])));
        }
    }
    Some((
        text(group(&clean[lo..hi], &m, 1)),
        (a, end, cs(&replacement.join(&format!("\n{indent}")))),
    ))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(closing) = matching(clean, part.opening) else {
        return vec![];
    };
    let Some(top) = units(clean, part.opening + 1, closing) else {
        return vec![];
    };
    let Some((&(start, end), preceding)) = top.split_last() else {
        return vec![];
    };
    let Some((&(branch, branch_end), setup)) = preceding.split_last() else {
        return vec![];
    };
    let ret = re(&format!(r"^return\s+({IDENT})\s*;$"));
    let Some(m) = ret.match_at(&clean[start..end], 0) else {
        return vec![];
    };
    let local = text(group(&clean[start..end], &m, 1));
    let signature = re(&format!(
        r"^(?:s32|u32|s16|u16|int|unsigned\s+int)\s+{local}\s*;$"
    ));
    if has_label(clean, part.opening + 1, closing)
        || !setup
            .iter()
            .any(|&(a, b)| signature.match_at(&clean[a..b], 0).is_some())
        || re(&format!(r"(?&)\s*\(*\s*{local}\b"))
            .search(part.body(), 0)
            .is_some()
        || !keyword_at(clean, branch, "if")
    {
        return vec![];
    }
    let condition_open = skip_ws(clean, branch + 2);
    let Some(condition_end) = matching(clean, condition_open) else {
        return vec![];
    };
    let mentions = re(&format!(r"\b{local}\b"));
    if mentions
        .search(&clean[condition_open + 1..condition_end], 0)
        .is_some()
    {
        return vec![];
    }
    let arm = skip_ws(clean, condition_end + 1);
    if clean.get(arm) != Some(&'{') || matching(clean, arm) != Some(branch_end - 1) {
        return vec![];
    }
    let Some(then_units) = units(clean, arm + 1, branch_end - 1) else {
        return vec![];
    };
    let Some(&(lo, hi)) = then_units.first() else {
        return vec![];
    };
    let default = re(&format!(r"^{local}\s*=\s*({NUMBER})\s*;$"));
    if default.match_at(&clean[lo..hi], 0).is_none() {
        return vec![];
    }

    for &statement in setup.iter().rev().take(6) {
        if let Some((value, moved)) = default_edit(source, clean, statement, &default, &mentions) {
            // No prior operation may have handed the local to a macro
            // that takes its address without spelling `&local` here.
            if mentions.find_all(&clean[part.opening..statement.0]).len() != 1 {
                break;
            }
            let outer_indent = text(&line_indent(source, branch));
            let inner_indent = text(&line_indent(source, lo));
            let other = format!(" else {{\n{inner_indent}{local} = {value};\n{outer_indent}}}");
            let edits = [moved, (branch_end, branch_end, cs(&other))];
            let candidate = edit(source, &edits);
            return vec![(cs(REPAIR_META.module), candidate)];
        }
        if !setup_statement(clean, statement, &mentions) {
            break;
        }
    }
    vec![]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "return_default_after_setup.variants" => {
            let v = variants(&text(args[0]), &text(args[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 g(u8 *p) {\n    s32 result;\n    s32 flag;\n    do { result = 0;\n     flag = *p; } while (0); \n    if (flag == 0) {\n        result = 1;\n        if (p[1]) {\n            result = 2;\n        }\n    }\n    return result;\n}\n";

    fn children(src: &str) -> Vec<(Vec<char>, Vec<char>)> {
        variants(&cs(src), &cs("g"))
    }

    #[test]
    fn moves_the_default_after_the_load_without_executing_the_load_twice() {
        let out = children(SRC);
        assert_eq!(out.len(), 1);
        let code = text(&out[0].1);
        assert!(code.contains("    flag = *p;\n    if (flag == 0) {"));
        assert!(code.contains("    } else {\n        result = 0;\n    }\n    return result;"));
        assert_eq!(code.matches("flag = *p;").count(), 1);
    }

    #[test]
    fn declines_a_guard_read_escape_or_conditional_overwrite() {
        assert!(children(&SRC.replace("flag == 0", "result == 0")).is_empty());
        assert!(children(&SRC.replace("    do {", "    publish(&result);\n    do {")).is_empty());
        assert!(
            children(&SRC.replace("        result = 1;", "        if (flag < 0) result = 1;"))
                .is_empty()
        );
    }

    #[test]
    fn declines_when_a_previous_macro_may_have_captured_the_local() {
        assert!(children(&SRC.replace("    do {", "    CAPTURE(result);\n    do {")).is_empty());
    }

    #[test]
    fn also_moves_an_unfenced_default_over_an_independent_load() {
        let plain = SRC.replace(
            "do { result = 0;\n     flag = *p; } while (0); ",
            "result = 0;\n    flag = *p;",
        );
        assert_eq!(children(&plain), children(SRC));
    }
}
