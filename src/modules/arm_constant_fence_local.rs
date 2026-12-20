//! arm_constant_fence_local.py: a constant one block stores on both sides of a call, held by a local set in a one-shot loop.
//! `variants` answers `None` (keep the Python) when a stored literal is one Python's `int(text, 0)` rejects (a decimal with
//! a leading zero), holds a non-ASCII digit, or has more than 30 digits.
use super::integer_repair_support::{edit, view, IDENT};
use super::csource::rfind_char;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};

const FAMILY: &str = "arm_constant_fence_local";
const LIMIT: usize = 8;
type S = Vec<char>;

fn chars(s: &str) -> S {
    s.chars().collect()
}

/// `int(text, 0)` for `0[xX]hex+|\d+`; `None` when Python raises or it is out of this port's domain.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 30 || t.iter().any(|c| !c.is_ascii()) {
        return None;
    }
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None;
    }
    s.parse().ok()
}

/// `_blocks(body)`: `(opening, closing)` of every braced block, sorted.
fn blocks(body: &[char]) -> Vec<(usize, usize)> {
    let (mut stack, mut found) = (vec![], vec![]);
    for (at, &c) in body.iter().enumerate() {
        if c == '{' {
            stack.push(at);
        } else if c == '}' {
            if let Some(o) = stack.pop() {
                found.push((o, at));
            }
        }
    }
    found.sort();
    found
}

fn fresh(source: &[char]) -> String {
    let (mut name, mut number) = ("size".to_string(), 2);
    while re(&format!(r"\b{name}\b")).search(source, 0).is_some() {
        name = format!("size{number}");
        number += 1;
    }
    name
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(S, S)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = part.body();
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let base = part.opening + 1;
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let local = fresh(&both);
    let store_re = re(r"(?<![=!<>+\-*/%&|^])=[ \t]*(0[xX][0-9a-fA-F]+|\d+)[uUlL]*[ \t]*;");
    let call_re = re(&format!(r"\b(?!if\b|while\b|for\b|switch\b|return\b|sizeof\b){IDENT}\s*\("));
    let decls = re(
        r"(?:\s*(?:(?:register|unsigned|signed|const|volatile|struct)\s+)*[A-Za-z_]\w*(?:\s*\*+\s*|\s+)[A-Za-z_]\w*(?:\s*\[[^\]]*\])?\s*;)*",
    );
    let mut result: Vec<(S, S)> = vec![];
    let mut seen: Vec<i128> = vec![];
    let mut bl = blocks(body);
    bl.sort_by_key(|b| b.1 - b.0);
    for (opening, closing) in bl {
        let inside = slice(body, opening + 1, closing);
        let mut stores: Vec<(i128, Vec<Vec<Option<usize>>>)> = vec![];
        for st in finditer(&store_re, inside, 0, inside.len()) {
            let value = int0(group(inside, &st, 1))?;
            if value > 1 {
                match stores.iter_mut().find(|(v, _)| *v == value) {
                    Some((_, l)) => l.push(st),
                    None => stores.push((value, vec![st])),
                }
            }
        }
        for (value, found) in &stores {
            if seen.contains(value) || found.len() < 2 {
                continue;
            }
            let (f0, fl) = (&found[0], &found[found.len() - 1]);
            if !finditer(&call_re, inside, 0, inside.len()).iter().any(|c| c[0].unwrap() > f0[1].unwrap() && c[0].unwrap() < fl[0].unwrap()) {
                continue;
            }
            seen.push(*value);
            let g0 = &inside[f0[0].unwrap()..f0[1].unwrap()];
            let lit = re(r"=[ \t]*([0-9a-fA-FxX]+)").match_at(g0, 0).unwrap();
            let literal = group(g0, &lit, 1).to_vec();
            let head = opening + 1 + decls.match_at(inside, 0).unwrap()[1].unwrap();
            let first = opening + 1 + f0[0].unwrap();
            let before_first = [';', '{', '}'].iter().map(|&m| rfind_char(body, m, first)).max().unwrap() + 1;
            let before_first = before_first as usize;
            let tail = slice(body, head, body.len());
            let indent: S = match re(r"\n([ \t]*)\S").search(tail, 0) {
                Some(m) => group(tail, &m, 1).to_vec(),
                None => chars("    "),
            };
            let mut fence = chars("\n");
            fence.extend_from_slice(&indent);
            fence.extend(chars(&format!("do {{ {local} = ")));
            fence.extend_from_slice(&literal);
            fence.extend(chars("; } while (0);"));
            let replaced: Vec<Edit> = found
                .iter()
                .map(|st| {
                    let g1 = span(st, 1);
                    (base + opening + 1 + g1.0, base + opening + 1 + st[1].unwrap() - 1, chars(&local))
                })
                .collect();
            // Before the first store only when that store is at the block's own level: inside a nested arm, the set
            // would not reach the stores in the other arm (they would read the local uninitialised).
            let nested = inside[..f0[0].unwrap()].iter().map(|&c| (c == '{') as i64 - (c == '}') as i64).sum::<i64>() != 0;
            let mut places = vec![head];
            if before_first != head && !nested {
                places.push(before_first);
            }
            for place in places {
                let kinds: &[&str] = if *value <= 0xFFFF { &["u16", "s32"] } else { &["s32"] };
                for kind in kinds {
                    let mut edits: Vec<Edit> = vec![
                        (part.opening + 1, part.opening + 1, chars(&format!("\n    {kind} {local};"))),
                        (base + place, base + place, fence.clone()),
                    ];
                    edits.extend(replaced.iter().cloned());
                    result.push((chars(FAMILY), edit(source, &edits)));
                }
            }
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_constant_fence_local.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&chars(src), &chars("f"), &[]).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn never_sets_the_local_in_one_arm_for_stores_in_the_other() {
        let src = "void f(s32 n) {\n    while (n) {\n        if (n > 4) {\n            a = 0x800;\n            k();\n        } else {\n            b = 0x800;\n        }\n        n--;\n    }\n}\n";
        let k = kids(src);
        assert!(!k.is_empty(), "{k:#?}");
        for t in &k {
            // the set comes before the `if`, never inside its first arm
            let set = t.find("do { size = 0x800; } while (0);").unwrap();
            assert!(set < t.find("if (n > 4)").unwrap(), "{t}");
        }
    }
}
