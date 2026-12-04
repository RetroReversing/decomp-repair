//! global_command_run.py: rewrite batched M2C_FIELD writes through an `extern void *` cursor as `__repair_cmd` packets.
//! Returns `None`/`"ni"` when Python raises `ValueError` in `int(..., 0)` (nonzero leading-zero decimals, >4300 digits,
//! or >`i128` overflow).
use super::csource::{blank, rfind_char};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, digit_value, find_text, finditer, group, re, re_m, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "global_command_run";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn re_line() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^[ \t]*([^\n{}]*;)[ \t]*\n"))
}

fn re_advance() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"({IDENT})\s*=\s*({IDENT})(?:\s*\+\s*({NUMBER}))?\s*;\Z")))
}

fn re_step() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"({IDENT})\s*\+=\s*({NUMBER})\s*;\Z")))
}

fn re_write() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"M2C_FIELD\(\s*({IDENT})\s*,\s*(?:s32|u32|M2C_UNK|M2C_UNK32|void|u8)\s*\*+\s*,\s*({NUMBER})\s*\)\s*=\s*(.+?)\s*;\Z"
        ))
    })
}

fn re_ident() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}

fn int0_i128(t: &[char]) -> Result<i128, ()> {
    if t.is_empty() {
        return Err(());
    }
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        let digits = &t[2..];
        if digits.is_empty() {
            return Err(());
        }
        let mut v: i128 = 0;
        for &c in digits {
            let d = c.to_digit(16).ok_or(())? as i128;
            v = v.checked_mul(16).ok_or(())?.checked_add(d).ok_or(())?;
        }
        return Ok(v);
    }
    if t.len() > 4300 {
        return Err(());
    }
    if t.len() > 1 && digit_value(t[0]) == Some(0) {
        for &c in t {
            if digit_value(c).ok_or(())? != 0 {
                return Err(());
            }
        }
        return Ok(0);
    }
    let mut v: i128 = 0;
    for &c in t {
        let d = digit_value(c).ok_or(())? as i128;
        v = v.checked_mul(10).ok_or(())?.checked_add(d).ok_or(())?;
    }
    Ok(v)
}

enum Stmt {
    Copy(Text, Text, i128),
    Write(Text, i128, Text),
}

struct RunItem {
    line_start: usize,
    line_end: usize,
    stmt_start: usize,
    stmt: Stmt,
}

fn collect_runs(source: &[char], clean: &[char], low: usize, high: usize, cursor: &[char]) -> Result<Vec<Vec<RunItem>>, ()> {
    let temp_prefix = cs("temp_");
    let mut runs: Vec<Vec<RunItem>> = vec![];
    let mut current: Vec<RunItem> = vec![];
    let mut temps: BTreeSet<Text> = BTreeSet::from([cursor.to_vec()]);
    let mut last: Option<usize> = None;

    for line in finditer(re_line(), clean, low, high) {
        let line_start = line[0].unwrap();
        let line_end = line[1].unwrap();
        let stmt_start = line[2].unwrap();
        let text = group(clean, &line, 1);
        let mut kind: Option<Stmt> = None;

        if let Some(hit) = re_advance().match_at(text, 0) {
            let dst = group(text, &hit, 1);
            let src = group(text, &hit, 2);
            if temps.contains(src) && (dst == cursor || dst.starts_with(&temp_prefix)) {
                let off = match (hit[6], hit[7]) {
                    (Some(a), Some(b)) => int0_i128(&text[a..b])?,
                    _ => 0,
                };
                kind = Some(Stmt::Copy(dst.to_vec(), src.to_vec(), off));
            }
        } else if let Some(hit) = re_step().match_at(text, 0) {
            let dst = group(text, &hit, 1);
            if dst == cursor {
                let off = int0_i128(group(text, &hit, 2))?;
                kind = Some(Stmt::Copy(cursor.to_vec(), cursor.to_vec(), off));
            }
        } else if let Some(hit) = re_write().match_at(text, 0) {
            let base = group(text, &hit, 1);
            if temps.contains(base) {
                let off = int0_i128(group(text, &hit, 2))?;
                let at = stmt_start + hit[6].unwrap();
                let val_len = hit[7].unwrap() - hit[6].unwrap();
                kind = Some(Stmt::Write(base.to_vec(), off, source[at..at + val_len].to_vec()));
            }
        }

        if !current.is_empty() && (kind.is_none() || Some(line_start) != last) {
            runs.push(std::mem::take(&mut current));
            temps = BTreeSet::from([cursor.to_vec()]);
        }
        let Some(stmt) = kind else { continue };
        if let Stmt::Copy(ref dst, _, _) = stmt {
            temps.insert(dst.clone());
        }
        current.push(RunItem {
            line_start,
            line_end,
            stmt_start,
            stmt,
        });
        last = Some(line_end);
    }
    if !current.is_empty() {
        runs.push(current);
    }
    Ok(runs)
}

