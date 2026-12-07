//! A global table of records whose members are all one integer type, declared and read as a flat array of that type:
//! `extern Ids tab[];` read as `tab[i].finish` becomes `extern s32 tab[];` read as `tab[i * 2 + 1]`.
//!
//! Why: KMC GCC 2.7.2 expands an `ARRAY_REF` with the index `i * 2 + 1` through its own `i * 2` pseudo, where the record
//! form (and the cast form `((s32 *) tab)[i * 2 + 1]` that `flat_member_subscript` writes) folds the address to one
//! `i * 8 + 4`. The pseudo's number decides which stack slot reload gives it once it is spilled: a 790-instruction race
//! task had its two loop-hoisted invariants `idx * 2` and `idx * 8` in swapped slots (0xBC/0xC4), and only the flat
//! declaration put them back (387 -> 0); the cast spelling and a local index both stayed at 387 or got worse.
//! Every read of the table is rewritten at once, since the declaration changes for all of them.

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "record_array_flat_decl",
    families: &["record_array_flat_decl"],
    needs: &["source", "name"],
    order: 157,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "record_array_flat_decl";
const WIDTH: &str = r"(?:[su](?:8|16|32)|(?:(?:unsigned|signed)\s+)?(?:char|short|int|long))";

/// `{typedef name: (member type, [member names])}` for structs whose members are all one integer type (two or more).
fn records(clean: &[char]) -> Vec<(String, (String, Vec<String>))> {
    let st_rx = re(r"\btypedef\s+struct\s*(?:[A-Za-z_]\w*\s*)?\{([^{}]*)\}\s*([A-Za-z_]\w*)\s*;");
    let mem_rx = re(&format!(r"^\s*({WIDTH})\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*;"));
    let mut out = vec![];
    for m in finditer(&st_rx, clean, 0, clean.len()) {
        let body: String = group(clean, &m, 1).iter().collect();
        let name: String = group(clean, &m, 2).iter().collect();
        let (mut kinds, mut members): (Vec<String>, Vec<String>) = (vec![], vec![]);
        let mut ok = true;
        for stmt in body.split(';') {
            if stmt.trim().is_empty() {
                continue;
            }
            let line: Vec<char> = format!("{stmt};").chars().collect();
            let hits = finditer(&mem_rx, &line, 0, line.len());
            let Some(h) = hits.first() else {
                ok = false;
                break;
            };
            let kind = group(&line, h, 1).iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
            for item in group(&line, h, 2).iter().collect::<String>().split(',') {
                members.push(item.trim().to_string());
            }
        }
        if ok && kinds.len() == 1 && members.len() > 1 {
            out.push((name, (kinds.pop().unwrap(), members)));
        }
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Index of the `]` matching the `[` at `open`.
fn close_bracket(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => {
                depth -= 1;
                if depth == 0 {
                    return if c == ']' { Some(i) } else { None };
                }
            }
            _ => {}
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let recs = records(clean);
    if recs.is_empty() {
        return vec![];
    }
    let ext = re(r"\bextern\s+([A-Za-z_]\w*)\s+([A-Za-z_]\w*)\s*\[\s*\d*\s*\]\s*;");
    let mut out = vec![];
    for d in finditer(&ext, clean, 0, clean.len()) {
        let kind: String = group(clean, &d, 1).iter().collect();
        let array: String = group(clean, &d, 2).iter().collect();
        let Some((_, (width, members))) = recs.iter().find(|(n, _)| *n == kind) else { continue };
        let (ds, de) = (d[0].unwrap(), d[1].unwrap());
        let arr: Vec<char> = array.chars().collect();
        // Every other mention of the array must be `array[index].member`: anything else (its address, a whole
        // element) has no flat spelling.
        let mut edits: Vec<(usize, usize, String)> = vec![];
        let mut ok = true;
        let mut i = 0;
        while i + arr.len() <= clean.len() {
            if clean[i..i + arr.len()] != arr[..] || (i > 0 && (is_word(clean[i - 1]) || clean[i - 1] == '.' || clean[i - 1] == '>'))
                || clean.get(i + arr.len()).is_some_and(|&c| is_word(c))
            {
                i += 1;
                continue;
            }
            if i >= ds && i < de {
                i = de;
                continue;
            }
            let mut j = i + arr.len();
            while clean.get(j).is_some_and(|c| c.is_whitespace()) {
                j += 1;
            }
            let Some(stop) = (clean.get(j) == Some(&'[')).then(|| close_bracket(clean, j)).flatten() else {
                ok = false;
                break;
            };
            let index: String = source[j + 1..stop].iter().collect::<String>().trim().to_string();
            let mut k = stop + 1;
            while clean.get(k).is_some_and(|c| c.is_whitespace()) {
                k += 1;
            }
            if clean.get(k) != Some(&'.') {
                ok = false;
                break;
            }
            k += 1;
            while clean.get(k).is_some_and(|c| c.is_whitespace()) {
                k += 1;
            }
            let m0 = k;
            while clean.get(k).is_some_and(|&c| is_word(c)) {
                k += 1;
            }
            let member: String = clean[m0..k].iter().collect();
            let Some(pos) = members.iter().position(|m| *m == member) else {
                ok = false;
                break;
            };
            let plain = !index.is_empty() && index.chars().all(is_word);
            let index = if plain { index } else { format!("({index})") };
            let flat = if pos == 0 { format!("{array}[{index} * {}]", members.len()) } else { format!("{array}[{index} * {} + {pos}]", members.len()) };
            edits.push((i, k, flat));
            i = k;
        }
        if !ok || edits.is_empty() {
            continue;
        }
        let mut text: Vec<char> = source.to_vec();
        for (lo, hi, rep) in edits.iter().rev() {
            text.splice(*lo..*hi, rep.chars());
        }
        text.splice(ds..de, format!("extern {width} {array}[];").chars());
        out.push((cs(FAMILY), text));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_array_flat_decl.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn flattens_every_member_read_and_the_declaration() {
        let src = "typedef struct Ids { s32 run; s32 finish; } Ids;\nextern Ids tab[];\nvoid g(s32, s32);\n\
                   void f(u16 idx) {\n    g(tab[idx].run, tab[idx + 1].finish);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("extern s32 tab[];"));
        assert!(out[0].contains("g(tab[idx * 2], tab[(idx + 1) * 2 + 1]);"));
        assert!(!out[0].contains("Ids tab"));
    }

    #[test]
    fn declines_a_table_used_whole_or_with_mixed_members() {
        let whole = "typedef struct Ids { s32 run; s32 finish; } Ids;\nextern Ids tab[];\nvoid g(Ids *);\n\
                     void f(u16 idx) {\n    g(&tab[idx]);\n}\n";
        assert!(run(whole).is_empty());
        let mixed = "typedef struct Row { f32 speed; s32 sfx; } Row;\nextern Row tab[];\nvoid g(s32);\n\
                     void f(u16 idx) {\n    g(tab[idx].sfx);\n}\n";
        assert!(run(mixed).is_empty());
    }
}
