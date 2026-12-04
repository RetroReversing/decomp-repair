//! staged_store_first.py: a value computed into a local, other locals derived from it, and only then stored: the store first.
//! Complete.
use super::integer_repair_support::edit;
use super::line_scan::{mentions, words};
use super::pattern_repairs::re;
use super::reload_temp_inline::{def, pure, Func};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape, rx};

type Text = Vec<char>;

const FAMILY: &str = "staged_store_first";
const LIMIT: usize = 6;
const CAST_LVALUE: &str = r"\(\*\((?P<type>[A-Za-z_][\w ]*?) \*\)\([^;=]*\)\)";
const MEMBER_LVALUE: &str = r"[A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*|\[[^\];=]+\])+";

fn width(name: &[char]) -> Option<u8> {
    let spaced: Text = name.iter().flat_map(|&c| if c == '*' { vec![' ', '*'] } else { vec![c] }).collect();
    let joined: Vec<String> = spaced.split(|c| crate::scan::py_isspace(*c)).filter(|p| !p.is_empty()).map(|p| p.iter().collect()).collect();
    let key = joined.join(" ");
    match key.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(1),
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        "s32" | "u32" | "int" | "unsigned" | "unsigned int" | "long" | "unsigned long" => Some(4),
        _ => None,
    }
}

fn idents(t: &[char]) -> Vec<Text> {
    re(r"[A-Za-z_]\w*").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn local_width(f: &Func, t: &[char]) -> Option<u8> {
    let pat = cs(r"(?P<type>(?:[A-Za-z_]\w*[ \t]+)+?)\**[ \t]*(?P<names>[A-Za-z_]\w*(?:[ \t]*,[ \t]*\**[ \t]*[A-Za-z_]\w*)*);");
    for &k in &f.declarations {
        let s = f.body[k].stripped();
        if let Some(m) = fullmatch(&[&pat], 0, s) {
            if idents(grp(s, &m, 2).unwrap()).iter().any(|n| n == t) {
                let ty = grp(s, &m, 1).unwrap();
                let removed = replace_all(ty, "register", "");
                return width(strip(&removed));
            }
        }
    }
    None
}

fn replace_all(t: &[char], from: &str, to: &str) -> Text {
    let s: String = t.iter().collect();
    s.replace(from, to).chars().collect()
}

fn member_width(lvalue: &[char], cast_type: Option<&[char]>, text: &[char]) -> Option<u8> {
    if let Some(c) = cast_type {
        return width(c);
    }
    let member = idents(lvalue).pop()?;
    let r = rx(&[&cs(r"(?:^|[;{])\s*((?:unsigned |signed )?[A-Za-z_]\w*)[ \t]+"), &escape(&member), &cs(r"[ \t]*;")], 0);
    let mut found: Vec<Option<u8>> = vec![];
    for m in r.find_all(text) {
        let w = width(grp(text, &m, 1).unwrap());
        if !found.contains(&w) {
            found.push(w);
        }
    }
    if found.len() == 1 { found[0] } else { None }
}

fn marker(lvalue: &[char]) -> Option<Text> {
    let r = re(r"0[xX][0-9A-Fa-f]+|[A-Za-z_]\w*");
    r.find_all(lvalue).last().map(|m| lvalue[m[0].unwrap()..m[1].unwrap()].to_vec())
}

/// `variants(source, name, header='')`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let f = Func::new(source, name);
    if !f.ok {
        return vec![];
    }
    let mut out = vec![];
    let body = &f.body;
    let store_re = cs(&format!(r"(?P<l>{CAST_LVALUE}|{MEMBER_LVALUE}) = (?P<t>[A-Za-z_]\w*);"));
    for b in 0..body.len() {
        let line = body[b].stripped();
        let Some(store) = fullmatch(&[&store_re], 0, line) else { continue };
        let lvalue = grp(line, &store, 1).unwrap().to_vec();
        let t = grp(line, &store, 3).unwrap().to_vec();
        if !f.locals.contains(&t) || !pure(&lvalue) {
            continue;
        }
        let mk = marker(&lvalue);
        let mut a = b as isize - 1;
        while a >= 0 {
            let s = body[a as usize].stripped();
            if let Some((dt, _)) = def(s) {
                if dt == t {
                    break;
                }
            }
            let avoid: std::collections::BTreeSet<Text> = [t.clone()].into_iter().collect();
            let bad = !f.local_set(s, &avoid)
                || match &mk {
                    None => true,
                    Some(m) => rx(&[&cs(r"\b"), &escape(m), &cs(r"\b")], 0).search(&body[a as usize].text, 0).is_some(),
                }
                || words(&lvalue).iter().any(|w| f.assigned.contains(w) && mentions(&body[a as usize].text, w));
            if bad {
                a = -1;
                break;
            }
            a -= 1;
        }
        if a < 0 || a == b as isize - 1 {
            continue;
        }
        let a = a as usize;
        let (_, e) = def(body[a].stripped()).unwrap();
        if !pure(&e) || mentions(&e, &t) {
            continue;
        }
        let cast = fullmatch(&[&cs(CAST_LVALUE)], 0, &lvalue);
        let cast_type = cast.as_ref().map(|m| grp(&lvalue, m, 1).unwrap());
        let mut ctx = source.to_vec();
        ctx.push('\n');
        ctx.extend_from_slice(header);
        let (w, wanted) = (member_width(&lvalue, cast_type, &ctx), local_width(&f, &t));
        if w.is_none() || w != wanted {
            continue;
        }
        let indent: Text = body[a].source.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut first = indent.clone();
        first.extend_from_slice(&lvalue);
        first.extend(cs(" = "));
        first.extend_from_slice(&e);
        first.extend(cs(";\n"));
        first.extend_from_slice(&indent);
        first.extend_from_slice(&t);
        first.extend(cs(" = "));
        first.extend_from_slice(&lvalue);
        first.extend(cs(";\n"));
        out.push((FAMILY.to_string(), edit(source, &[(body[a].start, body[a].end, first), (body[b].start, body[b].end, vec![])])));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_store_first.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
