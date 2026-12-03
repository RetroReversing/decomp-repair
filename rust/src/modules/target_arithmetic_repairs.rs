//! target_arithmetic_repairs.py: source shapes for measured arithmetic and loop-control differences. Each repair is its own
//! function with its own evidence argument (`bounds`/`callees`, `precision`, `constants`, `pads`). A name or callee that is not a
//! plain identifier where Python interpolates it unescaped, and a literal Python's `int` rejects (or beyond `i128`), answer `ni`.
use super::compiler_phase_repairs::fresh;
use super::csource::find;
use super::integer_repair_support::{edit, integer, plain_repair_view, IDENT, INTEGER, NUMBER};
use super::measured_control_repairs::automatic_integers;
use super::operand_lifetime_repairs::{escaped, in_scope, local, plain_expression, typed_locals, visible, FLOAT};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, span, Edit};
use super::target_conversion_order_repairs::{plain, statement, WORD};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const EXIT_RESET: &str = "loop_exit_counter_reset";
const MULT_HIGH: &str = "signed_multiply_high_word";
const ACCUMULATE: &str = "stepwise_float_accumulator";
const TRIM: &str = "top_tested_byte_trim";
const PACKED_OPCODE: &str = "packed_field_opcode_staging";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn has(pattern: &str, t: &[char]) -> bool {
    re(pattern).search(t, 0).is_some()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn search_in(r: &Regex, t: &[char], pos: usize, endpos: usize) -> Option<Vec<Option<usize>>> {
    let t = &t[..endpos.min(t.len())];
    r.search(t, pos)
}

/// `exit_reset(source, name, header, bounds, callees)`.
pub fn exit_reset(source: &[char], name: &[char], header: &[char], bounds: &BTreeSet<i128>, callees: &BTreeSet<Text>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let types = typed_locals(&part, WORD);
    let mut out: Out = vec![];
    let tail_re = re(&format!(
        r"\s*while\s*\(\s*({IDENT})\s*<\s*({NUMBER})\s*\)\s*;\s*(({IDENT})\s*=\s*0[uU]?\s*;)\s*({IDENT})\s*\("
    ));
    for lp in finditer(&re(r"\bdo\s*\{"), clean, part.opening + 1, part.end - 1) {
        if !statement(&part, lp[0].unwrap()) {
            continue;
        }
        let Some(end) = close(clean, lp[1].unwrap() - 1, '{', '}').filter(|&e| e != 0) else { continue };
        let region = slice(clean, end, part.end);
        let Some(tail) = tail_re.match_at(region, 0) else { continue };
        if !bounds.contains(&integer(group(region, &tail, 2))?) || !callees.contains(group(region, &tail, 5)) {
            continue;
        }
        let count = group(region, &tail, 1).to_vec();
        let var = group(region, &tail, 4).to_vec();
        let (c, v) = (st(&count), st(&var));
        if has(&format!(r"\bvolatile\b[^;{{}}\n]*\b(?:{c}|{v})\b|#\s*define\s+[^\n]*\b(?:{c}|{v})\b"), &context) {
            continue;
        }
        let ok = [&count, &var].iter().all(|n| match local(&types, n) {
            Some(t) => in_scope(&part, t.1, lp[0].unwrap()) && !escaped(part.body(), n),
            None => false,
        });
        if !ok {
            continue;
        }
        let body = slice(clean, lp[1].unwrap(), end - 1);
        if has(r"\b(?:break|continue|return|goto)\b|[;{}]\s*\w+\s*:", body) {
            continue;
        }
        if !has(&format!(r"\b{c}\s*(?:\+\+|\+=\s*1[uU]?\b)"), body) {
            continue;
        }
        if count != var && has(&format!(r"\b{v}\b"), body) {
            continue;
        }
        let bound = st(group(region, &tail, 2));
        let reset = format!("if ({c} >= {bound}) {{ {v} = 0; break; }}");
        let (rs, re_) = span(&tail, 3);
        let edits: Vec<Edit> = vec![(end - 1, end - 1, cs(&format!(" {reset} "))), (end + rs, end + re_, vec![])];
        out.push((EXIT_RESET.to_string(), edit(source, &edits)));
        if out.len() == 2 {
            break;
        }
    }
    Some(out)
}

/// `multiply_high(source, name, header)`.
pub fn multiply_high(source: &[char], name: &[char], header: &[char]) -> Option<Out> {
    let Some(part) = plain_repair_view(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let wide = r"(?:s64|long\s+long|signed\s+long\s+long)";
    let signed = r"(?:s32|int|signed\s+int)";
    let expression = re(&format!(r"\(\s*\(\s*\(\s*{wide}\s*\)\s*({IDENT})\s*\*\s*({IDENT}|{NUMBER})\s*\)\s*>>\s*32[uU]?\s*\)"));
    let mut signed_vars: BTreeSet<Text> = BTreeSet::new();
    for (n, (typ, _)) in typed_locals(&part, WORD) {
        if full(signed, &typ).is_some() {
            signed_vars.insert(n);
        }
    }
    let signature = slice(clean, find(source, name)?.0, part.opening).to_vec();
    for m in re(&format!(r"\b{signed}\s+({IDENT})\s*(?=[,)])")).find_all(&signature) {
        signed_vars.insert(group(&signature, &m, 1).to_vec());
    }
    let mut out: Out = vec![];
    for hit in finditer(&expression, clean, part.opening + 1, part.end - 1) {
        let a = group(clean, &hit, 1).to_vec();
        let b = group(clean, &hit, 2).to_vec();
        if !signed_vars.contains(&a) {
            continue;
        }
        if !signed_vars.contains(&b) {
            let low = st(&b).to_lowercase();
            if full(NUMBER, &b).is_none() || integer(&b)? > 0x7fffffff || low.ends_with('u') || low.ends_with('l') {
                continue;
            }
        }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let preceding = [';', '{', '}'].iter().map(|&c| slice(clean, part.opening, hs).iter().rposition(|&x| x == c).map_or(-1, |i| (part.opening + i) as isize)).max().unwrap() + 1;
        let preceding = preceding as usize;
        let statement_text = slice(clean, preceding, hs);
        if full(&format!(r"\s*(?:return\s+|{IDENT}\s*=\s*)(?:\(\s*{signed}\s*\)\s*)?"), statement_text).is_none() {
            continue;
        }
        let Some(stop) = re(r"\s*;").match_at(slice(clean, he, part.end), 0) else { continue };
        let lhs = re(&format!(r"\s*({IDENT})\s*=")).match_at(statement_text, 0);
        if let Some(l) = &lhs {
            if !signed_vars.contains(group(statement_text, l, 1)) {
                continue;
            }
        } else {
            if !plain(name) {
                return None;
            }
            if !re(&format!(r"\s*(?:(?:static|inline)\s+)*{signed}\s+{}\b", st(name))).match_at(&signature, 0).is_some() {
                continue;
            }
        }
        let token = fresh(source, header, "repair_product");
        let declaration = format!(
            "{{ union {{ long long whole; struct {{ int high; unsigned int low; }} words; }} {token}; {token}.whole = (long long){} * {}; ",
            st(&a),
            st(&b)
        );
        let end = he + stop[1].unwrap();
        let edits: Vec<Edit> = vec![(preceding, preceding, cs(&declaration)), (hs, he, cs(&format!("{token}.words.high"))), (end, end, cs(" }"))];
        out.push((MULT_HIGH.to_string(), edit(source, &edits)));
        if out.len() == 2 {
            break;
        }
    }
    Some(out)
}

/// `_python_sum_terms(expression)`.
fn sum_terms(expression: &[char]) -> Vec<Text> {
    let (mut depth, mut last, mut terms) = (0i64, 0usize, vec![]);
    for (i, &ch) in expression.iter().enumerate() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
        } else if ch == '+' && depth == 0 {
            terms.push(super::wave3_m_util::strip(&expression[last..i]).to_vec());
            last = i + 1;
        }
    }
    terms.push(super::wave3_m_util::strip(&expression[last..]).to_vec());
    terms
}

