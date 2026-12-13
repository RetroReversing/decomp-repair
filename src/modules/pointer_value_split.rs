//! pointer_value_split.py: split a stable pointer value before a later member store. Complete for every argument.
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, splitlines_keep};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::local_weight_ladder::declaration;
use super::pattern_repairs::{group, re, re_m, rstrip, slice};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "pointer_value_split";
const LIMIT: usize = 48;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `pattern` with `@I` replaced by IDENT, `@E` by `escaped`, `@W` by the parenthesised-name group.
fn pat(pattern: &str, escaped: &str) -> String {
    let wrapped = format!(r"(?:\(\s*)*{escaped}\b(?:\s*\))*");
    pattern.replace("@W", &wrapped).replace("@E", escaped).replace("@I", IDENT)
}

fn joined(source: &[char], header: &[char]) -> Text {
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    both
}

/// `local_read_fence._pointers(source, name)`: plain pointer locals and their declared types.
fn pointers(source: &[char], name: &[char]) -> BTreeMap<Text, Text> {
    let mut found = BTreeMap::new();
    let Some(part) = view(source, name) else { return found };
    for text in slice(&part.clean, part.opening + 1, part.end).split(|&c| c == '\n') {
        if let Some(m) = declaration(text) {
            let has_init = m[10].is_some() && !group(text, &m, 5).is_empty();
            let gap = group(text, &m, 3);
            if gap.contains(&'*') && !has_init {
                let stars = gap.iter().filter(|&&c| c == '*').count();
                found.insert(group(text, &m, 4).to_vec(), cs(&format!("{} {}", st(group(text, &m, 2)), "*".repeat(stars))));
            }
        }
    }
    found
}

/// `_declarations(part, name)`: `(end of the declaration line, indent)`.
fn declarations(part: &View, name: &[char]) -> Vec<(usize, Text)> {
    let mut found = vec![];
    let mut offset = part.opening + 1;
    for line in splitlines_keep(slice(&part.clean, part.opening + 1, part.end)) {
        let mut e = line.len();
        while e > 0 && (line[e - 1] == '\r' || line[e - 1] == '\n') {
            e -= 1;
        }
        let bare = &line[..e];
        if let Some(m) = declaration(bare) {
            if group(bare, &m, 4) == name {
                found.push((offset + bare.len(), group(bare, &m, 1).to_vec()));
            }
        }
        offset += line.len();
    }
    found
}

