//! kmc_type_repairs.py: narrow MIPS KMC type hypotheses backed by the candidate/target instruction diff.
//! Public Python-named functions: `counter_gap`, `saved_for_argument`, `variants`, `staged_address_order`; the helpers
//! that take a `View` (`narrow_counter`, `float_forward`, `widen_sign_local`) are ported as Rust functions too.
//! `None` ("keep the Python") where Python's `int(v, 0)` raises on a literal such as `08`.
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn t_of(s: &str) -> Text {
    s.chars().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn fullmatch(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0)
}
fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `counter_gap(rows)`: the target branches over a unit increment where KMC emitted a boolean add.
pub fn counter_gap(rows: &[Row]) -> bool {
    let branch_re = re(r"(?:beq|bne)l?z?\s");
    let reg = re(r"\$\w+");
    for pair in rows.windows(2) {
        let (marker, branch, test) = &pair[0];
        let (_, increment, add) = &pair[1];
        if *marker == [' '] || branch_re.match_at(branch, 0).is_none() {
            continue;
        }
        let boolean = fullmatch(r"sltu\s+(\$\w+),\s*\$zero,\s*(\$\w+)", test);
        let unit = fullmatch(r"addiu\s+(\$\w+),\s*\1,\s*(?:1|0x1)", increment);
        if let (Some(boolean), Some(unit)) = (boolean, unit) {
            let b2 = group(test, &boolean, 2).to_vec();
            let regs: Vec<Text> = reg.find_all(branch).iter().map(|m| branch[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            if regs.contains(&b2)
                && fullmatch(&format!(r"addu\s+{u},\s*{u},\s*{b}", u = esc(group(increment, &unit, 1)), b = esc(group(test, &boolean, 1))), add).is_some()
            {
                return true;
            }
        }
    }
    false
}

/// `narrow_counter(source, part)`.
pub fn narrow_counter(source: &[char], part: &View) -> Option<Text> {
    let body = part.body();
    for declaration in re(&format!(r"\bs32\s+({IDENT})\s*;")).find_all(body) {
        let name = esc(group(body, &declaration, 1));
        let reference = format!(r"\b{name}\b");
        let uses = re(&reference).find_all(body);
        if uses.len() < 4 {
            continue;
        }
        let initializers = re(&format!(r"{reference}\s*=\s*0\s*;")).find_all(body);
        let increments = re(&format!(r"{reference}\s*(?:\+=\s*1|\+\+)\s*;")).find_all(body);
        let masked = re(&format!(r"(?<=\()\s*({reference})\s*&\s*(?:0[xX][fF][fF]|255)\s*\)")).find_all(body);
        if initializers.len() != 1 || increments.len() != 1 || masked.is_empty() {
            continue;
        }
        let mut starts: BTreeSet<usize> = BTreeSet::new();
        starts.insert(declaration[2].unwrap());
        starts.insert(initializers[0][0].unwrap());
        starts.insert(increments[0][0].unwrap());
        for m in &masked {
            starts.insert(m[2].unwrap());
        }
        let use_starts: BTreeSet<usize> = uses.iter().map(|u| u[0].unwrap()).collect();
        if starts == use_starts {
            let at = part.opening + 1 + declaration[0].unwrap();
            return Some(edit(source, &[(at, at + 3, t_of("u8"))]));
        }
    }
    None
}

/// `float_forward(source, name, header, part, rows)`.
pub fn float_forward(source: &[char], name: &[char], header: &[char], part: &View, rows: &[Row]) -> Option<Text> {
    let mov = re(r"mov\.s\s+\$f12,");
    let cvt = re(r"cvt\.d\.s\s+\$f12,");
    if !rows.iter().any(|(m, l, r)| *m != [' '] && mov.match_at(l, 0).is_some() && cvt.match_at(r, 0).is_some()) {
        return None;
    }
    let prefix = slice(&part.clean, 0, part.opening);
    let n = esc(name);
    let signature = re(&format!(r"\b{n}\s*\(\s*(s32|int)\s+({IDENT})\s*,\s*(f32|float)\s+({IDENT})\b[^()]*\)\s*$")).search(prefix, 0)?;
    if re(&format!(r"\b{n}\s*\(")).search(header, 0).is_some() {
        return None;
    }
    let body = part.body();
    let entry = group(prefix, &signature, 2).to_vec();
    let forwarding = re(&format!(r"\b({IDENT})\s*\(\s*{}\s*\)", esc(&entry))).search(body, 0)?;
    if re(&format!(r"\b{}\b", esc(&entry))).find_all(body).len() != 1 {
        return None;
    }
    let callee = esc(group(body, &forwarding, 1));
    if re(&format!(r"\b{callee}\b")).search(header, 0).is_some() {
        return None;
    }
    let jal = format!(r"jal\s+{callee}");
    let mut found = false;
    for (i, (m, l, r)) in rows.iter().enumerate() {
        if *m != [' '] && mov.match_at(l, 0).is_some() && cvt.match_at(r, 0).is_some() {
            let lo = i.saturating_sub(1);
            let hi = (i + 2).min(rows.len());
            if lo < hi && rows[lo..hi].iter().any(|row| fullmatch(&jal, &row.1).is_some()) {
                found = true;
                break;
            }
        }
    }
    if !found {
        return None;
    }
    let prototypes = finditer(&re(&format!(r"\b(?:f32|float)\s+{callee}\s*\((\s*)\)\s*;")), prefix, 0, prefix.len());
    if prototypes.len() != 1 {
        return None;
    }
    let arguments: Vec<Text> = re(&format!(r"\b{callee}\s*\(\s*({IDENT})\s*\)")).find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    let word = re(&format!(r"\b{callee}\b"));
    if arguments.len() < 2 || arguments.len() != word.find_all(body).len() || arguments.len() + 1 != word.find_all(&part.clean).len() {
        return None;
    }
    let set: BTreeSet<&Text> = arguments.iter().collect();
    let sig_start = signature[0].unwrap();
    for argument in set {
        if *argument == entry {
            continue;
        }
        if re(&format!(r"\b(?:f32|float)\s+{}\b", esc(argument))).search(slice_from(prefix, sig_start), 0).is_none() {
            return None;
        }
    }
    let repl = group(prefix, &signature, 3).to_vec();
    let (a, b) = span(&signature, 1);
    let (c, d) = span(&prototypes[0], 1);
    Some(edit(source, &[(a, b, repl.clone()), (c, d, repl)]))
}

/// `re.split(r'[\s,]+', text)`.
fn split_regs(text: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut at = 0;
    for m in re(r"[\s,]+").find_all(text) {
        out.push(text[at..m[0].unwrap()].to_vec());
        at = m[1].unwrap();
    }
    out.push(text[at..].to_vec());
    out
}

/// `saved_for_argument(rows)`.
pub fn saved_for_argument(rows: &[Row]) -> bool {
    for (marker, left, right) in rows {
        if *marker == [' '] {
            continue;
        }
        let (a, b) = (split_regs(strip(left)), split_regs(strip(right)));
        if a.len() != b.len() || a[0] != b[0] {
            continue;
        }
        let differing: Vec<(&Text, &Text)> = a.iter().zip(b.iter()).filter(|(x, y)| x != y).collect();
        if differing.len() == 1 && fullmatch(r"\$s[0-7]", differing[0].0).is_some() && fullmatch(r"\$a[0-3]", differing[0].1).is_some() {
            return true;
        }
    }
    false
}

/// Python `abs(int(v, 0)) > limit` for a literal the pattern matched; `None` where `int` raises.
fn exceeds(v: &[char], limit: i128) -> Option<bool> {
    let mut t = v;
    if matches!(t.first(), Some('+') | Some('-')) {
        t = &t[1..];
    }
    let hex = t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X');
    if hex {
        let digits = st(&t[2..]);
        return Some(i128::from_str_radix(&digits, 16).map_or(true, |n| n > limit));
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|c| *c != '0') {
        return None;
    }
    Some(st(t).parse::<i128>().map_or(true, |n| n > limit))
}

/// `widen_sign_local(source, part)`; `None` where Python raises.
pub fn widen_sign_local(source: &[char], part: &View) -> Option<Vec<Text>> {
    let body = part.body();
    let mut found = vec![];
    let lit = r"[-+]?(?:0[xX][0-9a-fA-F]+|[0-9]+)";
    for declaration in re(&format!(r"\b(s16|s8)\s+({IDENT})\s*(?:=\s*({lit}))?\s*;")).find_all(body) {
        let kind = group(body, &declaration, 1).to_vec();
        let name = esc(group(body, &declaration, 2));
        let limit: i128 = if kind == t_of("s16") { 0x7FFF } else { 0x7F };
        if re(&format!(r"(?&)\s*{name}\b|\b{name}\s*(?:\+\+|--)|(?:\+\+|--)\s*{name}\b")).search(body, 0).is_some() {
            continue;
        }
        let mut values: Vec<Text> = vec![];
        if declaration[6].is_some() {
            values.push(group(body, &declaration, 3).to_vec());
        }
        let mut bad = false;
        let (ds, de) = (declaration[0].unwrap(), declaration[1].unwrap());
        for assignment in re(&format!(r"(?<![\w.>])\b{name}\s*((?:[-+*/%&|^]|<<|>>)?=)(?!=)\s*([^;]*);")).find_all(body) {
            let s0 = assignment[0].unwrap();
            let rhs = strip(group(body, &assignment, 2)).to_vec();
            let literal = fullmatch(lit, &rhs).is_some();
            if s0 == ds || (ds <= s0 && s0 < de) {
                continue;
            }
            if group(body, &assignment, 1) != ['='] || !literal {
                bad = true;
                break;
            }
            values.push(rhs);
        }
        if bad || values.is_empty() {
            continue;
        }
        let mut over = false;
        for v in &values {
            if exceeds(v, limit)? {
                over = true;
                break;
            }
        }
        if over {
            continue;
        }
        let start = part.opening + 1 + declaration[2].unwrap();
        found.push(edit(source, &[(start, start + kind.len(), t_of("s32"))]));
    }
    found.truncate(4);
    Some(found)
}

/// `variants(source, name, header, rows)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    if rows.is_empty() {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let mut result: Vec<(String, Text)> = vec![];
    if counter_gap(rows) {
        if let Some(c) = narrow_counter(source, &part) {
            result.push(("kmc_byte_counter".into(), c));
        }
    }
    if let Some(c) = float_forward(source, name, header, &part, rows) {
        result.push(("kmc_float_forward_prototype".into(), c));
    }
    if saved_for_argument(rows) {
        let widened = widen_sign_local(source, &part)?;
        let body = part.body();
        for candidate in &widened {
            let mut changed: Option<Text> = None;
            for m in re(&format!(r"\b(?:s16|s8)\s+({IDENT})\b")).find_all(body) {
                let at = part.opening + 1 + m[0].unwrap();
                if edit(source, &[(at, at + 3, t_of("s32"))]) == *candidate {
                    changed = Some(group(body, &m, 1).to_vec());
                    break;
                }
            }
            let Some(local) = changed else { continue };
            let macros: Vec<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(header).iter().map(|m| group(header, m, 1).to_vec()).collect();
            let function_macros: Vec<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\s*\(")).find_all(header).iter().map(|m| group(header, m, 1).to_vec()).collect();
            let l = esc(&local);
            if macros.contains(&local)
                || function_macros.iter().any(|mac| re(&format!(r"\b{}\s*\(", esc(mac))).search(body, 0).is_some())
                || re(&format!(r"\b(?:s8|u8|s16|u16|s32|u32|int)\s+{l}\b")).find_all(body).len() != 1
                || re(&format!(r"\bsizeof\s*(?:\(\s*)*{l}\b")).search(body, 0).is_some()
            {
                continue;
            }
            for child in staged_address_order(candidate, name, header) {
                result.push(("kmc_staged_address_order".into(), child));
            }
        }
        for c in widened {
            result.push(("kmc_widen_sign_local".into(), c));
        }
    }
    Some(result)
}

/// `staged_address_order(source, name, header)`.
pub fn staged_address_order(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    if re_m(r"^\s*#").search(source, 0).is_some() {
        return vec![];
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(header).iter().map(|m| group(header, m, 1).to_vec()).collect();
    let body = part.body();
    let brace = body.iter().position(|c| *c == '{');
    let pattern = re(&format!(
        r"\bdo\s*\{{\s*({IDENT})\s*=\s*({IDENT})\s*\+\s*\(\s*({IDENT})\s*<<\s*3\s*\)\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;"
    ));
    let mut result = vec![];
    for hit in pattern.find_all(body) {
        let (p, base, index) = (group(body, &hit, 1).to_vec(), group(body, &hit, 2).to_vec(), group(body, &hit, 3).to_vec());
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let mut set: BTreeSet<Text> = ["u8", "u16", "s32"].iter().map(|s| t_of(s)).collect();
        set.extend([p.clone(), base.clone(), index.clone()]);
        if set.intersection(&macros).next().is_some() {
            continue;
        }
        let before = slice(&part.clean, 0, part.opening);
        let Some(sm) = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*$", esc(name))).search(before, 0) else { continue };
        let signature = slice(before, sm[0].unwrap(), sm[1].unwrap());
        let top: &[char] = match brace {
            Some(b) => &body[..b],
            None => &body[..body.len().saturating_sub(1)],
        };
        let u8p = |x: &[char]| format!(r"\bu8\s*\*\s*{}\b", esc(x));
        if re(&u8p(&base)).search(signature, 0).is_none()
            || re(&u8p(&p)).search(top, 0).is_none()
            || re(&u8p(&p)).find_all(body).len() != 1
        {
            continue;
        }
        let head = &body[..hs];
        let ie = esc(&index);
        let Some(load) = re(&format!(r"\bs32\s+{ie}\s*=\s*\*\s*\(\s*u16\s*\*\s*\)\s*\([^;{{}}]*\)\s*;")).search(head, 0) else { continue };
        let mid = slice(body, load[1].unwrap(), hs);
        if re(r"[{}]").search(mid, 0).is_some()
            || re(&format!(r"\b{ie}\s*(?:=(?!=)|[+\-*/%&|^]=|\+\+|--)|(?:\+\+|--)\s*{ie}\b")).search(mid, 0).is_some()
            || re(&format!(r"(?&)\s*\(*\s*{ie}\b")).search(body, 0).is_some()
        {
            continue;
        }
        for decl in re(&format!(r"\bs32\s+({IDENT})\s*;")).find_all(head) {
            let temp = group(head, &decl, 1).to_vec();
            let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
            let te = esc(&temp);
            let mut forbid = macros.clone();
            forbid.extend([p.clone(), base.clone(), index.clone()]);
            if forbid.contains(&temp)
                || brace.map_or(ds as isize > -1, |b| ds > b)
                || re(&format!(r"(?&)\s*\(*\s*{te}\b")).search(body, 0).is_some()
            {
                continue;
            }
            let word = re(&format!(r"(?<![\w.>]){te}\b"));
            let mut outside: Text = body[..ds].to_vec();
            outside.extend_from_slice(slice(body, de, hs));
            if word.search(&outside, 0).is_some() {
                continue;
            }
            let mut rest: Text = body[..hs].to_vec();
            rest.extend_from_slice(slice_from(body, he));
            if re(r"\b(?:for|while|do)\b").search(&rest, 0).is_some() {
                continue;
            }
            let after = slice_from(body, he);
            let Some(use_) = word.search(after, 0) else { continue };
            let (us, ue) = (use_[0].unwrap(), use_[1].unwrap());
            if re(r"\s*=(?!=)").match_at(slice_from(after, ue), 0).is_none()
                || re(r"[{}]|\b(?:if|switch|return|break|continue)\b").search(&after[..us], 0).is_some()
            {
                continue;
            }
            let tail = slice_from(after, ue);
            let statement = match tail.iter().position(|c| *c == ';') {
                Some(k) => &tail[..k],
                None => tail,
            };
            if word.search(statement, 0).is_some() {
                continue;
            }
            let (ps, bs, is_, ts) = (st(&p), st(&base), st(&index), st(&temp));
            let replacement = format!("{ts} = {is_} << 3; {ts} = (unsigned int){bs} - (0U - (unsigned int){ts}); {ps} = (u8 *)(unsigned int){ts};");
            result.push(edit(source, &[(part.opening + 1 + hs, part.opening + 1 + he, t_of(&replacement))]));
            if result.len() >= 4 {
                return result;
            }
        }
    }
    result
}

fn rows_of(a: &str) -> Vec<Row> {
    use super::fmt::*;
    items(a).into_iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "kmc_type_repairs.counter_gap" => Some(b(counter_gap(&rows_of(a[0])))),
        "kmc_type_repairs.saved_for_argument" => Some(b(saved_for_argument(&rows_of(a[0])))),
        "kmc_type_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows_of(a[3])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        "kmc_type_repairs.staged_address_order" => {
            let v = staged_address_order(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |t| s(t)))
        }
        _ => None,
    }
}
