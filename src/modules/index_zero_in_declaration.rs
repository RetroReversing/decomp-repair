//! index_zero_in_declaration.py: move loop index zeroing to declaration, and rewrite `(0 * K) + base` walks.
//! Returns `None` (`"ni"`) when `(0 * step)` in `_walks` fails Python `int(..., 0)` (e.g. octal `010` or >4300 digits);
//! evaluates `_walks` even if `_late_zero` already reached `LIMIT` so octal errors still match Python.
use super::cs;
use super::csource::{sl, strip};
use super::integer_repair_support::{address_taken, edit, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave10_p_util::{gn, gno, gspan, rxf};
use super::wave3_m_util::int0;
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "index_zero_in_declaration";
const WALK_FAMILY: &str = "m2c_zero_index_walk";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn size_of(kind: &str) -> Option<usize> {
    match kind {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "int" | "f32" | "float" => Some(4),
        _ => None,
    }
}

fn declaration_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        rxf(
            r"\s*(?:@ID@\s+)*?@ID@[\s*]+@ID@\s*(?:\[[^\]]*\]\s*)*(?:=[^;{}]*(?:\{[^{}]*\})?)?;",
            0,
        )
    })
}
fn not_declaration_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*(?:return|goto|else|case|break|continue)\b"))
}
fn late_decl_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"(?<=[;{{}}])\n(?P<indent>[ \t]*)(?P<type>{INTEGER})\s+(?P<name>{IDENT})\s*;"
        ))
    })
}
fn if_switch_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:if|switch)\b"))
}
fn loop_label_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:for|while|do)\b|(?m:^[ \t]*[A-Za-z_]\w*:(?!:))"))
}
fn walk_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        let zero = format!(r"\(\s*0\s*\*\s*(?P<step>{NUMBER})\s*\)");
        let zero2 = format!(r"\(\s*0\s*\*\s*(?P<step2>{NUMBER})\s*\)");
        let cast = format!(r"(?:\(\s*{IDENT}[\s*]*\*\s*\)\s*)?");
        re(&format!(
            r"(?<=[;{{}}:])(?P<space>\s*)(?P<pointer>{IDENT})\s*=\s*{cast}(?:{zero}\s*\+\s*{cast}(?P<base>(?&)?{IDENT})|(?P<base2>(?&)?{IDENT})\s*\+\s*{zero2})\s*;"
        ))
    })
}

fn depth(body: &[char], at: usize) -> isize {
    let mut d = 0isize;
    for &c in &body[..at.min(body.len())] {
        if c == '{' {
            d += 1;
        } else if c == '}' {
            d -= 1;
        }
    }
    d
}

fn declarations(body: &[char]) -> (usize, Option<usize>) {
    let mut at = 1usize;
    let mut last = 1usize;
    let mut initialised: Option<usize> = None;
    let d_re = declaration_re();
    let nd_re = not_declaration_re();
    loop {
        let Some(hit) = d_re.match_at(body, at) else {
            return (last, initialised);
        };
        if nd_re.match_at(body, at).is_some() {
            return (last, initialised);
        }
        let h_start = hit[0].unwrap();
        let h_end = hit[1].unwrap();
        at = h_end;
        last = h_end;
        if body[h_start..h_end].contains(&'=') {
            initialised = Some(at);
        }
    }
}

fn late_zero(source: &[char], part: &View, body: &[char]) -> Vec<(String, Text)> {
    let mut out = vec![];
    let (top, initialised) = declarations(body);
    let d_re = late_decl_re();
    let is_re = if_switch_re();
    let ll_re = loop_label_re();
    for decl in finditer(d_re, body, 0, top) {
        let local = gn(body, &decl, d_re, "name");
        if address_taken(body, &local) {
            continue;
        }
        let esc_l = esc(&local);
        let decl_name_start = gspan(&decl, d_re, "name").unwrap().0;
        let mention_re = re(&format!(r"(?<![\w.])(?<!->){esc_l}\b"));
        let mentions: Vec<usize> = mention_re
            .find_all(body)
            .into_iter()
            .map(|m| m[0].unwrap())
            .filter(|&p| p != decl_name_start)
            .collect();
        if mentions.is_empty() {
            continue;
        }
        let sets_re = re(&format!(
            r"(?<=[;{{}}])(?P<space>\s*){esc_l}\s*=\s*(?P<value>-?{NUMBER})\s*;"
        ));
        let start = sets_re
            .find_all(body)
            .into_iter()
            .find(|hit| hit[0].unwrap() <= mentions[0] && mentions[0] < hit[1].unwrap() && depth(body, mentions[0]) == 1);
        let Some(start_m) = start else {
            continue;
        };
        let start_s = start_m[0].unwrap();
        let start_e = start_m[1].unwrap();
        if is_re.search(sl(body, top, start_s), 0).is_none() {
            continue;
        }
        let after = &body[start_e..];
        let Some(loop_m) = ll_re.search(after, 0) else {
            continue;
        };
        let local_re = re(&format!(r"\b{esc_l}\b"));
        if local_re.search(&after[loop_m[0].unwrap()..], 0).is_none() {
            continue;
        }
        let removed: Edit = (part.opening + start_s, part.opening + start_e, vec![]);
        let decl_type = gn(body, &decl, d_re, "type");
        let val = gn(body, &start_m, &sets_re, "value");
        let line = cs(&format!("{} {} = {};", st(&decl_type), st(&local), st(&val)));
        let decl_type_s = gspan(&decl, d_re, "type").unwrap().0;
        let decl_s = decl[0].unwrap();
        let decl_e = decl[1].unwrap();
        out.push((
            FAMILY.to_string(),
            edit(
                source,
                &[
                    removed.clone(),
                    (part.opening + decl_type_s, part.opening + decl_e, line.clone()),
                ],
            ),
        ));
        if let Some(init_at) = initialised {
            if init_at > decl_e {
                let indent = gn(body, &decl, d_re, "indent");
                let mut ins = vec!['\n'];
                ins.extend_from_slice(&indent);
                ins.extend_from_slice(&line);
                out.push((
                    FAMILY.to_string(),
                    edit(
                        source,
                        &[
                            removed,
                            (part.opening + decl_s, part.opening + decl_e, vec![]),
                            (part.opening + init_at, part.opening + init_at, ins),
                        ],
                    ),
                ));
            }
        }
    }
    out
}

