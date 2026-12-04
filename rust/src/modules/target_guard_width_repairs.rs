//! target_guard_width_repairs.py: source candidates for measured guard, load, and integer-width differences.
//! The Python `variants(source, name, header, evidence)` takes `(repair function, witness)` pairs; a function object cannot cross
//! this boundary, so [`Evidence`] names each repair with its witness and [`variants`] runs them in order. `dispatch` answers each
//! repair under its own name: `target_guard_width_repairs.<repair>(source, name, header[, witness])` is Python's
//! `variants(source, name, header, [(<repair>, witness)])` (the repairs that ignore their witness take none). A witness symbol that
//! is not a plain identifier (Python interpolates it into a regex unescaped), a literal Python's `int` rejects (or beyond `i128`)
//! and an identifier search that finds nothing where Python indexes `None` are handed back (`None`, `ni`).
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find, sub_with};
use super::integer_repair_support::{edit, integer, IDENT, NUMBER, View};
use super::operand_lifetime_repairs::{escaped, in_scope};
use super::pattern_repairs::{close, close_paren, finditer, group, re, slice, slice_from, span, Edit};
use super::target_conversion_order_repairs::{context, local, plain, refs, result, statement, Data, F32, UNSIGNED, WORD};
use super::wave21a_util::encode;
use super::wave3_m_util::strip;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const HALF: &str = r"(?:u16|unsigned\s+short(?:\s+int)?)";
pub const BYTE: &str = r"(?:u8|unsigned\s+char)";
const SBYTE: &str = r"(?:s8|signed\s+char)";
const POINTER: &str = r"(?:const\s+)?(?:struct\s+)?[A-Za-z_]\w*";
const NONNULL: &str = r"([A-Za-z_]\w*)(?:\s*!=\s*(?:NULL|0))?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn scalar() -> String {
    format!(r"(?:{WORD}|{HALF}|{BYTE}|{SBYTE}|{F32}|short|s16)")
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn has(pattern: &str, t: &[char]) -> bool {
    re(pattern).search(t, 0).is_some()
}
fn matches_at(pattern: &str, t: &[char], pos: usize) -> bool {
    re(pattern).match_at(t, pos).is_some()
}
fn seen(data: &Data) -> Text {
    let mut t = data.header.clone();
    t.push('\n');
    t.extend_from_slice(slice(&data.part.clean, 0, data.part.opening));
    t
}

/// `_pointer_type(part, name, start=0)`.
pub fn pointer_type(part: &View, name: &[char], start: usize) -> Option<Text> {
    let region = slice(&part.clean, start, part.end);
    let found = re(&format!(r"\b({POINTER})\s*\*\s*{}\s*(?=[;,)])", st(name))).find_all(region);
    if found.len() == 1 {
        Some(group(region, &found[0], 1).to_vec())
    } else {
        None
    }
}

/// `_fields(data, ptr, fields)`.
pub fn fields_ok(data: &Data, ptr: &[char], fields: &[(Text, String)]) -> bool {
    let part = &data.part;
    let Some(typ) = pointer_type(part, ptr, 0) else { return false };
    let Some(record) = re(&format!(r"(?:const\s+)?struct\s+([A-Za-z_]\w*)\Z")).match_at(&typ, 0) else { return false };
    let record = group(&typ, &record, 1).to_vec();
    let hay = seen(data);
    let layouts = re(&format!(r"\bstruct\s+{}\s*\{{([^{{}}]+)\}}", st(&record))).find_all(&hay);
    if layouts.len() != 1 {
        return false;
    }
    let layout = group(&hay, &layouts[0], 1);
    fields.iter().all(|(name, kind)| has(&format!(r"(?:^|;)\s*{kind}\s+(?:{IDENT}\s*,\s*)*{}\s*(?=,|;)", st(name)), layout))
}

