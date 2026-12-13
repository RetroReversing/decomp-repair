//! target_schedule_repairs.py: small source edits for measured MIPS scheduling and register mismatches.
//! The Python `variants(source, name, header, evidence)` takes `(repair function, args)` pairs; a function object cannot cross this
//! boundary, so [`Evidence`] names each repair with its arguments and [`variants`] runs them in order. `dispatch` answers each repair
//! under its own name: `target_schedule_repairs.<repair>(source, name, header, args...)` is Python's
//! `variants(source, name, header, [(<repair>, (args...))])`. A symbol that is not a plain identifier (Python interpolates it into a
//! regular expression unescaped) and a literal Python's `int` rejects (or beyond `i128`) are handed back (`None`, `ni`).
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::csource::sub;
use super::integer_repair_support::{IDENT, NUMBER, integer};
use super::operand_lifetime_repairs::{escaped, visible};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span, Edit};
use super::target_conversion_order_repairs::{context, local, plain, refs, result, statement, Data, F32, SIGNED, UNSIGNED, WORD};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Out = Vec<(String, Text)>;

const LOAD: &str = r"[A-Za-z_]\w*\s*\[[^\[\];{}]+\]";
const MEMBER: &str = r"[A-Za-z_]\w*\s*->\s*[A-Za-z_]\w*";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `offset_shift(data, shifts)`.
pub fn offset_shift(data: &Data, shifts: &BTreeSet<i128>) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"({WORD}\s+)?({IDENT})\s*=\s*([^;{{}}]+);\s*((?:{IDENT}\s*\*\s*)?{IDENT}\s*=\s*(?:{MEMBER}|{LOAD}|{IDENT})\s*;)\s*\2\s*=\s*\(\s*\2\s*<<\s*({NUMBER})\s*\)\s*-\s*{NUMBER}\s*;"
    ));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let hs = hit[0].unwrap();
        let (var, scale) = (group(c, &hit, 2), group(c, &hit, 3));
        if !statement(part, hs) {
            continue;
        }
        if !shifts.contains(&integer(group(c, &hit, 5))?) {
            continue;
        }
        let idents = re(r"\b[A-Za-z_]\w*\b").find_all(scale);
        if full(r"[\w\s()+*<>-]+", scale).is_none()
            || re(r"<<|\*").search(scale, 0).is_none()
            || re(r"\+\+|--|(?:^|[(+<>-])\s*\*").search(scale, 0).is_some()
            || !idents.iter().all(|x| local(data, group(scale, x, 0), WORD, hs))
            || refs(group(c, &hit, 4), var)
            || refs(scale, var)
            || escaped(part.body(), var)
            || (hit[2].is_none() && !local(data, var, WORD, hs))
        {
            continue;
        }
        let shift = group(c, &hit, 5);
        let after = slice(c, hit[9].unwrap(), hit[1].unwrap());
        let tail = re(&format!(r"\(\s*{}\s*<<\s*{}\s*\)", st(var), st(&super::escape(shift)))).search(after, 0)?;
        let start = hit[9].unwrap() + tail[0].unwrap();
        let typ: Text = if hit[2].is_some() {
            strip(group(c, &hit, 1)).to_vec()
        } else {
            data.declarations.get(var)?.first()?.0.clone()
        };
        let sc = span(&hit, 3);
        let mut replacement = cs("((");
        replacement.extend_from_slice(&typ);
        replacement.extend(cs(")("));
        replacement.extend_from_slice(scale);
        replacement.extend(cs(")) << "));
        replacement.extend_from_slice(shift);
        let edits: Vec<Edit> = vec![(sc.0, sc.1, replacement), (start, start + (tail[1].unwrap() - tail[0].unwrap()), var.to_vec())];
        return Some(result("offset_initializer_final_shift", part, &edits));
    }
    Some(vec![])
}

