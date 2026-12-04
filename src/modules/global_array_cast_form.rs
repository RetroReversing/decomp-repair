//! global_array_cast_form.py: a small-data global the target splits, declared as a byte array and read through a cast.
//! Complete (a non-ASCII flag string is handed back).
use super::csource::blank;
use super::extern_size_widen::{size_of, threshold};
use super::int_global_array_read::{asm_address_taken, code_lines, early_address};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
/// `FAMILY`.
pub const FAMILY: &str = "global_array_cast_form";
const MAX_GLOBALS: usize = 4;
const MAX_CHILDREN: usize = 8;
const TYPE: &str = r"(?:[su](?:8|16|32)|(?:unsigned|signed)\s+(?:char|short|int|long)|unsigned|signed|char|short|int|long)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn ends(t: &[char], suffix: &str) -> bool {
    t.ends_with(&cs(suffix))
}

/// `split_high(symbol, asm)`: the assembly builds `symbol`'s high half in a register other than `$at` and reaches the low
/// half through it in a way one macro cannot, or leaves an instruction between the `lui` and its first use.
pub fn split_high(symbol: &[char], asm: &[char]) -> bool {
    let mention = re(&format!(r"%(?:hi|lo)\(\s*{}\s*(?:[+-][^)]*)?\)", esc(symbol)));
    let (high_re, low_re, load) = (
        re(r"lui\s+\$(\w+)\s*,\s*%hi\("),
        re(r"(\w+(?:\.\w)?)\s+\$(\w+)\s*,\s*%lo\([^)]*\)\(\$(\w+)\)"),
        re(r"(?:lw|lh|lhu|lb|lbu|lwc1|lwl|lwr|ld|ldc1|l\.s|l\.d)\b"),
    );
    let mut highs: BTreeSet<Text> = BTreeSet::new();
    let mut uses: Vec<(Text, usize)> = vec![];
    for code in code_lines(asm) {
        if mention.search(&code, 0).is_none() {
            continue;
        }
        if let Some(h) = high_re.match_at(&code, 0) {
            let reg = group(&code, &h, 1);
            if reg == cs("at").as_slice() {
                return false;
            }
            highs.insert(reg.to_vec());
            continue;
        }
        let Some(low) = low_re.match_at(&code, 0) else { return false };
        let (op, dest, base) = (group(&code, &low, 1), group(&code, &low, 2), group(&code, &low, 3));
        if !highs.contains(base) {
            return false;
        }
        let count = match uses.iter_mut().find(|(r, _)| r == base) {
            Some(e) => {
                e.1 += 1;
                e.1
            }
            None => {
                uses.push((base.to_vec(), 1));
                1
            }
        };
        if load.match_at(op, 0).is_none() || dest != base || count > 1 {
            return true;
        }
    }
    early_address(symbol, asm)
}

fn norm(kind: &[char]) -> Text {
    super::int_global_array_read::kind_of(kind)
}

