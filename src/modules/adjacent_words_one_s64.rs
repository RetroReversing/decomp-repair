//! Rust-only repair: two word members stored from an `s64` result's halves are one `s64` member.
//!
//! The typedef, the local and each pair of stores change together. An N64 timer table on SN GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "adjacent_words_one_s64",
    families: &["adjacent_words_one_s64"],
    needs: &["source", "name"],
    order: 217,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "adjacent_words_one_s64";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let split = re_m(r"^([ \t]*)([A-Za-z_]\w*)\.t = ([^;\n]+);[ \t]*\n[ \t]*([A-Za-z_]\w*) = \2\.w\.hi;[ \t]*\n[ \t]*([A-Za-z_]\w*) = \2\.w\.lo;[ \t]*\n");
    let Some(s) = split.search(body, 0) else { return zero_pair(source, &part.clean, part.opening, end) };
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let group = |k: usize| text(s[2 * k].unwrap(), s[2 * k + 1].unwrap());
    let (indent, whole, value, high, low) = (group(1), group(2), group(3), group(4), group(5));
    let pairs = re_m(&format!(r"^([ \t]*)([^\n=]+?(?:\.|->))([A-Za-z_]\w*) = {high};([ \t]*)\n[ \t]*\2([A-Za-z_]\w*) = {low};"));
    let stores = pairs.find_all(body);
    let Some(first) = stores.first() else { return vec![] };
    let member = |m: &[Option<usize>], k: usize| text(m[2 * k].unwrap(), m[2 * k + 1].unwrap());
    let (upper, lower) = (member(first, 3), member(first, 5));
    // every pair rewritten takes the first pair's member, so they must all write that one
    if stores.iter().any(|m| member(m, 3) != upper || member(m, 5) != lower) {
        return vec![];
    }
    let mut edits: Vec<(usize, usize, String)> = stores
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), format!("{}{}{upper} = {whole};", member(m, 1), member(m, 2))))
        .collect();
    edits.push((s[0].unwrap(), s[1].unwrap(), format!("{indent}{whole} = {value};\n")));
    for local in [&high, &low] {
        let declaration = re_m(&format!(r"^[ \t]*s32 {local};[ \t]*\n"));
        edits.extend(declaration.search(body, 0).map(|d| (d[0].unwrap(), d[1].unwrap(), String::new())));
    }
    let Some(own) = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*) {whole};")).search(body, 0) else { return vec![] };
    let union = text(own[2].unwrap(), own[3].unwrap());
    edits.push((own[2].unwrap(), own[3].unwrap(), "s64".to_string()));
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut child = source.to_vec();
    for (a, b, new) in edits {
        child.splice(part.opening + a..part.opening + b, new.chars());
    }
    // the union's typedef goes, the record's two words become one
    let head: Text = part.clean[..part.opening].to_vec();
    let record = re_m(&format!(r"^([ \t]+)s32 {upper};[ \t]*\n[ \t]+s32 {lower};[ \t]*\n"));
    let typedef = re_m(&format!(r"^typedef union \{{[^}}]*\{{[^}}]*\}}[^}}]*\}} {union};[ \t]*\n\n?"));
    let mut above: Vec<(usize, usize, String)> = vec![];
    if let Some(r) = record.search(&head, 0) {
        let lead: String = head[r[2].unwrap()..r[3].unwrap()].iter().collect();
        above.push((r[0].unwrap(), r[1].unwrap(), format!("{lead}s64 {upper};\n")));
    } else {
        return vec![];
    }
    above.extend(typedef.search(&head, 0).map(|t| (t[0].unwrap(), t[1].unwrap(), String::new())));
    above.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (a, b, new) in above {
        child.splice(a..b, new.chars());
    }
    vec![(cs(FAMILY), child)]
}