/// `clamp_fallback(data, values)`.
pub fn clamp_fallback(data: &Data, values: &BTreeSet<i128>) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"(({IDENT})\s*=\s*({NUMBER})\s*;)\s*if\s*\(([^;{{}}]+)\)\s*\{{\s*(\2\s*=\s*\(\s*{UNSIGNED}\s*\)\s*(?:{IDENT}|\([^;{{}}]+\))\s*;)\s*\}}"
    ));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let var = group(c, &hit, 2);
        let hs = hit[0].unwrap();
        if !values.contains(&integer(group(c, &hit, 3))?) || !local(data, var, WORD, hs) || !statement(part, hs) || refs(group(c, &hit, 4), var) {
            continue;
        }
        let assign = group(c, &hit, 5);
        let eq = assign.iter().position(|&x| x == '=').unwrap();
        if refs(&assign[eq + 1..], var) {
            continue;
        }
        let after = slice(c, hit[1].unwrap(), part.end);
        if re(&format!(r"\s*(?:{MEMBER}|{LOAD}|\*\s*{IDENT})\s*=\s*{}\s*;", st(var))).match_at(after, 0).is_none() {
            continue;
        }
        let init = span(&hit, 1);
        let end = hit[1].unwrap();
        let edits: Vec<Edit> = vec![
            (init.0, init.1, vec![]),
            (end, end, cs(&format!(" else {{ {} = {}; }}", st(var), st(group(c, &hit, 3))))),
        ];
        return Some(result("clamp_fallback_on_store_edge", part, &edits));
    }
    let goto_store = re(&format!(
        r"(({IDENT})\s*=\s*({NUMBER})\s*;)\s*if\s*\(([^;{{}}]+)\)\s*\{{\s*(goto\s+({IDENT})\s*;)\s*\}}\s*\2\s*=\s*\(\s*{UNSIGNED}\s*\)\s*{IDENT}\s*;\s*\6\s*:\s*(?:{MEMBER}|{LOAD}|\*\s*{IDENT})\s*=\s*\2\s*;"
    ));
    for hit in finditer(&goto_store, c, part.opening + 1, part.end - 1) {
        let var = group(c, &hit, 2);
        let hs = hit[0].unwrap();
        if values.contains(&integer(group(c, &hit, 3))?) && local(data, var, WORD, hs) && statement(part, hs) && !refs(group(c, &hit, 4), var) {
            let init = span(&hit, 1);
            let jump = span(&hit, 5).0;
            let edits: Vec<Edit> = vec![(init.0, init.1, vec![]), (jump, jump, cs(&format!("{} = {}; ", st(var), st(group(c, &hit, 3)))))];
            return Some(result("clamp_fallback_on_store_edge", part, &edits));
        }
    }
    Some(vec![])
}

/// `shared_zero(data)`; `None` where Python raises (a bound-failure edge outside any block).
pub fn shared_zero(data: &Data) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let first = re(&format!(r"\bif\s*\([^;{{}}]+\)\s*\{{\s*(({IDENT})\s*=\s*0[uU]?\s*;)\s*goto\s+({IDENT})\s*;\s*\}}"));
    for hit in finditer(&first, c, part.opening + 1, part.end - 1) {
        let (var, done) = (group(c, &hit, 2), group(c, &hit, 3));
        let hs = hit[0].unwrap();
        if !local(data, var, WORD, hs) || !statement(part, hs) {
            continue;
        }
        let tail = re(&format!(r"(\b{}\s*=\s*0[uU]?\s*;)\s*(?:\}}\s*)?{}\s*:\s*return\s+{}\s*;", st(var), st(done), st(var)));
        for end in finditer(&tail, c, hit[1].unwrap(), part.end - 1) {
            let es = end[0].unwrap();
            let (pe, ph) = (block_path(part, es), block_path(part, hs));
            if pe != ph && !strip(slice(c, *pe.last()? + 1, es)).is_empty() {
                continue;
            }
            if !local(data, var, WORD, es)
                || !statement(part, es)
                || re(r"\bwhile\b|\b(?:NULL|0)\b\s*\)").search(slice(c, hit[1].unwrap(), es), 0).is_none()
            {
                continue;
            }
            let destination = fresh(&part.source, &data.header, "repair_absent");
            let whole = slice(c, hs, hit[1].unwrap());
            let jump = re(&format!(r"\bgoto\s+{}\b", st(done))).search(whole, 0)?;
            let pos = hs + jump[1].unwrap() - done.len();
            let zero = span(&hit, 1);
            let ez = span(&end, 1).0;
            let edits: Vec<Edit> = vec![
                (zero.0, zero.1, vec![]),
                (pos, pos + done.len(), cs(&destination)),
                (ez, ez, cs(&format!("{destination}: "))),
            ];
            return Some(result("common_zero_result_label", part, &edits));
        }
    }
    Some(vec![])
}

