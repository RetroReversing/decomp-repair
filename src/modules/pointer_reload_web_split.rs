//! Split a pointer local that is reloaded several times in one block into one local per load.
use super::arm_flow_kit::units;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, Edit};
use super::{cs, escape};
use crate::scan::{py_isalnum, py_isspace};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "pointer_reload_web_split";
const LOCAL_FAMILY: &str = "pointer_reload_web_split_local";
const LIMIT: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn mentions(local: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}\b", esc(local)))
}

type Block = (usize, usize, Vec<usize>);

fn blocks(clean: &[char], part: &View) -> Vec<Block> {
    let (mut found, mut stack): (Vec<Block>, Vec<usize>) = (vec![], vec![]);
    for index in part.opening..part.end.min(clean.len()) {
        match clean[index] {
            '{' => stack.push(index),
            '}' if !stack.is_empty() => {
                let opening = stack.pop().unwrap();
                found.push((opening, index, stack.clone()));
            }
            _ => {}
        }
    }
    found
}

fn is_word(c: char) -> bool {
    py_isalnum(c) || c == '_'
}

fn ends_word(head: &[char], w: &str) -> bool {
    let w = cs(w);
    head.len() >= w.len() && head[head.len() - w.len()..] == w[..] && (head.len() == w.len() || !is_word(head[head.len() - w.len() - 1]))
}

fn in_loop(clean: &[char], enclosing: &[usize]) -> bool {
    for &opening in enclosing {
        let mut position = opening;
        loop {
            let head = rstrip(&clean[..position]);
            if ends_word(head, "do") {
                return true;
            }
            if ends_word(head, "else") {
                position = head.len() - 4;
                continue;
            }
            if head.last() != Some(&')') {
                break;
            }
            let mut depth = 0i64;
            let mut index = 0usize;
            for i in (0..head.len()).rev() {
                index = i;
                depth += (head[i] == ')') as i64 - (head[i] == '(') as i64;
                if depth == 0 {
                    break;
                }
            }
            let before = rstrip(&head[..index]);
            let mut s = before.len();
            while s > 0 && is_word(before[s - 1]) {
                s -= 1;
            }
            if s == before.len() {
                break;
            }
            let keyword = &before[s..];
            if ["while", "for", "switch"].iter().any(|k| cs(k) == keyword) {
                return true;
            }
            if keyword == &cs("if")[..] {
                position = s;
                continue;
            }
            break;
        }
    }
    false
}

struct Decl {
    indent: Text,
    kind: Text,
    stars: Text,
    end: usize,
}

type Plan = (Text, usize, Vec<(usize, usize)>);

fn plans(part: &View) -> (Vec<Plan>, Vec<(Text, Decl)>) {
    let clean = &part.clean;
    let signature = &clean[..part.opening];
    let from = signature.iter().rposition(|&c| c == '(').map_or(0, |i| i + 1);
    let mut tail = signature[from..].to_vec();
    tail.push(')');
    let params: Vec<Text> = re(&format!(r"({IDENT})\s*(?:,|\))")).find_all(&tail).iter().map(|m| group(&tail, m, 1).to_vec()).collect();
    let mut declarations: Vec<(Text, Decl)> = vec![];
    let decl_re = re_m(&format!(r"^([ \t]*)((?:struct\s+|union\s+|unsigned\s+|signed\s+)?{IDENT})([ \t]*\*+[ \t]*)({IDENT})[ \t]*;[ \t]*\n"));
    for hit in finditer(&decl_re, clean, part.opening + 1, part.end) {
        let local = group(clean, &hit, 4).to_vec();
        if params.contains(&local) || declarations.iter().any(|(n, _)| *n == local) {
            continue;
        }
        if re(&format!(r"(?&)\s*{}\b", esc(&local))).search(slice(clean, part.opening, part.end), 0).is_some() {
            continue;
        }
        declarations.push((
            local,
            Decl { indent: group(clean, &hit, 1).to_vec(), kind: group(clean, &hit, 2).to_vec(), stars: group(clean, &hit, 3).to_vec(), end: hit[1].unwrap() },
        ));
    }
    if declarations.is_empty() {
        return (vec![], declarations);
    }
    let blocks = blocks(clean, part);
    let unordered = re_m(r"\b(?:goto|switch|case|default|for|while|do|asm|__asm__|setjmp|longjmp)\b|^[ \t]*\w+\s*:(?!:)");
    let mut out: Vec<Plan> = vec![];
    for (opening, closing, enclosing) in &blocks {
        let mut chain = enclosing.clone();
        chain.push(*opening);
        if in_loop(clean, &chain) {
            continue;
        }
        let Some(statements) = units(clean, opening + 1, *closing) else {
            continue;
        };
        for (di, (local, decl)) in declarations.iter().enumerate() {
            let name = esc(local);
            let direct = re(&format!(r"^{name}\s*=(?!=)([^;{{}}]*);$"));
            let pattern = re(&format!(r"(?<![\w.>]){name}\s*=(?!=)([^;{{}}]*);"));
            let uses = mentions(local);
            // Each renamed web starts with an unconditional assignment to the pointer itself.
            // Stores through the pointer and assignments inside a larger statement do not define it.
            let sets: Vec<(usize, usize)> = statements
                .iter()
                .copied()
                .filter(|&(start, stop)| {
                    let statement = slice(clean, start, stop);
                    direct.match_at(statement, 0).is_some_and(|m| {
                        uses.search(group(statement, &m, 1), 0).is_none()
                    })
                })
                .collect();
            if sets.is_empty() {
                continue;
            }
            if unordered.search(slice(clean, sets[0].0, *closing), 0).is_some() {
                continue;
            }
            if mentions(local).search(slice(clean, *closing, part.end), 0).is_some() {
                continue;
            }
            let before = mentions(local).search(slice(clean, decl.end, sets[0].0), 0).is_some();
            let nested = blocks.iter().any(|(o, c, enc)| {
                (enc.contains(opening) || (*o > *opening && *c < *closing && enc.last() == Some(opening)))
                    && pattern.search(slice(clean, o + 1, *c), 0).is_some()
            });
            if nested {
                continue;
            }
            if sets.len() < 2 && !before {
                continue;
            }
            let mut bounds: Vec<usize> = sets.iter().map(|s| s.0).collect();
            bounds.push(*closing);
            let mut pieces = vec![];
            for (k, (start, _)) in sets.iter().enumerate() {
                if k == 0 && !before {
                    continue;
                }
                pieces.push((*start, bounds[k + 1]));
            }
            out.push((local.clone(), di, pieces));
        }
    }
    let region = slice(clean, part.opening, part.end);
    if re(r"\bgoto\b").search(region, 0).is_some() {
        let labels: Vec<usize> = re_m(r"(?:^|[;{}])\s*([A-Za-z_]\w*)\s*:(?!:)")
            .find_all(region)
            .iter()
            .filter(|m| group(region, m, 1) != &cs("default")[..])
            .map(|m| m[0].unwrap())
            .collect();
        if let Some(min) = labels.iter().min() {
            let first_label = part.opening + min;
            out.retain(|p| p.2.iter().all(|piece| piece.1 <= first_label));
        }
    }
    (out, declarations)
}

