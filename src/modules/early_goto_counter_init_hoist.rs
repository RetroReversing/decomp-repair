//! A counter reset just after an early-exit guard can fill a legacy compiler's branch delay slot.
use super::allocator_call_guards::dominators;
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::equal_value_flow::macros_safe;
use super::integer_repair_support::{edit, locals_for, view_with_defines, View, IDENT};
use super::local_flow::{Flow, Node};
use super::pattern_repairs::{close, group, re, re_m, rstrip, span};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "early_goto_counter_init_hoist";
const LIMIT: usize = 8;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 401,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

fn position(flow: &Flow, at: usize) -> Option<usize> {
    flow.nodes.iter().position(|node| node.start <= at && at < node.end)
}

fn plain_pointer(part: &View, name: &[char], before: usize) -> bool {
    let name: String = escape(name).iter().collect();
    let decl = re(&format!(
        r"\b(?:(?:(?:unsigned|signed)\s+)?char|[su]8|[su]16|[su]32|int|void)\s*\*\s*{name}\s*(?=[=;])"
    ));
    let start = part.opening + 1;
    let path = block_path(part, before);
    let all = decl.find_all(part.body());
    all.len() == 1 && all[0][0].is_some_and(|at| {
        let at = at + start;
        at < before
            && path.starts_with(&block_path(part, at))
            && rstrip(&part.clean[start..at]).last().is_none_or(|c| matches!(c, ';' | '{' | '}'))
    })
}

fn standalone_line(source: &[char], start: usize, end: usize) -> Option<(usize, usize)> {
    let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |at| at + 1);
    let next = source[end..].iter().position(|&c| c == '\n').map_or(source.len(), |at| end + at);
    let spacing = |c: &char| matches!(c, ' ' | '\t' | '\r');
    (source[line..start].iter().all(spacing) && source[end..next].iter().all(spacing))
        .then_some((line, (next + 1).min(source.len())))
}

