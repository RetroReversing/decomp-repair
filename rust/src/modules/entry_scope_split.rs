//! entry_scope_split.py: a function's opening `do { } while (0)` ended between the two loads of a pointer chain, and a
//! sum's product staged before a scope of its own. Texts are `&[char]`, offsets code points. Complete.
use super::csource::{strip, sub};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::line_scan::{lines, Line};
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::wave3_m_util::{grp, join};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "entry_scope_split";
const ARG: &str = r"[^,()]+(?:\([^()]*\)[^,()]*)*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn count(t: &[char], c: char) -> i64 {
    t.iter().filter(|&&x| x == c).count() as i64
}

fn product() -> String {
    format!(r"\(\s*({ARG}?\*\s*({IDENT}))\s*\)")
}

/// `_scope(body)`: (index of the opening `do {`, index of its `} while (0);`).
fn scope(body: &[Line]) -> Option<(usize, usize)> {
    let statement = re(&format!(
        r"=|^(?:if|else|for|while|do|switch|return|goto|break|continue)\b|^{IDENT}\s*\((?!\s*\*)|^\w+\s*:"
    ));
    let mut depth = 0i64;
    for (index, line) in body.iter().enumerate() {
        let text = line.stripped();
        let opened = depth;
        depth += count(&line.text, '{') - count(&line.text, '}');
        if opened != 0 || text.is_empty() {
            continue;
        }
        if text == &cs("do {")[..] {
            let mut inner = 0i64;
            for later in index..body.len() {
                inner += count(&body[later].text, '{') - count(&body[later].text, '}');
                if inner == 0 {
                    return if body[later].stripped() == &cs("} while (0);")[..] { Some((index, later)) } else { None };
                }
            }
            return None;
        }
        if statement.search(text, 0).is_some() {
            return None;
        }
    }
    None
}

fn declared_type(clean: &[char], part: &View, variable: &[char]) -> Option<Text> {
    let region = slice(clean, part.opening, part.end);
    let hit = re_m(&format!(r"^\s*([A-Za-z_][\w\s]*?\**)\s*\b{}\s*;", esc(variable))).search(region, 0)?;
    Some(strip(&region[hit[2].unwrap()..hit[3].unwrap()]).to_vec())
}

fn is_copy(t: &[char]) -> Option<(Text, Text)> {
    let c = re(&format!(r"^({IDENT})\s*=\s*({IDENT})\s*;$")).match_at(t, 0)?;
    Some((grp(t, &c, 1).unwrap().to_vec(), grp(t, &c, 2).unwrap().to_vec()))
}

type Split = (Vec<Text>, Text, Vec<Text>);

fn splits(body: &[Line], opening: usize, closing: usize, indent: &[char]) -> Vec<Split> {
    let chain = re(&format!(
        r"^({IDENT}(?:\.{IDENT})*)\s*=\s*M2C_FIELD\(\s*M2C_FIELD\(\s*({IDENT})\s*,\s*([^,()]+?)\s*,\s*([^,()]+?)\s*\)\s*,\s*([^,()]+?)\s*,\s*([^,()]+?)\s*\)\s*;$"
    ));
    let mut found = vec![];
    for k in opening + 1..closing {
        let t = body[k].stripped();
        let Some(hit) = chain.match_at(t, 0) else { continue };
        let g = |n: usize| grp(t, &hit, n).unwrap().to_vec();
        let (lhs, base, t1, o1, t2, o2) = (g(1), g(2), g(3), g(4), g(5), g(6));
        let rt1 = {
            let mut e = t1.len();
            while e > 0 && crate::scan::py_isspace(t1[e - 1]) {
                e -= 1;
            }
            t1[..e].to_vec()
        };
        if rt1.last() != Some(&'*') {
            continue;
        }
        let link = join(&[&cs("link_"), &base]);
        let first = join(&[body[k].indent(), &link, &cs(" = M2C_FIELD("), &base, &cs(", "), &t1, &cs(", "), &o1, &cs(");")]);
        let mut after: Vec<Text> = vec![join(&[indent, &lhs, &cs(" = M2C_FIELD("), &link, &cs(", "), &t2, &cs(", "), &o2, &cs(");")])];
        for i in k + 1..closing {
            after.push(join(&[indent, strip(&body[i].source)]));
        }
        let before: Vec<Text> = (opening + 1..k).map(|i| body[i].source.clone()).collect();
        let mut pointee: &[char] = &rt1[..rt1.len() - 1];
        while pointee.last().map_or(false, |&c| crate::scan::py_isspace(c)) {
            pointee = &pointee[..pointee.len() - 1];
        }
        let sep = if pointee.last() == Some(&'*') { cs("") } else { cs(" ") };
        let declaration = join(&[pointee, &sep, &link, &cs(";")]);
        let mut b1 = before.clone();
        b1.push(first.clone());
        found.push((b1, declaration.clone(), after.clone()));
        let mut copies: Vec<Text> = vec![];
        let mut index = before.len();
        while index > 0 {
            match is_copy(body[opening + index].stripped()) {
                Some((_, src)) if src == base => {
                    copies.insert(0, before[index - 1].clone());
                    index -= 1;
                }
                _ => break,
            }
        }
        if !copies.is_empty() {
            let mut b2: Vec<Text> = before[..index].to_vec();
            b2.push(first.clone());
            b2.extend(copies);
            found.push((b2, declaration, after));
        }
    }
    found
}

