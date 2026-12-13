//! Express an additive default and override as two explicit assignments.
//! A MIPS compiler can then choose a different branch and delay-slot layout.

use super::csource::{find, strip};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};
use crate::index;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "default_additive_if_else",
    families: &["default_additive_if_else"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const TYPE: &str = r"(?:[su](?:8|16|32)|(?:unsigned\s+)?int|(?:unsigned\s+)?short)";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uU]?";
const LIMIT: usize = 12;

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn inverted(test: &[char]) -> String {
    // Prefer flipping a single equality operator for the common zero-test
    // forms. Wrap other conditions so evaluation and precedence stay intact.
    let field = re(r"^M2C_FIELD\s*\(");
    let comparison_start = field
        .match_at(test, 0)
        .and_then(|m| close_paren(test, span(&m, 0).1 - 1))
        .or_else(|| {
            re(&format!(r"^{IDENT}\b"))
                .match_at(test, 0)
                .map(|m| span(&m, 0).1)
        });
    if let Some(at) = comparison_start {
        let cmp = re(&format!(r"^\s*(==|!=)\s*({NUMBER})$"));
        if let Some(m) = cmp.match_at(&test[at..], 0) {
            let operator = if group(&test[at..], &m, 1)[0] == '=' {
                "!="
            } else {
                "=="
            };
            return format!(
                "{} {operator} {}",
                text(rstrip(&test[..at])),
                text(group(&test[at..], &m, 2)),
            );
        }
    }
    format!("!({})", text(test))
}

fn outer_scope(prefix: &[char]) -> bool {
    let mut depth = 0;
    for ch in prefix {
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
    }
    depth == 1
}

fn proposed(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let opening = part.opening;
    let body = &clean[opening + 1..part.end - 1];
    let params = &clean[start..opening];
    let default = re_m(&format!(
        r"^([ \t]*)(({IDENT})\s*=\s*({IDENT})\s*\+\s*{NUMBER}\s*;)\s*if\s*\("
    ));
    let mut candidates = Vec::new();
    for m in finditer(&default, clean, opening + 1, part.end - 1) {
        let (begin, after) = span(&m, 0);
        let prior = &clean[opening..begin];
        if !matches!(rstrip(prior).last(), Some('{' | '}' | ';')) || !outer_scope(prior) {
            continue;
        }
        let dest = text(group(clean, &m, 3));
        let base = text(group(clean, &m, 4));
        let parameter = re(&format!(r"[(,]\s*{TYPE}\s+{base}\s*[,)]"));
        let declared = re_m(&format!(r"^[ \t]*{TYPE}\s+{dest}\s*;"));
        let addresses = re(&format!(r"(?&)\s*\(*\s*(?:{dest}|{base})\b"));
        if parameter.search(params, 0).is_none()
            || !finditer(&declared, prior, 0, prior.len())
                .iter()
                .any(|decl| outer_scope(&prior[..span(decl, 0).0]))
            || addresses.search(body, 0).is_some()
        {
            continue;
        }
        let Some(condition_end) = close_paren(clean, after - 1) else {
            continue;
        };
        let condition = strip(&clean[after..condition_end - 1]);
        let reads = re(&format!(r"\b(?:{dest}|{base})\b"));
        if reads.search(condition, 0).is_some() {
            continue;
        }
        let override_arm = re(&format!(
            r"\s*\{{\s*({dest}\s*=\s*{base}\s*\+\s*{NUMBER}\s*;)\s*\}}(?!\s*else\b)"
        ));
        let Some(arm) = override_arm.match_at(clean, condition_end) else {
            continue;
        };
        let (fallback_start, fallback_end) = span(&m, 2);
        let fallback = text(&source[fallback_start..fallback_end]);
        let indent = text(group(clean, &m, 1));
        let (choice_start, choice_end) = span(&arm, 1);
        let choice = text(&source[choice_start..choice_end]);
        let test = inverted(strip(&source[after..condition_end - 1]));
        let replacement = cs(&format!(
            "{indent}if ({test}) {{\n{indent}    {fallback}\n{indent}}} else {{\n{indent}    {choice}\n{indent}}}"
        ));
        let candidate = [&source[..begin], &replacement, &source[span(&arm, 0).1..]].concat();
        candidates.push((cs(REPAIR_META.module), candidate));
        if candidates.len() == LIMIT {
            break;
        }
    }
    candidates
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let key = format!("default_additive_if_else.variants\0{}", text(name));
    index::cached(source, &key, || proposed(source, name))
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_additive_if_else.variants" => {
            let result = variants(&text(args[0]), &text(args[1]));
            Some(list(&result, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = "s16 f(s32 count, void *state) {
    s16 result;
    result = count + 7;
    if (M2C_FIELD(state, s32 *, 8) == 0) {
        result = count + 9;
    }
    return result;
}
";

    fn children(input: &str) -> Vec<(Vec<char>, Vec<char>)> {
        variants(&cs(input), &cs("f"))
    }

    #[test]
    fn makes_both_assignments_explicit_with_the_inverted_test() {
        let out = children(INPUT);
        assert_eq!(out.len(), 1);
        assert!(text(&out[0].1).contains(
            "    if (M2C_FIELD(state, s32 *, 8) != 0) {\n        result = count + 7;\n    } else {\n        result = count + 9;\n    }"
        ));
    }

    #[test]
    fn skips_a_dependent_test_escaped_local_or_unbraced_parent() {
        let dependent = INPUT.replace("M2C_FIELD(state, s32 *, 8)", "result");
        assert!(children(&dependent).is_empty());
        let escaped = INPUT.replace(
            "    result = count + 7;",
            "    publish(&result);\n    result = count + 7;",
        );
        assert!(children(&escaped).is_empty());
        let nested = INPUT.replace(
            "    result = count + 7;",
            "    if (state)\n        result = count + 7;",
        );
        assert!(children(&nested).is_empty());
        let shadow = INPUT.replace("    s16 result;", "    {\n        s16 result;\n    }");
        assert!(children(&shadow).is_empty());
    }
}
