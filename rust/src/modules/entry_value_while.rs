//! entry_value_while.py: m2c's copy of a loop's entry value, written back as the `while` that reads the value where it
//! uses it. Complete for every argument (no keep-Python domain).
use super::c_scan::close as c_close;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, span, strip, sub, Caps};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "entry_value_while";
const LIMIT: usize = 4;
const ZERO: &str = r"(?:NULL|0x[0-9A-Fa-f]+|-?\d+(?:\.\d+)?[fFuUlL]*)";
const TYPE_WORDS: [&str; 13] = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "f64", "int", "char", "short", "float", "void"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_type_word(w: &str) -> bool {
    TYPE_WORDS.contains(&w) || matches!(w, "unsigned" | "signed" | "long")
}

fn is_read(w: &str) -> bool {
    w == "M2C_FIELD" || w == "sizeof"
}

/// `_pure(text)`.
fn pure(text: &[char]) -> bool {
    if re(r"\+\+|--|(?<![=!<>])=(?!=)").search(text, 0).is_some() {
        return false;
    }
    re(&format!(r"({IDENT})\s*\(")).find_all(text).iter().all(|m| {
        let w = st(grp(text, m, 1).unwrap());
        is_read(&w) || is_type_word(&w)
    })
}

/// `_word(name)`.
fn word(name: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}(?!\w)", st(&escape(name))))
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `_wrap(expression)`.
fn wrap(expression: &[char]) -> Text {
    let e = strip(expression).to_vec();
    let call = re(&format!(r"{IDENT}\s*\(")).match_at(&e, 0);
    let plain = fullmatch(&[&cs(IDENT)], 0, &e).is_some();
    let closes = match &call {
        Some(c) => c_close(&e, c[1].unwrap() as isize - 1, &['('], &[')']) == Some(e.len() as isize - 1),
        None => false,
    };
    if plain || closes {
        return e;
    }
    [cs("("), e, cs(")")].concat()
}

struct Prelude {
    name: Text,
    value: Text,
    statement: Text,
}

struct Found {
    start: usize,
    end: usize,
    v: Text,
    z: Text,
    expression: Text,
    prelude: Vec<Prelude>,
    body: Text,
    whole: Text,
}

fn decl_count(name: &[char], whole: &[char]) -> usize {
    re(&format!(r"\b[A-Za-z_]\w*[\s*]+{}\s*;", st(&escape(name)))).find_all(whole).len()
}

