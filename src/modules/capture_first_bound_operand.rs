//! Give a clipped bound a copy of its first operand before computing the mean.
use super::c_scan::enclosing_block;
use super::csource::blank;
use super::integer_repair_support::{address_taken, edit, view, IDENT, NUMBER};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "capture_first_bound_operand";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 131,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->") || !contains(source, " / ") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let body = function.body();
    if body.contains(&'#') || re(r"\b(?:asm|__asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean[..start]);
    let pattern = re_m(&format!(
        concat!(
            r"(?x)^([ \t]*)({id})[ \t]*=[ \t]*(({id})->({id}));\r?\n",
            r"[ \t]*({id})[ \t]*=[ \t]*({id})->({id});\r?\n",
            r"[ \t]*({id})[ \t]*=[ \t]*({id})->({id});\r?\n",
            r"[ \t]*({id})[ \t]*=[ \t]*\([ \t]*\2[ \t]*\+[ \t]*\6[ \t]*\+[ \t]*\9[ \t]*\)",
            r"[ \t]*/[ \t]*{num};\r?\n",
            r"([ \t]*({id})[ \t]*=[ \t]*\2;\r?\n)",
            r"[ \t]*({id})[ \t]*=[ \t]*\6;\r?\n",
            r"[ \t]*if[ \t]*\([ \t]*\15[ \t]*<[ \t]*\14[ \t]*\)"
        ),
        id = IDENT,
        num = NUMBER,
    ));
    let mut result = Vec::new();
    for hit in finditer(&pattern, clean, start, end) {
        let (lo, _) = span(&hit, 0);
        if clean[start..lo].iter().rev().find(|ch| !ch.is_whitespace()) != Some(&'{') {
            continue;
        }
        let names: Vec<_> = [2, 6, 9, 12, 14, 15]
            .into_iter()
            .map(|i| spelling(group(clean, &hit, i)))
            .collect();
        let bound = &names[4];
        if names
            .iter()
            .enumerate()
            .any(|(i, n)| names[..i].contains(n))
        {
            continue;
        }
        let mut checked = names.clone();
        checked.extend([4, 5, 7, 8, 10, 11].map(|i| spelling(group(clean, &hit, i))));
        if checked.iter().any(|ident| {
            re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{ident}\b"))
                .search(&context, 0)
                .is_some()
        }) {
            continue;
        }
        let first = &names[0];
        if [(first, "s16"), (bound, "s32")]
            .into_iter()
            .any(|(ident, ty)| {
                let token = cs(ident);
                let decl = re_m(&format!(r"^[ \t]*{ty}[ \t]+({ident});\r?$"));
                let matches = finditer(&decl, clean, start, lo);
                let [one] = matches.as_slice() else {
                    return true;
                };
                let at = span(one, 1).0;
                enclosing_block(clean, at as isize, start as isize) != Some(start as isize)
                    || declarators(&clean[start..end], &token).as_slice() != [at - start]
                    || complex_declarator(body, &token)
                    || address_taken(body, &token)
            })
        {
            continue;
        }
        let (first_at, _) = span(&hit, 2);
        let (_, load_end) = span(&hit, 3);
        let (copy_at, copy_end) = span(&hit, 13);
        if source[first_at..load_end] != clean[first_at..load_end]
            || source[copy_at..copy_end] != clean[copy_at..copy_end]
            || re(&format!(r"{bound}"))
                .search(&clean[lo..copy_at], 0)
                .is_some()
        {
            continue;
        }
        let load = spelling(group(source, &hit, 3));
        // The inner assignment applies the original narrow conversion before
        // copying into the wider bound, including when the field itself is wide.
        let joined = format!("{bound} = ({first} = {load})");
        result.push((
            cs(FAMILY),
            edit(
                source,
                &[
                    (first_at, load_end, cs(&joined)),
                    (copy_at, copy_end, vec![]),
                ],
            ),
        ));
        if result.len() >= 8 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "capture_first_bound_operand.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &text(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: &str = concat!(
        "void f(Vertex *one, Vertex *two, Vertex *three) {\n",
        "s16 first;\ns16 second;\ns16 third;\ns32 mean;\ns32 lower;\ns32 upper;\n",
        "{\nfirst = one->height;\nsecond = two->height;\nthird = three->height;\n",
        "mean = (first + second + third) / 12;\nlower = first;\nupper = second;\n",
        "if (upper < lower) {\nupper = lower;\nlower = second;\n}\n",
        "consume(lower, mean, upper);\n}\n}\n",
    );

    #[test]
    fn captures_the_converted_first_load_before_the_mean() {
        let children = variants(&cs(C), &cs("f"), &[]);
        let [(_, source)] = children.as_slice() else {
            panic!("expected one child")
        };
        assert_eq!(
            spelling(source),
            C.replace("first = one->height;", "lower = (first = one->height);")
                .replace("lower = first;\n", "")
        );
    }

    #[test]
    fn rejects_escapes_macros_and_different_declarations() {
        let escaped = C.replace("s32 upper;\n", "s32 upper;\nobserve(&lower);\n");
        let conditional = C.replace("first = one->height;", "if (flag)\nfirst = one->height;");
        let volatile = C.replace("s32 lower;", "volatile s32 lower;");
        let shadowed = C
            .replace(
                "first = one->height;",
                "{\ns32 lower;\nfirst = one->height;",
            )
            .replace(
                "consume(lower, mean, upper);\n",
                "consume(lower, mean, upper);\n}\n}\n",
            );
        for bad in [escaped, conditional, volatile, shadowed] {
            assert!(variants(&cs(&bad), &cs("f"), &[]).is_empty());
        }
        assert!(variants(&cs(C), &cs("f"), &cs("#define height field")).is_empty());
    }
}
