//! Inline a selected byte into each arm of a call-result field store, dropping a dead pointer copy at the same time.
//! In a 99-instruction N64 routine, the combined rewrite scored 45 → 0 with SN GCC 2.7.2 at -O1.
//! Removing only the pointer copy scored 318; splitting the store while keeping the copy scored 1076.
use super::arm_block_support::{brace_pairs, indentation, local_declaration, statements};
use super::csource::blank;
use super::integer_repair_support::{address_taken, edit, split_args, view, View, IDENT};
use super::pattern_repairs::{close_paren, group, re, re_m, span};
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "aliased_call_store_arms";
const INTEGER: &str = r"(?:[su](?:8|16|32)|int|short|char)";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 184,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn selected_byte(part: &View, default: Span, branch: Span) -> Option<(Text, Text, Text, Text)> {
    let (start, end) = default;
    let prefix = re(&format!(
        r"({IDENT})\s*=\s*(0x[0-9a-fA-F]{{1,2}}|[0-9]{{1,3}})\s*;\Z"
    ));
    let hit = prefix.match_at(&part.clean[start..end], 0)?;
    let temporary = group(&part.clean[start..end], &hit, 1);
    let literal = span(&hit, 2);
    let (kind, stars) = local_declaration(&part.clean, part.opening, temporary)?;
    if !stars.is_empty() || !(kind == cs("s32") || kind == cs("int")) {
        return None;
    }

    let (start_if, end_if) = branch;
    let statement = &part.clean[start_if..end_if];
    let open = re(r"if\s*\(").match_at(statement, 0)?[1]? - 1;
    let close = close_paren(statement, open)?;
    let selected = re(&format!(
        r"\s*\{{\s*{}\s*=\s*([^;{{}}]+?)\s*;\s*\}}\Z",
        string(temporary)
    ));
    let selection = selected.match_at(&statement[close..], 0)?;
    let load = group(&statement[close..], &selection, 1);
    if re(r"\(*\s*\*\s*\(+\s*(?:u8|unsigned\s+char)\s*\*\s*\)")
        .match_at(load, 0)
        .is_none()
        || re(r"[\w\s()+*/&|.-]+\Z").match_at(load, 0).is_none()
        || re(&format!(r"\+\+|--|\b{IDENT}\s*\("))
            .search(load, 0)
            .is_some()
    {
        return None;
    }

    let (a, b) = span(&selection, 1);
    Some((
        temporary.to_vec(),
        part.source[start + literal.0..start + literal.1].to_vec(),
        part.source[start_if + open + 1..start_if + close - 1].to_vec(),
        part.source[start_if + close + a..start_if + close + b].to_vec(),
    ))
}

// The byte load used to occur before call argument evaluation. Move it into the call only when the
// other arguments are addresses, arrays, or ordinary scalar reads, with no effect to reorder.
fn pure_tail_argument(part: &View, argument: &[char]) -> bool {
    let argument = strip(argument);
    if re(&format!(r"(?&)\s*{IDENT}\Z"))
        .match_at(argument, 0)
        .is_some()
    {
        return true;
    }
    if re(&format!(r"{IDENT}\Z")).match_at(argument, 0).is_none() {
        return false;
    }
    let name = string(argument);
    let ordinary = re(&format!(
        r"\b{INTEGER}\s+{name}\s*(?:\[\s*\d+\s*\])?\s*[;),]"
    ));
    ordinary.search(&part.clean[..part.opening], 0).is_some()
        || ordinary.search(part.body(), 0).is_some()
}

