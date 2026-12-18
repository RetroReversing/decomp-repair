//! Rust-only repair: IDO `-O1` gives every declared local a frame home, so word `register` locals that only ever hold a
//! byte, and `register` temporaries that only carry call results into a `return` sum, make the frame larger than the
//! target's.
//!
//! A 125-instruction N64 flood fill (IDO 5.3 `-O1 -mips1 -G 0`) stayed at 35 after every search: all 125 instructions
//! right but the frame `-0x60` against the target's `-0x48`, so every stack offset was 0x18 off. Its saved best had m2c's
//! shape, `register s32 t; t = a + 3; t &= 0xFF;` for four byte values and `register s32 r1 = f(..) & 0xFF;` for three of
//! four recursive calls, summed in `return ((f(..) + ((r3 + r2) + r1)) + 1) & 0xFF;`. Measured (one function, the exact
//! judge): an unused `register s32` local grows the frame by 8, an unused `register u8` local by nothing (the frame
//! had room for a byte), so the homes follow each local's declared width (hypothesis: ugen reserves a home for every
//! declared local, `register` or not). Two edits, each no better alone, make the frame `-0x48`:
//! - **byte register locals**: each word `register` local whose every assignment is followed by `x &= 0xFF;` declared
//!   `u8`, the masks dropped (`ido_register_byte_narrow`);
//! - **the call sum folded**: the temporaries written as their calls inside the `return`, the outer `& 0xFF` dropped
//!   and the function returning `u8` (`ido_register_call_sum_fold`). IDO keeps the call results in `$s4..$s6` itself.
//!   The order IDO evaluates a sum of calls in decides the call order, so the sum is offered three ways: each
//!   temporary replaced in place; the temporaries first in the order the sum names them, then the other terms
//!   (`f3 + f2 + f1 + f4 + 1`, the one that matched); and the temporaries in the order they were assigned.
//! Together (`ido_register_byte_frame`) they gave 60 on that function, worse than 35, until two neutral retypes made it
//! 0: the `s32` grid parameter as rows (`int_param_row_array`) and the `s32` map global as a record pointer
//! (`word_global_record_pointer`). `ido_register_byte_frame_retyped` offers all four as one child, so a search that
//! only takes improving steps still reaches it (docs/learnings/function/ido-flood-fill-byte-register-frame.md).
//!
//! Every child computes the same values: a byte local masked straight after each assignment holds the same byte, and
//! a call to the function itself returns the byte its `& 0xFF` kept once it returns `u8`. The fold declines when the
//! header names the function (its prototype would disagree), when another `return` returns more than a byte literal,
//! or when a temporary is named anywhere but its one assignment and the sum.
use super::csource::blank;
use super::int_param_row_array::{close_paren, parameters, unwrap, word_hits};
use super::integer_repair_support::view;
use super::{cs, int_param_row_array, word_global_record_pointer, RustRepairMeta};

type Text = Vec<char>;
type Edit = (usize, usize, String);
const FRAME: &str = "ido_register_byte_frame";
const NARROW: &str = "ido_register_byte_narrow";
const FOLD: &str = "ido_register_call_sum_fold";
const RETYPED: &str = "ido_register_byte_frame_retyped";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FRAME,
    families: &[FRAME, NARROW, FOLD, RETYPED],
    needs: &["source", "name", "header"],
    order: 142,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const WORD: [&str; 6] = ["s32", "int", "u32", "unsigned", "unsigned int", "signed int"];

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && !t.as_bytes()[0].is_ascii_digit() && t.bytes().all(is_word_char)
}

fn byte_mask(t: &str) -> bool {
    matches!(t.trim(), "0xFF" | "0xff" | "0XFF" | "255")
}

fn small_literal(t: &str) -> bool {
    let t = t.trim();
    let value = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) {
        t.parse().ok()
    } else {
        None
    };
    value.is_some_and(|v| v <= 0xFF)
}

/// A local declared alone at the top of the body: `[register] TYPE NAME;`, with the span of its whole line.
struct Local {
    name: String,
    kind: String,
    line: (usize, usize),
    type_span: (usize, usize),
}

