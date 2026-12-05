//! abs_idiom.py: `if (x < 0) { x = -x; }` written as `x = abs(x);` when the target negates. Complete for every argument
//! (`asm` is the target's assembly; the Python also accepts `None`, read as empty).
use super::csource::find;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{grp, rfind_ch, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "abs_idiom";
const INTEGERS: &str = r"(?:s8|u8|s16|u16|s32|u32|int|short|char|unsigned\s+(?:int|short|char)|signed\s+(?:int|short|char))";
const MAX_ONE: usize = 7;

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

/// `negates(asm)`.
pub fn negates(asm: &[char]) -> bool {
    let hit = re(r"\*/\s*(?P<op>[a-z.]+)\s+(?P<args>[^\n]*)$");
    for line in super::csource::splitlines(asm) {
        let Some(m) = hit.search(line, 0) else { continue };
        let op: String = grp(line, &m, 1).unwrap().iter().collect();
        let args: Vec<Text> = grp(line, &m, 2).unwrap().split(|&c| c == ',').map(|a| strip(a).to_vec()).collect();
        if op == "negu" || op == "neg" || ((op == "subu" || op == "sub") && args.len() == 3 && args[1] == cs("$zero")) {
            return true;
        }
    }
    false
}

fn is_integer(part: &View, var: &[char], top: usize) -> bool {
    let v: String = escape(var).iter().collect();
    re(&format!(r"\b{INTEGERS}\s+{v}\s*[;,=)\[]")).search(slice(&part.clean, top, part.end), 0).is_some()
}

fn sites(part: &View, top: usize) -> Vec<Edit> {
    let set = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*([^;{{}}]+?)\s*;[ \t]*\n[ \t]*if\s*\(\s*([^;{{}}]+?)\s*<\s*0\s*\)\s*\{{\s*\2\s*=\s*-\s*\2\s*;\s*\}}(?!\s*else\b)"
    ));
    let bare = re_m(&format!(
        r"^([ \t]*)if\s*\(\s*({IDENT})\s*<\s*0\s*\)\s*\{{\s*\2\s*=\s*-\s*\2\s*;\s*\}}(?!\s*else\b)"
    ));
    let clean = &part.clean;
    let (mut found, mut taken): (Vec<Edit>, Vec<(usize, usize)>) = (vec![], vec![]);
    for hit in finditer(&set, clean, part.opening, part.end) {
        let (lead, var) = (grp(clean, &hit, 1).unwrap(), grp(clean, &hit, 2).unwrap());
        let (expr, test) = (strip(grp(clean, &hit, 3).unwrap()), strip(grp(clean, &hit, 4).unwrap()));
        if !(test == var || test == expr) || !is_integer(part, var, top) {
            continue;
        }
        let mut t = lead.to_vec();
        for p in [var, &cs(" = abs("), expr, &cs(");")] {
            t.extend_from_slice(p);
        }
        found.push((hit[0].unwrap(), hit[1].unwrap(), t));
        taken.push((hit[0].unwrap(), hit[1].unwrap()));
    }
    for hit in finditer(&bare, clean, part.opening, part.end) {
        let s = hit[0].unwrap();
        let var = grp(clean, &hit, 2).unwrap();
        if taken.iter().any(|&(a, b)| a <= s && s < b) || !is_integer(part, var, top) {
            continue;
        }
        let mut t = grp(clean, &hit, 1).unwrap().to_vec();
        for p in [var, &cs(" = abs("), var, &cs(");")] {
            t.extend_from_slice(p);
        }
        found.push((s, hit[1].unwrap(), t));
    }
    found.sort();
    found
}

fn declared(source: &[char], header: &[char]) -> bool {
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    re_m(r"^[ \t]*(?:extern[ \t]+)?(?:int|s32)[ \t]+abs\s*\(").search(&all, 0).is_some()
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !negates(asm) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let top = find(source, name).unwrap().0;
    let top = rfind_ch(source, '\n', 0, top).map_or(0, |p| p + 1);
    let sites = sites(&part, top);
    if sites.is_empty() {
        return vec![];
    }
    let proto: Vec<Edit> = if declared(source, header) { vec![] } else { vec![(top, top, cs("int abs(int);\n"))] };
    let mut all = sites.clone();
    all.extend(proto.clone());
    let mut out = vec![(cs(FAMILY), edit(source, &all))];
    if sites.len() > 1 {
        for s in sites.iter().take(MAX_ONE) {
            let mut one = vec![s.clone()];
            one.extend(proto.clone());
            out.push((cs(&format!("{FAMILY}_one")), edit(source, &one)));
        }
    }
    let _ = (slice, slice_from, span);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "abs_idiom.negates" => Some(b(negates(&if a[0] == "none" { vec![] } else { text(a[0]) }))),
        "abs_idiom.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm, &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
