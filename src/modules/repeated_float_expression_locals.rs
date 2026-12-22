//! Rust-only repair: a float expression written again after stores, computed once into an `f32` local above them.
//!
//! The stores may alias its operands, so each copy reloads; the target computes it once. An N64 quad builder.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "repeated_float_expression_locals",
    families: &["repeated_float_expression_locals"],
    needs: &["source", "name"],
    order: 225,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "repeated_float_expression_locals";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { return vec![] };
    let shape = re(r"\((\w+->\w+) / (\w+->\w+)\) \* (\w+->\w+)");
    let mut found: Vec<(usize, String)> = vec![];
    for m in shape.find_all(body) {
        let text: String = body[m[0].unwrap()..m[1].unwrap()].iter().collect();
        found.push((m[0].unwrap(), text));
    }
    let mut repeated: Vec<String> = vec![];
    for (_, text) in &found {
        if !repeated.contains(text) && found.iter().filter(|f| f.1 == *text).count() > 1 {
            repeated.push(text.clone());
        }
    }
    if repeated.is_empty() || repeated.len() > 8 {
        return vec![];
    }
    // the line that first uses one, where the locals are set
    let first = found.iter().filter(|f| repeated.contains(&f.1)).map(|f| f.0).min().unwrap_or(0);
    let line = body[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: String = body[line..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    let mut child = source.to_vec();
    for (at, text) in found.iter().rev() {
        if let Some(i) = repeated.iter().position(|r| r == text) {
            child.splice(part.opening + at..part.opening + at + text.chars().count(), format!("part{i}").chars());
        }
    }
    let sets: String = repeated.iter().enumerate().map(|(i, t)| format!("{indent}part{i} = {t};\n")).collect();
    child.splice(part.opening + line..part.opening + line, format!("{sets}\n").chars());
    let locals: String = (0..repeated.len()).map(|i| format!("    f32 part{i};\n")).collect();
    let at = part.opening + declarations[0].unwrap();
    child.splice(at..at, locals.chars());
    let mut out = vec![(cs(FAMILY), child.clone())];
    // the whole run of element stores element by element, the locals set above it
    let store = re_m(r"^[ \t]*[\w>-]+\[(\d+)\]\.(\w+) = [^;\n]*;[ \t]*\n");
    let mut runs: Vec<Vec<(usize, usize, u64, String)>> = vec![];
    for m in store.find_all(&child) {
        let index = child[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>().parse().unwrap_or(0);
        let item = (m[0].unwrap(), m[1].unwrap(), index, child[m[4].unwrap()..m[5].unwrap()].iter().collect::<String>());
        // blank lines and the locals' own settings do not end a run
        let joins = runs.last().and_then(|r| r.last()).is_some_and(|l| {
            child[l.1..item.0].iter().collect::<String>().split('\n').all(|x| x.trim().is_empty() || x.trim().starts_with("part"))
        });
        match runs.last_mut() {
            Some(run) if joins => run.push(item),
            _ => runs.push(vec![item]),
        }
    }
    if let Some(run) = runs.into_iter().filter(|r| r.len() >= 4).max_by_key(|r| r.len()) {
        let mut order = run.clone();
        order.sort_by(|a, b| (a.2, &a.3).cmp(&(b.2, &b.3)));
        let mut written: Text = sets.chars().chain(['\n']).collect();
        for item in &order {
            written.extend_from_slice(&child[item.0..item.1]);
        }
        let mut sorted = child.clone();
        sorted.splice(run[0].0..run[run.len() - 1].1, written);
        // the settings left elsewhere go
        let text: String = sorted.iter().collect();
        let block = format!("{sets}\n");
        if text.matches(&block).count() > 1 {
            let first = text.find(&block).unwrap_or(0) + block.len();
            let cleaned = format!("{}{}", &text[..first], text[first..].replacen(&block, "", 1));
            out.push((cs(FAMILY), cleaned.chars().collect()));
        } else {
            out.push((cs(FAMILY), sorted));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_float_expression_locals.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quotient_is_computed_once() {
        let out = variants(&cs("void f(void) {\n    s32 i;\n\n    a->x = (a->p / a->q) * a->r;\n    a->y = -((a->p / a->q) * a->r);\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n    s32 i;\n    f32 part0;\n\n    part0 = (a->p / a->q) * a->r;\n\n    a->x = part0;\n    a->y = -(part0);\n}\n");
    }
}