fn locals(clean: &str, opening: usize, end: usize) -> Vec<Local> {
    let mut out = vec![];
    let mut at = opening + 1;
    while at < end {
        let line_end = clean[at..end].find('\n').map_or(end, |p| at + p);
        let line = &clean[at..line_end];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            at = line_end + 1;
            continue;
        }
        let Some(decl) = trimmed.strip_suffix(';') else { break };
        if decl.contains(['=', '(', '{', '}']) {
            break;
        }
        let words: Vec<&str> = decl.split_whitespace().collect();
        let skip = usize::from(words.first() == Some(&"register"));
        let simple = words.len() >= skip + 2 && words.iter().all(|w| ident(w));
        // (`;` alone, an empty statement, has no words: the declarations end there too; indexing it panicked)
        if words.is_empty() || ["return", "goto", "break", "continue"].contains(&words[0]) {
            break;
        }
        if simple {
            let kind = words[skip..words.len() - 1].join(" ");
            let mut type_start = at + (line.len() - line.trim_start().len());
            if skip == 1 {
                type_start += "register".len();
                type_start += clean[type_start..].len() - clean[type_start..].trim_start().len();
            }
            let name = words[words.len() - 1].to_string();
            let type_end = clean[..at + line.rfind(name.as_str()).unwrap_or(0)].trim_end().len();
            out.push(Local { name, kind, line: (at, (line_end + 1).min(end)), type_span: (type_start, type_end) });
        }
        at = line_end + 1;
    }
    out
}

/// The statement that starts at the first non-space character after `from`: (start, end just past its `;`).
fn next_statement(clean: &str, from: usize, end: usize) -> Option<(usize, usize)> {
    let start = from + (clean[from..end].len() - clean[from..end].trim_start().len());
    let semi = start + clean[start..end].find(';')?;
    Some((start, semi + 1))
}

/// The start of the line holding `at` when only spaces stand before it on that line, else `at`.
fn line_start(clean: &str, at: usize) -> usize {
    let start = clean[..at].rfind('\n').map_or(0, |p| p + 1);
    if clean[start..at].trim().is_empty() { start } else { at }
}

/// The end of the line holding `end - 1` (past its newline) when only spaces follow on that line, else `end`.
fn line_end(clean: &str, end: usize) -> usize {
    let stop = clean[end..].find('\n').map_or(clean.len(), |p| end + p);
    if clean[end..stop].trim().is_empty() { (stop + 1).min(clean.len()) } else { end }
}

/// The narrowing edits: every word local whose each assignment is followed by its byte mask.
fn narrow_edits(clean: &str, opening: usize, end: usize, declared: &[Local]) -> Vec<Edit> {
    let mut edits = vec![];
    for local in declared {
        if !WORD.contains(&local.kind.as_str()) {
            continue;
        }
        let name = local.name.as_str();
        let hits = word_hits(clean, name, local.line.1, end);
        let mut masks: Vec<(usize, usize)> = vec![];
        let mut ok = true;
        let mut assignments = 0;
        for &hit in &hits {
            if masks.iter().any(|&(s, e)| s <= hit && hit < e) {
                continue;
            }
            let before = clean[..hit].trim_end();
            let after = clean[hit + name.len()..].trim_start();
            if before.ends_with('&') || before.ends_with("++") || before.ends_with("--") || after.starts_with("++") || after.starts_with("--") {
                ok = false;
                break;
            }
            let compound = ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="].iter().any(|op| after.starts_with(op));
            let assign = after.starts_with('=') && !after.starts_with("==");
            if compound {
                ok = false;
                break;
            }
            if !assign {
                continue;
            }
            let statement_head = before.ends_with(';') || before.ends_with('{') || before.ends_with('}');
            let Some((_, stop)) = next_statement(clean, hit, end) else { ok = false; break };
            let Some(mask) = next_statement(clean, stop, end) else { ok = false; break };
            let text: String = clean[mask.0..mask.1].split_whitespace().collect();
            let masked = text == format!("{name}&=0xFF;") || text == format!("{name}&=0xff;") || text == format!("{name}&=255;")
                || text == format!("{name}={name}&0xFF;") || text == format!("{name}={name}&255;");
            if !statement_head || !masked || clean[hit..stop].contains(['{', '}']) {
                ok = false;
                break;
            }
            masks.push(mask);
            assignments += 1;
        }
        if !ok || assignments == 0 || clean[opening..end].contains("volatile") {
            continue;
        }
        edits.push((local.type_span.0, local.type_span.1, "u8".to_string()));
        for (s, e) in masks {
            edits.push((line_start(clean, s), line_end(clean, e), String::new()));
        }
    }
    edits
}