fn find(source: &[char], part: &View) -> Vec<Found> {
    let clean = &part.clean;
    let (body_start, body_end) = (part.opening + 1, part.end);
    let guard_re = re(&format!(r"\bif\s*\(\s*(?P<g>{IDENT})\s*!=\s*(?P<z>{ZERO})\s*\)\s*\{{"));
    let assign_re = re(&format!(r"\s*(?P<name>{IDENT})\s*=\s*(?P<value>[^;{{}}=]+);"));
    let mut out = vec![];
    'guards: for guard in finditer(&guard_re, clean, body_start, body_end) {
        let g = grp(clean, &guard, 1).unwrap().to_vec();
        let z = grp(clean, &guard, 2).unwrap().to_vec();
        let (guard_start, guard_end) = span(&guard, 0);
        let if_close = match c_close(clean, guard_end as isize - 1, &['{'], &['}']) {
            Some(c) if c >= 0 => c as usize,
            _ => continue,
        };
        if re(r"\s*else\b").match_at(clean, if_close + 1).is_some() {
            continue;
        }
        let head = slice(clean, body_start, guard_start);
        let copy = re(&format!(r"\b(?P<v>{IDENT})\s*=\s*{}\s*;\s*$", st(&escape(&g)))).search(head, 0);
        let load_head = match &copy {
            Some(c) => &head[..c[0].unwrap()],
            None => head,
        };
        let Some(load) = re(&format!(r"\b{}\s*=\s*(?P<e>[^;{{}}]+);\s*$", st(&escape(&g)))).search(load_head, 0) else { continue };
        let (es, ee) = span(&load, 1);
        if !pure(&load_head[es..ee]) {
            continue;
        }
        let v: Text = match &copy {
            Some(c) => grp(head, c, 1).unwrap().to_vec(),
            None => g.clone(),
        };
        let (expr_start, expr_end) = (body_start + es, body_start + ee);
        let expression = strip(slice(source, expr_start, expr_end)).to_vec();
        let mut position = guard_end;
        let mut prelude: Vec<Caps> = vec![];
        while let Some(assign) = assign_re.match_at(clean, position) {
            if !pure(grp(clean, &assign, 2).unwrap()) {
                break;
            }
            position = assign[1].unwrap();
            prelude.push(assign);
        }
        let Some(do_) = re(r"\s*do\s*\{").match_at(clean, position) else { continue };
        let do_end = do_[1].unwrap();
        let do_close = match c_close(clean, do_end as isize - 1, &['{'], &['}']) {
            Some(c) if c >= 0 => c as usize,
            _ => continue,
        };
        let tail_re = re(&format!(r"\s*while\s*\(\s*{}\s*!=\s*{}\s*\)\s*;\s*", st(&escape(&v)), st(&escape(&z))));
        let Some(tail) = tail_re.match_at(clean, do_close + 1) else { continue };
        if tail[1].unwrap() != if_close {
            continue;
        }
        let inner = slice(clean, do_end, do_close);
        let Some(reload) = re(&format!(r"\b{}\s*=\s*([^;{{}}]+);\s*$", st(&escape(&v)))).search(inner, 0) else { continue };
        if squash(grp(inner, &reload, 1).unwrap()) != squash(slice(clean, expr_start, expr_end)) {
            continue;
        }
        if re_m(r"\bgoto\b|\bcontinue\b|^\s*[A-Za-z_]\w*\s*:(?!:)").search(inner, 0).is_some() {
            continue;
        }
        let body = &inner[..reload[0].unwrap()];
        let uses = word(&v).find_all(body);
        let step = re(r"\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)");
        if uses.iter().any(|m| step.match_at(slice_from(body, m[1].unwrap()), 0).is_some()) {
            continue;
        }
        if let Some(last) = uses.last() {
            let before = &body[..last[0].unwrap()];
            let hidden = sub(&re(r"M2C_FIELD\s*\([^()]*,\s*[^,()]*,"), &cs("M2C_FIELD("), &expression, 0);
            let mut names: Vec<Text> = re(IDENT).find_all(&hidden).iter().map(|m| hidden[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            for m in re(&format!(r"M2C_FIELD\s*\(\s*({IDENT})")).find_all(&expression) {
                names.push(grp(&expression, &m, 1).unwrap().to_vec());
            }
            let bad = re(&format!(r"({IDENT})\s*\(")).find_all(before).iter().any(|m| {
                let w = st(grp(before, m, 1).unwrap());
                !is_read(&w) && !is_type_word(&w) && !matches!(w.as_str(), "if" | "while" | "for")
            });
            if bad {
                continue;
            }
            for n in &names {
                if re(&format!(r"\b{}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)", st(&escape(n)))).search(before, 0).is_some() {
                    continue 'guards;
                }
            }
        }
        let statement_start = body_start + load[0].unwrap();
        let whole = slice(clean, part.opening, part.end);
        let allowed = slice(clean, statement_start, if_close + 1);
        let mut stray = false;
        for name in [&g, &v] {
            let inside = word(name).find_all(allowed).len();
            let declared = decl_count(name, whole);
            stray = stray || word(name).find_all(whole).len() != inside + declared;
        }
        if stray {
            continue;
        }
        let pre = prelude
            .iter()
            .map(|m| Prelude {
                name: grp(clean, m, 1).unwrap().to_vec(),
                value: strip(slice(source, m[4].unwrap(), m[5].unwrap())).to_vec(),
                statement: strip(slice(source, m[0].unwrap(), m[1].unwrap())).to_vec(),
            })
            .collect();
        out.push(Found {
            start: statement_start,
            end: if_close + 1,
            v,
            z,
            expression,
            prelude: pre,
            body: slice(source, do_end, do_end + reload[0].unwrap()).to_vec(),
            whole: whole.to_vec(),
        });
    }
    out
}

fn render(found: &Found, inline: bool) -> Text {
    let mut body = sub(&word(&found.v), &wrap(&found.expression), &found.body, 0);
    let mut kept: Vec<&Text> = vec![];
    for p in &found.prelude {
        let n = st(&escape(&p.name));
        let assigned = re(&format!(r"\b{n}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)")).find_all(&found.whole).len();
        let used_outside = word(&p.name).find_all(&found.whole).len()
            > word(&p.name).find_all(&found.body).len() + word(&p.name).find_all(&p.statement).len() + decl_count(&p.name, &found.whole);
        if inline && assigned == 1 && !used_outside {
            body = sub(&word(&p.name), &wrap(&p.value), &body, 0);
        } else {
            kept.push(&p.statement);
        }
    }
    let mut out: Text = vec![];
    for s in kept {
        out.extend_from_slice(s);
        out.push('\n');
    }
    out.extend(cs("while ("));
    out.extend_from_slice(&found.expression);
    out.extend(cs(" != "));
    out.extend_from_slice(&found.z);
    out.extend(cs(") {"));
    out.extend_from_slice(&body);
    out.push('}');
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut children: Vec<Text> = vec![];
    for found in find(source, &part).iter().take(LIMIT) {
        for inline in [false, true] {
            if inline && found.prelude.is_empty() {
                continue;
            }
            let child = edit(source, &[(found.start, found.end, render(found, inline))]);
            if !children.contains(&child) {
                children.push(child);
            }
        }
    }
    children.into_iter().map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_value_while.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
