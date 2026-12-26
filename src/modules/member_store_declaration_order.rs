//! member_store_declaration_order.py: a run of member stores to one record written in the record's declaration order.
//! Complete for every argument, except that a subscript Python's `int(s, 0)` rejects (a decimal with a leading
//! zero) or one beyond 127 bits is handed back with `None`, as the whole call raises in Python.
use super::csource::blank;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{re, slice};
use super::wave3_m_util::{grp, int0, strip, sub};
use super::{cs, escape};
use crate::pyre::Regex;

const FAMILY: &str = "member_store_declaration_order";
const LIMIT: usize = 6;

type Caps = Vec<Option<usize>>;

/// One member store, also with the lvalue in parentheses, as m2c_field_record_view writes it: `(((Rec *) p)->m) = v;`.
fn store_re() -> Regex {
    re(&format!(
        r"^([ \t]*)([^;=\n]*?)(\.|->)\s*({IDENT})\s*(?:\[\s*(\d+|0[xX][0-9A-Fa-f]+)\s*\])?(?:\s*\))?\s*=(?!=)\s*([^;\n]*);[ \t]*$"
    ))
}

fn layouts(text: &[char]) -> Vec<Vec<Vec<char>>> {
    let st = re(r"\b(?:typedef\s+)?struct\s*\w*\s*{([^{}]*)}\s*(\w*)\s*;");
    let br = re(r"\[[^\]]*\]");
    let id = re(IDENT);
    let mut out = vec![];
    for hit in st.find_all(text) {
        let body = grp(text, &hit, 1).unwrap();
        let mut members = vec![];
        for decl in body.split(|&c| c == ';') {
            if strip(decl).is_empty() || decl.contains(&'(') {
                continue;
            }
            let cleaned = sub(&br, &[], decl, 0);
            for piece in cleaned.split(|&c| c == ',') {
                let names = id.find_all(piece);
                if let Some(last) = names.last() {
                    members.push(piece[last[0].unwrap()..last[1].unwrap()].to_vec());
                }
            }
        }
        if !members.is_empty() {
            out.push(members);
        }
    }
    out
}

fn key(layouts: &[Vec<Vec<char>>], members: &[Vec<char>]) -> Option<Vec<Vec<char>>> {
    let found: Vec<&Vec<Vec<char>>> = layouts.iter().filter(|l| members.iter().all(|m| l.contains(m))).collect();
    if found.len() != 1 {
        return None;
    }
    Some(found[0].clone())
}

fn order_of(order: &[Vec<char>], m: &[char]) -> usize {
    order.iter().rposition(|x| x == m).unwrap()
}

type Run = Vec<(usize, Caps)>;

fn runs(lines: &[Vec<char>], start: usize, stop: usize, store: &Regex) -> Vec<Run> {
    let mut out = vec![];
    let mut run: Run = vec![];
    for number in start..stop {
        let hit = store.match_at(&lines[number], 0);
        if let Some(h) = &hit {
            if !run.is_empty() {
                let last = &run[run.len() - 1];
                if strip(grp(&lines[number], h, 2).unwrap()) == strip(grp(&lines[last.0], &last.1, 2).unwrap()) {
                    run.push((number, h.clone()));
                    continue;
                }
            }
        }
        if run.len() >= 3 {
            out.push(run.clone());
        }
        run = match hit {
            Some(h) => vec![(number, h)],
            None => vec![],
        };
    }
    if run.len() >= 3 {
        out.push(run);
    }
    out
}