/// `float_store_boundary(data)`.
pub fn float_store_boundary(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(r"({IDENT})->({IDENT})\s*=\s*({IDENT})\s*;(\s*)\1->({IDENT})\s*=\s*({IDENT})\s*;"));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let hs = hit[0].unwrap();
        if statement(part, hs)
            && group(c, &hit, 2) != group(c, &hit, 5)
            && [3, 6].iter().all(|&k| local(data, group(c, &hit, k), F32, hs))
            && re(r"\bdo\s*\{\s*\}\s*while\s*\(\s*0\s*\)").search(part.body(), 0).is_none()
        {
            let gap = span(&hit, 4).0;
            return result("float_output_store_boundary", part, &[(gap, gap, cs(" do {} while (0);"))]);
        }
    }
    vec![]
}

/// `signed_mask(data)`; `None` where Python raises.
pub fn signed_mask(data: &Data) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(r"\(\s*({IDENT})\s*&\s*({NUMBER})\s*\)\s*<\s*({IDENT})\b(?=\s*[);])"));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (count, bound) = (group(c, &hit, 1), group(c, &hit, 3));
        let hs = hit[0].unwrap();
        if integer(group(c, &hit, 2))? != 65535 || !local(data, count, WORD, hs) {
            continue;
        }
        let mut seen = data.header.clone();
        seen.push('\n');
        seen.extend_from_slice(slice(c, 0, part.opening));
        let ok = local(data, bound, SIGNED, hs)
            || (!data.declarations.contains_key(bound)
                && refs(&seen, bound)
                && re(&format!(r"\bextern\s+{SIGNED}\s+{}\s*;", st(bound))).search(&seen, 0).is_some());
        if !ok {
            continue;
        }
        let replacement = cs(&format!("(int)(unsigned short){} < {}", st(count), st(bound)));
        return Some(result("signed_masked_loop_bound", part, &[(hs, hit[1].unwrap(), replacement)]));
    }
    Some(vec![])
}

/// `previous_record(data, strides)`: `strides` is only tested for truth.
pub fn previous_record(data: &Data, strides: bool) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(r"(?&)\s*({IDENT})\s*\[\s*({IDENT})\s*-\s*1\s*\]"));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (base, index) = (group(c, &hit, 1), group(c, &hit, 2));
        let declaration = re(&format!(r"\b((?:const\s+)?(?:struct\s+)?{IDENT})\s*\*\s*{}\s*(?=[,);])", st(base))).search(slice(c, 0, part.opening), 0);
        let Some(declaration) = declaration else { continue };
        if data.declarations.contains_key(base)
            || !local(data, index, SIGNED, hit[0].unwrap())
            || re(&format!(r"\b{IDENT}\s+\*\s*{}\b", st(base))).search(part.body(), 0).is_some()
        {
            continue;
        }
        let typ = st(group(slice(c, 0, part.opening), &declaration, 1));
        let ch = if typ.starts_with("const ") { "const unsigned char" } else { "unsigned char" };
        let (b, i) = (st(base), st(index));
        let repl = format!("(({typ} *)(({ch} *){b} + (long)({i} - 1) * (long)sizeof(*{b})))");
        if strides {
            return result("previous_record_index_before_scaling", part, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&repl))]);
        }
    }
    vec![]
}