/// `nonnull_pointer(data, _witness, function_start=...)`.
pub fn nonnull_pointer(data: &Data, function_start: usize) -> Out {
    let part = &data.part;
    let body = part.body();
    for guard in re(&format!(r"\bif\s*\(\s*{NONNULL}\s*\)\s*\{{")).find_all(body) {
        let ptr = group(body, &guard, 1).to_vec();
        let p = st(&ptr);
        let opening = part.opening + guard[1].unwrap();
        let end = close(&part.clean, opening, '{', '}').filter(|&e| e != 0);
        let typ = pointer_type(part, &ptr, function_start);
        let (Some(typ), Some(end)) = (typ, end) else { continue };
        if escaped(body, &ptr) || has(&format!(r"\b(?:static|extern)\s+{POINTER}\s*\*\s*{p}\b"), body) {
            continue;
        }
        let inner = slice(&part.clean, opening + 1, end - 1);
        let hits = re(&format!(r"\b{p}\b(?=\s*->)")).find_all(inner);
        if hits.len() < 2 || re(&format!(r"\b{p}\b")).find_all(inner).len() != hits.len() {
            continue;
        }
        let head = slice(&part.clean, 0, opening);
        let Some(declared) = re(&format!(r"\b{}\s*\*\s*{p}\s*(?=[;,)])", esc(&typ))).search(head, 0) else { continue };
        let ds = declared[0].unwrap();
        if ds < function_start || (ds > part.opening && !in_scope(part, ds, opening)) {
            continue;
        }
        if has(r"\bcase\b|(?:^|[;{}])\s*\w+\s*:", inner) {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_body_pointer");
        let mut changes: Vec<Edit> = vec![(opening + 1, opening + 1, cs(&format!(" {} *{name} = {p}; ", st(&typ))))];
        for h in &hits {
            changes.push((opening + 1 + h[0].unwrap(), opening + 1 + h[1].unwrap(), cs(&name)));
        }
        return result("nonnull_guard_pointer_local", part, &changes);
    }
    vec![]
}

/// `fallthrough_float(data, _witness)`; `None` where Python indexes a missing match.
pub fn fallthrough_float(data: &Data) -> Option<Out> {
    let part = &data.part;
    let member = format!(r"{IDENT}\s*->\s*{IDENT}");
    let compare = format!(r"(?:{member}\s*(?:<=|>=|<|>)\s*{IDENT}|{IDENT}\s*(?:<=|>=|<|>)\s*{member})");
    let pattern = re(&format!(r"\bif\s*\(\s*({compare})\s*(&&|\|\|)\s*({compare})\s*\)\s*\{{"));
    let member_re = re(&member);
    let arrow = re(r"\s*->\s*");
    let clean = &part.clean;
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let end = close(clean, hit[1].unwrap() - 1, '{', '}').filter(|&e| e != 0);
        let one = group(clean, &hit, 1).to_vec();
        let two = group(clean, &hit, 3).to_vec();
        let join = group(clean, &hit, 2).to_vec();
        let first = member_re.search(&one, 0).map(|m| group(&one, &m, 0).to_vec())?;
        let second = member_re.search(&two, 0).map(|m| group(&two, &m, 0).to_vec())?;
        let split = |t: &[char]| -> Vec<Text> {
            let mut parts = vec![];
            let mut last = 0;
            for m in arrow.find_all(t) {
                parts.push(t[last..m[0].unwrap()].to_vec());
                last = m[1].unwrap();
            }
            parts.push(t[last..].to_vec());
            parts
        };
        let sp = split(&first);
        let (ptr, field_name) = (sp[0].clone(), sp[1].clone());
        let Some(end) = end else { continue };
        if !statement(part, hit[0].unwrap()) || matches_at(r"\s*else\b", slice_from(clean, end), 0) || split(&second) != vec![ptr.clone(), field_name.clone()] {
            continue;
        }
        let mut all = true;
        for (key, m) in [(&one, &first), (&two, &second)] {
            let stripped = sub_with(&re(&esc_member(m)), key, |_, _| vec![]);
            let id = re(IDENT).search(&stripped, 0).map(|x| group(&stripped, &x, 0).to_vec())?;
            if !local(data, &id, F32, hit[0].unwrap()) {
                all = false;
                break;
            }
        }
        if !all || !fields_ok(data, &ptr, &[(field_name.clone(), F32.to_string())]) {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_compare_field");
        let field = st(&first);
        let rep = |key: &[char], m: &[char]| st(&sub_with(&re(&esc_member(m)), key, |_, _| cs(&name)));
        let (left, right) = (rep(&one, &first), rep(&two, &second));
        let j = st(&join);
        let prefix = format!("{{ float {name} = {field}; if ({left} {j} ({name} = {field}, {right})) {{");
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let mut out = result("fallthrough_float_field_reload", part, &[(hs, he, cs(&prefix)), (end, end, cs(" }"))]);
        let label = fresh(&part.source, &data.header, "repair_compare_join");
        let predicate = fresh(&part.source, &data.header, "repair_compare_result");
        let conjunction = j == "&&";
        let short = if conjunction { format!("!({left})") } else { left.clone() };
        let explicit = format!(
            "{{ float {name} = {field}; int {predicate} = {}; if ({short}) goto {label}; {name} = {field}; {predicate} = {right}; {label}: if ({predicate}) {{",
            if conjunction { 0 } else { 1 }
        );
        out.extend(result("fallthrough_float_field_reload", part, &[(hs, he, cs(&explicit)), (end, end, cs(" }"))]));
        return Some(out);
    }
    Some(vec![])
}

/// A literal `str.replace` needle as a regex.
fn esc_member(m: &[char]) -> String {
    st(&escape(m))
}

/// `mask_literal(data, witnesses)`; `None` for a symbol that is not a plain identifier.
pub fn mask_literal(data: &Data, witnesses: &BTreeSet<(Text, i128)>) -> Option<Out> {
    let part = &data.part;
    let hay = seen(data);
    for (symbol, value) in witnesses {
        if !plain(symbol) {
            return None;
        }
        let s = st(symbol);
        let pattern = re(&format!(r"({IDENT})\s*(?:\|(?!\|)|&(?!&)|\^)\s*(\(\s*{UNSIGNED}\s*\)\s*&\s*{s})\b(?=\s*[);])"));
        if !has(&format!(r"\bextern\s+[^;{{}}]+\b{s}\s*;"), &hay) {
            continue;
        }
        if refs(part.body(), symbol) && has(&format!(r"\b{}\s+\**\s*{s}\s*(?=[;=,])", scalar()), part.body()) {
            continue;
        }
        for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end - 1) {
            if local(data, group(&part.clean, &hit, 1), WORD, hit[0].unwrap()) {
                let (a, b) = span(&hit, 2);
                let hex = if *value < 0 { format!("-{:07X}", -value) } else { format!("{:08X}", value) };
                return Some(result("resolved_high_bit_mask_literal", part, &[(a, b, cs(&format!("0x{hex}U")))]));
            }
        }
    }
    Some(vec![])
}

