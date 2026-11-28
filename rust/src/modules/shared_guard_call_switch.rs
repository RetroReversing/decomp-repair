//! shared_guard_call_switch.py: a small switch recovered from an m2c range test and a jump into a shared call.
//! Left to Python (`None`) only when an index would raise in Python (a call argument list that differs between the
//! blanked and the original text) or a number does not fit an `i128`.
use super::cs;
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, close_paren, finditer, py_int, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, rfind_ch, span, strip, sub};
use super::escape;

const FAMILY: &str = "shared_guard_call_switch";
const LIMIT: usize = 8;
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|0|[1-9][0-9]*)";

type Text = Vec<char>;
type R<T> = Result<T, ()>;

fn t(x: &[char]) -> String {
    String::from_iter(x)
}
fn esc(x: &[char]) -> String {
    t(&escape(x))
}

fn number(x: &[char]) -> R<i128> {
    let hex = x.len() >= 2 && x[0] == '0' && (x[1] == 'x' || x[1] == 'X');
    py_int(x, if hex { 16 } else { 10 }).ok_or(())
}

fn evidence(asm: &[char], values: &[i128; 3]) -> R<bool> {
    let r = re(&format!(r"\bslti\s+\$\w+\s*,\s*\$\w+\s*,\s*({NUM})\b"));
    let mut found = vec![];
    for m in r.find_all(asm) {
        found.push(number(grp(asm, &m, 1).unwrap())?);
    }
    Ok(values.iter().all(|v| found.contains(v)) && re(r"\bbeq\b").search(asm, 0).is_some())
}

fn emit(callee: &[char], args: &[Text], index: usize, value: &[char]) -> R<Text> {
    if index >= args.len() {
        return Err(());
    }
    let mut out = callee.to_vec();
    out.push('(');
    for (k, a) in args.iter().enumerate() {
        if k > 0 {
            out.extend(cs(", "));
        }
        out.extend_from_slice(strip(if k == index { value } else { a }));
    }
    out.extend(cs(");"));
    Ok(out)
}

fn defined(macros: &[char], name: &str) -> bool {
    re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{name}\b")).search(macros, 0).is_some()
}

