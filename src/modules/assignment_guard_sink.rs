//! assignment_guard_sink.py: an assignment sunk past the guard that follows it, to the end of its block.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span};
use super::{cs, escape};


type Text = Vec<char>;
const LIMIT: usize = 6;

/// `re.search(r'[ \t]*$', tail)[0]`: the run of blanks at the end of `tail`, or the one before a final newline (`$`
/// also matches before it, and the leftmost start wins).
fn trailing_blanks(tail: &[char]) -> usize {
    let end = if tail.last() == Some(&'\n') { tail.len() - 1 } else { tail.len() };
    tail[..end].iter().rev().take_while(|&&c| c == ' ' || c == '\t').count()
}

/// `variants(source, name)`: `[(family, new_source)]` without duplicates, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let assign = re(&format!(r"(?P<var>{IDENT})\s*=(?!=)\s*(?P<rhs>[\w\s.+\-]+|\(\(void\s*\*\)\s*0\)|NULL)\s*;"));
    let (guard_re, body_re, else_re, close_re) = (re(r"\s*if\s*\("), re(r"\s*\{"), re(r"\s*else\b"), re(r"\s*\}"));
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in finditer(&assign, clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        let var = group(clean, &hit, 1);
        // `clean[:start].rstrip()[-1:] not in ';{}'`: the empty string is "in" every string
        if let Some(&c) = rstrip(slice(clean, 0, hs)).last() {
            if !(c == ';' || c == '{' || c == '}') {
                continue;
            }
        }
        if var == cs("return").as_slice() || var == cs("else").as_slice() {
            continue;
        }
        let Some(guard) = guard_re.match_at(clean, he) else { continue };
        let opening = guard[1].unwrap() - 1;
        let Some(condition) = close_paren(clean, opening) else { continue };
        let Some(body) = body_re.match_at(clean, condition) else { continue };
        let Some(stop) = close(clean, body[1].unwrap() - 1, '{', '}') else { continue };
        if else_re.match_at(slice(clean, stop, stop + 8), 0).is_some() || close_re.match_at(clean, stop).is_none() {
            continue;
        }
        // a global the `continue` path no longer sets is another program
        let name_re: String = escape(var).iter().collect();
        let declared = re(&format!(r"\b(?!return\b)[A-Za-z_]\w*[\s*]+{name_re}\s*[;,)=]"));
        if declared.search(slice(clean, 0, part.end), 0).is_none() {
            continue;
        }
        let inside = slice(clean, opening, stop);
        let esc: String = escape(var).iter().collect();
        if re(&format!(r"\b{esc}\b")).search(inside, 0).is_some() || re(r"\bcontinue\b").search(inside, 0).is_none() {
            continue;
        }
        let tail = slice(clean, 0, hs);
        let indent_len = trailing_blanks(tail);
        let indent: Text = tail[tail.len() - indent_len - (tail.last() == Some(&'\n')) as usize..][..indent_len].to_vec();
        let line = slice(source, hs, he);
        let cut = he + (clean.get(he) == Some(&'\n')) as usize;
        let start = hs - indent_len;
        let mut insertion = vec!['\n'];
        insertion.extend_from_slice(&indent);
        insertion.extend_from_slice(line);
        let item = (cs("assignment_guard_sink"), edit(source, &[(start, cut, vec![]), (stop, stop, insertion)]));
        if !result.contains(&item) {
            result.push(item);
        }
    }

    // `best = val; if (!(flags & K)) { p->f |= M; }`: the assignment after the flag update, which keeps GCC 2.7.2 from
    // merging two arms that end alike
    let pair = re(&format!(
        r"(?<=[;{{}}])(?P<lead>[ \t\r\n]*)(?P<assign>(?P<var>{IDENT})[ \t]*=(?!=)[ \t]*(?P<rhs>[\w \t+\-]+);)(?P<gap>[ \t\r\n]*)(?P<guard>if\s*\([^;{{}}]*\)\s*\{{\s*{IDENT}(?:(?:->|\.){IDENT})+\s*(?:\||&|\^)=\s*[\w~]+\s*;\s*\}})"
    ));
    for m in finditer(&pair, clean, part.opening, part.end) {
        let text = |k: usize| group(clean, &m, k).to_vec();
        let (var, rhs) = (text(3), text(4));
        let whole = slice(clean, m[12].unwrap(), m[13].unwrap()).to_vec();
        let word = |w: &[char]| re(&format!(r"\b{}\b", escape(w).iter().collect::<String>()));
        // a local that nothing in the guard reads or writes, so neither order changes what the other does
        let local = re(&format!(r"\b[A-Za-z_]\w*[\s*]+{}\s*[;,)=]", escape(&var).iter().collect::<String>())).search(slice(clean, 0, part.end), 0).is_some();
        let shared = |w: &[char]| word(w).search(&whole, 0).is_some();
        let names = re(IDENT);
        if !local || shared(&var) || names.find_all(&rhs).iter().any(|x| shared(group(&rhs, x, 0))) {
            continue;
        }
        let after = slice(clean, m[1].unwrap(), part.end);
        if re(r"\s*else\b").match_at(after, 0).is_some() {
            continue;
        }
        let (a, g) = ((m[4].unwrap(), m[5].unwrap()), (m[12].unwrap(), m[13].unwrap()));
        let edits = [(a.0, a.1, slice(source, g.0, g.1).to_vec()), (g.0, g.1, slice(source, a.0, a.1).to_vec())];
        let item = (cs("assignment_guard_sink"), edit(source, &edits));
        if !result.contains(&item) {
            result.push(item);
        }
    }

    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "assignment_guard_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_assignment_goes_past_a_guarded_flag_update() {
        let source = "void f(T *arg0, s32 flags) {\n    s32 best;\n    s32 val;\n    if (val < best) {\n        best = val;\n        if (!(flags & 0x1000)) {\n            arg0->m13C |= 2;\n        }\n    }\n}\n";
        let made = variants(&cs(source), &cs("f"));
        assert_eq!(made.len(), 1);
        let text: String = made[0].1.iter().collect();
        assert!(text.contains("        if (!(flags & 0x1000)) {\n            arg0->m13C |= 2;\n        }\n        best = val;\n"), "{text}");
        // the guard reads it
        let sunk = "void f(s32 k) {\n    s32 found;\n    {\n        found = 0;\n        if (g(k)) { continue; }\n    }\n}\n";
        assert_eq!(variants(&cs(sunk), &cs("f")).len(), 1);
        assert!(variants(&cs(&sunk.replace("    s32 found;\n", "")), &cs("f")).is_empty());
        assert!(variants(&cs(&source.replace("flags & 0x1000", "val & 0x1000")), &cs("f")).is_empty());
    }
}