/// Two `s32` locals set to zero and stored to two globals four bytes apart, the first eight-byte aligned by its name:
/// one `s64` zero, which `-mgp32` keeps in an even-odd register pair (N64, KMC GCC 2.7.2).
fn zero_pair(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(Text, Text)> {
    let body = &clean[opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let zeros = re_m(r"^([ \t]*)([A-Za-z_]\w*) = 0;[ \t]*\n");
    let lines = zeros.find_all(body);
    // the two of consecutive lines that reach the pair of stores: each neighbouring pair is tried
    lines
        .windows(2)
        .filter(|w| w[0][1] == w[1][0])
        .find_map(|w| {
            let name = |m: &[Option<usize>], k: usize| text(m[2 * k].unwrap(), m[2 * k + 1].unwrap());
            paired(source, body, opening, (w[0][0].unwrap(), w[1][1].unwrap()), &name(&w[0], 1), &name(&w[0], 2), &name(&w[1], 2))
        })
        .into_iter()
        .collect()
}

fn paired(source: &[char], body: &[char], opening: usize, zeros: (usize, usize), indent: &str, first: &str, second: &str) -> Option<(Text, Text)> {
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let store = |local: &str, above: &str| {
        re_m(&format!(r"\*\(s32 \*\)\(\(s8 \*\)(?&)D_([0-9A-Fa-f]{{8}}){above} = {local};"))
    };
    let one = store(first, r" \+ ([A-Za-z_]\w*)\)");
    let two = store(second, r" \+ ([A-Za-z_]\w*)\)");
    let (a, b) = (one.find_all(body), two.find_all(body));
    let ([a], [b]) = (a.as_slice(), b.as_slice()) else { return None };
    let part = |m: &[Option<usize>], k: usize| text(m[2 * k].unwrap(), m[2 * k + 1].unwrap());
    // the two stores become one, so nothing may run between them
    let (early, late) = if a[0] < b[0] { (a, b) } else { (b, a) };
    if !text(early[1].unwrap(), late[0].unwrap()).trim().is_empty() {
        return None;
    }
    let (Ok(low), Ok(high)) = (u64::from_str_radix(&part(a, 1), 16), u64::from_str_radix(&part(b, 1), 16)) else { return None };
    if low % 8 != 0 || high != low + 4 || part(a, 2) != part(b, 2) || first == second {
        return None;
    }
    // nothing else reads or writes the two locals
    for local in [first, second] {
        if re_m(&format!(r"\b{local}\b")).find_all(body).len() != 3 {
            return None;
        }
    }
    let declared = |local: &str| re_m(&format!(r"^([ \t]*)s32 {local};[ \t]*\n")).search(body, 0);
    let (Some(da), Some(db)) = (declared(first), declared(second)) else { return None };
    let mut edits = vec![
        (da[0].unwrap(), da[1].unwrap(), format!("{}s64 {first};\n", text(da[2].unwrap(), da[3].unwrap()))),
        (db[0].unwrap(), db[1].unwrap(), String::new()),
        (zeros.0, zeros.1, format!("{indent}{first} = 0;\n")),
        (a[0].unwrap(), a[1].unwrap(), format!("*(s64 *)((s8 *)&D_{} + {}) = {first};", part(a, 1), part(a, 2))),
    ];
    // the second store goes with its line
    let (mut from, mut to) = (b[0].unwrap(), b[1].unwrap());
    while from > 0 && matches!(body[from - 1], ' ' | '\t') {
        from -= 1;
    }
    if from == 0 || body[from - 1] != '\n' || body.get(to) != Some(&'\n') {
        return None;
    }
    to += 1;
    edits.push((from, to, String::new()));
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut child = source.to_vec();
    for (a, b, new) in edits {
        child.splice(opening + a..opening + b, new.chars());
    }
    Some((cs(FAMILY), child))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adjacent_words_one_s64.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_halves_join() {
        let src = "typedef struct {\n    s32 t0;\n    s32 t1;\n} R;\ntypedef union {\n    s64 t;\n    struct {\n        s32 hi;\n        s32 lo;\n    } w;\n} T;\nvoid f(void) {\n    T t;\n    s32 hi;\n    s32 lo;\n\n    t.t = g();\n    hi = t.w.hi;\n    lo = t.w.lo;\n    D[i].t0 = hi;\n    D[i].t1 = lo;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "typedef struct {\n    s64 t0;\n} R;\nvoid f(void) {\n    s64 t;\n\n    t = g();\n    D[i].t0 = t;\n}\n");
    }

    #[test]
    fn pairs_of_other_members_stay() {
        let src = "typedef struct {\n    s32 t0;\n    s32 t1;\n} R;\ntypedef union {\n    s64 t;\n    struct {\n        s32 hi;\n        s32 lo;\n    } w;\n} T;\nvoid f(void) {\n    T t;\n    s32 hi;\n    s32 lo;\n\n    t.t = g();\n    hi = t.w.hi;\n    lo = t.w.lo;\n    D[i].t0 = hi;\n    D[i].t1 = lo;\n    E->u0 = hi;\n    E->u1 = lo;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn two_zero_words_of_adjacent_globals_are_one_doubleword() {
        let src = "void f(void) {\n    s32 off;\n    s32 a;\n    s32 b;\n\n    off = 0;\n    a = 0;\n    b = 0;\n    do {\n        *(s32 *)((s8 *)&D_80158BF8 + off) = a;\n        *(s32 *)((s8 *)&D_80158BFC + off) = b;\n        off += 0x30;\n    } while (off < 0x90);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n    s32 off;\n    s64 a;\n\n    off = 0;\n    a = 0;\n    do {\n        *(s64 *)((s8 *)&D_80158BF8 + off) = a;\n        off += 0x30;\n    } while (off < 0x90);\n}\n");
        assert!(variants(&cs(&src.replace("80158BF8", "80158BF4").replace("80158BFC", "80158BF8")), &cs("f")).is_empty());
        // The second word is stored after a call, which may read it.
        assert!(variants(&cs(&src.replace("        *(s32 *)((s8 *)&D_80158BFC", "        g();\n        *(s32 *)((s8 *)&D_80158BFC")), &cs("f")).is_empty());
    }
}
