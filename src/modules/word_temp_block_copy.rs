//! word_temp_block_copy.py: a run of word loads into temporaries and the run of stores that writes them back, as the
//! struct assignment it was. `variants` answers `None` (keep the Python) where `int(text, 0)` of an offset would raise
//! (a decimal literal with a leading zero) or the number does not fit an `i128`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "word_temp_block_copy";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const WORD: &str = r"(?:volatile\s+)?(?:s32|u32|int|M2C_UNK|M2C_UNK32)";

/// `int(text, 0)` for the literals `NUM` admits.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return super::pattern_repairs::py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    super::pattern_repairs::py_int(t, 10)
}

/// `ACCESS`: five groups (base, offset, zero-offset base, field base, field offset).
fn access() -> String {
    format!(
        r"(?:\*\s*\(\s*{WORD}\s*\*\s*\)\s*(?:\(\s*(?:\(\s*(?:s8|u8|char)\s*\*\s*\)\s*)?({IDENT})\s*\+\s*({NUM})\s*\)|({IDENT}))|M2C_FIELD\(\s*({IDENT})\s*,\s*{WORD}\s*\*\s*,\s*({NUM})\s*\))"
    )
}

fn load_re() -> Regex {
    re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*(?:\(\s*s32\s*\)\s*)?{}\s*;[ \t]*\n", access()))
}

fn store_re() -> Regex {
    re_m(&format!(r"^([ \t]*){}\s*=\s*(?:\(\s*s32\s*\)\s*)?({IDENT})\s*;[ \t]*\n", access()))
}

/// `_address(m, side)`: `(base, offset)`; `group0` is the first of the five access groups (3 for a load, 2 for a store).
fn address(text: &[char], m: &Caps, group0: usize) -> Option<(Text, i128)> {
    let g = |k: usize| m.get(2 * k).copied().flatten().map(|_| group(text, m, k).to_vec());
    if let Some(b) = g(group0) {
        return Some((b, int0(&g(group0 + 1).unwrap())?));
    }
    if let Some(z) = g(group0 + 2) {
        return Some((z, 0));
    }
    Some((g(group0 + 3).unwrap(), int0(&g(group0 + 4).unwrap())?))
}

struct Run { start: usize, stop: usize, n: usize, dst: Text, dbase: i128, src: Text, sbase: i128, temps: Vec<Text> }

/// `_runs(clean, opening, end)`; `None`: `int()` raises.
fn runs(clean: &[char], opening: usize, end: usize) -> Option<Vec<Run>> {
    let (load, store) = (load_re(), store_re());
    let mut out = vec![];
    let mut pos = opening + 1;
    let limited = &clean[..end.min(clean.len())];
    while let Some(first) = load.search(limited, pos) {
        let indent = group(clean, &first, 1).to_vec();
        let mut loads = vec![first.clone()];
        let mut cursor = first[1].unwrap();
        while let Some(nxt) = load.match_at(clean, cursor) {
            if group(clean, &nxt, 1) != indent { break; }
            cursor = nxt[1].unwrap();
            loads.push(nxt);
        }
        let mut stores: Vec<Caps> = vec![];
        while let Some(nxt) = store.match_at(clean, cursor) {
            if group(clean, &nxt, 1) != indent { break; }
            cursor = nxt[1].unwrap();
            stores.push(nxt);
        }
        pos = loads.last().unwrap()[1].unwrap();
        let n = loads.len();
        if n < 2 || stores.len() < n {
            continue;
        }
        let (src, sbase) = address(clean, &loads[0], 3)?;
        let (dst, dbase) = address(clean, &stores[0], 2)?;
        let temps: Vec<Text> = loads.iter().map(|m| group(clean, m, 2).to_vec()).collect();
        let mut uniq = temps.clone();
        uniq.sort();
        uniq.dedup();
        if uniq.len() != n || temps.contains(&src) || temps.contains(&dst) {
            continue;
        }
        let mut bad = false;
        for (k, m) in loads.iter().enumerate() {
            if address(clean, m, 3)? != (src.clone(), sbase + 4 * k as i128) {
                bad = true;
                break;
            }
        }
        if bad {
            continue;
        }
        for (k, m) in stores[..n].iter().enumerate() {
            if group(clean, m, 7) != temps[k] || address(clean, m, 2)? != (dst.clone(), dbase + 4 * k as i128) {
                bad = true;
                break;
            }
        }
        if bad {
            continue;
        }
        let last = stores[n - 1][1].unwrap();
        out.push(Run { start: first[0].unwrap(), stop: last, n, dst, dbase, src, sbase, temps });
        pos = last;
    }
    Some(out)
}

/// Stores that each read their word straight from the source, with no temporary between: `*(s32 *) (d + 0x20) =
/// *(s32 *) (s + 0x14);` and the next offsets, `d` and `s` byte pointers.
fn direct_runs(clean: &[char], opening: usize, end: usize) -> Vec<Run> {
    let word = |base: &str| format!(r"\*\s*\(\s*\(\s*(?:s32|u32|M2C_UNK32)\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*({NUM})\s*\)\s*\){base}");
    let store = re_m(&format!(r"^([ \t]*){}\s*=\s*\(?\s*{}\s*\)?\s*;[ \t]*\n", word(""), word("")));
    let byte_pointer = |name: &[char]| {
        let n: String = escape(name).iter().collect();
        re(&format!(r"\b(?:char|s8|u8)\s*\*\s*{n}\b")).search(clean, 0).is_some()
    };
    let hits: Vec<Caps> = finditer(&store, clean, opening, end);
    let mut out = vec![];
    let mut at = 0;
    while at < hits.len() {
        let first = &hits[at];
        let g = |m: &Caps, k: usize| group(clean, m, k).to_vec();
        let (dst, src) = (g(first, 2), g(first, 4));
        let (Some(dbase), Some(sbase)) = (int0(&g(first, 3)), int0(&g(first, 5))) else { break };
        let mut n = 1;
        while let Some(next) = hits.get(at + n) {
            let step = 4 * n as i128;
            if next[0] != hits[at + n - 1][1] || g(next, 1) != g(first, 1) || g(next, 2) != dst || g(next, 4) != src
                || int0(&g(next, 3)) != Some(dbase + step) || int0(&g(next, 5)) != Some(sbase + step)
            {
                break;
            }
            n += 1;
        }
        if n >= 2 && dst != src && byte_pointer(&dst) && byte_pointer(&src) {
            out.push(Run { start: first[0].unwrap(), stop: hits[at + n - 1][1].unwrap(), n, dst, dbase, src, sbase, temps: vec![] });
        }
        at += n;
    }
    out
}

