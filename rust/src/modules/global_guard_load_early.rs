//! global_guard_load_early.py: a global an `if` tests, read into a local above the global stores in front of the test.
//! Returns `None` (`"ni"`) when:
//! - `view(source, name)` is `Some(_)` and `header` is `None` (`"none"` on the wire), where Python raises `TypeError`
//!   on `header + '\n' + source` (when `view` is `None`, Python returns `[]` before touching `header`);
//! - all `staged_global0..99` names already occur in `body` (`StopIteration` in Python).
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, rstrip};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "global_guard_load_early";
const LIMIT: usize = 12;
const CONSTANT: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*|NULL";
const TYPE_WORD: &str = r"(?:unsigned|signed|char|short|int|long|[su](?:8|16|32)|[A-Z]\w*)";

fn global_type(text: &[char], name: &[char]) -> Option<Text> {
    let n: String = escape(name).into_iter().collect();
    let found = re(&format!(
        r"\bextern\s+((?:{TYPE_WORD}\s+)*{TYPE_WORD})(\s*\**)\s*\b{n}\s*;"
    ))
    .search(text, 0)?;
    let mut out = group(text, &found, 1).to_vec();
    let ptrs = strip(group(text, &found, 2));
    if !ptrs.is_empty() {
        out.push(' ');
        out.extend_from_slice(ptrs);
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: Option<&[char]>) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let header = header?;
    let mut declarations = Vec::with_capacity(header.len() + 1 + source.len());
    declarations.extend_from_slice(header);
    declarations.push('\n');
    declarations.extend_from_slice(source);
    let body = &part.clean[part.opening..part.end];
    let local_str = (0..100).find_map(|n| {
        let cand = format!("staged_global{n}");
        re(&format!(r"\b{cand}\b")).search(body, 0).is_none().then_some(cand)
    })?;
    let local = cs(&local_str);
    let if_re = re_m(r"^[ \t]*if\s*\(");
    let test_re = re(&format!(
        r"\s*(?:!\s*)?(?P<name>{IDENT})\s*(?:(?:==|!=|<=|>=|<|>)\s*(?:{CONSTANT})\s*)?(?=\)\s*$|&&|\|\|)"
    ));
    let store_full_re = re(&format!(
        r"(?:(?P<indent>[ \t]*)(?P<target>{IDENT})\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)(?P<value>[^;{{}}()?]*);[ \t]*)\Z"
    ));
    let mut found = Vec::new();
    for test in finditer(&if_re, &part.clean, part.opening, part.end) {
        let paren = test[1].unwrap() - 1;
        let Some(stop) = close_paren(&part.clean, paren) else { continue };
        let mut cond_plus = part.clean[paren + 1..stop - 1].to_vec();
        cond_plus.push(')');
        let Some(head) = test_re.match_at(&cond_plus, 0) else { continue };
        let tested = gn(&cond_plus, &head, &test_re, "name");
        let Some(kind) = global_type(&declarations, &tested) else { continue };
        let mut stores: Vec<(usize, Text)> = Vec::new();
        let mut end = test[0].unwrap();
        loop {
            let start = (rfind_char(&part.clean, '\n', end.saturating_sub(1)) + 1) as usize;
            let mut line = &part.clean[start..end];
            while line.last() == Some(&'\n') {
                line = &line[..line.len() - 1];
            }
            let Some(store) = store_full_re.match_at(line, 0) else { break };
            if gn(line, &store, &store_full_re, "target") == tested {
                break;
            }
            let before = rstrip(&part.clean[..start]);
            if !matches!(before.last(), Some(';' | '{' | '}')) {
                break;
            }
            stores.push((start, gn(line, &store, &store_full_re, "indent")));
            end = start;
        }
        if stores.is_empty() {
            continue;
        }
        let (hs, he) = gspan(&head, &test_re, "name").unwrap();
        let (low, high) = (paren + 1 + hs, paren + 1 + he);
        let mut unique_stores = vec![stores.last().unwrap().clone()];
        if stores[0] != *stores.last().unwrap() {
            unique_stores.push(stores[0].clone());
        }
        for (start, indent) in unique_stores {
            let mut changed = Vec::new();
            changed.extend_from_slice(&source[..start]);
            changed.extend_from_slice(&indent);
            changed.extend_from_slice(&local);
            changed.extend_from_slice(&cs(" = "));
            changed.extend_from_slice(&tested);
            changed.extend_from_slice(&cs(";\n"));
            changed.extend_from_slice(&source[start..low]);
            changed.extend_from_slice(&local);
            changed.extend_from_slice(&source[high..]);
            let mut final_text = Vec::new();
            final_text.extend_from_slice(&changed[..part.opening + 1]);
            final_text.extend_from_slice(&cs("\n    "));
            final_text.extend_from_slice(&kind);
            final_text.push(' ');
            final_text.extend_from_slice(&local);
            final_text.push(';');
            final_text.extend_from_slice(&changed[part.opening + 1..]);
            found.push((FAMILY.to_string(), final_text));
        }
        if found.len() >= LIMIT {
            break;
        }
    }
    found.truncate(LIMIT);
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_guard_load_early.variants" => {
            let header = if a.len() <= 2 {
                Some(vec![])
            } else if a[2] == "none" {
                None
            } else {
                Some(text(a[2]))
            };
            Some(match variants(&text(a[0]), &text(a[1]), header.as_deref()) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
