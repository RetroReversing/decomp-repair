//! float_prefix_stage.py: a float window clamp written the way m2c splits it, rebuilt as the compiler's own staging (reused
//! variable split, loaded temporaries folded into their sums, an accumulator's first sum staged, nested one-shot scopes).
//! Complete for every argument (the Python never raises).
use super::integer_repair_support::{edit, view, IDENT};
use super::line_scan::{block_end, lines, Line};
use super::pattern_repairs::{contains, re, re_m, slice};
use super::wave3_m_util::{fullmatch, grp, sub};
use super::{cs, escape};
use crate::scan::unwrap_parens;

type Text = Vec<char>;
type Item = [Text; 3];

const FAMILY: &str = "float_prefix_stage";
const LIMIT: usize = 6;
const FOLD_USES: usize = 2;
const FLOAT: &str = r"(?:f32|float)";
const OFFSET: &str = r"(?:0x[0-9A-Fa-f]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}
fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}
/// `re.search(rf'(?<![\w.]){name}\b', text)`.
fn mentions(text: &[char], name: &[char]) -> bool {
    re(&format!(r"(?<![\w.]){}\b", e(name))).search(text, 0).is_some()
}

fn statement(t: &[char]) -> Option<(Text, Text, Text)> {
    let m = re(&format!(r"^(?P<lhs>{IDENT})\s*(?P<op>=|\+=|-=)\s*(?P<rhs>[^;{{}}]+);$")).match_at(t, 0)?;
    Some((grp(t, &m, 1)?.to_vec(), grp(t, &m, 2)?.to_vec(), grp(t, &m, 3)?.to_vec()))
}

fn is_load(expression: &[char]) -> bool {
    let text = unwrap_parens(expression);
    let cast = format!(r"^\*\s*\(\s*\(\s*{FLOAT}\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*{IDENT}\s*\)\s*\+\s*{OFFSET}\s*\)\s*\)$");
    let field = format!(r"^M2C_FIELD\(\s*{IDENT}\s*,\s*{FLOAT}\s*\*\s*,\s*{OFFSET}\s*\)$");
    re(&cast).match_at(&text, 0).is_some() || re(&field).match_at(&text, 0).is_some()
}

fn is_atom(expression: &[char]) -> bool {
    let text = strip(expression);
    full(IDENT, text) || is_load(text)
}

