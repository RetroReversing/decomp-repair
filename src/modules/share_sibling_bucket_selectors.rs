//! Share a signed bucket selector across separate switch paths that use the same table.
use super::arm_block_support::brace_pairs;
use super::c_scan::enclosing_block;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "share_sibling_bucket_selectors";
type Text = Vec<char>;
type Range = (usize, usize);
type Selector = (Range, Vec<Range>);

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

fn switches(clean: &[char], start: usize, end: usize) -> Vec<Range> {
    finditer(&re(r"\bswitch\s*\("), clean, start, end)
        .iter()
        .filter_map(|hit| {
            let (_, after) = span(hit, 0);
            let condition = close(clean, after - 1, '(', ')')?;
            let open = (condition..end).find(|&at| !clean[at].is_whitespace())?;
            if clean[open] != '{' {
                return None;
            }
            Some((open, close(clean, open, '{', '}')?))
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, ".remaining < 2") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = part.body();
    if body.contains(&'#')
        || re(r"\bgoto\s*\*|\b(?:asm|__asm|__asm__|typedef|setjmp|sigsetjmp)\b")
            .search(body, 0)
            .is_some()
    {
        return vec![];
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    if contains(&context, "##") {
        return vec![];
    }
    let Some(Some(blocks)) = brace_pairs(clean, part.opening as isize, part.end as isize) else {
        return vec![];
    };
    let switch_scopes = switches(clean, part.opening, part.end);
    let define = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let defines = finditer(&define, &context, 0, context.len());
    let control_flow = re(r"\b(?:goto|switch|case|default|setjmp|sigsetjmp)\b");
    if defines.iter().any(|definition| {
        control_flow
            .search(group(&context, definition, 0), 0)
            .is_some()
    }) {
        return vec![];
    }

    let candidate = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = ({id});\r?\n",
            r"[ \t]*if\s*\([^;{{}}\r\n]+\)\s*\{{\r?\n",
            r"[ \t]*\1 = \2 \+ ({id});"
        ),
        id = IDENT,
    ));
    let selected_name = fresh(source, header, "activePaletteBucket");
    let jumps = finditer(
        &re(&format!(r"\bgoto\s+({IDENT})\s*;")),
        clean,
        part.opening,
        part.end,
    );
    let destinations: Vec<(usize, Vec<usize>)> = jumps
        .iter()
        .map(|jump| {
            let label = text(group(clean, jump, 1));
            (
                span(jump, 0).0,
                finditer(
                    &re(&format!(r"\b{label}\s*:(?!:)")),
                    clean,
                    part.opening,
                    part.end,
                )
                .iter()
                .map(|found| span(found, 0).0)
                .collect(),
            )
        })
        .collect();
    let mut groups: BTreeMap<(usize, String, String), Vec<(Range, Selector)>> = BTreeMap::new();
    for found in finditer(&candidate, clean, part.opening, part.end) {
        let first = span(&found, 0).0;
        let selector = group(clean, &found, 1);
        let local = text(selector);
        let offset = text(group(clean, &found, 3));
        let Some(&(open, end)) = blocks
            .iter()
            .find(|&&(open, end)| open < first && first < end)
        else {
            continue;
        };
        let Some(&(switch, _)) = switch_scopes
            .iter()
            .rev()
            .find(|&&(start, close)| start < open && end < close)
        else {
            continue;
        };
        let token = re(&format!(r"\b{local}\b"));
        let declaration = re_m(&format!(r"^[ \t]*s16[ \t]+{local}[ \t]*;[ \t]*\r?\n"));
        let declarations = finditer(&declaration, clean, part.opening + 1, first);
        let [decl] = declarations.as_slice() else {
            continue;
        };
        let decl_range = span(decl, 0);
        if enclosing_block(clean, decl_range.0 as isize, part.opening as isize)
            != Some(part.opening as isize)
            || declarators(body, selector).len() != 1
            || complex_declarator(body, selector)
            || address_taken(body, selector)
            || defines
                .iter()
                .any(|definition| token.search(group(&context, definition, 0), 0).is_some())
            || !clean[..first]
                .iter()
                .rev()
                .find(|ch| !ch.is_whitespace())
                .is_some_and(|ch| matches!(ch, '{' | '}' | ';'))
            || re(r"\b(?:case\b[^;{}:]*|default\s*):")
                .search(&clean[first..end], 0)
                .is_some()
            || destinations.iter().any(|(from, labels)| {
                (*from < first || *from >= end)
                    && labels.iter().any(|&label| first <= label && label < end)
            })
        {
            continue;
        }
        let uses: Vec<Range> = finditer(&token, clean, part.opening, part.end)
            .iter()
            .map(|mention| span(mention, 0))
            .filter(|&(from, _)| !(decl_range.0 <= from && from < decl_range.1))
            .collect();
        if uses.is_empty() || uses.iter().any(|&(from, _)| from < first || from >= end) {
            continue;
        }
        let index_site = re_m(&format!(
            concat!(
                r"^[ \t]*({id}) = \(s16\)\s*{local};\r?\n",
                r"[ \t]*if\s*\(\s*({id})\[\1\]\.remaining\s*<\s*2\s*\)"
            ),
            id = IDENT,
            local = local,
        ));
        let tests = finditer(&index_site, clean, span(&found, 0).1, end);
        let [test] = tests.as_slice() else {
            continue;
        };
        let table = text(group(clean, test, 2));
        groups
            .entry((switch, offset, table))
            .or_default()
            .push(((open, end), (decl_range, uses)));
    }

    let Some(newline) = clean[part.opening + 1..part.end]
        .iter()
        .position(|&ch| ch == '\n')
    else {
        return vec![];
    };
    let at = part.opening + newline + 2;
    let first_line = &clean[part.opening + 1..at];
    if first_line.iter().any(|ch| !ch.is_whitespace()) {
        return vec![];
    }
    let indent: String = clean[at..]
        .iter()
        .take_while(|&&ch| ch == ' ' || ch == '\t')
        .collect();
    groups
        .into_values()
        .filter(|entries| {
            entries.len() >= 2 && entries.windows(2).all(|pair| pair[0].0 .1 < pair[1].0 .0)
        })
        .map(|entries| {
            let mut edits: Vec<Edit> =
                vec![(at, at, cs(&format!("{indent}s16 {selected_name};\n")))];
            for (_, (decl, uses)) in entries {
                edits.push((decl.0, decl.1, vec![]));
                edits.extend(
                    uses.into_iter()
                        .map(|(lo, hi)| (lo, hi, cs(&selected_name))),
                );
            }
            (cs(FAMILY), edit(source, &edits))
        })
        .take(6)
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "share_sibling_bucket_selectors.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, code)| tuple(&[s(family), s(code)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void draw(int mode) {
s16 bucketOne;
s16 bucketTwo;
switch (mode) {
case 1:
{
first = getFirst();
bucketOne = first;
if (fog) {
bucketOne = first + fogOffset;
}
index = (s16)bucketOne;
if (buckets[index].remaining < 2) {
goto doneFirst;
}
consume(index);
doneFirst:
sink = bucketOne;
}
break;
case 2:
{
second = getSecond();
bucketTwo = second;
if (reactive) {
bucketTwo = second + fogOffset;
}
index = (s16)bucketTwo;
if (buckets[index].remaining < 2) {
goto doneSecond;
}
consume(index);
doneSecond:
sink = bucketTwo;
}
break;
}
}";

    fn proposals(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("draw"), &cs(header))
    }

    #[test]
    fn shares_selectors_in_disjoint_switch_paths_with_internal_jumps() {
        let result = proposals(SOURCE, "");
        assert_eq!(result.len(), 1);
        let child = text(&result[0].1);
        assert_eq!(child.matches("s16 activePaletteBucket;").count(), 1);
        assert!(child.contains("activePaletteBucket = first + fogOffset;"));
        assert!(child.contains("activePaletteBucket = second + fogOffset;"));
        assert!(!child.contains("bucketOne"));
        assert!(!child.contains("bucketTwo"));
    }

    #[test]
    fn declines_paths_that_can_enter_after_assignment_or_expose_selector_storage() {
        for bad in [
            SOURCE.replace(
                "first = getFirst();",
                "if (skip) goto doneFirst;\nfirst = getFirst();",
            ),
            SOURCE.replace("sink = bucketOne;", "pointer = &bucketOne;"),
            SOURCE.replace("second + fogOffset", "second + anotherOffset"),
            SOURCE
                .replace("buckets[index].remaining", "otherBuckets[index].remaining")
                .replacen(
                    "otherBuckets[index].remaining",
                    "buckets[index].remaining",
                    1,
                ),
        ] {
            assert!(proposals(&bad, "").is_empty(), "{bad}");
        }
        assert!(proposals(SOURCE, "#define hidden (&bucketOne)").is_empty());
    }
}
