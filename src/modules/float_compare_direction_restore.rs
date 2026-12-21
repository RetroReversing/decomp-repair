//! Rust-only repair: a float comparison that compares the wrong way round, put back the way the target compares, alone
//! and together with the mirror of one other float comparison.
//!
//! A saved best can hold a float test whose direction is not the game's: `(D_K < (f64) x)` where the target's
//! `c.lt.d $f10, $f6` compares `x` (converted into `$f10`) below the constant (loaded into `$f6`), that is
//! `(f64) x < D_K`. The registers are the same on both sides; only the compare's two operands are exchanged, which no
//! meaning-keeping rewrite reaches (`relational_operand_mirror` writes `(f64) x > D_K`, which IDO compiles to the same
//! `c.lt.d $f6, $f10`). `float_compare_operand_flip` changes the direction too, but only inside a negated `!(a < b)`.
//!
//! IDO 5.3 hands out float temporaries in rotation across the whole function, so restoring that test moves every later
//! float register by one and alone scores worse; the rest comes back with one later test mirrored. In an N64 game's
//! 366-instruction animation step (IDO 5.3 `-O1`), `|| (D_800DE010 < (f64) D_800D3164)` restored to
//! `|| ((f64) D_800D3164 < D_800DE010)` scored 175 -> 240 alone, and together with the next block's
//! `if (D_800DE018 < (f64) D_800D316C)` written `if ((f64) D_800D316C > D_800DE018)` it was exact (175 -> 0). The
//! restored test written `D_800DE010 > (f64) D_800D3164` (same meaning) scored 260 with the same mirror: the side
//! written first matters, so both spellings are offered.
//!
//! Changing a test's direction changes the program, so the family runs only when the judge's rows show a float compare
//! whose two operands are the target's exchanged (`c.lt.d $f10, $f6` against `c.lt.d $f6, $f10`): the target's own
//! compare is the evidence. Children: each float comparison (a test, or one term of an `&&`/`||` chain, parentheses
//! around it kept) written in the other direction, in both spellings, alone and with each other float comparison
//! mirrored (`A < B` as `B > A`, meaning kept).
use super::integer_repair_support::{edit, view};
use super::label_if_goto_copy::close_of;
use super::pattern_repairs::re;
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_compare_direction_restore",
    families: &["float_compare_direction_restore"],
    needs: &["source", "name", "rows"],
    order: 87,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_compare_direction_restore";
const LIMIT: usize = 160;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// `c.cond.fmt $fA, $fB` as (cond.fmt, A, B).
fn float_compare(line: &[char]) -> Option<(String, String, String)> {
    let pattern = re(r"c\.([a-z]+\.[sd])\s+(\$f\d+)\s*,\s*(\$f\d+)");
    let m = pattern.search(line, 0)?;
    let g = |i: usize| s(&line[m[2 * i].unwrap()..m[2 * i + 1].unwrap()]);
    Some((g(1), g(2), g(3)))
}

/// Whether some row has a float compare whose operands are the target's exchanged.
fn exchanged_compare(rows: &[Row]) -> bool {
    rows.iter().any(|(_, target, candidate)| {
        match (float_compare(target), float_compare(candidate)) {
            (Some((tc, ta, tb)), Some((cc, ca, cb))) => tc == cc && ta == cb && tb == ca && ta != tb,
            _ => false,
        }
    })
}

/// The one top-level relational operator of `term`: (start, length, operator).
fn relation(term: &[char]) -> Option<(usize, usize, &'static str)> {
    let mut depth = 0i64;
    let mut found: Option<(usize, usize, &'static str)> = None;
    let mut i = 0;
    while i < term.len() {
        let c = term[i];
        let next = term.get(i + 1).copied();
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth != 0 => {}
            '?' | ',' => return None,
            '&' if next == Some('&') => return None,
            '|' if next == Some('|') => return None,
            '-' if next == Some('>') => {
                i += 2;
                continue;
            }
            '<' | '>' => {
                if next == Some(c) {
                    i += 2; // a shift
                    if term.get(i) == Some(&'=') {
                        return None;
                    }
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                let eq = next == Some('=');
                let op = match (c, eq) {
                    ('<', false) => "<",
                    ('<', true) => "<=",
                    ('>', false) => ">",
                    _ => ">=",
                };
                found = Some((i, op.len(), op));
                i += op.len();
                continue;
            }
            '=' if next != Some('=') && i > 0 && !matches!(term[i - 1], '=' | '!' | '<' | '>') => return None,
            _ => {}
        }
        i += 1;
    }
    found
}

fn mirror(op: &str) -> &'static str {
    match op {
        "<" => ">",
        "<=" => ">=",
        ">" => "<",
        _ => "<=",
    }
}

