//! A row offset stepped by hand beside its row counter, written back as the multiple it always is: `row = y * S;` with
//! `row += S; y++;` as the only later changes of either becomes `y * S` at every read of `row`. GCC strength-reduces the
//! indexed spelling into a register of its own (a `mult` before the loop, the step beside the counter's, the stride
//! hoisted), and a draft writes that register back as a local.
//!
//! Why the program means the same: `row == y * S` holds from the assignment on, because `S` names nothing the function
//! writes afterwards, `y` and `row` change only together (`y` by one, `row` by `S`, with nothing between them) and
//! neither has its address taken. Both are words, so the product wraps exactly as the running sum does. A rule can't
//! say this: it is about every write of three names at once.
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, span, Edit};
use super::RustRepairMeta;

type Text = Vec<char>;
const FAMILY: &str = "stepped_row_offset_fold";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 110,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const WORDS: &str = r"(?:s32|u32|int|unsigned int|long|unsigned long)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

struct Fold {
    row: String,
    product: String,
    reads: Vec<(usize, usize)>,
    edits: Vec<Edit>,
}

/// Whether the function writes `name` in `text`, other than declaring it.
fn writes(text: &[char], name: &str) -> Vec<(usize, usize)> {
    re(&format!(
        r"(?<![\w.>]){name}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{name}\b"
    ))
    .find_all(text)
    .iter()
    .map(|m| span(m, 0))
    .collect()
}

/// Where the statement ending at `at` leaves off: only after `;`, `{`, `}` or a label's `:` is the next statement one
/// that always runs with its neighbours, never a braceless `if`'s.
fn starts_statement(body: &[char], at: usize) -> bool {
    body[..at].iter().rev().find(|c| !c.is_whitespace()).is_none_or(|&c| matches!(c, ';' | '{' | '}' | ':'))
}

fn fold(body: &[char], outer: &[char], row: &str, counter: &str, stride: &str, init: (usize, usize)) -> Option<Fold> {
    let word = |name: &str| {
        re(&format!(r"(?<![\w.>]){WORDS}\s+(?:[A-Za-z_]\w*\s*,\s*)*{name}\s*[,;=)]")).search(body, 0).is_some()
            || re(&format!(r"(?<![\w.>]){WORDS}\s+{name}\s*[,)]")).search(outer, 0).is_some()
    };
    let local = re(&format!(r"(?<![\w.>]){WORDS}\s+(?:[A-Za-z_]\w*\s*,\s*)*{row}\s*[,;]")).search(body, 0)?;
    if !word(counter) || row == counter {
        return None;
    }
    let factors: Vec<String> = re(r"\b[A-Za-z_]\w*").find_all(&cs(stride)).iter().map(|m| st(group(&cs(stride), m, 0))).collect();
    if factors.iter().any(|f| f == row || f == counter || !writes(&body[init.1..], f).is_empty()) {
        return None;
    }
    // A global stride can change under the loop (a call, a store through a pointer) and the running sum does not follow
    // it, and a float or 64-bit one does not wrap as the sum does. The product must also keep the row's signedness.
    let kind = |name: &str, types: &str| {
        let declared = |text: &[char], end: &str| re(&format!(r"(?<![\w.>])(?:{types})\s+(?:[A-Za-z_]\w*\s*,\s*)*{name}\s*{end}")).search(text, 0).is_some();
        declared(body, r"[,;=)]") || declared(outer, r"[,)]")
    };
    let integers = r"s32|u32|int|unsigned int|long|unsigned long|s16|u16|s8|u8|short|char";
    let unsigned = r"u32|unsigned int|unsigned long";
    if factors.iter().any(|f| !kind(f, integers)) || kind(row, unsigned) != (kind(counter, unsigned) || factors.iter().any(|f| kind(f, unsigned))) {
        return None;
    }
    let taken = |name: &str| re(&format!(r"(?<![\w)\]&])&\s*\(?\s*{name}\b")).search(body, 0).is_some();
    if taken(row) || taken(counter) || factors.iter().any(|f| taken(f)) {
        return None;
    }
    // The step is usually written without the parentheses the product needs.
    let bare = regex_of(stride.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(stride));
    let spelled = format!(r"(?:{}|{bare})", regex_of(stride));
    let step = format!(r"{row}\s*\+=\s*{spelled}\s*;");
    let bump = format!(r"(?:{counter}\s*\+\+|\+\+\s*{counter}|{counter}\s*\+=\s*1)\s*;");
    let pair = re(&format!(r"(?<![\w.>])(?:(?P<a>{step})(?P<g>\s*){bump}|{bump}(?P<h>\s*)(?P<b>{step}))"));
    let mut edits = vec![];
    let (mut steps, mut bumps) = (vec![], vec![]);
    for hit in pair.find_all(body) {
        let (from, to) = span(&hit, 0);
        if from < init.1 || !starts_statement(body, from) {
            continue;
        }
        let step_span = if hit[2].is_some() { span(&hit, 1) } else { span(&hit, 4) };
        steps.push(step_span);
        bumps.push((from, to));
    }
    if steps.is_empty() {
        return None;
    }
    let inside = |at: usize, spans: &[(usize, usize)]| spans.iter().any(|&(a, b)| a <= at && at < b);
    if writes(body, row).iter().any(|&(a, _)| !(init.0 <= a && a < init.1) && !inside(a, &steps))
        || writes(&body[init.1..], counter).iter().any(|&(a, _)| !inside(a + init.1, &bumps))
    {
        return None;
    }
    let declaration = span(&local, 0);
    let mut reads = vec![];
    for hit in re(&format!(r"(?<![\w.>]){row}\b")).find_all(body) {
        let (a, b) = span(&hit, 0);
        if inside(a, &steps) || (init.0 <= a && a < init.1) || (declaration.0 <= a && a < declaration.1) {
            continue;
        }
        if a < init.1 {
            return None;
        }
        reads.push((a, b));
    }
    if reads.is_empty() {
        return None;
    }
    edits.extend(steps.iter().map(|&(a, b)| (a, b, vec![])));
    edits.push((init.0, init.1, vec![]));
    Some(Fold { row: row.to_string(), product: format!("{counter} * {stride}"), reads, edits })
}