/// The top-level `+` operands of `text`, each sum in parentheses opened into its own operands.
fn flatten(text: &str, out: &mut Vec<String>) -> bool {
    let text = unwrap(text);
    let mut parts = vec![];
    let (mut depth, mut last) = (0i32, 0usize);
    let b = text.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'+' if depth == 0 => {
                if text[..i].trim().is_empty() || b.get(i + 1) == Some(&b'+') || (i > 0 && b[i - 1] == b'+') {
                    return false;
                }
                parts.push(&text[last..i]);
                last = i + 1;
            }
            b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^' | b'<' | b'>' | b'?' | b'=' | b'!' | b',' | b'~' if depth == 0 => return false,
            _ => {}
        }
    }
    parts.push(&text[last..]);
    if parts.len() == 1 {
        let t = parts[0].trim();
        out.push(t.to_string());
        return true;
    }
    parts.iter().all(|p| flatten(p, out))
}

/// `NAME(...)` with nothing after its closing parenthesis: the callee's name.
fn call_name(t: &str) -> Option<&str> {
    let t = t.trim();
    let open = t.find('(')?;
    let callee = t[..open].trim();
    (ident(callee) && close_paren(t, open) == Some(t.len())).then_some(callee)
}

/// The fold: (edits for the declarations, assignments and return type, and the return expressions in three orders).
fn fold(clean: &str, name: &str, opening: usize, end: usize, declared: &[Local], header: &str) -> Option<(Vec<Edit>, (usize, usize), Vec<String>)> {
    if !word_hits(header, name, 0, header.len()).is_empty() {
        return None;
    }
    // the return type: the words before the name in the definition
    let (p_start, _) = parameters(clean, opening)?;
    let head = clean[..p_start - 1].trim_end();
    let head = head.strip_suffix(name)?;
    let type_from = head.rfind([';', '}', '\n', '/']).map_or(0, |p| p + 1);
    let return_type = head[type_from..].split_whitespace().collect::<Vec<_>>().join(" ");
    if !WORD.contains(&return_type.as_str()) {
        return None;
    }
    let returns: Vec<(usize, usize)> = word_hits(clean, "return", opening, end)
        .into_iter()
        .filter_map(|r| clean[r..end].find(';').map(|p| (r, r + p + 1)))
        .collect();
    let mut target = None;
    for &(r, stop) in &returns {
        let expr = clean[r + 6..stop - 1].trim();
        if expr.is_empty() || small_literal(unwrap(expr)) {
            continue;
        }
        if target.is_some() {
            return None;
        }
        target = Some((r, stop, expr.to_string()));
    }
    let (r, stop, expr) = target?;
    // `(SUM) & 0xFF`
    let expr = unwrap(&expr);
    let amp = {
        let (mut depth, mut found) = (0i32, None);
        for (i, c) in expr.bytes().enumerate() {
            match c {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b'&' if depth == 0 => {
                    if found.is_some() || expr.as_bytes().get(i + 1) == Some(&b'&') || (i > 0 && expr.as_bytes()[i - 1] == b'&') {
                        return None;
                    }
                    found = Some(i);
                }
                _ => {}
            }
        }
        found?
    };
    if !byte_mask(&expr[amp + 1..]) {
        return None;
    }
    let sum = expr[..amp].trim();
    let mut terms = vec![];
    if !flatten(sum, &mut terms) {
        return None;
    }
    // the temporaries: terms that are locals assigned once, `t = CALL & 0xFF;`, in the statements just before the return
    let mut temps: Vec<(String, usize, (usize, usize), String)> = vec![]; // (name, term index, statement, replacement)
    for (k, term) in terms.iter().enumerate() {
        let Some(local) = declared.iter().find(|l| l.name == *term) else { continue };
        if !WORD.contains(&local.kind.as_str()) {
            return None;
        }
        let hits = word_hits(clean, term, local.line.1, end);
        if hits.len() != 2 || !(r..stop).contains(&hits[1]) {
            return None;
        }
        let at = hits[0];
        let before = clean[..at].trim_end();
        if !(before.ends_with(';') || before.ends_with('{') || before.ends_with('}')) {
            return None;
        }
        let (_, s_end) = next_statement(clean, at, end)?;
        let statement = clean[at + term.len()..s_end - 1].trim();
        let value = unwrap(statement.strip_prefix('=')?.trim_start());
        let amp = value.rfind('&')?;
        if !byte_mask(&value[amp + 1..]) || value[..amp].ends_with('&') {
            return None;
        }
        let call = unwrap(&value[..amp]);
        let callee = call_name(call)?;
        let replacement = if callee == name { call.to_string() } else { format!("({call} & 0xFF)") };
        temps.push((term.clone(), k, (at, s_end), replacement));
    }
    if temps.is_empty() {
        return None;
    }
    // the assignments stand together, straight before the return
    let mut by_place = temps.clone();
    by_place.sort_by_key(|t| t.2 .0);
    let mut cursor = by_place[0].2 .0;
    for t in &by_place {
        if clean[cursor..t.2 .0].trim() != "" {
            return None;
        }
        cursor = t.2 .1;
    }
    if clean[cursor..r].trim() != "" {
        return None;
    }
    // other terms: calls or literals
    if terms.iter().enumerate().any(|(k, t)| !temps.iter().any(|x| x.1 == k) && call_name(t).is_none() && !small_literal(t) && !ident(t)) {
        return None;
    }
    let replaced = |k: usize| temps.iter().find(|x| x.1 == k).map(|x| x.3.clone()).unwrap_or_else(|| terms[k].clone());
    let mut orders = vec![];
    // in place
    let mut in_place = unwrap(sum).to_string();
    for t in &temps {
        let hit = word_hits(&in_place, &t.0, 0, in_place.len())[0];
        in_place.replace_range(hit..hit + t.0.len(), &t.3);
    }
    orders.push(in_place);
    let others: Vec<usize> = (0..terms.len()).filter(|&k| !temps.iter().any(|x| x.1 == k)).collect();
    let calls: Vec<usize> = others.iter().copied().filter(|&k| !small_literal(&terms[k])).collect();
    let literals: Vec<usize> = others.iter().copied().filter(|&k| small_literal(&terms[k])).collect();
    let named: Vec<usize> = temps.iter().map(|t| t.1).collect();
    let assigned: Vec<usize> = by_place.iter().map(|t| t.1).collect();
    for first in [named, assigned] {
        let order: Vec<String> = first.iter().chain(&calls).chain(&literals).map(|&k| replaced(k)).collect();
        orders.push(order.join(" + "));
    }
    let mut edits: Vec<Edit> = vec![];
    for t in &temps {
        let local = declared.iter().find(|l| l.name == t.0)?;
        edits.push((local.line.0, local.line.1, String::new()));
        edits.push((line_start(clean, t.2 .0), line_end(clean, t.2 .1), String::new()));
    }
    let type_start = type_from + (head[type_from..].len() - head[type_from..].trim_start().len());
    edits.push((type_start, head.trim_end().len(), "u8".to_string()));
    Some((edits, (r, stop), orders))
}

