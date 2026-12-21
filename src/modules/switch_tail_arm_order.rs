//! switch_tail_arm_order.py: the statements after a switch that ends a `void` function, written in each arm that breaks to
//! them, and the arms reordered. `variants(source, name)`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, re, slice};
use super::wave3_m_util::{lstrip, rstrip, strip};
use super::escape;

type Text = Vec<char>;
const FAMILY: &str = "switch_tail_arm_order";
const MAX_ARMS: usize = 4;
const MAX_TAIL: usize = 4;

fn count(t: &[char], ch: char, a: usize, b: usize) -> isize {
    slice(t, a, b).iter().filter(|&&c| c == ch).count() as isize
}
fn rfind(t: &[char], ch: char, hi: usize) -> usize {
    t[..hi.min(t.len())].iter().rposition(|&c| c == ch).map_or(0, |i| i + 1)
}

/// `_labels(body, start, end)`: (start, end) of the labels of the switch whose braces hold `body[start:end]`.
fn labels(body: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let (mut depth, mut at) = (0isize, start);
    if start > end {
        return found;
    }
    let label = re(r"(?:case\b[^:;{}]*|default\s*):");
    for l in finditer(&label, body, start, end) {
        let ls = l[0].unwrap();
        depth += count(body, '{', at, ls) - count(body, '}', at, ls);
        at = ls;
        if depth == 0 {
            found.push((ls, l[1].unwrap()));
        }
    }
    found
}

fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = vec![];
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let head = rest.remove(i);
        for mut p in permutations(&rest) {
            p.insert(0, head);
            out.push(p);
        }
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Does `line` mention `name` as a whole word?
fn mentions(line: &str, name: &str) -> bool {
    let b: Vec<char> = line.chars().collect();
    let n: Vec<char> = name.chars().collect();
    (0..b.len()).any(|i| b[i..].starts_with(&n) && (i == 0 || !is_word(b[i - 1])) && b.get(i + n.len()).map_or(true, |&c| !is_word(c)))
}

fn replace_word(line: &str, name: &str, with: &str) -> String {
    let b: Vec<char> = line.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(&n) && (i == 0 || !is_word(b[i - 1])) && b.get(i + n.len()).map_or(true, |&c| !is_word(c)) {
            out.push_str(with);
            i += n.len();
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// `NAME = VALUE;` as (VALUE), for a line that is only that statement.
fn assignment_of(line: &str, name: &str) -> Option<String> {
    let t = line.trim().strip_suffix(';')?;
    let t = t.strip_prefix(name)?;
    if t.chars().next().is_some_and(is_word) {
        return None;
    }
    let v = t.trim_start().strip_prefix('=')?;
    if v.starts_with('=') || v.contains(';') {
        return None;
    }
    Some(v.trim().to_string())
}

fn literal(v: &str) -> bool {
    let d = v.strip_prefix('-').unwrap_or(v);
    let digits = d.strip_prefix("0x").or_else(|| d.strip_prefix("0X"));
    match digits {
        Some(h) => !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()),
        None => !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()),
    }
}