fn call_store(
    part: &View,
    wrapper: Span,
    temporary: &[char],
) -> Option<(usize, usize, Span, Span)> {
    let (start, end) = wrapper;
    let relative = &part.clean[start..end];
    let fenced = re(r"do\s*\{\s*([^;{}]+;)\s*\}\s*while\s*\(\s*0\s*\)\s*;\Z");
    let hit = fenced.match_at(relative, 0)?;
    let (a, b) = span(&hit, 1);
    let store = &relative[a..b];
    let call = re(&format!(r"([^=]+?)\s*=\s*{IDENT}\s*\(")).match_at(store, 0)?;
    let open = call[1]? - 1;
    let close = close_paren(store, open)?;
    if strip(&store[close..]) != [';'] {
        return None;
    }
    let args = &store[open + 1..close - 1];
    let ranges = split_args(args);
    let ((first, last), tail) = ranges.split_first()?;
    if strip(&args[*first..*last]) != temporary
        || !tail
            .iter()
            .all(|&(a, b)| pure_tail_argument(part, &args[a..b]))
    {
        return None;
    }
    Some((
        start + a,
        start + b,
        span(&call, 1),
        (open + 1 + *first, open + 1 + *last),
    ))
}

fn indirect_field_base(lhs: &[char], alias: &[char]) -> Option<Span> {
    let name = string(alias);
    if lhs.first() != Some(&'*')
        || re(r"[\w() \t+*]+\Z").match_at(lhs, 0).is_none()
        || re(&format!(r"\b{name}\s*\(")).search(lhs, 0).is_some()
    {
        return None;
    }
    let words = re(&format!(r"\b{IDENT}")).find_all(lhs);
    let mut base = None;
    for word in words {
        let value = group(lhs, &word, 0);
        if value == alias && base.is_none() {
            base = Some(span(&word, 0));
        } else if !matches!(
            string(value).as_str(),
            "int" | "s32" | "u32" | "void" | "char" | "s8" | "u8"
        ) {
            return None;
        }
    }
    base
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    if re(r"\bdo\s*\{").search(part.body(), 0).is_none() {
        return vec![];
    }
    if re(r"\b(?:goto|switch|volatile|asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__)\b")
        .search(&part.clean, 0)
        .is_some()
    {
        return vec![];
    }
    let Some(Some(blocks)) = brace_pairs(&part.clean, part.opening as isize, part.end as isize)
    else {
        return vec![];
    };
    let context = [blank(header), part.clean[..part.opening].to_vec()].concat();
    let defines = re_m(&format!(r"^[ \t]*#\s*define\s+({IDENT})\b"));
    let macros: Vec<_> = defines
        .find_all(&context)
        .into_iter()
        .map(|hit| string(group(&context, &hit, 1)))
        .collect();
    let mut out = vec![];
    for (opening, closing) in blocks {
        let Some(siblings) = statements(&part.clean, (opening + 1) as isize, closing as isize)
        else {
            continue;
        };
        for triple in siblings.windows(3) {
            let Some((temporary, literal, condition, loaded)) =
                selected_byte(&part, triple[0], triple[1])
            else {
                continue;
            };
            let temporary_name = string(&temporary);
            if re(&format!(r"\b{temporary_name}\b"))
                .find_all(part.body())
                .len()
                != 4
            {
                continue;
            }
            let Some((start, end, (lhs_start, lhs_end), (arg_start, arg_end))) =
                call_store(&part, triple[2], &temporary)
            else {
                continue;
            };
            let statement = &part.clean[start..end];
            let lhs = &statement[lhs_start..lhs_end];
            let default_start = triple[0].0;
            let window_end = triple[2].1;
            for &(copy_start, copy_end) in siblings.iter().take_while(|&&(a, _)| a < default_start)
            {
                let copy = &part.clean[copy_start..copy_end];
                let assign = re(&format!(r"({IDENT})\s*=\s*({IDENT})\s*;\Z"));
                let Some(hit) = assign.match_at(copy, 0) else {
                    continue;
                };
                let alias = group(copy, &hit, 1);
                let object = group(copy, &hit, 2);
                let Some((base_start, base_end)) = indirect_field_base(lhs, alias) else {
                    continue;
                };
                let Some(alias_type) = local_declaration(&part.clean, part.opening, alias) else {
                    continue;
                };
                if alias == object
                    || alias_type.1.is_empty()
                    || local_declaration(&part.clean, part.opening, object).as_ref()
                        != Some(&alias_type)
                    || address_taken(part.body(), object)
                {
                    continue;
                }
                let alias_name = string(alias);
                let object_name = string(object);
                if re(&format!(r"\b{alias_name}\b"))
                    .find_all(part.body())
                    .len()
                    != 3
                    || re(&format!(r"\b{object_name}\b"))
                        .search(&part.clean[copy_end..window_end], 0)
                        .is_some()
                    || re(r"/\*|//")
                        .search(&source[copy_start..window_end], 0)
                        .is_some()
                    || macros.iter().any(|m| {
                        re(&format!(r"\b{m}\b"))
                            .search(&part.clean[copy_start..window_end], 0)
                            .is_some()
                    })
                {
                    continue;
                }
                let make_store = |value: Text| {
                    string(&edit(
                        &source[start..end],
                        &[
                            (
                                lhs_start + base_start,
                                lhs_start + base_end,
                                object.to_vec(),
                            ),
                            (arg_start, arg_end, value),
                        ],
                    ))
                };
                let Some(indent) = indentation(source, default_start as isize) else {
                    continue;
                };
                let indent = string(&indent);
                let replacement =
                    format!(
                    "if ({}) {{\n{indent}    {}\n{indent}}} else {{\n{indent}    {}\n{indent}}}",
                    string(&condition), make_store(loaded.clone()), make_store(literal.clone())
                );
                out.push((
                    FAMILY.to_owned(),
                    edit(
                        source,
                        &[
                            (copy_start, copy_end, vec![]),
                            (default_start, window_end, cs(&replacement)),
                        ],
                    ),
                ));
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt;
    (name == "aliased_call_store_arms.variants" && args.len() == 3).then(|| {
        let children = variants(
            &fmt::text(args[0]),
            &fmt::text(args[1]),
            &fmt::text(args[2]),
        );
        fmt::list(&children, |(family, child)| {
            fmt::tuple(&[fmt::s(&cs(family)), fmt::s(child)])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "void example(s32 mode, s32 arg) {
    void *obj;
    void *alias;
    s32 extra[3];
    s32 index;
    obj = acquire();
    if (obj) {
        alias = obj;
        extra[0] = arg;
        index = 1;
        if (mode >= 12) {
            index = *((u8 *) (table + mode / 10));
        }
        do {
            *((s32 **) (((char *) alias) + 0x14)) = allocate(index, &state, extra, arg);
        } while (0);
    }
}
";

    #[test]
    fn puts_the_call_and_direct_store_into_both_arms() {
        let children = variants(&cs(BEFORE), &cs("example"), &[]);
        assert_eq!(children.len(), 1);
        let child = string(&children[0].1);
        assert!(child.contains("if (mode >= 12) {"));
        let site = "*((s32 **) (((char *) obj) + 0x14)) = allocate(";
        assert!(child.contains(&format!(
            "{site}*((u8 *) (table + mode / 10)), &state, extra, arg);"
        )));
        assert!(child.contains(&format!("{site}1, &state, extra, arg);")));
        assert!(!child.contains("alias = obj;"));
    }

    #[test]
    fn declines_reassigned_or_escaping_pointers_and_effectful_arguments() {
        for before in [
            BEFORE.replace("extra[0] = arg;", "obj = next();"),
            BEFORE.replace("extra[0] = arg;", "escape(&obj);"),
            BEFORE.replace("extra[0] = arg;", "keep(alias);"),
            BEFORE.replace("extra, arg);", "extra, next());"),
            BEFORE.replace("table + mode / 10", "table + next()"),
        ] {
            assert!(
                variants(&cs(&before), &cs("example"), &[]).is_empty(),
                "{before}"
            );
        }
    }
}
