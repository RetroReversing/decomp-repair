//! for_header_companion_index.py: a value stepped in a `for` header beside the counter, written off the counter at its uses.
//! Left to Python (`None`) when the companion's initial value or stride holds a backslash (`re.sub` would read it as a template).
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, slice_from};
use super::wave3_m_util::{find_ch, fullmatch, grp, strip, sub};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "for_header_companion_index";
const ID: &str = r"[A-Za-z_]\w*";
const SIMPLE: &str = r"(?:[A-Za-z_]\w*|0[xX][0-9A-Fa-f]+|\d+)";
const DOTALL: u32 = crate::pyre::DOTALL;

type Text = Vec<char>;

fn parts(t: &[char]) -> Vec<Text> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0);
    for (i, &c) in t.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(strip(&t[start..i]).to_vec());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(strip(&t[start..]).to_vec());
    out
}

fn s(x: &str) -> String {
    x.to_string()
}

fn text_of(t: &[char]) -> String {
    String::from_iter(t)
}

fn assigned(t: &[char], name: &[char]) -> bool {
    let n = text_of(name);
    re(&format!(
        r"(?:\b{n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{n}\b|--\s*{n}\b|\b{n}\s*(?:\+\+|--)|(?&)\s*{n}\b)"
    ))
    .search(t, 0)
    .is_some()
}

fn header(head: &[char]) -> Option<(Text, Text, Text, Text)> {
    let pieces: Vec<&[char]> = head.split(|&c| c == ';').collect();
    if pieces.len() != 3 {
        return None;
    }
    let (init, cond, step) = (parts(pieces[0]), parts(pieces[1]), parts(pieces[2]));
    if init.len() != 2 || step.len() != 2 || cond.len() != 1 {
        return None;
    }
    let pat = cs(&format!(r"({ID})\s*=\s*([^=].*)"));
    let sets: Vec<_> = init.iter().map(|p| fullmatch(&[&pat], DOTALL, p).map(|m| (grp(p, &m, 1).unwrap().to_vec(), grp(p, &m, 2).unwrap().to_vec()))).collect();
    if sets.iter().any(|x| x.is_none()) {
        return None;
    }
    let sets: Vec<(Text, Text)> = sets.into_iter().map(|x| x.unwrap()).collect();
    for (c, k) in [(&sets[0], &sets[1]), (&sets[1], &sets[0])] {
        let (counter, companion) = (&c.0, &k.0);
        if strip(&c.1) != ['0'] || counter == companion {
            continue;
        }
        let ws = re(r"\s+");
        let bumps: Vec<Text> = step.iter().map(|p| sub(&ws, &[], p, 0)).collect();
        let mut stride: Option<Text> = None;
        for p in &step {
            let pat = cs(&format!(r"{}\s*\+=\s*(.+)", text_of(companion)));
            if let Some(h) = fullmatch(&[&pat], DOTALL, p) {
                let g = strip(grp(p, &h, 1).unwrap());
                if fullmatch(&[&cs(SIMPLE)], 0, g).is_some() {
                    stride = Some(g.to_vec());
                }
            }
        }
        let Some(stride) = stride else { continue };
        let (mut a, mut b) = (counter.clone(), counter.clone());
        a.extend(cs("++"));
        b.splice(0..0, cs("++"));
        if !(bumps.contains(&a) || bumps.contains(&b)) {
            continue;
        }
        let value = strip(&k.1).to_vec();
        if re(&format!(r"\b(?:{}|{})\b", text_of(counter), text_of(companion))).search(&value, 0).is_some()
            || re(r"[(=?]").search(&value, 0).is_some()
        {
            continue;
        }
        return Some((counter.clone(), companion.clone(), value, stride));
    }
    None
}

/// `body` with every word `companion` written as `repl`, in parentheses wherever the text around it would bind tighter or
/// flip its sign: `y - off` with `off` starting at 0 is `y - i * 0x60`, never `y - 0 + i * 0x60`.
fn written(body: &[char], companion: &[char], repl: &[char], product: bool) -> Text {
    let clean = blank(body);
    let mut out: Text = vec![];
    let mut last = 0;
    for hit in re(&format!(r"\b{}\b", text_of(companion))).find_all(body) {
        let (start, end) = (hit[0].unwrap(), hit[1].unwrap());
        let before = clean[..start].iter().rev().find(|c| !py_isspace(**c)).copied();
        let after = clean[end..].iter().find(|c| !py_isspace(**c)).copied();
        // a product binds tighter than the `-` before it; a sum does not
        let open = matches!(before, None | Some('(' | '[' | ',' | '=' | ';' | '{' | '}' | '+')) || product && before == Some('-');
        let shut = matches!(after, None | Some(')' | ']' | ',' | ';' | '+' | '-'));
        out.extend_from_slice(&body[last..start]);
        // a comment names it too, and binds nothing
        if open && shut || clean[start] != body[start] {
            out.extend_from_slice(repl);
        } else {
            out.push('(');
            out.extend_from_slice(repl);
            out.push(')');
        }
        last = end;
    }
    out.extend_from_slice(&body[last..]);
    out
}

