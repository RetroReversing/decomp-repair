//! measured_kmc_relocated_fields.py: recover direct relocations and pointer typing from measured KMC field accesses.
//! Public: [`variants`]`(source, name, header, rows, resolve)`; `rows` are `(tag, left, right)`; `resolve` is Python's callable
//! symbol -> address (`None`: not given). `None` (`ni`) only where the Python raises (`integer` of a number it rejects,
//! `normalized_integer_lines` on a non-ASCII hex digit) or reads numbers this port does not (beyond an `i128`).
use super::csource::{blank, rfind_str};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, slice};
use super::wave31a_util::{count_sub, replace_sub};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn replace_first(t: &[char], old: &[char], new: &[char]) -> Text {
    for i in 0..t.len() {
        if t[i..].starts_with(old) {
            let mut out = t[..i].to_vec();
            out.extend_from_slice(new);
            out.extend_from_slice(&t[i + old.len()..]);
            return out;
        }
    }
    t.to_vec()
}

const PTR: &str = "
    M2C_FIELD(M2C_FIELD(&@base, void **, @offset), s8 *, 0x2E) = 1;
    M2C_FIELD(M2C_FIELD(&@base, void **, @offset), s8 *, 0x2F) = (s8) ((s32) M2C_FIELD(@arg, s32 *, 0x90) / 2);
";
const BYTE: &str = "
    s32 @value;
    if ((u8) M2C_FIELD(&@base, u8 *, @offset) >= 2U) {
        @value = M2C_FIELD(@arg, s32 *, 0xC);
        if (!(@value & 6)) { M2C_FIELD(@arg, s32 *, 0xC) = (s32) (@value | 2); }
    } else { M2C_FIELD(&@base, u8 *, @offset) = (u8) (M2C_FIELD(&@base, u8 *, @offset) + 1); }
";
const SWAP: &str = "
    s32 @value;
    M2C_FIELD(&@base, s32 *, @first) = (s32) M2C_FIELD(&@base, s32 *, @second);
    @value = M2C_FIELD(&@base, s32 *, @first);
    M2C_FIELD(&@base, s32 *, @second) = @value;
";
const ADDRESS: &str = "
    return M2C_FIELD(&@base, s32 *, @offset) + ((M2C_FIELD((M2C_FIELD(&@base, s32 *, @offset) + (@arg & 0xFFFF)), u8 *, 0x32) * 0x28) + 0x44);
";

