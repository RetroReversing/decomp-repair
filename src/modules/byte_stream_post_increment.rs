//! Rust-only repair: m2c's fixed offsets and scattered `+ 1` steps of a byte pointer written `*p++`, returning it.
//!
//! IDO -O1 keeps each step the source wrote. Two N64 save-record packers, a reader and a writer.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_stream_post_increment",
    families: &["byte_stream_post_increment"],
    needs: &["source", "name"],
    order: 219,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_stream_post_increment";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let clean = &part.clean;
    let body = &clean[part.opening..end];
    let signature = re_m(&format!(r"^s32 ({})\(u8 \*([A-Za-z_]\w*)\) \{{", name.iter().collect::<String>()));
    let Some(header) = signature.search(clean, 0) else { return vec![] };
    let pointer: String = clean[header[4].unwrap()..header[5].unwrap()].iter().collect();
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    // (start, end, edit): the offset the pointer has reached, its aliases, then each access
    enum Site {
        Step,
        Alias(String, u64),
        Access(String, u64),
        Return(String, u64),
        Drop,
    }
    let mut sites: Vec<(usize, usize, Site)> = vec![];
    let ones = |s: &str| s.matches('1').count() as u64;
    for m in re_m(&format!(r"^[ \t]*{pointer} \+= 1;[ \t]*\n")).find_all(body) {
        sites.push((m[0].unwrap(), m[1].unwrap(), Site::Step));
    }
    for m in re_m(&format!(r"^[ \t]*([A-Za-z_]\w*) = {pointer}((?: \+ 1)+);[ \t]*\n")).find_all(body) {
        sites.push((m[0].unwrap(), m[1].unwrap(), Site::Alias(text(m[2].unwrap(), m[3].unwrap()), ones(&text(m[4].unwrap(), m[5].unwrap())))));
    }
    for m in re(r"M2C_FIELD\(([A-Za-z_]\w*), [us]8 \*, (-?\d+)\)").find_all(body) {
        let Ok(k) = text(m[4].unwrap(), m[5].unwrap()).parse::<i64>() else { return vec![] };
        sites.push((m[0].unwrap(), m[1].unwrap(), Site::Access(text(m[2].unwrap(), m[3].unwrap()), k as u64)));
    }
    for m in re(r"return \(s32\) \(?([A-Za-z_]\w*)((?: \+ 1)*)\)?;").find_all(body) {
        sites.push((m[0].unwrap(), m[1].unwrap(), Site::Return(text(m[2].unwrap(), m[3].unwrap()), ones(&text(m[4].unwrap(), m[5].unwrap())))));
    }
    for m in re_m(r"^fence\d+:;[ \t]*\n").find_all(body) {
        sites.push((m[0].unwrap(), m[1].unwrap(), Site::Drop));
    }
    sites.sort_by_key(|s| s.0);
    let mut current = 0u64;
    let mut held: Vec<(String, u64)> = vec![];
    let mut accesses: Vec<(usize, usize, u64)> = vec![];
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut finish: Option<(usize, usize, u64)> = None;
    for (a, b, site) in &sites {
        let base = |x: &str, held: &[(String, u64)]| if x == pointer { Some(current) } else { held.iter().find(|h| h.0 == x).map(|h| h.1) };
        match site {
            Site::Step => {
                current += 1;
                edits.push((*a, *b, String::new()));
            }
            Site::Drop => edits.push((*a, *b, String::new())),
            Site::Alias(local, ahead) => {
                held.push((local.clone(), current + ahead));
                edits.push((*a, *b, String::new()));
                let declaration = re_m(&format!(r"^[ \t]*u8 \*{local};[ \t]*\n"));
                edits.extend(declaration.search(body, 0).map(|d| (d[0].unwrap(), d[1].unwrap(), String::new())));
            }
            Site::Access(x, k) => {
                let Some(from) = base(x, &held) else { return vec![] };
                accesses.push((*a, *b, from.wrapping_add(*k)));
            }
            Site::Return(x, ahead) => {
                let Some(from) = base(x, &held) else { return vec![] };
                finish = Some((*a, *b, from + ahead));
            }
        }
    }
    let Some((a, b, stop)) = finish else { return vec![] };
    let in_order = accesses.first().is_some_and(|f| f.2 == 0) && accesses.windows(2).all(|w| w[1].2 == w[0].2 || w[1].2 == w[0].2 + 1);
    if !in_order || accesses.last().is_none_or(|l| stop != l.2 + 1) {
        return vec![];
    }
    edits.push((a, b, format!("return {pointer};")));
    let mut out: Vec<(Text, Text)> = vec![];
    // the last byte read with the step on it, or as its own statement
    for apart in [false, true] {
        let mut all = edits.clone();
        for (i, access) in accesses.iter().enumerate() {
            let last = accesses.get(i + 1).is_none_or(|n| n.2 != access.2);
            let step = last && !(apart && i + 1 == accesses.len());
            all.push((access.0, access.1, if step { format!("*{pointer}++") } else { format!("*{pointer}") }));
        }
        if apart {
            all.push((a, a, format!("{pointer}++;\n    ")));
        }
        all.sort_by_key(|e| std::cmp::Reverse((e.0, e.1)));
        let mut child = source.to_vec();
        for (from, to, new) in all {
            child.splice(part.opening + from..part.opening + to, new.chars());
        }
        child.splice(header[0].unwrap()..header[0].unwrap() + 4, "u8 *".chars());
        out.push((cs(FAMILY), child.clone()));
        // the casts and products m2c adds around a byte
        let mut plain: String = child.iter().collect();
        plain = plain.replace(&format!("(s32) *{pointer}"), &format!("*{pointer}")).replace("(s16) *", "*").replace(" * 0x10) + (", " << 4) + (");
        if plain.chars().collect::<Text>() != child {
            out.push((cs(FAMILY), plain.chars().collect()));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_stream_post_increment.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offsets_become_steps() {
        let src = "s32 f(u8 *a) {\n    A = M2C_FIELD(a, u8 *, 0);\n    B = M2C_FIELD(a, u8 *, 1) >> 4;\n    a += 1;\n    C = M2C_FIELD(a, u8 *, 0) & 1;\n    return (s32) (a + 1);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "u8 *f(u8 *a) {\n    A = *a++;\n    B = *a >> 4;\n    C = *a++ & 1;\n    return a;\n}\n");
    }
}
