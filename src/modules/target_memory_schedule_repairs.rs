//! target_memory_schedule_repairs.py: source candidates for measured memory scheduling and control-flow differences.
//! The Python `variants(source, name, header, evidence)` takes `(repair function, witness)` pairs; a function object cannot cross
//! this boundary, so `dispatch` answers each repair under its own name: `target_memory_schedule_repairs.<repair>(source, name,
//! header[, witness])` is Python's `variants(source, name, header, [(<repair>, witness)])` (the repairs that ignore their witness
//! take none). `inline_invariants` takes its orders as a list of tuples whose one `none` stands for the address slot, tried in the
//! given order. A symbol or function name that is not a plain identifier (Python interpolates it into a regular expression
//! unescaped), a literal Python's `int` rejects (or beyond `i128`), and an unfound function where Python indexes `None` are
//! handed back (`None`, `ni`).
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find, sub};
use super::integer_repair_support::{integer, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, visible};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, span, Edit};
use super::target_conversion_order_repairs::{context, local, plain, refs, result, statement, Data, F32, SIGNED, UNSIGNED, WORD};
use super::target_edge_repairs::HALF;
use super::target_guard_width_repairs::{fields_ok, pointer_type};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const BYTE: &str = r"(?:u8|char|unsigned\s+char|signed\s+char)";
const S16: &str = r"(?:s16|(?:signed\s+)?short(?:\s+int)?)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn field() -> String {
    format!(r"{IDENT}\s*->\s*{IDENT}")
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn has_m(p: &str, t: &[char]) -> bool {
    re_m(p).search(t, 0).is_some()
}
fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}

/// `indexed_load_before_arithmetic(data, witness)`.
pub fn indexed_load_before_arithmetic(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let start = re(&format!(r"\breturn\s+(\*\s*\(\s*({WORD})\s*\*\s*\)\s*\()"));
    let address_re = format!(r"\s*\(\s*char\s*\*\s*\)\s*&\s*{IDENT}\s*\+\s*{NUMBER}\s*\+\s*\(\s*{IDENT}\s*\*\s*{NUMBER}\s*\)\s*");
    for hit in finditer(&start, c, part.opening + 1, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        let Some(end) = close_paren(c, he - 1) else { continue };
        if end == 0 || !statement(part, hs) {
            continue;
        }
        if !full(&address_re, slice(c, he, end - 1)) {
            continue;
        }
        let Some(tail) = re(&format!(r"\s*\+\s*\(\s*{IDENT}\s*\*\s*{NUMBER}\s*\)\s*;")).match_at(slice(c, end, c.len()), 0) else { continue };
        let tail_end = tail[1].unwrap();
        let local_name = fresh(&part.source, &data.header, "repair_indexed_word");
        let load = st(slice(&part.source, span(&hit, 1).0, end));
        let rest = st(slice(&part.source, end, end + tail_end));
        let ty = st(group(c, &hit, 2));
        return result("indexed_load_before_arithmetic", part, &[(hs, end + tail_end, cs(&format!("{{ {ty} {local_name} = {load}; return {local_name}{rest} }}")))]);
    }
    vec![]
}