/// `variants(source, name, header, rows, resolve=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    if !(10..=16).contains(&rows.len()) {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|x| *x != 0) else { return none };
    part.end = end;
    if re(r"\bvolatile\b").search(part.body(), 0).is_some() {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let mut symbols: Vec<Text> = vec![];
    for m in re(&format!(r"%hi\(({IDENT})\)")).find_all(&target) {
        let g = slice(&target, m[2].unwrap(), m[3].unwrap()).to_vec();
        if !symbols.contains(&g) {
            symbols.push(g);
        }
    }
    let draft_text = collapse(part.body());
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend(blank(header));
    let start = part.opening + 1;
    let signature = slice(&part.clean, 0, part.opening).to_vec();
    let has = |a: &str, b: &str| changes.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b));
    let in_target = |s: &str| count_sub(&target, &cs(s)) > 0;

    let alias = |symbol: &[char], base: &[char], offset: &[char]| -> Option<bool> {
        let (original, resolved) = (resolve(base), resolve(symbol));
        let (Some(o), Some(r)) = (original, resolved) else { return Some(false) };
        if o + integer(offset)? != r {
            return Some(false);
        }
        Some(re(&format!(r"\b{}\b", e(symbol))).search(&context, 0).is_none())
    };
    let sig_for = |tail: &str| re(&format!(r"\b{}\s*$", tail)).search(&signature, 0);

    if symbols.len() == 1 {
        let sh = shape(PTR, &["offset"]);
        if let Some(draft) = sh.match_at(&draft_text, 0) {
            let d = |k: &str| group(&draft_text, &draft, sh.names[k]).to_vec();
            let symbol = symbols[0].clone();
            let sym = st(&symbol);
            let sig = sig_for(&format!(r"void {}\(void \*{}\)", e(name), st(&d("arg"))));
            let Some(sig) = sig else { return none };
            if !alias(&symbol, &d("base"), &d("offset"))? || !has(&format!("lui $a0, %hi({sym})"), "") || !in_target("sb $v0, 47($a0)") {
                return none;
            }
            let expression = cs(&format!("M2C_FIELD(&{}, void **, {})", st(&d("base")), st(&d("offset"))));
            let body = slice(source, start, part.end - 1);
            if count_sub(body, &expression) != 2 {
                return none;
            }
            let fixed = edit(
                source,
                &[(sig[0].unwrap(), sig[0].unwrap(), cs(&format!("extern void *{sym};\n\n"))), (start, part.end - 1, replace_sub(body, &expression, &symbol))],
            );
            return Some(vec![("measured_relocated_pointer_reloads".to_string(), fixed)]);
        }
        let sh = shape(BYTE, &["offset"]);
        if let Some(draft) = sh.match_at(&draft_text, 0) {
            let d = |k: &str| group(&draft_text, &draft, sh.names[k]).to_vec();
            let symbol = symbols[0].clone();
            let sym = st(&symbol);
            if sig_for(&format!(r"void {}\(void \*{}\)", e(name), st(&d("arg")))).is_none()
                || !alias(&symbol, &d("base"), &d("offset"))?
                || !has(&format!("lui $at, %hi({sym})"), "")
                || !in_target("sltiu $v0, $v1, 2")
            {
                return none;
            }
            let expression = cs(&format!("M2C_FIELD(&{}, u8 *, {})", st(&d("base")), st(&d("offset"))));
            let body = slice(source, start, part.end - 1);
            if count_sub(body, &expression) != 3 {
                return none;
            }
            let pos = rfind_str(&signature, &cs(&format!("void {}", st(name))), signature.len());
            if pos < 0 {
                return None;
            }
            let pos = pos as usize;
            let fixed = edit(source, &[(pos, pos, cs(&format!("extern u8 {sym};\n\n"))), (start, part.end - 1, replace_sub(body, &expression, &symbol))]);
            return Some(vec![("measured_relocated_byte_branch".to_string(), fixed)]);
        }
    }
    if symbols.len() == 2 {
        let sh = shape(SWAP, &["first", "second"]);
        if let Some(draft) = sh.match_at(&draft_text, 0) {
            let d = |k: &str| group(&draft_text, &draft, sh.names[k]).to_vec();
            let (first, second) = (symbols[0].clone(), symbols[1].clone());
            let (f, s) = (st(&first), st(&second));
            let Some(sig) = sig_for(&format!(r"void {}\(void\)", e(name))) else { return none };
            if first == second
                || integer(&d("first"))? == integer(&d("second"))?
                || !alias(&first, &d("base"), &d("second"))?
                || !alias(&second, &d("base"), &d("first"))?
                || !has(&format!("lui $v0, %hi({f})"), "")
                || !in_target(&format!("sw $v1, %lo({f})($at)"))
            {
                return none;
            }
            let value = st(&d("value"));
            let body = format!("\n    s32 {value};\n\n    {value} = {s};\n    {s} = {f};\n    {f} = {value};\n");
            let fixed = edit(
                source,
                &[(sig[0].unwrap(), sig[0].unwrap(), cs(&format!("extern s32 {f};\nextern s32 {s};\n\n"))), (start, part.end - 1, cs(&body))],
            );
            return Some(vec![("measured_relocated_word_swap".to_string(), fixed)]);
        }
    }
    if symbols.len() == 1 {
        let sh = shape(ADDRESS, &["offset"]);
        if let Some(draft) = sh.match_at(&draft_text, 0) {
            let d = |k: &str| group(&draft_text, &draft, sh.names[k]).to_vec();
            let sig = sig_for(&format!(r"s32 {}\(s32 {}\)", e(name), st(&d("arg"))));
            if sig.is_none()
                || !alias(&symbols[0], &d("base"), &d("offset"))?
                || !has("", "addiu $v1, $v1, 68")
                || !in_target("addiu $v0, $v0, 68")
                || re(r"\b__repair_table_base\b").search(&context, 0).is_some()
            {
                return none;
            }
            let expression = cs(&format!("M2C_FIELD(&{}, s32 *, {})", st(&d("base")), st(&d("offset"))));
            let body = slice(source, start, part.end - 1);
            if count_sub(body, &expression) != 2 {
                return none;
            }
            let ex = st(&expression);
            let body = replace_first(
                body,
                &cs("return "),
                &cs(&format!("void *__repair_table_base;\n    __repair_table_base = {ex};\n    return ")),
            );
            let body = replace_first(&body, &cs(&format!("return {ex}")), &cs("return __repair_table_base"));
            return Some(vec![("measured_typed_table_base".to_string(), edit(source, &[(start, part.end - 1, body)]))]);
        }
    }
    none
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_relocated_fields.variants" => {
            if a.len() != 5 || a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none" && a[4] != "[]").then(|| {
                items(a[4])
                    .iter()
                    .map(|p| {
                        let q = items(p);
                        (text(q[0]), q[1].parse::<i128>().unwrap())
                    })
                    .collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
