//! address_alias_spelling.py: some uses of a global's address spelled as another global's address plus an offset.
//! `asm` and `header` are passed as texts (the Python's `None` reads as empty).
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};
use crate::pyre::DOTALL;

type Text = Vec<char>;

const LIMIT: usize = 40;
const REACH: i128 = 0x100;

/// `_declared(text)`: name -> element type text of each simple `extern T name;`, the first of a name winning.
fn declared(text: &[char]) -> Vec<(Text, Text)> {
    let pat = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?((?:(?:const|volatile|unsigned|signed|struct|union)[ \t]+)*{IDENT})[ \t]*(\**)[ \t]*({IDENT})[ \t]*(\[[^\]\n]*\])?[ \t]*;"
    ));
    let mut found: Vec<(Text, Text)> = vec![];
    for hit in finditer(&pat, text, 0, text.len()) {
        let ty = group(text, &hit, 1);
        if !group(text, &hit, 2).is_empty() { continue; }
        let t: String = ty.iter().collect();
        if t == "return" || t == "goto" || t == "typedef" { continue; }
        let n = group(text, &hit, 3).to_vec();
        if !found.iter().any(|(k, _)| *k == n) {
            found.push((n, super::pattern_repairs::rstrip(super::pattern_repairs::lstrip(ty)).to_vec()));
        }
    }
    found
}

fn lookup<'a>(d: &'a [(Text, Text)], k: &[char]) -> Option<&'a Text> { d.iter().find(|(n, _)| n == k).map(|(_, v)| v) }

/// `_address_uses(clean, part, symbol)`.
fn address_uses(clean: &[char], part: &View, symbol: &[char]) -> Vec<(usize, usize)> {
    let pat = re(&format!(r"&[ \t]*{}\b(?![ \t]*[\[.(]|[ \t]*->)", escape(symbol).iter().collect::<String>()));
    let region = slice(clean, part.opening, part.end);
    let tail = re(r"[\w)\]]$");
    let ret = re(r"\breturn$");
    let mut uses = vec![];
    for hit in finditer(&pat, region, 0, region.len()) {
        let (hs, he) = span(&hit, 0);
        let start = part.opening + hs;
        let before = rstrip(slice(clean, part.opening, start));
        if before.last() == Some(&'&') || (!before.is_empty() && tail.search(before, 0).is_some() && ret.search(before, 0).is_none()) { continue; }
        uses.push((start, part.opening + he));
    }
    uses
}

/// `_call_argument(clean, start, end)`.
fn call_argument(clean: &[char], start: usize, end: usize) -> bool {
    let after = lstrip(slice_from(clean, end)).first().copied();
    let before = rstrip(slice(clean, 0, start));
    if !matches!(after, Some(',') | Some(')')) || before.is_empty() || !matches!(before[before.len() - 1], '(' | ',') { return false; }
    let mut depth = 0i32;
    let mut at = before.len();
    while at > 0 {
        at -= 1;
        depth += (before[at] == ')') as i32 - (before[at] == '(') as i32;
        if depth < 0 {
            let head = &before[..at];
            return re(&format!(r"{IDENT}[ \t]*$")).search(head, 0).is_some()
                && re(r"\b(?:if|while|for|switch|return|sizeof)[ \t]*$").search(head, 0).is_none();
        }
    }
    false
}

/// `_runs(count)`.
fn runs(count: usize) -> Vec<(usize, usize)> {
    let mut r: Vec<(usize, usize)> = vec![];
    for i in 0..count {
        for j in i..count {
            if !(i == 0 && j == count - 1) { r.push((i, j)); }
        }
    }
    r.sort_by_key(|&(i, j)| (std::cmp::Reverse(j - i), i));
    r
}

