//! loop_liveness.py: prove a limited local's value is dead after its final textual use, including reset loops.
//! `final_reuse(part, decl, last)` takes the `View` (`integer_repair_support::view`), the `DECL`-like match as a `Decl`
//! (`has_value` is `decl['value'] is not None`) and `last_start` (`last.start()`, a reference to the local).
use super::integer_repair_support::{refs, Decl, View, IDENT};
use super::pattern_repairs::{close, close_paren, group, re, slice, slice_from, span};
use super::escape;

fn esc(name: &[char]) -> String {
    escape(name).iter().collect()
}

/// `final_reuse(part, decl, last)`; `name` is `decl['name']` (a plain identifier read from `clean`).
pub fn final_reuse(part: &View, decl: &Decl, name: &[char], has_value: bool, last_start: usize) -> bool {
    let clean = &part.clean;
    if re(r"\b(?:goto|setjmp|_setjmp|sigsetjmp|longjmp)\b").search(part.body(), 0).is_some() {
        return false;
    }
    let mut loops: Vec<(usize, usize, usize, Vec<char>)> = vec![];
    let mut headers: Vec<(usize, usize)> = vec![];
    let brace = re(r"\s*\{");
    for hit in re(r"\bdo\b").find_all(part.body()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let hit_len = hit[1].unwrap() - hit[0].unwrap();
        let Some(arm) = brace.match_at(slice_from(clean, start + hit_len), 0) else { return false };
        let opening = start + hit_len + arm[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}') else { return false };
        let Some(latch) = re(r"\s*while\s*\(").match_at(slice_from(clean, end), 0) else { return false };
        let Some(tail) = close_paren(clean, end + latch[1].unwrap() - 1) else { return false };
        loops.push((start, opening, end, slice(clean, end, tail).to_vec()));
        headers.push((end, tail));
    }
    let ws = re(r"\s*");
    let do_latches: Vec<usize> = loops
        .iter()
        .map(|l| l.2 + ws.match_at(slice_from(clean, l.2), 0).unwrap()[1].unwrap())
        .collect();
    for hit in re(r"\b(?:for|while)\s*\(").find_all(part.body()) {
        let start = part.opening + 1 + hit[0].unwrap();
        if do_latches.contains(&start) {
            continue;
        }
        let condition = close_paren(clean, part.opening + 1 + hit[1].unwrap() - 1);
        let arm = condition.and_then(|c| brace.match_at(slice_from(clean, c), 0));
        let (Some(condition), Some(arm)) = (condition, arm) else { return false };
        let opening = condition + arm[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}') else { return false };
        loops.push((start, opening, end, slice(clean, start, condition).to_vec()));
        headers.push((start, condition));
    }
    if headers.iter().any(|&(s, e)| s <= last_start && last_start < e) {
        return false;
    }
    let enclosing: Vec<_> = loops.iter().filter(|l| l.1 < last_start && last_start < l.2).collect();
    if enclosing.is_empty() {
        return true;
    }
    if enclosing.len() != 1 {
        return false; // nested back edges need a full CFG rather than a textual dominance proof
    }
    let (_, opening, end, header) = enclosing[0];
    let (opening, end) = (*opening, *end);
    let word = format!(r"\b{}\b", esc(name));
    if re(&word).search(header, 0).is_some() {
        return false;
    }
    let body = slice(clean, opening + 1, end.saturating_sub(1));
    let definition = re(&format!(r"(?:^|(?<=[;{{}}]))\s*{}\s*=(?!=)([^;{{}}]+);", esc(name))).search(body, 0);
    let (start, stop);
    if let Some(d) = definition {
        start = opening + 1 + d[0].unwrap();
        stop = opening + 1 + d[1].unwrap();
        if re(&word).search(group(body, &d, 1), 0).is_some() {
            return false;
        }
    } else if has_value && opening < decl.start && decl.start < last_start {
        start = decl.start;
        stop = decl.end;
    } else {
        return false;
    }
    let prefix = slice(clean, opening + 1, start);
    let count = |c: char| prefix.iter().filter(|&&x| x == c).count();
    if stop > last_start
        || count('{') != count('}')
        || re(&format!(
            r"\b(?:if|else|for|while|do|switch|case|default|continue|break|return)\b|\b{IDENT}\s*:"
        ))
        .search(prefix, 0)
        .is_some()
    {
        return false;
    }
    // Even a read before a later unconditional reset observes the preceding iteration's mutation.
    !refs(part, decl).iter().any(|&(s, _)| opening < s && s < start)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{b, int, text};
    use super::integer_repair_support::view;
    match name {
        "loop_liveness.final_reuse" => {
            let source = text(a[0]);
            // a view that does not exist raises in Python (`None.body`): keep the Python
            let Some(part) = view(&source, &text(a[1])) else { return Some("ni".into()) };
            let (ns, ne) = (int(a[2]) as usize, int(a[3]) as usize);
            let decl = Decl { start: int(a[4]) as usize, end: int(a[5]) as usize, type_span: (0, 0), name_span: (ns, ne) };
            let name = slice(&part.clean, ns, ne).to_vec();
            Some(b(final_reuse(&part, &decl, &name, a[6] == "1", int(a[7]) as usize)))
        }
        _ => None,
    }
}