fn regex_of(stride: &str) -> String {
    stride
        .split_whitespace()
        .collect::<String>()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '_' { c.to_string() } else { format!(r"\s*\{c}\s*") })
        .collect()
}

/// Take `row` out of the declaration that names it.
fn undeclare(body: &[char], row: &str) -> Option<Edit> {
    let alone = re(&format!(r"(?m)^[ \t]*{WORDS}\s+{row}\s*;[ \t]*\n?"));
    if let Some(hit) = alone.search(body, 0) {
        let (a, b) = span(&hit, 0);
        return Some((a, b, vec![]));
    }
    for pattern in [format!(r"\s*,\s*{row}(?=\s*[,;])"), format!(r"(?<=\s){row}\s*,\s*(?=[A-Za-z_])")] {
        let declaration = re(&format!(r"(?m)^[ \t]*{WORDS}\s+[\w \t,]*\b{row}\b[\w \t,]*;"));
        let line = declaration.search(body, 0)?;
        let (a, b) = span(&line, 0);
        if let Some(hit) = re(&pattern).search(&body[a..b], 0) {
            let (from, to) = span(&hit, 0);
            return Some((a + from, a + to, vec![]));
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (start, end) = (part.opening + 1, part.end - 1);
    let body = &part.clean[start..end];
    let outer = &part.clean[..part.opening];
    let outer = &outer[outer.iter().rposition(|&c| c == '}' || c == ';').map_or(0, |p| p + 1)..];
    if re(r"\b(?:goto|volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let assignment = re(&format!(
        r"(?<![\w.>])(?P<row>{IDENT})\s*=\s*(?P<y>{IDENT})\s*\*\s*(?P<s>\(\s*{IDENT}(?:\s*[-+]\s*(?:{IDENT}|\d+))?\s*\)|{IDENT}|\d+)\s*;"
    ));
    let mut folds: Vec<Fold> = vec![];
    for hit in assignment.find_all(body) {
        let at = span(&hit, 0);
        // The assignment stands in the function's own block, so every later statement comes after it.
        let depth: i64 = body[..at.0].iter().map(|&c| (c == '{') as i64 - (c == '}') as i64).sum();
        if depth != 0 || !starts_statement(body, at.0) {
            continue;
        }
        let row = st(group(body, &hit, 1));
        if folds.iter().any(|f| f.row == row) {
            continue;
        }
        let (counter, stride) = (st(group(body, &hit, 2)), st(group(body, &hit, 3)));
        folds.extend(fold(body, outer, &row, &counter, &stride, at));
    }
    if folds.is_empty() {
        return vec![];
    }
    let mut edits: Vec<Edit> = vec![];
    for f in folds {
        for &(a, b) in &f.reads {
            let before = body[..a].iter().rev().find(|c| !c.is_whitespace());
            let after = body[b..].iter().find(|c| !c.is_whitespace());
            let open = matches!(before, Some('[' | '(' | '=' | ',')) && matches!(after, Some(']' | ')' | '+' | ';' | ','));
            let text = if open { f.product.clone() } else { format!("({})", f.product) };
            edits.push((start + a, start + b, cs(&text)));
        }
        edits.extend(f.edits.iter().map(|(a, b, t)| (start + a, start + b, t.clone())));
        let Some((a, b, t)) = undeclare(body, &f.row) else { return vec![] };
        edits.push((start + a, start + b, t));
    }
    let child = edit(source, &edits);
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    (name == "stepped_row_offset_fold.variants").then(|| list(&variants(&text(args[0]), &text(args[1])), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: &str = "void f(u8 *s, s32 y, s32 w) {\n    s32 x, row;\n    row = y * (w + 1);\n    while (*s) {\n        switch (*s) {\n        case 10: row += w + 1; y++;\n            break;\n        default: buf[row + x] = *s;\n        }\n        s++;\n    }\n}\n";

    fn one(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn a_stepped_row_offset_is_written_as_the_product() {
        let kids = one(GRID);
        assert_eq!(kids.len(), 1);
        assert!(kids[0].contains("s32 x;") && kids[0].contains("buf[y * (w + 1) + x] = *s;"), "{}", kids[0]);
        assert!(kids[0].contains("case 10:  y++;"), "{}", kids[0]);
    }

    #[test]
    fn anything_that_could_part_the_two_declines() {
        // A stride read from a global, or one that is not an integer.
        assert!(one(&GRID.replace("w + 1", "D_1 + 1")).is_empty());
        assert!(one(&GRID.replace("s32 w)", "f32 w)")).is_empty());
        assert!(one(&GRID.replace("s32 w)", "u32 w)")).is_empty());
        for (from, to) in [
            ("y++;", "y += 2;"),
            ("y++;", "if (x) y++;"),
            ("s++;\n", "y = 0;\n"),
            ("s++;\n", "w++;\n"),
            ("s++;\n", "row = 0;\n"),
            ("s++;\n", "g(&y);\n"),
            ("case 10: ", "case 10: if (x) "),
            ("    row = y * (w + 1);\n", "    if (x) row = y * (w + 1);\n"),
        ] {
            let changed = GRID.replace(from, to);
            assert!(one(&changed).is_empty(), "{to}");
        }
    }
}