/// `numerator(data)`.
pub fn numerator(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let body = part.body();
    for guard in re(&format!(r"\bif\s*\(\s*{IDENT}\s*>\s*0\s*\)\s*\{{")).find_all(body) {
        let opening = part.opening + guard[1].unwrap();
        let Some(end) = close(c, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let inner = slice(c, opening + 1, end.saturating_sub(1));
        let hits = re(&format!(r"\b(1\.0[fF])\s*/\s*{IDENT}\b")).find_all(inner);
        if hits.is_empty() || re(r"\b(?:for|while|do)\b").search(inner, 0).is_none() {
            continue;
        }
        let var = fresh(&part.source, &data.header, "repair_one");
        let mut changes: Vec<Edit> = vec![(opening + 1, opening + 1, cs(&format!(" float {var} = 1.0f; ")))];
        changes.extend(hits.iter().map(|h| (opening + 1 + span(h, 1).0, opening + 1 + span(h, 1).1, cs(&var))));
        return result("guarded_float_numerator", part, &changes);
    }
    vec![]
}

/// `float_word(data)`.
pub fn float_word(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(r"({IDENT})->({IDENT})\s*=\s*({IDENT})\s*\*\s*({IDENT})\s*;"));
    let prefix = slice(c, 0, part.opening);
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (base, field) = (group(c, &hit, 1), group(c, &hit, 2));
        let hs = hit[0].unwrap();
        let record = re(&format!(r"\bstruct\s+({IDENT})\s*\*\s*{}\s*[,)]", st(base))).search(prefix, 0);
        let Some(record) = record else { continue };
        if !statement(part, hs) || ![3, 4].iter().all(|&k| local(data, group(c, &hit, k), F32, hs)) {
            continue;
        }
        let mut seen = data.header.clone();
        seen.push('\n');
        seen.extend_from_slice(prefix);
        let fields = re(&format!(r"\bstruct\s+{}\s*\{{([^{{}}]+)\}}", st(group(prefix, &record, 1)))).search(&seen, 0);
        let Some(fields) = fields else { continue };
        let inner = group(&seen, &fields, 1);
        if re(&format!(r"(?:^|;)\s*{F32}\s+{}\s*;", st(field))).search(inner, 0).is_none() {
            continue;
        }
        let var = fresh(&part.source, &data.header, "repair_float_word");
        let text = format!(
            "{{ union {{ float value; unsigned int bits; }} {var}; {var}.value = {} * {}; *(unsigned int *)(void *)&{}->{} = {var}.bits; }}",
            st(group(c, &hit, 3)), st(group(c, &hit, 4)), st(base), st(field)
        );
        return result("computed_float_word_store", part, &[(hs, hit[1].unwrap(), cs(&text))]);
    }
    vec![]
}

