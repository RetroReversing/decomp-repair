//! float_field_multiply_stage.py: stage float field loads used in independent multiply/store arms.
//! Complete for every argument.
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "float_field_multiply_stage";

fn field() -> String {
    format!(r"M2C_FIELD\(\s*{IDENT}\s*,\s*f32\s*\*\s*,\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)")
}

fn is_defined(macros: &[char], token: &[char]) -> bool {
    let t: String = escape(token).iter().collect();
    re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{t}\b")).search(macros, 0).is_some()
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if re(r"\blwc1\b").search(asm, 0).is_none() || re(r"\bmul\.s\b").search(asm, 0).is_none() { return vec![]; }
    let (Some(part), Some(sp)) = (view(source, name), find(source, name)) else { return vec![] };
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let macro_re = re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$");
    if macro_re.search(&macros, 0).is_none() || re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, sp.0, part.end), 0).is_some() { return vec![]; }
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;|(?m:^\s*#\s*(?:define|undef)\s+f32\b)").search(&macros, 0).is_some() { return vec![]; }
    let mut fresh = cs("repair_float_field");
    loop {
        let f: String = fresh.iter().collect();
        if re(&format!(r"\b{f}\b")).search(&macros, 0).is_some() { fresh.push('_'); } else { break; }
    }
    let fr: String = fresh.iter().collect();
    let fld = field();
    let store = re_m(&format!(r"^(?P<pad>[ \t]*)(?P<out>{fld})\s*=\s*(?P<field>{fld})\s*\*\s*(?P<local>{IDENT})\s*\*\s*(?P<const>[-+]?\d+\.\d*[fF])\s*;"));
    let (g_pad, g_out, g_field, g_local, g_const) = (store.names["pad"], store.names["out"], store.names["field"], store.names["local"], store.names["const"]);
    let ident_b = re(&format!(r"\b{IDENT}\b"));
    let mut groups: Vec<((Text, Text, Text), Vec<(usize, usize, Text)>)> = vec![];
    for hit in finditer(&store, &part.clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        let local = group(&part.clean, &hit, g_local);
        let l: String = escape(local).iter().collect();
        if re_m(&format!(r"^\s*f32\s+{l}\s*;")).find_all(slice(&part.clean, part.opening, part.end)).len() != 1
            || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+[^\n]*\b{l}\b")).search(&macros, 0).is_some()
            || re(r"/[*/]|#").search(slice(source, hs, he), 0).is_some() { continue; }
        let fieldt = group(&part.clean, &hit, g_field);
        let outt = group(&part.clean, &hit, g_out);
        let joined: Text = [fieldt, &cs(" "), outt].concat();
        let mut names: Vec<Text> = vec![];
        for m in ident_b.find_all(&joined) {
            let n = joined[m[0].unwrap()..m[1].unwrap()].to_vec();
            if n != cs("M2C_FIELD") && !names.contains(&n) { names.push(n); }
        }
        if names.iter().any(|n| is_defined(&macros, n)) { continue; }
        let pad: String = group(&part.clean, &hit, g_pad).iter().collect();
        let (f, o, c): (String, String, String) = (fieldt.iter().collect(), outt.iter().collect(), group(&part.clean, &hit, g_const).iter().collect());
        let loc: String = local.iter().collect();
        let replacement = cs(&format!("{pad}{fr} = {f};\n{pad}{o} = {fr} * {loc} * {c};"));
        let key = (fieldt.to_vec(), outt.to_vec(), local.to_vec());
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push((hs, he, replacement)),
            None => groups.push((key, vec![(hs, he, replacement)])),
        }
    }
    let mut out = vec![];
    for (_, changes) in groups {
        let mut options: Vec<Vec<(usize, usize, Text)>> = changes.iter().map(|c| vec![c.clone()]).collect();
        if changes.len() > 1 { options.push(changes.clone()); }
        for option in options {
            let mut edits = vec![(part.opening + 1, part.opening + 1, cs(&format!("\n    f32 {fr};")))];
            edits.extend(option);
            out.push((cs(FAMILY), edit(source, &edits)));
            if out.len() >= 12 { return out; }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_field_multiply_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
