//! fixed_blend_staging.py: stage the two products and rounded result of a three-component integer blend.
//! Complete for every argument; `rows` is the list of `(_, left, _)` triples (each `left` may be `None`).
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "fixed_blend_staging";

fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}

fn findall1(pattern: &crate::pyre::Regex, t: &[char]) -> Vec<Text> {
    finditer(pattern, t, 0, t.len()).iter().map(|m| grp(t, m, 1).unwrap().to_vec()).collect()
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[Option<Text>], header: &[char]) -> Vec<(String, Text)> {
    let _ = find;
    let Some(part) = view(source, name) else { return vec![] };
    let target: Vec<&Text> = rows.iter().flatten().filter(|l| !l.is_empty()).collect();
    let mult = re(r"mult\s");
    let sra = re(r"sra\s");
    if target.iter().filter(|l| mult.match_at(l, 0).is_some()).count() != 6 || target.iter().filter(|l| sra.match_at(l, 0).is_some()).count() != 3 {
        return vec![];
    }
    let id = IDENT;
    let nm: String = escape(name).iter().collect();
    let sigre = re(&format!(
        r"\b{nm}\s*\(\s*void\s*\*\s*({id})\s*,\s*void\s*\*\s*({id})\s*,\s*s32\s+({id})\s*,\s*s32\s+({id})\s*,\s*void\s*\*\s*({id})\s*\)\s*$"
    ));
    let before = &part.clean[..part.opening];
    let Some(sig) = sigre.search(before, 0) else { return vec![] };
    let groups: Vec<Text> = (1..=5).map(|k| grp(before, &sig, k).unwrap().to_vec()).collect();
    if groups.iter().collect::<BTreeSet<_>>().len() != 5 {
        return vec![];
    }
    let (a, b, gain, other, dst) = (&groups[0], &groups[1], &groups[2], &groups[3], &groups[4]);
    let mut context: Text = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&source[..part.opening.min(source.len())]);
    for (typ, expected) in [("s32", r"(?:signed\s+)?int"), ("s16", r"(?:signed\s+)?short(?:\s+int)?")] {
        let aliases = findall1(&re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{typ}\s*;")), &context);
        if aliases.len() != 1 || !full(expected, strip(&aliases[0])) {
            return vec![];
        }
    }
    let macro_ = findall1(&re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s+([^\n]+)"), &context);
    if macro_.len() != 1 {
        return vec![];
    }
    let squeezed: String = macro_[0].iter().filter(|&&c| !crate::scan::py_isspace(c)).collect();
    if squeezed != "(*(type_ptr)((s8*)(expr)+(offset)))" {
        return vec![];
    }
    let mut names: BTreeSet<Text> = groups.iter().cloned().collect();
    names.insert(cs("s16"));
    names.insert(cs("s32"));
    let defines = findall1(&re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({id})")), &context);
    if defines.iter().any(|m| names.contains(m)) {
        return vec![];
    }
    let Some(closing) = close(&part.clean, part.opening, '{', '}') else { return vec![] };
    if closing == 0 {
        return vec![];
    }
    let body = slice(&part.clean, part.opening + 1, closing - 1);
    let Some(decls) = re(&format!(r"\s*((?:s32\s+{id}\s*;\s*)+)")).match_at(body, 0) else { return vec![] };
    let decl_end = decls[1].unwrap();
    let locals: Vec<Text> = findall1(&re(&format!(r"\bs32\s+({id})\s*;")), grp(body, &decls, 1).unwrap());
    let local_set: BTreeSet<Text> = locals.iter().cloned().collect();
    if local_set.len() != locals.len() || local_set.iter().any(|l| names_sig(&groups).contains(l)) {
        return vec![];
    }
    let defined: BTreeSet<Text> = defines.into_iter().collect();
    if defined.iter().any(|d| local_set.contains(d)) {
        return vec![];
    }
    let begin = part.opening + 1 + decl_end;
    let end = closing - 1;
    let inner = slice(source, part.opening + 1, end);
    if re(r"/\*|//").search(inner, 0).is_some() || re_m(r"^\s*#").search(inner, 0).is_some() {
        return vec![];
    }
    let esc = |t: &[char]| -> String { escape(t).iter().collect() };
    let mut pattern = String::new();
    for (n, offset) in ["0", "2", "4"].iter().enumerate() {
        let _ = n;
        pattern.push_str(&format!(
            r"\s*(?P<t{n}>{id})\s*=\s*\(M2C_FIELD\(\s*{a}\s*,\s*s16\s*\*\s*,\s*{offset}\s*\)\s*\*\s*{gain}\s*\)\s*\+\s*\(M2C_FIELD\(\s*{b}\s*,\s*s16\s*\*\s*,\s*{offset}\s*\)\s*\*\s*{other}\s*\)\s*;\s*(?P<v{n}>{id})\s*=\s*(?P=t{n})\s*;\s*if\s*\(\s*(?P=t{n})\s*<\s*0\s*\)\s*\{{\s*(?P=v{n})\s*=\s*(?P=t{n})\s*\+\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*;\s*\}}\s*M2C_FIELD\(\s*{dst}\s*,\s*s16\s*\*\s*,\s*{offset}\s*\)\s*=\s*\(s16\)\s*\(\s*(?P=v{n})\s*>>\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\)\s*;",
            a = esc(a), b = esc(b), gain = esc(gain), other = esc(other), dst = esc(dst),
            n = n,
        ));
    }
    let rest = slice_from(body, decl_end);
    let Some(found) = fullmatch(&[&cs(&pattern), &cs(r"\s*")], 0, rest) else { return vec![] };
    let g = |k: usize| grp(rest, &found, k).unwrap().to_vec();
    let temps: Vec<Text> = (0..3).map(|i| g(4 * i + 1)).collect();
    let values: Vec<Text> = (0..3).map(|i| g(4 * i + 2)).collect();
    let biases: BTreeSet<Text> = (0..3).map(|i| g(4 * i + 3)).collect();
    let shifts: BTreeSet<Text> = (0..3).map(|i| g(4 * i + 4)).collect();
    let tv: BTreeSet<&Text> = temps.iter().chain(values.iter()).collect();
    let ts: BTreeSet<&Text> = temps.iter().collect();
    let vs: BTreeSet<&Text> = values.iter().collect();
    if !tv.iter().all(|x| local_set.contains(*x)) || ts.intersection(&vs).next().is_some() || vs.len() != 3 || biases.len() != 1 || shifts.len() != 1 {
        return vec![];
    }
    let s = |t: &[char]| -> String { t.iter().collect() };
    let mut out: Vec<String> = vec![];
    for (i, offset) in [0, 2, 4].iter().enumerate() {
        let (mut t, v) = (s(&temps[i]), s(&values[i]));
        let product = format!("(M2C_FIELD({}, s16 *, {offset}) * {})", s(a), s(gain));
        let second = format!("(M2C_FIELD({}, s16 *, {offset}) * {})", s(b), s(other));
        let start = if i == 2 {
            let st = format!("{t} = {product}; {} = {t}; {} += {second};", s(gain), s(gain));
            t = s(gain);
            st
        } else {
            format!("{t} = {product}; {t} += {second};")
        };
        out.push(format!(
            "    {start}\n    {v} = {t};\n    if ({t} < 0) {{\n        {v} = {t} + {};\n    }}\n    {t} = {v} >> {}; M2C_FIELD({}, s16 *, {offset}) = (s16) {t};",
            s(&g(4 * i + 3)), s(&g(4 * i + 4)), s(dst)
        ));
    }
    let mut text: Text = source[..begin].to_vec();
    text.push('\n');
    text.extend(out.join("\n").chars());
    text.push('\n');
    text.extend_from_slice(&source[end..]);
    let _ = edit;
    vec![(FAMILY.to_string(), text)]
}

fn names_sig(groups: &[Text]) -> BTreeSet<Text> {
    groups.iter().cloned().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fixed_blend_staging.variants" => {
            let mut rows: Vec<Option<Text>> = vec![];
            for r in items(a[2]) {
                let parts = items(r);
                if parts.len() != 3 {
                    return Some("ni".into());
                }
                rows.push(if parts[1] == "none" { None } else { Some(text(parts[1])) });
            }
            Some(list(&variants(&text(a[0]), &text(a[1]), &rows, &text(a[3])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