fn only_successor(node: &Node, target: usize) -> bool {
    node.successors.len() == 1 && node.successors.contains(&target)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let context = [blank(header), vec!['\n'], blank(source)].concat();
    if re(r"\b(?:asm|__asm|__asm__|setjmp|_setjmp|sigsetjmp|longjmp)\b").search(clean, 0).is_some()
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || re(r"\b(?:__LINE__|__COUNTER__)\b").search(&context, 0).is_some()
    {
        return vec![];
    }
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b[^\n]*").find_all(&context);
    let prelude_escape = re(
        r"^\s*#\s*define\s+M2C_\w+[^\n]*(?:[&=;{}]|\b(?:goto|return|break|continue|asm|longjmp)\b)",
    );
    let guards = re_m(r"^([ \t]*)if[ \t]*\(");
    let jump = re(&format!(r"\A\s*\{{\s*goto\s+({IDENT})\s*;\s*\}}"));
    let head = re(&format!(
        r"\A\s*(?:(({IDENT})\s*=\s*({IDENT})\s*;)\s*)?(({IDENT})\s*=\s*0\s*;)\s*do\s*\{{"
    ));
    let locals = locals_for(&part);
    let mut out = Vec::new();
    let base = part.opening + 1;
    for guard in guards.find_all(part.body()) {
        let start = base + span(&guard, 1).1;
        let open = base + span(&guard, 0).1 - 1;
        if !matches!(rstrip(&clean[base..start]).last(), None | Some(';' | '{' | '}')) {
            continue;
        }
        let Some(end) = close(clean, open, '(', ')') else { continue };
        let Some(arm) = jump.match_at(&clean[end..part.end], 0) else { continue };
        let label = group(&clean[end..part.end], &arm, 1);
        let jump_at = end + span(&arm, 1).0;
        let after = end + span(&arm, 0).1;
        let Some(head_match) = head.match_at(&clean[after..part.end], 0) else { continue };
        let tail = &clean[after..part.end];
        let counter = group(tail, &head_match, 5);
        let Some(decl) = locals.iter().find(|decl| {
            decl.name(&part) == counter
                && decl.end < start
                && block_path(&part, decl.start) == [part.opening]
                && re(r"\A(?:s32|u32|int|unsigned(?:\s+int)?|signed\s+int)\Z")
                    .match_at(decl.type_(&part), 0)
                    .is_some()
        }) else { continue };
        let counter_text: String = escape(counter).iter().collect();
        let type_text: String = decl.type_(&part).iter().collect();
        let reset = span(&head_match, 4);
        let reset_start = after + reset.0;
        let reset_end = after + reset.1;
        let Some((line_start, line_end)) = standalone_line(source, reset_start, reset_end) else { continue };
        let copy = head_match[2].map(|at| after + at);
        let mut tracked = vec![counter.to_vec(), label.to_vec()];
        let counter_type = decl.type_(&part);
        tracked.extend(re(IDENT).find_all(counter_type).iter().map(|m| group(counter_type, m, 0).to_vec()));
        if let Some(at) = copy {
            let dst = group(tail, &head_match, 2);
            let src = group(tail, &head_match, 3);
            if dst == counter || src == counter || !plain_pointer(&part, dst, at) || !plain_pointer(&part, src, at) {
                continue;
            }
            tracked.extend([dst.to_vec(), src.to_vec()]);
        }
        if !macros_safe(source, header, part.body(), &tracked)
            || definitions.iter().any(|m| {
                let line = group(&context, m, 0);
                re(&format!(r"\b{counter_text}\b|##|\\\s*\Z")).search(line, 0).is_some()
                    || prelude_escape.search(line, 0).is_some()
            })
            || re(&format!(r"\btypedef\b[^;]*\b(?:const|volatile|_Atomic)\b[^;]*\b{type_text}\s*;"))
                .search(&context, 0)
                .is_some()
        {
            continue;
        }
        let do_open = after + span(&head_match, 0).1 - 1;
        let Some(do_end) = close(clean, do_open, '{', '}') else { continue };
        let Some(test) = re(r"\A\s*while\s*\(").match_at(&clean[do_end..part.end], 0) else { continue };
        let test_at = do_end + span(&test, 0).1;
        // Use the directive-blanked view. The only tracked local is ordinary and unescaped.
        let Ok(Some(flow)) = Flow::build(part.clone(), std::slice::from_ref(decl)) else { continue };
        let (Some(guard_node), Some(goto_node), Some(reset_node), Some(loop_test), Some(fallthrough)) = (
            position(&flow, open + 1), position(&flow, jump_at), position(&flow, reset_start),
            position(&flow, test_at), position(&flow, copy.unwrap_or(reset_start)),
        ) else { continue };
        let Some((_, exit)) = flow.labels.iter().find(|(text, _)| text == label) else { continue };
        if flow.nodes[guard_node].uses.contains(counter)
            || flow.nodes[guard_node].successors.iter().copied().collect::<Vec<_>>() != {
                let mut edges = vec![goto_node, fallthrough];
                edges.sort_unstable();
                edges
            }
            || !only_successor(&flow.nodes[goto_node], *exit)
            || flow.nodes[*exit].live.contains(counter)
            || (copy.is_some() && !only_successor(&flow.nodes[fallthrough], reset_node))
            || !flow.nodes[reset_node].defines.contains(counter)
            || !flow.nodes[loop_test].uses.contains(counter)
        {
            continue;
        }
        let dom = dominators(&flow);
        if !dom.get(&reset_node).is_some_and(|set| set.contains(&guard_node))
            || !dom.get(&loop_test).is_some_and(|set| set.contains(&reset_node))
        {
            continue;
        }
        let indent = group(part.body(), &guard, 1);
        let moved: Text = source[reset_start..reset_end].iter().copied()
            .chain(std::iter::once('\n')).chain(indent.iter().copied()).collect();
        out.push((cs(FAMILY), edit(source, &[(start, start, moved), (line_start, line_end, vec![])])));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "early_goto_counter_init_hoist.variants" {
        return None;
    }
    let (source, name, header) = (text(args[0]), text(args[1]), text(args[2]));
    Some(list(&variants(&source, &name, &header), |(family, code)| tuple(&[s(family), s(code)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "int pick(unsigned char *base, int limit) {
    unsigned char *p;
    unsigned char *entry = base;
    int i;
    if (limit <= 0) {
        goto done;
    }
    p = entry;
    i = 0;
    do {
        p[i] = i;
        i += 1;
    } while (i < limit);
done:
    return 0;
}";

    fn proposals(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("pick"), &cs(header))
    }

    #[test]
    fn moves_only_the_reset_and_allows_a_later_redefinition() {
        let source = ROOT.replace("    return 0;", "    i = 5;\n    return i;");
        let expected = source.replace("    i = 0;\n", "").replace("    if (limit", "    i = 0;\n    if (limit");
        assert_eq!(proposals(&source, ""), vec![(cs(FAMILY), cs(&expected))]);
        let no_copy = ROOT.replace("    p = entry;\n", "").replace("p[i]", "base[i]");
        assert_eq!(proposals(&no_copy, "").len(), 1);
    }

    #[test]
    fn declines_live_exit_dependent_copy_and_addressed_counter() {
        for source in [
            ROOT.replace("    int i;", "    int i;\n    i = 7;").replace("    return 0;", "    return i;"),
            ROOT.replace("    p = entry;", "    p = i;"),
            ROOT.replace("    p[i] = i;", "    p[i] = i;\n        observe(&i);"),
        ] {
            assert!(proposals(&source, "").is_empty(), "{source}");
        }
    }

    #[test]
    fn declines_macro_hidden_use_and_incoming_loop_label() {
        let hidden = ROOT.replace("    return 0;", "    return READ_INDEX;");
        assert!(proposals(&hidden, "#define READ_INDEX i").is_empty());
        let escaped = ROOT.replace("    return 0;", "    return M2C_FIELD(i, int, 0);");
        assert!(proposals(&escaped, "#define M2C_FIELD(expr, type, offset) observe(&(expr))").is_empty());
        let qualified = ROOT.replace("int i;", "s32 i;");
        assert!(proposals(&qualified, "#define s32 volatile int").is_empty());
        let line = ROOT.replace("limit <= 0", "limit <= __LINE__");
        assert!(proposals(&line, "").is_empty());
        let entering = ROOT.replace("    if (limit", "    if (base) goto inside;\n    if (limit")
            .replace("        p[i]", "inside:\n        p[i]");
        assert!(proposals(&entering, "").is_empty());
        let shadow = ROOT.replace("        p[i] = i;", "        { int i; p[i] = i; }");
        assert!(proposals(&shadow, "").is_empty());
    }
}
