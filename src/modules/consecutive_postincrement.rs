//! consecutive_postincrement.py: reads of `p[0]`, `p[1]`, ... followed by `p += n;`, written as the post-incremented cursor
//! (`*p++`). Complete for every argument.
use super::csource::decimal_value;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, rfind_ch, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "consecutive_postincrement";
const LIMIT: usize = 8;

/// `int(digits)` for a run of decimal digits, saturated (callers only compare against 1..=8).
fn digits(t: &[char]) -> u64 {
    t.iter().fold(0u64, |a, &c| a.saturating_mul(10).saturating_add(decimal_value(c) as u64))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body().to_vec();
    let step_re = re(&format!(
        r"(?<=;)\s*(?:(?P<name>{IDENT})\s*\+=\s*(?P<count>\d+)|(?P<again>{IDENT})\s*=\s*(?P=again)\s*\+\s*(?P<more>\d+)|(?P<one>{IDENT})\+\+)\s*;"
    ));
    let mut out = vec![];
    for step in finditer(&step_re, clean, part.opening, part.end) {
        let (cursor, count): (Text, u64) = if let Some(c) = grp(clean, &step, 1) {
            (c.to_vec(), digits(grp(clean, &step, 2).unwrap()))
        } else if let Some(c) = grp(clean, &step, 3) {
            (c.to_vec(), digits(grp(clean, &step, 4).unwrap()))
        } else {
            (grp(clean, &step, 5).unwrap().to_vec(), 1)
        };
        if !(1..=8).contains(&count) || address_taken(&body, &cursor) {
            continue;
        }
        let count = count as usize;
        let cur: String = escape(&cursor).iter().collect();
        let (step_start, step_end) = span(&step, 0);
        let mut end = step_start;
        let mut accesses: Vec<(usize, usize)> = vec![];
        for index in (0..count).rev() {
            let semicolon = end - 1;
            if clean[semicolon] != ';' {
                break;
            }
            let start = [';', '{', '}'].iter().map(|&c| rfind_ch(clean, c, part.opening, semicolon).map_or(-1, |p| p as isize)).max().unwrap() + 1;
            let start = start as usize;
            let statement = slice(clean, start, semicolon);
            let mut access = format!(r"\b{cur}\s*\[\s*{index}\s*\]");
            if index == 0 {
                access.push_str(&format!(r"|\*\s*{cur}\b(?!\s*(?:\+\+|--|\[))"));
            }
            let hits = finditer(&re(&access), statement, 0, statement.len());
            let plain = fullmatch(&[&cs(r"\s*[^=]*[^-+*/%&|^<>=!]=(?!=)[^=]*")], 0, statement);
            // the body of an unbraced `if` or `for` (whose head's own `;` may have cut it) does not run once before the step
            let headed = re(r"^\s*(?:if|else|for|while|do|switch)\b").search(statement, 0).is_some()
                || statement.iter().filter(|&&c| c == ')').count() > statement.iter().filter(|&&c| c == '(').count();
            if headed || hits.len() != 1 || plain.is_none() || re(&format!(r"\b{cur}\b")).find_all(statement).len() != 1 {
                break;
            }
            accesses.push((start + hits[0][0].unwrap(), start + hits[0][1].unwrap()));
            end = start;
        }
        if accesses.len() != count {
            continue;
        }
        let star: Text = cs(&format!("*{}++", cursor.iter().collect::<String>()));
        let mut changes: Vec<Edit> = accesses.iter().map(|&(a, b)| (a, b, star.clone())).collect();
        changes.push((step_start, step_end, vec![]));
        out.push((cs(FAMILY), edit(source, &changes)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "consecutive_postincrement.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p, s32 *v) {\n    s32 a;\n    s32 i;\n    a = *v;\n    v++;\n    g(a);\n}\n";
        assert_eq!(run_all(src).len(), 1);
        for head in ["if (p)\n        ", "if (p) g(1);\n    else\n        ", "for (i = 0; i < p; i++)\n        "] {
            assert!(run_all(&src.replace("    a = *v", &format!("    {head}a = *v"))).is_empty(), "{head}");
        }
    }
}
