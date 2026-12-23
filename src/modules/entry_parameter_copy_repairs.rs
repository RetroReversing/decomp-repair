//! entry_parameter_copy_repairs.py: a scalar parameter copied into a local at the top of the function (and the same
//! copy followed by `NAME_in = 0;`). `variants(source, name)` returns `[(family, new_source)]`; `None`: Python raises
//! (a function with no closing brace for `clean.rfind`), which the dispatch hands back (`ni`).
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, Edit};
use super::wave3_m_util::strip;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "entry_parameter_copy";
const CLOBBER: &str = "entry_parameter_clobber";
const PER_FAMILY: usize = 24;
pub const TYPE: &str = r"(?:(?:unsigned|signed|const)\s+)*[A-Za-z_]\w*(?:\s*\*)*";
const CONTROL: &str = r"\b(?:if|else|for|while|do|switch|case|default|return|goto|break|continue)\b";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_parameters(part)`: `(offset of the name, name, type)` of each parameter, or nothing for a list this does not read.
pub fn parameters(part: &View) -> Vec<(usize, Text, Text)> {
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(r"\(([^()]*)\)\s*$").search(head, 0) else { return vec![] };
    let list = &head[sig[2].unwrap()..sig[3].unwrap()];
    let s = strip(list);
    if s.is_empty() || st(s) == "void" {
        return vec![];
    }
    let piece_re = re(&format!(r"(?:\s*({TYPE})\s*({IDENT})\s*)\Z"));
    let (mut found, mut position) = (vec![], sig[2].unwrap());
    for piece in list.split(|&c| c == ',') {
        let Some(m) = piece_re.match_at(piece, 0) else { return vec![] };
        found.push((position + m[4].unwrap(), group(piece, &m, 2).to_vec(), strip(group(piece, &m, 1)).to_vec()));
        position += piece.len() + 1;
    }
    found
}

/// `_python_matching(clean, opening)`: the index of the `}` closing the `{` at `opening`.
fn matching(clean: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0;
    for index in opening..clean.len() {
        if clean[index] == '{' {
            depth += 1;
        } else if clean[index] == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

pub fn after_declarations(clean: &[char], mut cursor: usize, end: usize) -> usize {
    let r = re(&format!(
        r"\s*(?:typedef\b[^;]*?\{{[^{{}}]*\}}\s*{IDENT}\s*;|{TYPE}\s+\**\s*{IDENT}\b[^;(){{}}=]*(?:=[^;{{}}]*)?;|{TYPE}\s*\(\s*\*\s*{IDENT}\s*\)\s*\([^;(){{}}]*\)\s*;)"
    ));
    let control = re(CONTROL);
    loop {
        let seg = slice(clean, cursor, end);
        let Some(m) = r.match_at(seg, 0) else { return cursor };
        if control.match_at(strip(&seg[..m[1].unwrap()]), 0).is_some() {
            return cursor;
        }
        cursor += m[1].unwrap();
    }
}

fn after_statements(clean: &[char], mut cursor: usize, end: usize) -> Vec<usize> {
    let mut places = vec![];
    let (stmt, control, call) = (re(r"\s*([^;{}]*);"), re(CONTROL), re(r"\w\s*\("));
    for _ in 0..3 {
        let seg = slice(clean, cursor, end);
        let Some(m) = stmt.match_at(seg, 0) else { break };
        let g = group(seg, &m, 1);
        if control.search(g, 0).is_some() || call.search(g, 0).is_some() {
            break;
        }
        cursor += m[1].unwrap();
        places.push(cursor);
    }
    places
}

fn insertions(part: &View, end: usize) -> Vec<usize> {
    let clean = &part.clean;
    let top = after_declarations(clean, part.opening + 1, end);
    let mut places = vec![top];
    if let Some(w) = re(r"\s*do\s*\{").match_at(slice(clean, top, end), 0) {
        let inner = top + w[1].unwrap();
        if let Some(closing) = matching(clean, inner - 1) {
            if re(r"(?:\s*while\s*\(\s*0\s*\)\s*;?\s*)\Z").match_at(slice(clean, closing + 1, end), 0).is_some() {
                let first = after_declarations(clean, inner, closing);
                places.push(first);
                places.extend(after_statements(clean, first, closing));
                return places;
            }
        }
    }
    places.extend(after_statements(clean, top, end));
    places
}

/// A parameter stepped as the first statement of one arm of an `if` on it, written as a cursor set in both arms from
/// the renamed parameter: `if (*p == K) { p++;` -> `if (*p_in == K) { p = p_in + 1;` with `p = p_in;` in the `else`.
/// The copy has to be the arm's own assignment: a copy at the top of the body is other RTL (a KMC GCC 2.7.2 N64 leaf
/// of 97 instructions: 435 -> 330, and the library reaches 0 from there).
fn in_arm(source: &[char], part: &View, end: usize, param: &[char], wh: usize, kind: &[char]) -> Option<Text> {
    let clean = &part.clean;
    let p = st(param);
    let start = part.opening + 1;
    let head = re(&format!(
        r"\bif\s*\((?P<cond>(?:[^()]|\([^()]*\))*)\)\s*\{{\s*(?P<step>{p}\s*(?:\+\+|\+=\s*(?P<k>\d+|0x[0-9A-Fa-f]+)|=\s*{p}\s*\+\s*(?P<k2>\d+|0x[0-9A-Fa-f]+))\s*;)"
    ));
    let found = head.search(slice(clean, start, end), 0)?;
    let at = |i: usize| found[2 * i].map(|a| (start + a, start + found[2 * i + 1].unwrap()));
    let whole = at(0)?;
    let cond = at(1)?;
    let step = at(2)?;
    let amount = at(3).or_else(|| at(4)).map_or_else(|| "1".to_string(), |(a, b)| st(&clean[a..b]));
    let word = re(&format!(r"(?<![\w.>]){p}\b"));
    if word.search(&clean[cond.0..cond.1], 0).is_none() {
        return None;
    }
    // nothing before the arm writes the parameter
    let written = re(&format!(r"(?<![\w.>]){p}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{p}\b"));
    if written.search(slice(clean, start, whole.0), 0).is_some() {
        return None;
    }
    let open = (cond.1..step.0).find(|&i| clean[i] == '{')?;
    let close = matching(clean, open)?;
    let other = re(r"\s*else\s*\{").match_at(slice(clean, close + 1, end), 0).map(|m| close + 1 + m[1].unwrap());
    if other.is_none() && re(r"\s*else\b").match_at(slice(clean, close + 1, end), 0).is_some() {
        return None;
    }
    let line = clean[..whole.0].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent: String = clean[line..whole.0].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    let renamed = cs(&format!("{p}_in"));
    let mut edits: Vec<Edit> = vec![(wh, wh + param.len(), renamed.clone())];
    edits.push((start, start, cs(&format!("\n  {} {p};", st(kind)))));
    edits.extend(
        word.find_all(slice(clean, start, cond.1)).iter().map(|h| (start + h[0].unwrap(), start + h[1].unwrap(), renamed.clone())),
    );
    edits.push((step.0, step.1, cs(&format!("{p} = {p}_in + {amount};"))));
    match other {
        Some(at) => edits.push((at, at, cs(&format!("\n{indent}    {p} = {p}_in;")))),
        None => edits.push((close + 1, close + 1, cs(&format!(" else {{\n{indent}    {p} = {p}_in;\n{indent}}}")))),
    }
    Some(edit(source, &edits))
}

fn interleaved(per: &[Vec<(String, Text)>]) -> Vec<(String, Text)> {
    let longest = per.iter().map(|v| v.len()).max().unwrap_or(0);
    let mut out = vec![];
    for i in 0..longest {
        for v in per {
            if let Some(k) = v.get(i) {
                out.push(k.clone());
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let end = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}')?;
    let (mut plain, mut clobbers): (Vec<Vec<(String, Text)>>, Vec<Vec<(String, Text)>>) = (vec![], vec![]);
    let places = insertions(&part, end);
    let body = part.body();
    let mut arms: Vec<(String, Text)> = vec![];
    for (wh, param, kind) in parameters(&part) {
        let p = st(&param);
        if re(&format!(r"(?<![\w.>]){p}\b")).find_all(body).len() < 2
            || re(&format!(r"(?&)\s*{p}\b(?!\s*(?:->|\[))")).search(body, 0).is_some()
            || re(&format!(r"\b{p}_in\b")).search(clean, 0).is_some()
        {
            continue;
        }
        if let Some(child) = in_arm(source, &part, end, &param, wh, &kind) {
            arms.push((FAMILY.to_string(), child));
        }
        let (mut own, mut own_clobbers) = (vec![], vec![]);
        for &place in &places {
            let seg = slice(clean, part.opening + 1, place);
            let earlier: Vec<Edit> = re(&format!(r"(?<![\w.>]){p}\b"))
                .find_all(seg)
                .iter()
                .map(|h| (part.opening + 1 + h[0].unwrap(), part.opening + 1 + h[1].unwrap(), cs(&format!("{p}_in"))))
                .collect();
            let declaration = format!("\n  {} {p};", st(&kind));
            let copy = format!("\n  {p} = {p}_in;");
            for (family, text, found_here) in [(FAMILY, copy.clone(), &mut own), (CLOBBER, format!("{copy}\n  {p}_in = 0;"), &mut own_clobbers)] {
                let added: Vec<Edit> = if place == part.opening + 1 {
                    vec![(place, place, cs(&format!("{declaration}{text}")))]
                } else {
                    vec![(part.opening + 1, part.opening + 1, cs(&declaration)), (place, place, cs(&text))]
                };
                let mut edits: Vec<Edit> = vec![(wh, wh + param.len(), cs(&format!("{p}_in")))];
                edits.extend(added);
                edits.extend(earlier.iter().cloned());
                found_here.push((family.to_string(), edit(source, &edits)));
            }
        }
        plain.push(own);
        clobbers.push(own_clobbers);
    }
    let mut out: Vec<(String, Text)> = arms;
    out.extend(interleaved(&plain).into_iter().take(PER_FAMILY));
    out.extend(interleaved(&clobbers).into_iter().take(PER_FAMILY));
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_parameter_copy_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod arm_tests {
    use super::*;

    #[test]
    fn a_step_in_one_arm_becomes_the_cursor_set_in_both() {
        let src = "s32 f(u8 *str) {\n    s32 wide;\n    if (*str == 0xFF) {\n        str++;\n        wide = 1;\n    } else {\n        wide = 0;\n    }\n    return str[0] + wide;\n}\n";
        let got = variants(&cs(src), &cs("f")).unwrap();
        assert_eq!(st(&got[0].1), "s32 f(u8 *str_in) {\n  u8 * str;\n    s32 wide;\n    if (*str_in == 0xFF) {\n        str = str_in + 1;\n        wide = 1;\n    } else {\n        str = str_in;\n        wide = 0;\n    }\n    return str[0] + wide;\n}\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cast_in_an_initializer_does_not_end_the_declarations() {
        let text: Vec<char> = "\n  u16 a = (u32) n * 4;\n  s32 b;\n  b = a;\n".chars().collect();
        let end = after_declarations(&text, 0, text.len());
        assert_eq!(st(&text[end..]), "\n  b = a;\n");
    }
}
