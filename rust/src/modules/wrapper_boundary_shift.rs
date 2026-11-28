//! wrapper_boundary_shift.py: a `do { } while (0)` wrapper taken off one statement and an empty one put after a later statement.
use super::c_scan::close;
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};

const FAMILY: &str = "wrapper_boundary_shift";
const FAMILY_GUARD: &str = "wrapper_boundary_shift_guard";
const WRAPPED: &str = r"^([ \t]*)((?:do \{ )+)([^{}\n]*?;)((?: \} while \(0\);)+)[ \t]*$";
const SIMPLE: &str = r"^[ \t]*(?!(?:if|for|while|do|switch|case|default|else|return|goto|break|continue|typedef)\b)[^#{}\n]*;[ \t]*$";

fn unwrap(line: &[char]) -> Option<(Vec<char>, Vec<char>)> {
    let m = rx(&[&cs(WRAPPED)], 0).match_at(line, 0)?;
    let (ind, open, stmt, shut) = (grp(line, &m, 1)?, grp(line, &m, 2)?, grp(line, &m, 3)?, grp(line, &m, 4)?);
    let (o, c) = (count_sub(open, &cs("do { ")), count_sub(shut, &cs(" } while (0);")));
    if o != c { return None; }
    let inner: Vec<char> = if o == 1 {
        stmt.to_vec()
    } else {
        join(&[&cs("do { ").repeat(o - 1), stmt, &cs(" } while (0);").repeat(o - 1)])
    };
    Some((join(&[ind, &inner]), ind.to_vec()))
}

/// `_drop_guard(source, name)`. Outer `None`: Python raises (`str.index` finds no `)` or `{` after the `for`).
fn drop_guard(source: &[char], name: &[char]) -> Option<Option<Vec<char>>> {
    let Some(sp) = find(source, name) else { return Some(None) };
    let clean = blank(source);
    let guard = rx(&[&cs(r"([ \t]*)if \(([A-Za-z_]\w*) > 0\) \{\s*for \(([A-Za-z_]\w*) = 0; \3 < \2;")], 0);
    for m in finditer(&guard, &clean, sp.0, sp.1) {
        let mstart = span(&m, 0).0;
        let open_if = find_ch(&clean, '{', mstart, clean.len())?;
        let shut_if = close(&clean, open_if as isize, &cs("{"), &cs("}")).unwrap();
        let for_at = find_sub(&clean, &cs("for"), open_if)?;
        let paren = find_ch(&clean, ')', for_at, clean.len())?;
        let open_for = find_ch(&clean, '{', paren, clean.len())?;
        let shut_for = close(&clean, open_for as isize, &cs("{"), &cs("}")).unwrap();
        if shut_if > 0 && shut_for > 0 {
            let (a, b) = (shut_for as usize + 1, shut_if as usize);
            if a >= b || strip(&clean[a..b]).is_empty() {
                let ind = grp(&clean, &m, 1).unwrap();
                return Some(Some(join(&[&source[..mstart], ind, &source[for_at..shut_for as usize + 1], &source[shut_if as usize + 1..]])));
            }
        }
    }
    Some(None)
}

/// `variants(source, name)`. `None`: Python raises inside `_drop_guard`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let lines: Vec<Vec<char>> = source.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let start = source[..sp.0].iter().filter(|&&c| c == '\n').count();
    let end = source[..sp.1].iter().filter(|&&c| c == '\n').count();
    let simple = rx(&[&cs(SIMPLE)], 0);
    let wrapped = rx(&[&cs(WRAPPED)], 0);
    let mut out = vec![];
    for i in start..(end + 1).min(lines.len()) {
        let Some((text, indent)) = unwrap(&lines[i]) else { continue };
        for distance in 1..=2 {
            let at = i + distance;
            if at >= lines.len() || !(i + 1..=at).all(|k| simple.match_at(&lines[k], 0).is_some() && wrapped.match_at(&lines[k], 0).is_none()) {
                break;
            }
            let mut child: Vec<Vec<char>> = lines[..i].to_vec();
            child.push(text.clone());
            child.extend_from_slice(&lines[i + 1..=at]);
            child.push(join(&[&indent, &cs("do { } while (0);")]));
            child.extend_from_slice(&lines[at + 1..]);
            let joined: Vec<char> = child.join(&'\n');
            let bare = drop_guard(&joined, name)?;
            out.push((cs(FAMILY), joined));
            if let Some(b) = bare {
                if !b.is_empty() { out.push((cs(FAMILY_GUARD), b)); }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wrapper_boundary_shift.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
