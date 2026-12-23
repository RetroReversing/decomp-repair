//! Rust-only repair: the float differences a guard's condition repeats, `(a - b)` used twice or more in one
//! `if (0.0f < E)` / `if (E > 0.0f)`, held in `f32` locals assigned just before the guard, the same locals reused by
//! every such guard of the function, and the guard's value staged in one more reused local (`dot = E'; if (dot >
//! 0.0f)`).
//!
//! A point-in-triangle test reads three determinants of the same shape, each built from six edge differences used twice
//! (`(py - ay) * (bz - az) - (pz - az) * (by - ay)` ...). The game's C named them once per test (`d1x = px - ax; ...`)
//! and reused the same six locals in all three, so IDO's uopt keeps each in a register of its own and spills them to
//! fixed slots; written inline, the repeated `sub.s` are common subexpressions uopt allocates differently (other float
//! registers, other spill slots, a frame of 0x20 for 0x38). m2c, and the permuter's partial temporaries (`sp14 =
//! arg11 - arg8;` for one test only), leave them inline. Case: an N64 flight game's 15-argument point-in-triangle test
//! (IDO 7.1 -O2 -mips2, 138 instructions): the saved best 932; this rewrite with the staged value 440, then
//! `commuted_factor_sites` on the third test's two `ny * (...)` products 0.
//!
//! Before the rewrite, a temporary assigned one difference of two float names (`t = a - b;`) and read only in the next
//! guard is put back inline, and float locals never read (frame padding a search left: unnamed, or only assigned a
//! literal) go.
//! The difference locals are assigned in the order of their operands' declarations (parameters first), the order the
//! game wrote them (`px - ax, py - ay, pz - az, bx - ax, ...`); a second set of children keeps the order of first use.
//!
//! Rule capability considered: a rule site can match one guard's condition, but finding which differences a
//! condition repeats is counting over a parsed expression, the locals are shared by every guard (their number is the
//! largest set any guard needs), and the temporaries folded first must be proven read only in that guard; rules
//! have no count of uses and no state across sites, so this is an analysis, not a rewrite of one shape.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_float_difference_locals",
    families: &["guard_float_difference_locals"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guard_float_difference_locals";

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn word_hits(text: &[char], ident: &str) -> Vec<(usize, usize)> {
    re(&format!(r"\b{ident}\b")).find_all(text).iter().map(|h| span(h, 0)).collect()
}

fn is_name(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The float names of the function in declaration order: its parameters, then the body's `f32` locals.
fn float_names(clean: &[char], name: &[char], opening: usize) -> Vec<String> {
    let mut names = Vec::new();
    let head = &clean[..opening];
    let sig = re(&format!(r"\b{}\s*\(([^)]*)\)\s*$", s(name)));
    if let Some(h) = sig.find_all(head).last() {
        for p in s(group(head, h, 1)).split(',') {
            let words: Vec<&str> = p.split_whitespace().collect();
            // `f32 *arg7` is a pointer and `f32 arg7[4]` an array: neither is a float, and as a pattern `*arg7`
            // does not compile (a 9-argument function panicked the search: "multiple repeat").
            if words.len() == 2 && (words[0] == "f32" || words[0] == "float") && is_name(words[1]) {
                names.push(words[1].to_string());
            }
        }
    }
    let decl = re_m(r"^[ \t]*(?:f32|float)[ \t]+([A-Za-z_][\w \t,]*);");
    for h in decl.find_all(&clean[opening..]) {
        for n in s(group(&clean[opening..], &h, 1)).split(',') {
            let n = n.trim();
            if is_name(n) {
                names.push(n.to_string());
            }
        }
    }
    names
}

/// One pass of clean-up: fold single-guard difference temporaries inline and drop literal-only float locals.
fn fold_temporaries(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let floats = float_names(clean, name, part.opening);
    let body_from = part.opening + 1;
    let body_to = part.end.saturating_sub(1);
    let body = &clean[body_from..body_to];
    let mut edits: Vec<Edit> = Vec::new();
    let lone_decl = |t: &str| re_m(&format!(r"^[ \t]*(?:f32|float)[ \t]+{t}[ \t]*;[ \t]*\r?\n"));
    for t in &floats {
        let decls = lone_decl(t).find_all(body);
        if decls.len() != 1 {
            continue;
        }
        let (da, db) = span(&decls[0], 0);
        let mentions: Vec<(usize, usize)> = word_hits(body, t).into_iter().filter(|&(a, _)| !(da..db).contains(&a)).collect();
        // Never named, or literal-only: every mention is `t = LITERAL;`.
        let lit = re_m(&format!(r"^[ \t]*{t}[ \t]*=[ \t]*-?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?[fF]?[ \t]*;[ \t]*\r?\n"));
        let lits = lit.find_all(body);
        if lits.len() == mentions.len() {
            edits.push((body_from + da, body_from + db, vec![]));
            for h in &lits {
                let (a, b) = span(h, 0);
                edits.push((body_from + a, body_from + b, vec![]));
            }
            continue;
        }
        // A difference temporary: `t = a - b;` once, then read only inside the next `if`'s condition.
        let assign = re_m(&format!(r"^[ \t]*{t}[ \t]*=[ \t]*\(?[ \t]*({IDENT})[ \t]*-[ \t]*({IDENT})[ \t]*\)?[ \t]*;[ \t]*\r?\n"));
        let assigns = assign.find_all(body);
        if assigns.len() != 1 {
            continue;
        }
        let (aa, ab) = span(&assigns[0], 0);
        let (a, b) = (s(group(body, &assigns[0], 1)), s(group(body, &assigns[0], 2)));
        if !floats.contains(&a) || !floats.contains(&b) || &a == t || &b == t {
            continue;
        }
        let reads: Vec<(usize, usize)> = mentions.iter().copied().filter(|&(p, _)| !(aa..ab).contains(&p)).collect();
        let Some(cond) = next_condition(body, ab) else { continue };
        if reads.is_empty() || reads.iter().any(|&(p, _)| !(cond.0..cond.1).contains(&p)) {
            continue;
        }
        // Neither operand may be written between the temporary and its guard.
        let between = &body[ab..cond.1];
        if [&a, &b].iter().any(|o| re(&format!(r"\b{o}\s*(?:[-+*/]?=(?!=)|\+\+|--)")).search(between, 0).is_some()) {
            continue;
        }
        edits.push((body_from + da, body_from + db, vec![]));
        edits.push((body_from + aa, body_from + ab, vec![]));
        for (p, q) in reads {
            edits.push((body_from + p, body_from + q, cs(&format!("({a} - {b})"))));
        }
    }
    if edits.is_empty() {
        return None;
    }
    Some(edit(source, &edits))
}

/// The condition of the first `if` after `from`, `(start, end)` inside its parentheses, when only blank lines and
/// other plain statements (no blocks) stand between.
fn next_condition(body: &[char], from: usize) -> Option<(usize, usize)> {
    let h = re(r"\bif\s*\(").search(body, from)?;
    let open = span(&h, 0).1 - 1;
    if body[from..open].iter().any(|&c| c == '{' || c == '}') {
        return None;
    }
    let close = super::aero_text::match_close(body, open)?;
    Some((open + 1, close))
}

struct Guard {
    /// Position of the `if`'s line start (insertions go there), its indent.
    line: usize,
    indent: String,
    /// The condition's span inside the parentheses, and the compared expression's span within it.
    cond: (usize, usize),
    expr: (usize, usize),
    /// `lit op` before the expression (`0.0f <`) or after it (`> 0.0f`), as written.
    prefix: String,
    suffix: String,
    /// Repeated differences (`a`, `b`, the spans of each `(a - b)`).
    repeated: Vec<(String, String, Vec<(usize, usize)>)>,
}

fn guards(body: &[char], floats: &[String]) -> Vec<Guard> {
    let float_lit = r"-?(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?[fF]?";
    let lead = re(&format!(r"^(\s*{float_lit}\s*(?:<=|>=|<|>)\s*)([^\0]*?)\s*$"));
    let trail = re(&format!(r"^\s*([^\0]*?)(\s*(?:<=|>=|<|>)\s*{float_lit}\s*)$"));
    let diff = re(&format!(r"\(\s*({IDENT})\s*-\s*({IDENT})\s*\)"));
    let mut out = Vec::new();
    for h in re(r"\bif\s*\(").find_all(body) {
        let (ifat, paren_end) = span(&h, 0);
        let open = paren_end - 1;
        let Some(close) = super::aero_text::match_close(body, open) else { continue };
        let cond = &body[open + 1..close];
        let (prefix, suffix, ea, eb) = if let Some(m) = lead.find_all(cond).first() {
            let (ea, eb) = span(m, 2);
            (s(group(cond, m, 1)), String::new(), ea, eb)
        } else if let Some(m) = trail.find_all(cond).first() {
            let (ea, eb) = span(m, 1);
            (String::new(), s(group(cond, m, 2)), ea, eb)
        } else {
            continue;
        };
        let expr = &cond[ea..eb];
        if expr.iter().any(|c| "<>=!&|?:,;".contains(*c)) {
            continue;
        }
        let mut found: BTreeMap<(String, String), Vec<(usize, usize)>> = BTreeMap::new();
        let mut first: Vec<(String, String)> = Vec::new();
        for d in diff.find_all(expr) {
            let (a, b) = (s(group(expr, &d, 1)), s(group(expr, &d, 2)));
            if a == b || !floats.contains(&a) || !floats.contains(&b) {
                continue;
            }
            let (p, q) = span(&d, 0);
            let base = open + 1 + ea;
            let key = (a, b);
            if !found.contains_key(&key) {
                first.push(key.clone());
            }
            found.entry(key).or_default().push((base + p, base + q));
        }
        let repeated: Vec<(String, String, Vec<(usize, usize)>)> = first
            .into_iter()
            .filter(|k| found[k].len() >= 2)
            .map(|k| {
                let spans = found[&k].clone();
                (k.0, k.1, spans)
            })
            .collect();
        if repeated.is_empty() {
            continue;
        }
        let mut line = ifat;
        while line > 0 && (body[line - 1] == ' ' || body[line - 1] == '\t') {
            line -= 1;
        }
        if line > 0 && body[line - 1] != '\n' {
            continue;
        }
        out.push(Guard {
            line,
            indent: s(&body[line..ifat]),
            cond: (open + 1, close),
            expr: (open + 1 + ea, open + 1 + eb),
            prefix,
            suffix,
            repeated,
        });
    }
    out
}

fn fresh(body: &[char], base: &str, taken: &[String]) -> String {
    let mut cand = base.to_string();
    let mut n = 1;
    while !word_hits(body, &cand).is_empty() || taken.contains(&cand) {
        cand = format!("{base}_{n}");
        n += 1;
    }
    cand
}

fn rewrite(source: &[char], name: &[char], declared_order: bool, staged: bool) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let floats = float_names(clean, name, part.opening);
    let body_from = part.opening + 1;
    let body = &clean[body_from..part.end.saturating_sub(1)];
    let mut found = guards(body, &floats);
    if found.is_empty() {
        return None;
    }
    let rank = |n: &str| floats.iter().position(|f| f == n).unwrap_or(usize::MAX);
    if declared_order {
        for g in &mut found {
            g.repeated.sort_by_key(|(a, b, _)| (rank(a), rank(b)));
        }
    }
    let count = found.iter().map(|g| g.repeated.len()).max().unwrap_or(0);
    let mut names: Vec<String> = Vec::new();
    for i in 0..count {
        let n = fresh(body, &format!("__fd{i}"), &names);
        names.push(n);
    }
    let dot = fresh(body, "__fdot", &names);
    let mut edits: Vec<Edit> = Vec::new();
    for g in &found {
        let mut lines = String::new();
        let mut renamed: Vec<((usize, usize), String)> = Vec::new();
        for (i, (a, b, spans)) in g.repeated.iter().enumerate() {
            lines.push_str(&format!("{}{} = {a} - {b};\n", g.indent, names[i]));
            renamed.extend(spans.iter().map(|&sp| (sp, names[i].clone())));
        }
        renamed.sort();
        // The expression with its repeated differences renamed.
        let mut expr = String::new();
        let mut at = g.expr.0;
        for ((p, q), n) in &renamed {
            expr.push_str(&s(&part.source[body_from + at..body_from + p]));
            expr.push_str(n);
            at = *q;
        }
        expr.push_str(&s(&part.source[body_from + at..body_from + g.expr.1]));
        if staged {
            lines.push_str(&format!("{}{dot} = {};\n", g.indent, expr.trim()));
            edits.push((body_from + g.line, body_from + g.line, cs(&lines)));
            edits.push((body_from + g.cond.0, body_from + g.cond.1, cs(&format!("{}{dot}{}", g.prefix, g.suffix))));
        } else {
            edits.push((body_from + g.line, body_from + g.line, cs(&lines)));
            edits.push((body_from + g.expr.0, body_from + g.expr.1, cs(&expr)));
        }
    }
    // Declarations at the top of the body, indented as its first line.
    let first_line = body.iter().position(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
    let indent: String = body[first_line..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    let indent = if indent.is_empty() { "    ".to_string() } else { indent };
    let mut decl = format!("\n{indent}f32 {};", names.join(", "));
    if staged {
        decl.push_str(&format!("\n{indent}f32 {dot};"));
    }
    edits.push((body_from, body_from, cs(&decl)));
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let base = fold_temporaries(source, name).unwrap_or_else(|| source.to_vec());
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for declared_order in [true, false] {
        for staged in [true, false] {
            if let Some(child) = rewrite(&base, name, declared_order, staged) {
                if child != source && !out.iter().any(|(_, c)| *c == child) {
                    out.push((cs(FAMILY), child));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_float_difference_locals.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(f32 arg0, f32 arg1, f32 arg2, f32 arg3, f32 arg4, f32 arg5)\n\
        {\n\
        \x20 f32 sp14;\n\
        \x20 f32 fz;\n\
        \x20 f32 pa;\n\
        \x20 fz = 0.0f;\n\
        \x20 sp14 = arg4 - arg1;\n\
        \x20 if (0.0f < ((((arg0 - arg2) * sp14) - ((arg3 - arg1) * (arg5 - arg2))) + ((arg0 - arg2) * (arg3 - arg1))))\n\
        \x20 {\n\
        \x20   return 0;\n\
        \x20 }\n\
        \x20 if (((((arg3 - arg4) * (arg0 - arg1)) - ((arg0 - arg1) * (arg3 - arg4))) * arg2) > 0.0f)\n\
        \x20 {\n\
        \x20   return 0;\n\
        \x20 }\n\
        \x20 return 1;\n\
        }\n";

    fn children() -> Vec<String> {
        variants(&cs(SRC), &cs("f")).into_iter().map(|(f, t)| {
            assert_eq!(s(&f), FAMILY);
            s(&t)
        }).collect()
    }

    #[test]
    fn hoists_repeated_differences_with_a_staged_value() {
        let out = &children()[0];
        assert!(out.contains("  f32 __fd0, __fd1;\n  f32 __fdot;"), "{out}");
        // sp14 folded back inline, fz gone; declaration order: arg0 - arg2 before arg3 - arg1.
        assert!(!out.contains("sp14") && !out.contains("fz") && !out.contains("pa;"), "{out}");
        assert!(out.contains(
            "  __fd0 = arg0 - arg2;\n  __fd1 = arg3 - arg1;\n  __fdot = (((__fd0 * (arg4 - arg1)) - (__fd1 * (arg5 - arg2))) + (__fd0 * __fd1));\n  if (0.0f < __fdot)"
        ), "{out}");
        assert!(out.contains(
            "  __fd0 = arg0 - arg1;\n  __fd1 = arg3 - arg4;\n  __fdot = (((__fd1 * __fd0) - (__fd0 * __fd1)) * arg2);\n  if (__fdot > 0.0f)"
        ), "{out}");
    }

    #[test]
    fn offers_inline_guards_and_first_use_order() {
        let all = children();
        assert_eq!(all.len(), 4, "{all:?}");
        assert!(all[1].contains("  if (0.0f < (((__fd0 * (arg4 - arg1))"), "{}", all[1]);
        assert!(all[1].contains("  if ((((__fd1 * __fd0) - (__fd0 * __fd1)) * arg2) > 0.0f)"), "{}", all[1]);
        // first-use order: the second guard's arg3 - arg4 comes first.
        assert!(all[2].contains("  __fd0 = arg3 - arg4;\n  __fd1 = arg0 - arg1;"), "{}", all[2]);
    }

    #[test]
    fn a_float_pointer_parameter_is_not_a_float_name() {
        let src = SRC.replace("f32 arg5)", "f32 arg5, f32 *arg7, float arg8[4])");
        assert_eq!(float_names(&cs(&src), &cs("f"), src.find('{').unwrap()).len(), 9);
        assert_eq!(variants(&cs(&src), &cs("f")).len(), 4);
    }

    #[test]
    fn skips_conditions_without_repeated_float_differences() {
        let src = cs("s32 f(f32 a, f32 b, s32 i, s32 j)\n{\n  if (((a - b) * (i - j)) > 0.0f)\n  {\n    return 0;\n  }\n  if ((i - j) + (i - j) > 0)\n    return 2;\n  return 1;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