/// `normalized_mask_or(data, masks)`.
pub fn normalized_mask_or(data: &Data, masks: &BTreeSet<(i128, i128)>) -> Option<Out> {
    let part = &data.part;
    let clean = &part.clean;
    let pattern = re(&format!(
        r"\bif\s*\(\s*\(\s*({IDENT})\s*&\s*({NUMBER})\s*\)\s*\|(?!\|)\s*\(\s*({IDENT})\s*&\s*({NUMBER})\s*\)\s*\)"
    ));
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let (a, x, b, y) = (group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 3), group(clean, &hit, 4));
        let pair = (integer(x)?, integer(y)?);
        if !masks.contains(&pair) || !local(data, a, WORD, hit[0].unwrap()) || !local(data, b, WORD, hit[0].unwrap()) {
            continue;
        }
        let value = format!("if ((({} & {}) != 0) | (({} & {}) != 0))", st(a), st(x), st(b), st(y));
        return Some(result("normalize_masked_operands_before_or", part, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&value))]));
    }
    Some(vec![])
}

/// `unbiased_cursor(data, _witness)`.
pub fn unbiased_cursor(data: &Data) -> Out {
    let part = &data.part;
    let (clean, body) = (&part.clean, part.body());
    for lp in re(r"\bdo\s*\{").find_all(body) {
        let start = part.opening + 1 + lp[0].unwrap();
        let opening = part.opening + lp[1].unwrap();
        let end = close(clean, opening, '{', '}').filter(|&e| e != 0);
        let tail = end.and_then(|e| re(r"\s*while\s*\(").match_at(slice(clean, e, part.end), 0));
        let (Some(end), Some(tail)) = (end, tail) else { continue };
        if !statement(part, start) {
            continue;
        }
        let test_end = close_paren(clean, end + tail[1].unwrap() - 1).filter(|&e| e != 0);
        let finish = test_end.and_then(|t| re(r"\s*;").match_at(slice_from(clean, t), 0));
        let inner = slice(clean, opening + 1, end - 1);
        let (Some(test_end), Some(finish)) = (test_end, finish) else { continue };
        if has(r"\b(?:break|continue|goto|switch|for|while|do)\b|(?:^|[;{}])\s*\w+\s*:", inner) {
            continue;
        }
        if !has(&format!(r"\b{IDENT}\s*(?:\+=\s*{NUMBER}|\+\+)\s*;\s*$"), inner) {
            continue;
        }
        if re(&format!(r"\*\s*\([^;]*?{IDENT}\b[^;]*?\)\s*=|{IDENT}->\w+\s*=")).find_all(inner).len() < 2 {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_record_loop");
        let test = slice(&part.source, end + tail[1].unwrap(), test_end - 1).to_vec();
        let mut after = cs(" if (");
        after.extend(test);
        after.extend(cs(&format!(") goto {name}; }}")));
        return result("unbiased_record_cursor_backedge", part, &[(start, opening, cs(&format!("{{ {name}: "))), (end, test_end + finish[1].unwrap(), after)]);
    }
    vec![]
}

/// `embedded_flag(data, _witness)`.
pub fn embedded_flag(data: &Data) -> Out {
    let part = &data.part;
    let clean = &part.clean;
    let shape = re(&format!(
        r"(({IDENT})\s*=\s*([^;{{}}]+&\s*1[uU]?)\s*;)\s*if\s*\(\s*(\2)(?:\s*!=\s*0)?\s*\)"
    ));
    for hit in finditer(&shape, clean, part.opening + 1, part.end - 1) {
        let flag = group(clean, &hit, 2).to_vec();
        let f = st(&flag);
        let region = slice(clean, part.opening + 1, hit[0].unwrap());
        let Some(declaration) = re(&format!(r"\b{BYTE}\s+{f}\s*;")).search(region, 0) else { continue };
        let position = part.opening + 1 + declaration[0].unwrap();
        if !statement(part, hit[0].unwrap())
            || !in_scope(part, position, hit[0].unwrap())
            || escaped(part.body(), &flag)
            || re(&format!(r"\b{}\s+\**\s*{f}\b", scalar())).find_all(part.body()).len() != 1
        {
            continue;
        }
        let rhs = st(group(clean, &hit, 3));
        let (a, b) = span(&hit, 1);
        let (c, d) = span(&hit, 4);
        return result("byte_flag_assignment_in_test", part, &[(a, b, vec![]), (c, d, cs(&format!("({f} = {rhs})")))]);
    }
    vec![]
}

/// `null_immediate(data, values)`; `None` where Python raises.
pub fn null_immediate(data: &Data, values: &BTreeSet<i128>) -> Option<Out> {
    let part = &data.part;
    let clean = &part.clean;
    for guard in re(&format!(r"\bif\s*\(\s*{NONNULL}\s*\)\s*\{{")).find_all(part.body()) {
        let ptr = group(part.body(), &guard, 1).to_vec();
        let p = st(&ptr);
        let opening = part.opening + guard[1].unwrap();
        let start = part.opening + 1 + guard[0].unwrap();
        let end = close(clean, opening, '{', '}').filter(|&e| e != 0);
        let Some(end) = end else { continue };
        if !statement(part, start) || matches_at(r"\s*else\b", slice_from(clean, end), 0) {
            continue;
        }
        let body = slice(clean, opening + 1, end - 1);
        let Some(first) = re(&format!(r"\s*{p}->({IDENT})\s*=\s*[^;{{}}]+;")).match_at(body, 0) else { continue };
        let first_name = group(body, &first, 1).to_vec();
        let rest = slice_from(body, first[1].unwrap());
        let fields = re(&format!(r"\b{p}->({IDENT})\s*=\s*({NUMBER})\s*;")).find_all(rest);
        for value in values {
            let mut uses = vec![];
            for f in &fields {
                if integer(group(rest, f, 2))? == *value {
                    uses.push(f);
                }
            }
            let names: BTreeSet<Text> = uses.iter().map(|f| group(rest, f, 1).to_vec()).collect();
            if names.len() < 2 {
                continue;
            }
            let mut spec: Vec<(Text, String)> = vec![(first_name.clone(), format!(r"(?:{HALF}|s16|short)"))];
            spec.extend(uses.iter().map(|f| (group(rest, f, 1).to_vec(), BYTE.to_string())));
            if !fields_ok(data, &ptr, &spec) {
                continue;
            }
            let name = fresh(&part.source, &data.header, "repair_store_byte");
            let at = opening + 1 + first[1].unwrap();
            let mut changes: Vec<Edit> = vec![(start, opening, cs(&format!("{{ unsigned char {name}; if (({name} = {value}, {p}) != 0) ")))];
            for f in &uses {
                changes.push((at + f[4].unwrap(), at + f[5].unwrap(), cs(&name)));
            }
            changes.push((end, end, cs(" }")));
            return Some(result("null_guard_repeated_store_immediate", part, &changes));
        }
    }
    Some(vec![])
}

/// `split_seed(data, values)`; `None` where Python raises.
pub fn split_seed(data: &Data, values: &BTreeSet<i128>) -> Option<Out> {
    let part = &data.part;
    let clean = &part.clean;
    let pattern = re(&format!(r"({IDENT})\s*=\s*({NUMBER})\s*;\s*if\s*\(\s*\1\s*<\s*({IDENT})\s*\)\s*\{{"));
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let index = group(clean, &hit, 1).to_vec();
        let n = group(clean, &hit, 2).to_vec();
        let bound = group(clean, &hit, 3).to_vec();
        let value = integer(&n)?;
        let end = close(clean, hit[1].unwrap() - 1, '{', '}').filter(|&e| e != 0);
        let Some(end) = end else { continue };
        if bound == index
            || !values.contains(&value)
            || !(0 < value && value < 256)
            || !statement(part, hit[0].unwrap())
            || !local(data, &index, WORD, hit[0].unwrap())
            || !local(data, &bound, WORD, hit[0].unwrap())
            || matches_at(r"\s*else\b", slice_from(clean, end), 0)
        {
            continue;
        }
        let body = slice(clean, hit[1].unwrap(), end - 1);
        if !has(r"\b(?:do|while|for)\b", body) || !has(&format!(r"\b{}\s*(?:\+\+|\+=\s*1)", st(&index)), body) {
            continue;
        }
        let seed = fresh(&part.source, &data.header, "repair_entry_seed");
        let more = fresh(&part.source, &data.header, "repair_enter_loop");
        let typ = st(&data.declarations.get(&index)?.first()?.0);
        let repl = format!(
            "{{ unsigned char {seed} = {}; int {more} = ({typ}){seed} < {}; {} = {}; if ({more}) {{",
            st(&n),
            st(&bound),
            st(&index),
            st(&n)
        );
        return Some(result("entry_seed_and_induction_split", part, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&repl)), (end, end, cs(" }"))]));
    }
    Some(vec![])
}

