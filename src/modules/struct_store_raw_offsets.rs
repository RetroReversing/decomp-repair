//! struct_store_raw_offsets.py: a record field stored next to a scalar global, written as a raw offset store.
//! `None` ("keep the Python") only when `compiler_shape_repairs::fields` hands the header back.
use super::compiler_shape_repairs::fields;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, span, Edit};
use super::wave3_m_util::strip;
use super::cs;
use std::collections::{HashMap, HashSet};

type Text = Vec<char>;

const FAMILY: &str = "struct_store_raw_offset";
const NEAR: usize = 2;
const LIMIT: usize = 8;

fn rfind(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&k| t[k] == ch).map_or(-1, |k| k as isize)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut head = header.to_vec();
    head.push('\n');
    head.extend_from_slice(&source[..part.opening]);
    let mut layout: HashMap<Text, HashMap<Text, (Text, i128)>> = HashMap::new();
    // `fields` reads a pointer member only with a space before its name (`Gfx * dl;`), and skips the whole record without
    let pointer_member = re(&format!(r"\*[ \t]*(?={IDENT}\s*(?:\[[^\]\n]*\])?\s*;)"));
    let spaced = super::csource::sub(&pointer_member, &head, &cs("* "));
    for (record, typ, member, offset) in fields(&spaced)? {
        layout.entry(record).or_default().insert(member, (typ, offset));
    }
    if layout.is_empty() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    let base = part.opening + 1;
    let cut = rfind(clean, ';', part.opening).max(rfind(clean, '}', part.opening)) + 1;
    let signature = &clean[cut as usize..part.opening];
    let mut sig_body = signature.to_vec();
    sig_body.push('\n');
    sig_body.extend_from_slice(body);
    let mut pointers: HashMap<Text, Text> = HashMap::new();
    for m in re(&format!(r"\b({IDENT})\s*\*\s*({IDENT})\s*(?=[,;=)])")).find_all(&sig_body) {
        let ty = group(&sig_body, &m, 1);
        if layout.contains_key(ty) {
            pointers.insert(group(&sig_body, &m, 2).to_vec(), ty.to_vec());
        }
    }
    let local: HashSet<Text> = re(&format!(r"\b{IDENT}\s+\**\s*({IDENT})\s*[;=,)\[]"))
        .find_all(&sig_body)
        .iter()
        .map(|m| group(&sig_body, m, 1).to_vec())
        .collect();
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(slice(clean, 0, part.opening));
    let scalars: HashSet<Text> = re(&format!(
        r"\bextern\s+(?:volatile\s+)?(?:[su](?:8|16|32)|f32|int|short|char|unsigned\s+\w+)\s+({IDENT})\s*;"
    ))
    .find_all(&context)
    .iter()
    .map(|m| group(&context, m, 1).to_vec())
    .filter(|n| !local.contains(n))
    .collect();
    // a record reached through a global pointer (`extern Entry *D_entry;`) is stored to the same way
    for m in re(&format!(r"\bextern\s+({IDENT})\s*\*\s*({IDENT})\s*;")).find_all(&context) {
        let (ty, var) = (group(&context, &m, 1).to_vec(), group(&context, &m, 2).to_vec());
        if layout.contains_key(&ty) && !local.contains(&var) {
            pointers.entry(var).or_insert(ty);
        }
    }
    let mut lines: Vec<(usize, usize, Text)> = vec![];
    for m in re_m(r"^[^\n]*$").find_all(body) {
        let (a, b) = span(&m, 0);
        let text = strip(&body[a..b]);
        if !text.is_empty() {
            lines.push((a, b, text.to_vec()));
        }
    }
    let global = re_m(&format!(r"^[ \t]*({IDENT})\s*(?:[-+*/|&^]|<<|>>)?=(?!=)[^;]*;"));
    let store = re_m(&format!(r"^[ \t]*({IDENT})\s*->\s*({IDENT})\s*((?:[-+*/|&^]|<<|>>)?=)(?!=)[^;]*;"));
    let lhs_re = re(&format!(r"{IDENT}\s*->\s*{IDENT}"));
    // a global read into a field is loaded across the store the same way (`p->next = D_count;`)
    let load = re_m(&format!(r"^[ \t]*[^;=]*=(?!=)[ \t]*({IDENT})[ \t]*;"));
    let near_global: Vec<usize> = (0..lines.len())
        .filter(|&i| [&global, &load].iter().any(|r| match r.match_at(&lines[i].2, 0) {
            Some(g) => scalars.contains(group(&lines[i].2, &g, 1)),
            None => false,
        }))
        .collect();
    let mut sites: Vec<Edit> = vec![];
    for (i, (start, _end, text)) in lines.iter().enumerate() {
        let Some(hit) = store.match_at(text, 0) else { continue };
        let var = group(text, &hit, 1);
        let member = group(text, &hit, 2);
        let Some(record) = pointers.get(var) else { continue };
        let Some((typ, offset)) = layout[record].get(member) else { continue };
        let ok = near_global.iter().any(|&g| {
            let d = if i > g { i - g } else { g - i };
            0 < d
                && d <= NEAR
                && !(i.min(g)..=i.max(g)).any(|k| k != i && k != g && (lines[k].2.contains(&'{') || lines[k].2.contains(&'}')))
        });
        if !ok || typ.last() == Some(&'*') {
            continue;
        }
        let at = (*start..body.len()).find(|&p| body[p..].starts_with(text)).unwrap();
        let lhs = lhs_re.match_at(text, 0).unwrap();
        let mut rep = cs("*(");
        rep.extend_from_slice(typ);
        rep.extend(cs(" *)((u8 *)"));
        rep.extend_from_slice(var);
        rep.extend(cs(&format!(" + 0x{:X})", offset)));
        sites.push((base + at, base + at + lhs[1].unwrap(), rep));
    }
    let mut out: Vec<(String, Text)> = vec![];
    if sites.len() > 1 {
        out.push((FAMILY.to_string(), edit(source, &sites)));
    }
    for site in &sites {
        out.push((FAMILY.to_string(), edit(source, std::slice::from_ref(site))));
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "struct_store_raw_offsets.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct {\n    s32 *list;\n    s16 kind;\n    s16 flag;\n    s32 next;\n} Entry;\nextern s32 D_count;\nextern Entry *D_entry;\nvoid f(Entry *e, s32 v) {\n    e->flag = v;\n    e->kind = 1;\n    e->next = D_count;\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs("")).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_store_near_a_read_of_a_global_is_written_as_bytes() {
        let all = children(SOURCE);
        assert!(all.iter().any(|c| c.contains("*(s16 *)((u8 *)e + 0x6) = v;")), "{all:?}");
        assert!(children(&SOURCE.replace("e->next = D_count;", "e->next = v;")).is_empty());
        let global = SOURCE.replace("void f(Entry *e, s32 v)", "void f(s32 v)").replace("e->", "D_entry->");
        assert!(children(&global).iter().any(|c| c.contains("*(s16 *)((u8 *)D_entry + 0x6) = v;")), "{global}");
    }
}
