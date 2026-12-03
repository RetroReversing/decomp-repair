//! target_edge_repairs.py: bounded C repairs for measured MIPS control, memory, and register differences.
//! The Python `variants(source, name, header, evidence)` takes `(repair function, signature)` pairs; a function object cannot cross this
//! boundary, so [`Evidence`] names each repair with its signature and [`variants`] runs them in order. `dispatch` answers each repair
//! under its own name: `target_edge_repairs.<repair>(source, name, header[, signature])` is Python's
//! `variants(source, name, header, [(<repair>, signature)])` (the repairs that ignore their signature take none). A witness name
//! that is not a plain identifier (`adjacent_call`: Python interpolates it into a regex unescaped) and a literal Python's `int`
//! rejects (or beyond `i128`) are handed back (`None`, `ni`).
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::csource::sub;
use super::integer_repair_support::{IDENT, NUMBER, integer};
use super::operand_lifetime_repairs::visible;
use super::pattern_repairs::{close, finditer, group, re, slice, span, Edit};
use super::target_conversion_order_repairs::{context, local, plain, refs, result, statement, Data, F32, F64, SIGNED, UNSIGNED, WORD};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, rstrip, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Out = Vec<(String, Text)>;

pub const HALF: &str = r"(?:u16|unsigned\s+short(?:\s+int)?)";
const FIELD: &str = r"[A-Za-z_]\w*\s*->\s*[A-Za-z_]\w*";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn seen(data: &Data) -> Text {
    let mut t = data.header.clone();
    t.push('\n');
    t.extend_from_slice(slice(&data.part.clean, 0, data.part.opening));
    t
}

/// `increment_edge(data, _evidence)`.
pub fn increment_edge(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let head = re(&format!(
        r"\bfor\s*\([^;{{}}]*;\s*({IDENT})\s*(?:<|!=)\s*(?:{IDENT}|{NUMBER})\s*;\s*(\1\s*(?:\+\+|\+=\s*1))\s*\)\s*\{{"
    ));
    let arm_re = re(r"\bif\s*\([^;{}]+\)\s*\{\s*(continue\s*;)\s*\}");
    for lp in finditer(&head, c, part.opening + 1, part.end - 1) {
        let opening = lp[1].unwrap() - 1;
        let Some(end) = close(c, opening, '{', '}').filter(|&e| e != 0) else { continue };
        if !local(data, group(c, &lp, 1), WORD, lp[0].unwrap()) {
            continue;
        }
        let body = slice(c, opening + 1, end.saturating_sub(1));
        let arms = arm_re.find_all(body);
        if arms.len() != 1 {
            continue;
        }
        let mut rest = slice(body, 0, arms[0][0].unwrap()).to_vec();
        rest.extend_from_slice(&body[arms[0][1].unwrap()..]);
        if re(r"\b(?:for|while|do|goto|continue)\b").search(&rest, 0).is_some() {
            continue;
        }
        let start = opening + 1 + arms[0][0].unwrap();
        let prefix = rstrip(slice(c, opening + 1, start));
        if !statement(part, start) && re(r"\bcase\s+[\w+-]+\s*:$").search(prefix, 0).is_none() {
            continue;
        }
        let label = fresh(&part.source, &data.header, "repair_check_next");
        let step = group(c, &lp, 2);
        let s = span(&lp, 2);
        let e = span(&arms[0], 1);
        let edits: Vec<Edit> = vec![
            (s.0, s.1, vec![]),
            (opening + 1 + e.0, opening + 1 + e.1, cs(&format!("{}; goto {label};", st(step)))),
            (end - 1, end - 1, cs(&format!(" {}; {label}: ; ", st(step)))),
        ];
        return result("continue_edge_increment", part, &edits);
    }
    let shared = re(&format!(r"if\s*\([^;{{}}]+\)\s*\{{\s*(goto\s+({IDENT})\s*;)\s*\}}"));
    for guard in finditer(&shared, c, part.opening + 1, part.end - 1) {
        let path = block_path(part, guard[0].unwrap());
        if path.len() < 2 || re(r"\bdo\s*$").search(slice(c, 0, *path.last().unwrap()), 0).is_none() {
            continue;
        }
        let end = close(c, *path.last().unwrap(), '{', '}').filter(|&e| e != 0);
        let ge = guard[1].unwrap();
        let step = end.and_then(|end| {
            let hay = slice(c, ge, end - 1);
            re(&format!(r"\b{}\s*:\s*(({IDENT})\s*(?:\+\+|\+=\s*1)\s*;)\s*$", st(group(c, &guard, 2)))).search(hay, 0).map(|m| (hay.to_vec(), m))
        });
        let tail = match (&step, end) {
            (Some((hay, m)), Some(end)) => {
                let i = group(hay, m, 2);
                re(&format!(r"\s*while\s*\(\s*{}\s*(?:<|!=)", st(i))).match_at(slice(c, end, c.len()), 0).map(|_| ())
            }
            _ => None,
        };
        let (Some((hay, m)), Some(end), Some(())) = (step, end, tail) else { continue };
        if !local(data, group(&hay, &m, 2), WORD, guard[0].unwrap()) {
            continue;
        }
        if block_path(part, ge + m[0].unwrap()) != path {
            continue;
        }
        let label = fresh(&part.source, &data.header, "repair_check_next");
        let j = span(&guard, 1);
        let edits: Vec<Edit> = vec![
            (j.0, j.1, cs(&format!("{} goto {label};", st(group(&hay, &m, 1))))),
            (end - 1, end - 1, cs(&format!(" {label}: ; "))),
        ];
        return result("continue_edge_increment", part, &edits);
    }
    vec![]
}

