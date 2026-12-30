//! sunk_store_pair_order.py: a constant store written below the call it was put above, and two neighbouring field stores
//! moved together. `variants(source, name)` answers `Err(())` where the Python raises (a leading-zero decimal offset,
//! an unmatched `}`) or `statement_slide._runs` does.
use super::csource::strip;
use super::integer_repair_support::{view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, slice, slice_from};
use super::statement_slide::runs;
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sunk_store_pair_order",
    families: &["sunk_store_pair_order", "store_pair_move"],
    needs: &["source", "name", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sunk_store_pair_order";
const FAMILY_PAIR: &str = "store_pair_move";
const LIMIT: usize = 160;
const PAIR_LIMIT: usize = 40;
const KEYWORDS: [&str; 8] = ["if", "for", "while", "switch", "return", "sizeof", "do", "else"];

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Field {
    Num(i128),
    Name(Text),
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_calls`: the argument text of every call in a statement (casts and keywords aside).
fn calls(text: &[char]) -> Vec<Text> {
    let mut found = vec![];
    let type_end = re(r"(?:\b(?:char|short|int|long|float|double|void|unsigned|signed|[suf](?:8|16|32|64))|\*)\s*$");
    for hit in re(&format!(r"\b({IDENT})\s*\(")).find_all(text) {
        let name = group(text, &hit, 1);
        let s = st(name);
        if KEYWORDS.contains(&s.as_str()) || s == "M2C_FIELD" || type_end.search(name, 0).is_some() {
            continue;
        }
        let (mut depth, mut at) = (1i64, hit[1].unwrap());
        while at < text.len() && depth != 0 {
            depth += (text[at] == '(') as i64 - (text[at] == ')') as i64;
            at += 1;
        }
        found.push(text[hit[1].unwrap()..at - 1].to_vec());
    }
    found
}

fn number(t: &[char]) -> R<i128> {
    let mut end = t.len();
    while end > 0 && "uUlL".contains(t[end - 1]) {
        end -= 1;
    }
    int0(&t[..end])?.map(|v| v as i128).ok_or(())
}

/// `_fields`: {(field, base)}.
fn fields(text: &[char]) -> R<BTreeSet<(Field, Text)>> {
    let mut found = BTreeSet::new();
    let m2c = re(&format!(r"M2C_FIELD\(\s*({IDENT})\s*,[^,()]+,\s*({NUMBER})\s*\)"));
    let offset = re(&format!(r"\(\s*(?:char|u8|s8)\s*\*\s*\)\s*\(?\s*({IDENT})\s*\)?\s*\+\s*({NUMBER})"));
    for pattern in [&m2c, &offset] {
        for m in pattern.find_all(text) {
            found.insert((Field::Num(number(group(text, &m, 2))?), group(text, &m, 1).to_vec()));
        }
    }
    for m in re(&format!(r"\b({IDENT})\s*(?:->|\.)\s*({IDENT})")).find_all(text) {
        found.insert((Field::Name(group(text, &m, 2).to_vec()), group(text, &m, 1).to_vec()));
    }
    Ok(found)
}

struct Store {
    field: Field,
    base: Text,
    reads: BTreeSet<Field>,
    constant: bool,
}

fn store(text: &[char]) -> R<Option<Store>> {
    let mut body = strip(text).to_vec();
    while body.last() == Some(&';') {
        body.pop();
    }
    let body = strip(&body).to_vec();
    let hits = re(r"(?<![=!<>+\-*/&|^%])=(?!=)").find_all(&body);
    if hits.len() != 1 || find(&body, "++") || find(&body, "--") || !calls(&body).is_empty() {
        return Ok(None);
    }
    let (left, right) = (strip(&body[..hits[0][0].unwrap()]).to_vec(), strip(&body[hits[0][1].unwrap()..]).to_vec());
    let written = fields(&left)?;
    if written.len() != 1 {
        return Ok(None);
    }
    let (field, base) = written.into_iter().next().unwrap();
    let reads: BTreeSet<Field> = fields(&right)?.into_iter().map(|(k, _)| k).collect();
    let constant = fullmatch(&[&cs(&format!(r"-?\s*(?:{NUMBER}|[0-9]*\.[0-9]+f?)"))], 0, &right).is_some();
    Ok(Some(Store { field, base, reads, constant }))
}

fn find(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == n.as_slice())
}

fn independent(one: &Store, two: &Store) -> bool {
    one.field != two.field && !two.reads.contains(&one.field) && !one.reads.contains(&two.field)
}

fn pair_moves(stores: &[Option<Store>]) -> Vec<Vec<usize>> {
    let mut found: Vec<(usize, usize, Vec<usize>)> = vec![];
    let count = stores.len();
    for first in 0..count.saturating_sub(1) {
        let pair = [first, first + 1];
        if !pair.iter().all(|&k| stores[k].is_some()) {
            continue;
        }
        for step in [-1i64, 1] {
            let mut at = if step < 0 { first as i64 } else { first as i64 + 1 };
            let mut passed = 0;
            loop {
                at += step;
                if at < 0 || at >= count as i64 || stores[at as usize].is_none() {
                    break;
                }
                let other = stores[at as usize].as_ref().unwrap();
                if !pair.iter().all(|&k| independent(stores[k].as_ref().unwrap(), other)) {
                    break;
                }
                passed += 1;
                let mut order: Vec<usize> = (0..count).filter(|k| !pair.contains(k)).collect();
                let slot = order.iter().position(|&k| k == at as usize).unwrap() + (step > 0) as usize;
                order.splice(slot..slot, pair);
                found.push((passed, first, order));
            }
        }
    }
    found.sort_by_key(|f| (f.0, f.1));
    let mut out: Vec<Vec<usize>> = vec![];
    for (_, _, order) in found {
        if !out.contains(&order) {
            out.push(order);
        }
    }
    out
}

fn sinks(texts: &[Text], stores: &[Option<Store>]) -> R<Vec<(usize, Vec<usize>)>> {
    let mut found = vec![];
    for (index, s) in stores.iter().enumerate() {
        let Some(s) = s else { continue };
        if !s.constant {
            continue;
        }
        let (mut places, mut called) = (vec![], false);
        let base = escape(&s.base).iter().collect::<String>();
        let named = re(&format!(r"\b{base}\b"));
        let assigned = re(&format!(r"\b{base}\s*=(?!=)"));
        for later in index + 1..texts.len() {
            let text = &texts[later];
            if fields(text)?.iter().any(|(f, _)| *f == s.field) {
                break;
            }
            let cs_ = calls(text);
            if cs_.iter().any(|a| named.search(a, 0).is_some()) {
                break;
            }
            if assigned.search(text, 0).is_some() {
                break;
            }
            called = called || !cs_.is_empty();
            if called {
                places.push(later);
            }
        }
        if !places.is_empty() {
            found.push((index, places));
        }
    }
    Ok(found)
}

fn rebuild(source: &[char], run: &[(usize, usize)], order: &[usize]) -> Text {
    let mut child: Text = source[..run[0].0].to_vec();
    for (slot, &index) in order.iter().enumerate() {
        if slot > 0 {
            child.extend_from_slice(slice(source, run[slot - 1].1, run[slot].0));
        }
        child.extend_from_slice(slice(source, run[index].0, run[index].1));
    }
    child.extend_from_slice(slice_from(source, run[run.len() - 1].1));
    child
}

fn sunk(order: &[usize], index: usize, after: usize) -> Vec<usize> {
    let mut o: Vec<usize> = order.iter().copied().filter(|&k| k != index).collect();
    let at = o.iter().position(|&k| k == after).unwrap();
    o.insert(at + 1, index);
    o
}

/// Whether the listing makes a store at `offset` after a `jal` of `callee` (past its delay slot, before the next
/// call) and none between the call before and that delay slot.
fn stored_after(code: &[String], callee: &str, offset: i128) -> bool {
    let zero = if offset == 0 { "|0" } else { "" };
    let store = re(&format!(r"^(?:sw|sh|sb|swc1|sdc1) \$\w+, (?:0x{offset:X}{zero})\(\$(?!sp\))\w+\)$"));
    let is_call = |i: &String| i.starts_with("jal ") || i.starts_with("jalr ");
    let has = |range: &[String]| range.iter().any(|i| store.search(&cs(i), 0).is_some());
    (0..code.len()).filter(|&i| code[i] == format!("jal {callee}")).any(|call| {
        let from = code[..call].iter().rposition(&is_call).map_or(0, |p| p + 2).min(call);
        let start = (call + 2).min(code.len());
        let end = code[start..].iter().position(&is_call).map_or(code.len(), |p| start + p + 2).min(code.len());
        !has(&code[from..start]) && has(&code[start..end])
    })
}

/// Whether the store may go below the statements `passed`: a call among them may read what it writes, so only the
/// target's listing can put the store after that call.
fn may_pass(passed: &[Text], store: &Option<Store>, code: &[String]) -> bool {
    let call = re(&format!(r"\b({IDENT})\s*\("));
    let offset = match store {
        Some(Store { field: Field::Num(n), .. }) => Some(*n),
        _ => None,
    };
    passed.iter().filter(|t| !calls(t).is_empty()).all(|t| {
        let names = call.find_all(t).into_iter().map(|m| st(group(t, &m, 1)));
        let names: Vec<String> = names.filter(|n| !KEYWORDS.contains(&n.as_str()) && n != "M2C_FIELD").collect();
        offset.is_some_and(|o| names.iter().any(|n| stored_after(code, n, o)))
    })
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &str) -> R<Vec<(String, Text)>> {
    let code = super::statement_loads_after_call::instructions(asm);
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let region = slice(&part.clean, part.opening, part.end);
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(region, 0).is_some() {
        return Ok(vec![]);
    }
    let (mut combined, mut pairs): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    let stop = part.clean[part.opening..part.end.min(part.clean.len())].iter().rposition(|&c| c == '}').ok_or(())? + part.opening;
    for run in runs(&part.clean, part.opening + 1, stop)? {
        let texts: Vec<Text> = run.iter().map(|&(s, e)| slice(&part.clean, s, e).to_vec()).collect();
        let mut stores: Vec<Option<Store>> = vec![];
        for t in &texts {
            stores.push(store(t)?);
        }
        let moves = pair_moves(&stores);
        let identity: Vec<usize> = (0..run.len()).collect();
        for order in &moves {
            pairs.push(rebuild(source, &run, order));
        }
        for (index, places) in sinks(&texts, &stores)? {
            let cut = (places[0] + 1).min(identity.len());
            let below: Vec<&Vec<usize>> = moves.iter().filter(|m| m[..cut.min(m.len())] == identity[..cut]).collect();
            let mut orders: Vec<&Vec<usize>> = vec![&identity];
            orders.extend(below);
            for order in orders {
                for &after in &places {
                    let at = order.iter().position(|&k| k == index).unwrap_or(index);
                    let end = order.iter().position(|&k| k == after).unwrap_or(after);
                    let passed: Vec<Text> = order.iter().take(end + 1).skip(at + 1).map(|&k| texts[k].clone()).collect();
                    if !may_pass(&passed, &stores[index], &code) {
                        continue;
                    }
                    combined.push(rebuild(source, &run, &sunk(order, index, after)));
                }
            }
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for (family, children, limit) in [(FAMILY, combined, LIMIT), (FAMILY_PAIR, pairs, PAIR_LIMIT)] {
        let mut taken = 0;
        for child in children {
            if !seen.contains(&child) && taken < limit {
                seen.push(child.clone());
                result.push((family.to_string(), child));
                taken += 1;
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sunk_store_pair_order.variants" => Some(match variants(&text(a[0]), &text(a[1]), &a.get(2).map_or_else(String::new, |t| text(t).iter().collect())) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
