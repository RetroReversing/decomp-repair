//! dividend_in_place.py: a quotient or remainder taken in the variable that holds its dividend. `None` where Python
//! raises (`int(offset, 0)` of a literal with leading zeros, or a huge one).
//!
//! Added since: a dividend that is a conversion, `x = (s32) f % 60;`, written `x = (s32) f; x %= 60;`. The rest of the
//! module wants a sum in parentheses and refuses a cast before it, so it never read this. Case: a 266-instruction N64
//! statistics printer (SN GCC 2.7.2 build 0006, `-G0 -mips3 -O2`), 105 -> 0. It takes two remainders in a row,
//! `m = (s32) (t * K) % 60; s = (s32) u % 60;`, and the target converts the first straight into the saved register that
//! ends up holding its remainder (`mfc1 $s0; mult $s0, $a3; ...; subu $s0, $s0, $v0`), where the quotient got that register
//! here. All 21 rows are registers. Each remainder is a child of its own: the other one in place scores 2525, both 2450.
use super::integer_repair_support::{edit, locals_for, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "dividend_in_place";
const LIMIT: usize = 12;
const HOISTS: usize = 2;
const LOCAL: &str = "repair_dividend";

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone)]
enum Field {
    Off(i128),
    Name(Text),
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

fn opening_of(clean: &[char], close: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut at = close;
    while at > lo {
        depth += (clean[at] == ')') as i64 - (clean[at] == '(') as i64;
        if depth == 0 {
            return Some(at);
        }
        at -= 1;
    }
    None
}

fn statements(part: &View) -> Vec<(usize, usize)> {
    let (clean, mut out, mut depth, mut start) = (&part.clean, vec![], 0i64, part.opening + 1);
    for at in part.opening + 1..part.end - 1 {
        let c = clean[at];
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        } else if depth == 0 && (c == ';' || c == '{' || c == '}') {
            if c == ';' {
                let mut first = start;
                while py_isspace(clean[first]) {
                    first += 1;
                }
                out.push((first, at + 1));
            }
            start = at + 1;
        }
    }
    out
}

fn pure(text: &[char]) -> bool {
    let calls = re(&format!(r"({IDENT})\s*\(")).find_all(text);
    for c in calls {
        let n = st(group(text, &c, 1));
        if n != "M2C_FIELD" && n != "sizeof" {
            return false;
        }
    }
    re(r"\+\+|--|(?<![=!<>])=(?!=)|\.\d|\d\.|\b(?:f32|f64|float|double)\b").search(text, 0).is_none()
}

fn fields(text: &[char]) -> Option<BTreeSet<Field>> {
    let mut set = BTreeSet::new();
    for m in re(&format!(r"M2C_FIELD\s*\([^;]*?,\s*({NUMBER})\s*\)")).find_all(text) {
        let g = group(text, &m, 1);
        let mut e = g.len();
        while e > 0 && "uUlL".contains(g[e - 1]) {
            e -= 1;
        }
        let v = match super::wave3_m_util::int0(&g[..e]) {
            Ok(Some(v)) => i128::try_from(v).ok()?,
            _ => return None,
        };
        set.insert(Field::Off(v));
    }
    for m in re(&format!(r"(?:->|\.)\s*({IDENT})")).find_all(text) {
        set.insert(Field::Name(group(text, &m, 1).to_vec()));
    }
    Some(set)
}

/// `Some(None)` when the statement is no constant store; `None` where Python raises.
fn constant_store(text: &[char]) -> Option<Option<BTreeSet<Field>>> {
    let Some(h) = full(&format!(r"([^=;{{}}]+?)\s*=\s*-?{NUMBER}\s*;"), text) else { return Some(None) };
    let left = group(text, &h, 1);
    if re(r"->|\.|M2C_FIELD").search(left, 0).is_none() || !pure(left) {
        return Some(None);
    }
    fields(left).map(Some)
}

fn indent(source: &[char], at: usize) -> Text {
    let line = &source[(super::csource::rfind_char(source, '\n', at) + 1) as usize..at];
    if strip(line).is_empty() { line.to_vec() } else { vec![] }
}