/// `variants(source, name)`; `None`: the stride or value contains a backslash.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Some(vec![]) };
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&re(r"\bfor\s*\("), &clean, opening, sp.1) {
        let head_open = hit[1].unwrap() - 1;
        let Some(head_close) = close_paren(&clean, head_open) else { continue };
        if head_close > sp.1 {
            continue;
        }
        let head_text = slice(&clean, head_open + 1, head_close - 1);
        let Some((counter, companion, value, stride)) = header(head_text) else { continue };
        let mut body_open = head_close;
        while body_open < sp.1 && py_isspace(clean[body_open]) {
            body_open += 1;
        }
        if body_open >= sp.1 || clean[body_open] != '{' {
            continue;
        }
        let Some(body_close) = close(&clean, body_open, '{', '}') else { continue };
        if body_close > sp.1 {
            continue;
        }
        let body = slice(&clean, body_open, body_close);
        let stride_ident = fullmatch(&[&cs(ID)], 0, &stride).is_some();
        if assigned(body, &companion) || (stride_ident && (assigned(body, &stride) || stride == counter)) {
            continue;
        }
        let after = slice(&clean, body_close, sp.1 - 1);
        let word = |n: &[char]| re(&format!(r"\b{}\b", text_of(n)));
        if word(&companion).search(after, 0).is_some() {
            continue;
        }
        let idents = re(ID).find_all(&value);
        if idents.iter().any(|m| assigned(body, &value[m[0].unwrap()..m[1].unwrap()])) {
            continue;
        }
        if word(&companion).search(body, 0).is_none() {
            continue;
        }
        if value.contains(&'\\') || stride.contains(&'\\') {
            return None;
        }
        let cond = strip(head_text.split(|&c| c == ';').nth(1).unwrap());
        let mut head = cs("for (");
        for p in [&counter[..], &cs(" = 0; "), cond, &cs("; "), &counter[..], &cs("++)")] {
            head.extend_from_slice(p);
        }
        for product in 0..2 {
            let mut prod = counter.clone();
            let mut pre = stride.clone();
            if product == 0 {
                prod.extend(cs(" * "));
                prod.extend_from_slice(&stride);
            } else {
                pre.extend(cs(" * "));
                pre.extend_from_slice(&counter);
                prod = pre;
            }
            let zero = value == ['0'];
            let mut repl = vec![];
            if !zero {
                // `base << 2` as a first value would take the sum into its shift
                if re(r"<<|>>|[&|^<>!=]").search(&sub(&re("->"), &[], &value, 0), 0).is_some() {
                    repl.push('(');
                    repl.extend_from_slice(&value);
                    repl.push(')');
                } else {
                    repl.extend_from_slice(&value);
                }
                repl.extend(cs(" + "));
            }
            repl.extend_from_slice(&prod);
            let new_body = written(slice(source, body_open, body_close), &companion, &repl, zero);
            let mut child = slice(source, 0, hit[0].unwrap()).to_vec();
            child.extend_from_slice(&head);
            child.extend_from_slice(slice(source, head_close, body_open));
            child.extend_from_slice(&new_body);
            child.extend_from_slice(slice_from(source, body_close));
            if let Some(ns) = find(&child, name) {
                let bl = blank(&child);
                if word(&companion).find_all(slice(&bl, ns.0, ns.1)).len() == 1 {
                    let decl = re(&format!(r"\n[ \t]*(?:s32|int|u32|s16|u16)\s+{}\s*;[ \t]*(?=\n)", text_of(&companion)));
                    let mut n = slice(&child, 0, ns.0).to_vec();
                    n.extend(sub(&decl, &[], slice(&child, ns.0, ns.1), 1));
                    n.extend_from_slice(slice_from(&child, ns.1));
                    child = n;
                }
            }
            out.push((s(FAMILY), child));
        }
    }
    Some(out.into_iter().filter(|x| x.1 != source).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_companion_keeps_its_sign_and_binding() {
        let read = |first: &str, line: &str| {
            let src = format!("void f(s32 y) {{\n    s32 i;\n    s32 off;\n    for (i = 0, off = {first}; i < 8; i++, off += 0x60) {{\n        {line}\n    }}\n}}\n");
            variants(&cs(&src), &cs("f")).unwrap().first().map(|(_, t)| t.iter().collect::<String>()).unwrap_or_default()
        };
        for (first, line, want) in [
            ("0", "g(y - off);", "g(y - i * 0x60);"),
            ("0", "g(off);", "g(i * 0x60);"),
            ("0", "g(y / off);", "g(y / (i * 0x60));"),
            ("0", "g(*(u8 *) off);", "g(*(u8 *) (i * 0x60));"),
            ("4", "g(y - off);", "g(y - (4 + i * 0x60));"),
            ("y - 4", "g(y + off);", "g(y + y - 4 + i * 0x60);"),
            ("y << 2", "g(off);", "g((y << 2) + i * 0x60);"),
            ("4", "g(y + off, off * 2);", "g(y + 4 + i * 0x60, (4 + i * 0x60) * 2);"),
        ] {
            let got = read(first, line);
            assert!(got.contains(want), "{line}: {got}");
        }
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "for_header_companion_index.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[super::fmt::s(&cs(f)), super::fmt::s(t)])),
        }),
        _ => None,
    }
}
