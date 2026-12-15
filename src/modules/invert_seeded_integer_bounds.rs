//! Invert the initial selection of two integer bounds without changing which value is lower or higher.
use super::case_temporary_repairs::depth_at;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "invert_seeded_integer_bounds";
const NORMALIZE: &str = "normalize_seeded_integer_bounds";
const KIND: &str = r"[su](?:8|16|32)";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, NORMALIZE],
    needs: &["source", "name", "header"],
    order: 98,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn integer_kind(text: &[char]) -> (char, u8) {
    (
        text[0],
        text[1..].iter().collect::<String>().parse().unwrap_or(0),
    )
}

fn bounds(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let local = re_m(&format!(r"^[ \t]*({KIND})[ \t]+({IDENT})\s*;"));
    let aggregate = re_m(&format!(
        r"^[ \t]*(?:union|struct)\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;"
    ));
    let member = re(&format!(r"(?<!\w)({KIND})\s+({IDENT})\s*;"));
    let macros = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    let macro_names: BTreeSet<Text> = macros
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    let body = part.body();
    let start = part.opening + 1;
    let mut bindings = BTreeMap::new();
    for hit in local.find_all(body) {
        let variable = group(body, &hit, 2).to_vec();
        let at = span(&hit, 0).0;
        let kind = integer_kind(group(body, &hit, 1));
        // A repeated declaration could shadow the function-level binding.
        let kind = (depth_at(body, 0, at) == 0).then_some(kind);
        bindings
            .entry(variable)
            .and_modify(|value| *value = None)
            .or_insert(kind);
    }
    for hit in aggregate.find_all(body) {
        let base = group(body, &hit, 2);
        let fields = group(body, &hit, 1);
        if depth_at(body, 0, span(&hit, 0).0) != 0
            || re(r"\b(?:volatile|_Atomic)\b").search(fields, 0).is_some()
        {
            continue;
        }
        for field in member.find_all(fields) {
            let key = [base, &['.'], group(fields, &field, 2)].concat();
            let kind = integer_kind(group(fields, &field, 1));
            bindings
                .entry(key)
                .and_modify(|value| *value = None)
                .or_insert(Some(kind));
        }
    }

    let lvalue = format!(r"{IDENT}(?:\.{IDENT})?");
    let prefix = format!(
        r"(?<=[;{{}}:])\s*({lvalue})[ \t]*=[ \t]*({IDENT})[ \t]*;\s*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;\s*if\s*\(\s*"
    );
    let forward = re_m(&format!(
        r"{prefix}\3\s*<\s*\1\s*\)\s*\{{\s*\3\s*=\s*\1\s*;\s*\1\s*=\s*\4\s*;\s*\}}"
    ));
    let reversed = re_m(&format!(
        r"{prefix}\4\s*<\s*\2\s*\)\s*\{{\s*\1\s*=\s*\4\s*;\s*\3\s*=\s*\2\s*;\s*\}}"
    ));
    let identifier = re(IDENT);
    let mut children = Vec::new();
    let mut high_first = Vec::new();
    let mut normalized = Vec::new();
    let matches =
        [(&forward, false), (&reversed, true)]
            .into_iter()
            .flat_map(|(pattern, reverse)| {
                finditer(pattern, clean, start, part.end)
                    .into_iter()
                    .take(64)
                    .map(move |hit| (hit, reverse))
            });
    for (hit, reverse) in matches {
        if (!reverse && children.len() == 16) || (reverse && normalized.len() == 16) {
            continue;
        }
        let (a, b) = span(&hit, 0);
        let [low, first, high, second] = [1, 2, 3, 4].map(|i| group(clean, &hit, i));
        let low_base = low.split(|&c| c == '.').next().unwrap_or(low);
        let variables = [low_base, first, high, second];
        if variables.iter().copied().collect::<BTreeSet<_>>().len() != 4
            || variables.iter().any(|var| macro_names.contains(*var))
            || identifier
                .find_all(low)
                .iter()
                .any(|m| macro_names.contains(group(low, m, 0)))
            || source[a..b] != clean[a..b]
        {
            continue;
        }
        let [Some(Some(lo)), Some(Some(x)), Some(Some(hi)), Some(Some(y))] =
            [low, first, high, second].map(|variable| bindings.get(variable))
        else {
            continue;
        };
        if ![lo, hi].into_iter().all(|out| {
            [x, y]
                .into_iter()
                .all(|input| out.0 == input.0 && out.1 >= input.1)
        }) {
            continue;
        }
        // Reject address escapes and names redeclared as another type or in a nested scope.
        if variables.iter().any(|variable| {
            let variable: String = variable.iter().collect();
            re(&format!(r"(?<!&)&(?!&)\s*\(?\s*{variable}\b")).search(body, 0).is_some()
                || re_m(&format!(r"^[ \t]*(?:volatile\s+|const\s+|unsigned\s+|signed\s+)?[A-Za-z_]\w*\s+{variable}\s*(?:[=;\[])"))
                    .find_all(body).len() > 1
        }) {
            continue;
        }
        let original: String = source[a..b].iter().collect();
        let prefix: String = original.chars().take_while(|c| c.is_whitespace()).collect();
        let indent = prefix.rsplit('\n').next().unwrap_or("");
        let [low, first, high, second]: [String; 4] =
            [low, first, high, second].map(|t| t.iter().collect());
        let seed_low = format!("{low} = {second};");
        let seed_high = format!("{high} = {first};");
        if reverse {
            let comparison = format!("{indent}if ({high} < {low}) {{\n{indent}{high} = {low};\n{indent}{low} = {first};\n{indent}}}");
            let replacement = cs(&format!(
                "{prefix}{seed_low}\n{indent}{seed_high}\n{comparison}"
            ));
            normalized.push((cs(NORMALIZE), edit(source, &[(a, b, replacement)])));
        } else {
            let comparison = format!("{indent}if ({first} < {second}) {{\n{indent}{low} = {first};\n{indent}{high} = {second};\n{indent}}}");
            let replacement = |initial, following| {
                cs(&format!(
                    "{prefix}{initial}\n{indent}{following}\n{comparison}"
                ))
            };
            children.push((
                cs(FAMILY),
                edit(source, &[(a, b, replacement(&seed_low, &seed_high))]),
            ));
            // The two seeds are independent. Writing the high bound first can
            // change register allocation for the same comparison and updates.
            high_first.push((
                cs(FAMILY),
                edit(source, &[(a, b, replacement(&seed_high, &seed_low))]),
            ));
        }
    }
    children.extend(high_first);
    children.extend(normalized);
    children
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    bounds(source, name, header)
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "invert_seeded_integer_bounds.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
void f(void) {
s16 first;
s16 second;
s32 upper;
union { s32 lower; s32 unused; } record;
first = read_a();
second = read_b();
record.lower = first;
upper = second;
if (upper < record.lower) {
upper = record.lower;
record.lower = second;
}
write(record.lower, upper);
}
";

    #[test]
    fn inverts_seed_order_for_widened_signed_bounds() {
        let children = bounds(&cs(SAMPLE), &cs("f"), &[]);
        let [(_, low_first), (_, high_first)] = children.as_slice() else {
            panic!("expected both inverted seed orders")
        };
        let low_first: String = low_first.iter().collect();
        let high_first: String = high_first.iter().collect();
        let correction = "if (first < second) {\nrecord.lower = first;\nupper = second;";
        assert!(low_first.contains(&format!(
            "record.lower = second;\nupper = first;\n{correction}"
        )));
        assert!(high_first.contains(&format!(
            "upper = first;\nrecord.lower = second;\n{correction}"
        )));
    }

    #[test]
    fn restores_the_staged_comparison_without_changing_the_lower_carrier() {
        let reversed = SAMPLE.replace(
            "record.lower = first;\nupper = second;\nif (upper < record.lower) {\nupper = record.lower;\nrecord.lower = second;",
            "record.lower = second;\nupper = first;\nif (first < second) {\nrecord.lower = first;\nupper = second;",
        );
        let children = variants(&cs(&reversed), &cs("f"), &[]);
        assert_eq!(children, vec![(cs(NORMALIZE), cs(SAMPLE))]);
        let escaped = reversed.replace("write(record.lower, upper);", "write(&record, upper);");
        assert!(variants(&cs(&escaped), &cs("f"), &[]).is_empty());
    }

    #[test]
    fn rejects_narrowing_address_escapes_and_macro_bindings() {
        for input in [
            SAMPLE
                .replace("s16 second;", "s32 second;")
                .replace("s32 upper;", "s16 upper;"),
            SAMPLE.replace("write(record.lower, upper);", "write(&record, upper);"),
            SAMPLE.replace("s32 lower;", "volatile s32 lower;"),
        ] {
            assert!(bounds(&cs(&input), &cs("f"), &[]).is_empty(), "{input}");
        }
        assert!(bounds(&cs(SAMPLE), &cs("f"), &cs("#define upper something")).is_empty());
    }
}
