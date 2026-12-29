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

/// `_runs(count)`: every run of neighbouring places but the whole, longest first. Made as asked for: there are about half of `count` squared.
fn runs(count: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..count.saturating_sub(1)).rev().flat_map(move |span| (0..count - span).map(move |i| (i, i + span)))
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

/// The first `LIMIT` sets of uses to respell: each alone, all but one, then the runs. No caller can take more, and there are about
/// half of `count` squared runs of up to `count` places each.
fn choices(count: usize) -> Vec<Vec<usize>> {
    let singles = (0..count).map(|i| vec![i]);
    let all_but = (0..count).map(move |skip| (0..count).filter(|&i| i != skip).collect::<Vec<usize>>());
    let runs = runs(count).map(|(i, j)| (i..=j).collect());
    let mut uniq: Vec<Vec<usize>> = vec![];
    for p in singles.chain(all_but).chain(runs) {
        if !p.is_empty() && p.len() < count && !uniq.contains(&p) {
            uniq.push(p);
            if uniq.len() == LIMIT {
                break;
            }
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
    let mut per_symbol = vec![];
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
        per_symbol.push((line, declared, rep, choices(uses.len()), uses));
    }
    // one from each symbol in turn; only the children returned are written out
    let max_len = per_symbol.iter().map(|(_, _, _, picks, _)| picks.len()).max().unwrap_or(0);
    let mut result = vec![];
    for k in 0..max_len {
        for (line, declared, rep, picks, uses) in &per_symbol {
            if result.len() < LIMIT && k < picks.len() {
                let mut edits: Vec<Edit> = vec![(*line, *line, declared.clone())];
                edits.extend(picks[k].iter().map(|&i| (uses[i].0, uses[i].1, rep.clone())));
                result.push((cs("address_second_name"), edit(source, &edits)));
            }
        }
    }
    result
}

/// A ROM address has two symbol names, `D_9BB820` and `D_009BB820`: gcc's cse sees two symbols and builds the address again
/// where it would have kept it in a saved register over a call. Where the target builds it twice (`addiu %lo` of either name),
/// the uses past the first call after its first use take the other name; all such addresses at once, then each alone.
/// Case: a KMC GCC 2.7.2 N64 scene loader, three segment ends that are the next segment's start.
fn padded_names(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let mut low: Vec<Text> = vec![];
    for hit in finditer(&re(r"\bD_(?:00)?([0-9A-Fa-f]{6})\b"), body, 0, body.len()) {
        let digits = group(body, &hit, 1).to_vec();
        if !low.contains(&digits) {
            low.push(digits);
        }
    }
    let call = re(r"\b(?!(?:if|while|for|switch|sizeof|return)\b)[A-Za-z_]\w*[ \t]*\(");
    let mut per_address: Vec<Vec<Edit>> = vec![];
    for digits in low {
        let digits: String = digits.iter().collect();
        let names = [format!("D_{digits}"), format!("D_00{digits}")];
        let built = re(&format!(r"\baddiu\b[^\n]*%lo\(D_(?:00)?{digits}\)"));
        if built.find_all(asm).len() < 2 {
            continue;
        }
        let mut uses: Vec<(usize, usize, usize)> = vec![];
        for (which, symbol) in names.iter().enumerate() {
            uses.extend(plain_uses(clean, &part, &cs(symbol)).into_iter().map(|(a, b)| (a, b, which)));
        }
        uses.sort();
        let Some(&(_, first_end, first)) = uses.first() else { continue };
        let Some(found) = call.search(slice(clean, first_end, part.end), 0) else { continue };
        let after_call = first_end + found[1].unwrap();
        let Some(split) = (after_call..part.end.min(clean.len())).find(|&i| clean[i] == ';') else { continue };
        if !uses.iter().any(|u| u.0 > split) {
            continue;
        }
        let mut edits: Vec<Edit> = uses
            .iter()
            .filter_map(|&(a, b, which)| {
                let want = if a > split { 1 - first } else { first };
                (which != want).then(|| (a, b, cs(&names[want])))
            })
            .collect();
        if edits.is_empty() {
            continue;
        }
        // the other name is declared beside the one the source declares, with its type
        let other = 1 - first;
        let declaration = |symbol: &str| {
            re_m(&format!(r"^[ \t]*extern\b[^;\n]*?\b(?P<name>{symbol})\b[^;\n]*;[ \t]*\n")).search(clean, 0)
        };
        if declaration(&names[other]).is_none() {
            let Some(line) = declaration(&names[first]) else { continue };
            let (from, to) = (line[0].unwrap(), line[1].unwrap());
            let (at, end) = (line[2].unwrap(), line[3].unwrap());
            let text = [slice(source, from, at), &cs(&names[other])[..], slice(source, end, to)].concat();
            edits.push((to, to, text));
        }
        per_address.push(edits);
    }
    let child = |edits: Vec<Edit>| {
        let mut edits = edits;
        edits.sort_by_key(|e| (e.0, e.1));
        (cs("address_second_name"), edit(source, &edits))
    };
    let mut out = vec![];
    if per_address.len() > 1 {
        out.push(child(per_address.concat()));
    }
    out.extend(per_address.into_iter().take(LIMIT - 1).map(child));
    out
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
                    if result.len() == LIMIT {
                        return result;
                    }
                }
            }
        }
    }
    result
}

/// `variants(source, name, header='', asm='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out = padded_names(source, name, asm);
    out.extend(offset_variants(source, name, header, asm));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rom_address_built_twice_takes_its_other_name_after_the_call() {
        let source = "extern char D_9BB820[];\nvoid f(void) {\n    g(D_9BB820 - 4);\n    h(1);\n    g(D_9BB820 + 4);\n}\n";
        let asm = "addiu $a0, $s0, %lo(D_9BB820)\naddiu $a0, $a0, %lo(D_009BB820)\n";
        let got = padded_names(&cs(source), &cs("f"), &cs(asm));
        assert_eq!(got.len(), 1);
        let text: String = got[0].1.iter().collect();
        assert_eq!(text, "extern char D_9BB820[];\nextern char D_009BB820[];\nvoid f(void) {\n    g(D_9BB820 - 4);\n    h(1);\n    g(D_009BB820 + 4);\n}\n");
        // built once: the register kept it
        assert!(padded_names(&cs(source), &cs("f"), &cs("addiu $a0, $s0, %lo(D_9BB820)\n")).is_empty());
    }

    #[test]
    fn runs_come_longest_first_without_the_whole() {
        assert_eq!(runs(3).collect::<Vec<_>>(), vec![(0, 1), (1, 2), (0, 0), (1, 1), (2, 2)]);
        assert_eq!(runs(1).count() + runs(0).count(), 0);
    }

    // 2,000 uses have two million runs of up to 2,000 places: only the ones offered are made. The body is smaller:
    // finding the uses in it rescans the text before each one
    #[test]
    fn many_uses_stop_at_the_limit() {
        let source = format!("extern s32 D_80003000;\nvoid f(void) {{\n{}}}\n", "    p = &D_80003000;\n".repeat(200));
        assert_eq!(choices(2000).len(), LIMIT);
        assert_eq!(variants(&cs(&source), &cs("f"), &[], &[]).len(), LIMIT);
    }
}
