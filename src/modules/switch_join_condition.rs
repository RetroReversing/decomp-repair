//! switch_join_condition.py: a value every arm of a switch computes the same way, tested once after the switch.
//! `variants` answers `Err(())` (`ni`) where Python's `re.sub` would read a backslash in the arms' expression as a
//! template escape; complete otherwise.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, slice_from, Edit};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "switch_join_condition";

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn mentions(var: &str, t: &[char]) -> bool {
    re(&format!(r"\b{var}\b")).search(t, 0).is_some()
}

fn writes(text: &[char], name: &[char]) -> bool {
    let n = esc(name);
    re(&format!(r"\b{n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)")).search(text, 0).is_some()
}

fn find_first(t: &[char], needle: &[char]) -> Option<usize> {
    super::pattern_repairs::find_text(t, needle, 0)
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut result: Vec<(Text, Text)> = vec![];
    let switch = re(r"\bswitch\s*\(");
    let tail_re = re(r"default\s*:\s*(?:(\w+)\s*:\s*)?([A-Za-z_]\w*)[ \t]*=[ \t]*([^;{}]+);\s*}\s*$");
    let default_re = re(r"default\s*:\s*(?:(\w+)\s*:\s*)?([A-Za-z_]\w*)[ \t]*=[ \t]*([^;{}]+);");
    let assign_re = re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*([^;{}=][^;{}]*);[ \t]*\n");
    let split_re = re(r"\bbreak\s*;|\bgoto\s+\w+\s*;|\bcase\b|\bdefault\b|}\s*$");
    for hit in finditer(&switch, clean, part.opening, part.end) {
        let from = close_paren(clean, hit[1].unwrap() - 1).filter(|&e| e != 0).unwrap_or(0);
        let Some(brace) = clean[from.min(clean.len())..].iter().position(|&c| c == '{').map(|p| p + from) else { continue };
        let Some(end) = close(clean, brace, '{', '}').filter(|&e| e != 0) else { continue };
        let inside = slice(clean, brace, end);
        let Some(after) = re(r"\s*if\s*\(").match_at(slice_from(clean, end), 0) else { continue };
        let cond_open = end + after[1].unwrap() - 1;
        let Some(cond_end) = close_paren(clean, cond_open).filter(|&e| e != 0) else { continue };
        let Some(tail) = tail_re.search(inside, 0) else { continue };
        let label: Option<Text> = tail[2].map(|_| group(inside, &tail, 1).to_vec());
        let var = group(inside, &tail, 2).to_vec();
        let expr = strip(group(inside, &tail, 3)).to_vec();
        let operands: Vec<Text> = re(r"[A-Za-z_]\w*").find_all(&expr).iter().map(|m| expr[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let v = esc(&var);
        if mentions(&v, slice(clean, end, cond_open)) || !mentions(&v, slice(clean, cond_open, cond_end)) {
            continue;
        }
        let head = slice(clean, part.opening, brace);
        let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t*]*[ \t*]{v}[ \t]*;[ \t]*\n")).search(head, 0);
        let mut outside: Text = head.to_vec();
        outside.extend_from_slice(slice(clean, cond_end, part.end));
        if let Some(d) = &declaration {
            let text = head[d[0].unwrap()..d[1].unwrap()].to_vec();
            if let Some(p) = find_first(&outside, &text) {
                outside.drain(p..p + text.len());
            }
        }
        if mentions(&v, &outside) {
            continue;
        }
        let mut edits: Option<Vec<Edit>> = Some(vec![]);
        if let Some(d) = &declaration {
            edits.as_mut().unwrap().push((part.opening + d[0].unwrap(), part.opening + d[1].unwrap(), vec![]));
        }
        let body_start = brace;
        for assign in finditer(&assign_re, inside, 0, inside.len()) {
            if group(inside, &assign, 1) != var.as_slice() {
                if mentions(&v, slice(inside, assign[0].unwrap(), assign[1].unwrap())) {
                    edits = None;
                    break;
                }
                continue;
            }
            if strip(group(inside, &assign, 2)) != expr.as_slice() {
                edits = None;
                break;
            }
            let after_text = slice_from(inside, assign[1].unwrap());
            let arm = match split_re.search(after_text, 0) {
                Some(m) => &after_text[..m[0].unwrap()],
                None => after_text,
            };
            if operands.iter().any(|o| writes(arm, o)) {
                edits = None;
                break;
            }
            edits.as_mut().unwrap().push((body_start + assign[0].unwrap(), body_start + assign[1].unwrap(), vec![]));
        }
        let Some(mut edits) = edits.filter(|e| !e.is_empty()) else { continue };
        let default = default_re.search(inside, 0).unwrap();
        let dstart = body_start + default[0].unwrap();
        edits.retain(|e| e.0 < dstart);
        edits.push((dstart, body_start + default[1].unwrap(), cs("default:\n            break;")));
        if let Some(label) = &label {
            let l = esc(label);
            for goto in re(&format!(r"\bgoto\s+{l}\s*;")).find_all(inside) {
                edits.push((body_start + goto[0].unwrap(), body_start + goto[1].unwrap(), cs("break;")));
            }
            let mut scope: Text = head.to_vec();
            scope.extend_from_slice(slice(clean, end, part.end));
            if re(&format!(r"\b{l}\s*:")).search(&scope, 0).is_some() {
                continue;
            }
        }
        let condition = slice(source, cond_open + 1, cond_end - 1);
        if expr.contains(&'\\') {
            return Err(());
        }
        let mut repl = cs("(");
        repl.extend_from_slice(&expr);
        repl.push(')');
        let replaced = super::wave3_m_util::sub(&re(&format!(r"\b{v}\b")), &repl, condition, 0);
        edits.push((cond_open + 1, cond_end - 1, replaced));
        result.push((cs(FAMILY), edit(source, &edits)));
    }
    result.truncate(4);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "switch_join_condition.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
