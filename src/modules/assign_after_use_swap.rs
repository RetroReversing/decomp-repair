//! assign_after_use_swap.py: a local assigned on the line after the statement that reads it: the assignment goes first.
use super::integer_repair_support::{edit, view, IDENT};
use super::narrow_table_addend;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};

const FAMILY: &str = "assign_after_use_swap";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn s(t: &str) -> Text {
    t.chars().collect()
}

/// `_calls(text)`: a name followed by a bracket.
fn calls(text: &[char]) -> bool {
    re(&format!(r"(?<![\w.>)\]])\s*(?<!\bsizeof)\b(?!if\b|while\b|for\b|switch\b|return\b){IDENT}\s*\(")).search(text, 0).is_some()
}

/// `variants(source, name, header='')`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some(part) = view(source, name) else { return result };
    let clean = &part.clean;
    let base = part.opening + 1;
    let body = &clean[base..part.end.min(clean.len())];
    let pair = re_m(&format!(
        r"^([ \t]*)([^;{{}}\n]*;)[ \t]*\n([ \t]*)({IDENT})[ \t]*=(?!=)[ \t]*([^;{{}}\n]+);[ \t]*\n"
    ));
    for hit in finditer(&pair, body, 0, body.len()) {
        let local = group(body, &hit, 4);
        let (use_, expression) = (group(body, &hit, 2), group(body, &hit, 5));
        let word = re(&format!(r"(?<![\w.>]){}\b", esc(local)));
        let Some(mention) = word.search(use_, 0) else { continue };
        if word.find_all(use_).len() != 1 {
            continue;
        }
        let mut both = use_.to_vec();
        both.extend_from_slice(expression);
        if word.search(expression, 0).is_some() || calls(use_) || calls(expression) || re(r"\+\+|--").search(&both, 0).is_some() {
            continue;
        }
        let before_text = slice(body, 0, hit[0].unwrap());
        let Some(declaration) = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t*]*?[ \t*]{}[ \t]*;[ \t]*$", esc(local))).search(before_text, 0) else {
            continue;
        };
        let (da, db) = (declaration[0].unwrap(), declaration[1].unwrap());
        if word.find_all(before_text).iter().any(|m| !(da <= m[0].unwrap() && m[0].unwrap() < db)) {
            continue;
        }
        let at = base + hit[0].unwrap();
        let use_at = base + span(&hit, 2).0;
        let sliced = &source[use_at..base + span(&hit, 2).1];
        let (xa, xb) = span(&hit, 5);
        let assigned: Text = crate::modules::csource::strip(&source[base + xa..base + xb]).to_vec();
        let mut first: Text = source[base + span(&hit, 3).0..base + span(&hit, 4).0].to_vec();
        first.extend_from_slice(local);
        first.extend(s(" = "));
        first.extend_from_slice(&assigned);
        first.extend(s(";\n"));
        let mut swapped_new = first;
        swapped_new.extend_from_slice(&source[base + span(&hit, 1).0..base + span(&hit, 2).1]);
        swapped_new.push('\n');
        let swapped = edit(source, &[(at, base + hit[1].unwrap(), swapped_new)]);
        let inline_at = use_at + word.search(sliced, 0).map_or(mention[0].unwrap(), |m| m[0].unwrap());
        let mut repl: Text = s("(");
        repl.extend_from_slice(local);
        repl.extend(s(" = "));
        repl.extend_from_slice(&assigned);
        repl.push(')');
        let edits: Vec<Edit> = vec![
            (inline_at, inline_at + local.len(), repl),
            (base + span(&hit, 2).1, base + hit[1].unwrap(), s("\n")),
        ];
        let inlined = edit(source, &edits);
        for text in [swapped, inlined] {
            if text != source && !result.iter().any(|r| r.1 == text) {
                result.push((FAMILY.into(), text.clone()));
            }
            if let Some(wide) = narrow_table_addend::widen(&text, name, header, None) {
                if !wide.is_empty() && !result.iter().any(|r| r.1 == wide) {
                    result.push((FAMILY.into(), wide));
                }
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "assign_after_use_swap.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])))
        }
        n if n.starts_with("assign_after_use_swap.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