fn run(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let none = Ok(vec![]);
    let (part, sp) = (view(source, name), find(source, name));
    let (Some(part), Some(sp)) = (part, sp) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, sp.0, part.end), 0).is_some() {
        return none;
    }
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let macros = &macros[..];
    if re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b").find_all(macros).len() != 1
        || re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$")
            .search(macros, 0)
            .is_none()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:u8|s32|M2C_UNK)\s*;").search(macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+(?:u8|s32|M2C_UNK)\b").search(macros, 0).is_some()
        || re(r"\btypedef\s+unsigned\s+char\s+u8\s*;").search(macros, 0).is_none()
        || re(r"\btypedef\s+(?:signed\s+)?int\s+s32\s*;").search(macros, 0).is_none()
    {
        return none;
    }
    let clean = &part.clean;
    let mut out: Vec<(String, Text)> = vec![];
    let field_re = re(&format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*u8\s*\*\s*,\s*({NUM})\s*\)"));
    let cond_re = cs(&format!(
        r"\s*\(\s*@\s*==\s*({NUM})\s*\)\s*\|\|\s*\(\s*\(\s*@\s*>=\s*({NUM})\s*\)\s*&&\s*\(\s*@\s*<\s*({NUM})\s*\)\s*&&\s*\(\s*@\s*>=\s*({NUM})\s*\)\s*\)\s*"
    ));
    for head in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let (hs, he) = span(&head, 0);
        let Some(cond_end) = close_paren(clean, he - 1) else { continue };
        let condition = slice(clean, he, cond_end - 1);
        let fields = finditer(&field_re, condition, 0, condition.len());
        if fields.len() != 4 {
            continue;
        }
        let mut keys: Vec<(Text, i128)> = vec![];
        for f in &fields {
            let k = (grp(condition, f, 1).unwrap().to_vec(), number(grp(condition, f, 2).unwrap())?);
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        if keys.len() != 1 {
            continue;
        }
        let base = grp(condition, &fields[0], 1).unwrap().to_vec();
        if defined(macros, &esc(&base)) {
            continue;
        }
        let no_cast = sub(&re(r"\(\s*s32\s*\)"), &[], condition, 0);
        let normalized = sub(&field_re, &['@'], &no_cast, 0);
        let Some(tested) = fullmatch(&[&cond_re], 0, &normalized) else { continue };
        let g = |n| number(grp(&normalized, &tested, n).unwrap());
        let (key, floor, high, low) = (g(1)?, g(2)?, g(3)?, g(4)?);
        if !(0 <= key && key < 256 && 0 <= floor && floor <= low && low < high && high <= 256 && high - low <= 8
            && !(low <= key && key < high)
            && evidence(asm, &[floor, high, low])?)
        {
            continue;
        }
        let Some(then) = re(r"\s*\{").match_at(slice(clean, cond_end, part.end), 0) else { continue };
        let then_open = cond_end + then[1].unwrap() - 1;
        let Some(then_end) = close(clean, then_open, '{', '}') else { continue };
        let fpat = cs(&format!(r"\s*({IDENT})\s*=\s*({NUM})\s*;\s*goto\s+({IDENT})\s*;\s*"));
        let first_text = slice(clean, then_open + 1, then_end - 1);
        let Some(first) = fullmatch(&[&fpat], 0, first_text) else { continue };
        let (var, fvalue, label) = (
            grp(first_text, &first, 1).unwrap().to_vec(),
            grp(first_text, &first, 2).unwrap().to_vec(),
            grp(first_text, &first, 3).unwrap().to_vec(),
        );
        let rest_text = slice(clean, then_end, part.end);
        let Some(rest) = re(&format!(r"\s*{}\s*=\s*({NUM})\s*;\s*if\s*\(", esc(&var))).match_at(rest_text, 0) else { continue };
        let rvalue = grp(rest_text, &rest, 1).unwrap().to_vec();
        let second_open = then_end + rest[1].unwrap() - 1;
        let Some(second_end) = close_paren(clean, second_open) else { continue };
        let Some(block) = re(r"\s*\{").match_at(slice(clean, second_end, part.end), 0) else { continue };
        let block_open = second_end + block[1].unwrap() - 1;
        let Some(block_end) = close(clean, block_open, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(slice(clean, block_end, part.end), 0).is_some() {
            continue;
        }
        let cpat = cs(&format!(r"\s*{}\s*:\s*({IDENT})\(([^;{{}}]*)\)\s*;\s*", esc(&label)));
        let call_text = slice(clean, block_open + 1, block_end - 1);
        let Some(call) = fullmatch(&[&cpat], 0, call_text) else { continue };
        if re(r"/[*/]|#").search(slice(source, hs, block_end), 0).is_some() {
            continue;
        }
        let tokens_text = slice(clean, second_open + 1, block_end);
        let mut blocked = false;
        for m in re(r"\b[A-Za-z_]\w*\b").find_all(tokens_text) {
            let token = &tokens_text[m[0].unwrap()..m[1].unwrap()];
            let ts = t(token);
            if !["M2C_FIELD", "u8", "u16", "s32"].contains(&ts.as_str()) && defined(macros, &esc(token)) {
                blocked = true;
                break;
            }
        }
        if blocked {
            continue;
        }
        let body = part.body();
        if re(&format!(r"\bgoto\s+{}\s*;", esc(&label))).find_all(body).len() != 1
            || re(&format!(r"\b{}\b", esc(&var))).find_all(body).len() != 4
            || re(&format!(r"&&\s*{}\b", esc(&label))).search(body, 0).is_some()
            || defined(macros, &format!("(?:{}|{})", esc(&var), esc(&label)))
        {
            continue;
        }
        let decl = finditer(
            &re_m(&format!(r"^[ \t]*(?:s32|int|M2C_UNK)\s+{}\s*;[ \t]*\n", esc(&var))),
            slice(clean, part.opening, part.end),
            0,
            part.end.saturating_sub(part.opening),
        );
        if decl.len() != 1 {
            continue;
        }
        let dtext = slice(slice(clean, part.opening, part.end), decl[0][0].unwrap(), decl[0][1].unwrap());
        if number(&fvalue)? > 127 || number(&rvalue)? > 127 {
            continue;
        }
        if t(dtext).contains("M2C_UNK") && re(r"\btypedef\s+s32\s+M2C_UNK\s*;").search(macros, 0).is_none() {
            continue;
        }
        let args = split_top_level(grp(call_text, &call, 2).unwrap());
        let positions: Vec<usize> = args.iter().enumerate().filter(|(_, a)| strip(a) == &var[..]).map(|(i, _)| i).collect();
        if positions.len() != 1 {
            continue;
        }
        let line = rfind_ch(source, '\n', 0, hs).map_or(0, |p| p + 1);
        let before = slice(source, line, hs);
        let indent: Text = before.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let field = slice(source, he + fields[0][0].unwrap(), he + fields[0][1].unwrap());
        let guard = slice(source, second_open + 1, second_end - 1);
        let (sa, ea) = (block_open + 1 + call[4].unwrap(), block_open + 1 + call[5].unwrap());
        let call_args = split_top_level(slice(source, sa, ea));
        let callee = grp(call_text, &call, 1).unwrap();
        let mut labels = vec![];
        for v in std::iter::once(key).chain(low..high) {
            let mut l = indent.clone();
            l.extend(cs(&format!("case {v:#x}:")));
            labels.push(l);
        }
        let mut rep: Text = cs("switch (");
        let join = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
        rep.extend_from_slice(field);
        rep.extend(cs(") {\n"));
        rep.extend(labels.join(&'\n'));
        let ind = &indent[..];
        let sp4 = cs("    ");
        let sp8 = cs("        ");
        let e1 = emit(callee, &call_args, positions[0], &fvalue)?;
        let e2 = emit(callee, &call_args, positions[0], &rvalue)?;
        rep.extend(join(&[
            &cs("\n"), ind, &sp4, &e1, &cs("\n"), ind, &sp4, &cs("break;\n"), ind, &cs("default:\n"), ind, &sp4, &cs("if ("), guard,
            &cs(") {\n"), ind, &sp8, &e2, &cs("\n"), ind, &sp4, &cs("}\n"), ind, &sp4, &cs("break;\n"), ind, &cs("}"),
        ]));
        let edits: Vec<Edit> = vec![(part.opening + decl[0][0].unwrap(), part.opening + decl[0][1].unwrap(), vec![]), (hs, block_end, rep)];
        out.push((FAMILY.to_string(), edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    Ok(out)
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name, asm, header).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_guard_call_switch.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let header = a.get(3).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            Some(match variants(&text(a[0]), &text(a[1]), &asm, &header) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])),
            })
        }
        _ => None,
    }
}
