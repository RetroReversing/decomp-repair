//! Try a byte local for the 0/1 result of two comparisons, consumed in the
//! same short-circuit guard. Old MIPS GCC can allocate the surrounding loop
//! differently when the local changes mode, even if the guard is identical.
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, split_args, view, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close_paren, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "comma_guard_byte_local";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], function: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let body = part.body();
    let operand = format!(r"(?:\(\s*{INTEGER}\s*\)\s*)?(?:{IDENT}|-?{NUMBER})");
    let comparison = format!(r"\(\s*{operand}\s*(?:==|!=|<=|>=|<|>)\s*{operand}\s*\)");
    let guard = re(&format!(
        r"\bif\s*(\()\s*{comparison}\s*\|\|\s*(\()\s*({IDENT})\s*=\s*({comparison}\s*&\s*{comparison})\s*,"
    ));
    let hits = guard.find_all(body);
    if hits.is_empty() {
        return vec![];
    }
    let offset = part.opening + 1;
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean[..offset]);
    // Only built-in comparisons guarantee a 0/1 result. Includes, token
    // pasting, and joined lines can hide overloads or references to the local.
    let obscured = re_m(r"\boperator\b|##|\\\r?\n|^\s*#\s*include\b");
    if obscured.search(&context, 0).is_some() || obscured.search(&part.clean, 0).is_some() {
        return vec![];
    }
    let locals = locals_for(&part);
    let macro_defs = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&context);
    hits.iter()
        .filter_map(|hit| {
            let name = group(body, hit, 3);
            let decl = locals
                .iter()
                .find(|d| d.type_(&part) == cs("s32") && d.name(&part) == name)?;
            let word: String = name.iter().collect();
            if decl.end > offset + span(hit, 0).0
                || re(&format!(r"\b{word}\b")).find_all(body).len() != 3
                || re(&format!(r"\b{word}\b")).search(&context, 0).is_some()
            {
                return None;
            }
            let predicate = group(body, hit, 4);
            if macro_defs.iter().any(|m| {
                let token: String = group(&context, m, 1).iter().collect();
                matches!(token.as_str(), "if" | "s32" | "u8")
                    || re(&format!(r"\b{token}\b")).search(predicate, 0).is_some()
            }) {
                return None;
            }
            let outer_close = close_paren(body, span(hit, 1).0)?;
            let comma_close = close_paren(body, span(hit, 2).0)?;
            // The entire right operand must be this comma expression.
            // Its last operand is then consumed only by logical OR.
            if !body[comma_close..outer_close - 1]
                .iter()
                .all(|ch| ch.is_whitespace())
            {
                return None;
            }
            let tail = &body[span(hit, 0).1..comma_close - 1];
            let (last_start, last_end) = *split_args(tail).last()?;
            let last: String = tail[last_start..last_end].iter().collect();
            if last.trim() != word {
                return None;
            }
            let (lo, hi) = decl.type_span;
            Some((cs(FAMILY), edit(source, &[(lo, hi, cs("u8"))])))
        })
        .take(4)
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    if name != "comma_guard_byte_local.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(header)),
        |(f, t)| tuple(&[s(f), s(t)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "int f(int a, int b) {\n    s32 ready;\n    if ((a == 4) || (ready = ((s16)a == -2) & (b > 0), a = mark(a, b), ready))\n        return a;\n    return b;\n}";

    #[test]
    fn narrows_only_the_comma_guard_local() {
        assert_eq!(
            variants(&cs(SOURCE), &cs("f"), &[]),
            vec![(cs(FAMILY), cs(&SOURCE.replace("s32 ready;", "u8 ready;")))]
        );
    }

    #[test]
    fn skips_visible_cpp_overloads() {
        let declaration = "Result operator>(Value, int);";
        let appended = format!("{SOURCE}\n{declaration}\n");
        assert!(variants(&cs(&appended), &cs("f"), &[]).is_empty());
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(declaration)).is_empty());
    }

    #[test]
    fn requires_boolean_producer_and_single_boolean_read() {
        for other in [
            SOURCE.replace("(b > 0)", "b"),
            SOURCE.replace("ready))", "sizeof(ready)))"),
            SOURCE.replace("ready))", "ready) && a)"),
            SOURCE.replace("ready))", "ready) * a)"),
            SOURCE.replace("a = mark(a, b)", "mark(&ready, b)"),
            SOURCE.replace("return b;", "return ready;"),
            SOURCE.replace("    return b;", "    ready = 256;\n    return b;"),
        ] {
            assert!(variants(&cs(&other), &cs("f"), &[]).is_empty(), "{other}");
        }
        assert!(variants(&cs(SOURCE), &cs("f"), &cs("#define a 1, 2")).is_empty());
    }
}
