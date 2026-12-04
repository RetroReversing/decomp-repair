//! frame_fence_strip.py: address-taking fences and dead `if (0) goto` ladders a search left in a function.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, span, Edit};
use super::{cs, escape};
use crate::pyre::Regex;

const FAMILY: &str = "frame_fence_strip";
const FAMILY_ADDRESS: &str = "frame_fence_strip_address";
const FAMILY_GOTO: &str = "frame_fence_strip_goto";

type Text = Vec<char>;

fn fence() -> Regex {
    re_m(&format!(r"^[ \t]*\(\s*void\s*\)\s*\(?\s*&\s*{IDENT}\s*\)?\s*;[ \t]*\n?"))
}

fn dead_jump() -> Regex {
    let test = r"\(\s*(?:0|0\s*!=\s*0|FALSE|false)\s*\)";
    re_m(&format!(r"^[ \t]*if\s*{test}\s*(?:\{{\s*goto\s+(?P<a>{IDENT})\s*;\s*\}}|goto\s+(?P<b>{IDENT})\s*;)[ \t]*\n?"))
}

fn declares() -> Regex {
    re_m(&format!(r"^\s*(?:register\s+|const\s+|volatile\s+)*(?:unsigned\s+|signed\s+)?{IDENT}[\s*]+{IDENT}\s*(?:=[^;]*|\[[^\]]*\])?;"))
}

/// `_label_edit(clean, label, opening)`.
fn label_edit(clean: &[char], label: &[char], opening: usize) -> Vec<Edit> {
    let lab: String = escape(label).iter().collect();
    let Some(hit) = re_m(&format!(r"^([ \t]*){lab}[ \t]*:[ \t]*\n?")).search(clean, opening) else { return vec![] };
    let (hs, he) = span(&hit, 0);
    let mut edits: Vec<Edit> = vec![(hs, he, vec![])];
    if let Some(brace) = re(r"[ \t]*\{").match_at(clean, he) {
        let (bs, be) = span(&brace, 0);
        let start = be - 1;
        if let Some(stop) = close(clean, start, '{', '}') {
            let inner = slice(clean, start + 1, stop - 1);
            if declares().search(inner, 0).is_none()
                && re(&format!(r"\b{lab}\b|\bcase\b|\bdefault\b")).search(inner, 0).is_none()
                && re(r"\b(?:break|continue)\b").search(inner, 0).is_none()
            {
                let after = re(r"[ \t]*\n?").match_at(clean, stop).map(|m| m[1].unwrap()).unwrap_or(stop);
                edits.push((bs, start + 1, vec![]));
                edits.push((stop - 1, after, vec![]));
            }
        }
    }
    edits
}

/// `strip_address(source, name)`.
pub fn strip_address(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = part.body();
    let edits: Vec<Edit> = finditer(&fence(), body, 0, body.len())
        .iter()
        .map(|m| (part.opening + span(m, 0).0 + 1, part.opening + span(m, 0).1 + 1, vec![]))
        .collect();
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

/// `strip_goto(source, name)`.
pub fn strip_goto(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = part.body();
    if re(r"\b(?:asm|__asm__|switch)\b").search(body, 0).is_some() {
        return None;
    }
    let (clean, body_at) = (&part.clean, part.opening + 1);
    let mut edits: Vec<Edit> = vec![];
    let mut dead: Vec<Text> = vec![];
    let mut gone: Vec<(usize, usize)> = vec![];
    let dj = dead_jump();
    let (ga, gb) = (dj.names["a"], dj.names["b"]);
    for m in finditer(&dj, body, 0, body.len()) {
        let (s, e) = span(&m, 0);
        edits.push((body_at + s, body_at + e, vec![]));
        let label = if m[2 * ga].is_some() { &body[m[2 * ga].unwrap()..m[2 * ga + 1].unwrap()] } else { &body[m[2 * gb].unwrap()..m[2 * gb + 1].unwrap()] };
        dead.push(label.to_vec());
        gone.push((body_at + s, body_at + e));
    }
    if edits.is_empty() {
        return None;
    }
    let head = slice(clean, 0, part.end);
    for label in &dead {
        let lab: String = escape(label).iter().collect();
        let reaching = finditer(&re(&format!(r"\bgoto\s+{lab}\s*;")), body, 0, body.len())
            .iter()
            .any(|m| !gone.iter().any(|&(a, b)| a <= body_at + m[0].unwrap() && body_at + m[0].unwrap() < b));
        if reaching {
            continue;
        }
        let le = label_edit(head, label, part.opening);
        if !le.is_empty() && !le.iter().any(|e| gone.iter().any(|&(a, b)| a < e.1 && e.0 < b)) {
            edits.extend(le);
        }
    }
    edits.sort();
    edits.dedup();
    Some(edit(source, &edits))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let address = strip_address(source, name).filter(|t| !t.is_empty());
    let jumps = strip_goto(source, name).filter(|t| !t.is_empty());
    let mut out: Vec<(&str, Text)> = vec![];
    if let (Some(a), Some(_)) = (&address, &jumps) {
        if let Some(both) = strip_goto(a, name).filter(|t| !t.is_empty()) {
            out.push((FAMILY, both));
        }
    }
    if let Some(a) = address {
        out.push((FAMILY_ADDRESS, a));
    }
    if let Some(j) = jumps {
        out.push((FAMILY_GOTO, j));
    }
    out.into_iter().filter(|(_, t)| t != source).map(|(f, t)| (cs(f), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_fence_strip.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "frame_fence_strip.strip_address" => Some(opt(strip_address(&text(a[0]), &text(a[1])), |t| s(&t))),
        "frame_fence_strip.strip_goto" => Some(opt(strip_goto(&text(a[0]), &text(a[1])), |t| s(&t))),
        _ => None,
    }
}
