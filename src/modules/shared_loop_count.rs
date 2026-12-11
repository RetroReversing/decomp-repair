//! Give independently initialized, disjoint loop counts the same register-allocation web.
use super::allocator_call_guards::dominators;
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::equal_value_flow::macros_safe;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, refs, view_with_defines, Decl, IDENT};
use super::local_flow::{disjoint, Flow};
use super::pattern_repairs::{close, group, re, re_m};
use super::zero_argument_repairs::shadowed;
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "shared_loop_count";
const LIMIT: usize = 6;
const PAIR_LIMIT: usize = 16;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 402,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

fn stem(name: &[char]) -> &[char] {
    let end = name.len() - name.iter().rev().take_while(|c| c.is_ascii_digit()).count();
    if end != name.len() && end > 0 && name[end - 1] == '_' {
        &name[..end - 1]
    } else {
        name
    }
}

fn declaration_line(source: &[char], decl: &Decl) -> Option<(usize, usize)> {
    let start = source[..decl.start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let end = source[decl.end..].iter().position(|&c| c == '\n').map_or(source.len(), |i| decl.end + i);
    let spacing = |c: &char| matches!(c, ' ' | '\t' | '\r');
    (source[start..decl.start].iter().all(spacing) && source[decl.end..end].iter().all(spacing))
        .then_some((start, (end + 1).min(source.len())))
}

fn initialized(flow: &Flow, decl: &Decl, dom: &super::allocator_call_guards::Dominators) -> bool {
    let name = decl.name(&flow.part);
    // A decrement or condition assignment cannot stand in for the incoming value.
    flow.nodes.iter().enumerate().any(|(i, init)| {
        !(decl.start <= init.start && init.start < decl.end)
            && init.defines.contains(name)
            && !init.uses.contains(name)
            && flow.nodes.iter().enumerate().all(|(j, node)| {
                !node.uses.contains(name) || dom.get(&j).is_some_and(|set| set.contains(&i))
            })
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _)) = view_with_defines(source, name) else { return vec![] };
    let context = [blank(header), vec!['\n'], blank(source)].concat();
    if re(r"\b(?:asm|__asm|__asm__|setjmp|_setjmp|sigsetjmp|longjmp|__LINE__|__COUNTER__)\b")
        .search(&context, 0).is_some()
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
    {
        return vec![];
    }
    let clean = &part.clean;
    let loop_tests: Vec<_> = re(r"\bwhile\s*\(").find_all(part.body()).iter().filter_map(|m| {
        let open = part.opening + m[1]?;
        close(clean, open, '(', ')').map(|end| (open + 1, end - 1))
    }).collect();
    if loop_tests.len() < 2 {
        return vec![];
    }
    let decls = locals_for(&part);
    let mut counts = Vec::new();
    for decl in &decls {
        if block_path(&part, decl.start) != [part.opening]
            || !matches!(scalar(decl.type_(&part), &context, Some(&cs("mips")), &[]), Some((32, _)))
        {
            continue;
        }
        let sites = refs(&part, decl);
        let tests: Vec<_> = loop_tests.iter().enumerate().filter_map(|(i, &(start, end))| {
            sites.iter().any(|&(pos, _)| start <= pos && pos < end).then_some(i)
        }).collect();
        if !tests.is_empty() {
            counts.push((decl, sites, tests));
        }
    }
    let macro_lines = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b[^\n]*").find_all(&context);
    let prelude_escape = re(r"^\s*#\s*define\s+M2C_\w+[^\n]*(?:[&=;{}]|\+\+|--|\b(?:goto|return|break|continue|asm|longjmp)\b)");
    if macro_lines.iter().any(|m| {
        let line = group(&context, m, 0);
        re(r"##|\\\s*\Z").search(line, 0).is_some() || prelude_escape.search(line, 0).is_some()
    }) {
        return vec![];
    }
    let mut out = Vec::new();
    let mut checked = 0;
    for (i, (keep, _, first_tests)) in counts.iter().enumerate() {
        for (drop, sites, second_tests) in &counts[i + 1..] {
            let names = [keep.name(&part).to_vec(), drop.name(&part).to_vec()];
            if keep.type_(&part) != drop.type_(&part) || stem(&names[0]) != stem(&names[1])
                || second_tests.iter().any(|test| first_tests.contains(test))
            {
                continue;
            }
            // A mention skipped by refs (for example a ternary operand before ':')
            // would survive the rename. Decline before removing the declaration.
            let drop_word: String = escape(&names[1]).iter().collect();
            if re(&format!(r"\b{drop_word}\b")).find_all(part.body()).len() != sites.len() + 1 {
                continue;
            }
            let Some(removal) = declaration_line(source, drop) else { continue };
            let tracked: Vec<_> = names.iter().cloned().chain(
                re(IDENT).find_all(keep.type_(&part)).iter().map(|m| group(keep.type_(&part), m, 0).to_vec())
            ).collect();
            if shadowed(&part, &names[0], &context, Some((keep.start, keep.end)))
                || shadowed(&part, &names[1], &context, Some((drop.start, drop.end)))
                || !macros_safe(source, header, part.body(), &tracked)
                || macro_lines.iter().any(|m| {
                let line = group(&context, m, 0);
                names.iter().any(|n| {
                    let word: String = escape(n).iter().collect();
                    re(&format!(r"\b{word}\b")).search(line, 0).is_some()
                })
            }) {
                continue;
            }
            if checked == PAIR_LIMIT { return out; }
            checked += 1;
            let Ok(Some(flow)) = Flow::build(part.clone(), &[(*keep).clone(), (*drop).clone()]) else { continue };
            let dom = dominators(&flow);
            if !disjoint(&flow, keep, drop) || !initialized(&flow, keep, &dom) || !initialized(&flow, drop, &dom)
                || sites.iter().any(|&(pos, _)| flow.at(pos).is_none())
            {
                continue;
            }
            let mut edits = vec![(removal.0, removal.1, vec![])];
            edits.extend(sites.iter().map(|&(start, end)| (start, end, names[0].clone())));
            out.push((cs(FAMILY), edit(source, &edits)));
            if out.len() == LIMIT { return out; }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "shared_loop_count.variants" {
        return None;
    }
    let (source, name, header) = (text(args[0]), text(args[1]), text(args[2]));
    Some(list(&variants(&source, &name, &header), |(family, code)| tuple(&[s(family), s(code)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void run(int mode) {
    int count;
    int count_2;
#define BYTE 1
    switch (mode) {
    case 0:
        count = get_first();
        if (count > 0) {
            do {
                submit(count - BYTE);
                count = get_first();
            } while (count > 0);
        }
        break;
    case 1:
        count_2 = get_second();
        if (count_2 > 0) {
            do {
                submit(count_2 - BYTE);
                count_2 = get_second();
            } while (count_2 > 0);
        }
        break;
    }
}";

    fn children(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("run"), &cs(header))
    }

    #[test]
    fn shares_independently_initialized_count_webs() {
        let children = children(SOURCE, "");
        assert_eq!(children.len(), 1);
        let child: String = children[0].1.iter().collect();
        assert_eq!(child, SOURCE.replace("    int count_2;\n", "").replace("count_2", "count"));
    }

    #[test]
    fn declines_live_overlap_missing_initialization_and_macros() {
        assert!(children(&SOURCE.replace("submit(count_2 - BYTE);", "submit(count + count_2 - BYTE);"), "").is_empty());
        assert!(children(&SOURCE.replace("        count_2 = get_second();\n", ""), "").is_empty());
        assert!(children(SOURCE, "#define BYTE (count_2++)").is_empty());
        assert!(children(
            &SOURCE.replace("submit(count_2 - BYTE);", "submit(mode ? count_2 : BYTE);"), ""
        ).is_empty());
        assert!(children(
            &SOURCE.replace("submit(count_2 - BYTE);", "submit(M2C_FIELD(count_2));"),
            "#define M2C_FIELD(x) (++x)"
        ).is_empty());
        assert!(children(&SOURCE.replace("submit(count_2 - BYTE);", "submit(&count_2);"), "").is_empty());
        assert!(children(&SOURCE.replace("int count_2;", "volatile int count_2;"), "").is_empty());
        let shadow = SOURCE.replace(
            "                submit(count_2 - BYTE);", "                Count count;\n                submit(count_2 - BYTE);"
        );
        assert!(children(&shadow, "typedef int Count;").is_empty());
        let crossed = SOURCE.replace("    switch (mode)", "    if (mode == 7) goto entered;\n    switch (mode)")
            .replace("                submit(count_2 - BYTE);", "entered:\n                submit(count_2 - BYTE);");
        assert!(children(&crossed, "").is_empty());
    }
}
