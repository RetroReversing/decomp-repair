//! measured_slot_flip_copy.py: recover a measured slot flip followed by an indexed pointer copy.
//! `resolve` is the Python keyword-only callback (name -> address or None); here a closure. `None` for `resolve` answers `[]`.
//! Domain: a number Python's `int(..., 0)` rejects (a decimal with a leading zero) or above 2^100 makes `variants` answer
//! `None` (keep the Python), when it is reached.
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::measured_conditional_flag_owner::{joined, num, Row};
use super::pattern_repairs::{finditer, re, Edit};
use super::wave3_m_util::{count_sub, grp, span};
use super::{cs, escape};

type Text = Vec<char>;

const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows, *, resolve=None)`; `None`: see the domain note at the top.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[Row],
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    let target = joined(rows, 0);
    let candidate = joined(rows, 1);
    let target_re = re(&format!(
        r"lui \$a0, %hi\((?P<symbol>{IDENT})\)\naddiu \$a0, \$a0, %lo\((?P=symbol)\)\nlw \$v1, \(\$a0\)\naddiu \$v0, \$zero, 1\nsubu \$v0, \$v0, \$v1\nsw \$v0, \(\$a0\)\nlui \$v0, %hi\((?P=symbol)\)\nlw \$v0, %lo\((?P=symbol)\)\(\$v0\)\nsll \$v0, \$v0, 2\naddu \$v1, \$a0, \$v0\nlw \$v1, -(?P<src>{NUM})\(\$v1\)\naddiu \$a0, \$a0, -(?P<dest>{NUM})\naddu \$v0, \$v0, \$a0"
    ));
    let Some(evidence) = target_re.search(&target, 0) else { return none };
    if target_re.search(&candidate, 0).is_some() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let pattern = re(&format!(
        r"(?P<ptr>{IDENT})\s*=\s*\(char\s*\*\)\s*&\s*(?P<base>{IDENT})\s*\+\s*(?P<off>{NUM})\s*;\s*M2C_FIELD\(\s*&\s*(?P=base)\s*,\s*s32\s*\*\s*,\s*(?P=off)\s*\)\s*=\s*\(s32\)\s*\(\s*1\s*-\s*M2C_FIELD\(\s*&\s*(?P=base)\s*,\s*s32\s*\*\s*,\s*(?P=off)\s*\)\s*\)\s*;\s*(?P<index>{IDENT})\s*=\s*M2C_FIELD\(\s*&\s*(?P=base)\s*,\s*s32\s*\*\s*,\s*(?P=off)\s*\)\s*\*\s*4\s*;\s*(?P<addr>{IDENT})\s*=\s*\(char\s*\*\)\s*\(\s*(?P=index)\s*\+\s*\(\s*(?P=ptr)\s*-\s*(?P<dest>{NUM})\s*\)\s*\)\s*;\s*\*\s*\(s32\s*\*\)\s*\(\s*(?P=addr)\s*\)\s*=\s*M2C_FIELD\(\s*\(\s*(?P=ptr)\s*\+\s*(?P=index)\s*\)\s*,\s*s32\s*\*\s*,\s*-(?P<src>{NUM})\s*\)\s*;"
    ));
    let body = part.body().to_vec();
    let hits = finditer(&pattern, &body, 0, body.len());
    if hits.len() != 1 {
        return none;
    }
    let m = &hits[0];
    let g = |n: usize| grp(&body, m, n).unwrap().to_vec();
    let (ptr, base, off, index, addr, dest, src) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7));
    let (esym, esrc, edest) = (
        grp(&target, &evidence, 1).unwrap().to_vec(),
        grp(&target, &evidence, 2).unwrap().to_vec(),
        grp(&target, &evidence, 3).unwrap().to_vec(),
    );
    if num(&src)? != num(&esrc)? {
        return none;
    }
    if num(&dest)? != num(&edest)? {
        return none;
    }
    let (Some(b), Some(sy)) = (resolve(&base), resolve(&esym)) else { return none };
    if b + num(&off)? != sy {
        return none;
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re(&format!(r"\b{}\b", esc(&esym))).search(&both, 0).is_some() {
        return none;
    }
    let decl = re(&format!(r"\bvoid\s*\*\s*{}\s*;", esc(&ptr))).search(&body, 0);
    let Some(decl) = decl else { return none };
    if re(&format!(r"\bs32\s+{}\s*;", esc(&index))).search(&body, 0).is_none()
        || re(&format!(r"\bchar\s*\*\s*{}\s*;", esc(&addr))).search(&body, 0).is_none()
    {
        return none;
    }
    for (x, n) in [(&ptr, 4), (&index, 4), (&addr, 3)] {
        if re(&format!(r"\b{}\b", esc(x))).find_all(&body).len() != n {
            return none;
        }
    }
    let (ms, me) = span(m, 0);
    let old = &source[part.opening + 1 + ms..part.opening + 1 + me];
    let tmp = "__repair_slot_value";
    if count_sub(old, &cs("/*")) > 0 || count_sub(old, &cs("//")) > 0 || re(&format!(r"\b{tmp}\b")).search(&both, 0).is_some() {
        return none;
    }
    let (p, i, es, sr, de) = (string(&ptr), string(&index), string(&esym), string(&src), string(&dest));
    let replacement = cs(&format!(
        "{p} = (char *)&{es};\n    *(s32 *){p} = 1 - *(s32 *){p};\n    {i} = {es} * 4;\n    {tmp} = *(s32 *)(({p} - (-{i})) - {sr});\n    {p} -= {de};\n    *(s32 *)({p} + {i}) = {tmp};"
    ));
    let (start, _) = find(source, name)?;
    let (ds, de_) = span(&decl, 0);
    let o = part.opening + 1;
    let edits: Vec<Edit> = vec![
        (start, start, cs(&format!("extern s32 {es};\n"))),
        (o, o, cs(&format!("\n    s32 {tmp};"))),
        (o + ds, o + de_, cs(&format!("char *{p};"))),
        (o + ms, o + me, replacement),
    ];
    Some(vec![(cs("measured_slot_flip_copy"), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_slot_flip_copy.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4]).iter().map(|e| { let p = items(e); (text(p[0]), p[1].parse::<i128>().unwrap()) }).collect()
            });
            let f = |n: &[char]| table.as_ref().unwrap().iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, if table.is_some() { Some(&f) } else { None });
            let Some(r) = r else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
