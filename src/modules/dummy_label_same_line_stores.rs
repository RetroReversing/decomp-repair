//! Rust-only repair: when a self-target `goto L; L:` barrier (plus optional blank lines and `;`
//! empty statements) sits between two assignments, lift or sink the barrier outside the pair and
//! join both assignments onto one source line (in source order, and reversed when independent).
//!
//! Hypothesis (IDO 7.1 -O2, measured on `func_80222818` in `aero-fighters-assaul`, not read in the
//! compiler): a `goto dummy_label; dummy_label:` fence can prevent IDO from hoisting a 32-bit
//! constant's `lui` into an earlier branch delay slot, but when that fence lands between two
//! adjacent 32-bit constant stores (e.g. a two-word `Gfx` command like `gDPSetRenderMode`), it
//! splits the stores across source lines and basic blocks so the two `ori` instructions schedule
//! in the opposite order (`ori $t4, 0x31d; ori $t5, 0x2048` instead of `ori $t5, 0x2048; ori $t4,
//! 0x31d`, score 20). Removing the fence lets `lui` hoist into the branch delay slot (20 -> 400);
//! lifting the fence above the first store and placing both stores on one line preserves the
//! delay-slot barrier and restores the same-line `ori` order (20 -> 0).
//!
//! `same_line_store_reverse` only joins immediately adjacent assignment lines, so any dummy-label
//! barrier between two stores hides the pair from it. This family moves a single-reference
//! self-target `goto L; L:` barrier above or below the pair and joins the two assignments on one
//! line.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dummy_label_same_line_stores",
    families: &["dummy_label_same_line_stores"],
    needs: &["source", "name"],
    order: 185,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dummy_label_same_line_stores";
const MAX_CHILDREN: usize = 32;

/// `LHS = RHS;` on one line: (indent, lhs, rhs).
fn assignment(line: &str) -> Option<(String, String, String)> {
    let body = line.trim_end();
    let stmt = body.trim_start();
    let indent = body[..body.len() - stmt.len()].to_string();
    if indent.is_empty() {
        return None;
    }
    let stmt = stmt.strip_suffix(';')?;
    if stmt.contains(';')
        || stmt.contains('{')
        || stmt.contains('}')
        || stmt.contains("//")
        || stmt.contains("/*")
    {
        return None;
    }
    for kw in [
        "return", "if", "while", "for", "switch", "case", "goto", "do", "else",
    ] {
        if stmt.starts_with(kw)
            && !stmt[kw.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        {
            return None;
        }
    }
    let chars: Vec<char> = stmt.chars().collect();
    let mut depth = 0i32;
    for i in 0..chars.len() {
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next == '=' || "=<>!+-*/%&|^".contains(prev) {
                    return None;
                }
                let lhs: String = chars[..i].iter().collect();
                let rhs: String = chars[i + 1..].iter().collect();
                let (lhs, rhs) = (lhs.trim().to_string(), rhs.trim().to_string());
                if lhs.is_empty()
                    || rhs.is_empty()
                    || rhs.contains('=')
                    || rhs.contains("++")
                    || rhs.contains("--")
                {
                    return None;
                }
                return Some((indent, lhs, rhs));
            }
            _ => {}
        }
    }
    None
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn parse_goto(line: &str) -> Option<&str> {
    let stmt = line.trim();
    let rest = stmt.strip_prefix("goto")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let label = rest.trim().strip_suffix(';')?.trim();
    if is_ident(label) {
        Some(label)
    } else {
        None
    }
}

fn parse_label(line: &str) -> Option<&str> {
    let stmt = line.trim();
    let label = stmt.strip_suffix(':')?.trim();
    if is_ident(label) && label != "default" {
        Some(label)
    } else {
        None
    }
}

