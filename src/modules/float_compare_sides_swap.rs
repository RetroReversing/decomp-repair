//! Rust-only repair: swap the two parenthesized sides of a float comparison and mirror its operator
//! (`(a + b) < (x - c)` -> `(x - c) > (a + b)`), which keeps the meaning.
//!
//! On MIPS GCC 2.7 the order the two sides are written in is the order their pseudos are created, so it
//! decides which float register each side lands in (and the `c.lt.s` operand order). The
//! `float_compare_operand_flip` family only mirrors the operator of a negated compare, which changes the
//! meaning; this one is the semantics-preserving rewrite for computed (non-load) sides.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_compare_sides_swap",
    families: &["float_compare_sides_swap"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_compare_sides_swap";

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Index of the `(` matching the `)` at `close`, scanning back no earlier than `lo`.
fn open_of(t: &[char], close: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = close;
    loop {
        match t[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
        if i == lo {
            return None;
        }
        i -= 1;
    }
}

/// Index of the `)` matching the `(` at `open`, scanning forward no later than `hi`.
fn close_of(t: &[char], open: usize, hi: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in open..hi {
        match t[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

/// True when the text has an assignment or an increment, which swapping would reorder.
fn has_effect(side: &[char]) -> bool {
    let n = side.len();
    for i in 0..n {
        let c = side[i];
        if (c == '+' || c == '-') && i + 1 < n && side[i + 1] == c {
            return true;
        }
        if c == '=' {
            let prev = if i > 0 { side[i - 1] } else { ' ' };
            let next = if i + 1 < n { side[i + 1] } else { ' ' };
            if !matches!(prev, '=' | '!' | '<' | '>') && next != '=' {
                return true;
            }
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end);
    let body: String = clean[..hi].iter().collect();
    if !["f32", "f64", "float", "double"].iter().any(|k| body.contains(k)) {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut i = lo;
    while i < hi {
        let c = clean[i];
        if c != '<' && c != '>' {
            i += 1;
            continue;
        }
        let prev = if i > lo { clean[i - 1] } else { ' ' };
        let mut oe = i + 1;
        if oe < hi && clean[oe] == '=' {
            oe += 1;
        }
        let next = if oe < hi { clean[oe] } else { ' ' };
        // shifts, `->`, `<<=` and the like are not comparisons
        if prev == c || prev == '-' || next == c || (oe == i + 1 && next == '=') {
            i = oe;
            continue;
        }
        let op: String = clean[i..oe].iter().collect();
        // left side: `)` before the operator
        let mut l = i;
        while l > lo && clean[l - 1].is_whitespace() {
            l -= 1;
        }
        let mut r = oe;
        while r < hi && clean[r].is_whitespace() {
            r += 1;
        }
        if l <= lo || r >= hi || clean[l - 1] != ')' || clean[r] != '(' {
            i = oe;
            continue;
        }
        let (Some(ls), Some(re_)) = (open_of(clean, l - 1, lo), close_of(clean, r, hi)) else {
            i = oe;
            continue;
        };
        // a call such as `f(x) < (y)` is not a parenthesized side
        if ls > lo && (is_ident(clean[ls - 1])) {
            i = oe;
            continue;
        }
        let left = &clean[ls..l];
        let right = &clean[r..=re_];
        if has_effect(left) || has_effect(right) {
            i = oe;
            continue;
        }
        let flipped = match op.as_str() {
            "<" => ">",
            ">" => "<",
            "<=" => ">=",
            _ => "<=",
        };
        let mut text: Vec<char> = right.to_vec();
        text.push(' ');
        text.extend(flipped.chars());
        text.push(' ');
        text.extend_from_slice(left);
        let cand = edit(source, &[(ls, re_ + 1, text)]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
        i = oe;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_compare_sides_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn swaps_sides_and_mirrors_inside_a_negated_compare() {
        let r = all("s32 func(f32 x, f32 t0, f32 t1, f32 t2) {\n    if (!((t2 + t1) < (x - t0))) {\n        return 1;\n    }\n    return 0;\n}\n");
        assert!(r.iter().any(|t| t.contains("if (!((x - t0) > (t2 + t1)))")), "{r:?}");
    }

    #[test]
    fn keeps_less_equal_meaning() {
        let r = all("s32 func(f32 a, f32 b) {\n    if ((a * 2.0f) <= (b + 1.0f)) {\n        return 1;\n    }\n    return 0;\n}\n");
        assert!(r.iter().any(|t| t.contains("if ((b + 1.0f) >= (a * 2.0f))")), "{r:?}");
    }

    #[test]
    fn leaves_calls_shifts_and_effects_alone() {
        assert!(all("s32 func(f32 a, f32 b) {\n    if (g(a) < (b + 1.0f)) { return 1; }\n    return 0;\n}\n").is_empty());
        assert!(all("s32 func(f32 a, s32 n) {\n    s32 k = (n) << (2);\n    return k;\n}\n").is_empty());
        assert!(all("s32 func(f32 a, f32 b) {\n    if ((a = b) < (b + 1.0f)) { return 1; }\n    return 0;\n}\n").is_empty());
    }

    #[test]
    fn needs_a_float_in_the_function() {
        assert!(all("s32 func(s32 a, s32 b) {\n    if ((a + 1) < (b - 1)) { return 1; }\n    return 0;\n}\n").is_empty());
    }
}
