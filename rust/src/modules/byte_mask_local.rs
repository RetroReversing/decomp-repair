//! byte_mask_local.py: a word local whose only assigned value is masked to one byte is declared u8. Complete;
//! `variants` answers `Err(Ni)` where Python's `int(literal, 0)` would raise (a decimal literal with a leading zero).
use super::case_temporary_repairs::depth_at;
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape};

type Text = Vec<char>;
pub struct Ni;

const FAMILY: &str = "byte_mask_local";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `int(text, 0) <= 0x7fffff` for a literal the pattern accepted; `Err(Ni)` where `int` raises.
fn small_scale(lit: &[char]) -> Result<bool, Ni> {
    let hex = lit.len() > 1 && lit[0] == '0' && (lit[1] == 'x' || lit[1] == 'X');
    let digits = if hex { &lit[2..] } else { lit };
    if !hex && digits.len() > 1 && digits[0] == '0' && digits.iter().any(|&c| c != '0') {
        return Err(Ni);
    }
    let mut v: u128 = 0;
    for &c in digits {
        let d = c.to_digit(16).ok_or(Ni)? as u128;
        v = v.saturating_mul(if hex { 16 } else { 10 }).saturating_add(d);
    }
    Ok(v <= 0x7fffff)
}

/// `variants(source, name, header='')`: `[(FAMILY, source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(vec![]),
    };
    if re(r"\bvolatile\b").search(slice(&clean, opening, end), 0).is_some() {
        return Ok(vec![]);
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:define|undef)\s+u8\b|\btypedef\b[^;]*\bvolatile\b[^;]*\bu8\s*;").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let decls = finditer(&declaration, &clean, opening + 1, end);
    let mut out = vec![];
    for decl in &decls {
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        let var = group(&clean, decl, 3);
        let kind = strip(group(&clean, decl, 2));
        if !(kind == &cs("s32")[..] || kind == &cs("int")[..]) || depth_at(&clean, opening + 1, ds) != 0 {
            continue;
        }
        if decls.iter().filter(|d| group(&clean, d, 3) == var).count() != 1 {
            continue;
        }
        let v = esc(var);
        if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{v}\b")).search(&context, 0).is_some() {
            continue;
        }
        let body = slice(&clean, de, end);
        if re(&format!(r"(?:&\s*|\+\+\s*|--\s*|\bsizeof\s*\(?\s*){v}\b")).search(body, 0).is_some() {
            continue;
        }
        let writes = re(&format!(r"\b{v}\s*(?:\+\+|--|[+*/%&|^\-]?=(?!=))")).find_all(body);
        if writes.len() != 1 {
            continue;
        }
        let w0 = writes[0][0].unwrap();
        let assign_re = re(&format!(r"\b{v}\s*=\s*\(?\s*[A-Za-z_]\w*\s*&\s*(?:0[xX][fF]{{2}}|255)[uU]?\s*\)?\s*;"));
        let Some(assignment) = assign_re.match_at(&body[w0..], 0) else { continue };
        let rhs_end = w0 + assignment[1].unwrap();
        let eq_before = re(r"==\s*$");
        let scale_re = re(r"\s*\*\s*(0[xX][0-9a-fA-F]+|\d+)\b");
        let mut rejected = false;
        for u in re(&format!(r"\b{v}\b")).find_all(&body[rhs_end..]) {
            let (us, ue) = (u[0].unwrap(), u[1].unwrap());
            if eq_before.search(&body[..rhs_end + us], 0).is_some() {
                continue;
            }
            let rest = &body[rhs_end + ue..];
            match scale_re.match_at(rest, 0) {
                Some(sc) => {
                    if !small_scale(group(rest, &sc, 1))? {
                        rejected = true;
                        break;
                    }
                }
                None => {
                    rejected = true;
                    break;
                }
            }
        }
        if rejected {
            continue;
        }
        let shadow = re_m(&format!(r"(?:^|[;{{}}])[ \t]*[A-Za-z_][\w \t*]*[ \t*]{v}\s*[;=]"));
        if shadow.find_all(slice(&clean, opening, end)).len() != 1 {
            continue;
        }
        let type_start = decl[4].unwrap();
        let type_end = type_start + rstrip(group(&clean, decl, 2)).len();
        let mut child = source[..type_start].to_vec();
        child.extend(cs("u8"));
        child.extend_from_slice(&source[type_end..]);
        out.push((FAMILY.to_string(), child));
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_mask_local.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                Err(Ni) => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