fn is_empty_or_noop(line: &str) -> bool {
    let t = line.trim();
    t.is_empty() || t.chars().all(|c| c == ';' || c.is_whitespace())
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn mentions(expression: &str, target: &str) -> bool {
    let bytes = expression.as_bytes();
    expression.match_indices(target).any(|(start, _)| {
        let end = start + target.len();
        (start == 0 || !word_byte(target.as_bytes()[0]) || !word_byte(bytes[start - 1]))
            && (end == bytes.len()
                || !word_byte(target.as_bytes()[target.len() - 1])
                || !word_byte(bytes[end]))
    })
}

fn assigned_expression(lvalue: &str) -> &str {
    let bare = lvalue.trim_start_matches('(').trim_end_matches(')');
    if !bare.is_empty() && bare.bytes().all(word_byte) {
        bare
    } else {
        lvalue
    }
}

fn looks_like_call(r: &str) -> bool {
    let c: Vec<char> = r.chars().collect();
    (1..c.len()).any(|i| c[i] == '(' && (c[i - 1].is_ascii_alphanumeric() || c[i - 1] == '_'))
}

fn reversible(a: &(String, String, String), b: &(String, String, String)) -> bool {
    let lhs = [squash(&a.1), squash(&b.1)];
    for i in 0..2 {
        let target = assigned_expression(&lhs[i]);
        if mentions(&lhs[1 - i], target) {
            return false;
        }
    }
    [&a.2, &b.2].iter().all(|r| {
        let r = squash(r);
        !lhs.iter().any(|l| mentions(&r, assigned_expression(l))) && !looks_like_call(&r)
    })
}

/// Count how many occurrences of `label` as a standalone word exist in `text`.
/// A self-target barrier `goto L; L:` with no other references has exactly 2 word occurrences.
fn label_word_count(text: &str, label: &str) -> usize {
    let bytes = text.as_bytes();
    text.match_indices(label)
        .filter(|&(start, _)| {
            let end = start + label.len();
            (start == 0 || !word_byte(bytes[start - 1]))
                && (end == bytes.len() || !word_byte(bytes[end]))
        })
        .count()
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let parsed: Vec<Option<(String, String, String)>> = lines.iter().map(|l| assignment(l)).collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();

    for i in 0..lines.len() {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        let Some(ref a1) = parsed[i] else {
            continue;
        };

        // Scan past optional blank/noop lines to a `goto L;`.
        let mut j = i + 1;
        while j < lines.len() && is_empty_or_noop(lines[j]) {
            j += 1;
        }
        if j >= lines.len() {
            continue;
        }
        let Some(label) = parse_goto(lines[j]) else {
            continue;
        };
        // Only move a barrier whose label is referenced nowhere else in the source.
        if label_word_count(&text, label) != 2 {
            continue;
        }

        // Scan past optional blank/noop lines to `L:`.
        let mut k = j + 1;
        while k < lines.len() && is_empty_or_noop(lines[k]) {
            k += 1;
        }
        if k >= lines.len() || parse_label(lines[k]) != Some(label) {
            continue;
        }

        // Scan past optional blank/noop lines to the second assignment.
        let mut m = k + 1;
        while m < lines.len() && is_empty_or_noop(lines[m]) {
            m += 1;
        }
        if m >= lines.len() {
            continue;
        }
        let Some(ref a2) = parsed[m] else {
            continue;
        };
        if a1.0 != a2.0 {
            continue;
        }

        let indent = &a1.0;
        let s1 = lines[i].trim();
        let s2 = lines[m].trim();
        let mut pairs = vec![format!("{indent}{s1} {s2}")];
        if reversible(a1, a2) {
            pairs.push(format!("{indent}{s2} {s1}"));
        }

        let goto_line = format!("{indent}goto {label};");
        let label_line = format!("{indent}{label}:");

        // Emit barrier-before-pair first (preserves delay-slot isolation before s1),
        // then barrier-after-pair.
        for joined in &pairs {
            for before in [true, false] {
                if out.len() >= MAX_CHILDREN {
                    break;
                }
                let mut new_lines: Vec<String> = lines[..i].iter().map(|s| s.to_string()).collect();
                if before {
                    new_lines.push(goto_line.clone());
                    new_lines.push(label_line.clone());
                    new_lines.push(joined.clone());
                } else {
                    new_lines.push(joined.clone());
                    new_lines.push(goto_line.clone());
                    new_lines.push(label_line.clone());
                }
                new_lines.extend(lines[m + 1..].iter().map(|s| s.to_string()));
                let candidate: Vec<char> = new_lines.join("\n").chars().collect();
                if candidate != source && !out.iter().any(|(_, c)| c == &candidate) {
                    out.push((cs(FAMILY), candidate));
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dummy_label_same_line_stores.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&src.chars().collect::<Vec<_>>(), &cs("f"))
            .into_iter()
            .map(|(_, c)| c.into_iter().collect())
            .collect()
    }

    #[test]
    fn lifts_dummy_label_above_pair_and_joins_on_one_line() {
        // func_80222818 in aero-fighters-assaul (IDO 7.1 -O2, score 20 -> 0)
        let src = "\
void func_80222818(void *temp_v1) {
  *((s32 *) (((char *) temp_v1) + 0)) = 0xB900031D;
  goto dummy_label_133526;
  dummy_label_133526:
  ;

  ;
  ;
  *((s32 *) (((char *) temp_v1) + 4)) = 0x0C182048;
}
";
        let out = kids(src);
        assert!(
            out.iter().any(|c| c.contains(
                "  goto dummy_label_133526;\n  dummy_label_133526:\n  *((s32 *) (((char *) temp_v1) + 0)) = 0xB900031D; *((s32 *) (((char *) temp_v1) + 4)) = 0x0C182048;\n"
            )),
            "expected lifted barrier + same-line stores, got: {out:?}"
        );
    }

    #[test]
    fn skips_label_referenced_elsewhere() {
        let src = "\
void f(int *p, int c) {
  if (c) goto shared_lbl;
  p[0] = 1;
  goto shared_lbl;
  shared_lbl:
  p[1] = 2;
}
";
        assert!(kids(src).is_empty());
    }

    #[test]
    fn never_reverses_dependent_stores() {
        let src = "\
void f(int *p) {
  p[0] = 1;
  goto dummy_1;
  dummy_1:
  p[1] = p[0] + 2;
}
";
        let out = kids(src);
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|c| c.contains("p[0] = 1; p[1] = p[0] + 2;")));
    }
}