fn plain_uses(clean: &[char], part: &View, symbol: &[char]) -> Vec<(usize, usize)> {
    let pat = re(&format!(r"\b{}\b(?![ \t]*\[)", escape(symbol).iter().collect::<String>()));
    let region = slice(clean, part.opening, part.end);
    let sizeof_tail = re(r"\bsizeof[ \t]*\(?$");
    let mut uses = vec![];
    for hit in finditer(&pat, region, 0, region.len()) {
        let (hs, he) = span(&hit, 0);
        let start = part.opening + hs;
        let before = rstrip(slice(clean, part.opening, start));
        if before.last() == Some(&'.')
            || (before.len() >= 2 && before[before.len() - 2..] == ['-', '>'])
            || sizeof_tail.search(before, 0).is_some()
        {
            continue;
        }
        uses.push((start, part.opening + he));
    }
    uses
}

fn choices(count: usize) -> Vec<Vec<usize>> {
    let mut picks: Vec<Vec<usize>> = (0..count).map(|i| vec![i]).collect();
    for skip in 0..count {
        picks.push((0..count).filter(|&i| i != skip).collect());
    }
    for (i, j) in runs(count) {
        picks.push((i..=j).collect());
    }
    let mut uniq: Vec<Vec<usize>> = vec![];
    for p in picks {
        if !p.is_empty() && p.len() < count && !uniq.contains(&p) {
            uniq.push(p);
        }
    }
    uniq
}

