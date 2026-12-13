//! chain_value_stage.py: a compound assignment at the end of a chain, worked out in a local that the chain then stores. Complete.
use super::integer_repair_support::{view, IDENT};
use super::line_scan::{apply, lines, relaid, with_local};
use super::pattern_repairs::{re, slice, Edit};
use super::wave3_m_util::{grp, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "chain_value_stage";
const LIMIT: usize = 12;
const TYPES: &str = r"(?:u8|s8|u16|s16|u32|s32|unsigned char|signed char|unsigned short|short|unsigned int|int|char)";

fn ws(c: char) -> bool {
    crate::scan::py_isspace(c)
}

fn squash(t: &[char]) -> Text {
    let parts: Vec<&[char]> = t.split(|&c| ws(c)).filter(|p| !p.is_empty()).collect();
    parts.join(&' ')
}

fn field_type(text: &[char], field: &[char]) -> Option<Text> {
    let f: String = escape(field).iter().collect();
    let found = re(&format!(r"(?<![\w*])({TYPES}|[A-Za-z_]\w*\s*\*?)\s+{f}\s*(?=[;,\[:])")).find_all(text);
    let mut kinds: Vec<Text> = vec![];
    for m in &found {
        let kind = slice(text, m[2].unwrap(), m[3].unwrap());
        if kind == &cs("return")[..] || kind == &cs("goto")[..] {
            continue;
        }
        let k = squash(kind);
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    if kinds.len() != 1 {
        return None;
    }
    let kind = kinds.pop().unwrap();
    re(&format!(r"(?:{TYPES})\Z")).match_at(&kind, 0).map(|_| kind)
}

fn new_name(text: &[char]) -> Text {
    let mut n = 1;
    let mut name = cs("staged_value");
    while re(&format!(r"\b{}\b", name.iter().collect::<String>())).search(text, 0).is_some() {
        n += 1;
        name = cs(&format!("staged_value{n}"));
    }
    name
}

/// `_reread(following, last)`: `(start, end)` of the part that may take the value from the local.
fn reread(following: &[char], last: &[char]) -> Option<(usize, usize)> {
    let (start, end);
    if following.starts_with(&cs("if (")) {
        start = 3;
        end = following.iter().rposition(|&c| c == ')').map_or(0, |p| p + 1);
    } else if following.last() == Some(&';') && re(r"(?:for|while|do|switch|return|goto)\b").match_at(following, 0).is_none() {
        start = 0;
        end = following.len();
    } else {
        return None;
    }
    let part: &[char] = if start < end { &following[start..end] } else { &[] };
    let l: String = escape(last).iter().collect();
    let read = format!(r"(?<![\w.>]){l}(?![\w]|\s*(?:\.|->|\[))");
    let written = format!(r"(?:\+\+|--|(?&))\s*{l}\b|(?<![\w.>]){l}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))");
    let call = format!(r"(?<![\w.>])(?!(?:if|while|sizeof)\b){IDENT}\s*\(");
    if re(&read).search(part, 0).is_none() || re(&written).search(part, 0).is_some() || re(&call).search(part, 0).is_some() {
        return None;
    }
    Some((start, end))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let source = &relaid(source, name)[..];
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let field = format!(r"{IDENT}(?:(?:->|\.){IDENT})+");
    let chain = re(&format!(
        r"(?:((?:{field}\s*=\s*)+)({field})\s*([-+&|^*]|<<|>>)=\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?|{IDENT});)\Z"
    ));
    let mut out = vec![];
    for (i, line) in body.iter().enumerate() {
        let Some(hit) = chain.match_at(line.stripped(), 0) else { continue };
        if i > 0 {
            let prev = body[i - 1].stripped();
            if !matches!(prev.last(), Some(';' | '{' | '}' | ':')) {
                continue;
            }
        }
        let st = line.stripped();
        let (heads, last, op, e) = (grp(st, &hit, 1).unwrap(), grp(st, &hit, 2).unwrap(), grp(st, &hit, 3).unwrap(), grp(st, &hit, 4).unwrap());
        let tail: Text = {
            let cut = last.iter().rposition(|&c| c == '.' || c == '>').map_or(0, |p| p + 1);
            last[cut..].to_vec()
        };
        let Some(kind) = field_type(&part.clean, &tail) else { continue };
        let local = new_name(&part.clean);
        let mut decl = kind.clone();
        decl.push(' ');
        decl.extend_from_slice(&local);
        decl.push(';');
        let declaration: Edit = with_local(source, &part, &decl).unwrap_or_else(|| {
            let mut d = cs("\n    ");
            d.extend_from_slice(&decl);
            (part.opening + 1, part.opening + 1, d)
        });
        let indent = line.indent();
        let mut staged = indent.to_vec();
        staged.extend_from_slice(&local);
        staged.extend(cs(" = "));
        staged.extend_from_slice(last);
        staged.push(' ');
        staged.extend_from_slice(op);
        staged.push(' ');
        staged.extend_from_slice(e);
        staged.extend(cs(";\n"));
        staged.extend_from_slice(indent);
        staged.extend(squash(heads));
        staged.push(' ');
        staged.extend_from_slice(last);
        staged.extend(cs(" = "));
        staged.extend_from_slice(&local);
        staged.extend(cs(";\n"));
        let edits: Vec<Edit> = vec![declaration, (line.start, line.end, staged)];
        if let Some(following) = body.get(i + 1) {
            if let Some((start, end)) = reread(following.stripped(), last) {
                let text = following.stripped();
                let l: String = escape(last).iter().collect();
                let readre = re(&format!(r"(?<![\w.>]){l}(?![\w])"));
                let mut changed = text[..start].to_vec();
                changed.extend(sub(&readre, &local, &text[start..end], 0));
                changed.extend_from_slice(&text[end..]);
                let mut rep = following.indent().to_vec();
                rep.extend(changed);
                rep.push('\n');
                let mut all = edits.clone();
                all.push((following.start, following.end, rep));
                out.push((FAMILY.to_string(), apply(source, &all)));
            }
        }
        out.push((FAMILY.to_string(), apply(source, &edits)));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chain_value_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