fn apply(source: &str, edits: &[Edit]) -> Option<String> {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| (e.0, e.1));
    for pair in sorted.windows(2) {
        if pair[0].1 > pair[1].0 {
            return None;
        }
    }
    let mut out = source.to_string();
    for (s, e, r) in sorted.iter().rev() {
        out.replace_range(*s..*e, r);
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !source.iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let name_text: String = name.iter().collect();
    let header_text: String = blank(header).iter().collect();
    let (opening, end) = (part.opening, part.end);
    if src[opening..end] != clean[opening..end] {
        return vec![];
    }
    let declared = locals(&clean, opening, end);
    let narrow = narrow_edits(&clean, opening, end, &declared);
    let folded = fold(&clean, &name_text, opening, end, &declared, &header_text);
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |family: &str, child: Option<String>, out: &mut Vec<(Text, Text)>| {
        if let Some(child) = child {
            let child = cs(&child);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(family), child));
            }
        }
    };
    if !narrow.is_empty() {
        push(NARROW, apply(&src, &narrow), &mut out);
    }
    if let Some((edits, (r, stop), orders)) = &folded {
        for order in orders {
            let mut fold_edits = edits.clone();
            fold_edits.push((*r, *stop, format!("return {order};")));
            push(FOLD, apply(&src, &fold_edits), &mut out);
            if narrow.is_empty() {
                continue;
            }
            let both: Vec<Edit> = fold_edits.iter().chain(&narrow).cloned().collect();
            let Some(child) = apply(&src, &both) else { continue };
            push(FRAME, Some(child.clone()), &mut out);
            let mut retyped = cs(&child);
            let mut changed = false;
            for step in [int_param_row_array::variants, word_global_record_pointer::variants] {
                if let Some((_, next)) = step(&retyped, name, header).into_iter().next() {
                    retyped = next;
                    changed = true;
                }
            }
            if changed {
                push(RETYPED, Some(retyped.iter().collect()), &mut out);
            }
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "ido_register_byte_frame.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern s32 D_800E1F30;
s32 func_8003F300(s32 arg0, u8 arg1, u8 arg2, u8 arg3, u8 arg4)
{
  register unsigned int temp_t4;
  register s32 temp_t9;
  register s32 temp_s2;
  register s32 temp_s3;
  register s32 temp_s4;
  register s32 temp_s5;
  register s32 temp_s6;
  temp_s2 = arg3 + 3;
  temp_s2 &= 0xFF;
  temp_s3 = arg4 + 3;
  temp_s3 &= 0xFF;
  if ((((arg1 < arg3) || (temp_s2 < arg1)) || (arg2 < arg4)) || (temp_s3 < arg2))
  {
    return 0;
  }
  temp_t4 = arg1 - arg3;
  temp_t4 &= 0xFF;
  temp_t9 = arg2 - arg4;
  temp_t9 &= 0xFF;
  if (((*((s8 *) ((arg0 + (temp_t4 * 4)) + temp_t9))) == 0) && ((*((u8 *) (D_800E1F30 + ((arg1 + ((arg2 & 0xFFFFFFFF) * 0xA)) * 3)))) == 7))
  {
    *((u8 *) ((arg0 + (temp_t4 * 4)) + temp_t9)) = 1;
    temp_s6 = func_8003F300(arg0, arg1, arg2 - 1, arg3, arg4) & 0xFF;
    temp_s5 = func_8003F300(arg0, arg1 + 1, arg2, arg3, arg4) & 0xFF;
    temp_s4 = func_8003F300(arg0, arg1 - 1, arg2, arg3, arg4) & 0xFF;
    return ((func_8003F300(arg0, arg1, arg2 + 1, arg3, arg4) + ((temp_s4 + temp_s5) + temp_s6)) + 1) & 0xFF;
  }
  return 0;
}
";

    /// The child that matched: every word register byte local narrowed, the calls summed in the `return`.
    const MATCHED: &str = "typedef struct { u8 f0; u8 f1; u8 f2; } D_800E1F30_Rec;
extern D_800E1F30_Rec *D_800E1F30;
u8 func_8003F300(s8 (*arg0)[4], u8 arg1, u8 arg2, u8 arg3, u8 arg4)
{
  register u8 temp_t4;
  register u8 temp_t9;
  register u8 temp_s2;
  register u8 temp_s3;
  temp_s2 = arg3 + 3;
  temp_s3 = arg4 + 3;
  if ((((arg1 < arg3) || (temp_s2 < arg1)) || (arg2 < arg4)) || (temp_s3 < arg2))
  {
    return 0;
  }
  temp_t4 = arg1 - arg3;
  temp_t9 = arg2 - arg4;
  if (((arg0[temp_t4][temp_t9]) == 0) && ((D_800E1F30[arg1 + ((arg2 & 0xFFFFFFFF) * 0xA)].f0) == 7))
  {
    arg0[temp_t4][temp_t9] = 1;
    return func_8003F300(arg0, arg1 - 1, arg2, arg3, arg4) + func_8003F300(arg0, arg1 + 1, arg2, arg3, arg4) + func_8003F300(arg0, arg1, arg2 - 1, arg3, arg4) + func_8003F300(arg0, arg1, arg2 + 1, arg3, arg4) + 1;
  }
  return 0;
}
";

    fn children(source: &str, header: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("func_8003F300"), &cs(header))
            .into_iter()
            .map(|(f, c)| (f.into_iter().collect(), c.into_iter().collect()))
            .collect()
    }

    #[test]
    fn an_empty_statement_after_the_locals_is_not_a_panic() {
        // An error report: `;` alone among the declarations indexed an empty word list.
        let source = SOURCE.replace("  register s32 temp_s6;\n", "  register s32 temp_s6;\n  ;\n");
        let _ = children(&source, "");
        let _ = children("void func_8003F300(void)\n{\n  ;\n}\n", "");
    }

    #[test]
    fn the_retyped_child_is_the_match() {
        let got = children(SOURCE, "typedef unsigned char u8;");
        let families: Vec<&str> = got.iter().map(|(f, _)| f.as_str()).collect();
        assert!(families.contains(&NARROW) && families.contains(&FOLD) && families.contains(&FRAME), "{families:?}");
        assert!(got.iter().any(|(f, c)| f == RETYPED && c == MATCHED), "{:#?}", got.iter().filter(|(f, _)| f == RETYPED).collect::<Vec<_>>());
    }

    #[test]
    fn narrow_alone_keeps_the_calls() {
        let got = children(SOURCE, "");
        let narrow = &got.iter().find(|(f, _)| f == NARROW).unwrap().1;
        assert!(narrow.contains("register u8 temp_t4;\n  register u8 temp_t9;\n  register u8 temp_s2;"));
        assert!(narrow.contains("register s32 temp_s4;"));
        assert!(!narrow.contains("&= 0xFF"));
        let folds: Vec<&String> = got.iter().filter(|(f, _)| f == FOLD).map(|(_, c)| c).collect();
        assert_eq!(folds.len(), 3);
        assert!(folds[0].contains(
            "return (func_8003F300(arg0, arg1, arg2 + 1, arg3, arg4) + ((func_8003F300(arg0, arg1 - 1, arg2, arg3, arg4) + func_8003F300(arg0, arg1 + 1, arg2, arg3, arg4)) + func_8003F300(arg0, arg1, arg2 - 1, arg3, arg4))) + 1;"
        ), "{}", folds[0]);
        assert!(folds.iter().all(|c| c.starts_with("extern s32 D_800E1F30;\nu8 func_8003F300(s32 arg0") && !c.contains("temp_s6")));
    }

    #[test]
    fn declines_what_would_change_the_values() {
        // the function's prototype in the header, a wider return elsewhere, a temporary read twice, a mask that waits
        assert!(children(SOURCE, "s32 func_8003F300(s32, u8, u8, u8, u8);").iter().all(|(f, _)| f == NARROW));
        for (from, to) in [
            ("  return 0;\n}\n", "  return 300;\n}\n"),
            ("+ temp_s6)) + 1) & 0xFF;", "+ temp_s6)) + temp_s6) & 0xFF;"),
            ("+ 1) & 0xFF;", "+ 1) & 0x7F;"),
            ("    temp_s5 = func_8003F300", "    arg1++;\n    temp_s5 = func_8003F300"),
        ] {
            let got = children(&SOURCE.replace(from, to), "");
            assert!(got.iter().all(|(f, _)| f == NARROW), "{from} => {to}: {:?}", got.iter().map(|(f, _)| f).collect::<Vec<_>>());
        }
        let late = SOURCE.replace("  temp_s2 &= 0xFF;\n  temp_s3 = arg4 + 3;", "  temp_s3 = arg4 + 3;\n  temp_s2 &= 0xFF;");
        let narrowed = children(&late, "").into_iter().find(|(f, _)| f == NARROW).unwrap().1;
        assert!(narrowed.contains("register s32 temp_s2;") && narrowed.contains("register s32 temp_s3;"));
        assert!(narrowed.contains("register u8 temp_t4;") && narrowed.contains("  temp_s2 &= 0xFF;"));
    }
}