fn stages(lines_in: &[Text], clean: &[char], part: &View) -> Vec<(Vec<Text>, Text)> {
    let sum_first = re(&format!(r"^({IDENT}(?:\.{IDENT})*)\s*=\s*{}\s*\+\s*(.+?);$", product()));
    let sum_last = re(&format!(r"^({IDENT}(?:\.{IDENT})*)\s*=\s*(.+?)\s*\+\s*{};$", product()));
    let nonword = re(r"\W");
    let mut found = vec![];
    for (k, text) in lines_in.iter().enumerate() {
        let st = strip(text);
        // (dst, add, prod, scale)
        let (dst, add, prod, scale) = if let Some(h) = sum_first.match_at(st, 0) {
            let g = |n: usize| grp(st, &h, n).unwrap().to_vec();
            (g(1), g(4), g(2), g(3))
        } else if let Some(h) = sum_last.match_at(st, 0) {
            let g = |n: usize| grp(st, &h, n).unwrap().to_vec();
            (g(1), g(2), g(3), g(4))
        } else {
            continue;
        };
        let Some(kind) = declared_type(clean, part, &scale) else { continue };
        let allowed = ["f32", "float", "f64", "double", "s32", "int", "u32"];
        if !allowed.iter().any(|a| kind == cs(a)) {
            continue;
        }
        let ws = text.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
        let indent = &text[..ws];
        let staged = join(&[&cs("staged_"), &sub(&nonword, &dst, &cs("_"))]);
        for neighbour in [k as isize - 1, k as isize + 1] {
            if neighbour < 0 || neighbour as usize >= lines_in.len() || is_copy(strip(&lines_in[neighbour as usize])).is_none() {
                continue;
            }
            let n = neighbour as usize;
            let copy = strip(&lines_in[n]).to_vec();
            for copy_first in [false, true] {
                let mut inner: Vec<Text> = vec![];
                if copy_first {
                    inner.push(join(&[indent, &cs("    "), &copy]));
                }
                inner.push(join(&[indent, &cs("    "), &dst, &cs(" = "), strip(&add), &cs(" + "), &staged, &cs(";")]));
                if !copy_first {
                    inner.push(join(&[indent, &cs("    "), &copy]));
                }
                let mut block: Vec<Text> = vec![join(&[indent, &staged, &cs(" = "), strip(&prod), &cs(";")]), join(&[indent, &cs("do {")])];
                block.extend(inner);
                block.push(join(&[indent, &cs("} while (0);")]));
                let (lo, hi) = (k.min(n), k.max(n));
                let mut out: Vec<Text> = lines_in[..lo].to_vec();
                out.extend(block);
                out.extend_from_slice(&lines_in[hi + 1..]);
                found.push((out, join(&[&kind, &cs(" "), &staged, &cs(";")])));
            }
        }
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let body = lines(&part, source);
    let Some((opening, closing)) = scope(&body) else { return vec![] };
    let indent: Text = body[opening].indent().to_vec();
    let (start, end) = (body[opening].start, body[closing].end);
    let inner: Vec<Text> = (opening + 1..closing).map(|i| body[i].source.clone()).collect();
    let at = body[opening].start;
    let emit = |inner_lines: &[Text], after: &[Text], declarations: &[Text]| -> Text {
        let mut text = join(&[&indent, &cs("do {\n")]);
        for l in inner_lines {
            text.extend_from_slice(l);
            text.push('\n');
        }
        text.extend(join(&[&indent, &cs("} while (0);\n")]));
        for l in after {
            text.extend_from_slice(l);
            text.push('\n');
        }
        let mut decls: Text = vec![];
        for d in declarations {
            decls.extend(join(&[&indent, d, &cs("\n")]));
        }
        let edits: Vec<Edit> = vec![(start, end, text), (at, at, decls)];
        edit(source, &edits)
    };
    let mut found: Vec<Text> = vec![];
    let sp = splits(&body, opening, closing, &indent);
    let st = stages(&inner, &part.clean, &part);
    for (inner_lines, declaration, after) in &sp {
        found.push(emit(inner_lines, after, &[declaration.clone()]));
    }
    for (inner_lines, declaration) in &st {
        found.push(emit(inner_lines, &[], &[declaration.clone()]));
    }
    for (inner_lines, declaration, after) in &sp {
        for (staged_lines, staged_declaration) in stages(inner_lines, &part.clean, &part) {
            found.push(emit(&staged_lines, after, &[declaration.clone(), staged_declaration]));
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for text in found {
        if text != source && !seen.contains(&text) {
            seen.push(text.clone());
            unique.push((FAMILY.into(), text));
        }
    }
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_scope_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
