//! staged_constant_index.py: a constant staged through a reused local, and a scalar extern indexed through its
//! address. Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, splice, Edit};
use super::wave3_m_util::{find_ch, rstrip, strip};
use super::{cs, escape};

type Text = Vec<char>;
const STAGED: &str = "staged_constant_inline";
const ARRAY_INDEX: &str = "address_index_array";
const BOTH: &str = "staged_constant_array_index";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const WIDE: &str = r"(?:s32|u32|int|unsigned int|unsigned|M2C_UNK|long)";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";
const ELEMENTS: [(&str, &str); 10] = [
    ("M2C_UNK", "s32"), ("s32", "s32"), ("u32", "u32"), ("int", "int"), ("s16", "s16"), ("u16", "u16"), ("s8", "s8"), ("u8", "u8"), ("f32", "f32"), ("float", "float"),
];

struct Body {
    clean: Text,
    opening: usize,
    end: usize,
}

fn body(source: &[char], name: &[char]) -> Option<Body> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = find_ch(&clean, '{', span.0, span.1)?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    Some(Body { clean, opening, end })
}

fn dominated(clean: &[char], opening: usize, at: usize, local: &[char]) -> bool {
    let l: String = local.iter().collect();
    let assigns = re(&format!(r"\s*{l}\s*=(?!=)"));
    let later = re_m(&format!(r"\b(?:case|default)\b|^\s*{IDENT}\s*:(?!:)"));
    let mut depth = 0;
    let mut i = at;
    while i > opening {
        i -= 1;
        let ch = clean[i];
        if ch != '{' && ch != ';' && ch != '}' {
            continue;
        }
        if depth == 0 {
            if let Some(f) = assigns.match_at(clean, i + 1) {
                if let Some(done) = find_ch(clean, ';', f[1].unwrap(), clean.len()) {
                    if done < at {
                        return later.search(slice(clean, done, at), 0).is_none();
                    }
                }
            }
        }
        if ch == '}' {
            depth += 1;
        } else if ch == '{' && depth != 0 {
            depth -= 1;
        }
    }
    false
}

fn staged(source: &[char], name: &[char]) -> Vec<Vec<Edit>> {
    let Some(b) = body(source, name) else { return vec![] };
    let (clean, opening, end) = (&b.clean, b.opening, b.end);
    let text = slice(clean, opening, end);
    if re(r"\bgoto\b").search(text, 0).is_some() {
        return vec![];
    }
    let mut edits = vec![];
    let pattern = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({NUMBER})\s*;\s*?\n[ \t]*([^;{{}}\n]+?)\s*(?<![=!<>+\-*/&|^])=\s*\2\s*;"
    ));
    let wide_decl = |l: &str| re_m(&format!(r"^[ \t]+(?:register[ \t]+)?{WIDE}[ \t]+{l}[ \t]*;[ \t]*\n"));
    for hit in finditer(&pattern, clean, opening, end) {
        let g = |k: usize| &clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()];
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let local = g(2);
        let l: String = escape(local).iter().collect();
        let Some(declared) = wide_decl(&l).search(text, 0) else { continue };
        if re(&format!(r"(?&)\s*{l}\b")).search(text, 0).is_some() {
            continue;
        }
        let target_text = g(4);
        if re(&format!(r"\b{l}\b")).search(target_text, 0).is_some() {
            continue;
        }
        let prefix = rstrip(slice(clean, opening, hs));
        if !matches!(prefix.last(), Some('{') | Some(';') | Some('}')) {
            continue;
        }
        let decl = (opening + declared[0].unwrap(), opening + declared[1].unwrap());
        let others: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){l}\b"))
            .find_all(text)
            .into_iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(s, _)| !(hs <= opening + s && opening + s < he) && !(decl.0 <= opening + s && opening + s < decl.1))
            .collect();
        let write = re(r"\s*=(?!=)");
        let reads: Vec<(usize, usize)> = others.iter().copied().filter(|&(_, e)| write.match_at(&text[e..], 0).is_none()).collect();
        if !reads.iter().all(|&(s, _)| dominated(clean, opening, opening + s, local)) {
            continue;
        }
        let target = slice(source, hit[8].unwrap(), hit[9].unwrap());
        let mut t = g(1).to_vec();
        t.extend_from_slice(target);
        t.extend(cs(" = "));
        t.extend_from_slice(g(3));
        t.push(';');
        let mut found: Vec<Edit> = vec![(hs, he, t)];
        if others.is_empty() {
            found.push((decl.0, decl.1, vec![]));
        }
        edits.push(found);
    }
    edits
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    e.reverse();
    splice(source.to_vec(), &e)
}