/// `middle_reload(source, name, header, witnesses)`; `None` where Python raises or interpolates a non-identifier.
pub fn middle_reload(source: &[char], name: &[char], header: &[char], witnesses: &BTreeSet<(Text, i128)>) -> Option<Out> {
    let Some((part, ctx)) = visible(source, name, header) else { return Some(vec![]) };
    if has(r"\bgoto\b|\b(?:asm|__asm__)\b", part.body()) {
        return Some(vec![]);
    }
    if witnesses.iter().any(|(s, _)| !plain(s)) {
        return None;
    }
    let c = &part.clean;
    for (symbol, offset) in witnesses {
        let sy = st(symbol);
        if !has(&format!(r"\b(?:struct\s+)?{IDENT}\s*\*\s*volatile\s+{sy}\s*;"), &ctx) {
            continue;
        }
        let shape = re(&format!(
            r"(({IDENT})\s*=\s*{sy}\s*;)(\s*\*\s*\(\s*({WORD})\s*\*\s*\)\s*\(\s*\(\s*{BYTE}\s*\*\s*\)\s*\2\s*\+\s*({NUMBER})\s*\)\s*\|=\s*{NUMBER}\s*;)(?=\s*\2\s*=\s*{sy}\s*;)"
        ));
        for hit in finditer(&shape, c, part.opening + 1, part.end - 1) {
            let (hs, he) = span(&hit, 0);
            let p = group(c, &hit, 2);
            let ps = st(p);
            if integer(group(c, &hit, 5))? != *offset
                || !statement(&part, hs)
                || escaped(part.body(), p)
                || pointer_type(&part, p, find(source, name)?.0).is_none()
                || !has(&format!(r"\b{ps}\s*=\s*{sy}\s*;"), slice(c, part.opening + 1, hs))
                || re(&format!(r"\b{sy}\b")).find_all(part.body()).len() != 3
                || has_m(&format!(r"^\s*#\s*define\s+(?:{sy}|{ps})\b"), &ctx)
            {
                continue;
            }
            let local_name = fresh(source, header, "repair_flags");
            let update = group(c, &hit, 3);
            let bar = update.windows(2).position(|w| w == ['|', '=']).unwrap();
            let rhs = st(&update[bar + 2..]);
            let (t, n) = (st(group(c, &hit, 4)), st(group(c, &hit, 5)));
            let text = format!("{{ {t} *{local_name} = ({t} *)((unsigned char *){sy} + {n}); *{local_name} |={rhs} }}");
            return Some(result("middle_volatile_field_pointer", &part, &[(hs, he, cs(&text))]));
        }
    }
    Some(vec![])
}

/// `zero_chain(data, offsets)`; `None` where Python's `int` rejects a literal.
pub fn zero_chain(data: &Data, offsets: &BTreeSet<(i128, i128, i128)>) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let access = |typ: &str| format!(r"\*\s*\(\s*({typ})\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*({NUMBER})\s*\)");
    let pattern = re(&format!(r"{}\s*=\s*{}\s*=\s*{}\s*=\s*0\s*;", access(S16), access(WORD), access(S16)));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let base = group(c, &hit, 2);
        let ptr = pointer_type(part, base, 0);
        if base != group(c, &hit, 5)
            || base != group(c, &hit, 8)
            || !statement(part, hit[0].unwrap())
            || !full(BYTE, ptr.as_deref().unwrap_or(&[]))
        {
            continue;
        }
        let key = (integer(group(c, &hit, 9))?, integer(group(c, &hit, 6))?, integer(group(c, &hit, 3))?);
        if !offsets.contains(&key) {
            continue;
        }
        let edits: Vec<Edit> = [1usize, 7].iter().map(|k| (span(&hit, *k).0, span(&hit, *k).1, cs("unsigned short"))).collect();
        return Some(result("ido_unsigned_halfword_zero_chain", part, &edits));
    }
    Some(vec![])
}

/// `stack_mask(data, masks)`; `None` where Python's `int` rejects a literal.
pub fn stack_mask(data: &Data, masks: &BTreeSet<i128>) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(r"({IDENT}\s*\(\s*)\(\s*({IDENT})\s*\[\s*({NUMBER})\s*\]\s*&\s*({NUMBER})\s*\)\s*\)\s*;"));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        let value = integer(group(c, &hit, 4))?;
        let array = group(c, &hit, 2);
        let decl = re(&format!(r"\b{UNSIGNED}\s+{}\s*\[\s*({NUMBER})\s*\]\s*;", st(array))).search(slice(c, part.opening + 1, hs), 0);
        if !masks.contains(&value) || !statement(part, hs) {
            continue;
        }
        let Some(decl) = decl else { continue };
        let region = slice(c, part.opening + 1, hs);
        if integer(group(c, &hit, 3))? >= integer(group(region, &decl, 1))? || !in_scope(part, part.opening + 1 + decl[0].unwrap(), hs) {
            continue;
        }
        let local_name = fresh(&part.source, &data.header, "repair_masked_word");
        let (arr, i, mask, stmt) = (st(array), st(group(c, &hit, 3)), st(group(c, &hit, 4)), st(group(c, &hit, 1)));
        let text = format!("{{ unsigned int {local_name} = {arr}[{i}]; {local_name} &= {mask}; {stmt}{local_name}); }}");
        return Some(result("stack_load_then_compound_mask", part, &[(hs, he, cs(&text))]));
    }
    Some(vec![])
}

