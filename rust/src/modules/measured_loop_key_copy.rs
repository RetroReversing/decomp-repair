//! measured_loop_key_copy.py: a once-written loop comparison key copied into a fresh local, to recover a measured register layout.
//! Keep-Python domain: `None` only where `mips.normalized_integer_lines` hands back (non-ASCII hexadecimal digits).
use super::csource::blank;
use super::entry_parameter_copy_repairs::{after_declarations, parameters};
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, strip, sub};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "measured_loop_key_copy";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows, flags)`; `rows` are the `(marker, left, right)` texts.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)], flags: &[Text]) -> Option<Vec<(String, Text)>> {
    let has = |f: &str| flags.iter().any(|x| st(x) == f);
    let none = Some(vec![]);
    if !(has("-mgp32") || has("-mabi=32")) || ["-m64", "-mgp64", "-mabi=64", "-mabi=n32", "-mabi=eabi"].iter().any(|f| has(f)) {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return none };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, end - 1);
    if re(r"\b(?:volatile|asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__)\b").search(body, 0).is_some() || re_m(r"^\s*#").search(body, 0).is_some() {
        return none;
    }
    let params = parameters(&part);
    if params.is_empty() || params.len() > 4 {
        return none;
    }
    let valid = cs(r"(?:s32|u32|int|unsigned\s+int|void\s*\*|char\s*\*|s8\s*\*|u8\s*\*|s16\s*\*|u16\s*\*|s32\s*\*|u32\s*\*)");
    if params.iter().any(|(_, _, kind)| fullmatch(&[&valid], 0, kind).is_none()) {
        return none;
    }
    let mut joined = header.to_vec();
    joined.push('\n');
    joined.extend_from_slice(source);
    let context = blank(&joined);
    let fresh = "__repair_loop_key";
    if re(&format!(r"\b{fresh}\b")).search(&context, 0).is_some() || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some() {
        return none;
    }
    // An unknown macro may hide a write to the parameter.
    let used: BTreeSet<Text> = re(IDENT).find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let flat = sub(&re(r"\\\r?\n"), &cs(" "), &context, 0);
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^\n)]*\))?[ \t]*([^\n]*)"));
    let definitions = define.find_all(&flat);
    let literal = cs(r"\s*\(*\s*(?:\(\s*void\s*\*\s*\)\s*)?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*\)*\s*");
    for m in &definitions {
        let id = grp(&flat, m, 1).unwrap();
        if !used.contains(id) {
            continue;
        }
        let args = grp(&flat, m, 2);
        let text = grp(&flat, m, 3).unwrap();
        if st(id) == "M2C_FIELD" {
            let squeezed: String = text.iter().filter(|&&c| !crate::scan::py_isspace(c)).collect();
            if args.map(st).as_deref() != Some("(expr, type_ptr, offset)") || squeezed != "(*(type_ptr)((s8*)(expr)+(offset)))" {
                return none;
            }
        } else if args.is_some() || fullmatch(&[&literal], 0, text).is_none() {
            return none;
        }
    }
    if definitions.iter().filter(|m| st(grp(&flat, m, 1).unwrap()) == "M2C_FIELD").count() > 1 {
        return none;
    }
    let side = |which: usize| -> Option<Text> {
        let lines: Vec<Text> = rows.iter().map(|r| if which == 1 { r.1.clone() } else { r.2.clone() }).filter(|t| !t.is_empty()).collect();
        let norm = normalized_integer_lines(&lines)?;
        let mut out: Text = vec![];
        for (k, l) in norm.iter().enumerate() {
            if k > 0 {
                out.push('\n');
            }
            out.extend_from_slice(l);
        }
        Some(out)
    };
    let target = side(1)?;
    let candidate = side(2)?;
    if rows.iter().filter(|(marker, l, r)| st(marker) == "r" && l != r).count() < 2 {
        return none;
    }
    let labels: Vec<(Text, usize)> = re_m(&format!(r"^\s*({IDENT})\s*:(?!:)")).find_all(body).iter().map(|m| (grp(body, m, 1).unwrap().to_vec(), m[0].unwrap())).collect();
    let mut loops: Vec<(usize, usize)> = vec![];
    for (label, at) in &labels {
        for jump in re(&format!(r"\bgoto\s+{}\s*;", e(label))).find_all(body) {
            if jump[0].unwrap() > *at {
                loops.push((*at, jump[0].unwrap()));
            }
        }
    }
    if loops.is_empty() {
        return none;
    }
    let comparison = re(r"==|!=|<=|>=|(?<!<)<(?!<)|(?<!>)>(?!>)");
    let condition = re(r"\bif\s*\(([^;{}]+)\)\s*\{");
    let mut out: Vec<(String, Text)> = vec![];
    for (index, (_, param, kind)) in params.iter().enumerate() {
        let kind_s = st(kind);
        if !["s32", "u32", "int", "unsigned int"].contains(&kind_s.as_str()) {
            continue;
        }
        if kind_s == "s32" || kind_s == "u32" {
            let expected = if kind_s == "s32" { r"(?:signed\s+)?int" } else { r"unsigned\s+int" };
            let aliases = re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{kind_s}\s*;")).find_all(&context);
            if aliases.len() != 1 || fullmatch(&[&cs(expected)], 0, strip(grp(&context, &aliases[0], 1).unwrap())).is_none() {
                continue;
            }
        }
        let (c_fresh, c_int, c_signed, c_unsigned) = (cs(fresh), cs("int"), cs("signed"), cs("unsigned"));
        let blocked: [&[char]; 6] = [param, kind, &c_fresh, &c_int, &c_signed, &c_unsigned];
        if definitions.iter().any(|m| blocked.contains(&grp(&flat, m, 1).unwrap())) {
            continue;
        }
        let uses = re(&format!(r"(?<![\w.>]){}\b", e(param))).find_all(body);
        if uses.len() != 1 {
            continue;
        }
        let (us, ue) = (uses[0][0].unwrap(), uses[0][1].unwrap());
        if !loops.iter().any(|&(start, stop)| start < us && us < stop) {
            continue;
        }
        let amp = re(&format!(r"\+\+|--|(?<!&)\&\s*\(*\s*{}\b", e(param)));
        let in_condition = condition.find_all(body).iter().any(|c| {
            let (a, b) = (c[2].unwrap(), c[3].unwrap());
            let expr = &body[a..b];
            a <= us && us < b && comparison.search(expr, 0).is_some() && amp.search(expr, 0).is_none()
        });
        if !in_condition {
            continue;
        }
        let reg = format!("$a{index}");
        let branch = re(&format!(r"\bb(?:ne|eq)l?\s+(?:\$\w+,\s*{r}|{r},\s*\$\w+),\s*\d+", r = e(&cs(&reg))));
        let witnessed = branch.find_all(&target).iter().any(|h| {
            let hit = &target[h[0].unwrap()..h[1].unwrap()];
            hit.is_empty() || candidate.windows(hit.len()).any(|w| w == hit)
        });
        if !witnessed {
            continue;
        }
        let place = after_declarations(clean, part.opening + 1, end - 1);
        let declaration = cs(&format!("\n    {kind_s} {fresh};"));
        let assignment = cs(&format!("\n    {fresh} = {};\n", st(param)));
        let mut changes: Vec<(usize, usize, Text)> = if place == part.opening + 1 {
            vec![(place, place, [declaration, assignment].concat())]
        } else {
            vec![(part.opening + 1, part.opening + 1, declaration), (place, place, assignment)]
        };
        let offset = part.opening + 1;
        changes.push((offset + us, offset + ue, cs(fresh)));
        out.push((FAMILY.to_string(), edit(source, &changes)));
        if out.len() == 2 {
            break;
        }
    }
    let _ = slice_from;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_loop_key_copy.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let it = items(r);
                    (text(it[0]), text(it[1]), text(it[2]))
                })
                .collect();
            let flags: Vec<Text> = items(a[4]).iter().map(|f| text(f)).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &flags) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