fn arrays(source: &[char]) -> Vec<Vec<Edit>> {
    let clean = blank(source);
    let mut result = vec![];
    let decls = re_m(&format!(r"^[ \t]*extern\s+({IDENT})\s+({IDENT})\s*;"));
    let before1 = re(r"\(\s*&\s*$");
    let after1 = re(r"\s*\)(?=\s*\[)");
    let before2 = re(r"\*\s*\(\s*&\s*$");
    let after2 = re(&format!(r"\s*\+\s*({IDENT})\s*\)"));
    for decl in decls.find_all(&clean) {
        let ty: String = clean[decl[2].unwrap()..decl[3].unwrap()].iter().collect();
        let symbol = clean[decl[4].unwrap()..decl[5].unwrap()].to_vec();
        let Some(element) = ELEMENTS.iter().find(|e| e.0 == ty).map(|e| e.1) else { continue };
        let sy: String = symbol.iter().collect();
        let uses: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){sy}\b"))
            .find_all(&clean)
            .into_iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(s, _)| s != decl[4].unwrap())
            .collect();
        let mut edits: Vec<Edit> = vec![];
        let mut broke = false;
        for (us, ue) in uses {
            let mut indexed: Option<Edit> = None;
            let (b, a) = (before1.search(&clean[..us], 0), after1.match_at(&clean[ue..], 0));
            if let (Some(b), Some(a)) = (b, a) {
                indexed = Some((b[0].unwrap(), ue + a[1].unwrap(), symbol.clone()));
            } else {
                let (b, a) = (before2.search(&clean[..us], 0), after2.match_at(&clean[ue..], 0));
                if let (Some(b), Some(a)) = (b, a) {
                    let mut t = symbol.clone();
                    t.push('[');
                    t.extend_from_slice(&clean[ue + a[2].unwrap()..ue + a[3].unwrap()]);
                    t.push(']');
                    indexed = Some((b[0].unwrap(), ue + a[1].unwrap(), t));
                }
            }
            match indexed {
                None => {
                    broke = true;
                    break;
                }
                Some(i) => edits.push(i),
            }
        }
        if !broke && !edits.is_empty() {
            edits.push((decl[2].unwrap(), decl[5].unwrap(), cs(&format!("{element} {sy}[]"))));
            result.push(edits);
        }
    }
    result
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let _ = strip;
    let mut result: Vec<(Text, Text)> = vec![];
    let emit = |result: &mut Vec<(Text, Text)>, family: &str, text: Text| {
        if text != source && !result.iter().any(|(_, t)| *t == text) && result.len() < LIMIT * 3 {
            result.push((cs(family), text));
        }
    };
    let st = staged(source, name);
    let inlined: Vec<Text> = st.iter().take(LIMIT).map(|e| apply(source, e)).collect();
    for t in &inlined {
        emit(&mut result, STAGED, t.clone());
    }
    if find(source, name).is_none() {
        return result;
    }
    let arr = arrays(source);
    for e in arr.iter().take(LIMIT) {
        emit(&mut result, ARRAY_INDEX, apply(source, e));
    }
    if arr.len() > 1 {
        let all: Vec<Edit> = arr.iter().flatten().cloned().collect();
        emit(&mut result, ARRAY_INDEX, apply(source, &all));
    }
    for t in &inlined {
        for e in arrays(t).iter().take(LIMIT) {
            emit(&mut result, BOTH, apply(t, e));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_constant_index.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