fn split_arrow(t: &[char]) -> (Text, Text) {
    let m = re(r"\s*->\s*").search(t, 0).unwrap();
    (t[..m[0].unwrap()].to_vec(), t[m[1].unwrap()..].to_vec())
}

/// `float_loads(data, _witness)`.
pub fn float_loads(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let f = field();
    let pattern = re(&format!(r"({f})\s*=\s*({f})\s*\+\s*([-+]?\d+\.\d+[fF])\s*;"));
    let hits = finditer(&pattern, c, part.opening + 1, part.end - 1);
    let mut out: Out = vec![];
    for w in hits.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let fields: Vec<(Text, Text)> = [(a, 1), (a, 2), (b, 1), (b, 2)].iter().map(|(m, k)| split_arrow(group(c, m, *k))).collect();
        let ptrs: BTreeSet<&Text> = fields.iter().map(|f| &f.0).collect();
        if !strip(slice(c, a[1].unwrap(), b[0].unwrap())).is_empty()
            || !statement(part, a[0].unwrap())
            || ptrs.len() != 1
            || fields[0].1 == fields[3].1
            || fields[0].1 == fields[2].1
            || fields[1] == fields[3]
        {
            continue;
        }
        let spec: Vec<(Text, String)> = fields.iter().map(|f| (f.1.clone(), F32.to_string())).collect();
        if !fields_ok(data, &fields[0].0, &spec) {
            continue;
        }
        let x = fresh(&part.source, &data.header, "repair_loaded_1");
        let y = fresh(&part.source, &data.header, "repair_loaded_2");
        let g = |m: &Vec<Option<usize>>, k: usize| st(group(c, m, k));
        let text = format!(
            "{{ float {x} = {}; float {y} = {}; {} = {x} + {}; {} = {y} + {}; }}",
            g(a, 2), g(b, 2), g(a, 1), g(a, 3), g(b, 1), g(b, 3)
        );
        out.extend(result("paired_float_loads_before_adds", part, &[(a[0].unwrap(), b[1].unwrap(), cs(&text))]));
        if out.len() == 2 {
            break;
        }
    }
    out
}

/// `store_scopes(data, _witness)`.
pub fn store_scopes(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let store = format!(r"{}\s*=\s*(?:{IDENT}|{NUMBER})\s*;", field());
    let math = format!(r"{IDENT}\s*(?:\+=|-=)\s*(?:{IDENT}|{NUMBER})\s*;");
    let shape = re(&format!(r"({store})\s*(?:{math}\s*){{1,3}}({store}\s*{store})"));
    for hit in finditer(&shape, c, part.opening + 1, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        if !statement(part, hs) || has(r"\bdo\s*\{\s*$", slice(c, 0, hs)) {
            continue;
        }
        let whole = slice(c, hs, he);
        let fields: BTreeSet<(Text, Text)> =
            re(&format!(r"\b({IDENT})->({IDENT})")).find_all(whole).iter().map(|m| (group(whole, m, 1).to_vec(), group(whole, m, 2).to_vec())).collect();
        let ptrs: BTreeSet<&Text> = fields.iter().map(|f| &f.0).collect();
        if fields.len() != 3 || ptrs.len() != 1 {
            continue;
        }
        let middle = slice(c, span(&hit, 1).1, span(&hit, 2).0);
        let names: Vec<Text> = re(&format!(r"\b({IDENT})\s*[-+]=")).find_all(middle).iter().map(|m| group(middle, m, 1).to_vec()).collect();
        if !names.iter().all(|v| local(data, v, WORD, hs)) {
            continue;
        }
        let edits: Vec<Edit> = [1usize, 2]
            .iter()
            .map(|k| {
                let (a, b) = span(&hit, *k);
                (a, b, cs(&format!("do {{ {} }} while (0);", st(slice(&part.source, a, b)))))
            })
            .collect();
        return result("separate_output_store_scopes", part, &edits);
    }
    vec![]
}

