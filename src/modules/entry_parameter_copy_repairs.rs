//! entry_parameter_copy_repairs.py: a scalar parameter copied into a local at the top of the function (and the same
//! copy followed by `NAME_in = 0;`). `variants(source, name)` returns `[(family, new_source)]`; `None`: Python raises
//! (a function with no closing brace for `clean.rfind`), which the dispatch hands back (`ni`).
//!
//! A parameter the body steps is also copied by a declaration of its own, at each place among the initialised ones:
//! `u32 n = 0; const char *fmt = fmt_in; s32 ret = 0;`. The prologue's move of the argument register stands where the
//! declaration does. Case: a SN GCC 2.8.1 N64 `vfprintf`, 230 -> 0.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, Edit};
use super::wave3_m_util::strip;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "entry_parameter_copy";
const CLOBBER: &str = "entry_parameter_clobber";
const PER_FAMILY: usize = 24;
/// The parameters o32 passes in `$a0`-`$a3`: the ones whose prologue saves can change places.
const REGISTER_PARAMETERS: usize = 4;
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

/// Two register parameters (and all of them, last first) copied into locals in a chosen order: a prologue that saves
/// `$a3` before `$a1` where the draft saves them in signature order. The assignments' order is the saves' order, and one
/// copy alone moves only one (an N64 SN GCC 2.8.1 text drawer: 155 -> 0 with the two the target saves out of order).
fn pair_copies(source: &[char], part: &View, chosen: &[(usize, Text, Text)]) -> Vec<(String, Text)> {
    let start = part.opening + 1;
    let child = |order: &[&(usize, Text, Text)]| {
        let mut edits: Vec<Edit> = vec![];
        let (mut declared, mut assigned) = (String::new(), String::new());
        for (wh, param, kind) in order.iter().copied() {
            let p = st(param);
            edits.push((*wh, *wh + param.len(), cs(&format!("{p}_in"))));
            declared.push_str(&format!("\n  {} {p};", st(kind)));
            assigned.push_str(&format!("\n  {p} = {p}_in;"));
        }
        // C89: the copies are statements, so they follow the last declaration. Where an initialiser up there reads a
        // copied parameter, they stay at the head (GNU C): below it the copy would come after the first use
        let top = after_declarations(&part.clean, start, part.end);
        let used = order
            .iter()
            .any(|(_, param, _)| re(&format!(r"(?<![\w.>]){}\b", st(param))).search(slice(&part.clean, start, top), 0).is_some());
        if used || top == start {
            edits.push((start, start, cs(&format!("{declared}{assigned}"))));
        } else {
            edits.push((start, start, cs(&declared)));
            edits.push((top, top, cs(&assigned)));
        }
        edits.sort();
        (FAMILY.to_string(), edit(source, &edits))
    };
    let mut out = vec![];
    for i in 0..chosen.len() {
        for j in i + 1..chosen.len() {
            out.push(child(&[&chosen[j], &chosen[i]]));
            out.push(child(&[&chosen[i], &chosen[j]]));
        }
    }
    if chosen.len() > 2 {
        out.push(child(&chosen.iter().rev().collect::<Vec<_>>()));
    }
    out
}

/// The places before and after each initialised declaration of the body's head.
fn among_initialised(clean: &[char], opening: usize, end: usize) -> Vec<usize> {
    let top = after_declarations(clean, opening + 1, end);
    let one = re(r"[^;{}]*(?:\{[^{}]*\}[^;{}]*)?;");
    let (mut at, mut places) = (opening + 1, vec![]);
    while let Some(m) = one.match_at(slice(clean, at, top), 0) {
        let next = at + m[1].unwrap();
        if clean[at..next].contains(&'=') {
            places.push(at);
            places.push(next);
        }
        at = next;
    }
    places.dedup();
    places
}

