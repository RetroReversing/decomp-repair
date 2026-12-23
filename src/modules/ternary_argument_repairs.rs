//! ternary_argument_repairs.py: an `if`/`else` that fills a variable used once next, written as `?:` where it is used.
//! `None` (ni): the Python raises when the variable's one use is found only in a comment of the source.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, lstrip, re, re_m, rstrip, slice};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "ternary_argument";
const IDENT: &str = r"[A-Za-z_]\w*";

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// Whether `?:` written between these two stretches of a statement still takes the whole value: an assignment's right
/// side, a `return`, an argument, or parentheses of its own. Anywhere else an operator or a cast binds tighter and
/// would take one arm only (`v - e` became `c ? a : b - e`, wrong C that scored better than the right child).
fn stands_alone(before: &[char], after: &[char]) -> bool {
    let (before, after) = (strip(before), strip(after));
    let ends = matches!(after.first(), None | Some(&',') | Some(&')') | Some(&';') | Some(&']'));
    let starts = match before.last() {
        None | Some(&'(') | Some(&',') | Some(&'[') => true,
        // `=` and `+=`, `<<=`; not `==`, `!=`, `<=`, `>=`
        Some(&'=') => match before.len().checked_sub(2).map(|i| before[i]) {
            Some('=') | Some('!') => false,
            Some(c @ ('<' | '>')) => before.len() >= 3 && before[before.len() - 3] == c,
            _ => true,
        },
        _ => before.ends_with(&['r', 'e', 't', 'u', 'r', 'n']),
    };
    starts && ends
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let body = slice(&clean, opening, end);
    let shape = re(r"\bif\s*\(");
    let arm_re = re(&format!(r"\s*\{{\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);\s*\}}"));
    let other_re = re(&format!(r"\s*else\s*\{{\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);\s*\}}"));
    let after_re = re(r"\s*([^;{}]*);");
    let mut result = vec![];
    for hit in finditer(&shape, &clean, opening, end) {
        let cond_open = hit[1].unwrap() - 1;
        let Some(cond_close) = close_paren(&clean, cond_open) else { continue };
        let Some(arm) = arm_re.match_at(&clean, cond_close) else { continue };
        let Some(other) = other_re.match_at(&clean, arm[1].unwrap()) else { continue };
        if grp(&clean, &other, 1) != grp(&clean, &arm, 1) {
            continue;
        }
        let var = grp(&clean, &arm, 1).unwrap().to_vec();
        let v: String = escape(&var).iter().collect();
        let Some(after) = after_re.match_at(&clean, other[1].unwrap()) else { continue };
        let after1 = grp(&clean, &after, 1).unwrap();
        let word = re(&format!(r"(?<![\w.>]){v}\b"));
        if word.find_all(after1).len() != 1 {
            continue;
        }
        if re(&format!(r"(?<![\w.>]){v}\s*=(?!=)")).search(after1, 0).is_some() {
            continue;
        }
        if word.find_all(body).len() != 4 {
            continue;
        }
        let Some(declared) = re_m(&format!(r"^[ \t]*((?:[\w ]+?)[\s*]*?)\s*\b{v}\s*;")).search(body, 0) else { continue };
        let kind: Vec<String> = {
            let g = grp(body, &declared, 1).unwrap();
            let mut parts = vec![];
            let mut cur = String::new();
            for &c in g {
                if crate::scan::py_isspace(c) {
                    if !cur.is_empty() {
                        parts.push(std::mem::take(&mut cur));
                    }
                } else {
                    cur.push(c);
                }
            }
            if !cur.is_empty() {
                parts.push(cur);
            }
            parts
        };
        let kind = kind.join(" ");
        if kind.is_empty() {
            continue;
        }
        let cast = format!("({kind})");
        let s_ = |a: usize, b: usize| -> String { strip(slice(source, a, b)).iter().collect() };
        let condition = s_(cond_open + 1, cond_close - 1);
        let first = s_(arm[4].unwrap(), arm[5].unwrap());
        let second = s_(other[4].unwrap(), other[5].unwrap());
        let choice = format!("({condition}) ? {cast} ({first}) : {cast} ({second})");
        let (a1, b1) = (after[2].unwrap(), after[3].unwrap());
        let use_ = word.search(slice(source, a1, b1), 0)?;
        let at = a1 + use_[0].unwrap();
        let choice = if stands_alone(&source[a1..at], slice(source, at + var.len(), b1)) { choice } else { format!("({choice})") };
        let mut statement: Text = source[a1..at].to_vec();
        statement.extend(choice.chars());
        statement.extend_from_slice(slice(source, at + var.len(), b1));
        let line = source[..hit[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let tail = &source[line..];
        let ind_end = tail.iter().position(|&c| c != ' ' && c != '\t').unwrap_or(tail.len());
        let mut text: Text = source[..line].to_vec();
        text.extend_from_slice(&tail[..ind_end]);
        text.extend(statement);
        text.push(';');
        text.extend_from_slice(&source[after[1].unwrap()..]);
        let decl = re_m(&format!(r"^[ \t]*(?:[\w ]+?)[\s*]*\b{v}\s*;[ \t]*\n")).search(slice(&text, opening, text.len()), 0);
        if let Some(d) = decl {
            let mut t2: Text = text[..opening + d[0].unwrap()].to_vec();
            t2.extend_from_slice(&text[opening + d[1].unwrap()..]);
            text = t2;
        }
        result.push((cs(FAMILY), text));
        if result.len() >= 4 {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ternary_argument_repairs.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod dispatch_tests {
    use super::super::fmt::wire;

    #[test]
    fn blank_lines_before_the_declaration_do_not_cost_the_proposal() {
        // The declaration pattern `^[ \t]*((?:[\w ]+?)[\s*]*?)\s*\bv\s*;` backtracked past the library's own 5 million
        // steps on a function with a dozen whitespace-only lines before the declaration, where the Python `re` answers; the C
        // ABI's dispatch has the larger budget (service::DISPATCH_STEP_BUDGET).
        let blanks: String = (0..14).map(|i| format!("{}\n", " ".repeat(12 + i % 5))).collect();
        let src = format!("void f(void) {{\n{blanks}    s32 v;\n    if (a <= b) {{\n        v = 1;\n    }} else {{\n        v = 2;\n    }}\n    g(1, v);\n}}\n");
        let answer = crate::service::dispatch_guarded("ternary_argument_repairs.variants", &format!("{}\t{}", wire(&src), wire("f")), false).unwrap();
        // the C ABI's raw mode escapes parentheses, commas and `=`
        assert!(answer.contains("ternary_argument") && answer.contains(r"\Pa <\E b\Q ? \Ps32\Q \P1\Q : \Ps32\Q \P2\Q"), "{answer}");
        assert!(!answer.contains("s32 v;"), "the declaration goes with the variable: {answer}");
    }

    #[test]
    fn a_choice_under_an_operator_or_a_cast_keeps_its_own_parentheses() {
        let child = |use_: &str| {
            let src = format!("void f(void) {{\n    s32 v;\n    if (a == 1) {{\n        v = 2;\n    }} else {{\n        v = 3;\n    }}\n    {use_};\n}}\n");
            let src: Vec<char> = src.chars().collect();
            let children = super::variants(&src, &['f']).unwrap();
            children[0].1.iter().collect::<String>()
        };
        assert!(child("g((s16) (v - e))").contains("g((s16) (((a == 1) ? (s32) (2) : (s32) (3)) - e));"));
        assert!(child("r = (u8) v").contains("r = (u8) ((a == 1) ? (s32) (2) : (s32) (3));"));
        assert!(child("r = x == v").contains("r = x == ((a == 1) ? (s32) (2) : (s32) (3));"));
        assert!(child("g(x, v)").contains("g(x, (a == 1) ? (s32) (2) : (s32) (3));"));
        assert!(child("r += v").contains("r += (a == 1) ? (s32) (2) : (s32) (3);"));
    }
}
