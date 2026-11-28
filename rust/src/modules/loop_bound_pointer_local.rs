//! loop_bound_pointer_local.py: a do-while's bound read through a pointer named at the top of its guard.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::wave3_m_util::{find_ch, grp, strip};
use super::{cs, rx};

const FAMILY: &str = "loop_bound_pointer_local";
const LIMIT: usize = 6;
const TYPE: &str = r"(?:unsigned\s+(?:int|short|char)|s32|u32|s16|u16|s8|u8|int|short|f32)";
type Text = Vec<char>;

/// `_close(text, at, left, right)`: the index where the bracket depth returns to 0, scanning from `at`.
pub fn close(text: &[char], at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += (text[i] == left) as i64 - (text[i] == right) as i64;
        if depth == 0 { return Some(i); }
    }
    None
}

/// `_element_type(source, clean, base)`: the element type text of `base`'s declaration.
pub fn element_type(source: &[char], clean: &[char], base: &[char]) -> Option<Text> {
    let m = crate::pyre::MULTILINE;
    let r1 = rx(&[&cs(&format!(r"^[ \t]*(?:extern\s+)?({TYPE})\s+")), base, &cs(r"\s*\[[^\]]*\]\s*;")], m);
    if let Some(f) = r1.search(source, 0) { return Some(grp(source, &f, 1).unwrap().to_vec()); }
    let r2 = rx(&[&cs(&format!(r"^[ \t]*({TYPE})\s*\*\s*")), base, &cs(r"\s*;")], m);
    if let Some(f) = r2.search(clean, 0) { return Some(grp(clean, &f, 1).unwrap().to_vec()); }
    let r3 = rx(&[&cs(&format!(r"[(,]\s*({TYPE})\s*\*\s*")), base, &cs(r"\s*[,)]")], 0);
    r3.search(clean, 0).map(|f| grp(clean, &f, 1).unwrap().to_vec())
}

/// `_assigned(text, name)`.
pub fn assigned(text: &[char], name: &[char]) -> bool {
    rx(&[&cs(r"(?<![\w.>])(?:"), name, &cs(r"\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*"), name, &cs(r"\b)")], 0).search(text, 0).is_some()
}

/// `variants(source, name, header='')`; `None` where the Python raises (a bound that never closes).
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let region = &clean[lo.min(clean.len())..hi.max(lo).min(clean.len())];
    if rx(&[&cs(r"\bvolatile\b")], 0).search(region, 0).is_some()
        || rx(&[&cs(r"^  \S[^\n]*\blim\b")], crate::pyre::MULTILINE).search(region, 0).is_some() { return Some(vec![]); }
    let guard_re = rx(&[&cs(&format!(r"\bif\s*\(\s*({IDENT})\s*\[\s*({IDENT})\s*\]\s*!=\s*0\s*\)\s*\{{"))], 0);
    let do_re = rx(&[&cs(r"\bdo\s*\{")], 0);
    let while_re = rx(&[&cs(r"\s*while\s*\(")], 0);
    let lim_re = rx(&[&cs(r"\blim\b")], 0);
    let mut sites: Vec<Vec<(usize, usize, Text)>> = vec![];
    for guard in guard_re.find_all(region) {
        let (base, index) = (grp(region, &guard, 1).unwrap(), grp(region, &guard, 2).unwrap());
        let opening = lo + guard[1].unwrap() - 1;
        let Some(closing) = close(clean, opening, '{', '}') else { continue };
        let block = &clean[opening + 1..closing.max(opening + 1)];
        let Some(lp) = do_re.search(block, 0) else { continue };
        let body_open = opening + 1 + lp[1].unwrap() - 1;
        let body_close = close(clean, body_open, '{', '}');
        let tail = match body_close { Some(bc) if bc > 0 => if bc + 1 <= clean.len() { while_re.match_at(clean, bc + 1) } else { None }, _ => None };
        let Some(tail) = tail else { continue };
        let cond_open = tail[1].unwrap() - 1;
        let cond_close = close(clean, cond_open, '(', ')')?;
        let cond = &clean[cond_open..cond_close + 1];
        let read = rx(&[&cs(r"(?<![\w.>])"), base, &cs(r"\s*\[\s*"), index, &cs(r"\s*\]")], 0).search(cond, 0);
        if lim_re.search(block, 0).is_some() { continue; }
        let Some(read) = read else { continue };
        let span = &clean[opening..closing];
        if assigned(span, index) || assigned(span, base) { continue; }
        let mut full: Text = header.to_vec();
        full.push('\n');
        full.extend_from_slice(source);
        let Some(kind) = element_type(&full, clean, base) else { continue };
        let first = find_ch(clean, '\n', opening, clean.len()).map_or(0, |x| x + 1);
        let indent_len = clean[first..].iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let mut ins: Text = clean[first..first + indent_len].to_vec();
        ins.extend_from_slice(&kind);
        ins.extend(cs(" *lim = "));
        ins.extend_from_slice(base);
        ins.extend(cs(" + "));
        ins.extend_from_slice(index);
        ins.extend(cs(";\n"));
        sites.push(vec![(first, first, ins), (cond_open + read[0].unwrap(), cond_open + read[1].unwrap(), cs("*lim"))]);
    }
    let _ = strip;
    Some(sites.iter().take(LIMIT).map(|s| (cs(FAMILY), edit(source, s))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_bound_pointer_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(match r { None => "ni".to_string(), Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])) })
        }
        _ => None,
    }
}
