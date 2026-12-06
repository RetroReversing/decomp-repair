//! A `return K;` written with another constant the function returns elsewhere.
//!
//! m2c's result variable (`var_v0 = 1; ... return 0;`) records one value per path, and a path whose delay slot
//! had already set `$v0` is easy to read wrongly: a menu-scroll function (KMC gcc 2.7.2 `-O2 -g`) whose first arm
//! ended `negate both axes; return 0;` was really `return 1;` (the `bnez` delay slot is `addiu $v0,$zero,1`, taken or
//! not), a 100-point gap that no other family can close because nothing else rewrites the value of a return.
//! Each child changes one `return <integer literal>;` of the function to another literal found in a sibling
//! `return` of the same function; the judge keeps the one the target agrees with.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "return_constant_swap",
    families: &["return_constant_swap"],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// Children are bounded: a function with many distinct return constants (a switch's table) is not this shape.
const MAX_CONSTANTS: usize = 4;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The `{ ... }` body of the function called `name`, as a char range.
fn body_range(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let n = name.len();
    if n == 0 || source.len() < n {
        return None;
    }
    let mut i = 0;
    while i + n < source.len() {
        let at_word = (i == 0 || !is_ident(source[i - 1])) && &source[i..i + n] == name;
        if at_word && !is_ident(source[i + n]) {
            let mut j = i + n;
            while j < source.len() && source[j].is_whitespace() {
                j += 1;
            }
            if j < source.len() && source[j] == '(' {
                let mut depth = 0i32;
                while j < source.len() {
                    match source[j] {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                j += 1;
                while j < source.len() && source[j].is_whitespace() {
                    j += 1;
                }
                if j < source.len() && source[j] == '{' {
                    let start = j;
                    let mut depth = 0i32;
                    while j < source.len() {
                        match source[j] {
                            '{' => depth += 1,
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    return Some((start, j + 1));
                                }
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    return None;
                }
            }
        }
        i += 1;
    }
    None
}

/// Every `return <literal>;` in `[from, to)`: (literal start, literal end, literal text).
fn literal_returns(source: &[char], from: usize, to: usize) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let word: Vec<char> = "return".chars().collect();
    let mut i = from;
    while i + word.len() < to {
        if source[i..i + word.len()] == word[..]
            && (i == from || !is_ident(source[i - 1]))
            && !is_ident(source[i + word.len()])
        {
            let mut j = i + word.len();
            while j < to && source[j].is_whitespace() {
                j += 1;
            }
            let start = j;
            if j < to && source[j] == '-' {
                j += 1;
            }
            let digits = j;
            while j < to && source[j].is_ascii_digit() {
                j += 1;
            }
            let end = j;
            while j < to && source[j].is_whitespace() {
                j += 1;
            }
            if end > digits && j < to && source[j] == ';' {
                out.push((start, end, source[start..end].iter().collect()));
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((from, to)) = body_range(source, name) else { return Vec::new() };
    let returns = literal_returns(source, from, to);
    let mut constants: Vec<String> = Vec::new();
    for (_, _, lit) in &returns {
        if !constants.contains(lit) {
            constants.push(lit.clone());
        }
    }
    if constants.len() < 2 || constants.len() > MAX_CONSTANTS {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (start, end, lit) in &returns {
        for other in &constants {
            if other == lit {
                continue;
            }
            let mut candidate = Vec::with_capacity(source.len());
            candidate.extend_from_slice(&source[..*start]);
            candidate.extend(other.chars());
            candidate.extend_from_slice(&source[*end..]);
            out.push((cs("return_constant_swap"), candidate));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "return_constant_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        let s: Vec<char> = src.chars().collect();
        variants(&s, &cs(name)).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn swaps_each_return_to_the_other_constant() {
        let src = "s32 f(s32 *a) {\n    if (a[0]) {\n        a[1] = 0;\n        return 0;\n    }\n    return 1;\n}\n";
        let out = run(src, "f");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("return 1;\n    }\n    return 1;"));
        assert!(out[1].contains("return 0;\n    }\n    return 0;"));
    }

    #[test]
    fn leaves_other_functions_and_single_constant_alone() {
        let src = "s32 g(void) {\n    return 5;\n}\ns32 f(void) {\n    return 0;\n}\n";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn ignores_non_literal_returns_and_big_tables() {
        let src = "s32 f(s32 x) {\n    if (x) {\n        return x;\n    }\n    return 2;\n}\n";
        assert!(run(src, "f").is_empty());
        let many = "s32 f(s32 x) {\n    if (x==1) return 1;\n    if (x==2) return 2;\n    if (x==3) return 3;\n    if (x==4) return 4;\n    return 5;\n}\n";
        assert!(run(many, "f").is_empty());
    }

    #[test]
    fn negative_literals_are_constants() {
        let out = run("s32 f(s32 x) {\n    if (x) {\n        return -1;\n    }\n    return 0;\n}\n", "f");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("return 0;\n    }\n    return 0;"));
    }
}
