//! commuted_operand_declaration_swap: two same-typed locals added as `x + y`, written `y + x` with their declarations
//! swapped too, as one child.
//!
//! Under SN GCC 2.8.1 (`-G0 -mips3 -O2`) a byte-field sum `p->x + a + b + c` held its operands in the target's
//! registers only when `a` was declared before `b` AND written before it: each edit alone scored 25 or 10 from 10
//! (global.c breaks the tie between equal-priority pseudos by pseudo number, which follows declaration order, while
//! the operand order decides which one combine keeps as the first source). Neither half improves alone, so a
//! one-step search never reaches the pair: the family offers them together.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "commuted_operand_declaration_swap",
    families: &["commuted_operand_declaration_swap"],
    needs: &["source", "name"],
    order: 160,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "commuted_operand_declaration_swap";
const LIMIT: usize = 8;
type Text = Vec<char>;

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The body of `name`: the index just after its opening brace and the index of its closing brace.
pub(super) fn body(src: &[char], name: &str) -> Option<(usize, usize)> {
    let n: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i + n.len() <= src.len() {
        if src[i..i + n.len()] == n[..]
            && (i == 0 || !word(src[i - 1]))
            && src[i + n.len()..].iter().find(|c| !c.is_whitespace()) == Some(&'(')
        {
            // The parameter list, then a `{` (a prototype ends with `;` instead).
            let mut j = i + n.len();
            let mut depth = 0i32;
            while j < src.len() {
                match src[j] {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            let k = (j + 1..src.len()).find(|&k| !src[k].is_whitespace())?;
            if src[k] == '{' {
                let mut d = 0i32;
                for e in k..src.len() {
                    match src[e] {
                        '{' => d += 1,
                        '}' => {
                            d -= 1;
                            if d == 0 {
                                return Some((k + 1, e));
                            }
                        }
                        _ => {}
                    }
                }
                return None;
            }
            i = j;
        }
        i += 1;
    }
    None
}

pub(super) struct Decl {
    pub(super) line: (usize, usize),
    pub(super) ty: String,
    pub(super) name: String,
}

/// One-name declarations (`s32 a;`) at the top of the body, before its first statement.
pub(super) fn declarations(src: &[char], start: usize, end: usize) -> Vec<Decl> {
    let mut out = vec![];
    let mut i = start;
    while i < end {
        let e = (i..end).find(|&k| src[k] == '\n').map_or(end, |k| k + 1);
        let line: String = src[i..e].iter().collect();
        let t = line.trim();
        if t.is_empty() {
            i = e;
            continue;
        }
        if !t.ends_with(';') || t.contains(['=', '(', ',', '[', '{', '}']) || t.starts_with("return") {
            break;
        }
        let words: Vec<&str> = t[..t.len() - 1].split_whitespace().collect();
        if words.len() < 2 {
            break;
        }
        let name = words[words.len() - 1].trim_start_matches('*');
        if name.is_empty() || !name.chars().all(word) {
            break;
        }
        let ty = t[..t.len() - 1 - name.len()].split_whitespace().collect::<Vec<_>>().join(" ");
        out.push(Decl { line: (i, e), ty, name: name.to_string() });
        i = e;
    }
    out
}

fn at_word(src: &[char], i: usize, w: &[char]) -> bool {
    i + w.len() <= src.len()
        && src[i..i + w.len()] == w[..]
        && (i == 0 || !word(src[i - 1]))
        && (i + w.len() == src.len() || !word(src[i + w.len()]))
}

fn skip_ws(src: &[char], mut i: usize, end: usize) -> usize {
    while i < end && src[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The operand `y` or a parenthesised cast of it (`((u8) y)`, `(s32)y`) starting at `i`: its end.
fn operand(src: &[char], i: usize, end: usize, y: &[char]) -> Option<usize> {
    if at_word(src, i, y) {
        return Some(i + y.len());
    }
    if src.get(i) != Some(&'(') {
        return None;
    }
    let mut d = 0i32;
    let mut j = i;
    while j < end {
        match src[j] {
            '(' => d += 1,
            ')' => {
                d -= 1;
                if d == 0 {
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    if j >= end {
        return None;
    }
    let mut close = j + 1;
    // `(s32)y` form: the parenthesised type, then the name.
    let inner: String = src[i..close].iter().collect();
    let words: Vec<&str> = inner.split(|c: char| !word(c)).filter(|w| !w.is_empty()).collect();
    let yname: String = y.iter().collect();
    if inner.chars().all(|c| word(c) || c.is_whitespace() || "()*".contains(c)) {
        if words.last() == Some(&yname.as_str()) {
            return Some(close);
        }
        if !words.contains(&yname.as_str()) {
            let k = skip_ws(src, close, end);
            if at_word(src, k, y) {
                close = k + y.len();
                return Some(close);
            }
        }
    }
    None
}

/// Every `x + Y` (Y being `y` or a cast of it) in a sum, as (x start, operand start, operand end).
fn sums(src: &[char], start: usize, end: usize, x: &[char], y: &[char]) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    let mut i = start;
    while i < end {
        if at_word(src, i, x) {
            let before = src[start..i].iter().rev().find(|c| !c.is_whitespace()).copied();
            let p = skip_ws(src, i + x.len(), end);
            if matches!(before, Some('=' | '(' | '+' | ',')) && src.get(p) == Some(&'+') && src.get(p + 1) != Some(&'+') {
                let q = skip_ws(src, p + 1, end);
                if let Some(r) = operand(src, q, end, y) {
                    let after = skip_ws(src, r, end);
                    if !matches!(src.get(after), Some('*' | '/' | '%' | '(' | '[' | '.') | None)
                        && !(src.get(after) == Some(&'-') && src.get(after + 1) == Some(&'>'))
                    {
                        out.push((i, q, r));
                        i = r;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let fname: String = name.iter().collect();
    let Some((start, end)) = body(source, &fname) else { return vec![] };
    let decls = declarations(source, start, end);
    let mut found: Vec<(Text, Text)> = vec![];
    for (a, first) in decls.iter().enumerate() {
        for second in &decls[a + 1..] {
            if first.ty != second.ty {
                continue;
            }
            for (x, y) in [(first, second), (second, first)] {
                let (xn, yn): (Text, Text) = (x.name.chars().collect(), y.name.chars().collect());
                let hits = sums(source, first.line.1, end, &xn, &yn);
                if hits.is_empty() {
                    continue;
                }
                // Swap the two declaration lines, and write each sum the other way round.
                let mut edits: Vec<(usize, usize, Text)> = vec![
                    (first.line.0, first.line.1, source[second.line.0..second.line.1].to_vec()),
                    (second.line.0, second.line.1, source[first.line.0..first.line.1].to_vec()),
                ];
                for (xs, ys, ye) in hits {
                    let mut text: Text = source[ys..ye].to_vec();
                    text.extend_from_slice(&source[xs + xn.len()..ys]);
                    text.extend_from_slice(&xn);
                    edits.push((xs, ye, text));
                }
                edits.sort_by_key(|e| e.0);
                let mut child: Text = vec![];
                let mut at = 0;
                for (s, e, t) in edits {
                    child.extend_from_slice(&source[at..s]);
                    child.extend_from_slice(&t);
                    at = e;
                }
                child.extend_from_slice(&source[at..]);
                if child != source && found.iter().all(|(_, c)| *c != child) {
                    found.push((cs(FAMILY), child));
                }
                if found.len() >= LIMIT {
                    return found;
                }
            }
        }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "commuted_operand_declaration_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn swaps_declarations_and_operands_together() {
        // An SN GCC 2.8.1 byte sum (a bowling game's score line): 10 -> 0 only with both edits.
        let src = "void f(u8 *p, s16 *q) {\n    s32 v;\n    s32 b;\n    u8 t;\n    s32 a;\n    s32 c;\n\n    a = p[0xF];\n    b = p[0x10];\n    c = p[0x11];\n    if (q != NULL) {\n        v = *q + b + ((u8) a) + c;\n    } else {\n        v = b + ((u8) a) + c;\n    }\n    g(v);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        let child = &out[0];
        assert!(child.contains("    s32 v;\n    s32 a;\n    u8 t;\n    s32 b;\n"));
        assert!(child.contains("v = *q + ((u8) a) + b + c;"));
        assert!(child.contains("v = ((u8) a) + b + c;"));
    }

    #[test]
    fn leaves_products_and_differences_alone() {
        assert!(run("void f(void) {\n    s32 a;\n    s32 b;\n    g(2 * a + b, c - a + b, a + b * 2);\n}\n").is_empty());
        // Different types are not a tie global.c breaks by declaration order.
        assert!(run("void f(void) {\n    s32 a;\n    u8 b;\n    g(a + b);\n}\n").is_empty());
    }
}