/// `float_accumulator(source, name, header, precision)`: `precision` holds `"s"` and/or `"d"`.
pub fn float_accumulator(source: &[char], name: &[char], header: &[char], precision: &BTreeSet<Text>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    if has(r"\bvolatile\b", &context) {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let locals_ = typed_locals(&part, FLOAT);
    let mut initialized: Vec<(Text, (Text, usize))> = vec![];
    for decl in finditer(&re(&format!(r"\b({FLOAT})\s+({IDENT})\s*=\s*[^;{{}}]+;")), clean, part.opening + 1, part.end - 1) {
        if statement(&part, decl[0].unwrap()) {
            let key = group(clean, &decl, 2).to_vec();
            let value = (group(clean, &decl, 1).to_vec(), decl[0].unwrap());
            match initialized.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = value,
                None => initialized.push((key, value)),
            }
        }
    }
    let mut types: Vec<(Text, Text)> = vec![];
    let mut put = |types: &mut Vec<(Text, Text)>, k: Text, v: Text| match types.iter_mut().find(|(n, _)| *n == k) {
        Some(slot) => slot.1 = v,
        None => types.push((k, v)),
    };
    for (k, (t, _)) in &locals_ {
        put(&mut types, k.clone(), t.clone());
    }
    for (k, (t, _)) in &initialized {
        put(&mut types, k.clone(), t.clone());
    }
    let signature = slice(clean, find(source, name)?.0, part.opening).to_vec();
    for m in re(&format!(r"\b({FLOAT})\s+({IDENT})\s*(?=[,)])")).find_all(&signature) {
        put(&mut types, group(&signature, &m, 2).to_vec(), group(&signature, &m, 1).to_vec());
    }
    let get = |types: &[(Text, Text)], k: &[char]| types.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let shape = re(&format!(r"\b(?:({FLOAT})\s+)?({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let call_re = rx_dotall(&format!(r"({IDENT})\s*\((.*)\)\Z"));
    let term_re = format!(r"\(?\s*{IDENT}(?:\s*(?:->|\.)\s*{IDENT})?(?:\s*\*\s*{IDENT}(?:\s*(?:->|\.)\s*{IDENT})?)?\s*\)?");
    let mut out: Out = vec![];
    for sum_ in finditer(&shape, clean, part.opening + 1, part.end - 1) {
        let var = group(clean, &sum_, 2).to_vec();
        let v = st(&var);
        let declared_type = sum_[2].map(|_| group(clean, &sum_, 1).to_vec());
        let typ: Option<Text> = declared_type.clone().or_else(|| get(&types, &var));
        let ts = typ.as_ref().map(|t| st(t));
        let width: Option<&str> = match ts.as_deref() {
            Some("double") | Some("f64") => Some("d"),
            Some(_) => Some("s"),
            None => None,
        };
        let Some(width) = width else { continue };
        if !precision.contains(&cs(width)) || !statement(&part, sum_[0].unwrap()) || escaped(part.body(), &var) {
            continue;
        }
        if declared_type.is_none() {
            match local(&locals_, &var) {
                Some(l) if in_scope(&part, l.1, sum_[0].unwrap()) => {}
                _ => continue,
            }
        }
        let typ = typ.unwrap();
        let t = st(&typ);
        let mut expression = group(clean, &sum_, 3).to_vec();
        let call = call_re.match_at(&expression, 0);
        let mut callee: Option<Text> = None;
        if let Some(c) = &call {
            let name_c = group(&expression, c, 1).to_vec();
            let mut prototypes: BTreeSet<(Text, Text)> = BTreeSet::new();
            for p in re(&format!(r"\b({FLOAT})\s+{}\s*\(\s*({FLOAT})(?:\s+{IDENT})?\s*\)\s*;", st(&name_c))).find_all(&context) {
                prototypes.insert((group(&context, &p, 1).to_vec(), group(&context, &p, 2).to_vec()));
            }
            let want: BTreeSet<(Text, Text)> = [(typ.clone(), typ.clone())].into_iter().collect();
            if prototypes != want {
                continue;
            }
            let inner = group(&expression, c, 2).to_vec();
            callee = Some(name_c);
            expression = inner;
        }
        let terms = sum_terms(&expression);
        if !(3 <= terms.len() && terms.len() <= 5) || !terms.iter().all(|term| plain_expression(term, &context)) {
            continue;
        }
        if terms.iter().any(|term| full(&term_re, term).is_none()) {
            continue;
        }
        if terms[1..].iter().any(|term| has(&format!(r"\b{v}\b"), term)) {
            continue;
        }
        let alt = match t.as_str() {
            "f32" => "float",
            "float" => "f32",
            "f64" => "double",
            _ => "f64",
        };
        let names_ok = terms.iter().all(|term| {
            re(&format!(r"(?<![.>\w])({IDENT})(?![\w]|\s*(?:->|\.))")).find_all(term).iter().all(|m| match get(&types, group(term, m, 1)) {
                Some(x) => st(&x) == t || st(&x) == alt,
                None => false,
            })
        });
        if !names_ok {
            continue;
        }
        let init_bad = terms.iter().any(|term| {
            re(IDENT).find_all(term).iter().any(|m| {
                let n = group(term, m, 0);
                match initialized.iter().find(|(k, _)| k == n) {
                    Some((_, (_, at))) => *at >= sum_[0].unwrap() || !in_scope(&part, *at, sum_[0].unwrap()),
                    None => false,
                }
            })
        });
        if init_bad {
            continue;
        }
        let members: Vec<Text> = terms
            .iter()
            .flat_map(|term| re(&format!(r"(?:->|\.)\s*({IDENT})")).find_all(term).iter().map(|m| group(term, m, 1).to_vec()).collect::<Vec<_>>())
            .collect();
        if members.iter().any(|m| !has(&format!(r"\b{t}\s+{}\s*;", st(m)), &context)) {
            continue;
        }
        let definition = if declared_type.is_some() { format!("{t} ") } else { String::new() };
        let mut changed = format!("{definition}{v} = {}; ", st(&terms[0]));
        changed.push_str(&terms[1..].iter().map(|term| format!("{v} += {};", st(term))).collect::<Vec<_>>().join(" "));
        if let Some(c) = &callee {
            changed.push_str(&format!(" {v} = {}({v});", st(c)));
        }
        let (ss, se) = (sum_[0].unwrap(), sum_[1].unwrap());
        let edits: Vec<Edit> = vec![(ss, se, cs(&changed))];
        let region = slice(clean, se, part.end);
        let tail = re(&format!(r"\s*return\s+{v}\s*([*/])\s*({IDENT})\s*;")).match_at(region, 0);
        if let Some(tl) = tail {
            let tn = group(region, &tl, 2);
            let same = get(&types, tn).map_or(false, |x| x == typ);
            if same {
                if !plain(name) {
                    return None;
                }
                if re(&format!(r"\s*(?:static\s+)?{t}\s+{}\b", st(name))).match_at(&signature, 0).is_some() {
                    let start = se + tl[0].unwrap();
                    let mut e2 = edits.clone();
                    e2.push((start, se + tl[1].unwrap(), cs(&format!(" {v} {}= {}; return {v};", st(group(region, &tl, 1)), st(tn)))));
                    out.push((ACCUMULATE.to_string(), edit(source, &e2)));
                }
            }
        }
        out.push((ACCUMULATE.to_string(), edit(source, &edits)));
        if out.len() >= 4 {
            out.truncate(4);
            return Some(out);
        }
    }
    Some(out)
}

fn rx_dotall(p: &str) -> Regex {
    super::rx(&[&cs(p)], crate::pyre::DOTALL)
}

/// `packed_opcode(source, name, header, constants)`: `constants` is the ordered `(value, mask)` pairs.
pub fn packed_opcode(source: &[char], name: &[char], header: &[char], constants: &[(i128, i128)]) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let types = typed_locals(&part, WORD);
    let mut out: Out = vec![];
    let use_re = re(&format!(r"=\s*({IDENT})\s*\|\s*\(\s*({IDENT})\s*\|\s*({NUMBER})\s*\)\s*;"));
    for hit in finditer(&use_re, clean, part.opening + 1, part.end - 1) {
        let c_text = group(clean, &hit, 3).to_vec();
        let mut found: Option<(i128, i128)> = None;
        for &(v, m) in constants {
            if v == integer(&c_text)? {
                found = Some((v, m));
                break;
            }
        }
        let (x, y) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec());
        let hs = hit[0].unwrap();
        let Some((_, mask)) = found else { continue };
        let y_s = st(&y);
        if x == y {
            continue;
        }
        let Some(ty) = local(&types, &y) else { continue };
        if !in_scope(&part, ty.1, hs) {
            continue;
        }
        if escaped(part.body(), &y) || has(&format!(r"\bvolatile\b[^;{{}}\n]*\b{y_s}\b|#\s*define\s+[^\n]*\b{y_s}\b"), &context) {
            continue;
        }
        let start = ty.1.max(hs.saturating_sub(600));
        let setups = finditer(&re(&format!(r"\b{y_s}\s*=(?!=)\s*([^;{{}}]+);")), clean, start, hs);
        let Some(setup) = setups.last() else { continue };
        let expr = group(clean, setup, 1).to_vec();
        let Some(sm) = re(&format!(r"(?<!&)&\s*({NUMBER})\s*\)*\s*$")).search(&expr, 0) else { continue };
        if integer(group(&expr, &sm, 1))? != mask || !statement(&part, setup[0].unwrap()) {
            continue;
        }
        if has(&format!(r"\b{y_s}\b|[{{}}:]|\bgoto\b"), slice(clean, setup[1].unwrap(), hs)) {
            continue;
        }
        if has(&format!(r"\b{y_s}\b"), slice(clean, hit[1].unwrap(), part.end)) {
            continue;
        }
        let (es, ee) = span(setup, 1);
        let mut first = cs("(");
        first.extend_from_slice(slice(source, es, ee));
        first.extend(cs(&format!(") | {}", st(&c_text))));
        let mut second = x.clone();
        second.extend(cs(" | "));
        second.extend_from_slice(&y);
        second.push(';');
        let edits: Vec<Edit> = vec![(es, ee, first), (hit[2].unwrap(), hit[1].unwrap(), second)];
        out.push((PACKED_OPCODE.to_string(), edit(source, &edits)));
        if out.len() == 2 {
            break;
        }
    }
    Some(out)
}

