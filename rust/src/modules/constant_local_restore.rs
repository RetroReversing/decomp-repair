//! constant_local_restore.py: a local that only ever holds one literal, written as that literal wherever it is read.
//! A literal whose value does not fit an `i128` (Python's unbounded `int`) is handed back (`None`).
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, rstrip, slice, slice_from, span, splice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "constant_local_restore";
const LIMIT: usize = 8;
const TYPE: &str = r"(?:(?:unsigned|signed)\s+(?:char|short|int|long)|unsigned|signed|[su](?:8|16|32)|char|short|int|long)";
const LITERAL: &str = r"-?\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

type Text = Vec<char>;

fn s(t: &str) -> Text {
    t.chars().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn range(kind: &str) -> (i128, i128) {
    match kind {
        "s8" | "signed char" => (-128, 127),
        "u8" | "unsigned char" => (0, 255),
        "char" => (0, 127),
        "s16" | "short" | "signed short" => (-32768, 32767),
        "u16" | "unsigned short" => (0, 65535),
        _ if unsigned_word(kind) => (0, 0xFFFF_FFFF),
        _ => (-0x8000_0000, 0x7FFF_FFFF),
    }
}

fn unsigned_word(kind: &str) -> bool {
    matches!(kind, "u32" | "unsigned" | "unsigned int" | "unsigned long")
}

/// `_spelling(kind, text)`: `Err(())` where Python's int is out of reach, `Ok(None)` when `kind` cannot hold it.
fn spelling(kind: &str, text: &[char]) -> Result<Option<Text>, ()> {
    let mut digits: Text = text.iter().copied().filter(|&c| !py_isspace(c)).collect();
    while matches!(digits.last(), Some('u' | 'U' | 'l' | 'L')) {
        digits.pop();
    }
    let lower: String = digits.iter().collect::<String>().to_lowercase();
    let value = if lower.contains('x') {
        py_int(&digits, 16).ok_or(())?
    } else {
        let stripped: Text = digits.iter().copied().skip_while(|&c| c == '-').collect();
        let stripped = if stripped.is_empty() { s("0") } else { stripped };
        let v = py_int(&stripped, 10).ok_or(())?;
        if digits[0] == '-' { -v } else { v }
    };
    let (low, high) = range(kind);
    if value < low || value > high {
        return Ok(None);
    }
    let mut out = digits;
    if unsigned_word(kind) {
        out.push('U');
    } else if value < 0 {
        out.insert(0, '(');
        out.push(')');
    }
    Ok(Some(out))
}

type Found = (Vec<(usize, usize)>, Vec<(usize, usize)>, Text);

/// `_locals(source, name)`.
fn locals(source: &[char], name: &[char]) -> Result<Vec<Found>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    let declaration = re_m(&format!(r"^[ \t]*(?:register\s+)?({TYPE})\s+({IDENT})\s*(?:=\s*({LITERAL})\s*)?;[ \t]*\n?"));
    let store_re = re(&format!(r"\s*=(?!=)\s*({LITERAL})\s*;[ \t]*\n?"));
    let written_re = re(r"\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--|\[|\()");
    for found in declaration.find_all(clean) {
        let fstart = found[0].unwrap();
        if !(part.opening < fstart && fstart < part.end) {
            continue;
        }
        let local = group(clean, &found, 2);
        let mut value: Option<Text> = found[6].map(|a| clean[a..found[7].unwrap()].to_vec());
        let kind: String = group(clean, &found, 1).split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect::<String>()).collect::<Vec<_>>().join(" ");
        let word = re(&format!(r"(?<![\w.])(?<!->){}\b", esc(local)));
        let again = re(&format!(r"(?<![\w.]){TYPE}[\s*]+{}\b", esc(local)));
        if again.find_all(slice(clean, part.opening, part.end)).len() != 1 {
            continue;
        }
        let mut removals = vec![(fstart, found[1].unwrap())];
        let mut reads: Vec<(usize, usize)> = vec![];
        let mut assigned: Option<usize> = if value.is_some() { Some(fstart) } else { None };
        let mut broke = false;
        for hit in finditer(&word, clean, found[1].unwrap(), part.end) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            let before = rstrip(slice(clean, part.opening, hs));
            let after = slice(clean, he, part.end);
            let store = store_re.match_at(after, 0);
            if let (Some(store), true) = (&store, value.is_none()) {
                if before.last().map_or(false, |c| ";{}".contains(*c)) {
                    let line = (rfind_char(clean, '\n', hs) + 1) as usize;
                    if !strip(slice(clean, line, hs)).is_empty() {
                        broke = true;
                        break;
                    }
                    value = Some(group(after, store, 1).to_vec());
                    assigned = Some(hs);
                    removals.push((line, he + store[1].unwrap()));
                    continue;
                }
            }
            let ends = |p: &str| {
                let p = cs(p);
                before.len() >= p.len() && before[before.len() - p.len()..] == p[..]
            };
            let written = written_re.match_at(after, 0).is_some()
                || ends("++")
                || ends("--")
                || (ends("&") && !ends("&&") && re(r"[\w\]]\s*&$").search(before, 0).is_none());
            if written || value.is_none() {
                broke = true;
                break;
            }
            reads.push((hs, he));
        }
        if !broke {
            if let Some(v) = &value {
                if let Some(literal) = spelling(&kind, v)? {
                    if !reads.is_empty() && assigned.is_some() {
                        out.push((removals, reads, literal));
                    }
                }
            }
        }
    }
    Ok(out)
}

fn written(source: &[char], chosen: &[&Found]) -> Text {
    let mut edits: Vec<Edit> = vec![];
    for (removals, reads, literal) in chosen {
        edits.extend(removals.iter().map(|&(a, b)| (a, b, vec![])));
        edits.extend(reads.iter().map(|&(a, b)| (a, b, literal.clone())));
    }
    edits.sort();
    edits.reverse();
    splice(source.to_vec(), &edits)
}

/// `variants(source, name)`; `None` when a literal is beyond an `i128`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let found = locals(source, name).ok()?;
    if found.is_empty() {
        return Some(vec![]);
    }
    let mut choices: Vec<Vec<&Found>> = vec![];
    if found.len() > 1 {
        choices.push(found.iter().collect());
    }
    choices.extend(found.iter().map(|f| vec![f]));
    let mut result: Vec<Text> = vec![];
    for chosen in choices {
        let child = written(source, &chosen);
        if child != source && !result.contains(&child) {
            result.push(child);
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    Some(result.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_local_restore.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])),
            None => "ni".into(),
        }),
        n if n.starts_with("constant_local_restore.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
