//! expression_locals.py: bounded address, literal and floating-load temporaries (scheduling hypotheses).
//! `variants(source, name)` answers `[(family, new_source)]`; `close`, `statement_start`, `declaration_prefix`,
//! `assigned_in` (Python `_assigned_in`) and `sum_operands` (`_sum_operands`) are the module's helpers other modules import.
use super::csource::{blank, find, strip};
use super::m2cfix::split_top_level;
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, HashMap};

/// `IDENT`.
pub const IDENT: &str = r"[A-Za-z_]\w*";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}

fn rem(p: &str) -> Regex {
    rx(&[&cs(p)], crate::pyre::MULTILINE)
}

/// `re.fullmatch(p, t)` captures (the pattern's groups unchanged).
fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn g(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}

fn gs(t: &[char], m: &[Option<usize>], k: usize) -> String {
    let (a, b) = g(m, k);
    t[a..b].iter().collect()
}

/// `close(text, start)`: the index just past the `)` that brings the depth (counted from `start`) back to 0, tested at
/// every character (a non-paren `start` answers `start + 1`); `None` when it never does.
pub fn close(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in start..text.len() {
        depth += (text[i] == '(') as i64 - (text[i] == ')') as i64;
        if depth == 0 {
            return Some(i + 1);
        }
    }
    None
}

/// `statement_start(body, end)`: just after the last `;`, `{` or `}` at paren depth 0 in `body[:end]` (1 when none).
pub fn statement_start(body: &[char], end: usize) -> usize {
    let (mut depth, mut start) = (0i64, 1usize);
    for (i, &ch) in body[..end.min(body.len())].iter().enumerate() {
        depth += (ch == '(') as i64 - (ch == ')') as i64;
        if depth == 0 && (ch == ';' || ch == '{' || ch == '}') {
            start = i + 1;
        }
    }
    start
}

/// `declaration_prefix(text)`: does `text` begin like a declaration with an initializer (`T *x =`)?
pub fn declaration_prefix(text: &[char]) -> bool {
    re(r"\s*(?:(?:const|volatile|unsigned|signed|struct)\s+)*[A-Za-z_]\w*(?:\s+(?:\*\s*)*|\s*\*+\s*)[A-Za-z_]\w*\s*(?:\[[^]]*\])?\s*=")
        .match_at(text, 0)
        .is_some()
}

/// `_assigned_in(name, text)` as a truth value (Python returns the match or None): `name` assigned, stepped or address-taken.
/// `name` goes into the pattern unescaped, as in Python.
pub fn assigned_in(name: &str, text: &[char]) -> bool {
    re(&format!(
        r"(?<![\w.>]){name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)|(?&)\s*{name}\b"
    ))
    .search(text, 0)
    .is_some()
}

/// `_sum_operands` (`_python_sum_operands`): `(start, end)` of each top-level operand of a sum in `text[start:end]`;
/// `[]` when it isn't a sum at top level. Needs `start <= end <= len`.
pub fn sum_operands(text: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut parts, mut depth, mut begin) = (vec![], 0i64, start);
    for i in start..end {
        let ch = text[i];
        depth += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
        // text[i+1:i+2] not in '+=' : the next char exists and is neither '+' nor '='; text[i-1:i] != '+'
        let next_ok = i + 1 < text.len() && text[i + 1] != '+' && text[i + 1] != '=';
        let prev_plus = i > 0 && text[i - 1] == '+';
        if depth == 0 && ch == '+' && next_ok && !prev_plus {
            parts.push((begin, i));
            begin = i + 1;
        }
    }
    if parts.is_empty() || depth != 0 {
        return vec![];
    }
    parts.push((begin, end));
    parts
}

type Out = Vec<(String, Vec<char>)>;

fn n_of(result: &Out, family: &str) -> usize {
    result.iter().filter(|(f, _)| f == family).count()
}

fn has(r: &Regex, t: &[char]) -> bool {
    r.search(t, 0).is_some()
}