/// `float_call_reuse(data, pairs)`.
pub fn float_call_reuse(data: &Data, pairs: &BTreeSet<(Text, Text)>) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"(({IDENT})\s*=\s*({IDENT})\s*\(\s*({IDENT})\s*\)\s*;)(\s*(?:{IDENT}\s*=\s*)?({IDENT})\s*\([^;{{}}]*\)\s*;)\s*(\4\s*=\s*\2\s*;)"
    ));
    let prefix = seen(data);
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (copy, callee, arg, second) = (group(c, &hit, 2), group(c, &hit, 3), group(c, &hit, 4), group(c, &hit, 6));
        let hs = hit[0].unwrap();
        let float_params = data.params.iter().flatten().any(|p| p.1 == arg && full(F32, &p.0).is_some());
        if !pairs.contains(&(callee.to_vec(), second.to_vec())) || arg == copy || !statement(part, hs) || !float_params
            || ![arg, copy].iter().all(|v| local(data, v, F32, hs))
            || refs(group(c, &hit, 5), arg)
            || ![callee, second].iter().all(|f| re(&format!(r"\b{F32}\s+{}\s*\(", st(f))).search(&prefix, 0).is_some())
        {
            continue;
        }
        let (a, f) = (st(arg), st(copy));
        let (first, reuse) = (span(&hit, 1), span(&hit, 7));
        let edits: Vec<Edit> = vec![
            (first.0, first.1, cs(&format!("{a} = {}({a}); {f} = {a};", st(callee)))),
            (reuse.0, reuse.1, vec![]),
        ];
        return result("float_call_result_parameter_reuse", part, &edits);
    }
    vec![]
}