fn second_names(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let head = slice(clean, 0, part.opening);
    let array_ext = re_m(&format!(
        r"^[ \t]*extern[ \t]+(?P<type>(?:(?:const|volatile|unsigned|signed|struct|union)[ \t]+)*{IDENT}[ \t]*\**)[ \t]*(?P<name>D_[0-9A-Fa-f]{{8}})[ \t]*(?P<array>\[[^\]\n]*\])?[ \t]*;"
    ));
    let mut per_symbol: Vec<Vec<(Text, Text)>> = vec![];
    for hit in finditer(&array_ext, head, 0, head.len()) {
        let symbol = group(head, &hit, 2).to_vec();
        let sym_s: String = symbol.iter().collect();
        let has_array = hit[6].is_some_and(|a| a < hit[7].unwrap());
        let alias = format!("data_{}", &sym_s[2..]);
        if re(&format!(r"\b{alias}\b")).search(clean, 0).is_some() {
            continue;
        }
        if !asm.is_empty() && re(&format!(r"\baddiu\b[^\n]*%lo\({sym_s}\)")).find_all(asm).len() < 2 {
            continue;
        }
        let uses = if has_array { plain_uses(clean, &part, &symbol) } else { address_uses(clean, &part, &symbol) };
        if uses.len() < 2 {
            continue;
        }
        let ty_s: String = rstrip(lstrip(group(head, &hit, 1))).iter().collect();
        let declared = cs(&format!("extern {ty_s} {alias}{};\n", if has_array { "[]" } else { "" }));
        let name_start = hit[4].unwrap();
        let line = clean[..name_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let rep = cs(&if has_array { alias.clone() } else { format!("&{alias}") });
        let mut children = vec![];
        for pick in choices(uses.len()) {
            let mut edits: Vec<Edit> = vec![(line, line, declared.clone())];
            for i in pick {
                edits.push((uses[i].0, uses[i].1, rep.clone()));
            }
            children.push((cs("address_second_name"), edit(source, &edits)));
        }
        per_symbol.push(children);
    }
    let max_len = per_symbol.iter().map(|c| c.len()).max().unwrap_or(0);
    let mut result = vec![];
    for k in 0..max_len {
        for ch in &per_symbol {
            if k < ch.len() {
                result.push(ch[k].clone());
            }
        }
    }
    result.truncate(LIMIT);
    result
}

/// `_offset_variants(source, name, header='', asm='')`.
fn offset_variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let dname = re(r"\bD_([0-9A-Fa-f]{8})\b");
    let comments = crate::pyre::Regex::new(&cs(r"/\*.*?\*/|//[^\n]*"), DOTALL).unwrap();
    let mut stripped: Text = vec![];
    let mut last = 0;
    for m in comments.find_all(header) {
        let (a, b) = span(&m, 0);
        stripped.extend_from_slice(&header[last..a]);
        last = b;
    }
    stripped.extend_from_slice(&header[last..]);
    let mut types = declared(slice(clean, 0, part.opening));
    for (k, v) in declared(&stripped) {
        match types.iter_mut().find(|(n, _)| *n == k) { Some(e) => e.1 = v, None => types.push((k, v)) }
    }
    let hex = |t: &[char]| i128::from_str_radix(&t.iter().collect::<String>(), 16).unwrap();
    let mut bases: Vec<(Text, i128)> = vec![];
    for m in finditer(&dname, body, 0, body.len()) {
        let sym = group(body, &m, 0).to_vec();
        if lookup(&types, &sym).is_none() || address_uses(clean, &part, &sym).is_empty() { continue; }
        let v = hex(group(body, &m, 1));
        match bases.iter_mut().find(|(n, _)| *n == sym) { Some(e) => e.1 = v, None => bases.push((sym, v)) }
    }
    let contains = |h: &[char], n: &[char]| h.windows(n.len()).any(|w| w == n);
    let mut asm_only: Vec<(Text, i128)> = vec![];
    for m in finditer(&dname, asm, 0, asm.len()) {
        let sym = group(asm, &m, 0).to_vec();
        if contains(body, &sym) || contains(clean, &sym) || contains(header, &sym) { continue; }
        let v = hex(group(asm, &m, 1));
        match asm_only.iter_mut().find(|(n, _)| *n == sym) { Some(e) => e.1 = v, None => asm_only.push((sym, v)) }
    }
    let mut taken: Vec<(Text, Vec<(usize, usize)>)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for m in re(&format!(r"&[ \t]*({IDENT})\b")).find_all(body) {
        let sym = group(body, &m, 1).to_vec();
        if seen.contains(&sym) { continue; }
        seen.push(sym.clone());
        let uses: Vec<(usize, usize)> = address_uses(clean, &part, &sym).into_iter().filter(|&(a, b)| call_argument(clean, a, b)).collect();
        if uses.len() >= 2 && lookup(&types, &sym).is_some() { taken.push((sym, uses)); }
    }
    let kind_re = re(&format!(r"(?:(?:unsigned|signed)[ \t]+)?{IDENT}\Z"));
    let mut result = vec![];
    for (symbol, uses) in &taken {
        let own = dname.match_at(symbol, 0).filter(|m| m[1] == Some(symbol.len()));
        let addresses: Vec<i128> = match own {
            Some(o) => vec![hex(group(symbol, &o, 1))],
            None => {
                let mut v: Vec<i128> = asm_only.iter().map(|(_, a)| *a).collect();
                v.sort();
                v.dedup();
                v
            }
        };
        for address in addresses {
            for (base, wh) in &bases {
                let offset = address - wh;
                if base == symbol || offset == 0 || offset.abs() > REACH { continue; }
                let ty = lookup(&types, symbol).unwrap();
                let tys: String = ty.iter().collect();
                let kind = if kind_re.match_at(ty, 0).is_some() && !tys.starts_with("struct") && !tys.starts_with("union") { tys } else { "void".into() };
                for (first, last) in runs(uses.len()) {
                    let sign = if offset > 0 { '+' } else { '-' };
                    let text = cs(&format!("(({kind} *) ((u8 *) &{} {sign} 0x{:X}))", base.iter().collect::<String>(), offset.abs()));
                    let edits: Vec<Edit> = uses[first..=last].iter().map(|&(a, b)| (a, b, text.clone())).collect();
                    result.push((cs("address_alias_spelling"), edit(source, &edits)));
                }
            }
        }
    }
    result.truncate(LIMIT);
    result
}

/// `variants(source, name, header='', asm='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out = offset_variants(source, name, header, asm);
    out.extend(second_names(source, name, asm));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_alias_spelling.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