/// `_used_once(clean, opening, end, temp, start, stop)`.
fn used_once(clean: &[char], opening: usize, end: usize, temp: &[char], start: usize, stop: usize) -> bool {
    let t: String = escape(temp).iter().collect();
    let decl = re(&format!(r"\s*(?:register\s+)?(?:volatile\s+)?(?:s32|u32|int|M2C_UNK|M2C_UNK32)\b[^=;()]*;\s*$"));
    for m in re(&format!(r"\b{t}\b")).find_all(slice(clean, opening, end)) {
        let at = opening + m[0].unwrap();
        if start <= at && at < stop {
            continue;
        }
        let ls = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let le = match clean[at..].iter().position(|&c| c == '\n') {
            Some(p) => at + p,
            None => clean.len().saturating_sub(1),
        };
        if decl.match_at(slice(clean, ls, le), 0).is_none() {
            return false;
        }
    }
    true
}

/// `_rewrite(source, span, runs)`.
fn rewrite(source: &[char], sp: (usize, usize), runs: &[&Run]) -> Text {
    let mut text = source.to_vec();
    let mut records: Vec<usize> = vec![];
    let mut sorted: Vec<&&Run> = runs.iter().collect();
    sorted.sort_by_key(|r| std::cmp::Reverse(r.start));
    for r in sorted {
        let indent: Text = slice_from(&text, r.start).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let record = format!("__repair_words{}", r.n);
        if !records.contains(&r.n) { records.push(r.n); }
        let mut line = indent;
        line.extend(cs(&format!(
            "*({record} *) ((s8 *) {} + 0x{:X}) = *({record} *) ((s8 *) {} + 0x{:X});\n",
            r.dst.iter().collect::<String>(), r.dbase, r.src.iter().collect::<String>(), r.sbase
        )));
        let mut t = slice(&text, 0, r.start).to_vec();
        t.extend(line);
        t.extend_from_slice(slice_from(&text, r.stop));
        text = t;
    }
    let at = source[..sp.0.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    records.sort();
    let mut typedefs: Text = vec![];
    for n in records {
        if !super::pattern_repairs::contains(&text, &format!("}} __repair_words{n};")) {
            typedefs.extend(cs(&format!("typedef struct {{ s32 w[{n}]; }} __repair_words{n};\n")));
        }
    }
    let mut out = slice(&text, 0, at).to_vec();
    out.extend(typedefs);
    out.extend_from_slice(slice_from(&text, at));
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| p + sp.0) else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let all = runs(&clean, opening, end)?;
    let direct = direct_runs(&clean, opening, end);
    let good: Vec<&Run> = all.iter().filter(|r| r.temps.iter().all(|t| used_once(&clean, opening, end, t, r.start, r.stop))).collect();
    let good: Vec<&Run> = good.into_iter().chain(&direct).collect();
    if good.is_empty() {
        return Some(vec![]);
    }
    let mut result: Vec<(Text, Text)> = good.iter().take(4).map(|r| (cs(FAMILY), rewrite(source, sp, &[r]))).collect();
    if good.len() > 1 {
        result.push((cs(FAMILY), rewrite(source, sp, &good)));
    }
    let _ = (finditer, span);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_temp_block_copy.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}

#[cfg(test)]
mod byte_cast_tests {
    use super::*;

    #[test]
    fn words_copied_one_at_a_time_between_byte_pointers_are_one_copy() {
        let src = "void f(void) {\n    char *d;\n    char *s;\n\n    *((s32 *) (d + 0x20)) = (*((s32 *) (s + 0x14)));\n    *((s32 *) (d + 0x24)) = (*((s32 *) (s + 0x18)));\n}\n";
        let out = variants(&cs(src), &cs("f")).unwrap();
        let made: String = out[0].1.iter().collect();
        assert!(made.contains("    *(__repair_words2 *) ((s8 *) d + 0x20) = *(__repair_words2 *) ((s8 *) s + 0x14);\n"), "{made}");
    }

    #[test]
    fn words_read_through_a_byte_pointer_cast_are_one_copy() {
        let src = "void f(void *p, void *q) {\n    s32 a;\n    s32 b;\n\n    a = *(s32 *)((s8 *)p + 0x14);\n    b = *(s32 *)((s8 *)p + 0x18);\n    *(s32 *)((s8 *)q + 0x14) = a;\n    *(s32 *)((char *)q + 0x18) = b;\n}\n";
        let out = variants(&cs(src), &cs("f")).unwrap();
        let made: String = out[0].1.iter().collect();
        assert!(made.contains("*(__repair_words2 *) ((s8 *) q + 0x14) = *(__repair_words2 *) ((s8 *) p + 0x14);"), "{made}");
    }
}