/// `narrow_multiply(data, _evidence)`.
pub fn narrow_multiply(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let shape = re(&format!(r"(({IDENT})\s*=\s*({FIELD})\s*;)\s*\2\s*=\s*({IDENT})\s*\*\s*\2\s*;"));
    let prefix = slice(c, 0, part.opening);
    let sp = seen(data);
    for hit in finditer(&shape, c, part.opening + 1, part.end - 1) {
        let ids = re(IDENT).find_all(group(c, &hit, 3));
        let (base, member) = (group(group(c, &hit, 3), &ids[0], 0), group(group(c, &hit, 3), &ids[1], 0));
        let record = re(&format!(r"\bstruct\s+({IDENT})\s*\*\s*{}\s*[,)]", st(base))).search(prefix, 0);
        let (out_, other) = (group(c, &hit, 2), group(c, &hit, 4));
        let hs = hit[0].unwrap();
        let Some(record) = record else { continue };
        if out_ == other || !statement(part, hs) || ![out_, other].iter().all(|v| local(data, v, WORD, hs)) {
            continue;
        }
        let fields = re(&format!(r"\bstruct\s+{}\s*\{{([^{{}}]+)\}}", st(group(prefix, &record, 1)))).search(&sp, 0);
        let Some(fields) = fields else { continue };
        if re(&format!(r"(?:^|;)\s*{HALF}\s+{}\s*;", st(member))).search(group(&sp, &fields, 1), 0).is_none() {
            continue;
        }
        if !local(data, out_, SIGNED, hs) {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_scale");
        let text = format!("{{ unsigned short {name} = {}; {} = {} * {name}; }}", st(group(c, &hit, 3)), st(out_), st(other));
        return result("narrow_multiply_operand", part, &[(hs, hit[1].unwrap(), cs(&text))]);
    }
    vec![]
}

/// `duplicate_bias(data, _evidence)`.
pub fn duplicate_bias(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*\(\s*{F64}\s*\)\s*({IDENT})\s*;\s*if\s*\(\s*\(\s*{SIGNED}\s*\)\s*\2\s*<\s*0\s*\)\s*\{{\s*\1\s*\+=\s*(?:4294967296(?:\.0+)?|0x1p32)\s*;\s*\}}"
    ));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let hs = hit[0].unwrap();
        if statement(part, hs) && local(data, group(c, &hit, 2), UNSIGNED, hs) && local(data, group(c, &hit, 1), F64, hs) {
            let at = span(&hit, 2).0;
            return result("remove_duplicate_unsigned_double_bias", part, &[(at, at, cs("(int)"))]);
        }
    }
    vec![]
}

/// `packed_copy(data, _evidence)`; `None` where Python raises.
pub fn packed_copy(data: &Data) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let copy = re(&format!(
        r"\*\s*\(\s*{UNSIGNED}\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*({NUMBER})\s*\)\s*=\s*\*\s*\(\s*(?:const\s+)?{UNSIGNED}\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*({NUMBER})\s*\)\s*;"
    ));
    let hits = finditer(&copy, c, part.opening + 1, part.end);
    let sp = seen(data);
    for w in 0..hits.len().saturating_sub(2) {
        let (a, b, d) = (&hits[w], &hits[w + 1], &hits[w + 2]);
        if !statement(part, a[0].unwrap())
            || !strip(slice(c, a[1].unwrap(), b[0].unwrap())).is_empty()
            || !strip(slice(c, b[1].unwrap(), d[0].unwrap())).is_empty()
        {
            continue;
        }
        let (dst, src) = (group(c, a, 1), group(c, a, 3));
        let offsets = [integer(group(c, a, 2))?, integer(group(c, a, 4))?];
        let mut bad = dst == src;
        if !bad {
            for (i, h) in [(1i128, b), (2, d)] {
                if group(c, h, 1) != dst || group(c, h, 3) != src {
                    bad = true;
                    break;
                }
                if [integer(group(c, h, 2))?, integer(group(c, h, 4))?] != [offsets[0] + 4 * i, offsets[1] + 4 * i] {
                    bad = true;
                    break;
                }
            }
        }
        if bad {
            continue;
        }
        let byte = r"(?:u8|unsigned\s+char|char)";
        let before = slice(c, part.opening + 1, a[0].unwrap());
        let local_ = re(&format!(r"\b{byte}\s+{}\s*\[\s*({NUMBER})\s*\]\s*;", st(dst))).search(before, 0);
        let global_ = re(&format!(r"\bextern\s+const\s+{byte}\s+{}\s*\[\s*({NUMBER})\s*\]\s*;", st(src))).search(&sp, 0);
        let (Some(local_), Some(global_)) = (local_, global_) else { continue };
        if offsets[0] + 12 > integer(group(before, &local_, 1))? || offsets[1] + 12 > integer(group(&sp, &global_, 1))? {
            continue;
        }
        if re(&format!(r"\b{byte}\s+\**\s*{}\b", st(src))).search(part.body(), 0).is_some()
            || re(&format!(r"\b{byte}\s+\**\s*{}\b", st(dst))).find_all(part.body()).len() != 1
        {
            continue;
        }
        let tag = fresh(&part.source, &data.header, "repair_packed_words");
        let text = format!(
            "{{ struct {tag} {{ unsigned int words[3]; }} __attribute__((packed)); *(struct {tag} *)(void *)({} + {}) = *(const struct {tag} *)(const void *)({} + {}); }}",
            st(dst), st(group(c, a, 2)), st(src), st(group(c, a, 4))
        );
        return Some(result("packed_unaligned_record_copy", part, &[(a[0].unwrap(), d[1].unwrap(), cs(&text))]));
    }
    Some(vec![])
}

