//! argument_weight_scope.py: a parameter's first call in a one-shot scope, with the address-holding pointer local
//! written out. Complete for every argument.
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "argument_weight_scope";
const LIMIT: usize = 6;
const LADDER_DEPTHS: [usize; 3] = [2, 3, 1];
const LADDER_LIMIT: usize = 24;
const IDENT: &str = r"[A-Za-z_]\w*";
const KEYWORD: [&str; 8] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else"];

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn rindex(t: &[char], ch: char) -> Option<usize> {
    t.iter().rposition(|&c| c == ch)
}

fn parameters(part: &View) -> Vec<Text> {
    let head = slice(&part.clean, 0, part.opening);
    let signature: &[char] = match (rindex(head, '('), rindex(head, ')')) {
        (Some(o), Some(c)) if head.contains(&'(') && head.contains(&')') => slice(head, o + 1, c),
        _ => &[],
    };
    let last = re(&format!(r"({IDENT})\s*(?:\[[^\]]*\])?\s*$"));
    signature.split(|&c| c == ',').filter_map(|piece| last.search(piece, 0).map(|m| group(piece, &m, 1).to_vec())).collect()
}

fn pointer_inline(part: &View, params: &[Text]) -> Option<Vec<Edit>> {
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let decl_re = re_m(&format!(r"^[ \t]*(?:{IDENT}[ \t]+)+\*[ \t]*(?P<p>{IDENT})[ \t]*;"));
    let set_re = re(&format!(
        r"(?:\bdo\s*\{{\s*)?(?<![\w.>])(?P<p>{IDENT})\s*=\s*(?P<sym>{IDENT})\s*;(?:\s*\}}\s*while\s*\(\s*0\s*\)\s*;)?"
    ));
    for decl in finditer(&decl_re, region, 0, region.len()) {
        let start = part.opening + decl[0].unwrap();
        let local = group(region, &decl, 1).to_vec();
        let l = esc(&local);
        let uses = re(&format!(r"(?<![\w.>]){l}\b")).find_all(region);
        let sets: Vec<Vec<Option<usize>>> = finditer(&set_re, clean, part.opening, part.end)
            .into_iter()
            .filter(|m| group(clean, m, 1) == local.as_slice())
            .collect();
        if sets.len() != 1 {
            continue;
        }
        let s0 = &sets[0];
        let sym = group(clean, s0, 2).to_vec();
        if params.contains(&sym) || re_m(&format!(r"^[ \t]*(?:{IDENT}[ \t]+)+\**[ \t]*{}\b", esc(&sym))).search(region, 0).is_some() {
            continue;
        }
        let reads: Vec<&Vec<Option<usize>>> = uses.iter().filter(|m| part.opening + m[0].unwrap() >= s0[1].unwrap() && part.opening + m[0].unwrap() != start).collect();
        if reads.is_empty() || reads.iter().any(|m| slice_from(clean, part.opening + m[1].unwrap()).first() != Some(&'[')) {
            continue;
        }
        let dend = part.opening + decl[1].unwrap();
        let first_end = if slice_from(clean, dend).first() == Some(&'\n') { dend + 1 } else { dend };
        let mut edits: Vec<Edit> = vec![(start, first_end, vec![]), (s0[0].unwrap(), s0[1].unwrap(), vec![])];
        for m in reads {
            edits.push((part.opening + m[0].unwrap(), part.opening + m[1].unwrap(), sym.clone()));
        }
        return Some(edits);
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let params = parameters(&part);
    let clean = &part.clean;
    let call_re = re(&format!(r"(?<=[;{{}}])(?P<lead>[ \t\r\n]*)(?P<call>{IDENT}\s*\([^;{{}}]*\))\s*;"));
    let do_re = re(r"\bdo\s*\{\s*$");
    let mut wraps: Vec<Edit> = vec![];
    for hit in finditer(&call_re, clean, part.opening + 1, part.end) {
        let call = group(clean, &hit, 2);
        let callee: Text = strip(call.split(|&c| c == '(').next().unwrap()).to_vec();
        let callee_s: String = callee.iter().collect();
        let cstart = hit[4].unwrap();
        if KEYWORD.contains(&callee_s.as_str()) || do_re.search(slice(clean, 0, cstart), 0).is_some() {
            continue;
        }
        let named: Vec<&Text> = params.iter().filter(|p| re(&format!(r"(?<![\w.>]){}\b", esc(p))).search(call, 0).is_some()).collect();
        if !named.iter().any(|p| re(&format!(r"(?<![\w.>]){}\b", esc(p))).find_all(slice(clean, part.opening, part.end)).len() >= 2) {
            continue;
        }
        let mut t = cs("do { ");
        t.extend_from_slice(strip(slice(source, cstart, hit[1].unwrap())));
        t.extend(cs(" } while (0);"));
        wraps.push((cstart, hit[1].unwrap(), t));
    }
    let inline = pointer_inline(&part, &params);
    let mut result: Vec<(Text, Text)> = vec![];
    for wrap in wraps.iter().take(LIMIT) {
        if let Some(inl) = &inline {
            let mut e = vec![wrap.clone()];
            e.extend(inl.iter().cloned());
            result.push((cs(FAMILY), edit(source, &e)));
        }
        result.push((cs(FAMILY), edit(source, std::slice::from_ref(wrap))));
    }
    result.truncate(LIMIT);
    result.extend(ladders(source, &wraps));
    result
}

fn ladders(source: &[char], wraps: &[Edit]) -> Vec<(Text, Text)> {
    let mut result = vec![];
    for depth in LADDER_DEPTHS {
        for count in 1..=wraps.len() {
            let edits: Vec<Edit> = wraps[wraps.len() - count..]
                .iter()
                .map(|(start, end, text)| {
                    let inner = &text[5..text.len() - 13];
                    let mut t = cs(&"do { ".repeat(depth));
                    t.extend_from_slice(inner);
                    t.extend(cs(&" } while (0);".repeat(depth)));
                    (*start, *end, t)
                })
                .collect();
            result.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    result.truncate(LADDER_LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "argument_weight_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