fn words(t: &[char]) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The module's inner `add(family, edits)`: edits at the same `(a, b)` concatenate their texts, apply last-first
/// (offsets are relative to the function's opening brace), keep a new, distinct candidate.
fn add(result: &mut Out, source: &[char], opening: usize, family: &str, edits: Vec<(usize, usize, String)>) {
    let mut merged: BTreeMap<(usize, usize), String> = BTreeMap::new();
    for (a, b, r) in edits {
        merged.entry((a, b)).or_default().push_str(&r);
    }
    let mut candidate = source.to_vec();
    for ((a, b), text) in merged.into_iter().rev() {
        let mut next = candidate[..opening + a].to_vec();
        next.extend(cs(&text));
        next.extend_from_slice(&candidate[opening + b..]);
        candidate = next;
    }
    if candidate != source && !result.iter().any(|(_, s)| *s == candidate) {
        result.push((family.to_string(), candidate));
    }
}

/// `variants(source, name)`: `[(family, new_source)]` with families `address_temporary`, `operand_temporary`,
/// `constant_local` and `comparison_load`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    // Python: `clean.find('{', a, b)` is -1 when there is no body; the body is then empty-ish and nothing matches.
    let Some(open) = clean[span.0..span.1].iter().position(|&c| c == '{') else { return vec![] };
    let opening = span.0 + open;
    let body = &clean[opening..span.1];
    if body.contains(&'#') || has(&re(r"\bvolatile\b|__repair_(?:addr|literal|cmp|operand)"), &clean) {
        return vec![];
    }
    let mut result: Out = vec![];
    let raw = |a: usize, b: usize| -> String { source[opening + a..opening + b].iter().collect() };
    let call_name = re(&format!(r"\b({IDENT})\s*\("));
    let bad_chars = re(r"\+\+|--|[=;{}]");
    let loop_kw = re(r"\b(?:for|while|do|return|goto|else)\b");

    // Keep the field macro, including its type/offset; only split its effective address.
    for m in re(r"\bM2C_FIELD\s*\(").find_all(body).into_iter().take(16) {
        let (m0, m1) = g(&m, 0);
        let Some(end) = close(body, m1 - 1) else { continue };
        let args = split_top_level(&body[m1..end - 1]);
        if args.len() != 3 || !has(&re(r"[+*]"), &args[0]) || fullmatch(&format!(r"\s*{IDENT}\s*\*\s*"), &args[1]).is_none() {
            continue;
        }
        let base = strip(&args[0]);
        if call_name.find_all(base).iter().any(|c| gs(base, c, 1) != "M2C_FIELD") || has(&bad_chars, base) {
            continue;
        }
        let at = statement_start(body, m0);
        let prefix = &body[at..m0];
        if has(&loop_kw, prefix) {
            continue;
        }
        let expr: String = strip(&source[opening + m1..opening + m1 + args[0].len()]).iter().collect();
        for inline in [false, true] {
            if !inline && declaration_prefix(prefix) {
                continue;
            }
            let replacement = if !inline { "__repair_addr".to_string() } else { format!("(__repair_addr = (char *)({expr}))") };
            let mut edits = vec![(1, 1, "\nchar *__repair_addr;\n".to_string()), (m1, m1 + args[0].len(), replacement)];
            if !inline {
                edits.push((at, at, format!("\n__repair_addr = (char *)({expr});\n")));
            }
            add(&mut result, source, opening, "address_temporary", edits);
        }
        if n_of(&result, "address_temporary") >= 6 {
            break;
        }
    }

    // A load that is one operand of a sum, in a statement of its own first.
    let outside: Vec<char> = clean[..span.0].iter().chain(clean[span.1..].iter()).copied().collect();
    let mut globals_: HashMap<String, String> = HashMap::new();
    let ext = rem(&format!(
        r"^[ \t]*extern\s+((?:unsigned\s+|signed\s+)?{IDENT}(?:\s*\*)*)\s*({IDENT})\s*;"
    ));
    for m in ext.find_all(&outside) {
        let t = words(&outside[g(&m, 1).0..g(&m, 1).1]);
        let gname = gs(&outside, &m, 2);
        let last = t.last().map(|s| s.as_str()).unwrap_or("");
        if last != "M2C_UNK" && last != "void" && !assigned_in(&gname, body) {
            globals_.insert(gname, t.join(" "));
        }
    }
    let lhs_re = rem(&format!(r"^[ \t]*({IDENT})\s*=(?!=)\s*"));
    let braces = re(r"[{}]");
    let field_start = re(r"M2C_FIELD\s*\(");
    for m in lhs_re.find_all(body).into_iter().take(24) {
        let (m0, m1) = g(&m, 0);
        let (l0, _) = g(&m, 1);
        let Some(stop) = body[m1..].iter().position(|&c| c == ';').map(|p| p + m1) else { continue };
        if has(&braces, &body[m1..stop]) {
            continue;
        }
        // the assignment is the whole statement (a plain `x = ...;`, not a declaration or a loop's step)
        if !strip(&body[statement_start(body, l0)..l0]).is_empty() {
            continue;
        }
        for (start, end) in sum_operands(body, m1, stop) {
            let operand = strip(&body[start..end]);
            let kind: String;
            let key: String = operand.iter().collect();
            if let Some(k) = globals_.get(&key) {
                kind = k.clone();
            } else {
                if field_start.match_at(operand, 0).is_none() {
                    continue;
                }
                let paren = operand.iter().position(|&c| c == '(').unwrap();
                if close(operand, paren) != Some(operand.len()) {
                    continue;
                }
                let args = split_top_level(&operand[paren + 1..operand.len() - 1]);
                let typed = if args.len() == 3 { fullmatch(&format!(r"\s*({IDENT}(?:\s*\*)*)\s*\*\s*"), &args[1]) } else { None };
                let Some(typed) = typed else { continue };
                if call_name.find_all(operand).iter().any(|c| gs(operand, c, 1) != "M2C_FIELD") || has(&bad_chars, operand) {
                    continue;
                }
                kind = words(&args[1][g(&typed, 1).0..g(&typed, 1).1]).join(" ");
            }
            let seg = &body[start..end];
            let lead = seg.iter().take_while(|&&c| py_isspace(c)).count();
            let indent: String = body[m0..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
            add(
                &mut result,
                source,
                opening,
                "operand_temporary",
                vec![
                    (1, 1, format!("\n{kind} __repair_operand;\n")),
                    (l0, l0, format!("__repair_operand = {};\n{indent}", raw(start + lead, start + lead + operand.len()))),
                    (start + lead, start + lead + operand.len(), "__repair_operand".to_string()),
                ],
            );
        }
        if n_of(&result, "operand_temporary") >= 4 {
            break;
        }
    }

    // Plain casts in imported sources deserve the same address experiment as m2c macros.
    let cast = re(r"\*\s*\(\s*(?:s16|u16|s32|u32|f32|f64|short|int|float|double)\s*\*\s*\)\s*\(");
    let call_or_bad = re(&format!(r"\b{IDENT}\s*\(|\+\+|--|[=;{{}}]"));
    for m in cast.find_all(body).into_iter().take(6) {
        let (m0, m1) = g(&m, 0);
        let Some(end) = close(body, m1 - 1) else { continue };
        let expr = raw(m1, end - 1);
        if !has(&re(r"[+*]"), &cs(&expr)) || has(&call_or_bad, &cs(&expr)) {
            continue;
        }
        let at = statement_start(body, m0);
        if declaration_prefix(&body[at..m0]) || has(&loop_kw, &body[at..m0]) {
            continue;
        }
        add(
            &mut result,
            source,
            opening,
            "address_temporary",
            vec![
                (1, 1, "\nchar *__repair_addr;\n".to_string()),
                (at, at, format!("\n__repair_addr = (char *)({expr});\n")),
                (m1, end - 1, "__repair_addr".to_string()),
            ],
        );
    }

    // Only small literal arithmetic/comparison operands, not field offsets, array bounds or masks.
    let literal = re(r"(\*|>=|<=|>|<)\s*(0x[0-9a-fA-F]+|\d+)([uU]?)(?![\w.])");
    for m in literal.find_all(body).into_iter().take(12) {
        let (m0, m1) = g(&m, 0);
        let (n0, _) = g(&m, 2);
        let n = gs(body, &m, 2);
        let number = if n.starts_with("0x") { u128::from_str_radix(&n[2..], 16).ok() } else { n.parse::<u128>().ok() };
        if !matches!(number, Some(0 | 1 | 2 | 4 | 8 | 16 | 32)) {
            continue;
        }
        let at = statement_start(body, m0);
        let prefix = &body[at..m0];
        if has(&re(r"\b(?:for|while|do|sizeof|else)\b"), prefix) || has(&re(r"<<|>>"), &body[m0.saturating_sub(1)..(m0 + 2).min(body.len())]) {
            continue;
        }
        // A '*' can be a declaration/pointer cast; require a value immediately to its left.
        if gs(body, &m, 1) == "*" && !has(&re(r"[\w)\]]\s*$"), prefix) {
            continue;
        }
        if declaration_prefix(prefix) {
            continue;
        }
        let u = gs(body, &m, 3);
        let typ = if !u.is_empty() { "unsigned int" } else { "int" };
        add(
            &mut result,
            source,
            opening,
            "constant_local",
            vec![
                (1, 1, format!("\n{typ} __repair_literal;\n")),
                (at, at, format!("\n__repair_literal = {n}{u};\n")),
                (n0, m1, "__repair_literal".to_string()),
            ],
        );
        if n_of(&result, "constant_local") >= 4 {
            break;
        }
    }

    // Materialize the two float loads without negating/swapping the comparison (NaN behavior stays).
    let field = r"M2C_FIELD\([^;{}]*?,\s*(f32|f64)\s*\*,\s*(?:0x[0-9a-fA-F]+|\d+)\s*\)";
    let compare = format!(r"\s*({field})\s*(<|>|<=|>=)\s*({field})\s*");
    for m in re(r"\bif\s*\(").find_all(body).into_iter().take(12) {
        let (m0, m1) = g(&m, 0);
        let Some(end) = close(body, m1 - 1) else { continue };
        if !strip(&body[statement_start(body, m0)..m0]).is_empty() {
            continue;
        }
        let cond = &body[m1..end - 1];
        let Some(mt) = fullmatch(&compare, cond) else { continue };
        if gs(cond, &mt, 2) != gs(cond, &mt, 5) {
            continue;
        }
        let (left, right, typ, op) = (gs(cond, &mt, 1), gs(cond, &mt, 4), gs(cond, &mt, 2), gs(cond, &mt, 3));
        for reverse in [false, true] {
            for copy in [false, true] {
                let mut assigns = vec![format!("__repair_cmp_l = {left};"), format!("__repair_cmp_r = {right};")];
                if reverse {
                    assigns.reverse();
                }
                if copy {
                    assigns.push("__repair_cmp_c = __repair_cmp_r;".to_string());
                }
                let right_name = if copy { "__repair_cmp_c" } else { "__repair_cmp_r" };
                let decl = format!(
                    "\n{typ} __repair_cmp_l; {typ} __repair_cmp_r;{}\n",
                    if copy { format!(" {typ} __repair_cmp_c;") } else { String::new() }
                );
                add(
                    &mut result,
                    source,
                    opening,
                    "comparison_load",
                    vec![
                        (1, 1, decl),
                        (m0, m0, format!("{}\n", assigns.join("\n"))),
                        (m1, end - 1, format!("__repair_cmp_l {op} {right_name}")),
                    ],
                );
            }
        }
        break;
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "expression_locals.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        "expression_locals.close" => {
            let t = text(a[0]);
            let st = int(a[1]);
            if st < 0 || st as usize > t.len() {
                return Some("ni".into());
            }
            Some(opt(close(&t, st as usize), i))
        }
        "expression_locals.statement_start" => {
            let (t, e) = (text(a[0]), int(a[1]));
            if e < 0 {
                return Some("ni".into());
            }
            Some(i(statement_start(&t, e as usize)))
        }
        "expression_locals._assigned_in" => {
            let n: String = text(a[0]).iter().collect();
            let re_ok = n.chars().all(|c| c.is_alphanumeric() || c == '_');
            if !re_ok {
                return Some("ni".into());
            }
            Some(b(assigned_in(&n, &text(a[1]))))
        }
        "expression_locals.declaration_prefix" => Some(b(declaration_prefix(&text(a[0])))),
        "expression_locals._sum_operands" => {
            let (t, st, e) = (text(a[0]), int(a[1]), int(a[2]));
            if st < 0 || e < st || e as usize > t.len() {
                return Some("ni".into());
            }
            Some(list(&sum_operands(&t, st as usize, e as usize), |(x, y)| tuple(&[x.to_string(), y.to_string()])))
        }
        _ => None,
    }
}
