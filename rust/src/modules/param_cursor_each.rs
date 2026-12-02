//! param_cursor_each.py: a display-list cursor passed by address, advanced through the pointer for every command.
//! `None` (keep the Python) only where `symbol_width_repairs.variants` does (a width tie).
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, re_m, slice};
use super::symbol_width_repairs;
use super::unsigned_conversion_repairs;
use super::{escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "param_cursor_each";
const RECORD: &str = "ParamCommand";
const LIMIT: usize = 6;
const NAME: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cs(s: &str) -> Text {
    s.chars().collect()
}

fn head_regex() -> Regex {
    re_m(&format!(
        r"^([ \t]*)({NAME})\s*=\s*(?:\([^();]*\*\s*\)\s*)?\*\s*({NAME})\s*;[ \t]*\n[ \t]*\*\s*\3\s*=\s*(?:\([^();]*\*\s*\)\s*)?\(?\s*\2\s*\+\s*8\s*\)?\s*;[ \t]*\n"
    ))
}

fn assign_regex() -> Regex {
    rx(&[&cs(&format!(r"({NAME})\s*=(?!=)\s*([^;{{}}]+?)\s*;\Z"))], DOTALL)
}

fn word(temp: &[char], offset: &str) -> Regex {
    rx(
        &[&cs(&format!(
            r"M2C_FIELD\s*\(\s*{}\s*,\s*(?:s32|u32)\s*\*\s*,\s*(?:0x)?{offset}\s*\)\s*=(?!=)\s*([^;]+?)\s*;\Z",
            esc(temp)
        ))],
        DOTALL,
    )
}

/// `_statement(clean, at, end)`: the plain statement at or after `at`, `None` at a block, label or the end.
fn statement(clean: &[char], mut at: usize, end: usize) -> Option<(usize, usize)> {
    while at < end && py_isspace(clean[at]) {
        at += 1;
    }
    let stop = (at..end.min(clean.len())).find(|&i| clean[i] == ';')?;
    if clean[at..stop].iter().any(|c| "{}:?".contains(*c)) {
        return None;
    }
    Some((at, stop + 1))
}

fn word_re(name: &[char]) -> Regex {
    re(&format!(r"\b{}\b", esc(name)))
}

fn local_re(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.>]){}\b", esc(name)))
}

fn replace_all(r: &Regex, t: &[char], with: &[char]) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in r.find_all(t) {
        out.extend_from_slice(&t[at..m[0].unwrap()]);
        out.extend_from_slice(with);
        at = m[1].unwrap();
    }
    out.extend_from_slice(&t[at..]);
    out
}

struct Command {
    start: usize,
    end: usize,
    indent: Text,
    p: Text,
    w0: Text,
    w1: Text,
    temp: Text,
    locals: Vec<Text>,
}

fn command(source: &[char], clean: &[char], head: &[Option<usize>], end: usize, counts: &dyn Fn(&[char]) -> usize) -> Option<Command> {
    let temp = group(clean, head, 2).to_vec();
    let p = group(clean, head, 3).to_vec();
    let (first, second) = (word(&temp, "0"), word(&temp, "4"));
    let assign = assign_regex();
    let mut w0: Option<Text> = None;
    let mut w1: Option<Text> = None;
    let mut locals: Vec<(Text, Text)> = vec![];
    let mut at = head[1].unwrap();
    while w1.is_none() {
        let (a, b) = statement(clean, at, end)?;
        let text = &source[a..b];
        if let Some(m) = first.match_at(text, 0) {
            if w0.is_some() {
                return None;
            }
            w0 = Some(group(text, &m, 1).to_vec());
        } else if let Some(m) = second.match_at(text, 0) {
            w0.as_ref()?;
            w1 = Some(group(text, &m, 1).to_vec());
        } else {
            let m = assign.match_at(text, 0)?;
            let local = group(text, &m, 1).to_vec();
            let value = group(text, &m, 2).to_vec();
            if local == temp || local == p || locals.iter().any(|(l, _)| *l == local) || word_re(&temp).search(&value, 0).is_some() {
                return None;
            }
            locals.push((local, value));
        }
        at = b;
    }
    let (mut w0, mut w1) = (w0.unwrap(), w1.unwrap());
    let start = head[0].unwrap();
    for (local, _) in &locals {
        let inside = local_re(local).find_all(slice(clean, start, at)).len();
        if inside < 2 || counts(local) != inside + 1 {
            return None;
        }
    }
    for (local, value) in locals.iter().rev() {
        let r = local_re(local);
        let mut with = vec!['('];
        with.extend_from_slice(value);
        with.push(')');
        w0 = replace_all(&r, &w0, &with);
        w1 = replace_all(&r, &w1, &with);
    }
    if word_re(&temp).search(&w0, 0).is_some() || word_re(&temp).search(&w1, 0).is_some() {
        return None;
    }
    Some(Command {
        start,
        end: at,
        indent: group(clean, head, 1).to_vec(),
        p,
        w0,
        w1,
        temp,
        locals: locals.into_iter().map(|(l, _)| l).collect(),
    })
}

