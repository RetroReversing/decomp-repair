//! copy_compare_fence.py: a copy followed by a compare of its source: the copy in a `do { } while (0)`, the compare as
//! a flag before the branch. `_boundaries` is the pure-Python loop (the typed kernel gives the same answers).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "copy_compare_fence";
const LIMIT: usize = 12;
const WINDOW: usize = 400;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn inverse(op: &[char]) -> &'static str {
    match op.iter().collect::<String>().as_str() {
        ">=" => "<",
        ">" => "<=",
        "<" => ">=",
        "<=" => ">",
        "==" => "!=",
        _ => "==",
    }
}

fn flag_name(body: &[char]) -> Text {
    let (mut name, mut index) = ("cmpFlag".to_string(), 1);
    while re(&format!(r"\b{name}\b")).search(body, 0).is_some() {
        index += 1;
        name = format!("cmpFlag{index}");
    }
    cs(&name)
}

/// `_python_boundaries(text)`: offsets just after each top-level `;`, past the spaces and tabs that follow.
fn boundaries(text: &[char]) -> Vec<usize> {
    let (mut depth, mut ends) = (0i64, vec![]);
    for (index, &c) in text.iter().enumerate() {
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        if c == ';' && depth == 0 {
            let mut end = index + 1;
            while end < text.len() && (text[end] == ' ' || text[end] == '\t') { end += 1; }
            ends.push(end);
        }
    }
    ends
}

fn cat(parts: &[&[char]]) -> Text {
    parts.concat()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let base = part.opening + 1;
    let body = slice(clean, base, part.end);
    let decl_re = re_m(r"^([ \t]*)(?:(?:unsigned|signed|const|register|static)\s+)*[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*\s*(?:\[[^\]]*\]\s*)?;[ \t]*\n");
    let Some(declaration) = decl_re.search(body, 0) else { return vec![] };
    let flag = flag_name(clean);
    let copy_re = re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;");
    let do_re = re(r"\bdo\s*\{\s*$");
    let ctrl = re_m(r"[{}]|\b(?:if|else|for|while|do|switch|case|goto|return)\b|^\s*\w+\s*:");
    let call = re(r"\b[A-Za-z_]\w*\s*\(");
    let mut found: Vec<(Text, Text)> = vec![];
    for copy in finditer(&copy_re, clean, base, part.end) {
        let (c_start, c_end) = span(&copy, 0);
        let dest = group(clean, &copy, 2);
        let src = group(clean, &copy, 3);
        if dest == src || do_re.search(slice(clean, base.max(c_start.saturating_sub(8)), c_start), 0).is_some() { continue; }
        let (d, s) = (esc(dest), esc(src));
        let branch = re(&format!(r"\bif\s*\(\s*{s}\s*(>=|<=|==|!=|<|>)\s*(-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?)\s*\)"));
        let limit = part.end.min(c_end + WINDOW).min(clean.len());
        let hit = if c_end > limit { None } else { branch.search(&clean[..limit], c_end) };
        let Some(hit) = hit else { continue };
        let (h_start, h_end) = span(&hit, 0);
        let between = slice(clean, c_end, h_start);
        let mutate = re(&format!(r"(?<![\w.>]){s}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{s}\b|\b{s}\s*(?:\+\+|--)"));
        if ctrl.search(between, 0).is_some()
            || re(&format!(r"(?<![\w.>]){d}\b")).search(between, 0).is_some()
            || mutate.search(between, 0).is_some()
            || call.search(between, 0).is_some()
        {
            continue;
        }
        let fenced: Edit = (span(&copy, 2).0, c_end, cat(&[&cs("do { "), dest, &cs(" = "), src, &cs("; } while (0);")]));
        found.push((cs(FAMILY), edit(source, &[fenced.clone()])));
        let op = group(clean, &hit, 1);
        let bound = group(clean, &hit, 2);
        let decl_at = base + declaration[1].unwrap();
        let indent = group(body, &declaration, 1);
        let mut offsets = vec![0usize];
        offsets.extend(boundaries(between));
        for offset in offsets {
            let at = c_end + offset;
            let inv = cs(inverse(op));
            let tests: [(Text, Text); 2] = [
                (cat(&[src, &cs(" "), &inv, &cs(" "), bound]), cat(&[&cs("if (!"), &flag, &cs(")")])),
                (cat(&[src, &cs(" "), op, &cs(" "), bound]), cat(&[&cs("if ("), &flag, &cs(")")])),
            ];
            for (test, used) in tests {
                let edits: Vec<Edit> = vec![
                    (decl_at, decl_at, cat(&[indent, &cs("s32 "), &flag, &cs(";\n")])),
                    fenced.clone(),
                    (at, at, cat(&[&flag, &cs(" = "), &test, &cs("; ")])),
                    (h_start, h_end, used),
                ];
                found.push((cs(FAMILY), edit(source, &edits)));
            }
        }
        if found.len() >= LIMIT { break; }
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    for child in found {
        if !unique.contains(&child) { unique.push(child); }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_compare_fence.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
