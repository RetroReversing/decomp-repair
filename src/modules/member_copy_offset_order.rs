//! Rust-only repair: a block of member copies in destination-offset order, in-place updates after what they read.
//!
//! m2c writes them as the scheduler left them. An N64 record setup on KMC GCC 2.7.2: 405 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "member_copy_offset_order",
    families: &["member_copy_offset_order"],
    needs: &["source", "name"],
    order: 212,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "member_copy_offset_order";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    // `lhs->mXXX = rhs;` whose right side may name the member again
    let store = re(r"\A[ \t]*([^=;]*?(?:->|\.)\s*m([0-9A-F]+)\s*\)?) = ([^;]*);[ \t]*\Z");
    let address = re(r"\A[ \t]*([A-Za-z_]\w*) = [A-Za-z_]\w* \+ (?:0x[0-9A-Fa-f]+|\d+)\s*;[ \t]*\Z");
    // (start, end) of each line, then runs of stores and address temporaries
    let mut runs: Vec<Vec<(usize, usize, Option<(u64, bool)>)>> = vec![vec![]];
    let mut from = 0;
    for (i, &c) in body.iter().enumerate() {
        if c != '\n' {
            continue;
        }
        let line: Text = body[from..i].to_vec();
        if let Some(m) = store.match_at(&line, 0) {
            let part_of = |k: usize| line[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
            let member = part_of(2);
            let again = !re(&format!(r"(?:->|\.)\s*m{member}(?![0-9A-F])")).find_all(&cs(&part_of(3))).is_empty();
            let offset = u64::from_str_radix(&member, 16).unwrap_or(0);
            runs.last_mut().unwrap().push((from, i + 1, Some((offset, again))));
        } else if address.match_at(&line, 0).is_some() {
            runs.last_mut().unwrap().push((from, i + 1, None));
        } else {
            runs.push(vec![]);
        }
        from = i + 1;
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for run in runs.iter().filter(|r| r.iter().filter(|l| l.2.is_some()).count() >= 4).take(4) {
        let mut copies: Vec<_> = run.iter().filter(|l| l.2.is_some_and(|s| !s.1)).collect();
        copies.sort_by_key(|l| l.2.map(|s| s.0));
        let updates: Vec<_> = run.iter().filter(|l| l.2.is_some_and(|s| s.1)).collect();
        let targets: Vec<u64> = updates.iter().filter_map(|l| l.2.map(|s| s.0)).collect();
        let after = copies.iter().rposition(|l| l.2.is_some_and(|s| targets.contains(&s.0))).map_or(copies.len(), |p| p + 1);
        let mut order: Vec<&(usize, usize, Option<(u64, bool)>)> = copies.clone();
        order.splice(after..after, updates.iter().copied());
        order.extend(run.iter().filter(|l| l.2.is_none()));
        let written: Text = order.iter().flat_map(|l| source[part.opening + l.0..part.opening + l.1].to_vec()).collect();
        let mut child = source.to_vec();
        child.splice(part.opening + run[0].0..part.opening + run[run.len() - 1].1, written);
        if child != source {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_copy_offset_order.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_go_by_offset_then_the_update() {
        let src = "void f(void) {\n    p->m8 = p->m20;\n    p->m4 = p->m24;\n    p->m10 = p->m28;\n    p->mC = p->m2C;\n    p->m8 = p->m8 * s;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n    p->m4 = p->m24;\n    p->m8 = p->m20;\n    p->m8 = p->m8 * s;\n    p->mC = p->m2C;\n    p->m10 = p->m28;\n}\n");
    }
}
