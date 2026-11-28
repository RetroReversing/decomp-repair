//! split_accumulator.py: a running total m2c split into a temporary half way, written back as one variable.
//! All inputs return `Vec` cleanly without `"ni"` fallbacks.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave10_p_util::{gn, gspan};
use super::wave3_m_util::find_ch;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "split_accumulator";
const LIMIT: usize = 4;
const ID: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn edits_for(
    clean: &[char],
    opening: usize,
    end: usize,
    first: &[Option<usize>],
    set_re: &crate::pyre::Regex,
) -> Option<Vec<Edit>> {
    let t = gn(clean, first, set_re, "t");
    let a = gn(clean, first, set_re, "a");
    if t == a {
        return None;
    }
    let (first_start, first_end) = (first[0].unwrap(), first[1].unwrap());
    let x_raw = gn(clean, first, set_re, "x");
    let (ts, as_, xs, op1) = (
        esc(&t),
        esc(&a),
        strip(&x_raw),
        gn(clean, first, set_re, "op"),
    );
    let last_re = re(&format!(r"(?<![\w.>]){as_}[ \t]*=[ \t]*{ts}[ \t]*(?P<op>[+-])[ \t]*(?P<y>[^;{{}}\n]+);"));
    let last = last_re.search(&clean[..end], first_end)?;
    let decl_re = re_m(&format!(r"^[ \t]*(?:{ID}[ \t]+)+{ts}[ \t]*;[ \t]*\n"));
    let declared = decl_re.search(&clean[..end], opening)?;
    let (last_start, last_end) = (last[0].unwrap(), last[1].unwrap());
    let between = &clean[first_end..last_start];
    let mut depth = 0i64;
    for &c in between {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth < 0 {
                return None;
            }
        }
    }
    if depth != 0
        || re(&format!(
            r"(?<![\w.>]){as_}\b|(?<![\w.])(?:goto|continue|break|return|case|default)\b|(?m:^\s*\w+\s*:(?!:))"
        ))
        .search(between, 0)
        .is_some()
    {
        return None;
    }
    let word_pat = format!(r"(?<![\w.>]){ts}\b");
    if re(&format!(
        r"(?<![\w.>])(?:{ts}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{ts}\b)|(?<!&)&\s*{ts}\b"
    ))
    .search(between, 0)
    .is_some()
    {
        return None;
    }
    let y_raw = gn(clean, &last, &last_re, "y");
    let ys = strip(&y_raw);
    let op2 = gn(clean, &last, &last_re, "op");
    let mut rhs_pair = gn(clean, first, set_re, "x");
    rhs_pair.push(' ');
    rhs_pair.extend_from_slice(&y_raw);
    if re(&format!(r"(?<![\w.>])(?:{ts}|{as_})\b")).search(&rhs_pair, 0).is_some() {
        return None;
    }
    let word_re = re(&word_pat);
    let inside = word_re.find_all(&clean[first_start..last_end]).len();
    if word_re.find_all(&clean[opening..end]).len() != inside + 1 {
        return None;
    }
    let (t_start, _) = gspan(first, set_re, "t").unwrap();
    let mut repl1 = a.clone();
    repl1.push(' ');
    repl1.extend_from_slice(&op1);
    repl1.extend_from_slice(&cs("= "));
    repl1.extend_from_slice(xs);
    repl1.push(';');
    let mut repl2 = a.clone();
    repl2.push(' ');
    repl2.extend_from_slice(&op2);
    repl2.extend_from_slice(&cs("= "));
    repl2.extend_from_slice(ys);
    repl2.push(';');
    let mut edits: Vec<Edit> = vec![
        (declared[0].unwrap(), declared[1].unwrap(), vec![]),
        (t_start, first_end, repl1),
        (last_start, last_end, repl2),
    ];
    for u in word_re.find_all(between) {
        edits.push((first_end + u[0].unwrap(), first_end + u[1].unwrap(), a.clone()));
    }
    Some(edits)
}

fn apply(source: &[char], mut edits: Vec<Edit>) -> Text {
    edits.sort_by(|x, y| y.cmp(x));
    let mut out = source.to_vec();
    for (a, b, text) in edits {
        let mut next = Vec::with_capacity(out.len() + text.len());
        next.extend_from_slice(&out[..a]);
        next.extend_from_slice(&text);
        next.extend_from_slice(&out[b..]);
        out = next;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((span_a, span_b)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span_a, span_b) else { return vec![] };
    let set_re = re_m(&format!(
        r"^(?P<pad>[ \t]*)(?P<t>{ID})[ \t]*=[ \t]*(?P<a>{ID})[ \t]*(?P<op>[+-])[ \t]*(?P<x>[^;{{}}\n]+);"
    ));
    let mut out = Vec::new();
    for first in finditer(&set_re, &clean, opening, span_b) {
        if let Some(edits) = edits_for(&clean, opening, span_b, &first, &set_re) {
            out.push((FAMILY.to_string(), apply(source, edits)));
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "split_accumulator.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
