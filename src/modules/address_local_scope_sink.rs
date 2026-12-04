//! address_local_scope_sink.py: a pointer local set to a global's address, declared far above the one nested block that uses it.
use super::c_scan::{close, enclosing_block};
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "address_local_scope_sink";
const USES_FAMILY: &str = "address_local_scope_sink_uses";
const LEVELS: usize = 3;
const ID: &str = r"[A-Za-z_]\w*";

fn re_of(s: String, flags: u32) -> crate::pyre::Regex { rx(&[&cs(&s)], flags) }

/// `_leading_end`: offset just past the declarations that start the block opened at `opening` (None: no newline in the block).
fn leading_end(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<usize> {
    let nl = find_ch(source, '\n', opening + 1, end)?;
    let leading = re_of(format!(
        r"[ \t]*(?:(?:const|volatile|unsigned|signed|struct|union)[ \t]+)*(?!(?:return|goto|else|case|break|continue)\b){ID}[ \t]+\**[ \t]*{ID}(?:\[[^\]\n]*\])?[ \t]*(?:=[^;\n]*)?;[ \t]*\n"), 0);
    let mut at = nl + 1;
    loop {
        match leading.match_at(&clean[..end], at) {
            Some(h) => at = h[1].unwrap(),
            None => return Some(at),
        }
    }
}

/// `_changed(rest, local)`: whether the text after the declaration sets `local` again, or takes its address.
fn changed(rest: &[char], local: &str) -> bool {
    let name = format!(r"(?<![\w.>]){local}\b");
    re_of(format!(r"(?:^|[;{{}}(),])\s*{name}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)"), 0).search(rest, 0).is_some()
        || re_of(format!(r"(?:\+\+|--)\s*{name}(?!\s*(?:\[|\.|->))|{name}\s*(?:\+\+|--)"), 0).search(rest, 0).is_some()
        || re_of(format!(r"(?<![&\w)\]])\s*&\s*{name}(?!\s*(?:\[|\.|->))"), 0).search(rest, 0).is_some()
}

/// `_holding`: opening braces of the blocks inside `home` that hold every use, innermost first.
fn holding(clean: &[char], opening: isize, home: isize, uses: &[usize]) -> Option<Vec<isize>> {
    let mut found = vec![];
    let mut inner = enclosing_block(clean, uses[0] as isize, opening)?;
    while inner > home && inner < close(clean, home, &cs("{"), &cs("}"))? {
        let end = close(clean, inner, &cs("{"), &cs("}"))?;
        if uses.iter().all(|&u| inner < u as isize && (u as isize) < end) { found.push(inner); }
        inner = enclosing_block(clean, inner, opening)?;
    }
    Some(found)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Some(vec![]) };
    let decl = re_of(format!(r"^([ \t]*)((?:{ID}[ \t]+)+\*+[ \t]*)({ID})[ \t]*=[ \t]*([^;\n]*?&[ \t]*{ID}[\s)]*)[ \t]*;[ \t]*\n"), MULTILINE);
    let only = re_of(format!(r"^[\s()\w*]*&\s*{ID}[\s)]*$"), 0);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for hit in finditer(&decl, source, opening, sp.1) {
        let (hs, he) = span(&hit, 0);
        let local = grp(source, &hit, 3).unwrap().to_vec();
        let init = grp(source, &hit, 4).unwrap().to_vec();
        if only.match_at(&init, 0).is_none() { continue; }
        let lstr: String = local.iter().collect();
        let pat = re_of(format!(r"(?<![\w.>]){lstr}\b"), 0);
        let uses: Vec<usize> = pat.find_all(&clean[opening..sp.1]).iter().map(|m| opening + m[0].unwrap())
            .filter(|&u| !(hs <= u && u < he)).collect();
        if uses.is_empty() { continue; }
        let family = if uses.len() == 1 { FAMILY } else { USES_FAMILY };
        if family == USES_FAMILY && changed(&clean[he..sp.1], &lstr) { continue; }
        let home = enclosing_block(&clean, hs as isize, opening as isize)?;
        if home < 0 { continue; }
        let blocks = holding(&clean, opening as isize, home, &uses)?;
        let take = if family == FAMILY { 1 } else { LEVELS };
        for &inner in blocks.iter().take(take) {
            let inner_end = close(&clean, inner, &cs("{"), &cs("}"))?;
            if inner_end < 0 || he as isize > inner { continue; }
            let Some(mut at) = leading_end(source, &clean, inner as usize, inner_end as usize) else { continue };
            let nl = rfind_ch(source, '\n', 0, uses[0]).map_or(0, |p| p + 1);
            at = at.min(nl);
            if at as isize <= inner { continue; }
            let ws = source[at..].iter().take_while(|&&c| c == ' ' || c == '\t').count();
            let indent = if ws > 0 { source[at..at + ws].to_vec() } else { join(&[grp(source, &hit, 1).unwrap(), &cs("  ")]) };
            let moved = join(&[&indent, grp(source, &hit, 2).unwrap(), &local, &cs(" = "), strip(&init), &cs(";\n")]);
            out.push((cs(FAMILY_OF[(family == USES_FAMILY) as usize]), join(&[&source[..hs], &source[he..at], &moved, &source[at..]])));
        }
    }
    out.retain(|x| x.1 != source);
    Some(out)
}
const FAMILY_OF: [&str; 2] = [FAMILY, USES_FAMILY];

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_local_scope_sink.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
