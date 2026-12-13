//! countdown_guard_repairs.py: keep the consumed old value of an unsigned postdecrement loop guard explicit.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, slice_from, span};
use super::escape;

type Text = Vec<char>;

const FAMILY: &str = "unsigned_countdown_guard";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let none = || vec![];
    let Some(part) = view(source, name) else { return none() };
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let context = blank(&both);
    let body = part.body().to_vec();
    if re(r"\b(?:volatile|typedef|asm|__asm__|goto|break|continue|switch|do|for)\b|(?<!:):(?!:)").search(&body, 0).is_some() {
        return none();
    }
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|else|elif|endif)\b").search(&context, 0).is_some() {
        return none();
    }
    let region = slice(&part.clean, part.opening, part.end).to_vec();
    let loops = re(&format!(r"\bwhile\s*\(\s*({IDENT})\s*--\s*\)\s*{{")).find_all(&region);
    if loops.len() != 1 || re(r"\bwhile\b").find_all(&body).len() != 1 {
        return none();
    }
    let hit = &loops[0];
    let (h0, h1) = span(hit, 0);
    let (start, opening) = (part.opening + h0, part.opening + h1 - 1);
    let Some(end) = close(&part.clean, opening, '{', '}').filter(|e| *e != 0) else { return none() };
    let last = rstrip(slice(&part.clean, part.opening + 1, start)).last().copied();
    if !matches!(last, None | Some(';') | Some('{') | Some('}')) {
        return none();
    }
    if re(r"\s*else\b").match_at(slice_from(&part.clean, end), 0).is_some() {
        return none();
    }
    let count: String = group(&region, hit, 1).iter().collect();
    let def = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*{{", escape(name).iter().collect::<String>()));
    let Some(d) = def.search(slice(&part.clean, 0, part.opening + 1), 0) else { return none() };
    let params_text = group(&part.clean, &d, 1).to_vec();
    let scalar = format!(r"(unsigned\s+int|u32)\s+{count}");
    let param_re = re(&format!(r"\s*{scalar}\s*\Z"));
    let mut kinds: Vec<Text> = vec![];
    for piece in params_text.split(|&c| c == ',') {
        if let Some(m) = param_re.match_at(piece, 0) {
            kinds.push(group(piece, &m, 1).to_vec());
        }
    }
    let params = kinds.len();
    let local_re = re(&format!(r"(?:^|(?<=[;{{}}]))\s*{scalar}\s*;"));
    let mut locals: Vec<Text> = vec![];
    for m in local_re.find_all(&body) {
        locals.push(group(&body, &m, 1).to_vec());
    }
    let declarations = re(&format!(r"\b(?:{IDENT}\s+)+\**\s*{count}\s*(?=[;=,\[)])")).find_all(&body).len();
    if params + locals.len() != 1 || declarations != locals.len() {
        return none();
    }
    let kind = kinds.into_iter().chain(locals).next().unwrap();
    if kind == chars("u32") {
        let typedefs: Vec<Text> =
            re(r"\btypedef\s+([^;{}]+)\s+u32\s*;").find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
        if typedefs != vec![chars("unsigned int")] {
            return none();
        }
    }
    if re(&format!(r"(?&)\s*(?:\(\s*)*{count}\b|,\s*\**\s*{count}\s*(?=[;=\[])")).search(&body, 0).is_some() {
        return none();
    }
    if re_m(&format!(r"^\s*#\s*define\s+(?:{count}|u32|unsigned|int|while|if|goto)\b")).search(&context, 0).is_some() {
        return none();
    }
    let (mut old, mut lp, mut check) = ("repair_old_count".to_string(), "repair_count_body".to_string(), "repair_count_check".to_string());
    while [&old, &lp, &check].iter().any(|t| re(&format!(r"\b{t}\b")).search(&context, 0).is_some()) {
        old.push('_');
        lp.push('_');
        check.push('_');
    }
    let kind_s: String = kind.iter().collect();
    let mut replacement = chars(&format!("{{ {kind_s} {old}; goto {check}; {lp}: "));
    replacement.extend_from_slice(slice(source, opening, end));
    replacement.extend(format!(" {check}: {old}={count}; {count}--; if({old}) goto {lp}; }}").chars());
    vec![(FAMILY.to_string(), edit(source, &[(start, end, replacement)]))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "countdown_guard_repairs.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