/// `selector(part, context, symbols)`.
pub fn selector(part: &super::integer_repair_support::View, context: &[char], symbols: &BTreeSet<Text>) -> Out {
    let c = &part.clean;
    let pattern = re(&format!(
        r"(({IDENT})\s*=\s*({MEMBER}|{LOAD}|{IDENT})\s*;)\s*(({IDENT})\s*=\s*({IDENT})\s*\[\s*({IDENT}|{NUMBER})\s*\]\s*;)\s*if\s*\(\s*\5\s*\)\s*\{{\s*({IDENT})\s*=\s*\2\s*\|\s*({NUMBER})\s*;\s*\}}\s*else\s*\{{\s*\8\s*=\s*\2\s*\|\s*({NUMBER})\s*;\s*\}}"
    ));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let g = |k: usize| group(c, &hit, k);
        let (half, h, hread, b, table, index, out_, yes, no) = (g(1), g(2), g(3), g(5), g(6), g(7), g(8), g(9), g(10));
        let distinct: BTreeSet<&[char]> = [h, b, out_].into_iter().collect();
        let table_s = st(table);
        if !symbols.contains(table)
            || !statement(part, hit[0].unwrap())
            || distinct.len() != 3
            || refs(hread, b)
            || refs(index, h)
            || re(&format!(r"\bextern\s+(?:u8|unsigned\s+char)\s+{table_s}\s*\[[^\]]*\]\s*;")).search(context, 0).is_none()
            || re(&format!(r"\b{IDENT}\s+\**{table_s}\s*(?=[;=\[])")).search(part.body(), 0).is_some()
            || re(r"\bvolatile\b").search(context, 0).is_some()
            || [h, b, out_].iter().any(|v| escaped(part.body(), v))
        {
            continue;
        }
        let text = format!(
            "{b} = ((volatile unsigned char *){table_s})[{index}]; {half} {out_} = {b} ? ({h} | {yes}) : ({h} | {no});",
            b = st(b), index = st(index), half = st(half), out_ = st(out_), h = st(h), yes = st(yes), no = st(no)
        );
        return result("selector_byte_before_halfword", part, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&text))]);
    }
    vec![]
}

/// `volatile_record(part, context, symbols)`; `None` for a symbol that is not a plain identifier.
pub fn volatile_record(part: &super::integer_repair_support::View, context: &[char], symbols: &BTreeSet<Text>) -> Option<Out> {
    if symbols.iter().any(|s| !plain(s)) {
        return None;
    }
    let c = &part.clean;
    for symbol in symbols {
        let sym = st(symbol);
        let decl = re(&format!(r"\bextern\s+((?:struct\s+)?{IDENT})\s*\*\s*volatile\s+{sym}\s*;")).search(context, 0);
        let Some(decl) = decl else { continue };
        if re(&format!(r"\b{IDENT}\s+\**\s*{sym}\s*(?=[;=\[])")).search(part.body(), 0).is_some() {
            continue;
        }
        let typ = st(group(context, &decl, 1));
        let pattern = re(&format!(r"\b({IDENT})\s*=\s*{sym}\s*;\s*(?:return\s+|{IDENT}\s*=\s*)(\1\s*\+\s*({IDENT}))\s*;"));
        for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
            let (base, index) = (group(c, &hit, 1), group(c, &hit, 3));
            let hs = hit[0].unwrap();
            let body_cut = slice(part.body(), 0, hs - part.opening - 1);
            if !statement(part, hs)
                || escaped(part.body(), base)
                || re(&format!(r"\b{typ}\s*\*\s*{}\s*;", st(base))).search(body_cut, 0).is_none()
                || re(&format!(r"\b{WORD}\s+{}\s*(?=[;,)=])", st(index))).search(slice(c, 0, hs), 0).is_none()
            {
                continue;
            }
            let (b, i) = (st(base), st(index));
            let expr = format!("({typ} *)(((unsigned int){i} * (unsigned int)sizeof(*{b})) + (unsigned int){b})");
            let e = span(&hit, 2);
            return Some(result("volatile_record_word_address", part, &[(e.0, e.1, cs(&expr))]));
        }
    }
    Some(vec![])
}

/// A repair with its arguments (what Python passes as `(repair, args)`).
pub enum Evidence {
    OffsetShift(BTreeSet<i128>),
    ClampFallback(BTreeSet<i128>),
    SharedZero,
    FloatStoreBoundary,
    SignedMask,
    PreviousRecord(bool),
    Numerator,
    FloatWord,
    Selector(BTreeSet<Text>),
    VolatileRecord(BTreeSet<Text>),
}