/// `ordinary_halfword(data, _witness)`.
pub fn ordinary_halfword(data: &Data) -> Out {
    let part = &data.part;
    let clean = &part.clean;
    let pattern = re(&format!(r"\*\s*\(\s*(volatile\s+){HALF}\s*\*\s*\)\s*&\s*({IDENT})\b"));
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let loc = group(clean, &hit, 2).to_vec();
        let l = st(&loc);
        let region = slice(clean, part.opening + 1, hit[0].unwrap());
        let Some(decl) = re(&format!(r"\b{HALF}\s+{l}\s*(?:=[^;{{}}]+)?;")).search(region, 0) else { continue };
        let body = part.body();
        let mut remaining = slice(body, 0, (hit[0].unwrap()).saturating_sub(part.opening + 1)).to_vec();
        remaining.extend_from_slice(slice_from(body, hit[1].unwrap().saturating_sub(part.opening + 1)));
        if !in_scope(part, part.opening + 1 + decl[0].unwrap(), hit[0].unwrap())
            || escaped(&remaining, &loc)
            || re(&format!(r"\b{}\s+\**\s*{l}\b", scalar())).find_all(body).len() != 1
        {
            continue;
        }
        let (a, b) = span(&hit, 1);
        return result("ordinary_local_halfword_read", part, &[(a, b, vec![])]);
    }
    vec![]
}

