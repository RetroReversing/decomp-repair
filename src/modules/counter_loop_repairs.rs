//! counter_loop_repairs.py: m2c's masked counter loop written as the `u16` (or `u8`) `for` loop it came from, and the
//! arguments the C never sets dropped. `None` (keep the Python) only where Python raises: the copy's update line found in the
//! blanked text but not in the source text (a comment inside it), or the function missing after a rewrite.
use super::csource::{blank, find, splitlines, strip};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "u16_counter_loop";
const IDENT: &str = r"[A-Za-z_]\w*";
const MOD: &str = r"(?:[-+*/%&|^]|<<|>>)?";

fn st(x: &[char]) -> String {
    x.iter().collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn t(s: &str) -> Text {
    cs(s)
}

fn while_re() -> crate::pyre::Regex {
    re(&format!(
        r"\}}\s*while\s*\(\s*\(u32\)\s*\(({IDENT}) & (0xFFFF|0xFF)\)\s*<\s*(0x[0-9a-fA-F]+|\d+)U?\s*\)\s*;|\}}\s*while\s*\(\s*\(({IDENT}) & (0xFFFF|0xFF)\)\s*<\s*(0x[0-9a-fA-F]+|\d+)U?\s*\)\s*;"
    ))
}

/// `_assigned(var, text)`.
fn assigned(var: &str, text: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){var}\s*{MOD}=(?!=)|(?:\+\+|--)\s*{var}\b|\b{var}\s*(?:\+\+|--)")).search(text, 0).is_some()
}

