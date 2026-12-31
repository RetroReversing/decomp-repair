//! guard_temp_sink_repairs.py: a temporary set just before an `if` that alone uses it, set inside the `if` instead.
use super::cs;
use super::integer_repair_support::view;
use super::line_scan::{apply, block_end, lines, mentions};
use super::pattern_repairs::{group, re};

const FAMILY: &str = "guard_temp_sink";

/// `variants(source, name)`: one child per qualifying assignment (plain or in a one-shot `do { } while (0)` fence).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let set_re = re(r"(?:([A-Za-z_]\w*) = ([^;]*);)\Z");
    let fenced_re = re(r"(?:do \{ ([A-Za-z_]\w* = [^;{}]*;) \} while \(0\);)\Z");
    let call = re(r"\b(?!if\b|while\b|sizeof\b)[A-Za-z_]\w*\s*\(");
    let local = re(r"(?:(?:s32|u32|int|unsigned int)\s+([A-Za-z_]\w*)(?:\s*=\s*([A-Za-z_]\w*|[0-9]+))?\s*;)\Z");
    let declared_start = re(r"(?:[A-Za-z_]\w*\s+)+\**\s*[A-Za-z_]\w*\s*(?:=|;)");
    let mut out = vec![];
    for (i, line) in body.iter().enumerate() {
        let stripped = line.stripped();
        let statement: Vec<char> = match fenced_re.match_at(stripped, 0) {
            Some(f) => group(stripped, &f, 1).to_vec(),
            None => stripped.to_vec(),
        };
        let Some(hit) = set_re.match_at(&statement, 0) else { continue };
        let (t, e) = (group(&statement, &hit, 1).to_vec(), group(&statement, &hit, 2).to_vec());
        if call.search(&e, 0).is_some() {
            continue;
        }
        let mut j = i + 1;
        while j < body.len() && body[j].stripped().is_empty() {
            j += 1;
        }
        if j + 1 >= body.len() || !body[j].stripped().starts_with(&cs("if (")) {
            continue;
        }
        let test = body[j].stripped();
        let opening = if test.ends_with(&['{']) { j } else { j + 1 };
        if opening != j && body[opening].stripped() != ['{'] {
            continue;
        }
        let Some(mut closing) = block_end(&body, opening) else { continue };
        // `} else {` closes the arm: what the other arm reads is read outside it
        let mut depth = 0i32;
        for (k, l) in body.iter().enumerate().take(closing).skip(opening) {
            let text = l.stripped();
            if depth == 1 && text.first() == Some(&'}') {
                closing = k;
                break;
            }
            depth += text.iter().filter(|&&c| c == '{').count() as i32 - text.iter().filter(|&&c| c == '}').count() as i32;
        }
        if mentions(test, &t) || call.search(&test[3..], 0).is_some() {
            continue;
        }
        let tn: String = t.iter().collect();
        // `return t;` reads it
        let declaration = re(&format!(r"(?:(?!(?:return|goto)\b)(?:[A-Za-z_]\w*\s+)+\**\s*{tn};)\Z"));
        if re(r"(?<![=!<>])=(?!=)|\+\+|--").search(&test[3..], 0).is_some() {
            continue;
        }
        let outside_mentions = body.iter().enumerate().any(|(k, l)| {
            !(opening < k && k < closing) && k != i && declaration.match_at(l.stripped(), 0).is_none() && mentions(&l.text, &t)
        });
        if outside_mentions || !body[opening + 1..closing.max(opening + 1)].iter().any(|l| mentions(&l.text, &t)) {
            continue;
        }
        let mut insert = opening + 1;
        while insert < closing {
            let Some(d) = local.match_at(body[insert].stripped(), 0) else { break };
            let dv = group(body[insert].stripped(), &d, 1);
            if mentions(&e, dv) || mentions(&body[insert].text, &t) {
                break;
            }
            insert += 1;
        }
        if insert < closing && declared_start.match_at(body[insert].stripped(), 0).is_some() {
            continue;
        }
        let (inner, point): (Vec<char>, usize) = if insert < closing {
            (body[insert].indent().to_vec(), body[insert].start)
        } else {
            let mut ind = body[opening].indent().to_vec();
            ind.extend(cs("    "));
            (ind, body[opening].end)
        };
        let mut text = inner;
        text.extend_from_slice(&statement);
        text.push('\n');
        out.push((cs(FAMILY), apply(source, &[(line.start, line.end, vec![]), (point, point, text)])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_temp_sink_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_default_returned_past_the_guard_stays() {
        let src = "s32 f(s32 c) {\n    s32 v;\n\n    v = 1;\n    if (c > 0) {\n        v = c + v;\n    }\n    return v;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
        assert!(!variants(&cs(&src.replace("return v;", "return c;")), &cs("f")).is_empty());
        assert!(variants(&cs(&src.replace("return v;", "return c;").replace("c > 0", "c++ > 0")), &cs("f")).is_empty());
        let other = "s32 f(s32 c) {\n    s32 v;\n\n    v = -c;\n    if (c > 0) {\n        g(v);\n    } else {\n        g(v * v);\n    }\n    return c;\n}\n";
        assert!(variants(&cs(other), &cs("f")).is_empty());
    }
}
