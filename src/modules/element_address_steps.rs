//! `e = &table[i];` with the multiplication by the element's size written out in locals of its own, the way the compiler expands it:
//! `index_ = i; offset_ = index_ << 2; offset_ += index_; offset_ <<= 2; e = (T *) (offset_ + (u32) table);` for a size of 20.
//!
//! Why (GCC 2.9 for Thumb): the compiler makes the index and the partial products temporaries of one block. local-alloc hands those
//! out first, so they take r0 and the pointer that follows is tied to them. In locals that a second address uses again they belong
//! to global-alloc, are placed after the block's own values, and the pointer gets the register the target has. All the addresses
//! of a function share the two locals, or each alone; a function's own static helpers are read too.
//!
//! No JSON rule: the steps come from the size of the record the table is made of, which is added up from its typedef.
use super::indexed_record_support::Records;
use super::integer_repair_support::{edit, view, IDENT};
use super::never_true_arm::owners;
use super::pattern_repairs::{close, finditer, re, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "element_address_steps";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "element_address_steps",
    families: &["element_address_steps"],
    needs: &["source", "name", "header"],
    order: 190,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// The statements that make `index * size` in `offset`; `None` for a size that takes more than one sum.
fn steps(size: i128, index: &str, offset: &str) -> Option<String> {
    let low = size.trailing_zeros();
    let odd = size >> low;
    let last = if low > 0 { format!(" {offset} <<= {low};") } else { String::new() };
    if odd == 1 {
        return (low > 0).then(|| format!("{offset} = {index} << {low};"));
    }
    let (near, sign) = if (odd - 1).count_ones() == 1 { (odd - 1, '+') } else if (odd + 1).count_ones() == 1 { (odd + 1, '-') } else { return None };
    Some(format!("{offset} = {index} << {}; {offset} {sign}= {index};{last}", near.trailing_zeros()))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<Text> = vec![];
    let whole = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*(?:\(\s*{IDENT}\s*\*\s*\)\s*)?&\s*({IDENT})\s*(\[)"));
    for owner in owners(source, name) {
        let Some(part) = view(source, &owner) else { continue };
        let Ok(records) = Records::new(source, &owner, header) else { continue };
        let clean = &part.clean;
        let text = |a: usize, b: usize| clean[a..b].iter().collect::<String>();
        let free = |stem: &str| -> String {
            (0..).map(|n| if n == 0 { format!("{stem}_") } else { format!("{stem}{n}_") }).find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none()).unwrap()
        };
        let (index, offset) = (free("index"), free("offset"));
        let mut sites: Vec<Edit> = vec![];
        for m in finditer(&whole, clean, part.opening, part.end) {
            let (to, table, open) = (text(m[2].unwrap(), m[3].unwrap()), text(m[4].unwrap(), m[5].unwrap()), m[6].unwrap());
            let Some(end) = close(clean, open, '[', ']') else { continue };
            let Some(stop) = re(r"\s*;").match_at(clean, end) else { continue };
            // a plain table of records, not a pointer to them
            let word: String = escape(&cs(&table)).iter().collect();
            let Some(kind) = re(&format!(r"\bextern\s+(?:const\s+)?({IDENT})\s+{word}\s*\[[^\]]*\]\s*;")).search(clean, 0) else { continue };
            let kind = text(kind[2].unwrap(), kind[3].unwrap());
            let i = text(open + 1, end - 1);
            if re(r"\+\+|--|=|\(\s*\)|\w\s*\(").search(&cs(&i), 0).is_some() || re(&format!(r"(?<![\w.>])(?:{IDENT}\s*\**\s*)?\b{word}\s*[=;,]")).search(&clean[part.opening..part.end], 0).is_some() {
                continue;
            }
            let Some(made) = records.size(&kind).and_then(|s| steps(s.0, &index, &offset)) else { continue };
            let from = (m[0].unwrap()..open).find(|&k| !crate::scan::py_isspace(clean[k])).unwrap();
            sites.push((from, stop[1].unwrap(), cs(&format!("{index} = {}; {made} {to} = ({kind} *) ({offset} + (u32) {table});", i.trim()))));
        }
        let declared: Edit = (part.opening + 1, part.opening + 1, cs(&format!(" u32 {index}; u32 {offset};")));
        let mut sets: Vec<Vec<Edit>> = vec![sites.clone()];
        if sites.len() > 1 {
            sets.extend(sites.iter().map(|s| vec![s.clone()]));
        }
        for set in sets.into_iter().filter(|s| !s.is_empty()) {
            out.push(edit(source, &std::iter::once(declared.clone()).chain(set).collect::<Vec<_>>()));
        }
    }
    out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_address_steps.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    const TABLE: &str = "typedef unsigned char u8;\ntypedef unsigned short u16;\ntypedef unsigned int u32;\ntypedef struct { u8 pad0[8]; u16 *h; u8 padC[8]; } E;\nextern E T[];\nextern u8 N;\n";

    #[test]
    fn the_multiplication_is_written_out_in_two_shared_locals() {
        let out = all(&format!("{TABLE}void f(void) {{\n    E *e;\n    e = &T[N];\n    g(e);\n    e = &T[N + 1];\n    g(e);\n}}\n"));
        assert_eq!(out.len(), 3);
        let one = "index_ = N; offset_ = index_ << 2; offset_ += index_; offset_ <<= 2; e = (E *) (offset_ + (u32) T);";
        assert!(out[0].contains("{ u32 index_; u32 offset_;") && out[0].contains(one) && out[0].contains("index_ = N + 1; offset_"), "{}", out[0]);
        assert!(out[1].contains(one) && out[1].contains("e = &T[N + 1];"), "{}", out[1]);
    }

    #[test]
    fn a_static_helper_of_the_function_is_read_too() {
        let out = all(&format!("{TABLE}static inline void put(u8 n) {{\n    E *e;\n    e = &T[n];\n    e->h = 0;\n}}\nvoid f(void) {{\n    put(1);\n}}\n"));
        assert!(out[0].contains("put(u8 n) { u32 index_;"), "{out:?}");
    }

    #[test]
    fn sizes_and_sources_it_does_not_know_stay() {
        assert_eq!(steps(28, "i", "o").as_deref(), Some("o = i << 3; o -= i; o <<= 2;"));
        assert_eq!(steps(16, "i", "o").as_deref(), Some("o = i << 4;"));
        assert_eq!(steps(44, "i", "o"), None);
        assert!(all("extern X T[];\nvoid f(X *e) {\n    e = &T[1];\n    g(e);\n}\n").is_empty(), "no size");
        assert!(all(&format!("{TABLE}void f(E *e) {{\n    e = &T[g()];\n    h(e);\n}}\n")).is_empty(), "a call in the index");
        assert!(all("typedef struct { u8 a[20]; } E;\nextern E *T;\nvoid f(E *e) {\n    e = &T[1];\n    g(e);\n}\n").is_empty(), "a pointer");
    }
}
