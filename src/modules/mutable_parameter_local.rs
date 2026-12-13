//! mutable_parameter_local.py: separate an incoming pointer from the local reassigned during traversal.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};

const FAMILY: &str = "mutable_parameter_local";

type Text = Vec<char>;

/// `variants(source, function, header='')`.
pub fn variants(source: &[char], function: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, function) else { return vec![] };
    let body = part.body().to_vec();
    if re_m(r"\b(?:goto|asm|__asm__|setjmp|longjmp)\b|^\s*#").search(&body, 0).is_some() {
        return vec![];
    }
    let f: String = super::escape(function).iter().collect();
    let head = &part.clean[..part.opening];
    let signature = finditer(&re(&format!(r"\b{f}\s*\(([^()]*)\)\s*$")), head, 0, head.len());
    if signature.is_empty() || re(r"\b(?:do|for|while)\b").search(&body, 0).is_none() {
        return vec![];
    }
    let parameters = &signature[0];
    let first = part.opening + 1;
    let declarator = format!(r"\**\s*{IDENT}\s*(?:=\s*(?:{IDENT}|[\d.]+[fFuU]?))?");
    let local = re(&format!(r"\s*(?:(?:struct\s+)?{IDENT}\s+)+{declarator}(?:\s*,\s*{declarator})*\s*;"));
    let limited = &part.clean[..part.end.min(part.clean.len())];
    let mut placements = vec![first];
    while let Some(m) = local.match_at(limited, *placements.last().unwrap()) {
        placements.push(m[1].unwrap());
    }
    // The edges of the declaration block only, first occurrence order.
    let n = placements.len();
    let mut wanted = vec![placements[n - 1]];
    if n >= 2 {
        wanted.push(placements[n - 2]);
    }
    wanted.push(first);
    let mut places: Vec<usize> = vec![];
    for p in wanted {
        if !places.contains(&p) {
            places.push(p);
        }
    }
    let pointer = re(&format!(r"\s*((?:const\s+)?(?:struct\s+)?{IDENT}\s*\*)\s*({IDENT})\s*\Z"));
    let mut result: Vec<(String, Text)> = vec![];
    let (ps, pe) = span(parameters, 1);
    let mut cursor = ps;
    let plist = &part.clean[ps..pe];
    for piece in plist.split(|&c| c == ',') {
        if let Some(param) = pointer.match_at(piece, 0) {
            let kind = group(piece, &param, 1);
            let name = group(piece, &param, 2);
            let (n0, n1) = span(&param, 2);
            let nm: String = super::escape(name).iter().collect();
            if re(&format!(r"(?<![.>\w]){nm}\s*=(?!=)")).search(&body, 0).is_some()
                && re(&format!(r"(?&)\s*{nm}\b")).search(&body, 0).is_none()
                && re(r"\b(?:volatile|restrict)\b").search(kind, 0).is_none()
            {
                let mut incoming: Text = name.to_vec();
                incoming.extend("Input".chars());
                let inc: String = super::escape(&incoming).iter().collect();
                let mut hay: Text = source.to_vec();
                hay.push('\n');
                hay.extend_from_slice(header);
                if re(&format!(r"\b{inc}\b")).search(&hay, 0).is_none() {
                    for &position in &places {
                        let mut decl: Text = "\n    ".chars().collect();
                        decl.extend_from_slice(kind);
                        decl.push(' ');
                        decl.extend_from_slice(name);
                        decl.extend(" = ".chars());
                        decl.extend_from_slice(&incoming);
                        decl.push(';');
                        result.push((FAMILY.to_string(), edit(source, &[(cursor + n0, cursor + n1, incoming.clone()), (position, position, decl)])));
                    }
                }
            }
        }
        cursor += piece.len() + 1;
        if result.len() >= 6 {
            break;
        }
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mutable_parameter_local.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
