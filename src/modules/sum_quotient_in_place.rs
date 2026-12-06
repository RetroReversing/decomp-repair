//! Rust-only repair: a float quotient of a sum, `x = (w + A + B) / d;`, written in place as one accumulator.
//!
//! KMC GCC 2.7.2 (`-O2 -g`) gives each source variable its own register and evaluates a compound assignment into
//! its left operand, so `x = (w + A + B) / d;` (m2c's form, with `w` a weight chosen just before: `w = 25.0f; if (i
//! == 0) w = 50.0f;`) puts the sum and the quotient in other registers than a target written as one variable that
//! accumulates in place: `x = 25.0f; if (i == 0) x = 50.0f; x += A; x += B; x /= d;` (`add.s $f4,$f4,$f2;
//! add.s $f4,$f4,$f0; div.s $f4,$f4,$f6`). A 303-instruction target picker went 570 -> 475 by sharing the variable
//! and 475 -> 430 by the in-place steps (570 -> 430 as this family's combined child), and the shared variable also
//! fixed two other loops' quotient registers. Families:
//! * `sum_quotient_shared_accumulator`: both at once: every `w = ...;` becomes `x = ...;` and the statement becomes
//!   `x += A; x += B; x /= d;`;
//! * `sum_quotient_shared_variable`: only the renaming, `x = (x + A + B) / d;`;
//! * `sum_quotient_in_place`: only the in-place steps, `w` kept: `x = w; x += A; x += B; x /= d;` (or, when `w` is
//!   `x` already, without the copy).
//! `w` is renamed only when it is a float local that is only ever assigned (never read elsewhere), every assignment
//! comes before the statement and `x` is not mentioned from the first of them to the statement, so every child is the
//! same program.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sum_quotient_in_place",
    families: &["sum_quotient_shared_accumulator", "sum_quotient_shared_variable", "sum_quotient_in_place"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 8;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The offsets where the whole word `w` occurs in `t`.
fn words(t: &[char], w: &str) -> Vec<usize> {
    let w: Vec<char> = w.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + w.len() <= t.len() {
        if t[i..i + w.len()] == w[..] && (i == 0 || !is_word(t[i - 1])) && t.get(i + w.len()).is_none_or(|c| !is_word(*c)) {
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

fn decl_regex(name: &str) -> String {
    format!(r"\b(?:f32|f64|float|double)\s+(?:[^;(){{}}]*,\s*)?{name}\b[^;(){{}}]*;")
}

/// The terms of `A + B + ...` split at the `+` signs outside parentheses; `None` when unbalanced, empty or when an
/// operator at the top level (a `-`, a comparison, a comma) would make the split unfaithful.
fn terms(t: &[char]) -> Option<Vec<Text>> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut cur: Text = vec![];
    for (k, &c) in t.iter().enumerate() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            '+' if depth == 0 => {
                let prev = t[..k].iter().rev().find(|c| !c.is_whitespace());
                // `1.0e+3` is a literal, not a sum
                if prev.is_some_and(|p| *p == 'e' || *p == 'E') && k >= 2 && t[k - 2].is_ascii_digit() {
                    cur.push(c);
                    continue;
                }
                out.push(cur.clone());
                cur.clear();
                continue;
            }
            '-' | '?' | ':' | ',' | '=' | '<' | '>' | '&' | '|' if depth == 0 => {
                let prev = t[..k].iter().rev().find(|c| !c.is_whitespace());
                if c == '-' && (prev.is_none() || prev.is_some_and(|p| *p == '(')) {
                    cur.push(c);
                    continue;
                }
                return None;
            }
            _ => {}
        }
        cur.push(c);
    }
    if depth != 0 {
        return None;
    }
    out.push(cur);
    let out: Vec<Text> = out.into_iter().map(|t| text(&t).trim().chars().collect::<Text>()).collect();
    if out.iter().any(|t| t.is_empty()) {
        return None;
    }
    Some(out)
}

/// `name = ...;` at `at` is a whole plain assignment whose right side does not read `name`.
fn assignment_ok(region: &[char], at: usize, name: &str) -> bool {
    let mut j = at + name.chars().count();
    while region.get(j).is_some_and(|c| c.is_whitespace()) {
        j += 1;
    }
    if region.get(j) != Some(&'=') || region.get(j + 1) == Some(&'=') {
        return false;
    }
    let mut k = at;
    while k > 0 && region[k - 1].is_whitespace() {
        k -= 1;
    }
    if k > 0 && !matches!(region[k - 1], ';' | '{' | '}' | ')') {
        return false;
    }
    let mut e = j + 1;
    while e < region.len() && region[e] != ';' {
        e += 1;
    }
    words(&region[j + 1..e.min(region.len())], name).is_empty()
}

fn steps(x: &str, ts: &[Text], d: &str) -> String {
    let mut s: Vec<String> = ts.iter().map(|t| format!("{x} += {};", text(t))).collect();
    s.push(format!("{x} /= {d};"));
    s.join("\n            ")
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let region = &clean[lo..hi];
    let pattern = format!(r"\b(?P<x>{i})\s*=\s*\(\s*(?P<y>{i})\s*\+(?P<rest>[^;]*)\)\s*/\s*(?P<d>[^;]+?)\s*;", i = IDENT);
    let mut found: Vec<(&str, Text)> = vec![];
    for hit in finditer(&re(&pattern), clean, lo, hi) {
        let (x, y) = (text(group(clean, &hit, 1)), text(group(clean, &hit, 2)));
        let rest = group(clean, &hit, 3).to_vec();
        let d = text(group(clean, &hit, 4)).trim().to_string();
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let Some(ts) = terms(&rest) else { continue };
        if re(&decl_regex(&x)).search(region, 0).is_none() || !words(&cs(&d), &x).is_empty() || !words(&cs(&d), &y).is_empty() {
            continue;
        }
        if ts.iter().any(|t| !words(t, &x).is_empty() || !words(t, &y).is_empty()) || d.contains('=') {
            continue;
        }
        if x == y {
            found.push(("sum_quotient_in_place", edit(source, &[(hs, he, cs(&steps(&x, &ts, &d)))])));
            continue;
        }
        let copy = format!("{x} = {y};\n            {}", steps(&x, &ts, &d));
        found.push(("sum_quotient_in_place", edit(source, &[(hs, he, cs(&copy))])));
        // renaming `y` to `x`: `y` is a float local that is only assigned before the statement, and `x` is free from
        // its first assignment up to the statement
        let decls = re(&decl_regex(&y)).find_all(region);
        if decls.len() != 1 {
            continue;
        }
        let (ds, de) = (lo + decls[0][0].unwrap(), lo + decls[0][1].unwrap());
        let read_at = hs + words(&clean[hs..he], &y)[0];
        let mut renames: Vec<usize> = vec![];
        let mut ok = true;
        for o in words(region, &y) {
            let at = lo + o;
            if (ds..de).contains(&at) || at == read_at {
                continue;
            }
            if at > hs || !assignment_ok(clean, at, &y) {
                ok = false;
                break;
            }
            renames.push(at);
        }
        let Some(&first) = renames.first() else { continue };
        if !ok || !words(&clean[first..hs], &x).is_empty() {
            continue;
        }
        // drop `f32 y;` when it declares only `y`
        let decl_text = text(&clean[ds..de]);
        let lone = re(&format!(r"^(?:f32|f64|float|double)\s+{y}\s*;$")).search(&cs(&decl_text), 0).is_some();
        let mut base: Vec<Edit> = renames.iter().map(|&a| (a, a + y.chars().count(), cs(&x))).collect();
        if lone {
            let mut s = ds;
            while s > lo && matches!(clean[s - 1], ' ' | '\t') {
                s -= 1;
            }
            let e = if clean.get(de) == Some(&'\n') { de + 1 } else { de };
            base.push((s, e, vec![]));
        }
        let mut shared = base.clone();
        shared.push((read_at, read_at + y.chars().count(), cs(&x)));
        found.push(("sum_quotient_shared_variable", edit(source, &shared)));
        let mut both = base;
        both.push((hs, he, cs(&steps(&x, &ts, &d))));
        found.push(("sum_quotient_shared_accumulator", edit(source, &both)));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for family in REPAIR_META.families {
        out.extend(found.iter().filter(|(f, t)| f == family && t != source).take(LIMIT).map(|(f, t)| (cs(f), t.clone())));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sum_quotient_in_place.variants" => {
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

    const PICKER: &str = "void f(s32 i, s32 a, s32 b, f32 dist) {\n    f32 s;\n    f32 w;\n    w = 25.0f;\n    if (i == 0) {\n        w = 50.0f;\n    }\n    s = (w + (f32) (a - b) * 20.0f + (f32) (a - 5) * 10.0f) / dist;\n    g(s);\n}\n";

    #[test]
    fn weight_and_quotient_become_one_accumulator() {
        let out = run(PICKER);
        let (_, t) = out.iter().find(|(f, _)| f == "sum_quotient_shared_accumulator").expect("child");
        assert!(t.contains("s = 25.0f;") && t.contains("s = 50.0f;"), "{t}");
        assert!(t.contains("s += (f32) (a - b) * 20.0f;\n            s += (f32) (a - 5) * 10.0f;\n            s /= dist;"), "{t}");
        assert!(!t.contains("f32 w;") && !t.contains("w ="), "{t}");
    }

    #[test]
    fn each_half_is_offered_alone() {
        let out = run(PICKER);
        let (_, t) = out.iter().find(|(f, _)| f == "sum_quotient_shared_variable").expect("child");
        assert!(t.contains("s = (s + (f32) (a - b) * 20.0f + (f32) (a - 5) * 10.0f) / dist;"), "{t}");
        let (_, t) = out.iter().find(|(f, _)| f == "sum_quotient_in_place").expect("child");
        assert!(t.contains("s = w;\n            s += (f32) (a - b) * 20.0f;"), "{t}");
    }

    #[test]
    fn a_weight_read_elsewhere_is_not_renamed() {
        let src = PICKER.replace("    g(s);\n", "    g(s);\n    g(w);\n");
        assert!(run(&src).iter().all(|(f, _)| f != "sum_quotient_shared_accumulator"));
    }

    #[test]
    fn a_result_read_before_the_statement_is_not_merged() {
        let src = PICKER.replace("    w = 25.0f;\n", "    w = 25.0f;\n    g(s);\n");
        assert!(run(&src).iter().all(|(f, _)| f != "sum_quotient_shared_accumulator"));
    }

    #[test]
    fn a_difference_is_not_split() {
        let src = PICKER.replace("+ (f32) (a - 5)", "- (f32) (a - 5)");
        assert!(run(&src).is_empty());
    }
}
