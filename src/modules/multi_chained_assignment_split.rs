//! Split a 3+-target chained assignment (`a = b = c = d = val;`) into separate
//! assignment statements in both right-to-left and left-to-right order.
//!
//! `chained_assignment_split` only splits 2-target chains (`a = b = val;`). Under
//! IDO 7.1 `-O2`, a 4-way byte store chain (`v0[0x1B] = v0[0x1A] = v0[0x19] = v0[0x18] = 0xFF;`)
//! consumes an extra temporary register compared to four separate stores, shifting
//! subsequent register allocations by one.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m};
use super::wave3_m_util::fullmatch;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "multi_chained_assignment_split";
const LIMIT: usize = 8;
type Text = Vec<char>;
const NOT_STATEMENT: [&str; 9] = ["if", "while", "for", "switch", "return", "case", "else", "do", "goto"];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 445,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn strip(t: &[char]) -> Text {
    super::csource::strip(t).to_vec()
}

fn tx(t: &[char]) -> String {
    t.iter().collect()
}

fn split_assignments(text: &[char]) -> Option<Vec<Text>> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut last = 0usize;
    for (i, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == '=' && depth == 0 {
            let before = if i > 0 { Some(text[i - 1]) } else { None };
            let after = text.get(i + 1).copied();
            if before.map_or(false, |b| "=!<>+-*/%&|^".contains(b)) || after == Some('=') {
                if after == Some('=') {
                    return None;
                }
                continue;
            }
            parts.push(text[last..i].to_vec());
            last = i + 1;
        }
    }
    parts.push(text[last..].to_vec());
    Some(parts.iter().map(|p| strip(p)).collect())
}

fn free_expr(expr: &[char]) -> bool {
    re(&format!(r"{IDENT}\s*\(|\+\+|--|[^=!<>]=[^=]"))
        .search(expr, 0)
        .is_none()
}

fn is_lvalue(t: &[char]) -> bool {
    if t.is_empty() {
        return false;
    }
    let first_word: String = t
        .split(|&c| crate::scan::py_isspace(c))
        .find(|w| !w.is_empty())
        .map(tx)
        .unwrap_or_default();
    if NOT_STATEMENT.contains(&first_word.as_str()) {
        return false;
    }
    fullmatch(
        &[&cs(&format!(
            r"\*?\s*\(?\s*{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[[^\[\]=;]*\])*\s*\)?"
        ))],
        0,
        t,
    )
    .is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let line_rx = re_m(r"^([ \t]*)([^\n;{}]+);[ \t]*$");
    let mut out: Vec<(Text, Text)> = Vec::new();

    for hit in finditer(&line_rx, clean, part.opening + 1, part.end) {
        let stmt = &clean[hit[4].unwrap()..hit[5].unwrap()];
        let Some(parts) = split_assignments(stmt) else {
            continue;
        };
        if parts.len() < 4 {
            continue;
        }
        let rhs = &parts[parts.len() - 1];
        let targets = &parts[..parts.len() - 1];
        if rhs.is_empty() || !free_expr(rhs) || !targets.iter().all(|t| is_lvalue(t)) {
            continue;
        }
        let indent = tx(&clean[hit[2].unwrap()..hit[3].unwrap()]);
        let rhs_s = tx(rhs);

        // Right-to-left (C evaluation order of a = b = c = val)
        let rtl: String = targets
            .iter()
            .rev()
            .enumerate()
            .map(|(idx, lhs)| {
                let prefix = if idx == 0 { "" } else { indent.as_str() };
                format!("{prefix}{} = {rhs_s};", tx(lhs))
            })
            .collect::<Vec<_>>()
            .join("\n");

        // Left-to-right
        let ltr: String = targets
            .iter()
            .enumerate()
            .map(|(idx, lhs)| {
                let prefix = if idx == 0 { "" } else { indent.as_str() };
                format!("{prefix}{} = {rhs_s};", tx(lhs))
            })
            .collect::<Vec<_>>()
            .join("\n");

        for repl in [rtl, ltr] {
            let child = edit(source, &[(hit[4].unwrap(), hit[1].unwrap(), cs(&repl))]);
            if child != source && !out.iter().any(|(_, c)| c == &child) {
                out.push((cs(FAMILY), child));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name_arg] = args else {
        return None;
    };
    (name == "multi_chained_assignment_split.variants").then(|| {
        list(&variants(&text(source), &text(name_arg)), |(family, child)| {
            tuple(&[s(family), s(child)])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_four_way_byte_store_chain() {
        let source = concat!(
            "void func_80233BA0(u8 *v0) {\n",
            "    v0[0x1B] = v0[0x1A] = v0[0x19] = v0[0x18] = 0xFF;\n",
            "}\n",
        );
        let out = variants(&cs(source), &cs("func_80233BA0"));
        assert_eq!(out.len(), 2);
        let rtl: String = out[0].1.iter().collect();
        assert!(rtl.contains(
            "    v0[0x18] = 0xFF;\n    v0[0x19] = 0xFF;\n    v0[0x1A] = 0xFF;\n    v0[0x1B] = 0xFF;"
        ));
        let ltr: String = out[1].1.iter().collect();
        assert!(ltr.contains(
            "    v0[0x1B] = 0xFF;\n    v0[0x1A] = 0xFF;\n    v0[0x19] = 0xFF;\n    v0[0x18] = 0xFF;"
        ));
    }

    #[test]
    fn ignores_two_target_chain() {
        let source = "void f(u8 *v0) {\n    v0[1] = v0[0] = 0;\n}\n";
        assert!(variants(&cs(source), &cs("f")).is_empty());
    }
}
