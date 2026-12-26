//! one_member_record_plain: a pointer to a record of one member, as the plain pointer it is.
//!
//! ```text
//! typedef struct { s32 unk0; } Rec_arg3;
//! s32 f(Rec_arg3 *arg3) {            s32 f(s32 *arg3) {
//!     arg3->unk0 = n + 1;      ->        *arg3 = n + 1;
//!     p = gHead;                         p = gHead;
//! ```
//!
//! A typing pass gives every pointer a record, an output parameter too. GCC takes a store to a record's member at an unknown address to
//! leave plain globals as they are, and keeps them in registers over it; a store through `s32 *` may change them, and the target loads
//! them again. The pointer is only ever read through `->`, its type names one member at offset 0 of a plain type.
//!
//! Why no rule: the record's text, the parameter's and every use have to agree, and a rule's site sees one of them.
use super::c_tree::{each_expr, map_body, map_kids, un, Ty, E};
use super::draft_tree::{load_plain, render, Draft};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "one_member_record_plain";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The type of the one member of the record `t` points to, and the member's name.
fn one_member(d: &Draft, t: &Ty) -> Option<(Ty, String)> {
    if t.ptr != 1 || !t.dims.is_empty() || t.func.is_some() || t.quals.contains("volatile") {
        return None;
    }
    let unit = &d.cx.unit;
    let mut base = t.base.clone();
    for _ in 0..4 {
        match unit.typedefs.get(&base) {
            Some(to) if to.ptr == 0 && to.dims.is_empty() && to.base != base => base = to.base.clone(),
            _ => break,
        }
    }
    let record = unit.records.get(&base).or_else(|| unit.records.get(base.trim_start_matches("struct ")))?;
    let [m] = &record.members[..] else { return None };
    let plain = m.at == 0 && m.ty.dims.is_empty() && m.ty.func.is_none() && unit.size(&m.ty) == Some(record.size) && !m.name.is_empty();
    (plain && !unit.records.contains_key(&m.ty.base)).then(|| (m.ty.clone(), m.name.clone()))
}

/// Writes every such pointer of the function plain; how many there were.
pub fn plain(d: &mut Draft) -> usize {
    let mut done = 0;
    for name in d.cx.vars.keys().cloned().collect::<Vec<_>>() {
        let Some((ty, member)) = one_member(d, &d.cx.vars[&name]) else { continue };
        let (mut all, mut through) = (0, 0);
        each_expr(&d.body, &mut |e| match e {
            E::Id(n) => all += (*n == name) as usize,
            E::Mem(p, m, true) => through += (matches!(&**p, E::Id(n) if *n == name) && *m == member) as usize,
            _ => {}
        });
        // a local's own address comes from somewhere: only a parameter has no other mention
        if all == 0 || all != through || !d.func.params.iter().any(|p| p.name == name) {
            continue;
        }
        fn put(e: E, name: &str) -> E {
            match map_kids(e, &mut |x| put(x, name)) {
                E::Mem(p, _, true) if matches!(&*p, E::Id(n) if n == name) => un("*", *p),
                e => e,
            }
        }
        map_body(&mut d.body, &mut |e| put(e, &name));
        let to = ty.pointer();
        d.func.params.iter_mut().filter(|p| p.name == name).for_each(|p| p.ty = to.clone());
        d.cx.vars.insert(name, to);
        done += 1;
    }
    done
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some(mut d) = load_plain(source, header, &name) else { return vec![] };
    if plain(&mut d) == 0 {
        return vec![];
    }
    vec![(cs(FAMILY), render(source, &d))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "one_member_record_plain.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: &str = "typedef struct { s32 unk0; } Rec_out;\ntypedef struct { s32 unk0; s32 unk4; } Rec_two;\nextern s32 gCount;\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn an_output_parameter_is_a_plain_pointer() {
        let out = all(&format!("{TOP}s32 f(Rec_out *out, Rec_two *two) {{\n    out->unk0 = gCount + two->unk0;\n    if (out->unk0 > 4) {{\n        out->unk0 = 0;\n    }}\n    return gCount;\n}}\n"));
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("s32 f(s32 *out, Rec_two *two)") && out[0].contains("*out = gCount + two->unk0;") && out[0].contains("if (*out > 4)"), "{}", out[0]);
    }

    #[test]
    fn a_pointer_that_is_passed_on_or_indexed_stays() {
        assert!(all(&format!("{TOP}void f(Rec_out *out) {{\n    out->unk0 = 1;\n    g(out);\n}}\n")).is_empty());
        assert!(all(&format!("{TOP}void f(Rec_out *out, s32 i) {{\n    out[i].unk0 = 1;\n}}\n")).is_empty());
        assert!(all(&format!("{TOP}void f(Rec_two *out) {{\n    out->unk0 = 1;\n}}\n")).is_empty());
    }
}
