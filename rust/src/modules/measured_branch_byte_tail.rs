//! measured_branch_byte_tail.py: distribute a measured shared byte store into both selecting arms.
//! Public: [`variants`]`(source, name, header, rows)`. `None` (`ni`) only where Python raises (`normalized_integer_lines` on a
//! non-ASCII hexadecimal digit, an `int`/`integer` it rejects).
use super::branch_tail_distribution::chain;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_kmc_byte_or::Row;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice, span};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;

fn contains(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == n.as_slice())
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let join = |side: usize| -> Option<Text> {
        let lines: Vec<Text> = rows.iter().map(|r| if side == 1 { r.1.clone() } else { r.2.clone() }).filter(|t| !t.is_empty()).collect();
        let norm = normalized_integer_lines(&lines)?;
        let mut out = vec![];
        for (i, l) in norm.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.extend_from_slice(l);
        }
        Some(out)
    };
    let (target, candidate) = (join(1)?, join(2)?);
    let target_re = rx(
        &[&cs(r"addiu \$v0, \$zero, (?P<other>\d+)\nsb \$v0, (?P<otheroff>\d+)\(\$a0\)\nj [^\n]+\naddiu \$v0, \$zero, (?P<tail>\d+)")],
        0,
    );
    let Some(w) = target_re.search(&target, 0) else { return none };
    let wg = |n: &str| group(&target, &w, target_re.names[n]).to_vec();
    if wg("other") == wg("tail") {
        return none;
    }
    let other: String = wg("other").iter().collect();
    if re(&format!(r"j [^\n]+\naddiu \$v0, \$zero, {other}\b")).search(&candidate, 0).is_none() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__|goto|setjmp|longjmp)\b").search(part.body(), 0).is_some() {
        return none;
    }
    let esc: String = escape(name).iter().collect();
    let sig = rx(&[&cs(&format!(r"\bvoid\s+{esc}\s*\(\s*void\s*\*\s*(?P<obj>{IDENT})\s*\)\s*$"))], 0);
    let Some(sg) = sig.search(slice(&part.clean, 0, part.opening), 0) else { return none };
    let obj = group(&part.clean, &sg, sig.names["obj"]).to_vec();
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let define = re_m(&format!(r"(?m)^\s*#\s*define\s+({IDENT})\b"));
    if finditer(&define, &both, 0, both.len()).iter().any(|m| group(&both, m, 1) == obj.as_slice()) {
        return none;
    }
    let store = rx(
        &[&cs(&format!(
            r"M2C_FIELD\s*\(\s*(?P<obj>{IDENT})\s*,\s*(?:s8|u8)\s*\*\s*,\s*(?P<offset>{NUMBER})\s*\)\s*=\s*(?P<value>{NUMBER})\s*;"
        ))],
        0,
    );
    let (k_obj, k_off, k_val) = (store.names["obj"], store.names["offset"], store.names["value"]);
    let wtail = py_int(&wg("tail"), 10)?;
    let wother = py_int(&wg("other"), 10)?;
    let wotheroff = py_int(&wg("otheroff"), 10)?;
    for hit in re(r"\bif\s*\(").find_all(part.body()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let Some((arms, end)) = chain(&part, start) else { continue };
        if arms.len() != 2 {
            continue;
        }
        let ws = part.clean[end..].iter().take_while(|c| py_isspace(**c)).count();
        let Some(tail) = store.match_at(&part.clean, end + ws) else { continue };
        let tg = |k: usize| group(&part.clean, &tail, k);
        if tg(k_obj) != obj.as_slice() || integer(tg(k_val))? != wtail {
            continue;
        }
        let offset = integer(tg(k_off))?;
        if !contains(&target, &format!("sb $v0, {offset}($a0)")) || !contains(&candidate, &format!("sb $v0, {offset}($a0)")) {
            continue;
        }
        let mut arm_stores: Vec<Vec<Vec<Option<usize>>>> = vec![];
        let mut broke = false;
        for (a, b) in &arms {
            let contents = slice(&part.clean, a + 1, b - 1);
            let hits = finditer(&store, contents, 0, contents.len());
            let mut rest: Text = vec![];
            let mut last = 0;
            for h in &hits {
                let (s0, e0) = span(h, 0);
                rest.extend_from_slice(&contents[last..s0]);
                last = e0;
            }
            rest.extend_from_slice(&contents[last..]);
            if hits.is_empty() || !rest.iter().all(|c| py_isspace(*c)) || hits.iter().any(|x| group(contents, x, k_obj) != obj.as_slice()) {
                broke = true;
                break;
            }
            arm_stores.push(hits);
        }
        if broke {
            continue;
        }
        let contents0 = slice(&part.clean, arms[0].0 + 1, arms[0].1 - 1);
        let mut found = false;
        for x in &arm_stores[0] {
            if integer(group(contents0, x, k_off))? == wotheroff && integer(group(contents0, x, k_val))? == wother {
                found = true;
                break;
            }
        }
        if !found {
            continue;
        }
        let (ts, te) = span(&tail, 0);
        let text = slice(source, ts, te);
        if text != slice(&part.clean, ts, te) {
            continue;
        }
        let mut insert = cs("\n                ");
        insert.extend_from_slice(text);
        insert.extend_from_slice(&cs("\n            "));
        return Some(vec![(
            "measured_branch_byte_tail".to_string(),
            edit(source, &[(arms[0].1 - 1, arms[0].1 - 1, insert.clone()), (arms[1].1 - 1, arms[1].1 - 1, insert), (ts, te, vec![])]),
        )]);
    }
    none
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_branch_byte_tail.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
