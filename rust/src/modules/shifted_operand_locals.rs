//! shifted_operand_locals.py: the shifted operands of one statement, each computed into a local and shifted there.
use super::integer_repair_support::{address_taken, edit, view, View, INTEGER};
use super::pattern_repairs::{close_paren, contains, finditer, group, re, re_m, span, Edit};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::Regex;
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;

const FAMILY: &str = "shifted_operand_locals";
const LIMIT: usize = 4;

fn type_pat() -> String {
    format!(r"(?:{INTEGER}|unsigned|signed|long)")
}

fn named<'a>(r: &Regex, t: &'a [char], m: &[Option<usize>], n: &str) -> &'a [char] {
    group(t, m, r.names[n])
}

fn words(t: &[char]) -> Vec<Text> {
    re(r"\b[A-Za-z_]\w*").find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}

/// `' '.join(text.split())`.
fn collapse(text: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in text.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_integers(part)`: `{name: type}` of the integer parameters and locals whose address is never taken.
fn integers(part: &View) -> HashMap<Text, Text> {
    let clean = &part.clean;
    let paren = clean[..part.opening].iter().rposition(|&c| c == '(');
    // `rfind('\n', 0, rfind('(', 0, opening))`: an end of -1 cuts the last character
    let limit = match paren {
        Some(p) => p,
        None => clean.len().saturating_sub(1),
    };
    let line = clean[..limit.min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let head = &clean[line..part.opening];
    let declared = re(&format!(r"\b(?P<type>{})\s+(?P<name>[A-Za-z_]\w*)\s*(?=[;=,)])", type_pat()));
    let mut found: HashMap<Text, Text> = HashMap::new();
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    for text in [head, part.body()] {
        for hit in declared.find_all(text) {
            let name = named(&declared, text, &hit, "name").to_vec();
            if seen.contains(&name) {
                found.remove(&name);
            } else if !address_taken(part.body(), &name) {
                found.insert(name.clone(), collapse(named(&declared, text, &hit, "type")));
            }
            seen.insert(name);
        }
    }
    found
}

struct Operand {
    start: usize,
    stop: usize,
    expression: Text,
    kind: &'static str,
    amount: Text,
}

/// `_operands(text, integers)`.
fn operands(text: &[char], integers: &HashMap<Text, Text>) -> Vec<Operand> {
    let cast_re = re(r"\(\s*(?P<type>u32|s32|unsigned\s+int|unsigned|int)\s*\)\s*(?=\()");
    let shift_re = re(r"\s*>>\s*(?P<amount>0[xX][0-9a-fA-F]+|[0-9]+)\s*(?=\))");
    let type_only = cs(&type_pat());
    let arithmetic = cs(r"(?:[A-Za-z_]\w*|0[xX][0-9a-fA-F]+|[0-9]+|<<|>>|[-+*&|^()~\s])+");
    let mut out = vec![];
    let mut taken = 0;
    for opening in re(r"\(").find_all(text).iter().map(|m| m[0].unwrap()) {
        let mut start = opening + 1;
        start += text[start..].iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
        if start < taken {
            continue;
        }
        let cast = cast_re.match_at(text, start);
        let at = cast.as_ref().map_or(start, |c| c[1].unwrap());
        if text.get(at) != Some(&'(') {
            continue;
        }
        let Some(shut) = close_paren(text, at) else { continue };
        let Some(shift) = shift_re.match_at(text, shut) else { continue };
        let expression = strip(&text[at + 1..shut - 1]).to_vec();
        let names: Vec<Text> = words(&expression).into_iter().filter(|w| fullmatch(&[&type_only], 0, w).is_none()).collect();
        if fullmatch(&[&arithmetic], 0, &expression).is_none()
            || names.is_empty()
            || names.iter().any(|w| !integers.contains_key(w))
            || re(r"[-+*&|^<>~]").search(&expression, 0).is_none()
        {
            continue;
        }
        let kind = match &cast {
            Some(c) => {
                if named(&cast_re, text, c, "type").first() == Some(&'u') { "u32" } else { "s32" }
            }
            None => {
                let unsigned = |t: &Text| matches!(t.iter().collect::<String>().as_str(), "u32" | "unsigned" | "unsigned int");
                if names.iter().any(|w| unsigned(&integers[w])) { "u32" } else { "s32" }
            }
        };
        let shift_end = shift[1].unwrap();
        out.push(Operand { start, stop: shift_end, expression, kind, amount: named(&shift_re, text, &shift, "amount").to_vec() });
        taken = shift_end;
    }
    out
}

/// `_plain(text)`.
fn plain(text: &[char]) -> bool {
    let keywords = format!(r"(?:if|else|while|for|do|switch|case|default|goto|break|continue|{}|float|f32|struct|union)\b", type_pat());
    if re(&keywords).match_at(text, 0).is_some() {
        return false;
    }
    if re(r"[A-Za-z_]\w*\s*:(?!:)").match_at(text, 0).is_some()
        || contains(text, "++")
        || contains(text, "--")
        || text.iter().filter(|&&c| c == '(').count() != text.iter().filter(|&&c| c == ')').count()
    {
        return false;
    }
    re(r"(?<![=!<>])=(?!=)|<<=|>>=").find_all(text).len() <= 1
}

fn line(t: &str) -> Text {
    t.chars().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() || contains(source, "__repair_shifted") {
        return vec![];
    }
    let ints = integers(&part);
    let mut out = vec![];
    let mut done = 0;
    let statement_re = re_m(r"^(?P<indent>[ \t]*)(?P<text>[^;{}\s][^;{}]*;)");
    for hit in finditer(&statement_re, &part.clean, part.opening + 1, part.end - 1) {
        let (ts, te) = span(&hit, statement_re.names["text"]);
        let text = &part.clean[ts..te];
        if done == LIMIT || !plain(text) {
            continue;
        }
        let ops = operands(text, &ints);
        if ops.len() < 2 {
            continue;
        }
        done += 1;
        let names: Vec<String> = (0..ops.len()).map(|i| format!("__repair_shifted_{i}")).collect();
        let mut statement = source[ts..te].to_vec();
        for index in (0..ops.len()).rev() {
            let mut next = statement[..ops[index].start].to_vec();
            next.extend(names[index].chars());
            next.extend_from_slice(&statement[ops[index].stop..]);
            statement = next;
        }
        let indent: String = named(&statement_re, &part.clean, &hit, "indent").iter().collect();
        let inner = format!("{indent}    ");
        let expr = |o: &Operand| -> String { o.expression.iter().collect() };
        let amount = |o: &Operand| -> String { o.amount.iter().collect() };
        let mut together: Vec<String> = ops.iter().zip(&names).map(|(o, l)| format!("{} {l} = {};", o.kind, expr(o))).collect();
        together.extend(ops.iter().zip(&names).map(|(o, l)| format!("{l} >>= {};", amount(o))));
        let mut in_turn = vec![format!("{} {} = {};", ops[0].kind, names[0], expr(&ops[0]))];
        for (o, l) in ops[1..].iter().zip(&names[1..]) {
            in_turn.push(format!("{} {l};", o.kind));
        }
        in_turn.push(format!("{} >>= {};", names[0], amount(&ops[0])));
        for (o, l) in ops[1..].iter().zip(&names[1..]) {
            in_turn.push(format!("{l} = {};", expr(o)));
            in_turn.push(format!("{l} >>= {};", amount(o)));
        }
        for lines in [together, in_turn] {
            let mut block = line("{\n");
            for l in lines {
                block.extend(line(&format!("{inner}{l}\n")));
            }
            block.extend(inner.chars());
            block.extend_from_slice(&statement);
            block.push('\n');
            block.extend(indent.chars());
            block.push('}');
            let edits: Vec<Edit> = vec![(ts, te, block)];
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shifted_operand_locals.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