/// The moved tail, written with what each arm sets: a local that every arm sets once to a number is replaced by that number
/// in the tail and dropped; any other local that every arm sets once (and reads only there and in the tail) is declared in
/// each arm, in a block of its own, at its assignment. Declarations of those locals go. `None` unless every arm qualifies.
fn arm_scoped_locals(texts: &[Text], tail: &[Text], head: &[char], rest: &[char]) -> Option<(Vec<Text>, Text)> {
    let head_s: String = head.iter().collect();
    let rest_s: String = rest.iter().collect();
    let tail_s: String = tail.iter().map(|l| l.iter().collect::<String>()).collect::<Vec<_>>().join("\n");
    // the tail's locals: identifiers it mentions that the head declares as `TYPE NAME;`
    let mut locals: Vec<(String, String, usize)> = vec![]; // name, declared type text, head line
    let head_lines: Vec<&str> = head_s.split_inclusive('\n').collect();
    for (k, l) in head_lines.iter().enumerate() {
        let t = l.trim();
        let Some(t) = t.strip_suffix(';') else { continue };
        if t.contains(['=', '(', ',', '{', '}']) {
            continue;
        }
        let name: String = t.chars().rev().take_while(|&c| is_word(c)).collect::<Vec<_>>().into_iter().rev().collect();
        let ty = t[..t.len() - name.len()].to_string();
        if name.is_empty() || ty.trim().is_empty() || ty.contains("extern") || !mentions(&tail_s, &name) {
            continue;
        }
        locals.push((name, ty, k));
    }
    if locals.is_empty() {
        return None;
    }
    let mut arm_lines: Vec<Vec<String>> = texts.iter().map(|t| t.iter().collect::<String>().split_inclusive('\n').map(String::from).collect()).collect();
    let mut wrapped = vec![false; texts.len()];
    for (name, ty, k) in &locals {
        if head_lines.iter().enumerate().any(|(i, l)| i != *k && mentions(l, name) && !l.trim().is_empty()) || mentions(&rest_s, name) {
            return None;
        }
        let mut sets: Vec<(usize, String)> = vec![];
        for lines in &arm_lines {
            let first = lines.iter().position(|l| mentions(l, name))?;
            let value = assignment_of(&lines[first], name)?;
            if lines.iter().enumerate().any(|(i, l)| i != first && assignment_of(l, name).is_some()) {
                return None;
            }
            sets.push((first, value));
        }
        let all_literal = sets.iter().all(|(_, v)| literal(v));
        for (a, lines) in arm_lines.iter_mut().enumerate() {
            let (at, value) = sets[a].clone();
            if all_literal {
                let v = if value.starts_with('-') { format!("({value})") } else { value.clone() };
                lines.remove(at);
                for l in lines.iter_mut().skip(at) {
                    *l = replace_word(l, name, &v);
                }
            } else {
                let indent: String = lines[at].chars().take_while(|c| c.is_whitespace()).collect();
                lines[at] = format!("{indent}{}{name} = {value};\n", ty.trim_end().to_string() + if ty.trim_end().ends_with('*') { "" } else { " " });
                wrapped[a] = true;
            }
        }
    }
    let mut texts_out: Vec<Text> = vec![];
    for (a, lines) in arm_lines.iter().enumerate() {
        let mut out = String::new();
        if wrapped[a] {
            let label = lines.iter().take_while(|l| { let t = l.trim(); t.ends_with(':') && (t.starts_with("case") || t.starts_with("default")) }).count();
            let body = &lines[label..];
            let indent: String = body.first()?.chars().take_while(|c| c.is_whitespace()).collect();
            let indent = if indent.len() >= 4 { indent[..indent.len() - 4].to_string() } else { indent };
            out.extend(lines[..label].iter().map(|l| l.as_str()));
            out.push_str(&format!("{indent}{{\n"));
            out.extend(body.iter().map(|l| l.as_str()));
            out.push_str(&format!("{indent}}}\n"));
        } else {
            out.extend(lines.iter().map(|l| l.as_str()));
        }
        texts_out.push(out.chars().collect());
    }
    let drop: Vec<usize> = locals.iter().map(|l| l.2).collect();
    let new_head: String = head_lines.iter().enumerate().filter(|(i, _)| !drop.contains(i)).map(|(_, l)| *l).collect();
    Some((texts_out, new_head.chars().collect()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let pat = format!(r"\bvoid\s+{}\s*\(", String::from_iter(escape(name)));
    if re(&pat).search(source, 0).is_none() {
        return vec![];
    }
    let body = blank(source);
    let hi = s1.min(body.len());
    let opening = (s0..hi).find(|&i| body[i] == '{');
    let end = opening.and_then(|o| close(&body, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let inner = slice(&body, opening, end);
    let Some(sw) = re(r"\bswitch\s*\(").search(inner, 0) else { return vec![] };
    let paren = opening + sw[1].unwrap() - 1;
    let after = close_paren(&body, paren);
    let first = after.and_then(|a| body[a..].iter().position(|&c| c == '{').map(|p| p + a));
    let last = first.and_then(|f| close(&body, f, '{', '}'));
    let (Some(first), Some(last)) = (first, last) else { return vec![] };
    let tail = slice(&body, last, end - 1);
    let tail_bad = re(r"[{}:?#]|\b(?:if|for|while|do|goto|switch|return|break|continue|case|else)\b");
    if strip(tail).is_empty()
        || rstrip(tail).last() != Some(&';')
        || tail.iter().filter(|&&c| c == ';').count() > MAX_TAIL
        || tail_bad.search(tail, 0).is_some()
    {
        return vec![];
    }
    let lines: Vec<Text> = slice(source, last, end - 1)
        .split(|&c| c == '\n')
        .map(|l| strip(l).to_vec())
        .filter(|l| !l.is_empty())
        .collect();
    let lab = labels(&body, first + 1, last - 1);
    if lab.is_empty() {
        return vec![];
    }
    let mid = slice(&body, first + 1, last - 1);
    if lab[0].0 != first + 1 + mid.len() - lstrip(mid).len() {
        return vec![];
    }
    let starts: Vec<usize> = lab.iter().map(|l| rfind(source, '\n', l.0)).collect();
    let stop = rfind(source, '\n', last - 1);
    let mut arms: Vec<(usize, usize, bool)> = vec![];
    let mut group: Option<usize> = None;
    for (k, l) in lab.iter().enumerate() {
        let g = *group.get_or_insert(starts[k]);
        let until = if k + 1 < lab.len() { starts[k + 1] } else { stop };
        if strip(slice(&body, l.1, until)).is_empty() {
            continue;
        }
        let is_default = lab.iter().any(|h| g <= h.0 && h.0 < until && body[h.0..].starts_with(&['d', 'e', 'f', 'a', 'u', 'l', 't']));
        arms.push((g, until, is_default));
        group = None;
    }
    let end_re = re(r"(?:\bbreak|\breturn)\s*;\s*$");
    if group.is_some()
        || !arms.iter().any(|a| a.2)
        || end_re.search(slice(&body, arms.last().unwrap().0, arms.last().unwrap().1), 0).is_none()
    {
        return vec![];
    }
    let brk = re(r"\bbreak\s*;\s*$");
    let (mut texts, mut breaks, mut closed): (Vec<Text>, usize, bool) = (vec![], 0, true);
    for &(start, until, _) in &arms {
        let clean = slice(&body, start, until);
        let mut text = slice(source, start, until).to_vec();
        if let Some(ending) = brk.search(clean, 0) {
            let es = ending[0].unwrap();
            let line = rfind(&text, '\n', es);
            if !strip(&text[line..es]).is_empty() {
                return vec![];
            }
            let indent = text[line..es].to_vec();
            let mut t = text[..line].to_vec();
            for each in &lines {
                t.extend_from_slice(&indent);
                t.extend_from_slice(each);
                t.push('\n');
            }
            t.extend_from_slice(&text[line..]);
            text = t;
            breaks += 1;
        }
        closed = closed && end_re.search(clean, 0).is_some();
        texts.push(text);
    }
    if breaks < 1 || re(r"\bbreak\s*;").find_all(slice(&body, first, last)).len() != breaks {
        return vec![];
    }
    let head = &source[..starts[0]];
    let mut rest: Text = slice(source, stop, last).to_vec();
    rest.push('\n');
    rest.extend_from_slice(&source[end - 1..]);
    let join = |order: &[usize], tailtext: Option<&Text>| -> Text {
        let mut t = head.to_vec();
        for &k in order {
            t.extend_from_slice(&texts[k]);
        }
        if let Some(x) = tailtext {
            t.extend_from_slice(x);
        }
        t.extend_from_slice(&rest);
        t
    };
    let all: Vec<usize> = (0..texts.len()).collect();
    let mut out = vec![(FAMILY.to_string(), join(&all, None))];
    // every arm breaks, so each can hold the whole tail written with its own constant and its own pointer
    if breaks == texts.len() {
        if let Some((arms2, head2)) = arm_scoped_locals(&texts, &lines, head, &rest) {
            let mut t = head2;
            for a in &arms2 {
                t.extend_from_slice(a);
            }
            t.extend_from_slice(&rest);
            out.push((FAMILY.to_string(), t));
        }
    }
    let movable: Vec<usize> = arms.iter().enumerate().filter(|(_, a)| !a.2).map(|(k, _)| k).collect();
    if closed && movable.len() > 1 && movable.len() <= MAX_ARMS && arms.last().unwrap().2 {
        for order in permutations(&movable) {
            if order != movable {
                out.push((FAMILY.to_string(), join(&order, Some(texts.last().unwrap()))));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_tail_arm_order.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern u8 A[];\nextern u8 B[];\nextern u8 R[];\nextern s32 sel;\n\nvoid f(void) {\n    u8 *p;\n    s16 v;\n\n    switch (sel) {\n        case 1:\n        default:\n            p = R;\n            v = 6;\n            *(u8 **)(p + 0x10) = A;\n            break;\n        case 2:\n            p = R;\n            *(u8 **)(p + 0x10) = B;\n            v = 5;\n            break;\n    }\n    *(s16 *)(p + 0xE) = v;\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&src.chars().collect::<Vec<_>>(), &"f".chars().collect::<Vec<_>>()).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_tail_goes_into_each_arm_with_its_literal_and_its_own_pointer() {
        let out = run(SRC);
        assert!(out.len() >= 2, "{out:#?}");
        let want = "void f(void) {\n\n    switch (sel) {\n        case 1:\n        default:\n        {\n            u8 *p = R;\n            *(u8 **)(p + 0x10) = A;\n            *(s16 *)(p + 0xE) = 6;\n            break;\n        }\n        case 2:\n        {\n            u8 *p = R;\n            *(u8 **)(p + 0x10) = B;\n            *(s16 *)(p + 0xE) = 5;\n            break;\n        }\n    }\n}\n";
        let got = out.iter().find(|t| t.contains("u8 *p = R;")).expect("the scoped child");
        let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(squash(got).ends_with(&squash(want)), "{got}");
        assert!(!got.contains("s16 v;") && !got.contains("    u8 *p;"), "{got}");
        // today's child stays first, with the locals
        assert!(out[0].contains("u8 *p;") && out[0].contains("= v;"), "{}", out[0]);
    }

    #[test]
    fn no_scoped_child_when_an_arm_does_not_set_a_local_or_sets_it_twice() {
        let none = |s: &str| !run(s).iter().any(|t| t.contains("u8 *p = R;"));
        assert!(none(&SRC.replace("            v = 6;\n", "")));
        assert!(none(&SRC.replace("            v = 6;\n", "            v = 6;\n            v = 7;\n")));
        assert!(none(&SRC.replace("            v = 5;\n            break;", "            break;")));
    }
}
