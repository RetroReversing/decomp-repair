//! Use the dead return local for a predicate that either retries or sets the error return.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "predicate_retry_result";
const INTEGER: &str = r"(?:s32|int)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 125,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn starts_statement(prefix: &[char]) -> bool {
    matches!(strip(prefix).last(), None | Some(';' | '{' | '}'))
}

/// The backward jump enters a complete outer if/else. Each arm overwrites
/// the result before its next possible use, so the retry's old value is dead.
fn overwritten_on_retry(body: &[char], label: &str, result: &str, retry: (usize, usize)) -> bool {
    let marker = re_m(&format!(r"^[ \t]*{label}[ \t]*:[ \t]*\n[ \t]*if[ \t]*\("));
    let Some(head) = marker.search(&body[..retry.0], 0) else {
        return false;
    };
    let (start, after_open) = span(&head, 0);
    if body[..start].iter().any(|c| matches!(c, '{' | '}')) {
        return false;
    }
    let Some(after_condition) = close_paren(body, after_open - 1) else {
        return false;
    };
    let Some(then_open) = (after_condition..retry.0).find(|&i| !body[i].is_whitespace()) else {
        return false;
    };
    if body[then_open] != '{' {
        return false;
    }
    let Some(then_end) = close(body, then_open, '{', '}') else {
        return false;
    };
    if retry.1 >= then_end {
        return false;
    }
    let result_ref = re(&format!(r"\b{result}\b"));
    let write = re_m(&format!(r"^[ \t]*({result})[ \t]*=(?!=)[^;{{}}\n]+;"));
    let Some(first) = write.search(&body[then_open + 1..retry.0], 0) else {
        return false;
    };
    let first_write = then_open + 1 + span(&first, 1).0;
    let after_write = then_open + 1 + span(&first, 0).1;
    let prefix = &body[then_open + 1..first_write];
    if !starts_statement(prefix)
        || prefix.iter().fold(0i32, |depth, c| {
            depth + i32::from(*c == '{') - i32::from(*c == '}')
        }) != 0
        || re(&format!(
            r"\b(?:return|goto|break|continue|case|default|asm|__asm__)\b|\b{IDENT}[ \t]*:"
        ))
        .search(prefix, 0)
        .is_some()
        || result_ref
            .search(&body[after_open..first_write], 0)
            .is_some()
        || result_ref.find_all(&body[first_write..after_write]).len() != 1
    {
        return false;
    }
    let other = re(&format!(
        r"\A\s*else\s*\{{\s*{result}\s*=\s*-?(?:0[xX][0-9a-fA-F]+|\d+)\s*;\s*\}}\s*return\s+{result}\s*;\s*\Z"
    ));
    other.search(&body[then_end..], 0).is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some(body_end) = close(&part.clean, part.opening, '{', '}') else {
        return vec![];
    };
    let offset = part.opening + 1;
    let body = &part.clean[offset..body_end - 1];
    let shape = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*0[ \t]*;[ \t]*\n[ \t]*if[ \t]*\([^;{{}}\n]+\)[ \t]*\{{[ \t]*\n[ \t]*(\1)[ \t]*=[ \t]*[^=;{{}}\n]+==[ \t]*0[ \t]*;[ \t]*\n[ \t]*\}}[ \t]*\n([ \t]*({IDENT})[ \t]*=[ \t]*-?[0-9]+[ \t]*;[ \t]*\n)[ \t]*if[ \t]*\([ \t]*(\1)[ \t]*==[ \t]*0[ \t]*\)[ \t]*\{{[^{{}}]*?\bgoto[ \t]+({IDENT})[ \t]*;[ \t\r\n]*\}}(?=[ \t]*\n[ \t]*\}})"
    ));
    let mut proposals = vec![];
    for hit in shape.find_all(body) {
        let retry = span(&hit, 0);
        let predicate = group(body, &hit, 1).iter().collect::<String>();
        let result = group(body, &hit, 4).iter().collect::<String>();
        let label = group(body, &hit, 6).iter().collect::<String>();
        if predicate == result || !starts_statement(&body[..retry.0]) {
            continue;
        }
        let declaration = |local: &str| {
            let decl = re_m(&format!(r"^[ \t]*{INTEGER}[ \t]+{local}[ \t]*;[ \t]*\n"));
            let hit = decl.search(&body[..retry.0], 0)?;
            let range = span(&hit, 0);
            (!body[..range.0].iter().any(|c| matches!(c, '{' | '}'))).then_some(range)
        };
        let Some(predicate_decl) = declaration(&predicate) else {
            continue;
        };
        let result_ref = re(&format!(r"\b{result}\b"));
        let jump_start = span(&hit, 5).1;
        // The retry block may only update a counter and jump. In particular
        // no alternate entry or nested branch can bypass the final jump.
        let retry_body = &body[jump_start..retry.1];
        let simple_jump = re(&format!(
            r"\A[ \t]*==[ \t]*0[ \t]*\)[ \t]*\{{\s*(?:{IDENT}\s*(?:\+=|-=)\s*\d+\s*;\s*)?goto[ \t]+{label}[ \t]*;\s*\}}\Z"
        ));
        if declaration(&result).is_none()
            || simple_jump.match_at(retry_body, 0).is_none()
            || re(&format!(r"\b{predicate}\b")).find_all(body).len() != 4
            || result_ref.find_all(&body[retry.0..retry.1]).len() != 1
            || re(&format!(r"(?&)\s*(?:\(\s*)*{result}\b"))
                .search(body, 0)
                .is_some()
            || re(&format!(r"\b{IDENT}\s+(?:\*\s*)*{result}\b"))
                .find_all(body)
                .len()
                != 2
            || re(&format!(r",\s*{result}\s*(?:,|=|;)"))
                .search(body, 0)
                .is_some()
            || !overwritten_on_retry(body, &label, &result, retry)
        {
            continue;
        }
        let sentinel = span(&hit, 3);
        let (s, e) = (offset + sentinel.0, offset + sentinel.1);
        let mut moved = vec!['\n'];
        moved.extend_from_slice(&source[s..e - 1]);
        let mut edits = vec![
            (offset + predicate_decl.0, offset + predicate_decl.1, vec![]),
            (s, e, vec![]),
            (offset + retry.1, offset + retry.1, moved),
        ];
        for i in [1, 2, 5] {
            let (a, b) = span(&hit, i);
            edits.push((offset + a, offset + b, cs(&result)));
        }
        proposals.push((cs(FAMILY), edit(source, &edits)));
    }
    proposals
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "predicate_retry_result.variants" => Some(list(
            &variants(&text(args[0]), &text(args[1])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "int walk(int *items) {
    int i;
    int result;
    int retry_code;

    i = 0;
scan:
    if (i < 7) {
        check(items[i]);
        result = i;
        if (items[i] < 0) {
            retry_code = 0;
            if (items[i] == -3) {
                retry_code = check(items[i]) == 0;
            }
            result = -8;
            if (retry_code == 0) {
                i += 1;
                goto scan;
            }
        }
    } else {
        result = -9;
    }
    return result;
}
";

    #[test]
    fn holds_the_predicate_in_the_result_until_the_retry_is_decided() {
        let candidates = variants(&cs(SOURCE), &cs("walk"));
        assert_eq!(candidates.len(), 1);
        let expected = SOURCE
            .replace("    int retry_code;\n", "")
            .replace("retry_code", "result")
            .replace("            result = -8;\n", "")
            .replace(
                "                goto scan;\n            }",
                "                goto scan;\n            }\n            result = -8;",
            );
        assert_eq!(candidates[0], (cs(FAMILY), cs(&expected)));
    }

    #[test]
    fn leaves_a_result_live_across_the_retry_alone() {
        for (old, new) in [
            ("result = -9;", "examine(result);"),
            ("check(items[i]);", "check(result);"),
            ("result = i;", "if (i) result = i;"),
            ("i += 1;", "i += result;"),
            ("i = 0;", "escape(&result);\n    i = 0;"),
            ("goto scan;", "if (i) goto scan;"),
        ] {
            assert!(
                variants(&cs(&SOURCE.replace(old, new)), &cs("walk")).is_empty(),
                "{new}"
            );
        }
    }
}
