//! pointer_in_loop_counter.py: a short-lived byte or void pointer local carried in the integer a later loop counts with.
//! Complete; `variants` answers `Err(Ni)` where Python indexes from the end (a function with no `{` after its start).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
pub struct Ni;

const FAMILY: &str = "pointer_in_loop_counter";
const LIMIT: usize = 8;
const INTS: [&str; 5] = ["s32", "u32", "int", "unsigned int", "unsigned"];
const POINTERS: [&str; 5] = ["u8 *", "s8 *", "char *", "unsigned char *", "void *"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `' '.join(t.split())`.
fn squeeze(t: &[char]) -> String {
    let words: Vec<String> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect()).collect();
    words.join(" ")
}

fn replace_all(s: &str, from: &str, to: &str) -> String {
    s.replace(from, to)
}

/// `variants(source, name, arch='')`: `[(FAMILY, source)]`.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    if !arch.is_empty() && !arch.starts_with(&cs("mips")) {
        return Ok(vec![]);
    }
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(brace) = (span.0..source.len()).find(|&i| source[i] == '{') else { return Err(Ni) };
    let Some(end) = close(&clean, brace, '{', '}') else { return Ok(vec![]) };
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    // declared: dict name -> (match, type), a repeated name keeps its first position and takes the last match
    let mut declared: Vec<(Text, Vec<Option<usize>>, String)> = vec![];
    for m in finditer(&declaration, source, brace, end) {
        let n = group(source, &m, 3).to_vec();
        let kind = squeeze(group(source, &m, 2));
        match declared.iter_mut().find(|d| d.0 == n) {
            Some(d) => {
                d.1 = m;
                d.2 = kind;
            }
            None => declared.push((n, m, kind)),
        }
    }
    let mentions = |var: &[char], decl: &Vec<Option<usize>>| -> Vec<(usize, usize)> {
        let pat = re(&format!(r"(?<![\w.])(?<!->){}\b", esc(var)));
        finditer(&pat, &clean, brace, end)
            .into_iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(s, _)| !(decl[0].unwrap() <= s && s < decl[1].unwrap()))
            .collect()
    };
    let mut out = vec![];
    let counters: Vec<usize> = (0..declared.len()).filter(|&i| INTS.contains(&declared[i].2.as_str())).collect();
    for p in 0..declared.len() {
        let (pointer, declaration, kind) = (&declared[p].0, &declared[p].1, &declared[p].2);
        let shaped = replace_all(&replace_all(kind, "*", " *"), "  ", " ");
        if !POINTERS.contains(&shaped.as_str()) {
            continue;
        }
        let uses = mentions(pointer, declaration);
        let pv = esc(pointer);
        if uses.len() < 2 || re(&format!(r"(?&)\s*{pv}\b")).search(slice(&clean, brace, end), 0).is_some() {
            continue;
        }
        let assign_re = re(&format!(r"{pv}[ \t]*=(?!=)[ \t]*([^;{{}}]+);"));
        let assign = assign_re.match_at(source, uses[0].0);
        let writes = re(&format!(r"(?<![\w.>]){pv}[ \t]*(?:\+\+|--|(?:[-+*/&|^]|<<|>>)?=(?!=))")).find_all(slice(&clean, brace, end));
        let Some(assign) = assign else { continue };
        if writes.len() != 1 {
            continue;
        }
        let value: String = crate::modules::csource::strip(group(source, &assign, 1)).iter().collect();
        let cast = format!("({} *)", kind.replace('*', "").trim());
        for &ci in &counters {
            let (counter, cdecl) = (&declared[ci].0, &declared[ci].1);
            let later = mentions(counter, cdecl);
            if later.is_empty() || later[0].0 < uses[uses.len() - 1].1 {
                continue;
            }
            let cv = esc(counter);
            if re(&format!(r"{cv}[ \t]*=(?!=)")).match_at(&clean, later[0].0).is_none() {
                continue;
            }
            let cn: String = counter.iter().collect();
            let mut edits: Vec<Edit> = vec![(assign[0].unwrap(), assign[1].unwrap(), cs(&format!("{cn} = (u32) ({value});")))];
            for u in &uses[1..] {
                edits.push((u.0, u.1, cs(&format!("({cast} {cn})"))));
            }
            edits.push((declaration[0].unwrap(), declaration[1].unwrap(), vec![]));
            edits.sort();
            let mut child = source.to_vec();
            for (lo, hi, text) in edits.iter().rev() {
                let mut next = slice(&child, 0, *lo).to_vec();
                next.extend_from_slice(text);
                next.extend_from_slice(slice(&child, *hi, child.len()));
                child = next;
            }
            out.push((FAMILY.to_string(), child));
            if out.len() >= LIMIT {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_in_loop_counter.variants" => {
            let arch = if a.len() > 2 { text(a[2]) } else { vec![] };
            match variants(&text(a[0]), &text(a[1]), &arch) {
                Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                Err(Ni) => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
