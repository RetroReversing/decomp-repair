//! inner_loop_invariant_inline.py: a value m2c named once per outer pass because the inner loop only reads it, written
//! where the inner loop uses it. Re-evaluation requires local, unescaped scalar operands.
use super::cs;
use super::csource::{strip, sub_with};
use super::hoisted_invariant_inline::loops;
use super::integer_repair_support::{edit, plain_repair_view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::fullmatch;

type Text = Vec<char>;

const FAMILY: &str = "inner_loop_invariant_inline";
const LIMIT: usize = 6;
const SCALAR: &str = r"(?:[su](?:8|16|32|64)|f(?:32|64)|(?:unsigned\s+|signed\s+)?(?:char|short|int|long)|unsigned|signed|float|double)";
const CAST: &str = r"\(\s*(?:unsigned\s+|signed\s+)?(?:s8|u8|s16|u16|s32|u32|f32|f64|int|long|short|char|float|double)\s*\)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_CAST.sub(' ', expression)`.
fn uncast(e: &[char]) -> Text {
    sub_with(&re(CAST), e, |_, _| vec![' '])
}

/// `_pure(expression)`.
fn pure(expression: &[char]) -> bool {
    let text = uncast(expression);
    !(re(r"\w\s*\(|\+\+|--|(?<![=!<>])=(?!=)|\?|,|\[|\]|->|\.\D").search(&text, 0).is_some()
        || re(r"(?:^|[(+\-*/%|^~<>!&=])\s*(?:&(?!&)|\*)").search(&text, 0).is_some())
}

/// `_written(clean, name, start, end)`.
fn written(clean: &[char], name: &str, start: usize, end: usize) -> bool {
    re(&format!(
        r"(?<![\w.>]){name}\b(?:\s*\))*\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*(?:\(\s*)*{name}\b"
    ))
    .search(slice(clean, start, end), 0)
    .is_some()
}

/// Prove that names resolve to plain function storage. A declared global,
/// an escaped stack slot or a pointer load can change through a loop call
/// or an indirect store even without a textual assignment to the name.
fn stable_scalar(operand: &str, body: &[char], parameters: &[char], before_assignment: usize) -> bool {
    let decl = re(&format!(r"\b{SCALAR}\b\s*\**\s*{operand}\s*(?=[=;,\[])"));
    let declarations = decl.find_all(body);
    let parameter = re(&format!(r"(?:^|,)\s*(?:register\s+)?{SCALAR}\s+{operand}\s*(?=,|\Z)"));
    let declared = match declarations.as_slice() {
        [] => parameter.search(parameters, 0).is_some(),
        [local] => {
            let start = local[0].unwrap();
            let prefix = &body[..start];
            start < before_assignment
                && prefix.iter().rev().find(|&&c| !crate::scan::py_isspace(c)).is_none_or(|&c| c == ';')
                && prefix.iter().fold(0i32, |depth, &c| depth + (c == '{') as i32 - (c == '}') as i32) == 0
                && re(&format!(r"^{SCALAR}\s+{operand}\s*(?=[=;])")).match_at(&body[start..], 0).is_some()
        }
        _ => false,
    };
    declared && !re(&format!(r"(?&)\s*(?:\(\s*)*{operand}\b")).search(body, 0).is_some()
}

struct Site {
    a: usize,
    b: usize,
    local: Text,
    declaration: (usize, usize),
    reads: Vec<(usize, usize)>,
    expression: Text,
    lp: (usize, usize),
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    variants_with_header(source, name, &[])
}

fn variants_with_header(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = plain_repair_view(source, name, header) else { return vec![] };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let body = part.body();
    let signature = re(&format!(r"\b{}\s*\(([^(){{}}]*)\)\s*\{{", st(name)));
    let Some(sig) = signature.search(&clean[..opening + 1], 0) else { return vec![] };
    let parameters = group(clean, &sig, 1);
    let lps = loops(clean, opening + 1, end);
    let plain = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let mut sites: Vec<Site> = vec![];
    let inner = slice(clean, opening, end);
    for hit in finditer(&plain, clean, opening + 1, end) {
        let (ha, hb) = (hit[0].unwrap(), hit[1].unwrap());
        let local = group(clean, &hit, 1).to_vec();
        let l = st(&local);
        let expression = strip(group(clean, &hit, 2)).to_vec();
        let Some(decl) = re_m(&format!(r"^[ \t]*(?:register[ \t]+)?(?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*[ \t]+{l}[ \t]*;[ \t]*\n")).search(inner, 0) else { continue };
        if !pure(&expression) {
            continue;
        }
        if re(&format!(r"(?<![\w.>]){l}\s*=(?!=)")).find_all(inner).len() != 1
            || re(&format!(
                r"(?<![\w.>]){l}\s*(?:[-+*/%&|^]|<<|>>)=(?!=)|(?<![\w.>])(?:\+\+|--)\s*{l}\b|(?<![\w.>]){l}\s*(?:\+\+|--)|(?&)\s*{l}\b"
            ))
            .search(inner, 0)
            .is_some()
        {
            continue;
        }
        let rest = slice(clean, hb, end);
        let reads: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){l}\b")).find_all(rest).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        if reads.is_empty() {
            continue;
        }
        let first = hb + reads[0].0;
        let Some(lp) = lps.iter().copied().find(|s| s.0 > hb && s.0 < first && first < s.1) else { continue };
        if reads.iter().any(|r| !(lp.0 < hb + r.0 && hb + r.0 < lp.1)) || re(&format!(r"\b{l}\b")).search(slice(clean, hb, lp.0), 0).is_some() {
            continue;
        }
        let uncast_value = uncast(&expression);
        let operands = re(&format!(r"(?<!\w){IDENT}")).find_all(&uncast_value);
        // A do-while test can write an operand on the back edge.
        let loop_end = re(r"\s*while\s*\(").match_at(clean, lp.1 + 1)
            .and_then(|m| close_paren(clean, m[1].unwrap() - 1)).unwrap_or(lp.1);
        if operands.iter().any(|m| {
            let n = st(group(&uncast_value, m, 0));
            n == l || !stable_scalar(&n, body, parameters, ha - opening - 1)
                || written(clean, &n, hb, loop_end)
        }) {
            continue;
        }
        sites.push(Site { a: ha, b: hb, local, declaration: (decl[0].unwrap(), decl[1].unwrap()), reads, expression, lp });
    }
    if sites.is_empty() {
        return vec![];
    }
    sites.truncate(LIMIT);
    let n = sites.len();
    let mut plans: Vec<Vec<(usize, bool)>> = vec![];
    for sink in [false, true] {
        plans.push((0..n).map(|i| (i, sink)).collect());
    }
    if n > 1 && n <= 3 {
        for combo in 0..(1usize << n) {
            plans.push((0..n).map(|i| (i, (combo >> (n - 1 - i)) & 1 == 1)).collect());
        }
    }
    for i in 0..n {
        for sink in [false, true] {
            plans.push(vec![(i, sink)]);
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for plan in plans {
        let mut edits: Vec<Edit> = vec![];
        for (i, sink) in plan {
            let s = &sites[i];
            edits.push((s.a, s.b, vec![]));
            if sink {
                let mut t = cs(" ");
                t.extend_from_slice(&s.local);
                t.extend(cs(" = "));
                t.extend_from_slice(&s.expression);
                t.push(';');
                edits.push((s.lp.0 + 1, s.lp.0 + 1, t));
                continue;
            }
            edits.push((opening + s.declaration.0, opening + s.declaration.1, vec![]));
            let is_simple = fullmatch(&[&cs(&format!(r"{IDENT}|-?\d+"))], 0, &s.expression).is_some();
            for r in &s.reads {
                let mut t = vec![];
                if !is_simple {
                    t.push('(');
                }
                t.extend_from_slice(&s.expression);
                if !is_simple {
                    t.push(')');
                }
                edits.push((s.b + r.0, s.b + r.1, t));
            }
        }
        let item = (FAMILY.to_string(), edit(source, &edits));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inner_loop_invariant_inline.variants" => {
            let header = a.get(2).map_or_else(Vec::new, |value| text(value));
            let r = variants_with_header(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern s32 current;
void f(s32 input, s32 *pointer) {
    s32 local;
    s32 cached;
    local = input * 2;
    cached = local + input;
    do {
        consume(cached);
        change_state();
    } while (again());
}
";

    #[test]
    fn rejects_a_global_snapshot_even_if_the_loop_does_not_name_its_writer() {
        let src = SOURCE.replace("local + input", "current");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn keeps_dereferences_and_escaped_local_snapshots_outside_the_loop() {
        let deref = SOURCE.replace("local + input", "*pointer");
        let escaped = SOURCE.replace("cached = local", "escape_slot(&((local)));\n    cached = local");
        for src in [deref, escaped] {
            assert!(variants(&cs(&src), &cs("f")).is_empty());
        }
    }

    #[test]
    fn rejects_a_write_in_the_do_while_condition() {
        let src = SOURCE.replace("again()", "(local)++");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn accepts_unescaped_local_and_parameter_arithmetic() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(children.len(), 2);
        assert!(st(&children[0].1).contains("consume((local + input));"));
        assert!(st(&children[1].1).contains("do { cached = local + input;"));
    }
}