/// `variants(source, name, header='', flags=())`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let both = joined(source, header);
    if re_m(r"^\s*#\s*include\b").search(&both, 0).is_some() {
        return vec![];
    }
    for flag in flags {
        let f = st(flag);
        if ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "-std=c++", "-std=gnu++"].iter().any(|p| f.starts_with(p)) || f == "c++" || f == "c++-header" {
            return vec![];
        }
    }
    if re(r#"\b(?:class|namespace|template|auto|operator|decltype|constexpr|new|delete|this|using)\b|extern\s*"C""#).search(&both, 0).is_some()
        || re(&pat(r"(?<![\w.>])@I\s*\**\s*&\s*@I\b", "")).search(&blank(&both), 0).is_some()
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:goto|asm|__asm|__asm__|setjmp|longjmp|__builtin_setjmp|__builtin_longjmp)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut macros: BTreeSet<Text> = BTreeSet::new();
    for m in re_m(&pat(r"^\s*#\s*define\s+(@I)\b", "")).find_all(&both) {
        macros.insert(group(&both, &m, 1).to_vec());
    }
    for m in re(IDENT).find_all(part.body()) {
        if macros.contains(group(part.body(), &m, 0)) {
            return vec![];
        }
    }
    if re(&pat(r"\b(?:void|char|short|int|long|float|double|s32|u32)\s+\**\s*@I\s*\([^;{}]*\)\s*\{", "")).search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut result: Vec<(String, Text)> = vec![];
    let mut with_brace = vec!['{'];
    with_brace.extend_from_slice(part.body());
    let group_re = re(&pat(r"(?<=[;{}])\s*(?:(?:struct|union|enum)\s+)?@I(?:\s+@I)*\s+[^;{}]*,[^;{}]*;", ""));
    for (local, declared) in pointers(source, name) {
        if local.starts_with(&['_', '_']) {
            continue;
        }
        let escaped = st(&escape(&local));
        let alias = cs(&format!("__split_{}", st(&local)));
        let call_alias = cs(&format!("{}_call", st(&alias)));
        if macros.contains(&local) || macros.contains(&alias) {
            continue;
        }
        let alias_re = format!(r"\b(?:{}|{})\b", st(&escape(&alias)), st(&escape(&call_alias)));
        if re(&alias_re).search(&blank(&both), 0).is_some() {
            continue;
        }
        let decls = declarations(&part, &local);
        let mention = re(&pat(r"(?<![\w.>])@E\b", &escaped));
        if group_re.find_all(&with_brace).iter().any(|g| mention.search(group(&with_brace, g, 0), 0).is_some()) {
            continue;
        }
        let body = part.body();
        if decls.len() != 1
            || re(&pat(r"(?&)\s*(?:\(\s*)*@E\b", &escaped)).search(body, 0).is_some()
            || re(&pat(r"\b(?:struct|union|enum)\s+@I\s*\*+\s*@E\b", &escaped)).search(body, 0).is_some()
        {
            continue;
        }
        let writes = re(&pat(r"(?<![\w.>])@W\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", &escaped)).find_all(body);
        if writes.len() != 1
            || re(&pat(r"(?:\+\+|--)\s*@W|(?<![\w.>])@W\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)", &escaped)).search(body, 0).is_some()
        {
            continue;
        }
        let field = r"(?&)\s*@I(?:\s*(?:->|\.)\s*@I)+";
        let assignment = pat(&format!(r"@E\s*=\s*{field}\s*;"), &escaped);
        let region = slice(clean, part.opening, part.end);
        let scoped = re(&format!(r"\bdo\s*\{{\s*{assignment}\s*\}}\s*while\s*\(\s*0\s*\)\s*;")).search(region, 0);
        let plain = if scoped.is_none() { re(&assignment).search(region, 0) } else { None };
        let Some(init) = scoped.or(plain) else { continue };
        let (begin, capture) = (part.opening + init[0].unwrap(), part.opening + init[1].unwrap());
        match rstrip(slice(clean, part.opening, begin)).last() {
            Some('{') | Some('}') | Some(';') => {}
            _ => continue,
        }
        let lhs = r"@I(?:\s*(?:->|\.)\s*@I)+";
        let tail = slice(clean, capture, part.end);
        let store_re = re(&pat(&format!(r"(?<![\w.>]){lhs}\s*=\s*(@E)\s*;"), &escaped));
        for store in store_re.find_all(tail) {
            let read = capture + store[2].unwrap();
            let between = slice(clean, capture, read);
            if block_path(&part, begin) != block_path(&part, capture + store[0].unwrap()) {
                continue;
            }
            if re(r"\bcase\b|\bdefault\s*:").search(between, 0).is_some() {
                continue;
            }
            let (declaration_at, indent) = &decls[0];
            let indent = st(indent);
            for depth in 0..3usize {
                let copy = format!("{}{} = {};{}", "do { ".repeat(depth), st(&alias), st(&local), " } while (0);".repeat(depth));
                let text = edit(
                    source,
                    &[
                        (*declaration_at, *declaration_at, cs(&format!("\n{indent}{}{};", st(&declared), st(&alias)))),
                        (capture, capture, cs(&format!(" {copy}"))),
                        (read, read + local.len(), alias.clone()),
                    ],
                );
                result.push((FAMILY.to_string(), text));
                if result.len() >= LIMIT {
                    return result;
                }
            }
            let mut calls: Vec<(Text, Vec<usize>)> = vec![];
            let call_re = re(&pat(r"(?<![\w.>])(@I)\s*\(\s*(@E)\s*(?=,|\))", &escaped));
            let prefix = block_path(&part, begin);
            for call in call_re.find_all(between) {
                let callee = group(between, &call, 1).to_vec();
                let cn = st(&callee);
                if ["if", "while", "for", "switch", "sizeof", "return"].contains(&cn.as_str()) || cn.starts_with("__builtin_") {
                    continue;
                }
                let position = capture + call[4].unwrap();
                let path = block_path(&part, capture + call[0].unwrap());
                if path.len() >= prefix.len() && path[..prefix.len()] == prefix[..] {
                    match calls.iter_mut().find(|(c, _)| *c == callee) {
                        Some((_, v)) => v.push(position),
                        None => calls.push((callee, vec![position])),
                    }
                }
            }
            for (_, positions) in &calls {
                for depth in 0..3usize {
                    let copies = format!(
                        "{} = {}; {}{} = {};{}",
                        st(&call_alias), st(&local), "do { ".repeat(depth), st(&alias), st(&local), " } while (0);".repeat(depth)
                    );
                    let declarations_text = format!("\n{indent}{}{};\n{indent}{}{};", st(&declared), st(&call_alias), st(&declared), st(&alias));
                    let mut changes = vec![
                        (*declaration_at, *declaration_at, cs(&declarations_text)),
                        (capture, capture, cs(&format!(" {copies}"))),
                        (read, read + local.len(), alias.clone()),
                    ];
                    for &pos in positions {
                        changes.push((pos, pos + local.len(), call_alias.clone()));
                    }
                    result.push((FAMILY.to_string(), edit(source, &changes)));
                    if result.len() >= LIMIT {
                        return result;
                    }
                }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_value_split.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let flags: Vec<Text> = if a.len() > 3 { items(a[3]).iter().map(|x| text(x)).collect() } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header, &flags);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