/// One operand with nothing beside it: names, calls, subscripts, members and parenthesised groups, with unary operators
/// only in front. After a group an operator could be either (`(a) - b`, `(T) -b`), so it is refused.
fn operand(text: &[char]) -> bool {
    let (mut depth, mut seen, mut at) = (0i64, false, 0);
    while at < text.len() {
        let c = text[at];
        if c == '(' || c == '[' {
            depth += 1;
            seen = true;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && c == '-' && text.get(at + 1) == Some(&'>') {
            at += 1;
        } else if depth == 0 && c.is_ascii_punctuation() && c != '_' && c != '.' {
            if seen || !"*&-~".contains(c) {
                return false;
            }
        } else if !py_isspace(c) {
            seen = true;
        }
        at += 1;
    }
    seen && depth == 0
}

/// `x = (T) f % K;` as `x = (T) f; x %= K;`, for a local as wide and as signed as `T`: one child per statement.
fn converted(source: &[char], part: &View, stmts: &[(usize, usize)]) -> Vec<(String, Text)> {
    let signed = |ty: &[char]| -> Option<bool> {
        if full(r"s32|(?:signed\s+)?int|signed", ty).is_some() {
            Some(true)
        } else {
            full(r"u32|unsigned(?:\s+int)?", ty).map(|_| false)
        }
    };
    let locals: Vec<(Text, bool)> =
        locals_for(part).iter().filter_map(|d| Some((d.name(part).to_vec(), signed(strip(d.type_(part)))?))).collect();
    let shape = re(&format!(r"({IDENT})\s*=\s*\(\s*([a-z][\w\s]*?)\s*\)\s*([^;=]+?)\s*([%/])\s*({NUMBER})\s*;"));
    let mut out = vec![];
    for &(first, end) in stmts {
        let statement = &part.clean[first..end];
        let Some(hit) = shape.match_at(statement, 0) else { continue };
        let (name, kind) = (group(statement, &hit, 1), signed(group(statement, &hit, 2)));
        if hit[1] != Some(statement.len())
            || kind.is_none()
            || !locals.iter().any(|(local, sign)| local == name && Some(*sign) == kind)
            || !operand(group(statement, &hit, 3))
        {
            continue;
        }
        let pad = indent(source, first);
        let gap = if pad.is_empty() { " ".to_string() } else { format!("\n{}", st(&pad)) };
        // the dividend from the source itself: a comment inside it stays
        let dividend = st(&source[first..first + hit[7].unwrap()]);
        let (name, op, k) = (st(name), st(group(statement, &hit, 4)), st(group(statement, &hit, 5)));
        out.push((FAMILY.to_string(), edit(source, &[(first, end, cs(&format!("{dividend};{gap}{name} {op}= {k};")))])));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    if re(LOCAL).search(clean, 0).is_some() {
        return Some(vec![]);
    }
    let mut out = vec![];
    let stmts = statements(&part);
    let local_names: Vec<Text> = locals_for(&part).iter().map(|d| d.name(&part).to_vec()).collect();
    let unsigned: Vec<Text> = re(&format!(r"\b(?:u32|unsigned(?:\s+int)?)\s+({IDENT})"))
        .find_all(clean)
        .iter()
        .map(|m| group(clean, m, 1).to_vec())
        .collect();
    let operation = re(&format!(r"\)\s*([%/])(?![=/*])\s*({NUMBER})(?![\w.])"));
    let heads = re(&format!(r"(?:if|for|while|do|else|switch|case|default)\b|{IDENT}\s*:(?!:)"));
    for hit in finditer(&operation, clean, part.opening + 1, part.end) {
        let close = hit[0].unwrap();
        let opening = opening_of(clean, close, part.opening);
        let before: Text = match opening {
            Some(o) => rstrip(&clean[part.opening.max(o.saturating_sub(40))..o]).to_vec(),
            None => vec![],
        };
        let Some(opening) = opening else { continue };
        if before.last() == Some(&')') || re(r"(?<!\w)(?!return$)\w+$").search(&before, 0).is_some() {
            continue;
        }
        let inner = strip(&clean[opening + 1..close]);
        if re(r"[\w)\]]\s*(?:\+|-(?!>))").search(inner, 0).is_none() || !pure(inner) {
            continue;
        }
        let Some(at) = stmts.iter().position(|&(f, e)| f <= opening && opening < e) else { continue };
        let (first, end) = stmts[at];
        if heads.match_at(clean, first).is_some() {
            continue;
        }
        let dividend = strip(&source[opening + 1..close]).to_vec();
        let (op, k) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec());
        let pad = indent(source, first);
        let gap: Text = if pad.is_empty() { vec![' '] } else { let mut g = vec!['\n']; g.extend_from_slice(&pad); g };
        let whole = full(&format!(r"({IDENT})\s*=\s*"), &clean[first..opening]);
        if let Some(w) = whole {
            let wn = group(&clean[first..opening], &w, 1).to_vec();
            if local_names.contains(&wn) && strip(&clean[hit[1].unwrap()..end]) == [';'] {
                let mut t = wn.clone();
                t.extend(cs(" = "));
                t.extend_from_slice(&dividend);
                t.push(';');
                t.extend_from_slice(&gap);
                t.extend_from_slice(&wn);
                t.push(' ');
                t.extend_from_slice(&op);
                t.extend(cs("= "));
                t.extend_from_slice(&k);
                t.push(';');
                out.push((FAMILY.to_string(), edit(source, &[(first, end, t)])));
                continue;
            }
        }
        let idents: Vec<Text> = re(IDENT).find_all(inner).iter().map(|m| group(inner, m, 0).to_vec()).collect();
        let kind = if unsigned.iter().any(|u| idents.contains(u)) { "u32" } else { "s32" };
        let declaration = (part.opening + 1, part.opening + 1, cs(&format!("\n    {kind} {LOCAL};")));
        let mut lines = cs(LOCAL);
        lines.extend(cs(" = "));
        lines.extend_from_slice(&dividend);
        lines.push(';');
        lines.extend_from_slice(&gap);
        lines.extend(cs(LOCAL));
        lines.push(' ');
        lines.extend_from_slice(&op);
        lines.extend(cs("= "));
        lines.extend_from_slice(&k);
        lines.push(';');
        lines.extend_from_slice(&gap);
        let mut spots = vec![first];
        let read = fields(inner)?;
        let lo = (at as isize - 1 - HOISTS as isize).max(-1);
        let mut earlier = at as isize - 1;
        while earlier > lo {
            let (s, stop) = stmts[earlier as usize];
            let written = match constant_store(&clean[s..stop])? {
                Some(w) => w,
                None => break,
            };
            if written.intersection(&read).next().is_some() || !strip(&clean[stop..*spots.last().unwrap()]).is_empty() {
                break;
            }
            spots.push(s);
            earlier -= 1;
        }
        for spot in spots {
            out.push((
                FAMILY.to_string(),
                edit(source, &[declaration.clone(), (spot, spot, lines.clone()), (opening, hit[1].unwrap(), cs(LOCAL))]),
            ));
        }
    }
    out.truncate(LIMIT);
    out.extend(converted(source, &part, &stmts));
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dividend_in_place.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void show(f32 t, f32 u) {\n    s32 m;\n    s32 s;\n\n    m = (s32) (t * 0.5f) % 60;\n    s = (s32) u % 60;\n    print(m, s);\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("show")).unwrap().into_iter().map(|(_, child)| st(&child)).collect()
    }

    #[test]
    fn a_converted_dividend_is_divided_in_its_own_variable() {
        let first = SOURCE.replace("0.5f) % 60;", "0.5f);\n    m %= 60;");
        let second = SOURCE.replace("u % 60;", "u;\n    s %= 60;");
        assert_eq!(children(SOURCE), vec![first.clone(), second]);
        // the other statement is still offered, and nothing is left after it
        let both = children(&first);
        assert_eq!(both, vec![first.replace("u % 60;", "u;\n    s %= 60;")]);
        assert!(children(&both[0]).is_empty());
    }

    #[test]
    fn quotients_members_and_unsigned_locals() {
        let source = "void show(Rec *r) {\n    u32 n;\n\n    if (r) { n = (u32) r->t[2].v / 3600; }\n    print(n);\n}\n";
        assert_eq!(children(source), vec![source.replace("v / 3600;", "v; n /= 3600;")]);
    }

    #[test]
    fn only_one_operand_of_the_locals_own_type() {
        for (from, to) in [
            ("s = (s32) u % 60", "s = (s32) u * 2 % 60"),   // (u * 2) % 60 is the product's remainder
            ("s = (s32) u % 60", "s = (s32) u % 60 + 1"),   // not the whole value
            ("s = (s32) u % 60", "s = (u32) u % 60"),       // signedness decides the remainder
            ("s = (s32) u % 60", "s = (s16) u % 60"),
            ("s = (s32) u % 60", "gS = (s32) u % 60"),      // no local
            ("s = (s32) u % 60", "s = (s32) (m) - u % 60"), // an operator after a group
            ("    s32 s;", "    s16 s;"),
        ] {
            let source = SOURCE.replace(from, to);
            assert_ne!(source, SOURCE);
            assert_eq!(children(&source).len(), 1, "{to}");
        }
        // a branch's lone statement cannot become two
        let lone = SOURCE.replace("    s = (s32)", "    if (m) s = (s32)").replace("    m = (s32)", "    if (u) m = (s32)");
        assert!(children(&lone).is_empty());
    }
}