/// `saved_float_zero(data, callees)`.
pub fn saved_float_zero(data: &Data, callees: &BTreeSet<Text>) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let sp = seen(data);
    let region = slice(c, part.opening + 1, part.end.saturating_sub(1));
    for lp in re(r"\b(?:do\s*\{|for\s*\([^{}]*\)\s*\{)").find_all(region) {
        let start = part.opening + 1 + lp[0].unwrap();
        let end_brace = part.opening + lp[1].unwrap();
        let Some(mut end) = close(c, end_brace, '{', '}').filter(|&e| e != 0) else { continue };
        if !statement(part, start) {
            continue;
        }
        if region[lp[0].unwrap()..].starts_with(&cs("do")) {
            let Some(tail) = re(r"\s*while\s*\([^;{}]*\)\s*;").match_at(slice(c, end, part.end), 0) else { continue };
            end += tail[1].unwrap();
        }
        let rest = slice(c, end, part.end);
        let Some(call) = re(&format!(r"\s*({IDENT})\s*\(([^;{{}}()]*)\)\s*;")).match_at(rest, 0) else { continue };
        let callee = group(rest, &call, 1);
        if !callees.contains(callee) {
            continue;
        }
        let zero = r"0\.0[fF]";
        let hay = slice(c, end_brace + 1, end);
        let stores = re(&format!(r"{IDENT}(?:\s*->|\s*\[\s*{IDENT}\s*\]\s*\.)\s*{IDENT}\s*=\s*({zero})\s*;")).find_all(hay);
        let call_args = group(rest, &call, 2);
        let args = re(&format!(r"(?<![\w.]){zero}(?![\w.])")).find_all(call_args);
        if stores.len() < 2 || args.len() != 1 {
            continue;
        }
        let argpos = slice(call_args, 0, args[0][0].unwrap()).iter().filter(|&&x| x == ',').count();
        let prototype = re(&format!(r"\b{}\s*\(([^();{{}}]+)\)\s*;", st(callee))).search(&sp, 0);
        let Some(prototype) = prototype else { continue };
        let types: Vec<Text> = group(&sp, &prototype, 1).split(|&x| x == ',').map(|t| t.to_vec()).collect();
        if argpos < 4 || argpos >= types.len() || full(&format!(r"\s*{F32}(?:\s+{IDENT})?\s*"), &types[argpos]).is_none() {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_zero");
        let mut changes: Vec<Edit> = stores
            .iter()
            .map(|m| (end_brace + 1 + span(m, 1).0, end_brace + 1 + span(m, 1).1, cs(&name)))
            .collect();
        let offset = end + span(&call, 2).0;
        changes.push((offset + args[0][0].unwrap(), offset + args[0][1].unwrap(), cs(&name)));
        changes.push((start, start, cs(&format!("{{ float {name} = 0.0f; "))));
        changes.push((end + call[1].unwrap(), end + call[1].unwrap(), cs(" }")));
        return result("float_zero_loop_and_call", part, &changes);
    }
    vec![]
}

