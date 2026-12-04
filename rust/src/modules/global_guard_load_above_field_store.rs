//! Rust-only repair: a global an `if` tests, read into a local above the stores through a pointer or a field in front
//! of the test.
//!
//! ```text
//! M2C_FIELD(arg0, s16 *, 0x64) = 0;        staged_field_global0 = sTwoPlayerMode;
//! if (sTwoPlayerMode == 0) {          ->   M2C_FIELD(arg0, s16 *, 0x64) = 0;
//!     ...                                  if (staged_field_global0 == 0) {
//! ```
//!
//! GCC cannot move the global's load above a store that may alias it, so a target that loads the flag first
//! (`lbu; bnez; sh $zero` in the delay slot) had it in a local. `global_guard_load_early` passes only stores to plain
//! names; this family passes stores through `M2C_FIELD(...)`, `p->f`, `x.f`, `a[i]` and `*p` too (a run with at least
//! one of them), the tested name being an `extern` non-volatile scalar or pointer global. Each test gets a child of
//! its own, and one more child stages every such test at once: two arms of one state machine that each cleared a
//! field before testing the mode flag needed both (SN GCC 2.8.1, a 2011-instruction N64 player update, 12615 ->
//! 12505, one child; each arm alone gave 12565). A byte or halfword global is also offered in an `s32` local: the
//! narrow one keeps an `andi 0xff` the target does not have (4170 -> 4070 on the same function). Proposals; the byte
//! judge decides.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, rstrip};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_guard_load_above_field_store",
    families: &["global_guard_load_above_field_store"],
    needs: &["source", "name", "header"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "global_guard_load_above_field_store";
const LIMIT: usize = 12;
const CONSTANT: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*|NULL";
const TYPE_WORD: &str = r"(?:unsigned|signed|char|short|int|long|[su](?:8|16|32)|[A-Z]\w*)";

fn global_type(text: &[char], name: &[char]) -> Option<Text> {
    let n: String = escape(name).into_iter().collect();
    let found = re(&format!(
        r"\bextern\s+((?:{TYPE_WORD}\s+)*{TYPE_WORD})(\s*\**)\s*\b{n}\s*;"
    ))
    .search(text, 0)?;
    let mut out = group(text, &found, 1).to_vec();
    let ptrs = strip(group(text, &found, 2));
    if !ptrs.is_empty() {
        out.push(' ');
        out.extend_from_slice(ptrs);
    }
    Some(out)
}

/// One staging site: where the read goes, its indent, and the tested name's span in the condition.
struct Site {
    start: usize,
    indent: Text,
    low: usize,
    high: usize,
    tested: Text,
    kind: Text,
    narrow: bool,
}

fn apply(source: &[char], opening: usize, sites: &[&Site], first: usize, wide: bool) -> Text {
    let mut text = source.to_vec();
    let mut order: Vec<(usize, &Site)> = sites.iter().enumerate().map(|(i, s)| (first + i, *s)).collect();
    order.sort_by(|a, b| b.1.start.cmp(&a.1.start));
    for (n, site) in &order {
        let local = cs(&format!("staged_field_global{n}"));
        let mut changed = Vec::with_capacity(text.len() + 64);
        changed.extend_from_slice(&text[..site.start]);
        changed.extend_from_slice(&site.indent);
        changed.extend_from_slice(&local);
        changed.extend_from_slice(&cs(" = "));
        changed.extend_from_slice(&site.tested);
        changed.extend_from_slice(&cs(";\n"));
        changed.extend_from_slice(&text[site.start..site.low]);
        changed.extend_from_slice(&local);
        changed.extend_from_slice(&text[site.high..]);
        text = changed;
    }
    let mut decls = Vec::new();
    let mut numbered: Vec<(usize, &Site)> = order.clone();
    numbered.sort_by_key(|(n, _)| *n);
    for (n, site) in numbered {
        decls.extend_from_slice(&cs("\n    "));
        if wide && site.narrow {
            decls.extend_from_slice(&cs("s32"));
        } else {
            decls.extend_from_slice(&site.kind);
        }
        decls.extend_from_slice(&cs(&format!(" staged_field_global{n};")));
    }
    let mut out = Vec::with_capacity(text.len() + decls.len());
    out.extend_from_slice(&text[..opening + 1]);
    out.extend_from_slice(&decls);
    out.extend_from_slice(&text[opening + 1..]);
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean[part.opening..part.end];
    if re(r"\bstaged_field_global\d").search(body, 0).is_some() {
        return vec![];
    }
    let mut declarations = Vec::with_capacity(header.len() + 1 + source.len());
    declarations.extend_from_slice(header);
    declarations.push('\n');
    declarations.extend_from_slice(source);
    let if_re = re_m(r"^[ \t]*if\s*\(");
    let test_re = re(&format!(
        r"\s*(?:!\s*)?(?P<name>{IDENT})\s*(?:(?:==|!=|<=|>=|<|>)\s*(?:{CONSTANT})\s*)?(?=\)\s*$|&&|\|\|)"
    ));
    let plain_re = re(&format!(
        r"(?:(?P<indent>[ \t]*)(?P<target>{IDENT})\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)(?P<value>[^;{{}}()?]*);[ \t]*)\Z"
    ));
    let pointer_re = re(&format!(
        r"(?:(?P<indent>[ \t]*)(?P<target>M2C_FIELD\([^;={{}}]*\)|\*[^;={{}}]*|{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\[[^\];={{}}]*\])+)\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)(?P<value>[^;{{}}()?]*(?:\([^;{{}}()?]*\)[^;{{}}()?]*)*);[ \t]*)\Z"
    ));
    let call_re = re(&format!(r"\b{IDENT}\s*\("));
    let mut sites: Vec<Site> = Vec::new();
    for test in finditer(&if_re, &part.clean, part.opening, part.end) {
        let paren = test[1].unwrap() - 1;
        let Some(stop) = close_paren(&part.clean, paren) else { continue };
        let mut cond_plus = part.clean[paren + 1..stop - 1].to_vec();
        cond_plus.push(')');
        let Some(head) = test_re.match_at(&cond_plus, 0) else { continue };
        let tested = gn(&cond_plus, &head, &test_re, "name");
        if tested == cs("M2C_FIELD") {
            continue;
        }
        let Some(kind) = global_type(&declarations, &tested) else { continue };
        let mut first: Option<(usize, Text)> = None;
        let mut through_pointer = false;
        let mut end = test[0].unwrap();
        loop {
            let start = (rfind_char(&part.clean, '\n', end.saturating_sub(1)) + 1) as usize;
            let mut line = &part.clean[start..end];
            while line.last() == Some(&'\n') {
                line = &line[..line.len() - 1];
            }
            let (indent, pointer) = if let Some(m) = plain_re.match_at(line, 0) {
                if gn(line, &m, &plain_re, "target") == tested {
                    break;
                }
                (gn(line, &m, &plain_re, "indent"), false)
            } else if let Some(m) = pointer_re.match_at(line, 0) {
                let value = gn(line, &m, &pointer_re, "value");
                let target = gn(line, &m, &pointer_re, "target");
                let named = |t: &[char]| re(&format!(r"\b{}\b", escape(&tested).into_iter().collect::<String>())).search(t, 0).is_some();
                if named(&value) || named(&target) {
                    break;
                }
                if call_re.search(&value, 0).is_some_and(|c| !group(&value, &c, 0).starts_with(&cs("M2C_FIELD")[..])) {
                    break;
                }
                (gn(line, &m, &pointer_re, "indent"), true)
            } else {
                break;
            };
            let before = rstrip(&part.clean[..start]);
            if !matches!(before.last(), Some(';' | '{' | '}')) {
                break;
            }
            through_pointer |= pointer;
            first = Some((start, indent));
            end = start;
        }
        let Some((start, indent)) = first else { continue };
        if !through_pointer {
            continue;
        }
        let (hs, he) = gspan(&head, &test_re, "name").unwrap();
        let narrow = matches!(kind.iter().collect::<String>().as_str(), "u8" | "s8" | "u16" | "s16" | "unsigned char" | "signed char" | "char" | "short" | "unsigned short");
        sites.push(Site { start, indent, low: paren + 1 + hs, high: paren + 1 + he, tested, kind, narrow });
        if sites.len() >= LIMIT {
            break;
        }
    }
    let mut found = Vec::new();
    let any_narrow = sites.iter().any(|s| s.narrow);
    if sites.len() > 1 {
        let all: Vec<&Site> = sites.iter().collect();
        found.push((cs(FAMILY), apply(source, part.opening, &all, 0, false)));
        if any_narrow {
            found.push((cs(FAMILY), apply(source, part.opening, &all, 0, true)));
        }
    }
    for site in &sites {
        found.push((cs(FAMILY), apply(source, part.opening, &[site], 0, false)));
        if site.narrow {
            found.push((cs(FAMILY), apply(source, part.opening, &[site], 0, true)));
        }
    }
    found.truncate(LIMIT);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "global_guard_load_above_field_store.variants" || a.len() < 2 {
        return None;
    }
    let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
    let v = variants(&text(a[0]), &text(a[1]), &header);
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern u8 sTwoPlayerMode;\nvoid stop(s32);\n\nvoid func(void *arg0) {\n    s32 a;\n    if (M2C_FIELD(arg0, s16 *, 0x64) != 0) {\n        M2C_FIELD(arg0, s16 *, 0x64) = 0;\n        if (sTwoPlayerMode == 0) {\n            a = 4;\n            goto done;\n        }\n    } else if (M2C_FIELD(arg0, s16 *, 0x66) != 0) {\n        M2C_FIELD(arg0, s16 *, 0x66) = 0;\n        if (sTwoPlayerMode == 0) {\n            a = 5;\n            goto done;\n        }\n    }\n    return;\ndone:\n    stop(a);\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func"), &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn stages_every_arm_in_one_child_then_each_alone() {
        let found = children(SOURCE);
        assert_eq!(found.len(), 6);
        assert!(found[1].contains("{\n    s32 staged_field_global0;\n    s32 staged_field_global1;\n"));
        let all = &found[0];
        assert!(all.contains("{\n    u8 staged_field_global0;\n    u8 staged_field_global1;\n"));
        assert!(all.contains("        staged_field_global0 = sTwoPlayerMode;\n        M2C_FIELD(arg0, s16 *, 0x64) = 0;\n        if (staged_field_global0 == 0) {"));
        assert!(all.contains("        staged_field_global1 = sTwoPlayerMode;\n        M2C_FIELD(arg0, s16 *, 0x66) = 0;\n        if (staged_field_global1 == 0) {"));
        assert!(found[2].contains("if (staged_field_global0 == 0) {") && found[2].contains("0x66) = 0;\n        if (sTwoPlayerMode == 0)"));
    }

    #[test]
    fn pointer_and_arrow_stores_count() {
        let src = SOURCE.replace("M2C_FIELD(arg0, s16 *, 0x64) = 0;", "p->count = 0;").replace("M2C_FIELD(arg0, s16 *, 0x66) = 0;", "*q = 1;");
        assert_eq!(children(&src).len(), 6);
    }

    #[test]
    fn not_for_plain_stores_calls_or_the_tested_name() {
        assert!(children(&SOURCE.replace("M2C_FIELD(arg0, s16 *, 0x64) = 0;", "a = 0;").replace("M2C_FIELD(arg0, s16 *, 0x66) = 0;", "a = 1;")).is_empty());
        let one = SOURCE.replace("M2C_FIELD(arg0, s16 *, 0x64) = 0;", "M2C_FIELD(arg0, s16 *, 0x64) = next();");
        assert_eq!(children(&one).len(), 2);
        let named = SOURCE.replace("M2C_FIELD(arg0, s16 *, 0x64) = 0;", "M2C_FIELD(arg0, s16 *, 0x64) = sTwoPlayerMode;");
        assert_eq!(children(&named).len(), 2);
    }

    #[test]
    fn not_for_an_undeclared_or_array_global() {
        assert!(children(&SOURCE.replace("extern u8 sTwoPlayerMode;\n", "")).is_empty());
        assert!(children(&SOURCE.replace("extern u8 sTwoPlayerMode;", "extern u8 sTwoPlayerMode[];")).is_empty());
    }
}