/// `post_copy_narrow(data, _witness)`.
pub fn post_copy_narrow(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let shape = re(&format!(
        r"(({IDENT})\s*=\s*\(\s*{HALF}\s*\)\s*({IDENT})\s*;)\s*if\s*\(([^;{{}}]+)\)\s*{{\s*(\*\s*{IDENT}\s*=\s*\*\s*{IDENT}\s*;)"
    ));
    for hit in finditer(&shape, c, part.opening + 1, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        let (loc, cnt) = (group(c, &hit, 2), group(c, &hit, 3));
        let test_end = span(&hit, 4).1;
        let Some(open) = c[test_end..he].iter().position(|ch| *ch == '{').map(|p| test_end + p) else { continue };
        let end = close(c, open, '{', '}');
        let before = slice(c, part.opening + 1, hs);
        let tc: Text = group(c, &hit, 4).iter().chain(group(c, &hit, 5)).copied().collect();
        let Some(end) = end.filter(|e| *e != 0) else { continue };
        if !statement(part, hs)
            || !local(data, cnt, WORD, hs)
            || !has(&format!(r"\b{HALF}\s+{}\s*;", st(loc)), before)
            || escaped(part.body(), loc)
            || refs(&tc, loc)
            || !refs(slice(c, he, end), loc)
            || refs(slice(c, end, part.end), loc)
        {
            continue;
        }
        let (is, ie) = span(&hit, 1);
        let ce = span(&hit, 5).1;
        let mut init = cs(" ");
        init.extend_from_slice(group(c, &hit, 1));
        return result("narrow_after_guarded_record_copy", part, &[(is, ie, vec![]), (ce, ce, init)]);
    }
    vec![]
}

fn default_scale_part(part: &View, ctx: &[char], shifts: &BTreeSet<i128>) -> Option<Out> {
    let c = &part.clean;
    let pattern = re(&format!(r"\bdefault\s*:\s*(({IDENT})\s*=\s*0\s*;)\s*(goto\s+({IDENT})\s*;)"));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let he = hit[1].unwrap();
        let (out_v, done) = (st(group(c, &hit, 2)), st(group(c, &hit, 4)));
        let region = slice(c, he, part.end);
        let Some(common) = re(&format!(r"\b({IDENT})\s*:\s*{out_v}\s*=\s*({IDENT})\s*<<\s*({NUMBER})\s*;\s*{done}\s*:")).search(region, 0) else { continue };
        if !shifts.contains(&integer(group(region, &common, 3))?) || group(region, &common, 2) == group(c, &hit, 2) {
            continue;
        }
        let idx = group(region, &common, 2);
        let is = st(idx);
        let upto = hit[0].unwrap() - part.opening - 1;
        if block_path(part, he + common[0].unwrap()) != vec![part.opening]
            || escaped(part.body(), idx)
            || !has(&format!(r"\b{UNSIGNED}\s+(?:{IDENT}\s*,\s*)*{is}\s*(?:,|;)"), slice(part.body(), 0, upto))
            || refs(slice(c, he + common[1].unwrap(), part.end), idx)
            || has_m(&format!(r"^\s*#\s*define\s+{is}\b"), ctx)
        {
            continue;
        }
        let label = st(group(region, &common, 1));
        let (zs, ze) = span(&hit, 1);
        let (ks, ke) = span(&hit, 3);
        return Some(result(
            "default_index_through_shared_scale",
            part,
            &[(zs, ze, cs(&format!("{is} = 0;"))), (ks, ke, cs(&format!("goto {label};")))],
        ));
    }
    Some(vec![])
}

/// `default_scale(part, context, shifts)`.
pub fn default_scale(part: &View, ctx: &[char], shifts: &BTreeSet<i128>) -> Option<Out> {
    default_scale_part(part, ctx, shifts)
}

