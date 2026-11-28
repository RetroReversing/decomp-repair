//! store_value_first_repairs.py: a converted value computed into a local before the store that uses it. Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, span, sub};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "store_value_first";
const LIMIT: usize = 12;
const CASTS: &str = r"(?:s8|u8|s16|u16|s32|u32|int|short|char|float|f32|unsigned\s+(?:char|short|int))";

fn taken_names(clean: &[char]) -> Vec<Text> {
    re(r"\btv\d+\b").find_all(clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(body, 0).is_some() {
        return vec![];
    }
    let base = part.opening + 1;
    let store = re_m(&format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<lhs>{IDENT}[^;=\n]*(?:->|\.|\[)[^;=\n]*?)\s*=(?!=)\s*\((?P<type>{CASTS})\)\s*(?P<rhs>[^;\n]+);[ \t]*$"
    ));
    let floating = re(r"\b(?:f32|float|double)\b|\b\d+\.\d*f?\b|\b\d+f\b");
    let cast_strip = re(&format!(r"\(\s*{CASTS}\s*\)"));
    let call = re(&format!(r"{IDENT}\s*\("));
    let assign = re(r"(?<![=!<>])=(?!=)");
    let mut stores: Vec<Vec<Option<usize>>> = vec![];
    for m in store.find_all(body) {
        let rhs = grp(body, &m, 4).unwrap();
        if call.search(&sub(&cast_strip, &[], rhs, 0), 0).is_some() {
            continue;
        }
        if floating.search(rhs, 0).is_none() || rhs.windows(2).any(|w| w == ['+', '+']) || rhs.windows(2).any(|w| w == ['-', '-']) || assign.search(rhs, 0).is_some() {
            continue;
        }
        stores.push(m);
    }
    if stores.is_empty() {
        return vec![];
    }
    let taken = taken_names(&part.clean);
    let fresh = || -> Vec<Text> {
        (1..10000usize).map(|n| cs(&format!("tv{n}"))).filter(|c| !taken.contains(c)).take(stores.len()).collect()
    };
    let rewrite = |chosen: &[&Vec<Option<usize>>]| -> Text {
        let names = fresh();
        let (mut edits, mut decls): (Vec<Edit>, Vec<String>) = (vec![], vec![]);
        for (k, m) in chosen.iter().enumerate() {
            let local: String = names[k].iter().collect();
            let ty: String = grp(body, m, 3).unwrap().iter().collect();
            let indent: String = grp(body, m, 1).unwrap().iter().collect();
            let lhs: String = grp(body, m, 2).unwrap().iter().collect();
            let rhs: String = grp(body, m, 4).unwrap().iter().collect();
            decls.push(format!("  {ty} {local};"));
            let (a, b) = span(m, 0);
            edits.push((base + a, base + b, cs(&format!("{indent}{local} = ({ty}) {rhs};\n{indent}{lhs} = {local};"))));
        }
        edits.push((base, base, cs(&format!("\n{}", decls.join("\n")))));
        edit(source, &edits)
    };
    let start = |m: &Vec<Option<usize>>| m[0].unwrap();
    let end = |m: &Vec<Option<usize>>| m[1].unwrap();
    let mut chosen: Vec<Vec<&Vec<Option<usize>>>> = vec![stores.iter().collect()];
    if stores.len() > 1 {
        for m in stores.iter().take(4) {
            chosen.push(vec![m]);
        }
    }
    let mut run: Vec<&Vec<Option<usize>>> = vec![&stores[0]];
    let full_key: Vec<usize> = stores.iter().map(start).collect();
    for m in &stores[1..] {
        let last = run[run.len() - 1];
        let gap = slice(body, end(last), start(m));
        if gap.iter().filter(|&&c| c == ';').count() <= 1 {
            run.push(m);
        } else {
            if run.len() > 1 && run.iter().map(|x| start(x)).collect::<Vec<_>>() != full_key {
                chosen.push(run);
            }
            run = vec![m];
        }
    }
    if run.len() > 1 && run.iter().map(|x| start(x)).collect::<Vec<_>>() != full_key {
        chosen.push(run);
    }
    let mut seen: Vec<Vec<usize>> = vec![];
    let mut result = vec![];
    for group in &chosen {
        let key: Vec<usize> = group.iter().map(|m| start(m)).collect();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        result.push((cs(FAMILY), rewrite(group)));
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_value_first_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
