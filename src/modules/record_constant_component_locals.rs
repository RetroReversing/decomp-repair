//! A run of records filled with integer constants, one local per component, set before the records that change it.
//!
//! SN N64 GCC 2.7.2 (`-O2`), a shadow-vertex builder: `V[vi].ob[0] = 0; ... V[vi].cn[3] = 0xD0; V[vi + 1].ob[0] = 0;
//! ...` over twelve records. The target loads each component into a register of its own again for every record, and a
//! few records store the colour before the position: the source held the components in locals, the colour set through
//! `r = g = b = 0; b = 0xFF;` (10953 -> 0; without the chain 1760, every record set 1530).
//!
//! Every value stored is the literal the source wrote, held in an `s32` local of its own on the way, so the program
//! stores the same values in the same order. The run must be whole statements with only space between them.
use super::cs;
use super::integer_repair_support::view;
use super::line_scan::declaration_end;
use super::pattern_repairs::{finditer, re, re_m};

const FAMILY: &str = "record_constant_component_locals";

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 194,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

struct Store {
    span: (usize, usize),
    record: String,
    field: String,
    element: usize,
    value: String,
}

/// The first run of at least four records' constant stores.
fn run(clean: &[char], from: usize, to: usize) -> Option<Vec<Store>> {
    let store = re_m(
        r"^[ \t]*([A-Za-z_]\w*\[\s*[A-Za-z_]\w*(?:\s*\+\s*\d+)?\s*\])\.([A-Za-z_]\w*)\[(\d)\]\s*=\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\s*;",
    );
    let text = |m: &[Option<usize>], k: usize| clean[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().filter(|c| !c.is_whitespace()).collect::<String>();
    let mut group: Vec<Store> = vec![];
    for m in finditer(&store, clean, from, to) {
        let start = m[0].unwrap() + clean[m[0].unwrap()..].iter().take_while(|c| c.is_whitespace()).count();
        let next = Store { span: (start, m[1].unwrap()), record: text(&m, 1), field: text(&m, 2), element: text(&m, 3).parse().ok()?, value: text(&m, 4) };
        if let Some(last) = group.last() {
            if !clean[last.span.1..start].iter().all(|c| c.is_whitespace()) {
                if records(&group) >= 4 {
                    return Some(group);
                }
                group.clear();
            }
        }
        group.push(next);
    }
    (records(&group) >= 4).then_some(group)
}

fn records(group: &[Store]) -> usize {
    let mut seen: Vec<&str> = vec![];
    for s in group {
        if !seen.contains(&s.record.as_str()) {
            seen.push(&s.record);
        }
    }
    seen.len()
}

fn local(s: &Store) -> String {
    format!("{}_{}", s.field, s.element)
}

/// The assignments set before one record's stores: a four-element field's last element first, then its other three as
/// one chain when they agree (or, with `chain`, when two agree), the rest in the order stored.
fn settings(record: &[&Store], chain: bool) -> Vec<(String, Vec<String>)> {
    let one = |p: &Store| (format!("{} = {};", local(p), p.value), vec![local(p)]);
    let mut done: Vec<&str> = vec![];
    let (mut first, mut rest) = (vec![], vec![]);
    for s in record {
        if done.contains(&s.field.as_str()) {
            continue;
        }
        done.push(&s.field);
        let mut parts: Vec<&&Store> = record.iter().filter(|o| o.field == s.field).collect();
        parts.sort_by_key(|p| p.element);
        if parts.len() == 4 && parts.iter().enumerate().all(|(k, p)| p.element == k) {
            first.push(one(parts[3]));
            let three = &parts[..3];
            let common = three.iter().find(|p| three.iter().filter(|o| o.value == p.value).count() >= 2);
            let all = three.iter().all(|p| p.value == three[0].value);
            match common {
                Some(c) if all || chain => {
                    // the chain and what follows it are one step: a change of any of the three sets them all
                    let names: String = three.iter().map(|p| format!("{} = ", local(p))).collect();
                    let all_three: Vec<String> = three.iter().map(|p| local(p)).collect();
                    first.push((format!("{names}{};", c.value), all_three.clone()));
                    first.extend(three.iter().filter(|p| p.value != c.value).map(|p| (format!("{} = {};", local(p), p.value), all_three.clone())));
                }
                _ => first.extend(three.iter().map(|p| one(p))),
            }
        } else {
            rest.extend(parts.iter().map(|p| one(p)));
        }
    }
    first.extend(rest);
    first
}

fn written(source: &[char], group: &[Store], declarations: usize, chain: bool, every: bool) -> Text {
    let indent_of = |at: usize| {
        let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        source[line..at].iter().take_while(|&&c| c == ' ' || c == '\t').collect::<String>()
    };
    let indent = indent_of(group[0].span.0);
    let mut names: Vec<String> = vec![];
    for s in group {
        if !names.contains(&local(s)) {
            names.push(local(s));
        }
    }
    let mut out = source[..declarations].to_vec();
    for n in &names {
        out.extend(cs(&format!("\n{indent}s32 {n};")));
    }
    let mut at = declarations;
    let mut record = String::new();
    // what each local holds so far
    let mut held: Vec<(String, String)> = vec![];
    for s in group {
        out.extend_from_slice(&source[at..s.span.0]);
        if s.record != record {
            record = s.record.clone();
            let of: Vec<&Store> = group.iter().filter(|o| o.record == record).collect();
            let changed: Vec<String> = of.iter().filter(|o| held.iter().all(|(n, v)| *n != local(o) || *v != o.value)).map(|o| local(o)).collect();
            for (line, sets) in settings(&of, chain) {
                if !every && sets.iter().all(|n| !changed.contains(n)) {
                    continue;
                }
                out.extend(cs(&format!("{line}\n{indent}")));
            }
            for o in &of {
                held.retain(|(n, _)| *n != local(o));
                held.push((local(o), o.value.clone()));
            }
        }
        out.extend(cs(&format!("{}.{}[{}] = {};", s.record, s.field, s.element, local(s))));
        at = s.span.1;
    }
    out.extend_from_slice(&source[at..]);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(group) = run(&part.clean, part.opening + 1, part.end) else { return vec![] };
    let Some(declarations) = declaration_end(&part) else { return vec![] };
    if declarations > group[0].span.0 {
        return vec![];
    }
    let text: String = source.iter().collect();
    if group.iter().any(|s| re(&format!(r"\b{}\b", local(s))).search(&cs(&text), 0).is_some()) {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (chain, every) in [(true, false), (false, false), (true, true)] {
        let child = written(source, &group, declarations, chain, every);
        if !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.into(), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_constant_component_locals.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_on(body: &str) -> Vec<String> {
        let source = format!("void f(s32 i) {{\n    s32 n;\n\n{body}}}\n");
        variants(&cs(&source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    fn record(k: usize, c: &str) -> String {
        format!("    V[i + {k}].p[0] = {k};\n    V[i + {k}].c[0] = 0;\n    V[i + {k}].c[1] = 0;\n    V[i + {k}].c[2] = {c};\n    V[i + {k}].c[3] = 9;\n")
    }

    #[test]
    fn holds_each_component_in_a_local() {
        let body: String = (0..4).map(|k| record(k, "0xFF")).collect();
        let got = run_on(&body);
        assert_eq!(got.len(), 3);
        assert!(got[0].contains("s32 c_2;"), "{}", got[0]);
        assert!(got[0].contains("c_3 = 9;\n    c_0 = c_1 = c_2 = 0;\n    c_2 = 0xFF;\n    p_0 = 0;\n    V[i+0].p[0] = p_0;"), "{}", got[0]);
        assert!(got[0].contains("V[i+0].c[3] = c_3;\n    p_0 = 1;\n    V[i+1].p[0] = p_0;"), "{}", got[0]);
        assert!(got[1].contains("c_0 = 0;\n    c_1 = 0;\n    c_2 = 0xFF;"), "{}", got[1]);
        assert!(got[2].contains("V[i+0].c[3] = c_3;\n    c_3 = 9;\n    c_0 = c_1 = c_2 = 0;"), "{}", got[2]);
    }

    #[test]
    fn declines() {
        // three records, a value that is no literal, a statement between, a name in use
        let three: String = (0..3).map(|k| record(k, "1")).collect();
        assert!(run_on(&three).is_empty());
        let four: String = (0..4).map(|k| record(k, "1")).collect();
        assert!(run_on(&four.replace("p[0] = 2;", "p[0] = n;")).is_empty());
        assert!(run_on(&four.replace("    V[i + 2].p[0]", "    g();\n    V[i + 2].p[0]")).is_empty());
        assert!(run_on(&format!("{four}    g(c_0);\n")).is_empty());
    }
}