/// `_rewrite(source, name)`.
fn rewrite(source: &[char], name: &[char]) -> Option<Text> {
    let sp = find(source, name)?;
    if source.windows(RECORD.len()).any(|w| w.iter().copied().eq(RECORD.chars())) {
        return None;
    }
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    let body = slice(&clean, opening, end).to_vec();
    let counts = |local: &[char]| local_re(local).find_all(&body).len();
    let parameters = slice(&clean, sp.0, opening);
    let mut found: Vec<Command> = vec![];
    let mut done = 0;
    for head in super::pattern_repairs::finditer(&head_regex(), &clean, opening, end) {
        let p = group(&clean, &head, 3);
        if head[0].unwrap() < done || re(&format!(r"\bvoid\s*\*\s*\*\s*{}\b", esc(p))).search(parameters, 0).is_none() {
            continue;
        }
        if let Some(c) = command(source, &clean, &head, end, &counts) {
            done = c.end;
            found.push(c);
        }
    }
    if found.len() < 2 {
        return None;
    }
    let spans: Vec<(usize, usize)> = found.iter().map(|c| (c.start, c.end)).collect();
    let mut temps: Vec<&Text> = vec![];
    for c in &found {
        if !temps.contains(&&c.temp) {
            temps.push(&c.temp);
        }
    }
    for temp in &temps {
        let outside = local_re(temp)
            .find_all(&body)
            .iter()
            .map(|m| opening + m[0].unwrap())
            .filter(|u| !spans.iter().any(|&(a, b)| a <= *u && *u < b))
            .count();
        if outside > 1 {
            return None;
        }
    }
    let mut gone: Vec<&Text> = temps.clone();
    for c in &found {
        for l in &c.locals {
            if !gone.contains(&l) {
                gone.push(l);
            }
        }
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for c in &found {
        let mut new = c.indent.clone();
        let rec = RECORD;
        new.extend(cs(&format!("{{ {rec} *cmd = ({rec} *)((*({rec} **)")));
        new.extend_from_slice(&c.p);
        new.extend(cs(")++); cmd->w0 = "));
        new.extend_from_slice(&c.w0);
        new.extend(cs("; cmd->w1 = "));
        new.extend_from_slice(&c.w1);
        new.extend(cs("; }"));
        edits.push((c.start, c.end, new));
    }
    for local in gone {
        let declared = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t]+\**[ \t]*{}[ \t]*;[ \t]*\n", esc(local))).search(&body, 0);
        let rest = local_re(local)
            .find_all(&body)
            .iter()
            .filter(|m| {
                let u = opening + m[0].unwrap();
                !spans.iter().any(|&(a, b)| a <= u && u < b)
            })
            .count();
        if let Some(d) = declared {
            if rest == 1 {
                edits.push((opening + d[0].unwrap(), opening + d[1].unwrap(), vec![]));
            }
        }
    }
    edits.sort();
    edits.reverse();
    let mut text = source.to_vec();
    for (a, b, new) in edits {
        text = [&text[..a], &new[..], &text[b..]].concat();
    }
    let typedef = cs(&format!("typedef struct {{ unsigned int w0; unsigned int w1; }} {RECORD};\n"));
    Some([&text[..sp.0], &typedef[..], &text[sp.0..]].concat())
}

fn count_sub(t: &[char], needle: &[char]) -> usize {
    let (mut n, mut i) = (0, 0);
    while i + needle.len() <= t.len() {
        if t[i..i + needle.len()] == *needle {
            n += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    n
}

/// `_casts(source, name, spelling)`.
fn casts(source: &[char], name: &[char], spelling: &str) -> Text {
    let sp = cs(spelling);
    let mut source = source.to_vec();
    for _ in 0..8 {
        let base = count_sub(&source, &sp);
        let step: Vec<Text> = unsigned_conversion_repairs::variants(&source, name)
            .into_iter()
            .map(|(_, t)| t)
            .filter(|t| count_sub(t, &sp) > base)
            .collect();
        match step.into_iter().next() {
            Some(t) => source = t,
            None => break,
        }
    }
    source
}

/// `_unsigned_bytes(source, asm)`.
fn unsigned_bytes(source: &[char], asm: &[char]) -> Text {
    let decl = re(&format!(r"extern\s+char\s+({NAME})\s*\[\s*\]\s*;"));
    super::csource::sub_with(&decl, source, |t, m| {
        let symbol = group(t, m, 1);
        let loads = re(&format!(r"\b(lb|lbu)\s+\$\w+\s*,\s*%lo\(\s*{}\s*\)", esc(symbol)));
        let found: Vec<Text> = loads.find_all(asm).iter().map(|x| group(asm, x, 1).to_vec()).collect();
        let only_lbu = !found.is_empty() && found.iter().all(|f| *f == cs("lbu"));
        if only_lbu {
            let mut out = cs("extern u8 ");
            out.extend_from_slice(symbol);
            out.extend(cs("[];"));
            out
        } else {
            t[m[0].unwrap()..m[1].unwrap()].to_vec()
        }
    })
}

/// `variants(source, name, header='', asm='')`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char], _header: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    if re(r"void\s*\*\s*\*").search(source, 0).is_none() || count_sub(source, &cs("M2C_FIELD")) == 0 {
        return Some(vec![]);
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for spelling in ["(u16) (u32)", " & 0xFFFF"] {
        let cast = casts(source, name, spelling);
        let mut seeds: Vec<Text> = if asm.is_empty() {
            vec![]
        } else {
            symbol_width_repairs::variants(&cast, name, asm)?.into_iter().map(|(_, t)| t).take(LIMIT / 2 - 1).collect()
        };
        seeds.push(cast);
        for seed in seeds {
            let input = if asm.is_empty() { seed } else { unsigned_bytes(&seed, asm) };
            if let Some(text) = rewrite(&input, name) {
                if !seen.contains(&text) {
                    seen.push(text.clone());
                    out.push((FAMILY.to_string(), text));
                }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_cursor_each.variants" => Some(
            variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]))
                .map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        ),
        _ => None,
    }
}