fn apply(source: &[char], part: &View, declarations: &[(Text, Decl)], chosen: &[&Plan]) -> Text {
    let clean = &part.clean;
    let mut edits: Vec<Edit> = vec![];
    let mut taken: BTreeSet<Text> = BTreeSet::new();
    for (local, di, pieces) in chosen {
        let decl = &declarations[*di].1;
        let mut names: Vec<Text> = vec![];
        for (number, &(start, stop)) in pieces.iter().enumerate() {
            let mut fresh = local.clone();
            fresh.extend(cs(&format!("_b{}", number + 1)));
            while re(&format!(r"\b{}\b", esc(&fresh))).search(clean, 0).is_some() || taken.contains(&fresh) {
                fresh.push('_');
            }
            taken.insert(fresh.clone());
            names.push(fresh.clone());
            for m in mentions(local).find_all(slice(clean, start, stop)) {
                edits.push((start + m[0].unwrap(), start + m[1].unwrap(), fresh.clone()));
            }
        }
        let mut text = vec![];
        for n in &names {
            text.extend(&decl.indent);
            text.extend(&decl.kind);
            text.extend(&decl.stars);
            text.extend(n);
            text.extend(cs(";\n"));
        }
        edits.push((decl.end, decl.end, text));
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (all, declarations) = plans(&part);
    let all: Vec<Plan> = all.into_iter().filter(|p| !p.2.is_empty()).collect();
    if all.is_empty() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    if all.len() > 1 {
        let refs: Vec<&Plan> = all.iter().collect();
        out.push((FAMILY.to_string(), apply(source, &part, &declarations, &refs)));
    }
    for plan in all.iter().take(LIMIT) {
        out.push((if all.len() > 1 { LOCAL_FAMILY } else { FAMILY }.to_string(), apply(source, &part, &declarations, &[plan])));
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for o in out {
        if !uniq.contains(&o) {
            uniq.push(o);
        }
    }
    uniq.truncate(LIMIT);
    let _ = py_isspace;
    uniq
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_reload_web_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposals(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"))
            .into_iter()
            .map(|(_, source)| source.into_iter().collect())
            .collect()
    }

    #[test]
    fn a_store_through_the_pointer_does_not_start_a_new_web() {
        let input = r#"
extern void *cursor;
void f(void *next) {
    void **slot;
    void *previous;
    slot = &cursor;
    previous = *slot;
    {
        use(previous);
    }
    *slot = next;
}
"#;
        assert!(proposals(input).is_empty());
    }

    #[test]
    fn a_conditional_or_embedded_reload_does_not_start_a_new_web() {
        for reload in [
            "if (flag) slot = second;",
            "flag && (slot = second);",
            "consume(slot = second);",
        ] {
            let input = format!(
                "void f(void **first, void **second, int flag) {{\n    void **slot;\n    slot = first;\n    consume(*slot);\n    {reload}\n    consume(*slot);\n}}"
            );
            assert!(proposals(&input).is_empty(), "{reload}");
        }
    }

    #[test]
    fn a_direct_reload_seeds_its_new_pointer_before_indirect_uses() {
        let input = r#"
void f(void **first, void **second, void *value) {
    void **slot;
    slot = first;
    consume(*slot);
    slot = second;
    *slot = value;
    consume(*slot);
}
"#;
        let [child] = proposals(input).try_into().unwrap();
        let child: String = child;
        assert!(child.contains("slot = first;\n    consume(*slot);"));
        assert!(child.contains("slot_b1 = second;\n    *slot_b1 = value;\n    consume(*slot_b1);"));
        assert_eq!(child.matches("void **slot_b").count(), 1);
    }
}
