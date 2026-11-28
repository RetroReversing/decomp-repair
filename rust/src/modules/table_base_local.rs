//! table_base_local.py: a table's address held in a pointer local, where the slot's address is taken in the middle of an expression.
use super::arm_block_support::{local_declaration, IDENT};
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::wave3_m_util::{finditer, fullmatch, grp, lstrip, rfind_ch, rstrip, strip};
use super::{cs, escape, rx};

const FAMILY: &str = "table_base_local";
const LIMIT: usize = 6;
type Text = Vec<char>;

/// `_arrays(text)`: `extern type NAME[...];` declarations, name -> type (a later one replaces an earlier one).
pub fn arrays(text: &[char]) -> Vec<(Text, Text)> {
    let re = rx(&[&cs(&format!(
        r"^[ \t]*extern\s+(?P<type>(?:(?:unsigned|signed|const)\s+)*{IDENT})\s+(?P<name>{IDENT})\s*\[\s*[^\]]*\]\s*;"))], crate::pyre::MULTILINE);
    let mut found: Vec<(Text, Text)> = vec![];
    for h in re.find_all(text) {
        let (t, n) = (grp(text, &h, 1).unwrap().to_vec(), grp(text, &h, 2).unwrap().to_vec());
        match found.iter_mut().find(|(k, _)| *k == n) { Some(e) => e.1 = t, None => found.push((n, t)) }
    }
    found
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut table = arrays(&blank(header));
    for (k, v) in arrays(&clean[..part.opening]) {
        match table.iter_mut().find(|(n, _)| *n == k) { Some(e) => e.1 = v, None => table.push((k, v)) }
    }
    if table.is_empty() { return vec![]; }
    let slot = rx(&[&cs(&format!(
        r"(?P<v>{IDENT})\s*=(?!=)\s*&\s*(?P<sym>{IDENT})\s*\[(?P<idx>[^\[\];,()]+(?:\([^()]*\)[^\[\];,()]*)*)\]"))], 0);
    let mut sites: Vec<(Vec<Option<usize>>, bool)> = vec![];
    for hit in finditer(&slot, clean, part.opening + 1, part.end) {
        let sym = grp(clean, &hit, 2).unwrap();
        if !table.iter().any(|(n, _)| n == sym) { continue; }
        let v = grp(clean, &hit, 1).unwrap();
        match local_declaration(clean, part.opening, v) { Some((_, b)) if !b.is_empty() => {} _ => continue }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let before = rstrip(&clean[..hs]).last().copied();
        let after = lstrip(&clean[he..(he + 40).min(clean.len())]).first().copied();
        // Python's `'' in 'abc'` is true: an empty `before`/`after` passes a membership test
        let before_in = |set: &str| before.map_or(true, |c| set.contains(c));
        let after_in = |set: &str| after.map_or(true, |c| set.contains(c));
        let statement = before_in(";{}") && after == Some(';');
        let listed = before_in("(,") && after_in(",)");
        if !(statement || listed) { continue; }
        let pat = rx(&[&cs(r"\b"), &escape(sym), &cs(r"\s*\[[^\]]*"), &escape(v), &cs(r"\b")], 0);
        if pat.search(&clean[hs..he], 0).is_some() { continue; }
        sites.push((hit, statement));
    }
    if sites.is_empty() { return vec![]; }
    let decl_at = clean[part.opening..].iter().position(|&c| c == '\n').map_or(0, |p| part.opening + p + 1);
    let indent_len = source[decl_at.min(source.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').count();
    let indent: Text = if indent_len == 0 { cs("    ") } else { source[decl_at..decl_at + indent_len].to_vec() };
    let made = |chosen: &[(usize, &(Vec<Option<usize>>, bool))]| -> Option<Text> {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut declarations: Text = vec![];
        for (number, (hit, statement)) in chosen {
            let tab = cs(&format!("tab{number}"));
            if rx(&[&cs(r"\b"), &tab, &cs(r"\b")], 0).search(clean, 0).is_some() { return None; }
            let sym = grp(clean, hit, 2).unwrap();
            let ty = &table.iter().find(|(n, _)| n == sym).unwrap().1;
            declarations.extend_from_slice(&indent);
            declarations.extend_from_slice(ty);
            declarations.extend(cs(" *"));
            declarations.extend_from_slice(&tab);
            declarations.extend(cs(";\n"));
            let idx = strip(grp(clean, hit, 3).unwrap());
            let index: Text = if fullmatch(&[&cs(r"\w+")], 0, idx).is_some() { idx.to_vec() } else { let mut x = vec!['(']; x.extend_from_slice(idx); x.push(')'); x };
            let mut slot_text: Text = grp(clean, hit, 1).unwrap().to_vec();
            slot_text.extend(cs(" = "));
            slot_text.extend_from_slice(&tab);
            slot_text.extend(cs(" + "));
            slot_text.extend_from_slice(&index);
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            let mut rep: Text = tab.clone();
            rep.extend(cs(" = "));
            rep.extend_from_slice(sym);
            if *statement {
                let ls = rfind_ch(source, '\n', 0, hs).map_or(0, |x| x + 1);
                let pad_len = source[ls..hs].iter().take_while(|&&c| c == ' ' || c == '\t').count();
                rep.extend(cs(";\n"));
                rep.extend_from_slice(&source[ls..ls + pad_len]);
            } else {
                rep.extend(cs(", "));
            }
            rep.extend(slot_text);
            edits.push((hs, he, rep));
        }
        edits.push((decl_at, decl_at, declarations));
        Some(edit(source, &edits))
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let numbered: Vec<(usize, &(Vec<Option<usize>>, bool))> = sites.iter().enumerate().map(|(i, s)| (i + 1, s)).collect();
    if numbered.len() > 1 {
        if let Some(t) = made(&numbered) { if !t.is_empty() && t != source { out.push((cs(FAMILY), t)); } }
    }
    for item in numbered.iter().take(LIMIT - out.len()) {
        if let Some(t) = made(&[*item]) {
            let entry = (cs(FAMILY), t.clone());
            if !t.is_empty() && t != source && !out.contains(&entry) { out.push(entry); }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_base_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
