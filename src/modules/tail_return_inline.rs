//! tail_return_inline.py: m2c's result local at the exits, returned directly, and the last two-way exit the other way
//! round. Complete (no arguments are left to Python).
use super::csource::{blank, strip};
use super::escape;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, group, negate, re, re_m, rstrip, slice, slice_from, Edit};

type Text = Vec<char>;

const FAMILY: &str = "return_local_inline";
const FLIPPED: &str = "return_local_inline_flip";
const ARMS: &str = "two_arm_result_return";
const TYPE: &str = r"(?:(?:unsigned|signed)\s+)?[A-Za-z_]\w*[\s*]+";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cs(s: &str) -> Text {
    s.chars().collect()
}

fn ends_block(t: &[char]) -> bool {
    matches!(rstrip(t).last(), Some(';') | Some('{') | Some('}'))
}

/// `_locals(source, clean, name, opening, end)`.
fn locals(clean: &[char], name: &[char], opening: usize, end: usize) -> Vec<Text> {
    let header = re_m(&format!(r"^[ \t]*({TYPE}?){}\s*\(", esc(name))).search(slice(clean, 0, opening), 0);
    let Some(header) = header else { return vec![] };
    let ty = group(clean, &header, 1);
    let drop = re(r"\b(?:static|extern|inline)\b|\s");
    let mut returned: Text = vec![];
    let mut at = 0;
    for m in drop.find_all(ty) {
        returned.extend_from_slice(&ty[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    returned.extend_from_slice(&ty[at..]);
    let region = slice(clean, opening, end);
    let mut found = vec![];
    let decl = re_m(&format!(r"^[ \t]*({TYPE})({IDENT})\s*;"));
    for hit in decl.find_all(region) {
        let v = group(region, &hit, 2).to_vec();
        let t: Text = group(region, &hit, 1).iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
        if t == returned && returned != cs("void") && re(&format!(r"(?&)\s*{}\b", esc(&v))).search(region, 0).is_none() {
            found.push(v);
        }
    }
    found
}

fn depth(t: &[char]) -> i64 {
    t.iter().filter(|&&c| c == '{').count() as i64 - t.iter().filter(|&&c| c == '}').count() as i64
}

/// `_unread_after(clean, opening, at, end, v)`.
fn unread_after(clean: &[char], opening: usize, at: usize, end: usize, v: &[char]) -> bool {
    if depth(slice(clean, opening, at)) != 1 || re(r"\bgoto\b").search(slice(clean, opening, end), 0).is_some() {
        return false;
    }
    let ve = esc(v);
    let Some(mention) = re(&format!(r"\b{ve}\b")).search(slice(clean, at, end), 0) else { return true };
    let start = at + mention[0].unwrap();
    let before = rstrip(&clean[..start]);
    depth(slice(clean, at, start)) == 0
        && matches!(before.last(), Some(';') | Some('{') | Some('}'))
        && re(&format!(r"{ve}\s*=(?!=)\s*(?:(?!\b{ve}\b)[^;])*;")).match_at(slice(clean, start, end), 0).is_some()
}

/// `_edits(source, clean, opening, end, v)`.
fn edits_for(source: &[char], clean: &[char], opening: usize, end: usize, v: &[char]) -> Vec<Edit> {
    let ve = esc(v);
    let mut edits: Vec<Edit> = vec![];
    let region = slice(clean, opening, end);
    let direct = re(&format!(r"(?<![\w.>])\b{ve}\s*=(?!=)\s*([^;{{}}]+);\s*return\s+{ve}\s*;"));
    for hit in direct.find_all(region) {
        let (start, stop) = (opening + hit[0].unwrap(), opening + hit[1].unwrap());
        if ends_block(&clean[..start]) {
            let e = strip(&source[opening + hit[2].unwrap()..opening + hit[3].unwrap()]);
            let mut text = cs("return ");
            text.extend_from_slice(e);
            text.push(';');
            edits.push((start, stop, text));
        }
    }
    let guarded = re(&format!(
        r"\b{ve}\s*=(?!=)\s*({IDENT})\s*;(\s*)if\s*\(([^{{}};]*)\)\s*\{{(\s*)return\s+({ve})\s*;"
    ));
    let ident = re(IDENT);
    for hit in guarded.find_all(region) {
        let start = opening + hit[0].unwrap();
        let hit_text = &region[hit[0].unwrap()..hit[1].unwrap()];
        let brace = start + hit_text.iter().position(|&c| c == '{').unwrap();
        let stop = close(clean, brace, '{', '}').filter(|&s| s != 0);
        let cond = group(region, &hit, 3);
        let names: Vec<Text> = ident.find_all(cond).iter().map(|m| cond[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let x = group(region, &hit, 1).to_vec();
        let Some(stop) = stop else { continue };
        if names.iter().any(|n| n == v) || names.contains(&x) || x == v {
            continue;
        }
        if !strip(slice(clean, opening + hit[1].unwrap(), stop - 1)).is_empty()
            || !ends_block(&clean[..start])
            || re(r"\s*else\b").match_at(slice(clean, stop, end), 0).is_some()
            || !unread_after(clean, opening, stop, end, v)
        {
            continue;
        }
        edits.push((start, opening + hit[4].unwrap() + (hit[5].unwrap() - hit[4].unwrap()), vec![]));
        edits.push((opening + hit[10].unwrap(), opening + hit[11].unwrap(), x));
    }
    edits
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    sorted.reverse();
    let mut source = source.to_vec();
    for (start, stop, text) in sorted {
        let (a, b) = (start.min(source.len()), stop.min(source.len()));
        source = [&source[..a], &text[..], &source[b..]].concat();
    }
    source
}

/// `_flip(source, name)`.
fn flip(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = blank(source);
    let region = slice(&clean, 0, part.end);
    let pattern = re(r"\bif\s*\(([^{};]*)\)\s*\{\s*return\s+([^;{}]+);\s*\}\s*return\s+([^;{}]+);(?=\s*\}\s*$)");
    let all = pattern.find_all(region);
    let tail = all.last()?;
    if tail[0].unwrap() < part.opening || re(r"\belse\s*$").search(slice(&clean, 0, tail[0].unwrap()), 0).is_some() {
        return None;
    }
    let inverse = negate(&source[tail[2].unwrap()..tail[3].unwrap()]).filter(|i| !i.is_empty())?;
    let a = source[tail[4].unwrap()..tail[5].unwrap()].to_vec();
    let b = source[tail[6].unwrap()..tail[7].unwrap()].to_vec();
    Some(apply(source, &[(tail[2].unwrap(), tail[3].unwrap(), inverse), (tail[4].unwrap(), tail[5].unwrap(), b), (tail[6].unwrap(), tail[7].unwrap(), a)]))
}

/// `_two_arms(source, name)`.
fn two_arms(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let region = slice(&clean, 0, part.end);
    let pattern = re(&format!(
        r"\bif\s*\((?P<c>[^{{}};]*)\)\s*\{{\s*(?P<v>{IDENT})\s*=(?!=)\s*(?P<a>[^;{{}}]+);\s*\}}\s*else\s*\{{(?:\s*(?P<t>{IDENT})\s*=(?!=)\s*(?P<e>[^;{{}}]+);)?\s*(?P=v)\s*=(?!=)\s*(?P<b>[^;{{}}]+);\s*\}}\s*return\s+(?P=v)\s*;(?=\s*\}}\s*$)"
    ));
    let Some(tail) = pattern.search(region, 0) else { return vec![] };
    let tail_start = tail[0].unwrap();
    if tail_start < part.opening || !ends_block(&clean[..tail_start]) {
        return vec![];
    }
    let span = |k: usize| -> Option<(usize, usize)> { tail[2 * k].map(|s| (s, tail[2 * k + 1].unwrap())) };
    let v = group(region, &tail, 2).to_vec();
    let t = span(4).map(|(a, b)| region[a..b].to_vec());
    let found = locals(&clean, name, part.opening, part.end);
    if !found.contains(&v) || depth(slice(&clean, part.opening, tail_start)) != 1 {
        return vec![];
    }
    let text = |k: usize| -> Text {
        let (a, b) = span(k).unwrap();
        strip(&source[a..b]).to_vec()
    };
    let (c, a_text, b_text) = (text(1), text(3), text(6));
    let mut other = b_text.clone();
    if let Some(t) = &t {
        let (bs, be) = span(6).unwrap();
        let (es, ee) = span(5).unwrap();
        let te = esc(t);
        let uses = re(&format!(r"(?<![\w.>]){te}\b")).find_all(&region[bs..be]).len();
        if *t == v || !found.contains(t) || uses != 1 || re(&format!(r"\b{te}\b")).search(&region[es..ee], 0).is_some() {
            return vec![];
        }
        let value = strip(&source[es..ee]).to_vec();
        let mut with = vec!['('];
        with.extend_from_slice(&value);
        with.push(')');
        let mut out: Text = vec![];
        let mut at = 0;
        for m in re(&format!(r"(?<![\w.>]){te}\b")).find_all(&other) {
            out.extend_from_slice(&other[at..m[0].unwrap()]);
            out.extend_from_slice(&with);
            at = m[1].unwrap();
        }
        out.extend_from_slice(&other[at..]);
        other = out;
    }
    let mut joined = vec![];
    for k in [3, 6, 1] {
        let (s, e) = span(k).unwrap();
        joined.extend_from_slice(&region[s..e]);
    }
    if re(&format!(r"\b{}\b", esc(&v))).search(&joined, 0).is_some() {
        return vec![];
    }
    let inverse = negate(&c).unwrap_or_default();
    let mut out = vec![];
    for (test, first, second) in [(inverse, other.clone(), a_text.clone()), (c.clone(), a_text.clone(), other.clone())] {
        if !test.is_empty() {
            let mut replacement = cs("if (");
            replacement.extend_from_slice(&test);
            replacement.extend(cs(")\n    {\n        return "));
            replacement.extend_from_slice(&first);
            replacement.extend(cs(";\n    }\n    return "));
            replacement.extend_from_slice(&second);
            replacement.push(';');
            out.push((ARMS.to_string(), [&source[..tail_start], &replacement[..], slice_from(source, tail[1].unwrap())].concat()));
        }
    }
    out
}

fn inline(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let mut edits: Vec<Edit> = vec![];
    for v in locals(&clean, name, part.opening, part.end) {
        edits.extend(edits_for(source, &clean, part.opening, part.end, &v));
    }
    if edits.is_empty() {
        return vec![];
    }
    let inlined = apply(source, &edits);
    let flipped = flip(&inlined, name).filter(|f| !f.is_empty());
    let mut out = vec![];
    if let Some(f) = flipped {
        out.push((FLIPPED.to_string(), f));
    }
    out.push((FAMILY.to_string(), inlined));
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out = two_arms(source, name);
    out.extend(inline(source, name));
    out
}


/// Keep the scoped double sum, but return its two products without assigning through a longer-lived local.
pub(super) fn scoped_double_product(source: &str, name: &str, header: &str, target_tail: &str) -> Option<String> {
    let source = cs(source);
    let clean_header = blank(&cs(header));
    let part = view(&source, &cs(name))?;
    let tail = re_m(&format!(
        r"^(?P<pad>[ \t]*)\{{[ \t]*\n(?P<sum_line>[ \t]*(?P<ty>f64|double) (?P<sum>{IDENT}) = \((?P=ty)\)(?P<response>{IDENT}) \+ (?P<value>{IDENT});)[ \t]*\n[ \t]*(?P=value) = (?P=sum) \* (?P<first>{IDENT});[ \t]*\n(?P=pad)\}}[ \t]*\n(?P=pad)return (?P=value) \* (?P<second>{IDENT});(?=\s*\}}\s*\Z)"
    ));
    let region = slice(&part.clean, part.opening, part.end);
    let hit = tail.search(region, 0)?;
    let before = &region[..hit[0]?];
    if depth(before) != 1 || !ends_block(before)
        || re_m(r"\b(?:goto|switch|typedef|volatile|asm|__asm|__asm__)\b|#|^[ \t]*[A-Za-z_]\w*[ \t]*:(?!:)").search(before, 0).is_some()
    {
        return None;
    }
    let field = |key: &str| {
        let n = tail.names[key];
        let lo = hit[2 * n].unwrap();
        let hi = hit[2 * n + 1].unwrap();
        &source[part.opening + lo..part.opening + hi]
    };
    let (ty, value, sum, response, first, second) =
        (field("ty"), field("value"), field("sum"), field("response"), field("first"), field("second"));
    let mut distinct = std::collections::BTreeSet::new();
    if ![value, sum, response, first, second].iter().all(|word| distinct.insert(*word)) {
        return None;
    }

    // Earlier uses of the overwritten local must be only plain definitions, and its defining declaration
    // must be at function scope. Any earlier address-taking, redeclaration or ambiguous use is refused.
    let value_refs = re(&format!(r"\b{}\b", esc(value))).find_all(before);
    let declaration = re_m(&format!(r"^[ \t]*{}[ \t]+\Z", esc(ty)));
    let declaration_at = value_refs.first()?.first().copied().flatten()?;
    let first_ref_end = value_refs.first()?.get(1).copied().flatten()?;
    if depth(&before[..declaration_at]) != 1
        || declaration.search(&before[..declaration_at], 0).is_none()
        || !strip(&before[first_ref_end..]).starts_with(&[';'])
        || value_refs.iter().skip(1).any(|r| {
            !ends_block(&before[..r[0].unwrap()]) || re(r"\s*=(?!=)").match_at(&before[r[1].unwrap()..], 0).is_none()
        })
    {
        return None;
    }

    // The factors must still resolve to their ordinary external declarations after moving the return.
    let top = &part.clean[..part.opening];
    for factor in [first, second] {
        let ident = re(&format!(r"\b{}\b", esc(factor)));
        let extern_decl = re_m(&format!(r"^[ \t]*extern[ \t]+{}[ \t]+{}[ \t]*;", esc(ty), esc(factor)));
        if ident.find_all(top).len() != 1 || extern_decl.search(top, 0).is_none()
            || ident.find_all(region).len() != 1 || ident.search(&clean_header, 0).is_some()
        {
            return None;
        }
    }

    // A declaration spelled f64 is only evidence when the actual header supplies the double typedef.
    // Do not move a macro expansion, or add a cast to a type that is a macro.
    let type_name: String = ty.iter().collect();
    let directives = re_m(&format!(r"^[ \t]*#[ \t]*(?:(define)[ \t]+({IDENT})\b)?"));
    let clean_source = blank(&source);
    if clean_source.contains(&'#') || re(r"\\\r?\n|\?\?/|%:").search(&clean_header, 0).is_some()
        || directives.find_all(&clean_header).iter().any(|m| {
            if m[2].is_none() { return true; }
            let macro_name = group(&clean_header, m, 2);
            macro_name == cs("double") || re(&format!(r"\b{}\b", esc(macro_name))).search(&clean_source, 0).is_some()
        })
        || (type_name == "f64"
            && (re(r"\bf64\b").find_all(&clean_header).len() != 1
                || re_m(r"^[ \t]*typedef[ \t]+double[ \t]+f64[ \t]*;").search(&clean_header, 0).is_none()))
    {
        return None;
    }

    // The target must link both factors and carry the same add and first-product results into the two multiplies.
    let linked = re(&format!(
        r"lwc1 \$f(?P<first_hi>\d+), %lo\({first}\)\((?P<base>\$\w+)\)\nlwc1 \$f(?P<first>\d+), %lo\({first}\+0x4\)\((?P=base)\)\nadd\.d \$f(?P<added>\d+), [^\n]+\nlui (?P<next>\$\w+), %hi\({second}\)\nmul\.d \$f(?P<product>\d+), \$f(?P=added), \$f(?P=first)\nlwc1 \$f(?P<second_hi>\d+), %lo\({second}\)\((?P=next)\)\nlwc1 \$f(?P<second>\d+), %lo\({second}\+0x4\)\((?P=next)\)\n(?:lw \$\w+, [^\n]+\n)?(?:addiu \$sp, \$sp, [^\n]+\n)?mul\.d \$(?:f0|fv0), \$f(?P=product), \$f(?P=second)\njr \$ra\nnop\n?\Z",
        first=esc(first), second=esc(second)
    ));
    let target = cs(target_tail);
    let linked_hit = linked.search(&target, 0)?;
    let reg = |name: &str| {
        group(&target, &linked_hit, linked.names[name]).iter().collect::<String>().parse::<u8>().ok()
            .filter(|&number| number < 32)
    };
    let (first_low, second_low, added, product) = (reg("first")?, reg("second")?, reg("added")?, reg("product")?);
    if [first_low, second_low, added, product].iter().any(|reg| reg % 2 != 0)
        || reg("first_hi")? != first_low + 1 || reg("second_hi")? != second_low + 1
        || added == first_low || product == second_low
    {
        return None;
    }

    let pad: String = field("pad").iter().collect();
    let sum_line: String = field("sum_line").iter().collect();
    let as_string = |word: &[char]| word.iter().collect::<String>();
    let replacement = format!("{pad}{{\n{sum_line}\n{pad}    return (double) ({} * {}) * {};\n{pad}}}",
                              as_string(sum), as_string(first), as_string(second));
    let edited = apply(&source, &[(part.opening + hit[0]?, part.opening + hit[1]?, cs(&replacement))]);
    Some(edited.into_iter().collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tail_return_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod scoped_double_product_tests {
    use super::scoped_double_product;

    const HEADER: &str = "typedef double f64;\ntypedef float f32;\n";
    const SOURCE: &str = r"extern f64 near_scale;
extern f64 final_scale;
f64 sample(f32 input) {
    f64 previous;
    previous = 1.0;
    {
        f64 sum = (f64)input + previous;
        previous = sum * near_scale;
    }
    return previous * final_scale;
}
";
    const TARGET: &str = "lwc1 $f9, %lo(near_scale)($t1)\n\
        lwc1 $f8, %lo(near_scale+0x4)($t1)\nadd.d $f4, $f2, $f6\n\
        lui $t2, %hi(final_scale)\nmul.d $f10, $f4, $f8\n\
        lwc1 $f15, %lo(final_scale)($t2)\nlwc1 $f14, %lo(final_scale+0x4)($t2)\n\
        lw $ra, 0x14($sp)\naddiu $sp, $sp, 0x18\nmul.d $f0, $f10, $f14\njr $ra\nnop";

    #[test]
    fn scoped_double_product_retains_the_sum_and_rounds_the_first_product() {
        let child = scoped_double_product(SOURCE, "sample", HEADER, TARGET).unwrap();
        assert!(child.contains("f64 sum = (f64)input + previous;\n        return (double) (sum * near_scale) * final_scale;"));
        assert!(!child.contains("previous = sum * near_scale;"));
    }

    #[test]
    fn scoped_double_product_rejects_unproved_binding_or_control_flow() {
        for source in [
            SOURCE.replace("    {\n", "    if (input) {\n"),
            SOURCE.replace("    {\n", "    while (input) {\n"),
            SOURCE.replace("    f64 previous;", "    volatile f64 previous;"),
            SOURCE.replace("    previous = 1.0;", "    escape(&previous);\n    previous = 1.0;"),
            SOURCE.replace("    previous = 1.0;", "    f64 final_scale;\n    previous = 1.0;"),
            SOURCE.replace("    previous = 1.0;", "    previous *= 1.0;"),
            SOURCE.replace("    previous = 1.0;", "    hidden(previous);\n    previous = 1.0;"),
            SOURCE.replace("    previous = 1.0;", "    goto aside;\n    previous = 1.0;"),
        ] {
            assert!(scoped_double_product(&source, "sample", HEADER, TARGET).is_none(), "{source}");
        }
        for header in [
            "typedef volatile double f64;\ntypedef float f32;\n",
            "#define f64 volatile double\ntypedef float f32;\n",
            "#define double volatile double\ntypedef double f64;\ntypedef float f32;\n",
            "#include <types.h>\ntypedef double f64;\ntypedef float f32;\n",
        ] {
            assert!(scoped_double_product(SOURCE, "sample", header, TARGET).is_none(), "{header}");
        }
        let wrong = TARGET.replace("mul.d $f0, $f10, $f14", "mul.d $f0, $f16, $f14");
        assert!(scoped_double_product(SOURCE, "sample", HEADER, &wrong).is_none());
        let wrong = TARGET.replace("%lo(final_scale+0x4)", "%lo(near_scale+0x4)");
        assert!(scoped_double_product(SOURCE, "sample", HEADER, &wrong).is_none());
    }
}