fn commands(run: &[RunItem], cursor: &[char], entry: bool) -> Result<Option<(Vec<(Text, Text)>, BTreeSet<Text>)>, ()> {
    let mut values: BTreeMap<Text, i128> = BTreeMap::from([(cursor.to_vec(), 0)]);
    let mut words: BTreeMap<i128, Text> = BTreeMap::new();
    let mut temps: BTreeSet<Text> = BTreeSet::new();
    for item in run {
        match &item.stmt {
            Stmt::Copy(to, of, step) => {
                let Some(&base_val) = values.get(of) else { return Ok(None) };
                let next_val = base_val.checked_add(*step).ok_or(())?;
                values.insert(to.clone(), next_val);
                if to.as_slice() != cursor {
                    temps.insert(to.clone());
                }
            }
            Stmt::Write(base, offset, value) => {
                let Some(&base_val) = values.get(base) else { return Ok(None) };
                let at = if entry && base.as_slice() == cursor {
                    *offset
                } else {
                    base_val.checked_add(*offset).ok_or(())?
                };
                if words.contains_key(&at) {
                    return Ok(None);
                }
                words.insert(at, value.clone());
            }
        }
    }
    let total = values[cursor];
    if total <= 0 || total % 8 != 0 {
        return Ok(None);
    }
    if (words.len() as i128) != total / 4
        || !words.keys().enumerate().all(|(i, &k)| k == (i as i128) * 4)
    {
        return Ok(None);
    }
    let mut named = temps.clone();
    named.insert(cursor.to_vec());
    for val in words.values() {
        if re_ident()
            .find_all(val)
            .into_iter()
            .any(|m| named.contains(group(val, &m, 0)))
        {
            return Ok(None);
        }
    }
    let mut pairs = Vec::with_capacity((total / 8) as usize);
    let mut at = 0i128;
    while at < total {
        pairs.push((words[&at].clone(), words[&(at + 4)].clone()));
        at += 8;
    }
    Ok(Some((pairs, temps)))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if !contains(source, "M2C_FIELD(") {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let low = part.opening;
    let high = part.end;
    let mut outside = clean[..low].to_vec();
    outside.extend_from_slice(&clean[high..]);

    let decl_re = re_m(&format!(r"^[ \t]*extern[ \t]+void[ \t]*\*[ \t]*({IDENT})[ \t]*;"));
    let mut edits: Vec<Edit> = vec![];
    let mut used: BTreeSet<Text> = BTreeSet::new();
    let blank_src = blank(source);
    for declared in decl_re.find_all(&blank_src) {
        let cursor = group(&blank_src, &declared, 1);
        let cursor_s: String = cursor.iter().collect();
        for run in collect_runs(source, clean, low, high, cursor).ok()? {
            let found = match commands(&run, cursor, false).ok()? {
                Some(res) => Some(res),
                None => commands(&run, cursor, true).ok()?,
            };
            let Some((cmds, temps)) = found else { continue };
            let start = run.first().unwrap().line_start;
            let end = run.last().unwrap().line_end;
            let mut rest = clean[low..start].to_vec();
            rest.extend_from_slice(&clean[end..high]);
            rest.extend_from_slice(&outside);
            let mut has_uses = false;
            for temp in &temps {
                let t_esc: String = escape(temp).iter().collect();
                let mentions = re(&format!(r"(?<![\w.>]){t_esc}(?!\w)")).find_all(&rest).len();
                let decls = re_m(&format!(r"^[ \t]*[\w ]+\*?[ \t]*\*?{t_esc}[ \t]*;")).find_all(&rest).len();
                if mentions > decls {
                    has_uses = true;
                    break;
                }
            }
            if has_uses {
                continue;
            }
            let first = &run[0];
            let indent: String = source[first.line_start..first.stmt_start].iter().collect();
            let mut text = String::new();
            for (w0, w1) in cmds {
                let w0_s: String = w0.iter().collect();
                let w1_s: String = w1.iter().collect();
                text.push_str(&format!(
                    "{indent}{{ __repair_cmd *_g = (*(__repair_cmd **) &{cursor_s})++; _g->w0 = {w0_s}; _g->w1 = (u32) ({w1_s}); }}\n"
                ));
            }
            edits.push((start, end, cs(&text)));
            used.extend(temps);
        }
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    let mut child = edit(source, &edits);
    let mut after_opt = view(&child, name);
    for temp in used {
        let Some(after) = after_opt.as_ref() else { break };
        let t_esc: String = escape(&temp).iter().collect();
        let body = &after.clean[after.opening..after.end];
        let decl_hit = re_m(&format!(r"^[ \t]*void[ \t]*\*[ \t]*{t_esc}[ \t]*;[ \t]*\n")).search(body, 0);
        if let Some(d) = decl_hit {
            if re(&format!(r"(?<![\w.>]){t_esc}(?!\w)")).find_all(body).len() == 1 {
                let ds = after.opening + d[0].unwrap();
                let de = after.opening + d[1].unwrap();
                let mut next = child[..ds].to_vec();
                next.extend_from_slice(&child[de..]);
                child = next;
                after_opt = view(&child, name);
            }
        }
    }
    let typedef_str = "typedef struct { u32 w0; u32 w1; } __repair_cmd;";
    if !contains(&child, typedef_str) {
        if let Some(m) = re_m(r"^[ \t]*extern[ \t]+void[ \t]*\*").search(&child, 0) {
            let needle = &child[m[0].unwrap()..m[1].unwrap()];
            let idx = find_text(&child, needle, 0).unwrap();
            let at = (rfind_char(&child, '\n', idx) + 1) as usize;
            let mut next = child[..at].to_vec();
            next.extend(typedef_str.chars());
            next.push('\n');
            next.extend_from_slice(&child[at..]);
            child = next;
        }
    }
    Some(vec![(cs(FAMILY), child)])
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_command_run.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            Some(
                variants(&text(a[0]), &text(a[1]))
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
