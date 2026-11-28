//! unsigned_mask_modulo.py: `v & (2^k - 1)` and `v % 2^k` swapped on unsigned locals, and `v = (v + 1) & m;` as `v++; v %= m;`.
//! `None` (keep the Python): Python raises (`int('010', 0)`, a non-ASCII digit) at a matched literal.
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::cs;

const UNSIGNED: &str = r"(?:u8|u16|u32|unsigned(?:\s+(?:char|short|int|long))?)";
const LIMIT: usize = 12;

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let sp = match find(source, name) { Some(s) => s, None => return Some(vec![]) };
    let clean = blank(source);
    let brace = find_ch(&clean, '{', sp.0, sp.1);
    let at = rfind_sub(&clean, name, brace);
    let head = (rfind_ch_neg(&clean, '\n', at) + 1) as usize;
    let text = sl(&clean, head, sp.1);
    let mut result: Vec<(Text, Text)> = vec![];
    let mask = re(r"(?<![\w.>*&])(?P<v>[A-Za-z_]\w*)\s*(?P<op>&(?!&)|%)\s*(?P<k>0[xX][0-9a-fA-F]+|\d+)(?![\w.])", 0);
    let decl_words = |value: &[char]| -> Vec<Text> {
        let v: String = value.iter().collect();
        re(&format!(r"([A-Za-z_]\w*)[ \t]+{v}\s*(?=[;,)=\[])"), 0).find_all(text).iter().map(|m| text[m[2].unwrap()..m[3].unwrap()].to_vec()).collect()
    };
    let unsigned_decl = |value: &[char]| -> bool {
        let v: String = value.iter().collect();
        re(&format!(r"\b{UNSIGNED}[ \t]+{v}\s*[;,)=]"), 0).search(text, 0).is_some()
    };
    let word_ok = re(r"(?:u8|u16|u32|unsigned|char|short|int|long)\Z", 0);
    for found in finditer(&mask, &clean, head, sp.1) {
        let value = g(&clean, &found, 1).to_vec();
        let op = g(&clean, &found, 2)[0];
        let number = int0(g(&clean, &found, 3))?;
        let modulus = if op == '%' { number } else { number.saturating_add(1) };
        if modulus < 2 || modulus > 0x10000 || modulus & (modulus - 1) != 0 { continue; }
        let declared: Vec<Text> = decl_words(&value).into_iter().filter(|w| !["return", "else", "case", "goto"].iter().any(|k| cs(k) == *w)).collect();
        if declared.is_empty() || !declared.iter().all(|w| word_ok.match_at(w, 0).is_some()) { continue; }
        if !unsigned_decl(&value) { continue; }
        let (fs, fe) = (found[0].unwrap(), found[1].unwrap());
        let before: Option<char> = rstrip(sl(&clean, 0, fs)).last().copied();
        let after: Vec<char> = lstrip(from(&clean, fe)).iter().take(2).copied().collect();
        if let Some(b) = before { if !"(=,".contains(b) { continue; } }
        let a0 = after.first().copied();
        let a1 = after.get(1).copied();
        let ok = match a0 { None => true, Some(c) => ");,]".contains(c) || (op == '&' && c == '|' && a1 != Some('|')) };
        if !ok { continue; }
        let v: String = value.iter().collect();
        let mut replacement = if op == '&' { format!("{v} % {modulus}") } else { format!("{v} & {:#x}", modulus - 1) };
        if op == '&' && a0 == Some('|') { replacement = format!("({replacement})"); }
        result.push((cs("unsigned_mask_modulo"), cat(&[sl(source, 0, fs), &cs(&replacement), from(source, fe)])));
        if result.len() >= LIMIT { break; }
    }
    let wrap = re(r"(?<=[;{}])(?P<indent>\s*)(?P<v>[A-Za-z_]\w*)\s*=\s*\(\s*(?P=v)\s*\+\s*1\s*\)\s*(?:&|%)\s*(?P<k>0[xX][0-9a-fA-F]+|\d+)\s*;", 0);
    for found in finditer(&wrap, &clean, head, sp.1) {
        let value = g(&clean, &found, 2).to_vec();
        let number = int0(g(&clean, &found, 3))?;
        if !unsigned_decl(&value) { continue; }
        let (fs, fe) = (found[0].unwrap(), found[1].unwrap());
        let modulus = if clean[fs..fe].contains(&'%') { number } else { number.saturating_add(1) };
        if modulus < 2 || modulus > 0x10000 || modulus & (modulus - 1) != 0 { continue; }
        let ind = g(&clean, &found, 1);
        let indent: Text = if ind.is_empty() { cs(" ") } else { ind.to_vec() };
        let v: String = value.iter().collect();
        let repl = cat(&[&indent, &cs(&format!("{v}++;")), &indent, &cs(&format!("{v} %= {modulus};"))]);
        result.push((cs("counter_wrap_remainder"), cat(&[sl(source, 0, fs), &repl, from(source, fe)])));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_mask_modulo.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