fn line_start(text: &[char], at: usize) -> usize {
    text[..at.min(text.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

fn remove(text: &[char], a: usize, b: usize) -> Text {
    cat(&[slice(text, 0, a), slice_from(text, b)])
}

/// `_drop_dead_counter(source, name, count)`.
fn drop_dead_counter(source: &[char], name: &[char], count: &str) -> Option<Text> {
    let span = find(source, name)?;
    let clean = blank(source);
    let body = slice(&clean, span.0, span.1);
    let mentions = re(&format!(r"(?<![\w.>]){count}\b")).find_all(body).len();
    let store_p = re_m(&format!(r"^[ \t]*{count} = 0;[ \t]*\n"));
    let decl = |v: &str| re_m(&format!(r"^[ \t]*(?:register\s+)?(?:unsigned\s+|signed\s+)?\w+[\s*]+{v}\s*;[ \t]*\n"));
    let stores = store_p.find_all(body).len();
    let declared = decl(count).find_all(body).len();
    if mentions != stores + declared {
        return Some(source.to_vec());
    }
    let text = cat(&[slice(source, 0, span.0), &sub(&store_p, &[], slice(source, span.0, span.1), 0), slice_from(source, span.1)]);
    let span = find(&text, name)?;
    Some(cat(&[slice(&text, 0, span.0), &sub(&decl(count), &[], slice(&text, span.0, span.1), 1), slice_from(&text, span.1)]))
}

/// `_drop_unset_arguments(source, name)`.
fn drop_unset_arguments(source: &[char], name: &[char]) -> Option<Option<Text>> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = slice(&clean, span.0, span.1).iter().position(|&c| c == '{').map(|p| p + span.0);
    let opening = opening?;
    let end = close(&clean, opening, '{', '}').unwrap_or(clean.len());
    let body = slice(&clean, opening, end);
    let declared: Vec<String> = re_m(&format!(r"^[ \t]*(?:register\s+)?(?:unsigned\s+|signed\s+)?\w+[\s*]+({IDENT})\s*;"))
        .find_all(body)
        .iter()
        .map(|m| st(grp(body, m, 1).unwrap()))
        .collect();
    let unset: Vec<String> = declared
        .into_iter()
        .filter(|v| re(&format!(r"(?<![\w.>]){v}\s*{MOD}=(?!=)|(?&)\s*{v}\b|(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--)")).search(body, 0).is_none())
        .collect();
    let mut text = source.to_vec();
    let mut changed = false;
    let call_p = re(&format!(r"\b({IDENT})\s*\(([^()]*)\)\s*;"));
    for var in &unset {
        let b = blank(&text);
        let calls = finditer(&call_p, &b, 0, b.len());
        for call in calls.iter().rev() {
            let callee = grp(&b, call, 1).unwrap().to_vec();
            if !(span.0 <= call[0].unwrap()) || callee == name {
                continue;
            }
            let inner = grp(&b, call, 2).unwrap();
            let args: Vec<Text> = if !strip(inner).is_empty() { inner.split(|&c| c == ',').map(|a| strip(a).to_vec()).collect() } else { vec![] };
            if args.is_empty() || st(&args[args.len() - 1]) != *var {
                continue;
            }
            let kept: Text = args[..args.len() - 1].iter().map(|a| st(a)).collect::<Vec<_>>().join(", ").chars().collect();
            let (at, call_end2) = (call[4].unwrap(), call[5].unwrap());
            text = cat(&[slice(&text, 0, at), &kept, slice_from(&text, call_end2)]);
            let proto = re_m(&format!(r"^(.*\b{})\s*\([^()]*\)(\s*;)", st(&escape(&callee))));
            if let Some(m) = proto.search(&text, 0) {
                let snapshot = text.clone();
                text = cat(&[slice(&snapshot, 0, m[0].unwrap()), grp(&snapshot, &m, 1).unwrap(), &t("()"), grp(&snapshot, &m, 2).unwrap(), slice_from(&snapshot, m[1].unwrap())]);
            }
            changed = true;
        }
    }
    if !changed {
        return Some(None);
    }
    for var in &unset {
        let b = blank(&text);
        if re(&format!(r"(?<![\w.>]){var}\b")).find_all(&b).len() == 1 {
            let p = re_m(&format!(r"^[ \t]*(?:register\s+)?(?:unsigned\s+|signed\s+)?\w+[\s*]+{var}\s*;[ \t]*\n"));
            text = sub(&p, &[], &text, 1);
        }
    }
    Some(Some(text))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = slice(&clean, span.0, span.1).iter().position(|&c| c == '{').map(|p| p + span.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let mut result: Vec<(String, Text)> = vec![];
    let mut loops = vec![];
    for d in finditer(&re(r"\bdo\s*\{"), slice(&clean, opening, end), 0, end - opening) {
        let start = opening + d[0].unwrap();
        let brace = opening + d[1].unwrap() - 1;
        let Some(closing) = close(&clean, brace, '{', '}') else { continue };
        let Some(hit) = while_re().match_at(&clean, closing - 1) else { continue };
        let (c, m, l) = if hit[2].is_some() && grp(&clean, &hit, 1).map_or(false, |x| !x.is_empty()) { (1, 2, 3) } else { (4, 5, 6) };
        loops.push((start, brace + 1, closing - 1, hit[1].unwrap(), st(grp(&clean, &hit, c).unwrap()), st(grp(&clean, &hit, m).unwrap()), st(grp(&clean, &hit, l).unwrap())));
    }
    for (start, body_start, body_end, while_end, count, mask, limit) in loops {
        let body = slice(&clean, body_start, body_end).to_vec();
        let kind = if mask == "0xFFFF" { "u16" } else { "u8" };
        let stores = finditer(
            &re(&format!(r"(?<![\w.>]){count}\s*{MOD}=(?!=)\s*([^;]*);")),
            slice(&clean, opening, start),
            0,
            start - opening,
        );
        let region = slice(&clean, opening, start);
        let Some(last) = stores.last() else { continue };
        if st(strip(grp(region, last, 1).unwrap())) != "0" {
            continue;
        }
        let step_p = re_m(&format!(r"^[ \t]*(?:\+\+{count}|{count}\+\+|{count} \+= 1|{count} = {count} \+ 1)\s*;[ \t]*\n"));
        let steps = finditer(&step_p, &body, 0, body.len());
        if steps.len() != 1 {
            continue;
        }
        let (s0, s1) = (steps[0][0].unwrap(), steps[0][1].unwrap());
        let mut rest = cat(&[slice(&body, 0, s0), slice_from(&body, s1)]);
        let mut copy: Option<String> = None;
        let prior = re_m(&format!(r"^[ \t]*({IDENT}) = 0 & {mask};[ \t]*\n[ \t]*$")).search(region, 0);
        if let Some(prior) = prior {
            let pc = st(grp(region, &prior, 1).unwrap());
            let upd = re_m(&format!(r"^[ \t]*{pc} = {count} & {mask};[ \t]*\n")).search(&rest, 0);
            if let Some(u) = upd {
                rest = remove(&rest, u[0].unwrap(), u[1].unwrap());
                if assigned(&pc, &rest) {
                    continue;
                }
                copy = Some(pc);
            }
        }
        let masked_p = re(&format!(r"\(\s*{count} & {mask}\s*\)|{count} & {mask}"));
        let plain = sub(&masked_p, &t("__repair_i"), &rest, 0);
        if re(&format!(r"\b{count}\b")).search(&plain, 0).is_some() || assigned("__repair_i", &plain) {
            continue;
        }
        let raw = slice(source, body_start, body_end);
        let mut raw_rest = cat(&[slice(raw, 0, s0), slice_from(raw, s1)]);
        if let Some(c) = &copy {
            let Some(u) = re_m(&format!(r"^[ \t]*{c} = {count} & {mask};[ \t]*\n")).search(&raw_rest, 0) else { return None };
            raw_rest = remove(&raw_rest, u[0].unwrap(), u[1].unwrap());
        }
        raw_rest = sub(&masked_p, &t("__repair_i"), &raw_rest, 0);
        if let Some(c) = &copy {
            raw_rest = sub(&re(&format!(r"(?<![\w.>]){c}\b")), &t("__repair_i"), &raw_rest, 0);
        }
        let ls = line_start(&clean, start);
        let indent: String = slice_from(&clean, ls).iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        let mut loop_text = format!("{{\n{indent}    {kind} __repair_i;\n{indent}    for (__repair_i = 0; __repair_i < {limit}; __repair_i++) {{\n");
        for line in splitlines(&raw_rest) {
            let l = strip(line);
            if !l.is_empty() {
                loop_text.push_str(&format!("{indent}        {}\n", st(l)));
            }
        }
        loop_text.push_str(&format!("{indent}    }}\n{indent}}}"));
        let mut text = cat(&[slice(source, 0, start), &t(&loop_text), slice_from(source, while_end)]);
        if let Some(c) = &copy {
            let p = re_m(&format!(r"^[ \t]*{c} = 0 & {mask};[ \t]*\n(?=[ \t]*\{{\n[ \t]*{kind} __repair_i;)"));
            text = sub(&p, &[], &text, 1);
        }
        text = drop_dead_counter(&text, name, &count)?;
        result.push((FAMILY.to_string(), text.clone()));
        if let Some(dropped) = drop_unset_arguments(&text, name)? {
            result.push((FAMILY.to_string(), dropped));
        }
        if result.len() >= 4 {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_loop_repairs.variants" => variants(&text(a[0]), &text(a[1])).map(|v| list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)]))),
        _ => None,
    }
}
