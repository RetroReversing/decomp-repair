//! Rust-only repair: a float computed in a temporary and negated or chained into a second one, written in place on
//! the variable the target keeps in one register.
//!
//! KMC GCC 2.7.2 (`-O2 -g`) allocates one register per source variable, so m2c's temporaries (`var_x_2`, `temp_y`)
//! that the target never had cost an extra register and move every neighbouring float. A 213-instruction menu
//! handler (a float spin and a slide offset) went from 365 to 0 through four such edits that no family offered;
//! each is a named rewrite here:
//! * `negate_after_arms`: `if (c) { t = A; } else { t = B; } x = -t;` becomes the arms assigning `x` and one
//!   `x = -x;` after them (the target negates once, in place, after the join);
//! * `negate_arm_literals`: `if (c) { x = -K; } else { x = -(E); }` becomes `x = K` / `x = E` and one `x = -x;`
//!   (the target loads `1280.0f` and negates it at run time, never `-1280.0f`);
//! * `product_quotient_in_place`: `v = (w * g) / h; w = v;` becomes `w = w * g; v = w / h; w = v;`;
//! * `chain_into_dying_operand`: `t = P; ... t -= (Q - v);` where `v` is only ever assigned afterwards becomes
//!   `v = Q - v; v = P - v;` and the later reads of `t` read `v`.
//! Every form checks that the temporary has no other use, so each child is the same program.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_inplace_negate_chain",
    families: &["negate_after_arms", "negate_arm_literals", "product_quotient_in_place", "chain_into_dying_operand"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 8;
const LITERAL: &str = r"[0-9][0-9A-Za-z_.]*";

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The offsets where the whole word `w` occurs in `t`.
fn words(t: &[char], w: &str) -> Vec<usize> {
    let w: Vec<char> = w.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + w.len() <= t.len() {
        if t[i..i + w.len()] == w[..]
            && (i == 0 || !is_word(t[i - 1]))
            && t.get(i + w.len()).is_none_or(|c| !is_word(*c))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// `name` is declared with a float type somewhere in the function.
fn is_float(region: &[char], name: &str) -> bool {
    let p = format!(r"\b(?:f32|f64|float|double)\s+(?:[^;(){{}}]*,\s*)?{name}\b[^;(){{}}]*;");
    re(&p).search(region, 0).is_some()
}

/// Uses of `name` that are not its declaration (`f32 a, name;`).
fn uses(region: &[char], name: &str) -> usize {
    let decls = re(&format!(r"\b(?:f32|f64|float|double)\s+(?:[^;(){{}}]*,\s*)?{name}\b[^;(){{}}]*;")).find_all(region);
    let in_decl: usize = decls.iter().map(|d| words(&region[d[0].unwrap()..d[1].unwrap()], name).len()).sum();
    words(region, name).len() - in_decl
}

fn mentions(expr: &[char], name: &str) -> bool {
    !words(expr, name).is_empty()
}

fn negate_after_arms(source: &[char], clean: &[char], region: (usize, usize), out: &mut Vec<Text>) {
    let p = format!(
        r"if\s*\((?P<c>[^{{}};]*)\)\s*\{{\s*(?P<t>{i})\s*=\s*(?P<a>[^;{{}}]*);\s*\}}\s*else\s*\{{\s*(?P=t)\s*=\s*(?P<b>[^;{{}}]*);\s*\}}\s*(?P<x>{i})\s*=\s*-\s*(?P=t)\s*;",
        i = IDENT
    );
    let r = &clean[region.0..region.1];
    for hit in finditer(&re(&p), clean, region.0, region.1) {
        let (c, t, a, b, x) = (group(clean, &hit, 1), text(group(clean, &hit, 2)), group(clean, &hit, 3), group(clean, &hit, 4), text(group(clean, &hit, 5)));
        if t == x || mentions(a, &x) || mentions(b, &x) || uses(r, &t) != 3 || !is_float(r, &t) || !is_float(r, &x) {
            continue;
        }
        let new = format!("if ({}) {{ {x} = {}; }} else {{ {x} = {}; }}\n    {x} = -{x};", text(c), text(a).trim(), text(b).trim());
        let e: Vec<Edit> = vec![(hit[0].unwrap(), hit[1].unwrap(), cs(&new))];
        out.push(edit(source, &e));
    }
}

/// One arm's value without its negation: `-K` or `-(E)`.
fn unnegated(arm: &str) -> Option<String> {
    let a = arm.trim();
    let rest = a.strip_prefix('-')?.trim();
    if let Some(inner) = rest.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return Some(inner.trim().to_string());
    }
    let ok = rest.chars().next().is_some_and(|c| c.is_ascii_digit()) && rest.chars().all(|c| is_word(c) || c == '.');
    ok.then(|| rest.to_string())
}

fn negate_arm_literals(source: &[char], clean: &[char], region: (usize, usize), out: &mut Vec<Text>) {
    let p = format!(
        r"if\s*\((?P<c>[^{{}};]*)\)\s*\{{\s*(?P<x>{i})\s*=\s*(?P<a>[^;{{}}]*);\s*\}}\s*else\s*\{{\s*(?P=x)\s*=\s*(?P<b>[^;{{}}]*);\s*\}}",
        i = IDENT
    );
    let r = &clean[region.0..region.1];
    for hit in finditer(&re(&p), clean, region.0, region.1) {
        let x = text(group(clean, &hit, 2));
        let (Some(a), Some(b)) = (unnegated(&text(group(clean, &hit, 3))), unnegated(&text(group(clean, &hit, 4)))) else { continue };
        if !is_float(r, &x) || mentions(&cs(&a), &x) || mentions(&cs(&b), &x) {
            continue;
        }
        let _ = LITERAL;
        let new = format!("if ({}) {{ {x} = {a}; }} else {{ {x} = {b}; }}\n    {x} = -{x};", text(group(clean, &hit, 1)));
        let e: Vec<Edit> = vec![(hit[0].unwrap(), hit[1].unwrap(), cs(&new))];
        out.push(edit(source, &e));
    }
}

fn product_quotient_in_place(source: &[char], clean: &[char], region: (usize, usize), out: &mut Vec<Text>) {
    let p = format!(
        r"(?P<v>{i})\s*=\s*\(\s*(?P<w>{i})\s*\*\s*(?P<g>{i})\s*\)\s*/\s*(?P<h>{k})\s*;\s*(?P=w)\s*=\s*(?P=v)\s*;",
        i = IDENT,
        k = LITERAL
    );
    let r = &clean[region.0..region.1];
    for hit in finditer(&re(&p), clean, region.0, region.1) {
        let (v, w, g, h) = (text(group(clean, &hit, 1)), text(group(clean, &hit, 2)), text(group(clean, &hit, 3)), text(group(clean, &hit, 4)));
        if v == w || g == v || g == w || !is_float(r, &v) || !is_float(r, &w) {
            continue;
        }
        let new = format!("{w} = {w} * {g};\n        {v} = {w} / {h};\n        {w} = {v};");
        let e: Vec<Edit> = vec![(hit[0].unwrap(), hit[1].unwrap(), cs(&new))];
        out.push(edit(source, &e));
    }
}

/// The statement around offset `at` (from after the previous `;`, `{` or `}` to its `;`).
fn statement(t: &[char], at: usize) -> (usize, usize) {
    let mut s = at;
    while s > 0 && !matches!(t[s - 1], ';' | '{' | '}') {
        s -= 1;
    }
    let mut e = at;
    while e < t.len() && t[e] != ';' {
        e += 1;
    }
    (s, (e + 1).min(t.len()))
}

fn chain_into_dying_operand(source: &[char], clean: &[char], region: (usize, usize), out: &mut Vec<Text>) {
    let second = format!(r"(?P<t>{i})\s*-=\s*\(\s*(?P<q>{k})\s*-\s*(?P<v>{i})\s*\)\s*;", i = IDENT, k = LITERAL);
    let r = &clean[region.0..region.1];
    for hit in finditer(&re(&second), clean, region.0, region.1) {
        let (t, q, v) = (text(group(clean, &hit, 1)), text(group(clean, &hit, 2)), text(group(clean, &hit, 3)));
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if t == v || !is_float(r, &t) || !is_float(r, &v) {
            continue;
        }
        // the nearest earlier `t = P;`, with nothing between that touches `t` or assigns `v`
        let first = re(&format!(r"\b{t}\s*=\s*(?P<p>{LITERAL})\s*;"));
        let Some(init) = finditer(&first, clean, region.0, hs).into_iter().last() else { continue };
        let (is, ie) = (init[0].unwrap(), init[1].unwrap());
        let p = text(group(clean, &init, 1));
        let between = &clean[ie..hs];
        if mentions(between, &t) || re(&format!(r"\b{v}\s*(?:[-+*/]?=[^=])")).search(between, 0).is_some() || between.contains(&'{') || between.contains(&'}') {
            continue;
        }
        // afterwards `v` is assigned before it is read on every path: its first mention is `v = ...` in straight-line
        // code, or the first statement of both arms of the next `if`/`else`
        let rest = &clean[he..region.1];
        let v_ok = match words(rest, &v).first() {
            None => true,
            Some(&o) => {
                let after = |j: usize| {
                    let mut j = j;
                    while rest.get(j).is_some_and(|c| c.is_whitespace()) {
                        j += 1;
                    }
                    rest.get(j) == Some(&'=') && rest.get(j + 1) != Some(&'=')
                };
                let prefix = &rest[..o];
                let straight = !prefix.contains(&'{') && !prefix.contains(&'}') && after(o + v.len());
                let arm = after(o + v.len())
                    && re(r"(?:^|[;}])\s*if\s*\([^{};]*\)\s*\{\s*$").search(prefix, 0).is_some()
                    && prefix.iter().filter(|c| **c == '{' || **c == '}').count() == 1;
                let other = re(&format!(r"\}}\s*else\s*\{{\s*{v}\s*=[^=]"))
                    .search(rest, o)
                    .is_some_and(|m| !rest[o..m[0].unwrap()].contains(&'{'));
                straight || (arm && other)
            }
        };
        if !v_ok {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let mut ok = true;
        let assign = re(&format!(r"^\s*{v}\s*=[^=]"));
        for o in words(rest, &t) {
            let (ss, se) = statement(rest, o);
            let stmt = &rest[ss..se];
            let rhs_has_v = stmt.iter().skip_while(|c| **c != '=').skip(1).collect::<Vec<_>>().len() > 0
                && mentions(&stmt[stmt.iter().position(|c| *c == '=').unwrap() + 1..], &v);
            if assign.search(stmt, 0).is_none() || rhs_has_v {
                ok = false;
                break;
            }
            edits.push((he + o, he + o + t.len(), cs(&v)));
        }
        if !ok {
            continue;
        }
        edits.push((hs, he, cs(&format!("{v} = {q} - {v};\n    {v} = {p} - {v};"))));
        edits.push((is, ie, vec![]));
        out.push(edit(source, &edits));
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let region = (part.opening + 1, part.end);
    let mut found: Vec<(&str, Text)> = vec![];
    for (family, f) in [
        ("negate_after_arms", negate_after_arms as fn(&[char], &[char], (usize, usize), &mut Vec<Text>)),
        ("negate_arm_literals", negate_arm_literals),
        ("product_quotient_in_place", product_quotient_in_place),
        ("chain_into_dying_operand", chain_into_dying_operand),
    ] {
        let mut v = vec![];
        f(source, &part.clean, region, &mut v);
        v.truncate(LIMIT);
        found.extend(v.into_iter().map(|t| (family, t)));
    }
    found.into_iter().filter(|(_, t)| t != source).map(|(f, t)| (cs(f), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_inplace_negate_chain.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(s: &str) -> Text {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (f.iter().collect(), t.iter().collect())).collect()
    }

    #[test]
    fn temporary_negated_after_the_arms_becomes_one_in_place_negation() {
        let src = "void f(s32 n) {\n    f32 a;\n    f32 b;\n    if (n == 1) {\n        a = 1.5f;\n    } else {\n        a = 2.5f * 3.0f;\n    }\n    b = -a;\n}\n";
        let out = run(src);
        let (_, t) = out.iter().find(|(f, _)| f == "negate_after_arms").expect("child");
        assert!(t.contains("if (n == 1) { b = 1.5f; } else { b = 2.5f * 3.0f; }") && t.contains("b = -b;"));
    }

    #[test]
    fn a_temporary_used_elsewhere_is_kept() {
        let src = "void f(s32 n) {\n    f32 a;\n    f32 b;\n    if (n == 1) { a = 1.5f; } else { a = 2.5f; }\n    b = -a;\n    g(a);\n}\n";
        assert!(run(src).iter().all(|(f, _)| f != "negate_after_arms"));
    }

    #[test]
    fn negated_arm_values_sink_into_one_negation() {
        let src = "void f(s32 n, s32 m) {\n    f32 x;\n    if (n == 1) {\n        x = -1280.0f;\n    } else {\n        x = -((f32) m * 51.2f + 1280.0f);\n    }\n    g(x);\n}\n";
        let out = run(src);
        let (_, t) = out.iter().find(|(f, _)| f == "negate_arm_literals").expect("child");
        assert!(t.contains("{ x = 1280.0f; } else { x = (f32) m * 51.2f + 1280.0f; }") && t.contains("x = -x;"));
    }

    #[test]
    fn an_arm_that_is_not_negated_is_left_alone() {
        let src = "void f(s32 n) {\n    f32 x;\n    if (n == 1) { x = -1.0f; } else { x = 2.0f; }\n}\n";
        assert!(run(src).iter().all(|(f, _)| f != "negate_arm_literals"));
    }

    #[test]
    fn product_then_quotient_is_staged_in_the_first_operand() {
        let src = "void f(void) {\n    f32 v;\n    f32 w;\n    v = (w * gStep) / 2.0f;\n    w = v;\n}\n";
        let out = run(src);
        let (_, t) = out.iter().find(|(f, _)| f == "product_quotient_in_place").expect("child");
        assert!(t.contains("w = w * gStep;") && t.contains("v = w / 2.0f;") && t.contains("w = v;"));
    }

    #[test]
    fn a_chain_runs_in_place_on_the_operand_that_dies() {
        let src = "void f(s32 n) {\n    f32 t;\n    f32 v;\n    t = 3.14f;\n    g(v);\n    t -= (1.57f - v);\n    if (n < 0) {\n        v = h() - t;\n    } else {\n        v = t + h();\n    }\n}\n";
        let out = run(src);
        let (_, s) = out.iter().find(|(f, _)| f == "chain_into_dying_operand").expect("child");
        assert!(s.contains("v = 1.57f - v;") && s.contains("v = 3.14f - v;") && s.contains("v = h() - v;") && s.contains("v = v + h();"));
        assert!(!s.contains("t = 3.14f;"));
    }

    #[test]
    fn a_chain_whose_operand_is_read_later_is_kept() {
        let src = "void f(void) {\n    f32 t;\n    f32 v;\n    t = 3.14f;\n    t -= (1.57f - v);\n    g(v);\n    v = t;\n}\n";
        assert!(run(src).iter().all(|(f, _)| f != "chain_into_dying_operand"));
    }
}
