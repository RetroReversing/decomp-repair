//! stack_argument_value.py: a fifth (and later) argument m2c left in an `spNN` local: passed in the call, with the
//! callee's prototype widened.
use super::csource::{blank, rfind_char, splitlines, strip};
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, rstrip, slice, span};
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "stack_argument_value";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `int(text, 0)` on the spellings `_STORE` captures (`0x..` or digits): `None` where Python raises (leading zeros).
fn int0(t: &[char]) -> Option<i128> {
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.iter().all(|&c| c == '0') {
        return Some(0);
    }
    if t[0] == '0' {
        return None;
    }
    py_int(t, 10)
}

/// `stored_offsets(asm)`: for each callee (first-seen order) the stack offsets each of its calls stores. `None`:
/// the Python raises (an offset such as `010`).
pub fn stored_offsets(asm: &[char]) -> Option<Vec<(Text, Vec<BTreeSet<i128>>)>> {
    let lines: Vec<&[char]> = splitlines(asm).into_iter().filter(|l| !strip(l).is_empty() && rstrip(l).last() != Some(&':')).collect();
    let call_re = re(&format!(r"\bjal\s+({IDENT})"));
    let branch = re(r"\b(?:jalr?|jr|j|b[a-z0-9]*)\s");
    let store = re(r"\b(?:sw|swc1)\s+\$\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)");
    let mut found: Vec<(Text, Vec<BTreeSet<i128>>)> = vec![];
    for (index, line) in lines.iter().enumerate() {
        let Some(call) = call_re.search(line, 0) else { continue };
        let mut block: Vec<&[char]> = lines.get(index + 1).into_iter().copied().collect();
        for earlier in lines[..index].iter().rev() {
            if branch.search(earlier, 0).is_some() {
                break;
            }
            block.push(earlier);
        }
        let mut offsets = BTreeSet::new();
        for b in block {
            if let Some(hit) = store.search(b, 0) {
                offsets.insert(int0(group(b, &hit, 1))?);
            }
        }
        let callee = group(line, &call, 1).to_vec();
        match found.iter_mut().find(|f| f.0 == callee) {
            Some(f) => f.1.push(offsets),
            None => found.push((callee, vec![offsets])),
        }
    }
    Some(found)
}

fn closing(clean: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    for at in opening..clean.len() {
        depth += "([{".contains(clean[at]) as i64 - ")]}".contains(clean[at]) as i64;
        if depth == 0 {
            return Some(at);
        }
    }
    None
}

/// `variants(source, name, asm)`. `None`: the Python raises (see `stored_offsets`).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let part = view(source, name);
    let Some(part) = part else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let base = part.opening;
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut used: Vec<(Text, usize)> = vec![];
    let mut widened: Vec<(Text, (usize, Vec<Text>))> = vec![];
    let mut consumed: BTreeSet<(usize, usize)> = BTreeSet::new();
    let literal = re(r"-?(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?(?:[eE][-+]?\d+)?)[fFuUlL]*\Z");
    for (callee, calls) in stored_offsets(asm)? {
        let call_re = re(&format!(r"(?<![\w.>]){}\s*\(", st(&callee)));
        for call in call_re.find_all(body) {
            let opening = base + call[1].unwrap() - 1;
            let Some(close_at) = closing(clean, opening) else { continue };
            let text = slice(source, opening + 1, close_at);
            let arguments: Vec<Text> = split_args(slice(clean, opening + 1, close_at)).into_iter().map(|(a, b)| strip(slice(text, a, b)).to_vec()).collect();
            let count = arguments.len();
            if count < 4 {
                continue;
            }
            let block = (rfind_char(clean, '{', opening).max(rfind_char(clean, '}', opening)) + 1) as usize;
            let mut values: Vec<(Text, Text, usize, usize)> = vec![];
            let mut at = count;
            loop {
                let local = cs(&format!("sp{:X}", at * 4));
                if !calls.iter().any(|o| o.contains(&((at * 4) as i128))) {
                    break;
                }
                let assigned = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;]+);[ \t]*\n?", st(&local))).find_all(slice(clean, block, opening));
                let Some(last) = assigned.last() else { break };
                let (mut start, stop) = (block + last[0].unwrap(), block + last[1].unwrap());
                let (v0, v1) = span(last, 1);
                let value = strip(slice(source, block + v0, block + v1)).to_vec();
                let line = (rfind_char(clean, '\n', start) + 1) as usize;
                if strip(slice(clean, line, start)).is_empty() {
                    start = line;
                }
                values.push((local, value, start, stop));
                at += 1;
            }
            if values.is_empty() {
                continue;
            }
            let mut added: Text = vec![];
            for (_, value, _, _) in &values {
                added.extend(cs(", "));
                added.extend_from_slice(value);
            }
            let mut replaced = arguments.clone();
            for (local, value, start, stop) in &values {
                if !consumed.insert((*start, *stop)) {
                    return Some(vec![]);
                }
                edits.push((*start, *stop, vec![]));
                let slot = match used.iter().position(|u| u.0 == *local) {
                    Some(p) => p,
                    None => {
                        used.push((local.clone(), 0));
                        used.len() - 1
                    }
                };
                used[slot].1 += 1;
                for (index, argument) in arguments.iter().enumerate() {
                    if argument == local && literal.match_at(value, 0).is_some() {
                        replaced[index] = value.clone();
                        used[slot].1 += 1;
                    }
                }
            }
            if replaced != arguments {
                let mut t = replaced.join(&cs(", ")[..]);
                t.extend(added);
                edits.push((opening + 1, close_at, t));
            } else {
                edits.push((close_at, close_at, added));
            }
            if !widened.iter().any(|w| w.0 == callee) {
                widened.push((callee.clone(), (count, values.iter().map(|v| v.0.clone()).collect())));
            }
        }
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    let mut types: BTreeMap<Text, Text> = BTreeMap::new();
    for (local, times) in &used {
        let l = st(local);
        let declared = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*)[ \t]+{l}[ \t]*;[ \t]*\n")).search(body, 0);
        let Some(declared) = declared else { return Some(vec![]) };
        if re(&format!(r"(?<![\w.>]){l}\b")).find_all(body).len() != times + 1 {
            return Some(vec![]);
        }
        types.insert(local.clone(), group(body, &declared, 1).to_vec());
        edits.push((base + declared[0].unwrap(), base + declared[1].unwrap(), vec![]));
    }
    for (callee, (count, locals)) in &widened {
        let proto = re_m(&format!(
            r"^[ \t]*(?:extern[ \t]+)?[A-Za-z_][\w \t*]*?\b{}[ \t]*\(([^()]*)\)[ \t]*;",
            st(callee)
        ));
        for prototype in finditer(&proto, clean, 0, part.opening) {
            if split_args(group(clean, &prototype, 1)).len() == *count {
                let at = prototype[3].unwrap();
                let mut t: Text = vec![];
                for local in locals {
                    t.extend(cs(", "));
                    t.extend_from_slice(&types[local]);
                }
                edits.push((at, at, t));
            }
        }
    }
    Some(vec![(FAMILY.to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_argument_value.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        "stack_argument_value.stored_offsets" => Some(match stored_offsets(&text(a[0])) {
            None => "ni".into(),
            Some(v) => list(&v, |(c, runs)| {
                format!("[{},{}]", s(c), list(runs, |set| format!("[{}]", set.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","))))
            }),
        }),
        _ => None,
    }
}