fn walks(source: &[char], part: &View, body: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let mut out = vec![];
    let w_re = walk_re();
    let (top, _) = declarations(body);
    for hit in w_re.find_all(body) {
        let pointer = gn(body, &hit, w_re, "pointer");
        let base = gno(body, &hit, w_re, "base")
            .or_else(|| gno(body, &hit, w_re, "base2"))
            .unwrap();
        let step_raw = gno(body, &hit, w_re, "step")
            .or_else(|| gno(body, &hit, w_re, "step2"))
            .unwrap();
        let mut s_end = step_raw.len();
        while s_end > 0 && matches!(step_raw[s_end - 1], 'u' | 'U' | 'l' | 'L') {
            s_end -= 1;
        }
        let step_trimmed = &step_raw[..s_end];
        let is_hex = step_trimmed.len() >= 2
            && step_trimmed[0] == '0'
            && (step_trimmed[1] == 'x' || step_trimmed[1] == 'X');
        if !is_hex && step_trimmed.len() > 4300 {
            return Err(());
        }
        let step_opt = int0(step_trimmed)?;
        let Some(step_u128) = step_opt else {
            continue;
        };
        let esc_ptr = esc(&pointer);
        let decl_re = re(&format!(
            r"\n[ \t]*(?P<type>{IDENT}(?:\s+{IDENT})*?\s*\**?)\s*\*\s*{esc_ptr}\s*;"
        ));
        let Some(decl) = decl_re.search(slice(body, 0, top), 0) else {
            continue;
        };
        if address_taken(body, &pointer) {
            continue;
        }
        let decl_type = gn(body, &decl, &decl_re, "type");
        let element = strip(&decl_type);
        let expected_size = if element.last() == Some(&'*') {
            Some(4)
        } else {
            size_of(&st(element))
        };
        if expected_size.is_none_or(|sz| sz as u128 != step_u128) {
            continue;
        }
        let step = step_u128 as usize;
        let stepped = re(&format!(r"(?<![\w.]){esc_ptr}\s*(?:\+=\s*{step}|\+\+)\s*;"));
        let steps = stepped.find_all(body);
        let read_re = re(&format!(r"\*\s*{esc_ptr}\b(?!\s*(?:\[|->|\.|\+|-|=[^=]))"));
        let reads = read_re.find_all(&body[top..]);
        let uses = re(&format!(r"(?<![\w.])(?<!->){esc_ptr}\b")).find_all(body).len();
        if steps.len() != 1 || reads.is_empty() || uses != 3 + reads.len() {
            continue;
        }
        let base_ident = if base.first() == Some(&'&') {
            &base[1..]
        } else {
            &base[..]
        };
        let hit_e = hit[1].unwrap();
        if re(&format!(
            r"(?<![\w.]){}\s*(?:=[^=]|\+\+|--|\+=|-=)",
            esc(base_ident)
        ))
        .search(&body[hit_e..], 0)
        .is_some()
        {
            continue;
        }
        let ptr_str = st(&pointer);
        let mut counter: Option<String> = None;
        for n in 0..20 {
            let cand = if n == 0 {
                format!("{ptr_str}_index")
            } else {
                format!("{ptr_str}_index{n}")
            };
            if re(&format!(r"\b{}\b", esc(&cs(&cand))))
                .search(source, 0)
                .is_none()
            {
                counter = Some(cand);
                break;
            }
        }
        let Some(counter) = counter else {
            continue;
        };
        let sep = if element.last() == Some(&'*') { "" } else { " " };
        let element_read = cs(&format!(
            "(({}{sep}*){})[{counter}]",
            st(element),
            st(&base)
        ));
        let hit_s = hit[0].unwrap();
        let hit_ptr_s = gspan(&hit, w_re, "pointer").unwrap().0;
        let colon_sep = if !slice(body, hit_s, hit_e).is_empty()
            && super::pattern_repairs::rstrip(&body[..hit_s]).last() == Some(&':')
        {
            cs(";")
        } else {
            vec![]
        };
        let mut edits: Vec<Edit> = vec![
            (
                part.opening + top,
                part.opening + top,
                cs(&format!("\n    s32 {counter} = 0;")),
            ),
            (
                part.opening + decl[0].unwrap(),
                part.opening + decl[1].unwrap(),
                vec![],
            ),
            (part.opening + hit_ptr_s, part.opening + hit_e, colon_sep),
            (
                part.opening + steps[0][0].unwrap(),
                part.opening + steps[0][1].unwrap(),
                cs(&format!("{counter}++;")),
            ),
        ];
        for r in reads {
            edits.push((
                part.opening + top + r[0].unwrap(),
                part.opening + top + r[1].unwrap(),
                element_read.clone(),
            ));
        }
        out.push((WALK_FAMILY.to_string(), edit(source, &edits)));
    }
    Ok(out)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else {
        return Some(vec![]);
    };
    let body = slice(&part.clean, part.opening, part.end).to_vec();
    let mut out = late_zero(source, &part, &body);
    out.extend(walks(source, &part, &body).ok()?);
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "index_zero_in_declaration.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
