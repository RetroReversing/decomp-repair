//! clamp_default_scope_repairs.py: a clamp's default value written in a `do { } while (0)` so its branch keeps the arm.
use super::cs;
use super::integer_repair_support::view;
use super::line_scan::{apply, block_end, lines};
use super::pattern_repairs::{group, re};

const FAMILY: &str = "clamp_default_scope";

/// `variants(source, name)`: one child per `v = number;` line directly followed by an `if` whose body assigns `v`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let default = re(r"(?:([A-Za-z_]\w*) = (?:0[xX][0-9A-Fa-f]+|\d+);)\Z");
    let mut out = vec![];
    let n = body.len().saturating_sub(3);
    for i in 0..n {
        let line = &body[i];
        let Some(hit) = default.match_at(line.stripped(), 0) else { continue };
        if !body[i + 1].stripped().starts_with(&cs("if (")) || body[i + 2].stripped() != ['{'] {
            continue;
        }
        let Some(closing) = block_end(&body, i + 2) else { continue };
        let v: String = group(line.stripped(), &hit, 1).iter().collect();
        let assign = re(&format!(r"(?:{v} = [^;]*;)\Z"));
        let end = closing.max(i + 3).min(body.len());
        if !body[(i + 3).min(end)..end].iter().any(|l| assign.match_at(l.stripped(), 0).is_some()) {
            continue;
        }
        let ind: String = line.indent().iter().collect();
        let st: String = line.stripped().iter().collect();
        let scope = format!("{ind}do\n{ind}{{\n{ind}  {st}\n{ind}}}\n{ind}while (0);\n");
        out.push((cs(FAMILY), apply(source, &[(line.start, line.end, cs(&scope))])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_default_scope_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
