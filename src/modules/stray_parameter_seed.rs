//! stray_parameter_seed.py: m2c's parameter that only seeds a local the function sets itself. Complete for every argument.
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, span, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::cs;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "stray_parameter_seed_drop";
const WORD: &str = r"(?:s32|u32|int|unsigned int|long)";

fn depth(text: &[char]) -> i64 {
    text.iter().filter(|&&c| c == '{').count() as i64 - text.iter().filter(|&&c| c == '}').count() as i64
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|va_list|__builtin_\w+)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let signature = re(r"\(([^()]*)\)\s*$").search(&clean[..part.opening], 0);
    let Some(signature) = signature else { return vec![] };
    let params_span = span(&signature, 1);
    let params_text = &clean[params_span.0..params_span.1];
    let stripped = strip(params_text);
    if stripped.is_empty() || stripped == cs("void").as_slice() {
        return vec![];
    }
    let mut parameters: Vec<Text> = vec![];
    for piece in params_text.split(|&c| c == ',') {
        let Some(m) = fullmatch(&[&cs(&format!(r"[\w\s*]*?[\s*]({IDENT})\s*"))], 0, piece) else { return vec![] };
        parameters.push(grp(piece, &m, 1).unwrap().to_vec());
    }
    let (base, end) = (part.opening + 1, part.end);
    let body = &clean[base..end.max(base)];
    let seed_re_for = |p: &str| re(&format!(r"(?<![\w.>])(?P<local>{IDENT})\s*=\s*{p}\s*;"));
    let mut seeds: Vec<(Caps, Caps)> = vec![];
    for param in &parameters {
        let p = string(param);
        let uses = finditer(&re(&format!(r"(?<![\w.>]){p}\b")), body, 0, body.len());
        if uses.is_empty() {
            continue;
        }
        if uses.len() != 1 {
            return vec![];
        }
        let Some(seed) = seed_re_for(&p).search(body, 0) else { return vec![] };
        let (ss, se) = span(&seed, 0);
        if depth(&body[..ss]) != 0 {
            return vec![];
        }
        let local = grp(body, &seed, 1).unwrap().to_vec();
        let l = string(&local);
        let decl_re = re_m(&format!(r"^(?P<lead>[ \t]*)(?P<type>{WORD})[ \t]+{l}[ \t]*;"));
        let Some(declaration) = decl_re.search(body, 0) else { return vec![] };
        if declaration[1].unwrap() > ss || parameters.contains(&local) {
            return vec![];
        }
        if re(&format!(r"(?<![\w.>]){l}\b")).search(&body[declaration[1].unwrap()..ss], 0).is_some()
            || re(&format!(r"(?&)\s*{l}\b")).search(body, 0).is_some()
        {
            return vec![];
        }
        if re(&format!(r"(?<![\w.>]){l}\s*=(?!=)")).search(&body[se..], 0).is_none() {
            return vec![];
        }
        seeds.push((seed, declaration));
    }
    if seeds.is_empty() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    for kind in [Some("u8"), Some("u16"), None] {
        let mut edits: Vec<Edit> = vec![(params_span.0, params_span.1, cs("void"))];
        for (seed, declaration) in &seeds {
            let (mut a, mut b) = (base + span(seed, 0).0, base + span(seed, 0).1);
            let line = rfind_char(clean, '\n', a) + 1;
            let stop = find_char(clean, '\n', b);
            if stop >= 0 {
                let mut both = clean[line as usize..a].to_vec();
                both.extend_from_slice(&clean[b..stop as usize]);
                if strip(&both).is_empty() {
                    a = line as usize;
                    b = stop as usize + 1;
                }
            }
            edits.push((a, b, vec![]));
            if let Some(k) = kind {
                let ty = span(declaration, 2);
                edits.push((base + ty.0, base + ty.1, cs(k)));
            }
        }
        let item = (FAMILY.to_string(), edit(source, &edits));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stray_parameter_seed.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