/// `packed_word(data, offsets)`; `None` where Python's `int` rejects a literal.
pub fn packed_word(data: &Data, offsets: &BTreeSet<(i128, i128)>) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let header = &data.header;
    let shape = re(&format!(
        r"\*\s*\(\s*{UNSIGNED}\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*({NUMBER})\s*\)\s*=\s*\*\s*\(\s*(?:const\s+)?{UNSIGNED}\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*({NUMBER})\s*\)\s*;"
    ));
    let mut out: Out = vec![];
    for hit in finditer(&shape, c, part.opening + 1, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        let (dest, src) = (group(c, &hit, 1), group(c, &hit, 3));
        let (d, s) = (integer(group(c, &hit, 2))?, integer(group(c, &hit, 4))?);
        if !offsets.contains(&(s, d)) || !statement(part, hs) || dest == src {
            continue;
        }
        let (ds, ss) = (st(dest), st(src));
        let region = slice(c, part.opening + 1, hs);
        let loc = re(&format!(r"\b{BYTE}\s+{ds}\s*\[\s*({NUMBER})\s*\]\s*;")).search(region, 0);
        let mut hay = header.clone();
        hay.push('\n');
        hay.extend_from_slice(slice(c, 0, part.opening));
        let ext = re(&format!(r"\bextern\s+const\s+{BYTE}\s+{ss}\s*\[\s*({NUMBER})\s*\]\s*;")).search(&hay, 0);
        let (Some(loc), Some(ext)) = (loc, ext) else { continue };
        if d + 4 > integer(group(region, &loc, 1))?
            || s + 4 > integer(group(&hay, &ext, 1))?
            || !in_scope(part, part.opening + 1 + loc[0].unwrap(), hs)
            || re(&format!(r"\b{BYTE}\s+\**\s*{ds}\b")).find_all(part.body()).len() != 1
            || has(&format!(r"\b{BYTE}\s+\**\s*{ss}\b"), part.body())
        {
            continue;
        }
        let tag = fresh(&part.source, header, "repair_packed_word");
        let (dof, sof) = (st(group(c, &hit, 2)), st(group(c, &hit, 4)));
        let text = format!(
            "{{ struct {tag} {{ unsigned int word; }} __attribute__((packed)); *(struct {tag} *)(void *)({ds}+{dof}) = *(const struct {tag} *)(const void *)({ss}+{sof}); }}"
        );
        out.extend(result("isolated_unaligned_word_copy", part, &[(hs, he, cs(&text))]));
        if out.len() == 2 {
            break;
        }
    }
    Some(out)
}

