//! copy_sink_after_call_repairs.py: a pointer copy `U = X;` written before a call, written after it (and after the
//! block's closing brace when the call is the block's last statement).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, group, re, re_m, span, IDENT};

type Text = Vec<char>;

const FAMILY: &str = "copy_sink_after_call";
const LIMIT: usize = 6;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `variants(source, name)`: up to six children, each moving one copy after the call statement that follows it.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (base, end) = (part.opening + 1, part.end);
    let copy_re = re_m(&format!(r"^([ \t]*)({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;[ \t]*\n"));
    let call_re = re(&format!(r"[ \t]*({IDENT})[ \t]*\("));
    let stop_re = re(r"[ \t]*;[ \t]*\n");
    let tail_re = re(r"([ \t]*)\}[ \t]*\n");
    let mut result: Vec<(String, Text)> = vec![];
    for copy in super::pattern_repairs::finditer(&copy_re, clean, base, end) {
        let (c0, c1) = span(&copy, 0);
        let (indent, to, origin) = (group(clean, &copy, 1), group(clean, &copy, 2), group(clean, &copy, 3));
        let origin_s: String = origin.iter().collect();
        if to == origin || ["NULL", "return", "break"].contains(&origin_s.as_str()) {
            continue;
        }
        let Some(call) = call_re.match_at(clean, c1) else { continue };
        let callee: String = group(clean, &call, 1).iter().collect();
        if ["if", "while", "for", "switch", "return", "sizeof", "M2C_FIELD"].contains(&callee.as_str()) {
            continue;
        }
        let opening = call[1].unwrap() - 1;
        let Some(closing) = close_paren(clean, opening) else { continue };
        if closing == 0 {
            continue;
        }
        let Some(stop) = stop_re.match_at(clean, closing) else { continue };
        let statement_end = stop[1].unwrap();
        let to_s: String = to.iter().collect();
        let mention = re(&format!(r"(?<![\w.>]){to_s}\b"));
        if mention.search(&clean[c1..statement_end], 0).is_some() {
            continue;
        }
        let mut places: Vec<(usize, Text)> = vec![(statement_end, indent.to_vec())];
        if let Some(tail) = tail_re.match_at(clean, statement_end) {
            places.push((tail[1].unwrap(), group(clean, &tail, 1).to_vec()));
        }
        for (place, ind) in places {
            let mut ins = ind;
            ins.extend_from_slice(to);
            ins.extend_from_slice(&chars(" = "));
            ins.extend_from_slice(origin);
            ins.extend_from_slice(&chars(";\n"));
            result.push((FAMILY.to_string(), edit(source, &[(c0, c1, vec![]), (place, place, ins)])));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_sink_after_call_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
