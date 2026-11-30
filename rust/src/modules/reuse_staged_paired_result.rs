//! Keep two results of repeated calculations in one temporary and copy each
//! result after its companion calculation. Legacy GCC can then allocate the
//! temporary across the companion calls before writing each destination.
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "reuse_staged_paired_result";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 166,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn contains_name(text: &[char], name: &[char]) -> bool {
    re(&format!(r"\b{}\b", string(name)))
        .search(text, 0)
        .is_some()
}

fn top_level(text: &[char]) -> bool {
    text.iter().filter(|&&c| c == '{').count() == text.iter().filter(|&&c| c == '}').count()
}

fn call_order(text: &[char]) -> Vec<String> {
    re(&format!(r"\b({IDENT})\s*\("))
        .find_all(text)
        .iter()
        .map(|hit| string(group(text, hit, 1)))
        .collect()
}

fn fresh(context: &[char]) -> String {
    for index in 0.. {
        let name = if index == 0 {
            "stagedResult".to_owned()
        } else {
            format!("stagedResult{index}")
        };
        if !contains_name(context, &cs(&name)) {
            return name;
        }
    }
    unreachable!()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if re_m(r"\b(?:goto|asm|__asm__)\b|^[ \t]*#\s*include\b")
        .search(&context, 0)
        .is_some()
    {
        return vec![];
    }
    let definitions = re_m(&format!(r"^[ \t]*#\s*define\s+({IDENT})")).find_all(&context);
    let macros: Vec<_> = definitions
        .iter()
        .map(|hit| group(&context, hit, 1))
        .collect();
    let locals = locals_for(&part);
    let declaration = |local: &[char]| {
        locals.iter().find(|item| {
            item.name(&part) == local && top_level(&part.clean[part.opening + 1..item.start])
        })
    };
    let word = re(r"\A(?:int|s32)\Z");
    let assign = format!(r"({IDENT})[ \t]*=[ \t]*([^;{{}}\n]+);[ \t]*");
    let pair = re_m(&format!(
        r"^([ \t]+){assign}\n[ \t]+{assign}\n[ \t]+{assign}\n(?:[ \t]+{IDENT}[ \t]*=[ \t]*{IDENT};[ \t]*\n)?[ \t]+{assign}"
    ));
    let temp = fresh(&context);
    let mut out = vec![];
    for at in (part.opening + 1..part.end).filter(|&at| part.clean[at - 1] == '\n') {
        let Some(hit) = pair.match_at(&part.clean[..part.end], at) else {
            continue;
        };
        let get = |n| group(&part.clean, &hit, n);
        let (start, end) = span(&hit, 0);
        let (first, second) = (get(2), get(6));
        if !top_level(&part.clean[part.opening + 1..start]) || first == second {
            continue;
        }
        let Some(first_decl) = declaration(first) else {
            continue;
        };
        let Some(second_decl) = declaration(second) else {
            continue;
        };
        let kind = first_decl.type_(&part);
        if kind != second_decl.type_(&part)
            || word.search(kind, 0).is_none()
            || first_decl.end > start
            || second_decl.end > start
        {
            continue;
        }
        // Neither delayed result may be read or assigned in the other
        // statements. Calls cannot observe the two non-escaping local objects.
        let (_, first_end) = span(&hit, 2);
        let (second_start, second_end) = span(&hit, 6);
        let (before_second, after_second) = (
            &part.clean[first_end..second_start],
            &part.clean[second_end..end],
        );
        if [before_second, after_second, get(4), get(8)]
            .iter()
            .any(|piece| contains_name(piece, first) || contains_name(piece, second))
            || macros
                .iter()
                .any(|name| contains_name(&part.clean[start..end], name))
        {
            continue;
        }
        let order = call_order(get(3));
        let companion = call_order(get(5));
        if order.len() != 2
            || order[0] == order[1]
            || companion != [order[1].clone(), order[0].clone()]
            || call_order(get(7)) != order
            || call_order(get(9)) != companion
        {
            continue;
        }
        let placement = locals
            .iter()
            .rev()
            .find(|item| {
                item.end < start
                    && item.type_(&part) == kind
                    && contains_name(get(7), item.name(&part))
                    && declaration(item.name(&part)).is_some()
            })
            .unwrap_or(second_decl);
        let indent = string(get(1));
        let (first_start, _) = span(&hit, 2);
        let edits: Vec<Edit> = vec![
            (
                placement.end,
                placement.end,
                cs(&format!("\n{indent}{} {temp};", string(kind))),
            ),
            (first_start, first_end, cs(&temp)),
            (
                second_start,
                second_end,
                cs(&format!("{} = {temp};\n{indent}{temp}", string(first))),
            ),
            (
                end,
                end,
                cs(&format!("\n{indent}{} = {temp};", string(second))),
            ),
        ];
        out.push((cs(FAMILY), edit(source, &edits)));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "reuse_staged_paired_result.variants" || args.len() != 3 {
        return None;
    }
    let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
    Some(list(&children, |(family, code)| {
        tuple(&[s(family), s(code)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"int f(void) {
    int x1;
    int x2;
    int size;
    int first;
    int second;
    int saved;
    size = initial();
    x1 = size * a() + size * b();
    first = size * b() - size * a();
    x2 = size * a() + size * b();
    saved = size;
    second = size * b() - size * a();
    return x1 + x2 + first + second + saved;
}"#;

    fn run(source: &str, header: &str) -> Vec<(Vec<char>, Vec<char>)> {
        variants(&cs(source), &cs("f"), &cs(header))
    }

    #[test]
    fn stages_both_results_in_one_local() {
        let children = run(SOURCE, "");
        assert_eq!(children.len(), 1);
        let child = string(&children[0].1);
        assert!(child.contains("int size;\n    int stagedResult;"));
        assert!(child.contains(
            "first = size * b() - size * a();\n    x1 = stagedResult;\n    stagedResult ="
        ));
        assert!(child.contains("second = size * b() - size * a();\n    x2 = stagedResult;"));
    }

    #[test]
    fn leaves_escaped_dependent_and_macro_results_alone() {
        assert!(run(
            &SOURCE.replace("size = initial();", "escape(&x1);\n    size = initial();"),
            ""
        )
        .is_empty());
        assert!(run(&SOURCE.replace("int x1;", "volatile int x1;"), "").is_empty());
        assert!(run(
            &SOURCE.replace("first = size * b()", "first = x1 + size * b()"),
            ""
        )
        .is_empty());
        assert!(run(SOURCE, "#define b() (x1++)\n").is_empty());
    }
}
