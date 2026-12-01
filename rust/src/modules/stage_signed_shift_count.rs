//! Give a signed right shift a loop-invariant count so legacy GCC can
//! preserve it through combine and fold the count during register allocation.
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_signed_shift_count";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn top_level(text: &[char]) -> bool {
    text.iter().filter(|&&c| c == '{').count() == text.iter().filter(|&&c| c == '}').count()
}

fn string(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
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
    let body = part.body();
    let base = part.opening + 1;
    let locals = locals_for(&part);
    let assignment = re_m(&format!(
        r"^[ \t]+({IDENT})\s*=\s*(?:\(\s*({IDENT})\s*>>\s*(8|0x0*8)\s*\)\s*&(?!&)\s*(255|0x[fF][fF])|({IDENT})\s*>>\s*(8|0x0*8))\s*;"
    ));
    let loop_re = re_m(r"^([ \t]*)for[ \t]*\(");
    let macro_context = cs(&string(&context).replace("\\\n", " "));
    let macros = re_m(&format!(
        r"^[ \t]*#\s*define[ \t]+{IDENT}(?:\(([^)\n]*)\))?([^\n]*)"
    ))
    .find_all(&macro_context);
    let count_name = (0..)
        .map(|index| {
            if index == 0 {
                "shiftCount".to_string()
            } else {
                format!("shiftCount{index}")
            }
        })
        .find(|candidate| {
            re(&format!(r"\b{candidate}\b"))
                .search(&context, 0)
                .is_none()
        })
        .unwrap();
    let mut variants = Vec::new();
    for hit in assignment.find_all(body) {
        let result = group(body, &hit, 1);
        let masked = hit[8].is_some();
        let operand = group(body, &hit, if masked { 2 } else { 5 });
        let count = group(body, &hit, if masked { 3 } else { 6 });
        let Some(decl) = locals.iter().find(|d| {
            d.name(&part) == result
                && re(r"\A(?:[su]16|[su]32|short|int)\Z")
                    .search(d.type_(&part), 0)
                    .is_some()
        }) else {
            continue;
        };
        if !top_level(&part.clean[base..decl.start])
            || !locals.iter().any(|d| {
                d.name(&part) == operand
                    && re(r"\A(?:int|s32)\Z").search(d.type_(&part), 0).is_some()
            })
        {
            continue;
        }

        let (assign_start, assign_end) = span(&hit, 0);
        let Some(loop_hit) = loop_re
            .find_all(&body[..assign_start])
            .into_iter()
            .find(|m| {
                let (at, paren_end) = span(m, 0);
                if !top_level(&body[..at])
                    || !matches!(
                        body[..at].iter().rev().find(|c| !c.is_whitespace()),
                        Some(';' | '}')
                    )
                {
                    return false;
                }
                let Some(end) = close(body, paren_end - 1, '(', ')') else {
                    return false;
                };
                let opening = (end + 1..body.len()).find(|&i| !body[i].is_whitespace());
                opening
                    .filter(|&i| body[i] == '{')
                    .and_then(|i| close(body, i, '{', '}'))
                    .is_some_and(|end| assign_end < end)
            })
        else {
            continue;
        };
        let loop_start = loop_hit[0].unwrap();
        let indent = string(group(body, &loop_hit, 1));

        let mut edits: Vec<Edit> = vec![
            (
                decl.end,
                decl.end,
                cs(&format!("\n{indent}int {count_name};")),
            ),
            (
                base + loop_start,
                base + loop_start,
                cs(&format!("{indent}{count_name} = {};\n", string(count))),
            ),
        ];
        if masked {
            // Cast each visible store so removing the mask preserves its value
            // even when the destination type cannot be resolved.
            let result_name = string(result);
            let refs = re(&format!(r"\b{result_name}\b"));
            if macros.iter().any(|m| {
                let formal = if m[2].is_some() {
                    string(group(&macro_context, m, 1))
                } else {
                    String::new()
                };
                if group(&macro_context, m, 2)
                    .windows(2)
                    .any(|pair| pair == ['#', '#'])
                {
                    return true;
                }
                !formal.split(',').any(|f| f.trim() == result_name)
                    && refs.search(group(&macro_context, m, 2), 0).is_some()
            }) {
                continue;
            }
            let store = re_m(&format!(
                r"^[ \t]+{IDENT}(?:(?:->|\.){IDENT}|\[[^\]\n]+\])+[ \t]*=[ \t]*({result_name})[ \t]*;"
            ));
            let stores = store.find_all(body);
            if stores.is_empty()
                || refs.find_all(body).len() != stores.len() + 2
                || stores.iter().any(|m| m[0].unwrap() < assign_end)
            {
                continue;
            }
            for m in stores {
                let (start, end) = span(&m, 1);
                edits.push((
                    base + start,
                    base + end,
                    cs(&format!("(unsigned char){result_name}")),
                ));
            }
            let start = assign_start
                + body[assign_start..assign_end]
                    .iter()
                    .position(|c| !c.is_whitespace())
                    .unwrap();
            edits.push((
                base + start,
                base + assign_end,
                cs(&format!(
                    "{result_name} = {} >> {count_name};",
                    string(operand)
                )),
            ));
        } else {
            let (start, end) = span(&hit, 6);
            edits.push((base + start, base + end, cs(&count_name)));
        }
        variants.push((cs(FAMILY), edit(source, &edits)));
        if variants.len() == 4 {
            break;
        }
    }
    variants
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match (name, args) {
        ("stage_signed_shift_count.variants", [source, function, header, ..]) => Some(list(
            &variants(&text(source), &text(function), &text(header)),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void quad(Vtx *v, int n) {\n    int product;\n    s16 alpha;\n    for (i = 0; i < n; ++i) {\n        product = weights[i];\n        alpha = (product >> 8) & 255;\n        v->rgba[3] = alpha;\n        v++;\n    }\n}\n";

    fn run(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("quad"), &cs(header))
    }

    #[test]
    fn stages_count_and_keeps_mask_semantics_at_stores() {
        let children = run(SOURCE, "");
        assert_eq!(children.len(), 1);
        let child = string(&children[0].1);
        assert!(child.contains("int shiftCount;\n    shiftCount = 8;\n    for"));
        assert!(child.contains("alpha = product >> shiftCount;"));
        assert!(child.contains("v->rgba[3] = (unsigned char)alpha;"));
    }

    #[test]
    fn handles_a_plain_shift_without_narrowing_other_reads() {
        let children = run(&SOURCE.replace("(product >> 8) & 255", "product >> 8"), "");
        assert_eq!(children.len(), 1);
        let child = string(&children[0].1);
        assert!(child.contains("alpha = product >> shiftCount;"));
        assert!(child.contains("v->rgba[3] = alpha;"));
    }

    #[test]
    fn skips_untracked_reads_and_jumps() {
        assert!(run(&SOURCE.replace("v++;", "observe(alpha); v++;"), "").is_empty());
        assert!(run(&SOURCE.replace("v++;", "goto done;"), "").is_empty());
        assert!(run(SOURCE, "#define consume() observe(alpha)\n").is_empty());
        assert_eq!(run(SOURCE, "#define identity(alpha) (alpha)\n").len(), 1);
        assert_eq!(run(SOURCE, "#define WHITE 255\n").len(), 1);
        assert!(run(SOURCE, "#define CAPTURE alpha\n").is_empty());
        assert!(run(&SOURCE.replace("    for", "    if (n)\n    for"), "").is_empty());
    }
}
