//! expression_repairs.py: small source hypotheses (masks as casts, narrow copy coalescing, scaled pointer sums, address
//! literals, cached pointer globals, an inlined sum helper). `narrow_chains.variants` is the already ported module.
use super::csource::{blank, find, sub_with};
use super::{cs, escape, narrow_chains, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 6;

fn re(s: &str) -> Regex {
    rx(&[&cs(&s.replace("@I", IDENT))], 0)
}

/// A pattern built from parts where the names are matched literally (`re.escape`).
fn pat(parts: &[&[char]]) -> Regex {
    rx(parts, 0)
}

fn lstrip(t: &[char]) -> &[char] {
    &t[t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len())..]
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn group(t: &[char], m: &[Option<usize>], n: usize) -> Text {
    t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec()
}

fn startswith(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.len() >= p.len() && t[..p.len()] == p[..]
}

fn contains(t: &[char], c: char) -> bool {
    t.contains(&c)
}

/// `variants(source, name, arch)`: the rewritten sources.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<Text> {
    let span = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    let clean = blank(source);
    let head = cat(&[&cs(r"\b"), &escape(name), &cs(r"\s*\([^{};]*\)\s*{")]);
    let definition = match pat(&[&head]).search(&clean[span.0..span.1], 0) {
        Some(d) => d,
        None => return vec![],
    };
    let opening = span.0 + definition[1].unwrap() - 1;
    if contains(&clean[opening..span.1], '#') {
        return vec![];
    }
    let body = &clean[opening..span.1];
    let mut result: Vec<Text> = narrow_chains::variants(source, name);

    fn edit(result: &mut Vec<Text>, source: &[char], start: usize, end: usize, replacement: &[char]) {
        let mut c = source[..start].to_vec();
        c.extend_from_slice(replacement);
        c.extend_from_slice(&source[end.min(source.len())..]);
        if !result.contains(&c) {
            result.push(c);
        }
    }

    let mask = re(r"\(\s*(@I(?:\s*(?:->|\.)\s*@I)*)\s*([+-])\s*(@I|0[xX][0-9a-fA-F]+|[0-9]+)\s*\)\s*&\s*(0[xX](?:[fF]{4}|[fF]{2}))(?![\w.])");
    for m in mask.find_all(body) {
        let typ = if m[9].unwrap() - m[8].unwrap() == 6 { "unsigned short" } else { "unsigned char" };
        let mut r = cs(&format!("({typ})("));
        r.extend(group(body, &m, 1));
        r.push(' ');
        r.extend(group(body, &m, 2));
        r.push(' ');
        r.extend(group(body, &m, 3));
        r.push(')');
        edit(&mut result, source, opening + m[0].unwrap(), opening + m[1].unwrap(), &r);
        if result.len() >= 2 {
            break;
        }
    }

    let narrow = re(r"\b(?:s32|int)\s+(@I)\s*;\s*(u16|u8)\s+(@I)\s*;");
    for decl in narrow.find_all(body) {
        let (wide, t, small) = (group(body, &decl, 1), group(body, &decl, 2), group(body, &decl, 3));
        let assignment = pat(&[&cs(r"\b"), &escape(&small), &cs(r"\s*=\s*"), &escape(&wide), &cs(r"\s*;")]).find_all(body);
        let writes = pat(&[&cs(r"\b"), &escape(&small), &cs(r"\s*=(?!=)")]).find_all(body);
        if assignment.len() != 1 || writes.len() != 1 {
            continue;
        }
        let copy = &assignment[0];
        let (cs0, ce0) = (copy[0].unwrap(), copy[1].unwrap());
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        if cs0 < de {
            continue;
        }
        let mut changed = source[..opening + cs0].to_vec();
        changed.extend_from_slice(&source[(opening + ce0).min(source.len())..]);
        let new_decl = cat(&[&t, &cs(" "), &wide, &cs(";")]);
        let mut c2 = changed[..opening + ds].to_vec();
        c2.extend_from_slice(&new_decl);
        c2.extend_from_slice(&changed[(opening + de).min(changed.len())..]);
        let changed = c2;
        let stop = (span.1 as isize - (ce0 - cs0) as isize - (de - ds) as isize + new_decl.len() as isize) as usize;
        let region = changed[opening..stop.min(changed.len())].to_vec();
        let replaced = pat(&[&cs(r"\b"), &escape(&small), &cs(r"\b")]).find_all(&region);
        let mut region2 = vec![];
        let mut at = 0;
        for m in replaced {
            region2.extend_from_slice(&region[at..m[0].unwrap()]);
            region2.extend_from_slice(&wide);
            at = m[1].unwrap();
        }
        region2.extend_from_slice(&region[at..]);
        if t == cs("u16") {
            let narrowed = re(r"\(([^;{}()]+-[^;{}()]+)\)\s*&\s*0x[Ff]{4}\b");
            region2 = sub_with(&narrowed, &region2.clone(), |t, m| cat(&[&cs("(u16)("), &t[m[2].unwrap()..m[3].unwrap()], &cs(")")]));
        }
        let mut cand = changed[..opening].to_vec();
        cand.extend(region2);
        cand.extend_from_slice(&changed[stop.min(changed.len())..]);
        if !result.contains(&cand) {
            result.push(cand);
        }
        break;
    }

    let known: Vec<Text> = ["mips", "ppc", "x86", "arm", "thumb"].iter().map(|s| cs(s)).collect();
    let on_arch = known.contains(&arch.to_vec());
    if on_arch {
        let scaled = re(r"\(\s*([su](?:8|16|32))\s*\*\s*\)\s*(@I)\s*\+\s*(@I)(?!\w|\s*\()");
        for m in scaled.find_all(body) {
            let tail = lstrip(&body[m[1].unwrap()..]);
            if !(startswith(tail, ";") || startswith(tail, ")") || startswith(tail, ",") || startswith(tail, "]")) || startswith(tail, "++") || startswith(tail, "--") {
                continue;
            }
            let ty = group(body, &m, 1);
            let bits: usize = ty[1..].iter().collect::<String>().parse().unwrap();
            let scale = bits / 8;
            let r = cat(&[&cs("("), &ty, &cs(" *)("), &group(body, &m, 3), &cs(&format!(" * {scale} + (int)")), &group(body, &m, 2), &cs(")")]);
            edit(&mut result, source, opening + m[0].unwrap(), opening + m[1].unwrap(), &r);
            if result.len() >= 4 {
                break;
            }
        }

        let arrays: Vec<Text> = re(r"\bextern\s+(?:volatile\s+|const\s+)?(?:unsigned\s+)?\w+\s+(D_[0-9A-Fa-f]{8})\s*\[\s*\]\s*;")
            .find_all(&clean[..opening])
            .iter()
            .map(|m| group(&clean, m, 1))
            .collect();
        let address = re(r"\(\s*(?:u32|s32|unsigned\s+int|int)\s*\)\s*(\()?\s*(&\s*)?(D_[0-9A-Fa-f]{8})(?!\w)\s*(?(1)\))");
        for m in address.find_all(body) {
            let sym = group(body, &m, 3);
            if m[4].is_some() || arrays.contains(&sym) {
                let mut r = cs("0x");
                r.extend_from_slice(&sym[2..]);
                edit(&mut result, source, opening + m[0].unwrap(), opening + m[1].unwrap(), &r);
                if result.len() >= 4 {
                    break;
                }
            }
        }
    }

    let variable = cs("__repair_cached_pointer");
    let globals = re(r"\bextern\s+((?:void|char|u8|s8|s32|u32)\s*\*)\s*(@I)\s*;").find_all(&clean[..opening]);
    for declaration in globals {
        let ty = group(&clean, &declaration, 1);
        let global_name = group(&clean, &declaration, 2);
        let call = pat(&[&cs(&format!(r"\b{IDENT}\s*\(\s*(")), &escape(&global_name), &cs(r")\s*,")]);
        for m in call.find_all(body) {
            let mut stack: Vec<usize> = vec![];
            for (pos, &ch) in body[..m[0].unwrap()].iter().enumerate() {
                if ch == '{' {
                    stack.push(pos);
                } else if ch == '}' && !stack.is_empty() {
                    stack.pop();
                }
            }
            let top = match stack.last() {
                Some(&t) if contains(&body[t + 1..m[0].unwrap()], '=') => t,
                _ => continue,
            };
            let var_re = cat(&[&cs(r"\b"), &variable, &cs(r"\b")]);
            if pat(&[&var_re]).search(&clean, 0).is_some() {
                continue;
            }
            let at = opening + top + 1;
            let mut cand = source[..opening + m[2].unwrap()].to_vec();
            cand.extend_from_slice(&variable);
            cand.extend_from_slice(&source[opening + m[3].unwrap()..]);
            let mut c2 = cand[..at].to_vec();
            c2.extend(cat(&[&cs("\n"), &ty, &variable, &cs(" = "), &global_name, &cs(";\n")]));
            c2.extend_from_slice(&cand[at..]);
            if !result.contains(&c2) {
                result.push(c2);
            }
            break;
        }
        if result.len() >= LIMIT {
            break;
        }
    }

    let helper = cs("__repair_inline_sum");
    let helper_re = cat(&[&cs(r"\b"), &helper, &cs(r"\b")]);
    if on_arch && pat(&[&helper_re]).search(&clean, 0).is_none() {
        let locals: Vec<Text> = re(r"(?:^|(?<=[;{}]))\s*(?:s32|int)\s+(@I)\s*;").find_all(body).iter().map(|m| group(body, m, 1)).collect();
        for m in re(r"\b(@I)\s*=\s*(@I)\s*\+\s*(@I)\s*;").find_all(body) {
            let (lhs, a, b) = (group(body, &m, 1), group(body, &m, 2), group(body, &m, 3));
            if !(locals.contains(&lhs) && locals.contains(&a) && locals.contains(&b)) {
                continue;
            }
            let mut cand = cs("static inline int ");
            cand.extend_from_slice(&helper);
            cand.extend(cs("(int left, int right)\n{\n  return left + right;\n}\n\n"));
            cand.extend_from_slice(&source[..opening + m[0].unwrap()]);
            cand.extend(cat(&[&lhs, &cs(" = "), &helper, &cs("("), &a, &cs(", "), &b, &cs(");")]));
            cand.extend_from_slice(&source[opening + m[1].unwrap()..]);
            if !result.contains(&cand) {
                result.push(cand);
            }
            if result.len() >= LIMIT {
                break;
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "expression_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |t| s(t))),
        _ => None,
    }
}
