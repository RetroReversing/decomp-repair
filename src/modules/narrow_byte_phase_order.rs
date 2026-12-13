//! narrow_byte_phase_order.py: a masked-result and bounded-offset scratch narrowed to u8, with a sibling computation
//! ordered first. Complete.
use super::case_temporary_repairs::depth_at;
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape, pointer_pair_repairs};

type Text = Vec<char>;

const FAMILY: &str = "narrow_byte_phase_order";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header='')`: `[(FAMILY, source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if pointer_pair_repairs::context(source, name, header, false).is_none() {
        return vec![];
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:define|undef)\s+(?:s32|u8)\b|\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s32|u8)\s*;").search(&context, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let decls = finditer(&declaration, clean, part.opening + 1, part.end);
    let name_of = |d: &Vec<Option<usize>>| group(clean, d, 3).to_vec();
    let type_is = |d: &Vec<Option<usize>>, t: &str| strip(group(clean, d, 2)) == &cs(t)[..];
    let mut result = vec![];
    for decl in &decls {
        if !type_is(decl, "s32") || depth_at(clean, part.opening + 1, decl[0].unwrap()) != 0 {
            continue;
        }
        let scratch = name_of(decl);
        if decls.iter().filter(|d| name_of(d) == scratch).count() != 1 {
            continue;
        }
        let sc = esc(&scratch);
        let body = slice(clean, part.opening + 1, part.end);
        if re(&format!(r"(?&)\s*{sc}\b|\bsizeof\s*\(?\s*{sc}\b")).search(body, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{sc}\b")).find_all(body).len() != 6 {
            continue;
        }
        let shape = re(&format!(
            r"(?P<phase>{IDENT})\s*=\s*\(\s*(?P<channel>{IDENT})\s*&\s*(?:0[xX][fF]{{2}}|255)\s*\)\s*;\s*{sc}\s*=\s*(?P=phase)\s*\*\s*(?:0x10|16)\s*;\s*(?P<bend>(?P<value>{IDENT})\s*=\s*[^;{{}}]+;)"
        ));
        for hit in finditer(&shape, clean, part.opening + 1, part.end) {
            let (phase, channel, value) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec(), group(clean, &hit, 4).to_vec());
            let mut four = vec![scratch.clone(), phase.clone(), channel.clone(), value.clone()];
            four.sort();
            four.dedup();
            if four.len() != 4 {
                continue;
            }
            let has_u8 = |n: &Text| decls.iter().any(|d| name_of(d) == *n && type_is(d, "u8"));
            if !has_u8(&phase) || !has_u8(&channel) {
                continue;
            }
            let region = slice(clean, part.opening, part.end);
            let shadows = |var: &Text| {
                re_m(&format!(r"(?:^|[;{{}}])[ \t]*[A-Za-z_][\w \t*]*[ \t*]{}\s*[;=]", esc(var))).find_all(region).len()
            };
            if [&scratch, &phase, &channel].iter().any(|v| shadows(v) != 1) {
                continue;
            }
            let ch = esc(&channel);
            if re(&format!(r"\b{ch}\s*=\s*{IDENT}\s*&\s*(?:0[xX][fF]|15)\s*;")).search(body, 0).is_none() {
                continue;
            }
            let mut broke = false;
            for var in [&phase, &channel] {
                let v = esc(var);
                if re(&format!(r"\b{v}\s*(?:\+\+|--|[+*/%&|^\-]?=(?!=))")).find_all(body).len() != 1 || re(&format!(r"(?&)\s*{v}\b")).search(body, 0).is_some() {
                    broke = true;
                    break;
                }
            }
            if broke {
                continue;
            }
            let (bs, be) = (hit[6].unwrap(), hit[7].unwrap());
            let bend = slice(clean, bs, be);
            let eq = bend.iter().position(|&c| c == '=').unwrap();
            let expr = &bend[eq + 1..bend.len() - 1];
            let names = [&scratch, &phase, &value].iter().map(|n| esc(n)).collect::<Vec<_>>().join("|");
            if re(&format!(r"\b(?:{names})\b")).search(expr, 0).is_some()
                || re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|{IDENT}\s*\(")).search(expr, 0).is_some()
            {
                continue;
            }
            if re(&format!(r"\b{sc}\s*=(?!=)")).find_all(body).len() != 2 {
                continue;
            }
            let pan = re(&format!(r"\b{sc}\s*=\s*({IDENT})\s*\([^;{{}}]*\)\s*;")).search(body, 0);
            let Some(pan) = pan else { continue };
            let callee = group(body, &pan, 1);
            if re(&format!(r"\bs32\s+{}\s*\([^;{{}}]*\)\s*;", esc(callee))).search(slice(clean, 0, part.opening), 0).is_none() {
                continue;
            }
            if re(&format!(r"\b{sc}\s*&\s*(?:0[xX][fF]{{2}}|255)\b")).find_all(body).len() != 1 {
                continue;
            }
            if re(&format!(r"\b{sc}\s*\+\s*M2C_FIELD\s*\(")).find_all(body).len() != 2 {
                continue;
            }
            let hs = hit[0].unwrap();
            let setup = slice(source, hs, bs);
            let bend_text = slice(source, bs, be);
            let line = source[..hs.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let lead = slice(source, line, hs);
            let indent: Text = lead.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut replacement = bend_text.to_vec();
            replacement.push('\n');
            replacement.extend(indent);
            replacement.extend_from_slice(rstrip(setup));
            let ts = decl[4].unwrap();
            result.push((FAMILY.to_string(), edit(source, &[(ts, ts + 3, cs("u8")), (hs, hit[1].unwrap(), replacement)])));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_byte_phase_order.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