/// `variants(source, name, header, evidence)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], evidence: &[Evidence]) -> Option<Out> {
    if evidence.is_empty() {
        return Some(vec![]);
    }
    let data = context(source, name, header);
    let mut label_data = data.clone();
    if label_data.is_none() && evidence.iter().any(|e| matches!(e, Evidence::SharedZero | Evidence::ClampFallback(_))) {
        let masked = sub(&re(r"\bgoto\b"), source, &cs("jump"));
        label_data = context(&masked, name, header);
        let vis = visible(source, name, header);
        if let (Some(l), Some(v)) = (label_data.as_mut(), vis) {
            l.part = v.0;
        }
    }
    let vis = visible(source, name, header);
    let mut out = vec![];
    for e in evidence {
        match e {
            Evidence::Selector(s) | Evidence::VolatileRecord(s) => {
                if let Some((part, ctx)) = &vis {
                    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(ctx).iter().map(|m| group(ctx, m, 1).to_vec()).collect();
                    let used = re(IDENT).find_all(part.body());
                    if !used.iter().any(|m| macros.contains(group(part.body(), m, 0))) {
                        out.extend(match e {
                            Evidence::Selector(_) => selector(part, ctx, s),
                            _ => volatile_record(part, ctx, s)?,
                        });
                    }
                }
            }
            Evidence::SharedZero | Evidence::ClampFallback(_) => {
                if let Some(d) = &label_data {
                    out.extend(match e {
                        Evidence::SharedZero => shared_zero(d)?,
                        Evidence::ClampFallback(v) => clamp_fallback(d, v)?,
                        _ => unreachable!(),
                    });
                }
            }
            _ => {
                if let Some(d) = &data {
                    out.extend(match e {
                        Evidence::OffsetShift(s) => offset_shift(d, s)?,
                        Evidence::FloatStoreBoundary => float_store_boundary(d),
                        Evidence::SignedMask => signed_mask(d)?,
                        Evidence::PreviousRecord(s) => previous_record(d, *s),
                        Evidence::Numerator => numerator(d),
                        Evidence::FloatWord => float_word(d),
                        _ => unreachable!(),
                    });
                }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let repair = name.strip_prefix("target_schedule_repairs.")?;
    let ni = || Some("ni".to_string());
    let wants = match repair {
        "shared_zero" | "float_store_boundary" | "signed_mask" | "numerator" | "float_word" => 3,
        "offset_shift" | "clamp_fallback" | "previous_record" | "selector" | "volatile_record" => 4,
        _ => return None,
    };
    if a.len() != wants || a.iter().any(|x| *x == "none") {
        return ni();
    }
    let int_set = |s: &str| -> Option<BTreeSet<i128>> {
        if !s.starts_with('[') {
            return None;
        }
        items(s).iter().map(|x| x.parse::<i128>().ok()).collect()
    };
    let text_set = |s: &str| -> Option<BTreeSet<Text>> {
        if !s.starts_with('[') {
            return None;
        }
        Some(items(s).iter().map(|x| text(x)).collect())
    };
    let evidence = match repair {
        "offset_shift" => int_set(a[3]).map(Evidence::OffsetShift),
        "clamp_fallback" => int_set(a[3]).map(Evidence::ClampFallback),
        "shared_zero" => Some(Evidence::SharedZero),
        "float_store_boundary" => Some(Evidence::FloatStoreBoundary),
        "signed_mask" => Some(Evidence::SignedMask),
        "previous_record" => int_set(a[3]).map(|s| Evidence::PreviousRecord(!s.is_empty())),
        "numerator" => Some(Evidence::Numerator),
        "float_word" => Some(Evidence::FloatWord),
        "selector" => text_set(a[3]).map(Evidence::Selector),
        "volatile_record" => text_set(a[3]).map(Evidence::VolatileRecord),
        _ => None,
    };
    let Some(evidence) = evidence else { return ni() };
    Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &[evidence]) {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    })
}