/// `signed_adjust(data, _witness)`.
pub fn signed_adjust(data: &Data) -> Out {
    let part = &data.part;
    let clean = &part.clean;
    let shape = re(&format!(
        r"if\s*\(\s*\(\s*{SBYTE}\s*\)\s*({IDENT})\s*<\s*0\s*\)\s*\{{\s*(({IDENT})\s*=\s*\1\s*;\s*\3\s*(?:--|-=\s*1)\s*;\s*\3\s*=\s*-\s*\3\s*;\s*{IDENT}(?:->\w+|\[[^;{{}}]+\])\s*=\s*\(\s*{BYTE}\s*\)\s*\3\s*;)\s*\}}"
    ));
    for hit in finditer(&shape, clean, part.opening + 1, part.end - 1) {
        let tmp = group(clean, &hit, 3).to_vec();
        let t = st(&tmp);
        let raw = group(clean, &hit, 1);
        if !local(data, &tmp, UNSIGNED, hit[0].unwrap())
            || !local(data, raw, WORD, hit[0].unwrap())
            || refs(slice(clean, hit[1].unwrap(), part.end), &tmp)
        {
            continue;
        }
        let block = group(clean, &hit, 2).to_vec();
        let word = re(&format!(r"\b{t}\b"));
        if word.find_all(&block).len() != 5 {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_adjusted_byte");
        let mut body = cs("signed char ");
        body.extend(sub_with(&word, &block, |_, _| cs(&name)));
        let (a, b) = span(&hit, 2);
        return result("signed_byte_adjustment_local", part, &[(a, b, body)]);
    }
    vec![]
}

/// A repair with its witness (what Python passes as `(repair, witness)`).
pub enum Evidence {
    NonnullPointer,
    FallthroughFloat,
    MaskLiteral(BTreeSet<(Text, i128)>),
    NormalizedMaskOr(BTreeSet<(i128, i128)>),
    UnbiasedCursor,
    EmbeddedFlag,
    NullImmediate(BTreeSet<i128>),
    SplitSeed(BTreeSet<i128>),
    OrdinaryHalfword,
    SignedAdjust,
}

/// `variants(source, name, header, evidence)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], evidence: &[Evidence]) -> Option<Out> {
    if evidence.is_empty() {
        return Some(vec![]);
    }
    let data = context(source, name, header);
    let mut ordinary = data.clone();
    if evidence.iter().any(|e| matches!(e, Evidence::OrdinaryHalfword)) {
        let masked = sub_with(&re(&format!(r"(?<=\()\s*volatile(?=\s+{HALF}\s*\*)")), source, |_, m| vec![' '; m[1].unwrap() - m[0].unwrap()]);
        if let Some(mut checked) = context(&masked, name, header) {
            checked.part = View { source: source.to_vec(), clean: blank(source), opening: checked.part.opening, end: checked.part.end };
            ordinary = Some(checked);
        }
    }
    let mut out = vec![];
    for e in evidence {
        let current = if matches!(e, Evidence::OrdinaryHalfword) { &ordinary } else { &data };
        let Some(d) = current else { continue };
        out.extend(match e {
            Evidence::NonnullPointer => nonnull_pointer(d, find(source, name)?.0),
            Evidence::FallthroughFloat => fallthrough_float(d)?,
            Evidence::MaskLiteral(w) => mask_literal(d, w)?,
            Evidence::NormalizedMaskOr(m) => normalized_mask_or(d, m)?,
            Evidence::UnbiasedCursor => unbiased_cursor(d),
            Evidence::EmbeddedFlag => embedded_flag(d),
            Evidence::NullImmediate(v) => null_immediate(d, v)?,
            Evidence::SplitSeed(v) => split_seed(d, v)?,
            Evidence::OrdinaryHalfword => ordinary_halfword(d),
            Evidence::SignedAdjust => signed_adjust(d),
        });
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let repair = name.strip_prefix("target_guard_width_repairs.")?;
    let ni = || Some("ni".to_string());
    let wants = match repair {
        "nonnull_pointer" | "fallthrough_float" | "unbiased_cursor" | "embedded_flag" | "ordinary_halfword" | "signed_adjust" => 3,
        "mask_literal" | "normalized_mask_or" | "null_immediate" | "split_seed" => 4,
        _ => return None,
    };
    if a.len() != wants || a.iter().any(|x| *x == "none") {
        return ni();
    }
    fn listed(s: &str) -> Option<Vec<&str>> {
        if s.starts_with('[') { Some(items(s)) } else { None }
    }
    let int_set = |s: &str| -> Option<BTreeSet<i128>> { listed(s)?.iter().map(|x| x.parse::<i128>().ok()).collect() };
    let evidence = match repair {
        "nonnull_pointer" => Some(Evidence::NonnullPointer),
        "fallthrough_float" => Some(Evidence::FallthroughFloat),
        "unbiased_cursor" => Some(Evidence::UnbiasedCursor),
        "embedded_flag" => Some(Evidence::EmbeddedFlag),
        "ordinary_halfword" => Some(Evidence::OrdinaryHalfword),
        "signed_adjust" => Some(Evidence::SignedAdjust),
        "null_immediate" => int_set(a[3]).map(Evidence::NullImmediate),
        "split_seed" => int_set(a[3]).map(Evidence::SplitSeed),
        "mask_literal" => listed(a[3]).and_then(|l| {
            let mut set = BTreeSet::new();
            for item in l {
                let p = listed(item)?;
                if p.len() != 2 {
                    return None;
                }
                set.insert((text(p[0]), p[1].parse::<i128>().ok()?));
            }
            Some(Evidence::MaskLiteral(set))
        }),
        "normalized_mask_or" => listed(a[3]).and_then(|l| {
            let mut set = BTreeSet::new();
            for item in l {
                let p = listed(item)?;
                if p.len() != 2 {
                    return None;
                }
                set.insert((p[0].parse::<i128>().ok()?, p[1].parse::<i128>().ok()?));
            }
            Some(Evidence::NormalizedMaskOr(set))
        }),
        _ => None,
    };
    let Some(evidence) = evidence else { return ni() };
    Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &[evidence]) {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    })
}
