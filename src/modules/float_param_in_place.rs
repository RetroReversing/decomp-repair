//! Rust-only repair: a float scratch local that only holds `P op Q`, where `P` is a float parameter this statement is the
//! last to read, written back into the parameter (`P op= Q;`), later reads of the local becoming reads of `P`.
//!
//! Case: a 42-instruction screen-bounds test on a KMC GCC 2.7.2 N64 game. m2c gave every product its own `temp_*` local
//! (`temp_ft0 = arg2 * arg0;`), and the target put the second product in the register of the argument it consumed
//! (`mul.s $f4, $f4, $f12`) while every temp-local form landed it in the first argument's register. The source that
//! matched was `b *= x;` followed by the two compares on `b`. The permuter had no rewrite that gives a dead parameter
//! the result of its own arithmetic, so it never reached that register.
use super::integer_repair_support::{address_taken, edit, refs, view, Decl, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_param_in_place",
    families: &["float_param_in_place"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_param_in_place";
const FLOAT: &str = r"(?:f32|float|f64|double)";

fn text(x: &[char]) -> String {
    x.iter().collect()
}

/// `(type, name)` of each float parameter of the function whose body opens at `opening`.
fn float_params(clean: &[char], opening: usize) -> Vec<(String, String)> {
    let mut close = opening;
    while close > 0 && clean[close - 1] != ')' {
        close -= 1;
    }
    if close == 0 {
        return vec![];
    }
    let mut depth = 0i64;
    let mut open = close - 1;
    for k in (0..close).rev() {
        match clean[k] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open = k;
                    break;
                }
            }
            _ => {}
        }
    }
    let list = text(slice(clean, open + 1, close - 1));
    let one = re(&format!(r"^\s*(?P<t>{FLOAT})\s+(?P<n>{IDENT})\s*$"));
    list.split(',')
        .filter_map(|p| {
            let c = cs(p);
            let m = one.search(&c, 0)?;
            Some((text(group(&c, &m, 1)), text(group(&c, &m, 2))))
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // Straight-line code with `if`s only: in a loop "the last read of P" is not a position in the text.
    if re(r"\b(?:for|while|do|goto|switch|volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let params = float_params(clean, part.opening);
    if params.is_empty() {
        return vec![];
    }
    let decl_rx = re(&format!(r"\b(?P<ty>{FLOAT})\s+(?P<n>{IDENT})\s*;"));
    let mut locals: Vec<Decl> = vec![];
    for m in finditer(&decl_rx, clean, part.opening + 1, part.end) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let prefix = rstrip(slice(clean, 0, start));
        if !matches!(prefix.last(), Some(';' | '{' | '}')) {
            continue;
        }
        let d = Decl { start, end, type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) };
        let n = d.name(&part).to_vec();
        // One declaration of the name in the function, and nothing takes its address.
        let declared = re(&format!(r"\b{FLOAT}\s*\**\s*{}\s*(?=[;=,\[])", text(&escape(&n)))).find_all(part.body()).len();
        if declared == 1 && !address_taken(part.body(), &n) {
            locals.push(d);
        }
    }
    let assign = re(&format!(
        r"\b(?P<t>{IDENT})\s*=\s*(?P<p>{IDENT})\s*(?P<op>[*+/-])\s*(?P<q>{IDENT})\s*;"
    ));
    let mut out = vec![];
    for m in finditer(&assign, clean, part.opening + 1, part.end) {
        let (t, p, op, q) = (text(group(clean, &m, 1)), text(group(clean, &m, 2)), text(group(clean, &m, 3)), text(group(clean, &m, 4)));
        let Some((ptype, _)) = params.iter().find(|(_, n)| *n == p) else { continue };
        if q == t || q == p {
            continue;
        }
        let Some(decl) = locals.iter().find(|d| text(d.name(&part)) == t && text(d.type_(&part)).trim() == ptype.trim()) else { continue };
        // A statement starts after `;`, `{` or `}` (not a member, a cast or a declaration's type).
        let stmt = m[0].unwrap();
        let end = m[1].unwrap();
        let before = rstrip(slice(clean, 0, stmt));
        if !matches!(before.last(), Some(';' | '{' | '}')) {
            continue;
        }
        if decl.end > stmt {
            continue;
        }
        // The local is assigned once, never read before, and P is not read (or written) after this statement.
        let assigns = re(&format!(r"\b{}\s*=[^=]", text(&escape(&cs(&t))))).find_all(part.body()).len();
        let uses = refs(&part, decl);
        if assigns != 1 || uses.iter().any(|&(s, _)| s < stmt) {
            continue;
        }
        let word = re(&format!(r"\b{}\b", text(&escape(&cs(&p)))));
        if word.find_all(clean).iter().any(|w| w[0].unwrap() >= end && w[0].unwrap() < part.end) {
            continue;
        }
        let mut edits = vec![(stmt, end, cs(&format!("{p} {op}= {q};")))];
        for &(s, e) in &uses {
            if s >= end {
                edits.push((s, e, cs(&p)));
            }
        }
        // Drop the local's own `T t;` line when nothing else is on it.
        let line_start = rstrip(slice(clean, 0, decl.start)).len();
        edits.push((line_start, decl.end, vec![]));
        let cand = edit(source, &edits);
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_param_in_place.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(x: &str) -> Vec<char> {
    super::fmt::text(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern f32 gH;\ns32 func(f32 x, f32 a, f32 b, f32 c) {\n    f32 ta;\n    f32 tb;\n    ta = c * x;\n    tb = b * x;\n    if (tb + ta < -gH) {\n        return 1;\n    }\n    if (gH < tb - ta) {\n        return 1;\n    }\n    return 0;\n}\n";

    #[test]
    fn writes_the_product_back_into_the_dead_parameter() {
        let res = variants(&cs(SRC), &cs("func"));
        let got: Vec<String> = res.iter().map(|(_, t)| text(t)).collect();
        assert!(got.iter().any(|t| t.contains("b *= x;") && t.contains("if (b + ta < -gH)") && t.contains("gH < b - ta") && !t.contains("f32 tb;")), "{got:?}");
    }

    #[test]
    fn leaves_a_parameter_that_is_read_again() {
        let src = SRC.replace("return 0;", "return b > 0;");
        assert!(variants(&cs(&src), &cs("func")).iter().all(|(_, t)| !text(t).contains("b *= x;")));
    }

    #[test]
    fn leaves_loops_alone() {
        let src = SRC.replace("    return 0;", "    while (ta) { ta = 0; }\n    return 0;");
        assert!(variants(&cs(&src), &cs("func")).is_empty());
    }
}
