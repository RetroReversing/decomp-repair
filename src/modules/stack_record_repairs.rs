//! stack_record_repairs.py: m2c's `spNN` locals that are one record on the stack, and the padding parameter m2c puts
//! before a double. `None` (keep the Python): a hex offset beyond 128 bits, a hand-written `__repair_frame.f<hex>` run
//! line the sort cannot read, or the re-found function of a padded signature behaving oddly (not seen in practice).
use super::cs;
use super::csource::{blank, find, splitlines_keep, strip};
use super::pattern_repairs::{close, py_int, re, re_m, slice};
use super::wave3_m_util::{fullmatch, grp, sub};

type Text = Vec<char>;
const RECORD: &str = "stack_argument_record";
const PADDING: &str = "double_padding_parameter";
const IDENT: &str = r"[A-Za-z_]\w*";

fn t(x: &[char]) -> String { x.iter().collect() }
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn size_of(typ: &str) -> i128 { match typ { "s8" | "u8" => 1, "s16" | "u16" => 2, "f64" => 8, _ => 4 } }

/// `_record(source, clean, opening, end)`: `Ok(None)` is Python's `None`; `Err(())` hands the call back.
fn record(source: &[char], clean: &[char], opening: usize, end: usize) -> Result<Option<Text>, ()> {
    let region = slice(clean, opening, end);
    let decl_re = re_m(r"^[ \t]*(s8|u8|s16|u16|s32|u32|f32|f64|void \*)\s*(sp([0-9A-Fa-f]+))\s*;[ \t]*\n");
    let mut decls: Vec<(Text, String, i128)> = vec![]; // (name, type, offset); a repeated name keeps its first position
    for m in decl_re.find_all(region) {
        let name = grp(region, &m, 2).unwrap().to_vec();
        let off = py_int(grp(region, &m, 3).unwrap(), 16).ok_or(())?;
        let typ = t(grp(region, &m, 1).unwrap());
        match decls.iter_mut().find(|d| d.0 == name) {
            Some(d) => { d.1 = typ; d.2 = off }
            None => decls.push((name, typ, off)),
        }
    }
    let Some(passed) = re(r"(?&)\s*(sp[0-9A-Fa-f]+)\b").search(region, 0) else { return Ok(None) };
    let pname = grp(region, &passed, 1).unwrap().to_vec();
    let Some(base) = decls.iter().find(|d| d.0 == pname).map(|d| d.2) else { return Ok(None) };
    let mut fields: Vec<(i128, String, Text)> = decls.iter().filter(|d| d.2 >= base).map(|d| (d.2, d.1.clone(), d.0.clone())).collect();
    fields.sort();
    let mut at = base;
    for (off, typ, _) in &fields {
        let size = size_of(typ);
        at = (at + size - 1) / size * size;
        if *off != at { return Ok(None) }
        at += size;
    }
    if re(r"(?&)\s*sp[0-9A-Fa-f]+\b").find_all(region).len() != 1 { return Ok(None) }
    let mut struct_text = String::from("struct {\n");
    for (off, typ, _) in &fields { struct_text.push_str(&format!("        {typ} f{off:X};\n")) }
    struct_text.push_str("    } __repair_frame;\n");
    let mut text = slice(source, opening, end).to_vec();
    for (_, _, name) in &fields {
        let p = re_m(&format!(r"^[ \t]*(?:s8|u8|s16|u16|s32|u32|f32|f64|void \*)\s*{}\s*;[ \t]*\n", t(name)));
        text = sub(&p, &[], &text, 1);
    }
    text = sub(&re(&format!(r"(?&)\s*{}\b", t(&pname))), &cs("&__repair_frame"), &text, 0);
    for (off, _, name) in &fields {
        text = sub(&re(&format!(r"(?<![\w.>]){}\b", t(name))), &cs(&format!("__repair_frame.f{off:X}")), &text, 0);
    }
    if let Some(i) = (0..text.len().saturating_sub(1)).find(|&i| text[i] == '{' && text[i + 1] == '\n') {
        let mut o = text[..i + 2].to_vec();
        o.extend(cs("    "));
        o.extend(cs(&struct_text));
        o.extend_from_slice(&text[i + 2..]);
        text = o;
    }
    let run = re_m(r"(?:^[ \t]*__repair_frame\.f[0-9A-F]+ = [^;\n]*;[ \t]*\n){2,}").search(&text, 0);
    if let Some(run) = run {
        let (rs, re_) = (run[0].unwrap(), run[1].unwrap());
        let mut keyed: Vec<(i128, Text)> = vec![];
        for line in splitlines_keep(&text[rs..re_]) {
            let m = re(r"\.f([0-9A-F]+)").search(line, 0).ok_or(())?;
            keyed.push((py_int(grp(line, &m, 1).unwrap(), 16).ok_or(())?, line.to_vec()));
        }
        // a value with a call, a step or a read of the record itself has to stay where it is written
        let plain = re(r"\w\s*\(|\+\+|--|=[^\n]*__repair_frame").search(&text[rs..re_], 0).is_none();
        if plain {
            keyed.sort_by_key(|k| k.0);
        }
        let joined: Text = keyed.into_iter().flat_map(|k| k.1).collect();
        text = cat(&[&text[..rs], &joined, &text[re_..]]);
    }
    Ok(Some(cat(&[&source[..opening], &text, &source[end..]])))
}

