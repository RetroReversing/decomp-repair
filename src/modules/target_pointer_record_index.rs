//! target_pointer_record_index.py: a 16-byte indexed record for a target-observed pointer field.
use super::csource::{find, splitlines};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::wave5_l_util::{esc, Text};
use super::cs;

const FAMILY: &str = "target_pointer_record_index";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `re.sub(r'\s+', ' ', t)`.
fn collapse_ws(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut prev = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !prev {
                out.push(' ');
            }
            prev = true;
        } else {
            out.push(c);
            prev = false;
        }
    }
    out
}

/// `_witness(asm, offset)`; `Err(())` when `int(text, 0)` raises (Python raises: keep the Python).
fn witness(asm: &[char], offset: u128) -> Result<bool, ()> {
    let comment = re(r"/\*.*?\*/");
    let rows: Vec<Text> = splitlines(asm)
        .iter()
        .map(|x| {
            let mut stripped: Text = vec![];
            let mut last = 0;
            for m in comment.find_all(x) {
                stripped.extend_from_slice(&x[last..m[0].unwrap()]);
                last = m[1].unwrap();
            }
            stripped.extend_from_slice(&x[last..]);
            collapse_ws(strip(&stripped))
        })
        .collect();
    let base_re = cs(&format!(r"(?i:lw) (\$\w+),\s*({NUM})\(\$\w+\)"));
    let idx_re = cs(r"(?i:sll) (\$\w+),\s*\$\w+,\s*(?:4|0x4)");
    for i in 0..rows.len() {
        let Some(base) = fullmatch(&[&base_re], 0, &rows[i]) else { continue };
        match int0(group(&rows[i], &base, 2))? {
            Some(v) if v == offset => {}
            _ => continue,
        }
        let base_reg = group(&rows[i], &base, 1);
        for j in i + 1..rows.len().min(i + 6) {
            let Some(idx) = fullmatch(&[&idx_re], 0, &rows[j]) else { continue };
            let idx_reg = group(&rows[j], &idx, 1);
            let add_re = cat(&[&cs(r"(?i:addu) (\$\w+),\s*"), &super::escape(idx_reg), &cs(r",\s*"), &super::escape(base_reg)]);
            for k in j + 1..rows.len().min(j + 4) {
                let Some(add) = fullmatch(&[&add_re], 0, &rows[k]) else { continue };
                let add_reg = group(&rows[k], &add, 1);
                let lw_re = cat(&[&cs(r"(?i:lw) \$\w+,\s*(?:0|0x0)\("), &super::escape(add_reg), &cs(r"\)")]);
                if rows[k + 1..rows.len().min(k + 4)].iter().any(|x| fullmatch(&[&lw_re], 0, x).is_some()) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// `variants(source, name, asm, flags=(), header='')`. `None`: an offset literal Python's `int(x, 0)` rejects.
pub fn variants(source: &[char], name: &[char], asm: &[char], flags: &[Text], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    if !flags.iter().any(|f| f.as_slice() == cs("-mgp32").as_slice())
        || re(r"\b(?:volatile|goto|asm|__asm__)\b").search(&clean[part.opening..part.end.min(clean.len())], 0).is_some()
    {
        return Some(vec![]);
    }
    let context = cat(&[source, &cs("\n"), header]);
    if re_m(r"^\s*#\s*(?:define|undef)\s+(?:u8|s8)\b|\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:u8|s8)\s*;").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let pattern = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<addr>{IDENT})\s*=\s*\(u8\s*\*\)\s*(?P<root>{IDENT})\s*\+\s*(?P<offset>{NUM})\s*;\s*(?P=addr)\s*=\s*\*\(u8\s*\*\s*\*\s*\)\s*(?P=addr)\s*\+\s*(?P<index>{IDENT})\s*\*\s*(?:0x10|16)\s*;\s*(?P<out>{IDENT})\s*=\s*\*\(u8\s*\*\s*\*\s*\)\s*(?P=addr)\s*;"
    ));
    let mut result = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (ms, me) = span(&m, 0);
        let address = group(clean, &m, 2);
        let decl = re_m(&format!(r"^[ \t]*void\s*\*\s*{}\s*;[ \t]*\n", esc(address))).search(&clean[part.opening..ms], 0);
        let Some(decl) = decl else { continue };
        let off = int0(group(clean, &m, 4)).ok()?;
        let off = match off {
            Some(v) => v,
            None => return None,
        };
        if !witness(asm, off).ok()? {
            continue;
        }
        let (ds, de) = (part.opening + decl[0].unwrap(), part.opening + decl[1].unwrap());
        let mentions = re(&format!(r"\b{}\b", esc(address))).find_all(&clean[part.opening..part.end.min(clean.len())]).len();
        if mentions != 5 || re(&format!(r"(?&)\s*{}\b", esc(address))).search(&clean[part.opening..part.end.min(clean.len())], 0).is_some() {
            continue;
        }
        let mut typename = cs("IndexedPointerRecord");
        while re(&format!(r"\b{}\b", typename.iter().collect::<String>())).search(&context, 0).is_some() {
            typename.push('_');
        }
        let tn = typename.iter().collect::<String>();
        let structure = cs(&format!("typedef struct {{ u8 *pointer; u8 reserved[12]; }} {tn};\n"));
        let expr = cat(&[
            group(clean, &m, 1), group(clean, &m, 6), &cs(&format!(" = (({tn} *) *(u8 **)((u8 *) ")), group(clean, &m, 3), &cs(" + "),
            group(clean, &m, 4), &cs("))["), group(clean, &m, 5), &cs("].pointer;"),
        ]);
        let func_start = find(source, name).expect("view found it").0;
        result.push((cs(FAMILY), edit(source, &[(func_start, func_start, structure), (ds, de, vec![]), (ms, me, expr)])));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_pointer_record_index.variants" => {
            let flags: Vec<Text> = items(a[2 + 1]).iter().map(|f| text(f)).collect();
            variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags, &text(a[4]))
                .map(|v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))
                .or(Some("ni".to_string()))
        }
        _ => None,
    }
}
