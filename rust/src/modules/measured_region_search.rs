//! measured_region_search.py: restore a measured region search's ordered bounds checks. `None` (Python raises): a numeric
//! offset `int(k, 0)` rejects (a decimal with a leading zero) or one beyond 128 bits.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::{grp, int0};
use super::{cs, escape, rx};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";
const FAMILY: &str = "measured_region_search";

/// `field(obj, kind, off)`.
fn field(obj: &str, kind: &str, off: &str) -> String {
    format!(r"M2C_FIELD\s*\(\s*{obj}\s*,\s*{kind}\s*\*\s*,\s*{off}\s*\)")
}

/// `' '.join(text.split())`.
fn collapse(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() { out.push(' '); }
        out.extend_from_slice(w);
    }
    out
}

/// `variants(source, name, header, rows)`; `rows` are `(_, left, _)` triples, only `left` is read.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Text]) -> Option<Vec<(Text, Text)>> {
    let mut target: Text = vec![];
    for (k, left) in rows.iter().filter(|l| !l.is_empty()).enumerate() {
        if k > 0 { target.push('\n'); }
        target.extend(collapse(left));
    }
    if re(r"lw \$a3, \(\$a1\)\nlw \$v0, (?:0x[0-9a-f]+|[0-9]+)\(\$a2\)\nslt \$v0, \$a3, \$v0").search(&target, 0).is_none() { return Some(vec![]); }
    if re(r"lw \$v0, (?:0x[0-9a-f]+|[0-9]+)\(\$a2\)\nlw \$v1, 8\(\$a1\)\nslt \$v0, \$v1, \$v0").search(&target, 0).is_none() { return Some(vec![]); }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let pattern = format!(
        concat!(
            r"\s*s32\s+(?P<x>{i})\s*;\s*s32\s+(?P<y>{i})\s*;\s*",
            r"void\s*\*\s*(?P<cursor>{i})\s*;\s*void\s*\*\s*(?P<result>{i})\s*;\s*",
            r"(?P=cursor)\s*=\s*(?P<head>{i})\s*;\s*(?P=x)\s*=\s*",
            r"{f1}\s*;\s*",
            r"(?P<label>{i})\s*:\s*if\s*\(\s*\(\s*(?P=x)\s*<\s*",
            r"{f2}\s*\)\s*\|\|\s*\(\s*",
            r"{f3}\s*<\s*(?P=x)\s*\)\s*\|\|\s*\(\s*",
            r"(?P=y)\s*=\s*{f4}\s*,\s*\(\s*\(\s*(?P=y)\s*<\s*",
            r"{f5}\s*\)\s*!=\s*0\s*\)\s*\)\s*\|\|\s*",
            r"\(\s*(?P=result)\s*=\s*(?P=cursor)\s*,\s*\(\s*\(\s*",
            r"{f6}\s*<\s*(?P=y)\s*\)\s*!=\s*0\s*\)\s*\)\s*\)\s*\{{\s*",
            r"(?P=cursor)\s*=\s*{f7}\s*;\s*",
            r"(?P=result)\s*=\s*NULL\s*;\s*if\s*\(\s*\(\s*\(\s*s32\s*\)\s*(?P=cursor)\s*!=\s*",
            r"\(\s*s32\s*\)\s*(?P=head)\s*\)\s*&\s*\(\s*(?P=cursor)\s*!=\s*NULL\s*\)\s*\)\s*\{{\s*",
            r"goto\s+(?P=label)\s*;\s*\}}\s*\}}\s*return\s+(?P=result)\s*;\s*"
        ),
        i = IDENT,
        f1 = field(&format!("(?P<point>{IDENT})"), "s32", "0"),
        f2 = field("(?P=cursor)", "s32", &format!("(?P<xmin>{NUM})")),
        f3 = field("(?P=cursor)", "s32", &format!("(?P<xmax>{NUM})")),
        f4 = field("(?P=point)", "s32", "8"),
        f5 = field("(?P=cursor)", "s32", &format!("(?P<ymin>{NUM})")),
        f6 = field("(?P=cursor)", "s32", &format!("(?P<ymax>{NUM})")),
        f7 = field("(?P=cursor)", r"void\s*\*", &format!("(?P<next>{NUM})")),
    );
    let original = slice(source, part.opening + 1, part.end - 1);
    if original.windows(2).any(|w| w == ['/', '*'] || w == ['/', '/']) || original.contains(&'#') { return Some(vec![]); }
    let full = rx(&[&cs("(?:"), &cs(&pattern), &cs(r")\Z")], 0);
    let body = part.body();
    let Some(m) = full.match_at(body, 0) else { return Some(vec![]) };
    let g = |k: &str| grp(body, &m, full.names[k]).unwrap().to_vec();
    let six: Vec<Text> = ["x", "y", "cursor", "result", "head", "point"].iter().map(|k| g(k)).collect();
    if six.iter().collect::<BTreeSet<_>>().len() != 6 { return Some(vec![]); }
    let head = g("head");
    let point = g("point");
    let sig = format!(
        r"\b{}\s*\(\s*void\s*\*\s*{}\s*,\s*void\s*\*\s*{}\s*\)\s*$",
        escape(name).iter().collect::<String>(),
        head.iter().collect::<String>(),
        point.iter().collect::<String>()
    );
    if re(&sig).search(slice(&part.clean, 0, part.opening), 0).is_none() { return Some(vec![]); }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let mut macros: BTreeSet<Text> = BTreeSet::new();
    for d in finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")), &both, 0, both.len()) {
        macros.insert(grp(&both, &d, 1).unwrap().to_vec());
    }
    if six.iter().any(|n| macros.contains(n)) { return Some(vec![]); }
    let mut ctx = part.clean.clone();
    ctx.push('\n');
    ctx.extend_from_slice(header);
    if re(r"\b__repair_y_min\b").search(&ctx, 0).is_some() { return Some(vec![]); }
    let mut offsets = vec![];
    for k in ["xmin", "xmax", "ymin", "ymax", "next"] {
        offsets.push(int0(&g(k)).ok()??);
    }
    for off in offsets {
        if re(&format!(r"\b(?:lw) \$\w+, (?:0x{off:x}|{off})\(\$a2\)")).search(&target, 0).is_none() { return Some(vec![]); }
    }
    let mut t = String::from("\n    s32 @x@, @y@, __repair_y_min;\n    void *@cursor@;\n    @cursor@ = @head@;\n    @x@ = M2C_FIELD(@point@, s32 *, 0);\n    do {\n        if (@x@ >= M2C_FIELD(@cursor@, s32 *, @xmin@) &&\n            M2C_FIELD(@cursor@, s32 *, @xmax@) >= @x@) {\n            __repair_y_min = M2C_FIELD(@cursor@, s32 *, @ymin@);\n            @y@ = M2C_FIELD(@point@, s32 *, 8);\n            if (@y@ >= __repair_y_min && M2C_FIELD(@cursor@, s32 *, @ymax@) >= @y@)\n                return @cursor@;\n        }\n        @cursor@ = M2C_FIELD(@cursor@, void **, @next@);\n    } while (@cursor@ != @head@ && @cursor@ != NULL);\n    return NULL;\n");
    for k in ["x", "y", "cursor", "head", "point", "xmin", "xmax", "ymin", "ymax", "next"] {
        t = t.replace(&format!("@{k}@"), &g(k).iter().collect::<String>());
    }
    Some(vec![(cs(FAMILY), edit(source, &[(part.opening + 1, part.end - 1, cs(&t))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_region_search.variants" => {
            let rows: Vec<Text> = items(a[3]).iter().map(|r| text(items(r)[1])).collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
