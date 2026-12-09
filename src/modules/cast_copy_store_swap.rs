//! Transpose two nearby word copies between distinct global arrays while keeping
//! each load paired with its original destination. A 30-instruction MIPS routine
//! matched after this change, which let the compiler schedule its loads differently.
use super::csource::sub;
use super::integer_repair_support::{edit, view, view_cached, View, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::run_weight_scope::block_statements;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "cast_copy_store_swap";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 110,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

#[derive(Clone)]
struct Copy {
    start: usize,
    end: usize,
    dest: String,
    src: String,
    offset: u32,
}

fn copies(part: &View) -> Vec<Option<Copy>> {
    let word = r"(?:s32|u32|int|f32|float)";
    let offset = r"(0[xX][0-9a-fA-F]+|0|[1-9][0-9]*)";
    // The extra parentheses are optional in the common casted byte-offset spelling.
    let pat = re(&format!(
        r"^\(?\s*\*\s*\(\s*{word}\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*\(?\s*({IDENT})\s*\)?\s*\+\s*\(?\s*{offset}\s*\)?\s*\)\s*\)?\s*=\s*(?:\(\s*{word}\s*\)\s*)?\(*\s*\(\s*\(\s*{IDENT}\s*\*\s*\)\s*({IDENT})\s*\)\s*->\s*{IDENT}\s*\)*\s*;\Z"
    ));
    block_statements(&part.clean, part.opening + 1, part.end - 1)
        .into_iter()
        .map(|(start, end, compound)| {
            if compound {
                return None;
            }
            let text = &part.clean[start..end];
            let m = pat.match_at(text, 0)?;
            let dest: String = group(text, &m, 1).iter().collect();
            let offs: String = group(text, &m, 2).iter().collect();
            let src: String = group(text, &m, 3).iter().collect();
            let offset = if offs.starts_with("0x") || offs.starts_with("0X") {
                u32::from_str_radix(&offs[2..], 16).ok()?
            } else {
                offs.parse().ok()?
            };
            (dest != src && offset <= u32::MAX - 4).then_some(Copy {
                start,
                end,
                dest,
                src,
                offset,
            })
        })
        .collect()
}

fn array_is_unshadowed(part: &View, name: &str, before: usize) -> bool {
    let declaration = re(&format!(
        r"\bextern\s+(?:char|s8|u8)\s+{name}\s*\[\s*\]\s*;"
    ));
    if declaration.search(&part.clean[..part.opening], 0).is_none() {
        return false;
    }
    // Earlier uses in this spelling are cast expressions, so they cannot be
    // declarations. Reject other spellings to avoid accepting local aliases.
    let cast = re(&format!(r"\(\s*{IDENT}\s*\*\s*\)\s*\(?\s*{name}\s*\)"));
    let prefix = &part.clean[part.opening + 1..before];
    re(&format!(r"\b{name}\b"))
        .search(&sub(&cast, prefix, &[]), 0)
        .is_none()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let function = super::csource::find(source, name).unwrap();
    // Require an argument-free function so neither array can name a parameter.
    if re(r"\(\s*(?:void\s*)?\)\s*\Z")
        .search(&part.clean[function.0..part.opening], 0)
        .is_none()
    {
        return vec![];
    }
    // Distinct array objects cannot overlap under ordinary C linkage. Ignore
    // explicit symbol aliases, including file-scope ones.
    if re(r"\b(?:volatile|asm|__asm__|__attribute__|__declspec)\b|(?m)^\s*#\s*pragma\b")
        .search(&part.clean, 0)
        .is_some()
    {
        return vec![];
    }
    if re(r"\bgoto\b")
        .search(&part.clean[function.0..part.end], 0)
        .is_some()
    {
        return vec![];
    }
    let definitions = re(r"(?m)^\s*#\s*define\s+([A-Za-z_]\w*)");
    let macros = finditer(&definitions, &part.clean, 0, part.opening);
    let statements = view_cached(&part, FAMILY, || copies(&part));
    let mut out = Vec::new();
    for i in 0..statements.len() {
        for width in [2, 3] {
            let Some(window) = statements.get(i..i + width) else {
                continue;
            };
            let Some(run) = window
                .iter()
                .map(Option::as_ref)
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let (first, last) = (run[0], run[width - 1]);
            if run
                .iter()
                .any(|copy| copy.dest != first.dest || copy.src != first.src)
                || run.iter().enumerate().any(|(i, copy)| {
                    run[..i]
                        .iter()
                        .any(|other| copy.offset.abs_diff(other.offset) < 4)
                })
                || !array_is_unshadowed(&part, &first.dest, first.start)
                || !array_is_unshadowed(&part, &first.src, first.start)
            {
                continue;
            }
            let text = &part.clean[first.start..last.end];
            if macros.iter().any(|m| {
                let macro_name: String = group(&part.clean, m, 1).iter().collect();
                re(&format!(r"\b{macro_name}\b")).search(text, 0).is_some()
            }) {
                continue;
            }
            out.push((
                cs(FAMILY),
                edit(
                    source,
                    &[
                        (
                            first.start,
                            first.end,
                            source[last.start..last.end].to_vec(),
                        ),
                        (
                            last.start,
                            last.end,
                            source[first.start..first.end].to_vec(),
                        ),
                    ],
                ),
            ));
            if out.len() == LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_copy_store_swap.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRELUDE: &str = "extern char dst[];\nextern char src[];\nvoid copy(void) {\n";
    const FIRST: &str = "(*(s32 *)((s8 *)(dst) + (8))) = (s32) (((View *) src)->later);";
    const MIDDLE: &str = "(*(s32 *)((s8 *)(dst) + (0xC))) = (s32) (((View *) src)->middle);";
    const LAST: &str = "(*(s32 *)((s8 *)(dst) + (4))) = (s32) (((View *) src)->earlier);";

    #[test]
    fn transposes_whole_copies_across_a_third_copy() {
        let before = format!("{PRELUDE}    {FIRST} {MIDDLE}\n    {LAST}\n}}");
        let after = format!("{PRELUDE}    {LAST} {MIDDLE}\n    {FIRST}\n}}");
        let out = variants(&cs(&before), &cs("copy"));
        assert!(out.contains(&(cs(FAMILY), cs(&after))));
    }

    #[test]
    fn rejects_aliases_overlap_shadowing_and_control_flow() {
        let overlapping = LAST.replace("(4)", "(9)");
        let same_array = LAST.replace("src", "dst");
        for body in [
            format!("{FIRST} {overlapping}"),
            format!("{FIRST} {same_array}"),
            format!("char *src = dst; {FIRST} {LAST}"),
            format!("char (*src)[16] = (void *) dst; {FIRST} {LAST}"),
            format!("{FIRST} reset(); {LAST}"),
            format!("if (ready) {FIRST} {LAST}"),
        ] {
            assert!(
                variants(&cs(&format!("{PRELUDE}{body}}}")), &cs("copy")).is_empty(),
                "{body}"
            );
        }
    }

    #[test]
    fn does_not_reorder_volatile_members_or_explicit_aliases() {
        for declaration in [
            "typedef struct { volatile s32 later; s32 earlier; } View;",
            "extern char src[] __attribute__((alias(\"dst\")));",
        ] {
            let source = format!("{declaration}\n{PRELUDE}{FIRST} {LAST}}}");
            assert!(variants(&cs(&source), &cs("copy")).is_empty());
        }
    }
}
