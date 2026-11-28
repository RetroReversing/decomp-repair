//! narrow_sign_clamp_shift_test.py: an `(s16)` sign test and clamp rewritten as a shift test on a sum local.
//! Complete for every argument (`header` is unused by the Python too).
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{re, re_m, slice};
use super::wave3_m_util::{grp, span, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "narrow_sign_clamp_shift_test";
const LIMIT: usize = 6;

fn j(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn fresh(text: &[char]) -> Option<Text> {
    ["sum", "sum2", "sum3", "clampSum"].iter().map(|n| cs(n)).find(|n| re(&format!(r"\b{}\b", escape(n).iter().collect::<String>())).search(text, 0).is_none())
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let clean = &part.clean;
    let body = slice(clean, lo, hi);
    let Some(sum_name) = fresh(body) else { return vec![] };
    let stmt = |v: &str| format!(r"\s*\{{?\s*{v}\s*=\s*([^;{{}}]+);\s*\}}?");
    let pattern = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*([^;{{}}]+);[ \t]*\n(?:([ \t]*)([^;{{}}\n]+?)\s*=\s*\2\s*;[ \t]*\n)?[ \t]*if\s*\(\s*\(?\s*\(\s*s16\s*\)\s*\2\s*\)?\s*<\s*0\s*\){}\s*else\s+if\s*\(\s*\2\s*(>=|>)\s*([^)]+?)\s*\){}",
        stmt(r"\2"),
        stmt(r"\2")
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for found in pattern.find_all(body) {
        let g = |n: usize| grp(body, &found, n);
        let indent = g(1).unwrap();
        let var = g(2).unwrap();
        let expr = strip(g(3).unwrap());
        let store = g(5);
        let zero = strip(g(6).unwrap());
        let (compare, bound, cap) = (g(7).unwrap(), strip(g(8).unwrap()), strip(g(9).unwrap()));
        let vs: String = escape(var).iter().collect();
        if var == &sum_name[..] || re(&format!(r"\b{vs}\b")).search(expr, 0).is_some() {
            continue;
        }
        if re_m(&format!(r"^[ \t]*(?:u16|s16|u32|s32|int|unsigned short|short)[ \t]+{vs}[ \t]*;")).search(body, 0).is_none() {
            continue;
        }
        if let Some(st) = store {
            if re(r"\s*\*\s*\(\s*\(\s*[us]16\s*\*").match_at(st, 0).is_none() {
                continue;
            }
        }
        let inner = j(&[indent, &cs("  ")]);
        let line = |parts: &[&[char]]| j(parts);
        let eq = cs(" = ");
        let sn = &sum_name[..];
        let tail: Vec<Text> = vec![
            line(&[indent, &cs("if (("), sn, &cs(" << 16) >= 0)")]),
            line(&[indent, &cs("{")]),
            line(&[&inner, var, &eq, sn, &cs(";")]),
            line(&[&inner, &cs("if ("), var, &cs(" "), compare, &cs(" "), bound, &cs(")")]),
            line(&[&inner, &cs("{")]),
            line(&[&inner, &cs("  "), var, &eq, cap, &cs(";")]),
            line(&[&inner, &cs("}")]),
            line(&[indent, &cs("}")]),
            line(&[indent, &cs("else")]),
            line(&[indent, &cs("{")]),
            line(&[&inner, var, &eq, zero, &cs(";")]),
            line(&[indent, &cs("}")]),
            line(&[indent, &cs("}")]),
        ];
        let mut forms: Vec<Vec<Text>> = vec![];
        if let Some(st) = store {
            let st = strip(st);
            forms.push(vec![
                line(&[indent, &cs("{")]),
                line(&[indent, &cs("s16 "), sn, &cs(";")]),
                line(&[indent, st, &eq, expr, &cs(";")]),
                line(&[indent, sn, &eq, st, &cs(";")]),
            ]);
        }
        for kind in ["s16", "s32"] {
            let mut lines = vec![
                line(&[indent, &cs("{")]),
                line(&[indent, &cs(kind), &cs(" "), sn, &cs(";")]),
                line(&[indent, sn, &eq, expr, &cs(";")]),
            ];
            if let Some(st) = store {
                lines.push(line(&[indent, strip(st), &eq, sn, &cs(";")]));
            }
            forms.push(lines);
        }
        let (fs, fe) = span(&found, 0);
        let (start, end) = (lo + fs, lo + fe);
        if source[start..end] != clean[start..end] {
            continue;
        }
        let rest: &[char] = &source[end..];
        let skip = rest.iter().take_while(|&&c| c == '\n').count();
        for lines in forms {
            let mut text: Text = source[..start].to_vec();
            let all: Vec<Text> = lines.into_iter().chain(tail.iter().cloned()).collect();
            text.extend(all.join(&'\n'));
            text.push('\n');
            text.extend_from_slice(&rest[skip..]);
            out.push((cs(FAMILY), text));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_sign_clamp_shift_test.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
