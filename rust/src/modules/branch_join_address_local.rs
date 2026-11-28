//! branch_join_address_local.py: a stack buffer's address that the target holds in a saved register across a branch, as a
//! pointer local set before the `if`. `None` from `variants`: Python raises (`int(found, 0)` of a decimal with a leading zero,
//! or a slot beyond 128 bits); the caller keeps the Python.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, re, re_m, rstrip, slice, span, group};
use super::wave3_m_util::{finditer, int0, strip};

const FAMILY: &str = "branch_join_address_local";
const LOCAL: &str = "__repair_held_address";
const LIMIT: usize = 4;

/// `_opening(clean, closing, pair)`: the index of the bracket that `clean[closing]` closes, or `None` (-1).
fn opening_of(clean: &[char], closing: usize, pair: (char, char)) -> Option<usize> {
    let mut depth = 0i64;
    for at in (0..=closing.min(clean.len().saturating_sub(1))).rev() {
        if clean[at] == pair.1 {
            depth += 1;
        } else if clean[at] == pair.0 {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

/// `_if_before(clean, at)`: the start of the `if` (with its `else`, if any) that ends right before `at`, when it holds a call.
fn if_before(clean: &[char], at: usize) -> Option<usize> {
    let end = rstrip(slice(clean, 0, at)).len();
    let mut last = end as isize - 1;
    let if_rx = re(r"\bif[ \t]*$");
    let call_rx = re(r"\b([A-Za-z_]\w*)[ \t]*\(");
    for _ in 0..8 {
        if last < 0 || clean[last as usize] != '}' {
            return None;
        }
        let brace = opening_of(clean, last as usize, ('{', '}'));
        let head: &[char] = match brace {
            Some(b) => rstrip(&clean[..b]),
            None => &[],
        };
        if head.ends_with(&['e', 'l', 's', 'e']) {
            last = rstrip(&head[..head.len() - 4]).len() as isize - 1;
            continue;
        }
        if head.last() != Some(&')') {
            return None;
        }
        let paren = opening_of(clean, head.len() - 1, ('(', ')'));
        let found = paren.and_then(|p| if_rx.search(&clean[..p], 0))?;
        let fstart = found[0].unwrap();
        let before = rstrip(&clean[..fstart]);
        if before.ends_with(&['e', 'l', 's', 'e']) {
            last = rstrip(&before[..before.len() - 4]).len() as isize - 1;
            continue;
        }
        let inside = slice(clean, paren.unwrap(), end);
        let rest = if inside.is_empty() { inside } else { &inside[1..] };
        let calls = call_rx
            .find_all(rest)
            .into_iter()
            .any(|m| !["if", "while", "for", "switch", "sizeof"].contains(&group(rest, &m, 1).iter().collect::<String>().as_str()));
        return if calls && close(clean, brace?, '{', '}').is_some_and(|c| c != 0) { Some(fstart) } else { None };
    }
    None
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let held_rx = re(r"\baddiu\s+\$(?:s[0-7]|fp)\s*,\s*\$sp\s*,\s*(0x[0-9A-Fa-f]+|\d+)");
    let mut held: Vec<u128> = vec![];
    for m in held_rx.find_all(asm) {
        held.push(int0(group(asm, &m, 1))
            .ok()
            .flatten()?);
    }
    let part = if held.is_empty() { None } else { view(source, name) };
    let Some(part) = part else { return Some(vec![]) };
    let local: Vec<char> = LOCAL.chars().collect();
    if part.clean.windows(local.len()).any(|w| w == &local[..]) {
        return Some(vec![]);
    }
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let call_rx = re_m(
        r"^(?P<indent>[ \t]*)(?:[A-Za-z_]\w*[ \t]*=[ \t]*)?(?!(?:if|while|for|switch|return|sizeof)\b)[A-Za-z_]\w*[ \t]*\([^;{}\n]*\)[ \t]*;",
    );
    let addr_rx = re(r"(?<=[(,])(?P<space>[ \t]*)&[ \t]*sp(?P<slot>[0-9A-F]+)\b(?=[ \t]*[,)])");
    let (g_space, g_slot) = (addr_rx.names["space"], addr_rx.names["slot"]);
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for call in finditer(&call_rx, clean, opening, end) {
        let (c0, c1) = span(&call, 0);
        for address in finditer(&addr_rx, clean, c0, c1) {
            let slot_text = group(clean, &address, g_slot);
            let slot_s: String = slot_text.iter().collect();
            let slot = u128::from_str_radix(&slot_s, 16).ok()?;
            if !held.contains(&slot) {
                continue;
            }
            let Some(start) = if_before(clean, c0) else { continue };
            if start <= opening {
                continue;
            }
            let line = clean[..start].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
            let indent = &clean[line..start];
            if !strip(indent).is_empty() {
                continue;
            }
            let (a0, a1) = span(&address, 0);
            let mut ins1: Vec<char> = format!("\n    void *{LOCAL};").chars().collect();
            let _ = &mut ins1;
            let mut ins2: Vec<char> = format!("{LOCAL} = &sp").chars().collect();
            ins2.extend_from_slice(slot_text);
            ins2.extend(";\n".chars());
            ins2.extend_from_slice(indent);
            let mut ins3: Vec<char> = group(clean, &address, g_space).to_vec();
            ins3.extend(LOCAL.chars());
            let text = edit(source, &[(opening + 1, opening + 1, ins1), (start, start, ins2), (a0, a1, ins3)]);
            out.push((FAMILY.to_string(), text));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let asm = if a.len() < 3 || a[2] == "none" { vec![] } else { text(a[2]) };
    match name {
        "branch_join_address_local.variants" => Some(match variants(&text(a[0]), &text(a[1]), &asm) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