/// The terms of `cond` split at its top-level `&&`/`||`, each trimmed and stripped of parentheses that enclose all of
/// it: (start, end) offsets into `cond`.
fn terms(cond: &[char]) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let mut depth = 0i64;
    let mut start = 0;
    let mut i = 0;
    while i < cond.len() {
        let c = cond[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '&' | '|' if depth == 0 && cond.get(i + 1) == Some(&c) => {
                spans.push((start, i));
                i += 2;
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    spans.push((start, cond.len()));
    let mut out = vec![];
    for (mut a, mut b) in spans {
        loop {
            while a < b && cond[a].is_whitespace() {
                a += 1;
            }
            while b > a && cond[b - 1].is_whitespace() {
                b -= 1;
            }
            if b > a + 1 && cond[a] == '(' && close_of(cond, a) == Some(b - 1) {
                a += 1;
                b -= 1;
                continue;
            }
            break;
        }
        if a < b {
            out.push((a, b));
        }
    }
    out
}

/// Names the source declares as `f32`, `f64`, `float` or `double`.
fn float_names(source: &[char]) -> Vec<String> {
    let decl = re(r"\b(?:f32|f64|float|double)\s+\**\s*([A-Za-z_]\w*)");
    let mut names = vec![];
    let mut at = 0;
    while let Some(m) = decl.search(source, at) {
        at = m[1].unwrap();
        let name = s(&source[m[2].unwrap()..m[3].unwrap()]);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn is_float_side(side: &str, names: &[String]) -> bool {
    let cast = re(r"\(\s*(?:f32|f64|float|double)\s*\)");
    let literal = re(r"(?:^|[^\w.])\d+\.\d*(?:[eE][-+]?\d+)?[fF]?");
    let text = cs(side);
    if cast.search(&text, 0).is_some() || literal.search(&text, 0).is_some() {
        return true;
    }
    let word = re(r"[A-Za-z_]\w*");
    let mut at = 0;
    while let Some(m) = word.search(&text, at) {
        at = m[1].unwrap();
        if names.contains(&s(&text[m[0].unwrap()..m[1].unwrap()])) {
            return true;
        }
    }
    false
}

/// One float comparison: its span in the source and its sides and operator.
struct Site {
    start: usize,
    end: usize,
    left: String,
    op: &'static str,
    right: String,
}

impl Site {
    /// The other direction, sides exchanged: `L < R` -> `R < L`.
    fn swapped(&self) -> String {
        format!("{} {} {}", self.right, self.op, self.left)
    }
    /// The other direction, operator mirrored: `L < R` -> `L > R`.
    fn turned(&self) -> String {
        format!("{} {} {}", self.left, mirror(self.op), self.right)
    }
    /// The same test mirrored: `L < R` -> `R > L`.
    fn mirrored(&self) -> String {
        format!("{} {} {}", self.right, mirror(self.op), self.left)
    }
}

pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Vec<(Text, Text)> {
    if !exchanged_compare(rows) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let names = float_names(clean);
    let test = re(r"\b(?:if|while)\s*\(");
    let mut sites: Vec<Site> = vec![];
    let mut at = part.opening;
    while let Some(m) = test.search(&clean[..part.end], at) {
        let open = m[1].unwrap() - 1;
        at = m[1].unwrap();
        let Some(close) = close_of(clean, open) else { continue };
        let cond = &clean[open + 1..close];
        for (a, b) in terms(cond) {
            let term = &cond[a..b];
            let Some((op_at, len, op)) = relation(term) else { continue };
            let (left, right) = (s(&term[..op_at]), s(&term[op_at + len..]));
            let (left, right) = (left.trim().to_string(), right.trim().to_string());
            if left.is_empty() || right.is_empty() || term.contains(&'\n') {
                continue;
            }
            if !is_float_side(&left, &names) && !is_float_side(&right, &names) {
                continue;
            }
            sites.push(Site { start: open + 1 + a, end: open + 1 + b, left, op, right });
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |child: Text| {
        if child != source && out.len() < LIMIT && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    };
    for site in &sites {
        for text in [site.swapped(), site.turned()] {
            push(edit(source, &[(site.start, site.end, cs(&text))]));
        }
    }
    for site in &sites {
        for text in [site.swapped(), site.turned()] {
            for other in sites.iter().filter(|o| o.start != site.start) {
                push(edit(source, &[(site.start, site.end, cs(&text)), (other.start, other.end, cs(&other.mirrored()))]));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "float_compare_direction_restore.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &decode_rows(a[2]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(m: &str, t: &str, c: &str) -> Row {
        (cs(m), cs(t), cs(c))
    }

    const SOURCE: &str = "extern f32 D_3164;\nextern f32 D_316C;\nextern f64 D_E008;\nextern f64 D_E010;\nextern f64 D_E018;\n\nvoid f(void) {\n    if (((f64) D_3164 > D_E008) || (D_E010 < (f64) D_3164)) {\n        D_3164 = 0.0f;\n    }\n    if (D_E018 < (f64) D_316C) {\n        D_316C = 1.0f;\n    }\n}\n";

    fn exchanged() -> Vec<Row> {
        vec![row("r", "c.lt.d $f10, $f6", "c.lt.d $f6, $f10")]
    }

    fn texts(out: &[(Text, Text)]) -> Vec<String> {
        out.iter().map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn restores_the_term_and_mirrors_the_next_test_in_one_child() {
        let out = texts(&variants(&cs(SOURCE), &cs("f"), &exchanged()));
        let want = SOURCE
            .replace("(D_E010 < (f64) D_3164)", "((f64) D_3164 < D_E010)")
            .replace("if (D_E018 < (f64) D_316C)", "if ((f64) D_316C > D_E018)");
        assert!(out.contains(&want), "{out:#?}");
        let alone = SOURCE.replace("(D_E010 < (f64) D_3164)", "((f64) D_3164 < D_E010)");
        assert!(out.contains(&alone));
        let turned = SOURCE.replace("(D_E010 < (f64) D_3164)", "(D_E010 > (f64) D_3164)");
        assert!(out.contains(&turned));
    }

    #[test]
    fn needs_an_exchanged_float_compare_in_the_rows() {
        assert!(variants(&cs(SOURCE), &cs("f"), &[]).is_empty());
        let rotated = vec![row("r", "c.lt.d $f10, $f6", "c.lt.d $f4, $f10")];
        assert!(variants(&cs(SOURCE), &cs("f"), &rotated).is_empty());
    }

    #[test]
    fn leaves_integer_tests_alone() {
        let source = "extern s32 a;\nextern s32 b;\nvoid f(void) {\n    if (a < b) {\n        a = 0;\n    }\n}\n";
        assert!(variants(&cs(source), &cs("f"), &exchanged()).is_empty());
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        let hex = |t: &str| t.chars().map(|c| format!("{:x}", c as u32)).collect::<Vec<_>>().join(".");
        let rows = format!("[[{},{},{}]]", hex("r"), hex("c.lt.d $f10, $f6"), hex("c.lt.d $f6, $f10"));
        let answer = dispatch("float_compare_direction_restore.variants", &[&hex(SOURCE), &hex("f"), &rows]).unwrap();
        assert!(answer.starts_with("[(") && answer.matches("),(").count() >= 2, "{answer}");
        assert_eq!(dispatch("float_compare_direction_restore.variants", &[&hex(SOURCE), &hex("f"), "[]"]).unwrap(), "[]");
        assert!(dispatch("other.variants", &[]).is_none());
    }
}