/// `Ok(None)`: no change; `Err(())`: Python raises or the subscript is out of range.
fn sorted_run(run: &Run, lines: &[Vec<char>], order: &[Vec<char>]) -> Result<Option<Vec<usize>>, ()> {
    let mut members: Vec<Vec<char>> = vec![];
    for (n, h) in run {
        let m = grp(&lines[*n], h, 4).unwrap().to_vec();
        if !members.contains(&m) {
            members.push(m);
        }
    }
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let step = re(r"\+\+|--");
    let assign = re(r"(?<![=!<>])=(?!=)");
    for (n, h) in run {
        let value = grp(&lines[*n], h, 6).unwrap();
        if call.search(value, 0).is_some() || step.search(value, 0).is_some() || assign.search(value, 0).is_some() {
            return Ok(None);
        }
        for m in &members {
            let e: String = escape(m).iter().collect();
            if re(&format!(r"(?:\.|->)\s*{e}\b")).search(value, 0).is_some() {
                return Ok(None);
            }
        }
    }
    let mut keyed: Vec<(usize, i128, usize)> = vec![];
    for (n, h) in run {
        let m = grp(&lines[*n], h, 4).unwrap();
        let sub_v = match grp(&lines[*n], h, 5) {
            Some(s) => match int0(s) {
                Ok(Some(v)) if v <= i128::MAX as u128 => v as i128,
                _ => return Err(()),
            },
            None => -1,
        };
        keyed.push((order_of(order, m), sub_v, *n));
    }
    let mut ordered = keyed.clone();
    ordered.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let ord: Vec<usize> = ordered.iter().map(|x| x.2).collect();
    let orig: Vec<usize> = run.iter().map(|x| x.0).collect();
    Ok(if ord == orig { None } else { Some(ord) })
}

/// `source` with each line of the function that holds several stores to one record (`p->m8 = a; p->m0 = b;`, as a search
/// leaves them) written one store a line; none without such a line.
fn one_store_a_line(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let store = store_re();
    let mut out = source[..part.opening].to_vec();
    let (mut at, mut split) = (part.opening, false);
    while at < part.end {
        let stop = at + part.clean[at..part.end].iter().position(|&c| c == '\n').unwrap_or(part.end - at);
        let line = &part.clean[at..stop];
        let indent: Vec<char> = line.iter().copied().take_while(|c| matches!(c, ' ' | '\t')).collect();
        // (from, past the `;`) of each statement
        let mut pieces = vec![];
        let mut from = indent.len();
        for (k, _) in line.iter().enumerate().filter(|(_, &c)| c == ';') {
            pieces.push((from, k + 1));
            from = k + 1 + line[k + 1..].iter().take_while(|c| matches!(c, ' ' | '\t')).count();
        }
        let base = |&(a, b): &(usize, usize)| store.match_at(&line[a..b], 0).map(|h| strip(grp(&line[a..b], &h, 2).unwrap()).to_vec());
        let first = pieces.first().and_then(base);
        if pieces.len() > 1 && from == line.len() && first.is_some() && pieces.iter().all(|p| base(p) == first) {
            for (n, &(a, b)) in pieces.iter().enumerate() {
                if n > 0 {
                    out.push('\n');
                }
                out.extend_from_slice(&indent);
                out.extend_from_slice(&source[at + a..at + b]);
            }
            split = true;
        } else {
            out.extend_from_slice(&source[at..stop]);
        }
        if stop < part.end {
            out.push('\n');
        }
        at = stop + 1;
    }
    out.extend_from_slice(&source[part.end..]);
    split.then_some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let mut out = by_line(source, name, header)?;
    if let Some(split) = one_store_a_line(source, name) {
        let more = by_line(&split, name, header)?;
        out.extend(more.into_iter().take(LIMIT.saturating_sub(out.len())));
    }
    out.extend(nested(source, name, header).into_iter().map(|child| (FAMILY.to_string(), child)));
    Some(out)
}

/// One store through a path of members, `rec->p1.x = rec->pos.x;`: the record, its path and the value, without blanks.
struct Store {
    base: String,
    path: Vec<(String, i64)>,
    value: String,
}

