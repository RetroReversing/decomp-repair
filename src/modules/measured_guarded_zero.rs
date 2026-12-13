//! measured_guarded_zero.py: sink a local zero initialization into its measured call-guarded block.
//!
//! `None` (keep the Python): `normalized_integer_lines` hands over (a hexadecimal digit that is not ASCII).
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, span};
use super::escape;

type Text = Vec<char>;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn join_lines(lines: &[Text]) -> Text {
    lines.join(&'\n')
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = join_lines(&normalized_integer_lines(&lefts)?);
    let candidate = join_lines(&normalized_integer_lines(&rights)?);
    let none = Some(vec![]);
    let t_re = re(&format!(r"jal ({IDENT})\nsw \$s0, \d+\(\$sp\)\nbeqz \$v0, \d+\nmove \$s1, \$zero"));
    let Some(measured) = t_re.search(&target, 0) else { return none };
    let callee = group(&target, &measured, 1).to_vec();
    if re(&format!(r"jal {}\nsw \$s0, \d+\(\$sp\)\nbeqz \$v0, \d+\nnop", esc(&callee))).search(&candidate, 0).is_none() {
        return none;
    }
    if re(r"move \$s1, \$zero\n").search(&candidate, 0).is_none() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let body = part.body().to_vec();
    if re(r"\b(?:volatile|asm|__asm__|goto|setjmp|longjmp)\b|(?<![?:]):(?!:)").search(&body, 0).is_some() {
        return none;
    }
    let init = re(&format!(r"\b({IDENT})\s*=\s*0\s*;\s*if\s*\("));
    for m in finditer(&init, &body, 0, body.len()) {
        let local = group(&body, &m, 1).to_vec();
        let el = esc(&local);
        let word = re(&format!(r"\b{el}\b"));
        let (m_start, m_end) = span(&m, 0);
        let cond_open = part.opening + 1 + m_end - 1;
        let Some(cond_end) = close_paren(&part.clean, cond_open) else { continue };
        let cond = &part.clean[cond_open + 1..cond_end - 1];
        if word.search(cond, 0).is_some() || re(&format!(r"\b{}\s*\(", esc(&callee))).search(cond, 0).is_none() {
            continue;
        }
        let Some(brace) = re(r"\s*\{").match_at(&part.clean[cond_end..], 0) else { continue };
        let opening = cond_end + brace[1].unwrap() - 1;
        let Some(end) = close(&part.clean, opening, '{', '}') else { continue };
        if word.search(&part.clean[opening + 1..end - 1], 0).is_none() {
            continue;
        }
        if end < part.end - 1 && word.search(&part.clean[end..part.end - 1], 0).is_some() {
            continue;
        }
        let decls = finditer(&re(&format!(r"\b(?:s32|u32|int)\s+{el}\s*;")), &body[..m_start], 0, m_start);
        if decls.len() != 1 || re(&format!(r"(?&)\s*{el}\b")).search(&body, 0).is_some() {
            continue;
        }
        if word.search(&body[decls[0][1].unwrap()..m_start], 0).is_some() {
            continue;
        }
        let mut context = source.to_vec();
        context.push('\n');
        context.extend_from_slice(header);
        if re_m(&format!(r"^\s*#\s*define\s+{el}\b")).search(&context, 0).is_some() {
            continue;
        }
        let start = part.opening + 1 + m_start;
        let zero = re(&format!(r"{el}\s*=\s*0\s*;")).match_at(&part.clean[start..], 0)?;
        let stop = start + zero[1].unwrap();
        if source[start..stop] != part.clean[start..stop] {
            continue;
        }
        let mut ins = chars("\n        ");
        ins.extend_from_slice(&local);
        ins.extend(chars(" = 0;"));
        return Some(vec![(
            "measured_guarded_zero".to_string(),
            edit(source, &[(start, stop, vec![]), (opening + 1, opening + 1, ins)]),
        )]);
    }
    none
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_guarded_zero.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