/// `exchange_store_arms(data, _evidence)`.
pub fn exchange_store_arms(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"if\s*\(({IDENT}\s*(?:==|!=)\s*0)\)\s*\{{\s*(({IDENT})\s*=\s*[^;{{}}]+;)\s*goto\s+({IDENT})\s*;\s*\}}\s*(\3\s*=\s*[^;{{}}]+;)\s*\4\s*:\s*(?:{FIELD}|\*\s*{IDENT})\s*=\s*\3\s*;"
    ));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        if !statement(part, hit[0].unwrap()) {
            continue;
        }
        let label = st(group(c, &hit, 4));
        if re(&format!(r"\bgoto\s+{label}\b")).find_all(part.body()).len() != 1 {
            continue;
        }
        let t = group(c, &hit, 1);
        let test: Text = if t.windows(2).any(|w| w == ['=', '=']) {
            sub(&re("=="), t, &cs("!="))
        } else {
            sub(&re("!="), t, &cs("=="))
        };
        let (ts, a, b) = (span(&hit, 1), span(&hit, 2), span(&hit, 5));
        let edits: Vec<Edit> = vec![
            (ts.0, ts.1, test),
            (a.0, a.1, part.source[b.0..b.1].to_vec()),
            (b.0, b.1, part.source[a.0..a.1].to_vec()),
        ];
        return result("shared_store_branch_polarity", part, &edits);
    }
    vec![]
}

/// `packed_key(data, signatures)`; `None` where Python raises.
pub fn packed_key(data: &Data, signatures: &BTreeSet<[i128; 5]>) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*\(\s*({IDENT})\s*>>\s*({NUMBER})\s*\)\s*\|\s*\(\s*\(\s*({IDENT})\s*\[\s*({NUMBER})\s*\]\s*\)\s*<<\s*({NUMBER})\s*\)\s*\|\s*\(\s*\(\s*\4\s*\[\s*({NUMBER})\s*\]\s*\)\s*<<\s*({NUMBER})\s*\)\s*;"
    ));
    let prefix = slice(c, 0, part.opening);
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let g = |k: usize| group(c, &hit, k);
        let sig = [integer(g(3))?, integer(g(5))?, integer(g(6))?, integer(g(7))?, integer(g(8))?];
        let hs = hit[0].unwrap();
        if !signatures.contains(&sig)
            || !statement(part, hs)
            || !local(data, g(2), UNSIGNED, hs)
            || !local(data, g(1), WORD, hs)
            || re(&format!(r"\b(?:const\s+)?(?:u8|unsigned\s+char)\s*\*\s*{}\s*[,)]", st(g(4)))).search(prefix, 0).is_none()
        {
            continue;
        }
        let names: Vec<String> = (0..3).map(|k| fresh(&part.source, &data.header, &format!("repair_key_{k}"))).collect();
        let (a, b, d) = (&names[0], &names[1], &names[2]);
        let text = format!(
            "{{ unsigned int {a}; int {b}, {d}; {a} = {} >> {}; {b} = {}[{}]; {b} <<= {}; {d} = {}[{}]; {d} <<= {}; {} = ({a} | {b}) | {d}; }}",
            st(g(2)), st(g(3)), st(g(4)), st(g(5)), st(g(6)), st(g(4)), st(g(7)), st(g(8)), st(g(1))
        );
        return Some(result("interleaved_packed_key", part, &[(hs, hit[1].unwrap(), cs(&text))]));
    }
    Some(vec![])
}

