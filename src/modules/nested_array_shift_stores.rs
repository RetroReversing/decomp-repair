//! Nest independent shifted-coordinate stores without inventing temporary locals.
//!
//! IDO can number the shifts and schedule the stores differently when the second
//! assignment is the value of a comma expression inside the first assignment.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "nested_array_shift_stores";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = blank(header);
    context.extend_from_slice(&part.clean);
    if re(r"\b_Atomic\b").search(&context, 0).is_some() { return vec![]; }
    let Some((start, end)) = find(source, name) else { return vec![] };
    let function = &part.clean[start..end];
    if re(r"\b(?:volatile|_Atomic|asm|__asm__|setjmp|longjmp)\b").search(function, 0).is_some() { return vec![]; }
    let escaped_name: String = escape(name).iter().collect();
    let Some(signature) = re(&format!(r"\b{escaped_name}\s*\(")).search(&part.clean, start) else { return vec![] };
    let Some(parameters) = crate::scan::parameter_texts(&part.clean, signature[1].unwrap() as isize - 1, part.opening as isize) else { return vec![] };
    let scalar = re(&format!(r"^(?:register\s+)?(?:const\s+)?(?:(?:signed|unsigned)\s+)?(?:char|short|int|long|s8|u8|s16|u16|s32|u32)(?:\s+int)?\s+({IDENT})$"));
    let scalar_names: Vec<String> = parameters.iter().filter_map(|p| {
        scalar.search(p, 0).map(|m| group(p, &m, 1).iter().collect())
    }).collect();
    let qualified = super::pointer_pair_repairs::qualified_types(&context);
    for typ in &qualified {
        let typ: String = escape(typ).iter().collect();
        if re(&format!(r"\b{typ}\b")).search(function, 0).is_some() { return vec![]; }
    }
    let pair = re_m(&format!(concat!(
        r"^([ \t]*)({IDENT})\[\s*({NUMBER})\s*\]\s*=(?!=)\s*",
        r"({IDENT}\s*<<\s*{NUMBER});[ \t]*\n",
        r"[ \t]*\2\[\s*({NUMBER})\s*\]\s*=(?!=)\s*",
        r"({IDENT}\s*<<\s*{NUMBER});[ \t]*\n"
    ), IDENT=IDENT, NUMBER=NUMBER));
    let mut result = vec![];
    for hit in finditer(&pair, &part.clean, part.opening + 1, part.end) {
        let g = |i| group(&part.clean, &hit, i).iter().collect::<String>();
        // The integer helper reads decimal and hexadecimal, not C's octal
        // indices. Decline rather than mistake two spellings of one element.
        if [3, 5].iter().any(|&i| {
            let value = group(&part.clean, &hit, i);
            value.len() > 1 && value[0] == '0' && value[1].is_ascii_digit()
        }) { continue; }
        // The ordinary header defines unrelated volatile aliases. They should
        // not disable a plain s16 pair, but a qualified global value must.
        let mut qualifiers = vec!["volatile".to_string(), "_Atomic".to_string()];
        qualifiers.extend(qualified.iter().map(|t| escape(t).iter().collect::<String>()));
        let mut qualified_value = false;
        for value in [g(4), g(6)] {
            let value = value.split("<<").next().unwrap().trim();
            // A global or an escaped automatic scalar can alias an array
            // element. Only unescaped by-value parameters are independent.
            if !scalar_names.iter().any(|p| p == value)
                || re(&format!(r"(?&)\s*\b{value}\b")).search(function, 0).is_some() {
                qualified_value = true;
            }
            if re(&format!(r"\b(?:{})\b[^;{{}}()]*\b{value}\b", qualifiers.join("|")))
                .search(&context, 0).is_some() { qualified_value = true; }
        }
        if qualified_value { continue; }
        let (Some(first), Some(second)) = (integer(group(&part.clean, &hit, 3)), integer(group(&part.clean, &hit, 5))) else { continue };
        if first == second || !(0..=4096).contains(&first) || !(0..=4096).contains(&second) { continue; }
        let array: String = escape(group(&part.clean, &hit, 2)).iter().collect();
        // Known scalar element types make different constant indices disjoint.
        if re(&format!(r"\b(?:s8|u8|s16|u16|s32|u32|char|short|int)\s*(?:\*\s*{array}\b|\s+{array}\s*\[)"))
            .search(&context, 0).is_none() { continue; }
        let (start, end) = span(&hit, 0);
        if source[start..end] != part.clean[start..end] { continue; }
        let (a, b) = (format!("{}[{}]", g(2), g(3)), format!("{}[{}]", g(2), g(5)));
        for statement in [format!("{a} = ({b} = {}, {});", g(6), g(4)), format!("{b} = ({a} = {}, {});", g(4), g(6))] {
            result.push((cs(FAMILY), edit(source, &[(start, end, cs(&format!("{}{statement}\n", g(1))))])));
        }
        if result.len() >= 24 { break; }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else { return None };
    if name != "nested_array_shift_stores.variants" { return None; }
    Some(list(&variants(&text(source), &text(function), &text(header)), |(f, s_)| tuple(&[s(f), s(s_)])))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "void set(s16 *p, int x, int y) {\n    p[5] = y << 7;\n    p[4] = x << 7;\n}\n";
    #[test]
    fn keeps_each_value_with_its_element_and_offers_both_nestings() {
        let children = variants(&cs(SOURCE), &cs("set"), &[]);
        let children: Vec<String> = children.into_iter().map(|(_, s)| s.iter().collect()).collect();
        assert_eq!(children.len(), 2);
        assert!(children[0].contains("p[5] = (p[4] = x << 7, y << 7);"));
        assert!(children[1].contains("p[4] = (p[5] = y << 7, x << 7);"));
        assert!(variants(&cs(&children[0]), &cs("set"), &[]).is_empty());
    }
    #[test]
    fn declines_aliasing_effectful_and_qualified_stores() {
        for source in [SOURCE.replace("p[4]", "p[5]"), SOURCE.replace("x << 7", "next() << 7"), SOURCE.replace("x << 7", "p[5] << 7"), SOURCE.replace("s16 *p", "volatile s16 *p"), SOURCE.replace("p[4]", "q[4]")] {
            assert!(variants(&cs(&source), &cs("set"), &[]).is_empty(), "{source}");
        }
        assert!(variants(&cs(SOURCE), &cs("set"), &cs("typedef volatile short s16;")).is_empty());
        assert!(variants(&cs(SOURCE), &cs("set"), &cs("extern volatile int x;")).is_empty());
        assert!(variants(&cs(SOURCE), &cs("set"), &cs("typedef _Atomic short s16;")).is_empty());
        assert!(variants(&cs(&SOURCE.replace("p[5]", "p[010]").replace("p[4]", "p[8]")), &cs("set"), &[]).is_empty());
        assert!(variants(&cs(&SOURCE.replace("int x,", "int unused,")), &cs("set"), &cs("extern int x;")).is_empty());
        assert!(variants(&cs(&SOURCE.replace("    p[5]", "    use(&x);\n    p[5]")), &cs("set"), &[]).is_empty());
        assert_eq!(variants(&cs(SOURCE), &cs("set"), &cs("typedef short s16; typedef volatile s16 vs16;")).len(), 2);
    }
}