fn names(text: &[char]) -> Vec<Text> {
    re(&format!(r"\b{IDENT}\b")).find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

type Flat = (Vec<Text>, usize);

/// `_flatten(body, start, stop)`.
fn flatten(body: &[Line], start: usize, stop: usize) -> Flat {
    let mut found: Vec<Text> = vec![];
    let mut i = start;
    let jump = re(r"\b(?:return|goto|break|continue|for|while|switch|case|asm|__asm__|volatile)\b");
    let call = re(&format!(r"\b(?!M2C_FIELD\b){IDENT}\s*\("));
    while i < stop {
        let text = body[i].stripped().to_vec();
        if text.is_empty() {
            i += 1;
            continue;
        }
        if text == cs("do") || text == cs("{") {
            let is_do = text == cs("do");
            let opening = if is_do { i + 1 } else { i };
            if opening >= stop || body[opening].stripped() != &cs("{")[..] {
                break;
            }
            let Some(closing) = block_end(body, opening) else { break };
            let mut after = closing + 1;
            if is_do {
                if after >= stop || body[after].stripped() != &cs("while (0);")[..] {
                    break;
                }
                after += 1;
            }
            let inner = flatten(body, opening + 1, closing);
            if inner.1 != closing {
                break;
            }
            found.extend(inner.0);
            i = after;
            continue;
        }
        if re(r"if\s*\(").match_at(&text, 0).is_some() && i + 1 < stop && body[i + 1].stripped() == &cs("{")[..] {
            let Some(closing) = block_end(body, i + 1) else { break };
            if closing + 2 >= stop || body[closing + 1].stripped() != &cs("else")[..] || body[closing + 2].stripped() != &cs("{")[..] {
                break;
            }
            let Some(end) = block_end(body, closing + 2) else { break };
            let first = flatten(body, i + 2, closing);
            let second = flatten(body, closing + 3, end);
            if first.1 != closing || second.1 != end || first.0 != second.0 || first.0.len() != 1 {
                break;
            }
            found.extend(first.0);
            i = end + 1;
            continue;
        }
        let Some((_, _, rhs)) = statement(&text) else { break };
        if jump.search(&text, 0).is_some() || call.search(&rhs, 0).is_some() {
            break;
        }
        found.push(text);
        i += 1;
    }
    (found, i)
}

fn is_declaration(text: &[char]) -> bool {
    full(r"[A-Za-z_][\w\s*,]*;", text) && re(r"(?:return|goto|break|continue)\b").match_at(text, 0).is_none()
}

fn declaration(text: &[char]) -> Option<(Text, Text)> {
    let m = re(&format!(r"^(?P<type>{FLOAT})\s+(?P<names>{IDENT}(?:\s*,\s*{IDENT})*)\s*;$")).match_at(text, 0)?;
    Some((grp(text, &m, 1)?.to_vec(), grp(text, &m, 2)?.to_vec()))
}

type Floats = Vec<(Text, Text)>;

fn float_names(body: &[Line]) -> Floats {
    let mut out: Floats = vec![];
    for line in body {
        if let Some((ty, names)) = declaration(line.stripped()) {
            for n in names.split(|&c| c == ',') {
                let n = strip(n).to_vec();
                match out.iter_mut().find(|(k, _)| *k == n) {
                    Some(x) => x.1 = ty.clone(),
                    None => out.push((n, ty.clone())),
                }
            }
        }
    }
    out
}
fn has(floats: &Floats, n: &[char]) -> bool {
    floats.iter().any(|(k, _)| k == n)
}
fn kind(floats: &Floats, n: &[char]) -> Text {
    floats.iter().find(|(k, _)| k == n).unwrap().1.clone()
}
fn set_kind(floats: &mut Floats, n: &[char], v: Text) {
    match floats.iter_mut().find(|(k, _)| k == n) {
        Some(x) => x.1 = v,
        None => floats.push((n.to_vec(), v)),
    }
}

fn fresh(taken: &mut Vec<Text>, stem: &str) -> Text {
    let (mut name, mut n) = (stem.to_string(), 0);
    while taken.contains(&cs(&name)) {
        n += 1;
        name = format!("{stem}_{n}");
    }
    taken.push(cs(&name));
    cs(&name)
}

/// `_replace(text, old, new)`.
fn replace(text: &[char], old: &[char], new: &[char]) -> Text {
    let pat = re(&format!(r"(?<![\w.]){}\b(?!\s*\()", e(old)));
    sub(&pat, new, text, 0)
}

fn split_reused(items: &mut [Item], floats: &mut Floats, tail: &[char], taken: &mut Vec<Text>) -> Option<(Text, Text, Text)> {
    for k in 0..items.len() {
        let (lhs, op, rhs) = (items[k][0].clone(), items[k][1].clone(), items[k][2].clone());
        if op != cs("=") || !has(floats, &lhs) || !mentions(&rhs, &lhs) || !items[..k].iter().any(|i| i[0] == lhs) {
            continue;
        }
        let l = e(&lhs);
        let rest = sub(&re(&format!(r"\s*\+\s*{l}\b|{l}\s*\+\s*")), &[], &rhs, 1);
        if !is_load(&rest) {
            continue;
        }
        if re(&format!(r"(?<![\w.]){l}\s*(?:[-+]?=)(?!=)")).search(tail, 0).is_some()
            || re(&format!(r"\b{l}\s*(?:\+\+|--)")).search(tail, 0).is_some()
        {
            continue;
        }
        let new = fresh(taken, &format!("{}_next", st(&lhs)));
        let kd = kind(floats, &lhs);
        set_kind(floats, &new, kd.clone());
        items[k][0] = new.clone();
        for later in items[k + 1..].iter_mut() {
            later[0] = replace(&later[0], &lhs, &new);
            later[2] = replace(&later[2], &lhs, &new);
        }
        return Some((new, lhs, kd));
    }
    None
}

fn fold(items: &mut Vec<Item>, floats: &Floats, tail: &[char], keep: &[Text]) {
    let mut changed = true;
    while changed {
        changed = false;
        for k in 0..items.len() {
            let (lhs, op, rhs) = (items[k][0].clone(), items[k][1].clone(), items[k][2].clone());
            if op != cs("=") || !has(floats, &lhs) || keep.contains(&lhs) || !is_load(&rhs) {
                continue;
            }
            if items.iter().filter(|i| i[0] == lhs).count() != 1 || mentions(tail, &lhs) {
                continue;
            }
            let uses: Vec<usize> = (k + 1..items.len()).filter(|&j| mentions(&items[j][2], &lhs)).collect();
            if uses.is_empty() || uses.len() > FOLD_USES || items[..k].iter().any(|i| mentions(&i[2], &lhs)) {
                continue;
            }
            let r = strip(&rhs).to_vec();
            let with = if !r.starts_with(&['(']) { [cs("("), r.clone(), cs(")")].concat() } else { r.clone() };
            for j in uses {
                items[j][2] = replace(&items[j][2], &lhs, &with);
            }
            items.remove(k);
            changed = true;
            break;
        }
    }
    let mut merged = true;
    while merged {
        merged = false;
        for k in 0..items.len() {
            let (lhs, op, rhs) = (items[k][0].clone(), items[k][1].clone(), items[k][2].clone());
            if op != cs("=") || !has(floats, &lhs) || mentions(&rhs, &lhs) {
                continue;
            }
            for m in k + 1..items.len() {
                let (lhs2, op2, rhs2) = (items[m][0].clone(), items[m][1].clone(), items[m][2].clone());
                if lhs2 == lhs && (op2 == cs("+=") || op2 == cs("-=")) {
                    let needs = names(&rhs);
                    if items[k + 1..m].iter().any(|i| mentions(&i[2], &lhs) || i[0] == lhs || needs.contains(&i[0])) {
                        break;
                    }
                    if !is_atom(&rhs2) && !full(r"\(.*\)", strip(&rhs2)) {
                        break;
                    }
                    let sign = if op2 == cs("+=") { "+" } else { "-" };
                    let text = format!("{} {sign} {}", st(&rhs), st(strip(&rhs2)));
                    items[m] = [lhs.clone(), cs("="), cs(&text)];
                    items.remove(k);
                    merged = true;
                    break;
                }
                if lhs2 == lhs {
                    break;
                }
            }
            if merged {
                break;
            }
        }
    }
}

/// `_stage(items, floats, taken)`: (index of the first add, (head, stage, type)).
fn stage(items: &mut [Item], floats: &mut Floats, taken: &mut Vec<Text>) -> Option<(usize, (Text, Text, Text))> {
    for k in 0..items.len() {
        let (lhs, op, rhs) = (items[k][0].clone(), items[k][1].clone(), items[k][2].clone());
        if op != cs("=") || !has(floats, &lhs) || !is_load(&rhs) || items.iter().filter(|i| i[0] == lhs).count() != 3 {
            continue;
        }
        let positions: Vec<usize> = (0..items.len()).filter(|&m| items[m][0] == lhs).collect();
        if positions[0] != k || positions.iter().map(|&m| items[m][1].clone()).collect::<Vec<_>>() != vec![cs("="), cs("+="), cs("+=")] {
            continue;
        }
        let (first_add, second_add) = (positions[1], positions[2]);
        if items[..second_add].iter().any(|i| i[0] != lhs && mentions(&i[2], &lhs)) {
            continue;
        }
        if items[second_add + 1..].iter().any(|i| i[0] == lhs && mentions(&i[2], &lhs)) {
            continue;
        }
        let head = fresh(taken, &format!("{}_head", st(&lhs)));
        let stage = fresh(taken, &format!("{}_stage", st(&lhs)));
        let kd = kind(floats, &lhs);
        set_kind(floats, &head, kd.clone());
        set_kind(floats, &stage, kd.clone());
        let add = items[first_add][2].clone();
        items[k] = [head.clone(), cs("="), rhs];
        items[first_add] = [stage.clone(), cs("="), cs(&format!("{} + {}", st(&head), st(&add)))];
        let last = items[second_add][2].clone();
        items[second_add] = [lhs, cs("="), cs(&format!("{} + {}", st(&stage), st(&last)))];
        return Some((first_add, (head, stage, kd)));
    }
    None
}

fn emit(items: &[Item], indent: &[char], staged: Option<usize>, shape: &str) -> Option<Vec<String>> {
    let pad = st(indent);
    let mut rows: Vec<String> = items.iter().map(|i| format!("{pad}{} {} {};", st(&i[0]), st(&i[1]), st(&i[2]))).collect();
    let Some(k) = staged else { return Some(rows) };
    if shape == "plain" {
        return Some(rows);
    }
    let strip_s = |s: &str| st(strip(&cs(s)));
    if shape == "add" {
        let mid = format!("{pad}  {}", strip_s(&rows[k]));
        rows.splice(k..k + 1, [format!("{pad}do {{"), mid, format!("{pad}}} while (0);")]);
        return Some(rows);
    }
    if k == 0 {
        return None;
    }
    let (a, b) = (format!("{pad}  {}", strip_s(&rows[k - 1])), format!("{pad}    {}", strip_s(&rows[k])));
    rows.splice(
        k - 1..k + 1,
        [format!("{pad}do {{"), a, format!("{pad}  do {{"), b, format!("{pad}  }} while (0);"), format!("{pad}}} while (0);")],
    );
    Some(rows)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|goto|volatile)\b|^\s*#|\b(?:for|switch)\b|\bwhile\s*\((?!0\))").search(part.body(), 0).is_some() {
        return vec![];
    }
    let body = lines(&part, source);
    let mut floats = float_names(&body);
    if floats.is_empty() {
        return vec![];
    }
    let Some(first) = (0..body.len()).find(|&i| !body[i].stripped().is_empty() && !is_declaration(body[i].stripped())) else { return vec![] };
    let (statements, stop) = flatten(&body, first, body.len());
    if statements.len() < 8 || stop <= first {
        return vec![];
    }
    let (start, end) = (body[first].start, body[stop - 1].end);
    let tail = slice(source, end, part.end).to_vec();
    let indent = body[first].indent().to_vec();
    let mut taken: Vec<Text> = vec![];
    for n in names(slice(&part.clean, part.opening, part.end)) {
        if !taken.contains(&n) {
            taken.push(n);
        }
    }
    let mut items: Vec<Item> = statements.iter().map(|s| {
        let (l, o, r) = statement(s).unwrap();
        [l, o, strip(&r).to_vec()]
    }).collect();
    let renamed = split_reused(&mut items, &mut floats, &tail, &mut taken);
    let staged = stage(&mut items, &mut floats, &mut taken);
    let keep: Vec<Text> = staged.iter().map(|s| (s.1).0.clone()).collect();
    fold(&mut items, &floats, &tail, &keep);
    if renamed.is_none() && staged.is_none() {
        return vec![];
    }
    let mut declarations: Vec<(Text, Text)> = vec![];
    if let Some(r) = &renamed {
        declarations.push((r.0.clone(), r.2.clone()));
    }
    if let Some(s) = &staged {
        declarations.push(((s.1).0.clone(), (s.1).2.clone()));
        declarations.push(((s.1).1.clone(), (s.1).2.clone()));
    }
    let renamed_tail = match &renamed {
        Some(r) => replace(&tail, &r.1, &r.0),
        None => tail.clone(),
    };
    let last_declaration = (0..first).filter(|&i| declaration(body[i].stripped()).is_some()).max();
    let at = match last_declaration {
        Some(i) => body[i].end,
        None => body[first].start,
    };
    let declared: String = declarations.iter().map(|(n, k)| format!("{}{} {};\n", st(&indent), st(k), st(n))).collect();
    let shapes: &[&str] = if staged.is_some() { &["nest", "add", "plain"] } else { &["plain"] };
    let mut out: Vec<(Text, Text)> = vec![];
    for shape in shapes {
        let Some(rows) = emit(&items, &indent, staged.as_ref().map(|s| s.0), shape) else { continue };
        let mut edits = vec![(at, at, cs(&declared)), (start, end, cs(&(rows.join("\n") + "\n")))];
        if renamed_tail != tail {
            edits.push((end, part.end, renamed_tail.clone()));
        }
        let text = edit(source, &edits);
        if text != source {
            out.push((cs(FAMILY), text));
        }
    }
    out.truncate(LIMIT);
    let _ = contains;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_prefix_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