/// `interleaved_field(data, _evidence)`.
pub fn interleaved_field(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"(({IDENT})->({IDENT})\s*-=\s*({IDENT})\s*;)\s*((?:\2->{IDENT}\s*=\s*{NUMBER}\s*;\s*){{2}})"
    ));
    let prefix = slice(c, 0, part.opening);
    let sp = seen(data);
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let hs = hit[0].unwrap();
        if !statement(part, hs) || !local(data, group(c, &hit, 4), F32, hs) {
            continue;
        }
        let stores = group(c, &hit, 5);
        let fields: Vec<Text> = re(&format!(r"->\s*({IDENT})")).find_all(stores).iter().map(|m| group(stores, m, 1).to_vec()).collect();
        let (p, field) = (group(c, &hit, 2), group(c, &hit, 3));
        let record = re(&format!(r"\bstruct\s+({IDENT})\s*\*\s*{}\s*[,)]", st(p))).search(prefix, 0);
        let mut all: BTreeSet<Text> = fields.iter().cloned().collect();
        all.insert(field.to_vec());
        let Some(record) = record else { continue };
        if all.len() != 3 {
            continue;
        }
        let members = re(&format!(r"\bstruct\s+{}\s*\{{([^{{}}]+)\}}", st(group(prefix, &record, 1)))).search(&sp, 0);
        let Some(members) = members else { continue };
        let inner = group(&sp, &members, 1);
        if re(&format!(r"\b{F32}\s+{}\s*;", st(field))).search(inner, 0).is_none()
            || !fields.iter().all(|v| re(&format!(r"\b(?:{HALF}|s16|short)\s+(?:{IDENT}\s*,\s*)*{}\s*(?=,|;)", st(v))).search(inner, 0).is_some())
        {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_field");
        let domain = format!("{}->{}", st(p), st(field));
        let text = format!("{{ float {name} = {domain}; {} {name} -= {}; {domain} = {name}; }}", st(stores), st(group(c, &hit, 4)));
        return result("interleaved_float_field_update", part, &[(hs, hit[1].unwrap(), cs(&text))]);
    }
    vec![]
}

/// `adjacent_call(data, witnesses)`; `None` for a witness name that is not a plain identifier.
pub fn adjacent_call(data: &Data, witnesses: &BTreeSet<(Text, Text, Text, Text, i128)>) -> Option<Out> {
    let part = &data.part;
    if witnesses.iter().any(|w| ![&w.0, &w.1, &w.2, &w.3].iter().all(|t| plain(t))) {
        return None;
    }
    let sp = seen(data);
    for (first, second, symbol, neighbor, delta) in witnesses {
        let (f, s, y, n) = (st(first), st(second), st(symbol), st(neighbor));
        let ok = [symbol, neighbor].iter().all(|v| {
            re(&format!(r"\bextern\s+(?:[^;{{}}]+\s)?{}\s*;", st(v))).search(&sp, 0).is_some() && !refs(part.body(), neighbor)
        });
        if !ok {
            continue;
        }
        let body = part.body();
        let calls = re(&format!(r"\b(?:{f}|{s})\s*\([^;{{}}()]+\)\s*;")).find_all(body);
        let use_re = re(&format!(r"(?<=[(,])\s*&\s*{y}\s*(?=[,)])"));
        let uses: Vec<&Caps> = calls.iter().filter(|m| use_re.search(slice(body, m[0].unwrap(), m[1].unwrap()), 0).is_some()).collect();
        if uses.len() != 2 {
            continue;
        }
        let head = |m: &Caps| -> Text {
            let t = slice(body, m[0].unwrap(), m[1].unwrap());
            let upto = t.iter().position(|&x| x == '(').unwrap_or(t.len());
            strip(&t[..upto]).to_vec()
        };
        if head(uses[0]) != *first || head(uses[1]) != *second {
            continue;
        }
        let text = slice(body, uses[1][0].unwrap(), uses[1][1].unwrap());
        let hit = use_re.search(text, 0)?;
        let start = part.opening + 1 + uses[1][0].unwrap() + hit[0].unwrap();
        let end = start + (hit[1].unwrap() - hit[0].unwrap());
        return Some(result("adjacent_symbol_second_call", part, &[(start, end, cs(&format!("(void *)((unsigned int)&{n} + {delta}U)")))]));
    }
    Some(vec![])
}

/// A repair with its signature (what Python passes as `(repair, signature)`).
pub enum Evidence {
    IncrementEdge,
    FloatCallReuse(BTreeSet<(Text, Text)>),
    NarrowMultiply,
    DuplicateBias,
    PackedCopy,
    SavedFloatZero(BTreeSet<Text>),
    ExchangeStoreArms,
    PackedKey(BTreeSet<[i128; 5]>),
    InterleavedField,
    AdjacentCall(BTreeSet<(Text, Text, Text, Text, i128)>),
}