/// `_padding(source, clean, span, opening, end)`.
fn padding(source: &[char], clean: &[char], span: (usize, usize), opening: usize, end: usize) -> Vec<Text> {
    let signature = slice(clean, span.0, opening);
    let Some(params) = re(r"\(([^()]*)\)\s*$").search(signature, 0) else { return vec![] };
    let list = &signature[params[2].unwrap()..params[3].unwrap()];
    let parts: Vec<Text> = list.split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
    let mut result = vec![];
    for i in 0..parts.len().saturating_sub(1) {
        let Some(name) = fullmatch(&[&cs(&format!(r"s32\s+({IDENT})"))], 0, &parts[i]) else { continue };
        if fullmatch(&[&cs(&format!(r"f64\s+{IDENT}"))], 0, &parts[i + 1]).is_none() { continue }
        // o32 starts a double on an even word: the padding word changes nothing only when it stands on an odd one
        let words = parts[..i].iter().fold(0usize, |at, p| {
            if fullmatch(&[&cs(&format!(r"(?:f64|double)\s+{IDENT}"))], 0, p).is_some() { at + at % 2 + 2 } else { at + 1 }
        });
        if words % 2 == 0 { continue }
        let nm = t(grp(&parts[i], &name, 1).unwrap());
        if re(&format!(r"(?<![\w.>]){nm}\b")).search(slice(clean, opening, end), 0).is_some() { continue }
        let mut kept: Vec<Text> = parts[..i].to_vec();
        kept.extend_from_slice(&parts[i + 1..]);
        let joined: Text = kept.join(&cs(", ")[..]);
        let at = span.0 + params[2].unwrap();
        result.push(cat(&[&source[..at], &joined, &source[span.0 + params[3].unwrap()..]]));
    }
    result
}

/// `variants(source, name)`; `None` keeps the Python (see the module comment).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let Some(span) = find(source, name) else { return none };
    let clean = blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return none };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return none };
    let mut result: Vec<(Text, Text)> = vec![];
    let rec = record(source, &clean, opening, end).ok()?;
    if let Some(r) = &rec { result.push((cs(RECORD), r.clone())) }
    for padded in padding(source, &clean, span, opening, end) {
        result.push((cs(PADDING), padded.clone()));
        if rec.is_some() {
            let again = blank(&padded);
            let sp2 = find(&padded, name)?;
            let o2 = again[sp2.0.min(again.len())..sp2.1.min(again.len())].iter().position(|&c| c == '{').map(|p| p + sp2.0)?;
            let e2 = close(&again, o2, '{', '}').filter(|&e| e != 0)?;
            if let Some(both) = record(&padded, &again, o2, e2).ok()? { result.push((cs(RECORD), both)) }
        }
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_record_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, x)| tuple(&[s(f), s(x)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn padded(parameters: &str) -> bool {
        let source = cs(&format!("void f({parameters}) {{\n    g(d);\n}}\n"));
        variants(&source, &cs("f")).unwrap().iter().any(|(family, _)| family == &cs(PADDING))
    }

    #[test]
    fn the_padding_word_goes_only_from_an_odd_slot() {
        assert!(padded("void *p, s32 unused, f64 d"));
        assert!(!padded("s32 unused, f64 d"));
        assert!(!padded("void *p, s32 q, s32 unused, f64 d"));
    }
}