fn parse_literal(t: &str) -> Option<i128> {
    if let Some(h) = t.strip_prefix("0x") {
        i128::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn split_comma(t: &[char]) -> Vec<&[char]> {
    t.split(|c| *c == ',').collect()
}

/// `inline_invariants(source, name, header, orders)`; each order is a tuple whose `None` is the address slot.
pub fn inline_invariants(source: &[char], name: &[char], header: &[char], orders: &[Vec<Option<i128>>]) -> Option<Out> {
    let Some((part, ctx)) = visible(source, name, header) else { return Some(vec![]) };
    if !plain(name) {
        return None;
    }
    let c = &part.clean;
    let start = find(source, name)?.0;
    let helper = re(&format!(r"\bstatic\s+inline\s+void\s+({IDENT})\s*\(([^;{{}}()]+)\)\s*{{"));
    let formal_re = format!(r"\s*(?:volatile\s+)?(?:{WORD}|{BYTE})\s*\*?\s*{IDENT}\s*");
    for hit in finditer(&helper, c, 0, start) {
        let formals = split_comma(group(c, &hit, 2));
        if formals.len() != 4 || !formals.iter().all(|a| full(&formal_re, a)) {
            continue;
        }
        let fnm = st(group(c, &hit, 1));
        let calls = finditer(&re(&format!(r"(\b{fnm})\s*\(([^;{{}}()]+)\)\s*;")), part.body(), 0, part.body().len());
        if calls.len() != 1
            || refs(&blank(header), group(c, &hit, 1))
            || re(&format!(r"\b{fnm}\b")).find_all(c).len() != 2
            || has_m(&format!(r"^\s*#\s*define\s+{fnm}\b"), &ctx)
        {
            continue;
        }
        let call = &calls[0];
        let actuals = split_comma(group(part.body(), call, 2));
        if actuals.len() != 4 {
            continue;
        }
        let mut literals: Vec<Option<i128>> = vec![];
        for a in &actuals {
            let t = strip(a);
            literals.push(if full(r"(?:0x[0-9a-fA-F]+|0|[1-9][0-9]*)", t) { Some(parse_literal(&st(t))?) } else { None });
        }
        let nones = literals.iter().filter(|x| x.is_none()).count();
        let distinct: BTreeSet<&Option<i128>> = literals.iter().collect();
        if nones != 1 || distinct.len() != 4 {
            continue;
        }
        let address = strip(actuals[literals.iter().position(|x| x.is_none()).unwrap()]);
        if !full(&format!(r"(?&)?{IDENT}"), address) {
            continue;
        }
        for order in orders {
            let oset: BTreeSet<&Option<i128>> = order.iter().collect();
            if &literals == order || distinct != oset {
                continue;
            }
            let slots: Vec<usize> = order.iter().map(|x| literals.iter().position(|l| l == x).unwrap()).collect();
            let (pa, pb) = span(call, 2);
            let (a, b) = (part.opening + 1 + pa, part.opening + 1 + pb);
            let join = |items: &[&[char]]| -> Text {
                cs(&slots.iter().map(|i| st(strip(items[*i]))).collect::<Vec<_>>().join(", "))
            };
            let (hs, he) = span(&hit, 2);
            return Some(result("inline_loop_preheader_parameter_order", &part, &[(hs, he, join(&formals)), (a, b, join(&actuals))]));
        }
    }
    let declaration = re(&format!(
        r"((?:volatile\s+)?(?:{WORD}|{BYTE})(?:\s*\*\s*|\s+))({IDENT})\s*=\s*({NUMBER}|(?&)?{IDENT})\s*;\s*"
    ));
    for lp in finditer(&re(r"\bfor\s*\("), c, part.opening + 1, part.end - 1) {
        if block_path(&part, lp[0].unwrap()) != vec![part.opening] {
            continue;
        }
        let prior = slice(c, part.opening + 1, lp[0].unwrap());
        let decls = finditer(&declaration, prior, 0, prior.len());
        if decls.len() != 4 || !strip(&sub(&declaration, prior, &[])).is_empty() {
            continue;
        }
        let g = |m: &Vec<Option<usize>>, k: usize| group(prior, m, k).to_vec();
        let mut atoms: Vec<Option<i128>> = vec![];
        for m in &decls {
            let v = g(m, 3);
            atoms.push(if full(NUMBER, &v) { Some(integer(&v)?) } else { None });
        }
        let variables: BTreeSet<Text> = decls.iter().map(|m| g(m, 2)).collect();
        let aset: BTreeSet<&Option<i128>> = atoms.iter().collect();
        if variables.len() != 4 || aset.len() != 4 || atoms.iter().filter(|x| x.is_none()).count() != 1 {
            continue;
        }
        let pointer = g(&decls[atoms.iter().position(|x| x.is_none()).unwrap()], 1);
        let numeric_odd = decls.iter().any(|m| full(NUMBER, &g(m, 3)) && (g(m, 1).contains(&'*') || has("volatile", &g(m, 1))));
        if !has("volatile", &pointer) || !pointer.contains(&'*') || numeric_odd {
            continue;
        }
        let test_end = close_paren(c, lp[1].unwrap() - 1);
        let brace = test_end.filter(|t| *t != 0).and_then(|t| re(r"\s*\{").match_at(slice(c, t, c.len()), 0).map(|b| (t, b)));
        let end = brace.and_then(|(t, b)| close(c, t + b[1].unwrap() - 1, '{', '}'));
        let Some(end) = end.filter(|e| *e != 0) else { continue };
        if !strip(slice(c, end, part.end - 1)).is_empty()
            || !has_match(&format!(r"\s*(?:static\s+)?void\s+{}\s*\(", st(name)), slice(c, start, part.opening))
        {
            continue;
        }
        let code = slice(c, lp[0].unwrap(), end);
        let words: BTreeSet<Text> = re(r"\b[A-Za-z_]\w*\b").find_all(code).iter().map(|m| code[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let extra = words.iter().any(|w| !variables.contains(w) && w != &cs("for"));
        if extra || has(r"\b(?:goto|break|continue|return)\b", code) {
            continue;
        }
        for order in orders {
            let oset: BTreeSet<&Option<i128>> = order.iter().collect();
            if aset != oset {
                continue;
            }
            let ordered: Vec<&Vec<Option<usize>>> = order.iter().map(|i| &decls[atoms.iter().position(|a| a == i).unwrap()]).collect();
            let fnm = fresh(source, header, "repair_ordered_loop");
            let args: Vec<String> = ordered.iter().map(|m| format!("{} {}", st(strip(&g(m, 1))), st(&g(m, 2)))).collect();
            let values: Vec<String> = ordered.iter().map(|m| st(&g(m, 3))).collect();
            let text = format!("static inline void {fnm}({}) {{ {} }}\n", args.join(", "), st(code));
            return Some(result(
                "inline_loop_preheader_parameter_order",
                &part,
                &[(start, start, cs(&text)), (part.opening + 1, end, cs(&format!(" {fnm}({}); ", values.join(", "))))],
            ));
        }
    }
    Some(vec![])
}

fn has_match(p: &str, t: &[char]) -> bool {
    re(p).match_at(t, 0).is_some()
}

/// `null_epilogue(data, _witness)`.
pub fn null_epilogue(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"\bif\s*\(\s*(?:!\s*({IDENT})|({IDENT})\s*==\s*(?:0|NULL))\s*\)\s*(?:{{\s*return\s+0\s*;\s*}}|return\s+0\s*;)\s*return\s+([^;{{}}]+)\s*;\s*$"
    ));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        let ptr = if hit[2].is_some() { group(c, &hit, 1) } else { group(c, &hit, 2) };
        let before = slice(c, part.opening + 1, hs);
        if !statement(part, hs)
            || !has(&format!(r"\b(?:struct\s+)?{IDENT}\s*\*\s*{}\s*[,);]", st(ptr)), slice(c, 0, hs))
            || before.iter().filter(|x| **x == '{').count() != before.iter().filter(|x| **x == '}').count()
        {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_result");
        let success = fresh(&part.source, &data.header, "repair_success");
        let missing = fresh(&part.source, &data.header, "repair_missing");
        let ret = fresh(&part.source, &data.header, "repair_return");
        let (p, value) = (st(ptr), st(group(c, &hit, 3)));
        let text = format!(
            "{{ int {name}; if ({p}) goto {success}; goto {missing}; {missing}: {name} = 0; goto {ret}; {success}: {name} = {value}; {ret}: return {name}; }}"
        );
        return result("null_success_shared_epilogue", part, &[(hs, he, cs(&text))]);
    }
    vec![]
}

fn pair_set(s: &str, with: impl Fn(&[&str]) -> Option<()>) -> Option<Vec<Vec<String>>> {
    use super::fmt::items;
    if !s.starts_with('[') {
        return None;
    }
    let mut out = vec![];
    for i in items(s) {
        if !i.starts_with('[') {
            return None;
        }
        let parts = items(i);
        with(&parts)?;
        out.push(parts.iter().map(|x| x.to_string()).collect());
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let repair = name.strip_prefix("target_memory_schedule_repairs.")?;
    let wants = match repair {
        "indexed_load_before_arithmetic" | "float_loads" | "store_scopes" | "post_copy_narrow" | "null_epilogue" => 3,
        "middle_reload" | "zero_chain" | "stack_mask" | "default_scale" | "packed_word" | "inline_invariants" => 4,
        _ => return None,
    };
    let ni = || Some("ni".to_string());
    if a.len() != wants || a.iter().any(|x| *x == "none") {
        return ni();
    }
    let (source, nm, header) = (text(a[0]), text(a[1]), text(a[2]));
    let enc = |r: Out| encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>());
    let ints = |s: &str| -> Option<Vec<i128>> {
        if !s.starts_with('[') {
            return None;
        }
        items(s).iter().map(|x| x.parse::<i128>().ok()).collect()
    };
    // Python's `variants`: with a witness, `middle_reload` and `inline_invariants` run on the text alone.
    if repair == "middle_reload" {
        let Some(rows) = pair_set(a[3], |p| (p.len() == 2 && p[1].parse::<i128>().is_ok()).then_some(())) else { return ni() };
        let set: BTreeSet<(Text, i128)> = rows.iter().map(|r| (text(&r[0]), r[1].parse().unwrap())).collect();
        return Some(middle_reload(&source, &nm, &header, &set).map_or("ni".into(), enc));
    }
    if repair == "inline_invariants" {
        let Some(rows) = pair_set(a[3], |p| p.iter().all(|x| *x == "none" || x.parse::<i128>().is_ok()).then_some(())) else { return ni() };
        let orders: Vec<Vec<Option<i128>>> = rows.iter().map(|r| r.iter().map(|x| x.parse().ok()).collect()).collect();
        return Some(inline_invariants(&source, &nm, &header, &orders).map_or("ni".into(), enc));
    }
    if repair == "default_scale" {
        let Some(v) = ints(a[3]) else { return ni() };
        let set: BTreeSet<i128> = v.into_iter().collect();
        let Some((part, ctx)) = visible(&source, &nm, &header) else { return Some(enc(vec![])) };
        return Some(default_scale(&part, &ctx, &set).map_or("ni".into(), enc));
    }
    if repair == "indexed_load_before_arithmetic" {
        let Some(local_data) = context(&source, &nm, &[]) else { return Some(enc(vec![])) };
        let tokens: BTreeSet<Text> = re(IDENT).find_all(local_data.part.body()).iter().map(|m| local_data.part.body()[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let mut forbidden: BTreeSet<Text> = BTreeSet::new();
        for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&header) {
            forbidden.insert(group(&header, &m, 1).to_vec());
        }
        let blanked = blank(&header);
        for d in re(r"[^;{}]*\bvolatile\b[^;{}]*;").find_all(&blanked) {
            let d = &blanked[d[0].unwrap()..d[1].unwrap()];
            for m in re(&format!(r"({IDENT})\s*(?=\[|[,;=])")).find_all(d) {
                forbidden.insert(group(d, &m, 1).to_vec());
            }
        }
        if tokens.iter().any(|t| forbidden.contains(t)) {
            return Some(enc(vec![]));
        }
        for m in re(&format!(r"\btypedef\b[^;{{}};]*\bvolatile\b[^;{{}};]*\b({IDENT})\s*;")).find_all(&blanked) {
            if tokens.contains(group(&blanked, &m, 1)) {
                return Some(enc(vec![]));
            }
        }
        let data = Data { header: header.clone(), ..local_data };
        return Some(enc(indexed_load_before_arithmetic(&data)));
    }
    let Some(data) = context(&source, &nm, &header) else { return Some(enc(vec![])) };
    let result: Option<Out> = match repair {
        "float_loads" => Some(float_loads(&data)),
        "store_scopes" => Some(store_scopes(&data)),
        "post_copy_narrow" => Some(post_copy_narrow(&data)),
        "null_epilogue" => {
            if !plain(&nm) {
                return ni();
            }
            let Some(from) = find(&source, &nm).map(|f| f.0) else { return ni() };
            let sig = slice(&data.part.clean, from, data.part.opening);
            if !has_match(&format!(r"\s*(?:static\s+)?{SIGNED}\s+{}\s*\(", st(&nm)), sig) {
                return Some(enc(vec![]));
            }
            Some(null_epilogue(&data))
        }
        "zero_chain" => {
            let Some(rows) = pair_set(a[3], |p| (p.len() == 3 && p.iter().all(|x| x.parse::<i128>().is_ok())).then_some(())) else { return ni() };
            let set: BTreeSet<(i128, i128, i128)> = rows.iter().map(|r| (r[0].parse().unwrap(), r[1].parse().unwrap(), r[2].parse().unwrap())).collect();
            zero_chain(&data, &set)
        }
        "stack_mask" => ints(a[3]).and_then(|v| stack_mask(&data, &v.into_iter().collect())),
        "packed_word" => {
            let Some(rows) = pair_set(a[3], |p| (p.len() == 2 && p.iter().all(|x| x.parse::<i128>().is_ok())).then_some(())) else { return ni() };
            let set: BTreeSet<(i128, i128)> = rows.iter().map(|r| (r[0].parse().unwrap(), r[1].parse().unwrap())).collect();
            packed_word(&data, &set)
        }
        _ => None,
    };
    Some(result.map_or("ni".into(), enc))
}