/// `variants(source, name, header, evidence)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], evidence: &[Evidence]) -> Option<Out> {
    if evidence.is_empty() {
        return Some(vec![]);
    }
    let data = context(source, name, header);
    let mut labels = data.clone();
    let uses_labels = |e: &Evidence| matches!(e, Evidence::IncrementEdge | Evidence::ExchangeStoreArms);
    if labels.is_none() && evidence.iter().any(uses_labels) {
        labels = context(&sub(&re(r"\bgoto\b"), source, &cs("jump")), name, header);
        let actual = visible(source, name, header);
        labels = match (labels, actual) {
            (Some(mut l), Some(a)) => {
                l.part = a.0;
                Some(l)
            }
            _ => None,
        };
    }
    let mut out = vec![];
    for e in evidence {
        let selected = if uses_labels(e) { &labels } else { &data };
        let Some(d) = selected else { continue };
        out.extend(match e {
            Evidence::IncrementEdge => increment_edge(d),
            Evidence::FloatCallReuse(p) => float_call_reuse(d, p),
            Evidence::NarrowMultiply => narrow_multiply(d),
            Evidence::DuplicateBias => duplicate_bias(d),
            Evidence::PackedCopy => packed_copy(d)?,
            Evidence::SavedFloatZero(c) => saved_float_zero(d, c),
            Evidence::ExchangeStoreArms => exchange_store_arms(d),
            Evidence::PackedKey(s) => packed_key(d, s)?,
            Evidence::InterleavedField => interleaved_field(d),
            Evidence::AdjacentCall(w) => adjacent_call(d, w)?,
        });
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let repair = name.strip_prefix("target_edge_repairs.")?;
    let ni = || Some("ni".to_string());
    let wants = match repair {
        "increment_edge" | "narrow_multiply" | "duplicate_bias" | "packed_copy" | "exchange_store_arms" | "interleaved_field" => 3,
        "float_call_reuse" | "saved_float_zero" | "packed_key" | "adjacent_call" => 4,
        _ => return None,
    };
    if a.len() != wants || a.iter().any(|x| *x == "none") {
        return ni();
    }
    fn listed(s: &str) -> Option<Vec<&str>> {
        if s.starts_with('[') { Some(items(s)) } else { None }
    }
    use super::fmt::items as _items;
    let _ = _items;
    let evidence = match repair {
        "increment_edge" => Some(Evidence::IncrementEdge),
        "narrow_multiply" => Some(Evidence::NarrowMultiply),
        "duplicate_bias" => Some(Evidence::DuplicateBias),
        "packed_copy" => Some(Evidence::PackedCopy),
        "exchange_store_arms" => Some(Evidence::ExchangeStoreArms),
        "interleaved_field" => Some(Evidence::InterleavedField),
        "saved_float_zero" => listed(a[3]).map(|l| Evidence::SavedFloatZero(l.iter().map(|x| text(x)).collect())),
        "float_call_reuse" => listed(a[3]).and_then(|l| {
            let mut set = BTreeSet::new();
            for item in l {
                let p = listed(item)?;
                if p.len() != 2 {
                    return None;
                }
                set.insert((text(p[0]), text(p[1])));
            }
            Some(Evidence::FloatCallReuse(set))
        }),
        "packed_key" => listed(a[3]).and_then(|l| {
            let mut set = BTreeSet::new();
            for item in l {
                let p = listed(item)?;
                let v: Vec<i128> = p.iter().map(|x| x.parse::<i128>().ok()).collect::<Option<_>>()?;
                set.insert(<[i128; 5]>::try_from(v).ok()?);
            }
            Some(Evidence::PackedKey(set))
        }),
        "adjacent_call" => listed(a[3]).and_then(|l| {
            let mut set = BTreeSet::new();
            for item in l {
                let p = listed(item)?;
                if p.len() != 5 {
                    return None;
                }
                set.insert((text(p[0]), text(p[1]), text(p[2]), text(p[3]), p[4].parse::<i128>().ok()?));
            }
            Some(Evidence::AdjacentCall(set))
        }),
        _ => None,
    };
    let Some(evidence) = evidence else { return ni() };
    Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &[evidence]) {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    })
}