/// Where the member path at the start of `text` ends, and the path: `->p1.x` or `.m[2]`.
fn member_path(text: &str) -> (usize, Vec<(String, i64)>) {
    let (mut at, mut path) = (0, vec![]);
    loop {
        let rest = &text[at..];
        let Some(link) = ["->", "."].iter().find(|l| rest.starts_with(**l)) else { break };
        let member: String = rest[link.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if member.is_empty() || member.starts_with(|c: char| c.is_ascii_digit()) {
            break;
        }
        at += link.len() + member.len();
        let mut index = -1;
        if text[at..].starts_with('[') {
            let Some(close) = text[at..].find(']') else { break };
            let Ok(number) = text[at + 1..at + close].parse() else { break };
            index = number;
            at += close + 1;
        }
        path.push((member, index));
    }
    (at, path)
}

fn nested_store(line: &[char]) -> Option<Store> {
    let text: String = line.iter().collect();
    let text = text.trim().strip_suffix(';')?;
    let (left, value) = text.split_once('=')?;
    if left.ends_with(['+', '-', '*', '/', '%', '&', '|', '^', '<', '>', '!']) || value.contains(['=', ';', '{', '"', '\''])
        || value.contains("++") || value.contains("--") {
        return None;
    }
    let left: String = left.split_whitespace().collect();
    let word = left.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').count();
    if word == 0 || left.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let base = if left[word..].starts_with('[') { word + left[word..].find(']')? + 1 } else { word };
    let (end, path) = member_path(&left[base..]);
    let value: String = value.split_whitespace().collect::<Vec<_>>().join(" ").replace(" ->", "->").replace("-> ", "->")
        .replace(" .", ".").replace(". ", ".");
    let mut before = ' ';
    for c in value.chars() {
        if c == '(' && (before.is_ascii_alphanumeric() || before == '_') {
            return None; // a call
        }
        before = if c == ' ' { before } else { c };
    }
    (base + end == left.len() && !path.is_empty()).then(|| Store { base: left[..base].to_string(), path, value })
}

/// The members of `base` that `value` reads, or None when it uses the record any other way.
fn reads(value: &str, base: &str) -> Option<Vec<Vec<(String, i64)>>> {
    let (mut found, mut at) = (vec![], 0);
    while let Some(hit) = value[at..].find(base) {
        let (start, end) = (at + hit, at + hit + base.len());
        let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
        at = end;
        if value[..start].ends_with(part) || value[end..].starts_with(part) && base.ends_with(part) {
            continue;
        }
        let (length, path) = member_path(&value[end..]);
        if path.is_empty() || value[..start].ends_with('&') {
            return None;
        }
        at = end + length;
        found.push(path);
    }
    Some(found)
}

/// Where `members` stand in the one order every record that has them all agrees on.
fn agreed(layouts: &[Vec<Vec<char>>], members: &[String]) -> Option<Vec<usize>> {
    let mut agreed: Option<Vec<usize>> = None;
    for layout in layouts {
        let at: Option<Vec<usize>> = members.iter().map(|m| layout.iter().position(|x| x.iter().collect::<String>() == *m)).collect();
        let Some(at) = at else { continue };
        let ranks: Vec<usize> = at.iter().map(|a| at.iter().filter(|b| *b < a).count()).collect();
        if agreed.as_ref().is_some_and(|other| *other != ranks) {
            return None;
        }
        agreed = Some(ranks);
    }
    agreed
}

/// The order of one run: always the store whose member comes first among those that may come next, which are the ones no
/// store left over must precede (it writes what they read, or reads or writes what they write).
fn nested_order(stores: &[Store], layouts: &[Vec<Vec<char>>]) -> Option<Vec<usize>> {
    let depth = stores.iter().map(|s| s.path.len()).max()?;
    let mut keys: Vec<Vec<(usize, i64)>> = vec![vec![]; stores.len()];
    for level in 0..depth {
        let mut members: Vec<String> = vec![];
        for store in stores.iter().filter_map(|s| s.path.get(level)) {
            if !members.contains(&store.0) {
                members.push(store.0.clone());
            }
        }
        let ranks = agreed(layouts, &members)?;
        for (key, store) in keys.iter_mut().zip(stores) {
            if let Some((member, index)) = store.path.get(level) {
                key.push((ranks[members.iter().position(|m| m == member).unwrap()], *index));
            }
        }
    }
    let uses: Vec<Vec<Vec<(String, i64)>>> = stores.iter().map(|s| reads(&s.value, &s.base)).collect::<Option<_>>()?;
    let meet = |a: &[(String, i64)], b: &[(String, i64)]| a.iter().zip(b).all(|(x, y)| x == y);
    let after = |first: usize, second: usize| {
        uses[second].iter().any(|u| meet(u, &stores[first].path)) || uses[first].iter().any(|u| meet(u, &stores[second].path))
            || meet(&stores[first].path, &stores[second].path)
    };
    let (mut left, mut order): (Vec<usize>, Vec<usize>) = ((0..stores.len()).collect(), vec![]);
    while !left.is_empty() {
        let next = *left.iter().filter(|&&n| !left.iter().any(|&m| m < n && after(m, n))).min_by_key(|&&n| (&keys[n], n))?;
        left.retain(|&n| n != next);
        order.push(next);
    }
    Some(order)
}

/// `source` with each run of three or more stores through nested members of one record (`rec->pos.x`, `rec->p1.x`) in the
/// record's declaration order, as far as what they read of it allows; none when no run changes. Four vectors of doubles
/// set in an inlined helper, three from the first's x and z: every shorter move stopped at 80, this is exact.
fn nested(source: &[char], name: &[char], header: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let mut text = blank(header);
    text.push('\n');
    text.extend_from_slice(slice(&part.clean, 0, part.opening));
    let layouts = layouts(&text);
    let mut lines: Vec<Vec<char>> = source.split(|&c| c == '\n').map(<[char]>::to_vec).collect();
    let clean: Vec<&[char]> = part.clean.split(|&c| c == '\n').collect();
    let number = |end: usize| source[..end.min(source.len())].iter().filter(|&&c| c == '\n').count();
    let (mut at, stop, mut changed) = (number(part.opening) + 1, number(part.end), false);
    while at < stop {
        let mut run: Vec<Store> = vec![];
        while let Some(store) = clean.get(at + run.len()).filter(|_| at + run.len() < stop).and_then(|line| nested_store(line)) {
            if run.first().is_some_and(|first| first.base != store.base) {
                break;
            }
            run.push(store);
        }
        if run.len() >= 3 && run.iter().any(|s| s.path.len() > 1) {
            if let Some(order) = nested_order(&run, &layouts).filter(|o| o.windows(2).any(|w| w[0] > w[1])) {
                let moved: Vec<Vec<char>> = order.iter().map(|n| lines[at + n].clone()).collect();
                lines.splice(at..at + run.len(), moved);
                changed = true;
            }
        }
        at += run.len().max(1);
    }
    changed.then(|| lines.join(&'\n'))
}

fn by_line(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut text = blank(header);
    text.push('\n');
    text.extend_from_slice(slice(&part.clean, 0, part.opening));
    let lay = layouts(&text);
    if lay.is_empty() {
        return Some(vec![]);
    }
    let lines: Vec<Vec<char>> = source.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let nl = |t: &[char], end: usize| t[..end.min(t.len())].iter().filter(|&&c| c == '\n').count();
    let first = nl(source, part.opening) + 1;
    let last = nl(source, part.end);
    let clean_lines: Vec<Vec<char>> = part.clean.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let store = store_re();
    let mut moves: Vec<(Vec<usize>, Vec<usize>)> = vec![];
    for run in runs(&clean_lines, first, last, &store) {
        let ms: Vec<Vec<char>> = run.iter().map(|(n, h)| grp(&clean_lines[*n], h, 4).unwrap().to_vec()).collect();
        let Some(order) = key(&lay, &ms) else { continue };
        match sorted_run(&run, &clean_lines, &order) {
            Err(()) => return None,
            Ok(Some(ordered)) => moves.push((run.iter().map(|x| x.0).collect(), ordered)),
            Ok(None) => {}
        }
    }
    let apply = |chosen: &[(Vec<usize>, Vec<usize>)]| -> Vec<char> {
        let mut new = lines.clone();
        for (slots, ordered) in chosen {
            let texts: Vec<&Vec<char>> = ordered.iter().map(|&n| &lines[n]).collect();
            for (slot, t) in slots.iter().zip(texts) {
                new[*slot] = t.clone();
            }
        }
        let mut out = vec![];
        for (i, l) in new.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.extend_from_slice(l);
        }
        out
    };
    let mut out = vec![];
    for mv in moves.iter().take(LIMIT) {
        out.push((FAMILY.to_string(), apply(std::slice::from_ref(mv))));
    }
    if moves.len() > 1 {
        out.push((FAMILY.to_string(), apply(&moves[..moves.len().min(LIMIT)])));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_store_declaration_order.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_views_parenthesised_stores_are_sorted() {
        let source = "typedef struct { f32 m0; f32 m4; f32 m8; } Rec;\nvoid f(void *p) {\n    (((Rec *) p)->m8) = 0.0f;\n    (((Rec *) p)->m0) = 1.0f;\n    (((Rec *) p)->m4) = 2.0f;\n}\n";
        let got = variants(&cs(source), &cs("f"), &[]).unwrap();
        let child: String = got[0].1.iter().collect();
        assert!(child.contains("m0) = 1.0f;\n    (((Rec *) p)->m4) = 2.0f;\n    (((Rec *) p)->m8)"), "{child}");
        // three stores on one line, a fourth on the next: one run
        let joined = source.replace(";\n    (((Rec *) p)->m0)", "; (((Rec *) p)->m0)");
        assert_ne!(joined, source);
        let got = variants(&cs(&joined), &cs("f"), &[]).unwrap();
        assert_eq!(got[0].1.iter().collect::<String>(), child);
        // two records on one line are no run
        assert!(variants(&cs(&joined.replace("p)->m0", "q)->m0")), &cs("f"), &[]).unwrap().is_empty());
    }

    #[test]
    fn a_run_through_nested_members_follows_the_record_and_what_it_reads() {
        let types = "typedef struct { f64 x; f64 y; f64 z; } Vec;\ntypedef struct { f32 x; f32 y; f32 z; } Small;\ntypedef struct { s32 state; Vec pos; Vec a; Vec b; } Rec;\n";
        let source = "static inline void place(Rec *rec, f64 x) {\n    rec->pos.x = x + 5.5;\n    rec->b.y = -2.5;\n    rec->a.y = 1.0;\n    rec->pos.y = 2.0;\n    rec->b.x = rec->pos.x;\n    rec->a.x = rec->pos.x;\n}\n";
        let got = variants(&cs(source), &cs("place"), &cs(types)).unwrap();
        let child: String = got.last().unwrap().1.iter().collect();
        let order: Vec<&str> = child.lines().filter_map(|l| l.trim().strip_prefix("rec->")?.split(' ').next()).collect();
        assert_eq!(order, ["pos.x", "pos.y", "a.x", "a.y", "b.x", "b.y"], "{child}");
        // already in order
        assert!(variants(&cs(&child), &cs("place"), &cs(types)).unwrap().is_empty());
        // a member is never written before the store that still reads its old value
        let old = source.replace("= -2.5", "= rec->a.y");
        let got = variants(&cs(&old), &cs("place"), &cs(types)).unwrap();
        let child: String = got.last().unwrap().1.iter().collect();
        assert!(child.find("rec->b.y =").unwrap() < child.find("rec->a.y =").unwrap(), "{child}");
        // a call ends a run: what is before it stays before it
        let got = variants(&cs(&source.replace("= 1.0", "= f(1)")), &cs("place"), &cs(types)).unwrap();
        let child: String = got.last().unwrap().1.iter().collect();
        assert!(child.find("rec->b.y =").unwrap() < child.find("= f(1)").unwrap() && child.find("= f(1)").unwrap() < child.find("rec->pos.y").unwrap());
        // the record itself in a value, or members no record declares: nothing
        assert!(variants(&cs(&source.replace("= 1.0", "= *(f64 *) rec")), &cs("place"), &cs(types)).unwrap().is_empty());
        assert!(variants(&cs(source), &cs("place"), &[]).unwrap().is_empty());
    }
}
