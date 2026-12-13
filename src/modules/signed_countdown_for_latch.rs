//! Move an early signed countdown into a for-loop latch when the first
//! iteration is guaranteed and the rest of the body cannot observe the step.

use super::arm_flow_kit::{keyword_at, matching, skip_ws, units};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "signed_countdown_for_latch",
    families: &["signed_countdown_for_latch"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn signed_literal(s: &[char]) -> Option<i32> {
    let raw = text(s);
    let (negative, digits) = raw
        .strip_prefix('-')
        .map_or((false, raw.as_str()), |rest| (true, rest));
    let (radix, digits) = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (16, hex)
    } else if digits.len() > 1 && digits.starts_with('0') {
        (8, digits)
    } else {
        (10, digits)
    };
    let magnitude = i64::from_str_radix(digits, radix).ok()?;
    i32::try_from(if negative { -magnitude } else { magnitude }).ok()
}

fn local(clean: &[char], statements: &[(usize, usize)], id: &str) -> bool {
    let decl = re(&format!(r"^(?:s32|int)\s+{id}\s*;$"));
    statements
        .iter()
        .any(|&(a, b)| decl.match_at(&clean[a..b], 0).is_some())
}

fn initial_value(clean: &[char], statements: &[(usize, usize)], id: &str) -> Option<i32> {
    let assignment = re(&format!(r"^({IDENT})\s*=(?!=)\s*([^;]+);$"));
    let number = re(&format!(r"^{NUMBER}$"));
    for &(a, b) in statements.iter().rev().take(12) {
        let stmt = &clean[a..b];
        let fields = assignment.match_at(stmt, 0)?;
        if text(group(stmt, &fields, 1)) == id {
            let rhs = group(stmt, &fields, 2);
            let value = super::csource::strip(rhs);
            number.match_at(value, 0)?;
            return signed_literal(value);
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(function_end) = matching(clean, part.opening) else {
        return vec![];
    };
    let Some(statements) = units(clean, part.opening + 1, function_end) else {
        return vec![];
    };
    if re(r"\b(?:goto|case|default)\b")
        .search(part.body(), 0)
        .is_some()
    {
        return vec![];
    }
    let condition = re(&format!(r"^\s*({IDENT})\s*!=\s*({IDENT}|{NUMBER})\s*$"));
    let mut out = Vec::new();
    for (i, &(a, b)) in statements.iter().enumerate() {
        if !keyword_at(clean, a, "do") {
            continue;
        }
        let open = skip_ws(clean, a + 2);
        if clean.get(open) != Some(&'{') {
            continue;
        }
        let Some(close) = matching(clean, open) else {
            continue;
        };
        let w = skip_ws(clean, close + 1);
        if !keyword_at(clean, w, "while") {
            continue;
        }
        let cond_open = skip_ws(clean, w + 5);
        let Some(cond_close) = matching(clean, cond_open) else {
            continue;
        };
        let cond = &clean[cond_open + 1..cond_close];
        let Some(m) = condition.match_at(cond, 0) else {
            continue;
        };
        let count = text(group(cond, &m, 1));
        let limit = text(group(cond, &m, 2));
        let before = &statements[..i];
        if !local(clean, before, &count) {
            continue;
        }
        let Some(init) = initial_value(clean, before, &count) else {
            continue;
        };
        let bound = signed_literal(&cs(&limit)).or_else(|| {
            if local(clean, before, &limit) {
                initial_value(clean, before, &limit)
            } else {
                None
            }
        });
        if !bound.is_some_and(|n| init > n) {
            continue;
        }

        let escape = re(&format!(r"(?&)\s*\(*\s*(?:{count}|{limit})\b"));
        let body = &clean[open + 1..close];
        let forbidden = re(r"\b(?:break|continue|return)\b");
        let mentions = re(&format!(r"\b(?:{count}|{limit})\b"));
        if escape.search(part.body(), 0).is_some()
            || forbidden.search(body, 0).is_some()
            || finditer(&mentions, body, 0, body.len()).len() != 1
        {
            continue;
        }

        let step = re(&format!(
            r"^(?:{count}\s*-=\s*1|--\s*{count}|{count}\s*--)\s*;$"
        ));
        let Some((sa, sb)) = units(clean, open + 1, close).and_then(|body_units| {
            body_units
                .into_iter()
                .find(|&(x, y)| step.match_at(&clean[x..y], 0).is_some())
        }) else {
            continue;
        };
        let first = source[..sa]
            .iter()
            .rposition(|&c| c == '\n')
            .map_or(sa, |at| at + 1);
        let (sa, sb) = if source[first..sa].iter().all(|&c| c == ' ' || c == '\t')
            && source.get(sb) == Some(&'\n')
        {
            (first, sb + 1)
        } else {
            (sa, sb)
        };
        let edits = [
            (
                a,
                open,
                cs(&format!("for (; {count} != {limit}; --{count}) ")),
            ),
            (sa, sb, vec![]),
            (close + 1, b, vec![]),
        ];
        out.push((cs(REPAIR_META.module), edit(source, &edits)));
        if out.len() == 8 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_countdown_for_latch.variants" => {
            let v = variants(&text(args[0]), &text(args[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {
    s32 i;
    s32 end;
    void *p;
    i = 8;
    end = -1;
    p = root;
    do {
        visit(p);
        i -= 1;
        p = next(p);
    } while (i != end);
}
";

    #[test]
    fn recovers_a_pretested_countdown_with_an_invariant_sentinel() {
        let out = variants(&cs(SRC), &cs("f"));
        assert_eq!(out.len(), 1);
        assert_eq!(
            text(&out[0].1),
            SRC.replace("do {", "for (; i != end; --i) {")
                .replace("        i -= 1;\n", "")
                .replace("} while (i != end);", "}")
        );
    }

    #[test]
    fn requires_the_first_test_to_pass_and_the_step_to_be_unobserved() {
        for s in [
            SRC.replace("i = 8;", "i = -1;"),
            SRC.replace("next(p)", "next(i)"),
            SRC.replace("visit(p);", "if (ready(p)) continue;"),
        ] {
            assert!(variants(&cs(&s), &cs("f")).is_empty());
        }
    }
}