/// `_uses(part, symbol, pointer)`: `(start, end, member)` of every read, `None` when one writes it, takes its address,
/// calls it or reads a member of it with `.`.
fn uses_of(part: &View, symbol: &[char], pointer: bool) -> Option<Vec<(usize, usize, bool)>> {
    let mut out = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    let store = re(r"(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))");
    for m in re(&format!(r"(?<![\w.]){}\b", esc(symbol))).find_all(region) {
        let (start, end) = (part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
        let before = rstrip(slice(&part.clean, 0, start));
        let after = lstrip(slice_from(&part.clean, end));
        if ["->", ".", "++", "--"].iter().any(|p| ends(before, p)) {
            return None;
        }
        let member = after.starts_with(&cs("->")) || after.starts_with(&['[']);
        if ends(before, "&") && !ends(before, "&&") && !member {
            return None;
        }
        if member {
            if !pointer {
                return None;
            }
            out.push((start, end, true));
        } else if after.starts_with(&['.']) || after.starts_with(&['(']) || store.match_at(after, 0).is_some() {
            return None;
        } else {
            out.push((start, end, false));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

struct Found {
    symbol: Text,
    kind: Text,
    start: usize,
    end: usize,
    indent: Text,
    spans: Vec<(usize, usize, bool)>,
}

fn found_globals(source: &[char], part: &View, name: &[char], header: &[char], asm: &[char], flags: &[Text]) -> Vec<Found> {
    let limit = match threshold(flags) {
        Some(l) if l != 0 && !asm.is_empty() => l,
        _ => return vec![],
    };
    let mut outside = blank(slice(source, 0, part.opening));
    outside.push(' ');
    outside.extend(blank(slice_from(source, part.end)));
    let body = slice(source, part.opening, part.end);
    let used: BTreeSet<Text> = re(IDENT).find_all(body).iter().map(|m| group(body, m, 0).to_vec()).collect();
    let decl = re_m(&format!(
        r"^(?P<indent>[ \t]*)extern[ \t]+(?P<type>{TYPE}|(?:struct[ \t]+)?{IDENT}[ \t]*\*)[ \t]*(?P<name>{IDENT})[ \t]*;"
    ));
    let g = |m: &[Option<usize>], n: &str| {
        let i = decl.names[n];
        outside[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].to_vec()
    };
    let mut found: Vec<Found> = vec![];
    for hit in finditer(&decl, &outside, 0, outside.len()) {
        let (symbol, kind) = (g(&hit, "name"), norm(&g(&hit, "type")));
        if found.len() >= MAX_GLOBALS {
            break;
        }
        let size = size_of(&kind);
        let start = hit[0].unwrap();
        let Some(size) = size else { continue };
        if start >= part.opening || !used.contains(&symbol) || symbol.as_slice() == name || size > limit {
            continue;
        }
        if re(&format!(r"\b{}\b", esc(&symbol))).search(header, 0).is_some() || !split_high(&symbol, asm) {
            continue;
        }
        let Some(spans) = uses_of(part, &symbol, ends(&kind, "*")) else { continue };
        let uses = re(&format!(r"(?<![\w.]){}\b", esc(&symbol))).find_all(&outside).len();
        if uses > re(&format!(r"\b{}\b[ \t]*;", esc(&symbol))).find_all(&outside).len() {
            continue;
        }
        found.push(Found { symbol, kind, start, end: hit[1].unwrap(), indent: g(&hit, "indent"), spans });
    }
    found
}

fn plan(entry: &Found, cast: bool) -> Vec<Edit> {
    let pointer = ends(&entry.kind, "*");
    let (declaration, read): (Text, Text) = if cast {
        let kind = if pointer { entry.kind.clone() } else { [entry.kind.clone(), cs(" ")].concat() };
        let read = if re(r"(?:[su]8|(?:unsigned|signed)\s+char|char)\Z").match_at(&entry.kind, 0).is_some() {
            [entry.symbol.clone(), cs("[0]")].concat()
        } else {
            [cs("(*("), kind, cs("*) "), entry.symbol.clone(), cs(")")].concat()
        };
        let d = [entry.indent.clone(), cs("extern u8 "), entry.symbol.clone(), cs("[];")].concat();
        (d, read)
    } else {
        let gap = if pointer { cs("") } else { cs(" ") };
        let d = [entry.indent.clone(), cs("extern "), entry.kind.clone(), gap, entry.symbol.clone(), cs("[];")].concat();
        (d, [entry.symbol.clone(), cs("[0]")].concat())
    };
    let mut edits: Vec<Edit> = vec![(entry.start, entry.end, declaration)];
    edits.extend(entry.spans.iter().map(|&(a, b, _)| (a, b, read.clone())));
    edits
}

/// `variants(source, name, header='', asm='', flags=())`: each small global the target splits, as a byte array read through
/// a cast and as an array of its own type, per global and for all of them together.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let part = view(source, name);
    let found = match &part {
        Some(p) => found_globals(source, p, name, header, asm, flags),
        None => vec![],
    };
    if !found
        .iter()
        .any(|e| e.spans.iter().any(|s| s.2) || !(early_address(&e.symbol, asm) || asm_address_taken(&e.symbol, asm)))
    {
        return vec![];
    }
    let pointers = found.iter().any(|e| ends(&e.kind, "*"));
    let order = if pointers { [true, false] } else { [false, true] };
    let mut out: Vec<Text> = vec![];
    for cast in order {
        out.extend(found.iter().map(|e| edit(source, &plan(e, cast))));
        if found.len() > 1 {
            let all: Vec<Edit> = found.iter().flat_map(|e| plan(e, cast)).collect();
            out.push(edit(source, &all));
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in out {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    uniq.truncate(MAX_CHILDREN);
    uniq.into_iter().map(|c| (FAMILY.to_string(), c)).collect()
}

/// Flags as the generator passes them: a list of strings, or one string split on whitespace; `None` for non-ASCII text.
pub fn flag_list(a: &str) -> Option<Vec<Text>> {
    use super::fmt::*;
    if a == "none" {
        return Some(vec![]);
    }
    let words: Vec<Text> = if a.starts_with('[') {
        items(a).iter().map(|x| text(x)).collect()
    } else {
        text(a).split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
    };
    if words.iter().flatten().any(|c| !c.is_ascii()) { None } else { Some(words) }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_array_cast_form.variants" => {
            let Some(flags) = flag_list(a.get(4).copied().unwrap_or("none")) else { return Some("ni".into()) };
            let header = a.get(2).map_or(vec![], |x| text(x));
            let asm = a.get(3).map_or(vec![], |x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header, &asm, &flags), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "global_array_cast_form.split_high" => Some(b(split_high(&text(a[0]), &text(a[1])))),
        _ => Some("ni".into()),
    }
}