/// `top_tested_trim(source, name, header, pads)`.
pub fn top_tested_trim(source: &[char], name: &[char], header: &[char], pads: &BTreeSet<i128>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    if has(r"\bvolatile\b", part.body()) {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let mut known = automatic_integers(&part, name);
    known.extend(typed_locals(&part, INTEGER).into_iter().map(|(k, _)| k));
    let byte = r"(?:0[xX][fF]{2}|255)";
    let repeated = re(&format!(
        r"if\s*\(\s*({IDENT})\s*!=\s*0\s*\)\s*\{{\s*({IDENT})\s*=\s*({IDENT})\s*\+\s*({IDENT})\s*;\s*for\s*\(\s*;\s*;\s*\)\s*\{{\s*\3\s*=\s*({IDENT})\s*&\s*{byte}\s*;\s*if\s*\(\s*([^;{{}}]+?)\s*==\s*({NUMBER})\s*\)\s*\{{\s*\5\s*-=\s*1\s*;\s*\3\s*=\s*\5\s*&\s*{byte}\s*;\s*\2\s*=\s*\3\s*\+\s*\4\s*;\s*if\s*\(\s*\3\s*==\s*0\s*\)\s*\{{\s*\3\s*=\s*\5\s*&\s*{byte}\s*;\s*\}}\s*else\s*\{{\s*continue\s*;\s*\}}\s*\}}\s*break\s*;\s*\}}\s*\}}"
    ));
    let mut out: Out = vec![];
    for hit in finditer(&repeated, clean, part.opening + 1, part.end - 1) {
        let (seed, ptr, low, src, count) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec(), group(clean, &hit, 3).to_vec(), group(clean, &hit, 4).to_vec(), group(clean, &hit, 5).to_vec());
        let hs = hit[0].unwrap();
        if !statement(&part, hs) {
            continue;
        }
        let pad = integer(group(clean, &hit, 7))?;
        if !pads.contains(&pad) || count == low || !([&seed, &low, &count].iter().all(|n| known.contains(*n))) {
            continue;
        }
        if [&ptr, &src, &count, &low].iter().any(|n| escaped(part.body(), n)) || has(&format!(r"\b{}\b", st(&ptr)), slice(clean, hit[1].unwrap(), part.end)) {
            continue;
        }
        let (sd, c, l) = (st(&seed), st(&count), st(&low));
        let prefix = slice(clean, (part.opening + 1).max(hs.saturating_sub(260)), hs);
        let found = finditer(&re(&format!(r"\b{sd}\s*=\s*{c}\s*&\s*{byte}\s*;")), prefix, 0, prefix.len());
        if found.is_empty() || !has(&format!(r"\b{l}\s*=\s*{c}\s*&\s*{byte}\s*;\s*$"), prefix) {
            continue;
        }
        if has(&format!(r"\b{c}\s*(?:=(?!=)|\+\+|--|[+-]=)|[{{}}:]|\bgoto\b"), slice_from(prefix, found.last().unwrap()[1].unwrap())) {
            continue;
        }
        let load = group(clean, &hit, 6).to_vec();
        let p = st(&ptr);
        let cast = full(&format!(r"\*\s*\(\s*(s8|u8|char|signed\s+char|unsigned\s+char)\s*\*\s*\)\s*\(\s*{p}\s*-\s*1\s*\)"), &load);
        let macro_ = full(&format!(r"M2C_FIELD\(\s*{p}\s*,\s*(s8|u8|char)\s*\*\s*,\s*-1\s*\)"), &load);
        if cast.is_none() && macro_.is_none() {
            continue;
        }
        if macro_.is_some()
            && !has(r"#\s*define\s+M2C_FIELD\((\w+),\s*(\w+),\s*(\w+)\)\s+\(\*\(\2\)\(\((?:s8|char)\s*\*\)\(\1\)\s*\+\s*\(\3\)\)\)", &context)
        {
            continue;
        }
        let kind = match (&cast, &macro_) {
            (Some(m), _) => st(group(&load, m, 1)),
            (None, Some(m)) => st(group(&load, m, 1)),
            _ => unreachable!(),
        };
        let pad_text = st(group(clean, &hit, 7));
        let text = format!(
            "while ((unsigned char){c} && (({kind} *){})[(unsigned char){c} - 1] == {pad_text}) {{ --{c}; }} {l} = (unsigned char){c};",
            st(&src)
        );
        out.push((TRIM.to_string(), edit(source, &[(hs, hit[1].unwrap(), cs(&text))])));
        if out.len() == 2 {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let repair = name.strip_prefix("target_arithmetic_repairs.")?;
    let ni = || Some("ni".to_string());
    let wants = match repair {
        "multiply_high" => 3,
        "exit_reset" => 5,
        "float_accumulator" | "packed_opcode" | "top_tested_trim" => 4,
        _ => return None,
    };
    if a.len() != wants || a.iter().any(|x| *x == "none") {
        return ni();
    }
    fn listed(s: &str) -> Option<Vec<&str>> {
        if s.starts_with('[') { Some(items(s)) } else { None }
    }
    let int_set = |s: &str| -> Option<BTreeSet<i128>> { listed(s)?.iter().map(|x| x.parse::<i128>().ok()).collect() };
    let text_set = |s: &str| -> Option<BTreeSet<Text>> {
        let l = listed(s)?;
        if l.iter().any(|i| i.starts_with('[') || *i == "none") {
            return None;
        }
        Some(l.iter().map(|i| text(i)).collect())
    };
    let (source, nm, header) = (text(a[0]), text(a[1]), text(a[2]));
    let result = match repair {
        "multiply_high" => multiply_high(&source, &nm, &header),
        "exit_reset" => {
            let (Some(b), Some(c)) = (int_set(a[3]), text_set(a[4])) else { return ni() };
            exit_reset(&source, &nm, &header, &b, &c)
        }
        "float_accumulator" => {
            let Some(p) = text_set(a[3]) else { return ni() };
            float_accumulator(&source, &nm, &header, &p)
        }
        "top_tested_trim" => {
            let Some(p) = int_set(a[3]) else { return ni() };
            top_tested_trim(&source, &nm, &header, &p)
        }
        "packed_opcode" => {
            let Some(l) = listed(a[3]) else { return ni() };
            let mut pairs = vec![];
            for item in l {
                let Some(p) = listed(item) else { return ni() };
                if p.len() != 2 {
                    return ni();
                }
                let (Ok(v), Ok(m)) = (p[0].parse::<i128>(), p[1].parse::<i128>()) else { return ni() };
                pairs.push((v, m));
            }
            packed_opcode(&source, &nm, &header, &pairs)
        }
        _ => return None,
    };
    Some(match result {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    })
}
