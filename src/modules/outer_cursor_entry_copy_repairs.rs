//! Stage a copy of an initialized outer-loop cursor at the inner loop's entry.
use super::arm_flow_kit::{matching, units};
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, sub};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::operand_lifetime_repairs::escaped;
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{group, re, re_m, rstrip, lstrip, slice, slice_from, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "outer_cursor_entry_copy";
const LIMIT: usize = 8;
const PREFIX: &str = "__repair_entry_";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_written(x, text)`.
fn written(x: &[char], text: &[char]) -> bool {
    let x = st(&escape(x));
    re(&format!(
        r"(?<![\w.>]){x}\b(?:\s*\))*\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)|(?:\+\+|--)\s*\(*\s*{x}\b|\b{x}\b(?:\s*\))*\s*(?:\+\+|--)|(?&)\s*{x}\b"
    ))
    .search(text, 0)
    .is_some()
}

fn declaration(part: &View, x: &[char]) -> Option<(Text, usize)> {
    let rest = &part.clean[part.opening..part.end];
    let hits = re_m(&format!(
        r"^[ \t]*((?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*[ \t]*\**)[ \t]*{}[ \t]*;",
        st(&escape(x))
    ))
    .find_all(rest);
    let [hit] = hits.as_slice() else { return None };
    // `' '.join(s.replace('*', ' * ').split()).replace(' * ', ' *')`
    let mut spaced = vec![];
    for &c in group(rest, hit, 1) {
        if c == '*' {
            spaced.extend([' ', '*', ' ']);
        } else {
            spaced.push(c);
        }
    }
    let mut words: Vec<Text> = vec![];
    let mut cur: Text = vec![];
    for c in spaced {
        if crate::scan::py_isspace(c) {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    let joined = words.iter().map(|w| st(w)).collect::<Vec<_>>().join(" ");
    let k = joined.replace(" * ", " *");
    if re(r"\b(?:const|volatile|_Atomic|static|struct|union|enum|register)\b").search(&cs(&k), 0).is_some() || k.contains('[') {
        return None;
    }
    Some((cs(&k), part.opening + hit[0]?))
}

/// Return true only when a preceding standalone assignment dominates the
/// insertion. A write in a sibling statement's conditional body proves
/// nothing about the value here. The insertion itself must be between units.
fn initialized_at(part: &View, at: usize, declaration: usize, name: &str) -> bool {
    let clean = &part.clean;
    let path = block_path(part, at);
    let Some(&innermost) = path.last() else { return false };
    if !path.starts_with(&block_path(part, declaration)) {
        return false;
    }
    let assignment = re(&format!(r"^{name}\s*=(?!=)\s*([^;{{}}]+);$"));
    let self_reference = re(&format!(r"\b{name}\b"));
    let mut initialized = false;
    for opening in path {
        let Some(close) = matching(clean, opening) else { return false };
        let Some(statements) = units(clean, opening + 1, close) else { return false };
        for (start, end) in statements {
            if end > at {
                if opening == innermost && start < at {
                    return false;
                }
                break;
            }
            if start > declaration && assignment.match_at(&clean[start..end], 0).is_some_and(|m| {
                self_reference.search(group(&clean[start..end], &m, 1), 0).is_none()
            }) {
                initialized = true;
            }
        }
    }
    initialized
}

fn no_bypassing_jump(part: &View, inner: (usize, usize)) -> bool {
    let body = part.body();
    let goto = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let jumps = goto.find_all(body);
    if jumps.len() != re(r"\bgoto\b").find_all(body).len() {
        return false;
    }
    let inside = &part.clean[inner.0..inner.1];
    jumps.iter().all(|m| {
        let at = part.opening + 1 + m[0].unwrap();
        let label = st(&escape(group(body, m, 1)));
        at >= inner.0 && at < inner.1
            && re_m(&format!(r"^[ \t]*{label}[ \t]*:(?!:)")).search(inside, 0).is_some()
    })
}

fn leading_blank(t: &[char]) -> Text {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    variants_with_header(source, name, &[])
}

fn variants_with_header(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if super::pattern_repairs::contains(&part.clean, PREFIX) {
        return vec![];
    }
    let clean = &part.clean;
    if re(r"\b(?:switch|case|default|asm|__asm|__asm__|setjmp|longjmp)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(clean);
    let directives = re_m(r"^[ \t]*#[^\n]*").find_all(&context);
    let spans = loops_of(clean, part.opening, part.end);
    let mut pairs = vec![];
    for &o in &spans {
        for &i in &spans {
            if o.0 < i.0 && i.1 <= o.1 {
                pairs.push((o, i));
            }
        }
    }
    let ident = re(IDENT);
    let mut out: Vec<Text> = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    for (outer, inner) in pairs {
        if !no_bypassing_jump(&part, inner) {
            continue;
        }
        let mut outside = slice(clean, outer.0, inner.0).to_vec();
        outside.extend_from_slice(slice(clean, inner.1, outer.1));
        let inside = slice(clean, inner.0, inner.1);
        let mut names: Vec<Text> = vec![];
        for m in ident.find_all(inside) {
            let w = inside[m[0].unwrap()..m[1].unwrap()].to_vec();
            if !names.contains(&w) {
                names.push(w);
            }
        }
        for x in names {
            if seen.contains(&x) || !written(&x, &outside) || written(&x, inside) || escaped(part.body(), &x) {
                continue;
            }
            let Some((k, declared_at)) = declaration(&part, &x) else { continue };
            let xs = st(&escape(&x));
            let mentions = re(&format!(r"\b(?:{xs}|goto|switch|case|default|asm|__asm|__asm__)\b|##|\\[ \t]*$"));
            if directives.iter().any(|d| mentions.search(group(&context, d, 0), 0).is_some()) {
                continue;
            }
            let reads = re(&format!(r"(?<![\w.>]){xs}\b"));
            if reads.search(inside, 0).is_none() {
                continue;
            }
            let mut local = cs(PREFIX);
            local.extend_from_slice(&x);
            let replaced = sub(&reads, slice(source, inner.0, inner.1), &local);
            let mut dtext = cs("\n  ");
            dtext.extend_from_slice(&k);
            if !k.ends_with(&['*']) {
                dtext.push(' ');
            }
            dtext.extend_from_slice(&local);
            dtext.push(';');
            let decl: Edit = (part.opening + 1, part.opening + 1, dtext);
            let scope = block_path(&part, inner.0);
            let line = (clean[..inner.0.min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)) as usize;
            let between = slice(clean, line, inner.0);
            let alone = lstrip(rstrip(between)).is_empty();
            let indent = if alone { leading_blank(between) } else { cs("  ") };
            let mut places: Vec<(usize, Text)> = vec![];
            if let Some(&open) = scope.last() {
                let head = open + 1;
                if head > outer.0 {
                    if let Some(newline) = clean[head..inner.0].iter().position(|&c| c == '\n') {
                        let at = head + newline + 1;
                        let lead = leading_blank(slice_from(clean, at));
                        places.push((at, if lead.is_empty() { indent.clone() } else { lead }));
                    }
                }
            }
            places.push((if alone { line } else { inner.0 }, indent.clone()));
            let mut emitted = false;
            for (at, pad) in places {
                if block_path(&part, at) != scope
                    || written(&x, &clean[at..inner.0])
                    || !initialized_at(&part, at, declared_at, &xs)
                {
                    continue;
                }
                emitted = true;
                let mut ins = pad;
                ins.extend_from_slice(&local);
                ins.extend(cs(" = "));
                ins.extend_from_slice(&x);
                ins.extend(cs(";\n"));
                out.push(edit(source, &[decl.clone(), (at, at, ins), (inner.0, inner.1, replaced.clone())]));
            }
            if emitted { seen.insert(x); }
        }
    }
    let mut result: Vec<Text> = vec![];
    for t in out {
        if t != source && !result.contains(&t) {
            result.push(t);
        }
    }
    result.into_iter().take(LIMIT).map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "outer_cursor_entry_copy_repairs.variants" => {
            let header = a.get(2).filter(|&&item| item != "none").map_or_else(Vec::new, |item| text(item));
            Some(list(&variants_with_header(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASSIGNED_IN_ARM: &str = r#"
void f(s32 flag, f64 amount) {
    f64 delta;
    do { if (flag) {
        delta = amount;
        do {
            consume(delta);
        } while (0);
    } } while (0);
}
"#;

    fn candidates(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, text)| st(&text)).collect()
    }

    #[test]
    fn copies_after_the_initialization_in_the_branch() {
        let out = candidates(ASSIGNED_IN_ARM);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("delta = amount;\n        __repair_entry_delta = delta;"));
        assert!(out[0].contains("consume(__repair_entry_delta);"));
    }

    #[test]
    fn a_later_or_conditional_store_proves_no_initialized_value() {
        let after = ASSIGNED_IN_ARM
            .replace("        delta = amount;\n", "")
            .replace("} while (0);\n    }", "} while (0);\n        delta = amount;\n    }");
        let conditional = ASSIGNED_IN_ARM.replace("delta = amount;", "if (flag > 1) delta = amount;");
        let self_assignment = ASSIGNED_IN_ARM.replace("delta = amount;", "delta = delta + amount;");
        for source in [after, conditional, self_assignment] {
            assert!(candidates(&source).is_empty(), "{source}");
        }
    }

    #[test]
    fn an_ancestor_initializer_permits_a_copy_before_the_inner_loop() {
        let source = ASSIGNED_IN_ARM.replace("    do { if", "    delta = amount;\n    do { if");
        let out = candidates(&source);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("delta = amount;\n        __repair_entry_delta = delta;"));
        let only_ancestor = source.replace("        delta = amount;", "");
        // Keep an outer-loop cursor write after the inner loop.
        let only_ancestor = only_ancestor.replace("} while (0);\n    }", "} while (0);\n        delta += amount;\n    }");
        assert!(!candidates(&only_ancestor).is_empty());
    }

    #[test]
    fn refuses_labels_that_can_bypass_the_snapshot_and_unbraced_insertion() {
        let bypass = ASSIGNED_IN_ARM
            .replace("    do { if", "    if (!flag) goto into_loop;\n    do { if")
            .replace("            consume(delta);", "        into_loop:\n            consume(delta);");
        assert!(candidates(&bypass).is_empty());
        let unbraced = ASSIGNED_IN_ARM.replace("        do {", "        if (flag > 1)\n        do {");
        assert!(candidates(&unbraced).is_empty());
    }
}