/// `TYPE p = p_in;` at each of those places, for a parameter the body steps.
fn declared_copies(source: &[char], part: &View, end: usize, wh: usize, param: &[char], kind: &[char]) -> Vec<(String, Text)> {
    let (clean, p) = (&part.clean, st(param));
    let stepped = re(&format!(r"(?<![\w.>]){p}\s*(?:\+\+|--|[-+]=|=\s*{p}\s*[-+])|(?:\+\+|--)\s*{p}\b"));
    if stepped.search(part.body(), 0).is_none() {
        return vec![];
    }
    let renamed = cs(&format!("{p}_in"));
    among_initialised(clean, part.opening, end)
        .into_iter()
        .map(|place| {
            let mut edits: Vec<Edit> = vec![(wh, wh + param.len(), renamed.clone())];
            edits.push((place, place, cs(&format!("\n    {} {p} = {p}_in;", st(kind)))));
            // an initialiser above the copy reads the parameter itself
            edits.extend(
                re(&format!(r"(?<![\w.>]){p}\b"))
                    .find_all(slice(clean, part.opening + 1, place))
                    .iter()
                    .map(|h| (part.opening + 1 + h[0].unwrap(), part.opening + 1 + h[1].unwrap(), renamed.clone())),
            );
            edits.sort_by_key(|e| (e.0, e.1));
            (FAMILY.to_string(), edit(source, &edits))
        })
        .collect()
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
    let mut declared: Vec<Vec<(String, Text)>> = vec![];
    let mut in_registers: Vec<(usize, Text, Text)> = vec![];
    for (position, (wh, param, kind)) in parameters(&part).into_iter().enumerate() {
        let p = st(&param);
        if re(&format!(r"(?<![\w.>]){p}\b")).find_all(body).len() < 2
            || re(&format!(r"(?&)\s*{p}\b(?!\s*(?:->|\[))")).search(body, 0).is_some()
            || re(&format!(r"\b{p}_in\b")).search(clean, 0).is_some()
        {
            continue;
        }
        let floating = re(r"\b(?:f32|f64|float|double)\b").search(&kind, 0).is_some() && !kind.contains(&'*');
        if position < REGISTER_PARAMETERS && !floating {
            in_registers.push((wh, param.clone(), kind.clone()));
        }
        if let Some(child) = in_arm(source, &part, end, &param, wh, &kind) {
            arms.push((FAMILY.to_string(), child));
        }
        declared.push(declared_copies(source, &part, end, wh, &param, &kind));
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
    out.extend(pair_copies(source, &part, &in_registers));
    out.extend(interleaved(&declared).into_iter().take(PER_FAMILY));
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

    #[test]
    fn a_stepped_parameter_is_copied_among_the_initialised_declarations() {
        let src = "s32 f(char *out, const char *fmt) {\n    u32 n = 0;\n    s32 ret = 0;\n    while (*fmt++) {\n        *out = *fmt;\n    }\n    return ret;\n}\n";
        let got: Vec<String> = variants(&cs(src), &cs("f")).unwrap().iter().map(|x| st(&x.1)).collect();
        let want = src.replace("const char *fmt)", "const char *fmt_in)").replace("    u32 n = 0;\n", "    u32 n = 0;\n    const char * fmt = fmt_in;\n");
        assert!(got.iter().any(|t| t.replace("const char *fmt = ", "const char * fmt = ") == want), "{got:?}");
        // `out` is not stepped
        assert!(!got.iter().any(|t| t.contains("out = out_in;\n    s32 ret")));
    }

    #[test]
    fn two_copies_follow_the_last_declaration() {
        let src = "void f(u8 *a, u8 *b) {\n    s32 n;\n    n = *a + *b;\n    g(n, a, b);\n}\n";
        let got = variants(&cs(src), &cs("f")).unwrap();
        for (_, child) in &got {
            let text = st(child);
            let declared = text.find("s32 n;").unwrap();
            assert!(text.find(" = a_in;").is_none_or(|at| at > declared), "{text}");
            assert!(text.find(" = b_in;").is_none_or(|at| at > declared), "{text}");
        }
        // an initialiser reads `a`: the copy stays above it
        let src = "void f(u8 *a, u8 *b) {\n    s32 n = *a + *b;\n    g(n, a, b);\n}\n";
        for (_, child) in &variants(&cs(src), &cs("f")).unwrap() {
            let text = st(child);
            if text.contains(" = a_in;") && text.contains(" = b_in;") {
                assert!(text.find(" = a_in;").unwrap() < text.find("s32 n").unwrap(), "{text}");
            }
        }
    }

    #[test]
    fn two_parameters_are_copied_in_either_order() {
        let src = "void f(u8 *s, s32 x) {\n    while (*s) {\n        x = g(s, x);\n        s++;\n    }\n}\n";
        let got = variants(&cs(src), &cs("f")).unwrap();
        let want = "void f(u8 * s_in, s32 x_in) {\n  s32 x;\n  u8 * s;\n  x = x_in;\n  s = s_in;";
        assert!(got.iter().any(|(_, t)| st(t).replace("u8 *s_in", "u8 * s_in").starts_with(want)), "{:?}", got.iter().map(|(_, t)| st(t)).collect::<Vec<_>>());
    }
}
