//! read_in_loop_condition: a byte read before a loop and again at the end of each turn, as one read in the condition.
//!
//! ```text
//! op = node->firstOp;                    at = (u8 *) node + 6;
//! at = (u8 *) node + 7;             ->   while ((op = *at++) != 6) {
//! while (op != 6) {                          body;
//!     body;                              }
//!     op = *at++;
//! }
//! ```
//!
//! GCC 2.7.2 marks where a `while` with an assignment in its condition is tested again, and `reorg.c` turns the branch and
//! jump of an inner loop at the body's end back round only when it finds that mark.
//!
//! What keeps the meaning: the first read is the byte just before where the cursor starts (the member's offset in the
//! base's record, or a subscript one less than the cursor's step), of the cursor's element type, and nothing runs between
//! it and the cursor's start; between them and the loop only other locals are set, from expressions that call and write
//! nothing; the body has no `continue` of this loop (a label right before the last read keeps it from being one).
//!
//! Why no rule: a site cannot read a member's offset in a record, nor tell an inner loop's `continue` from this one's.
use super::draft_tree::load_plain;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "read_in_loop_condition";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 195,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())
}

/// The statements' spans of a braced body, a compound statement being one.
fn statements(c: &[char], mut at: usize, stop: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut start) = (0i32, None);
    while at < stop {
        let ch = c[at];
        if !ch.is_whitespace() && start.is_none() {
            start = Some(at);
        }
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && (ch == ';' || ch == '}') {
            if let Some(s) = start.take() {
                out.push((s, at + 1));
            }
        }
        at += 1;
    }
    out
}

/// Whether the body has a `continue` that is the loop's own: one in no loop inside it.
fn continues(c: &[char], from: usize, to: usize) -> bool {
    let mut inner: Vec<(usize, usize)> = vec![];
    for m in finditer(&re(r"\b(?:while|for|do)\b"), c, from, to) {
        let mut at = span(&m, 0).1;
        while at < to && c[at].is_whitespace() {
            at += 1;
        }
        if at < to && c[at] == '(' {
            at = close(c, at, '(', ')').unwrap_or(to);
        }
        while at < to && c[at].is_whitespace() {
            at += 1;
        }
        if at < to && c[at] == '{' {
            inner.push((at, close(c, at, '{', '}').unwrap_or(to)));
        }
    }
    finditer(&re(r"\bcontinue\b"), c, from, to).iter().any(|m| {
        let at = span(m, 0).0;
        !inner.iter().any(|&(a, b)| at >= a && at < b)
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let c = &part.clean;
    let head = re(&format!(r"\bwhile\s*\(\s*({IDENT})\s*!=\s*(-?(?:0[xX][0-9a-fA-F]+|[0-9]+)|[A-Z_][A-Z0-9_]*)\s*\)\s*\{{"));
    let mut draft = None;
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&head, c, part.opening, part.end) {
        if out.len() >= LIMIT {
            break;
        }
        let (at, brace) = (span(&m, 0).0, span(&m, 0).1 - 1);
        let (value, stop) = (st(group(c, &m, 1)), st(group(c, &m, 2)));
        let Some(end) = close(c, brace, '{', '}') else { continue };
        let body = statements(c, brace + 1, end - 1);
        let v = st(&escape(&cs(&value)));
        // The last statement, or the last two: `v = *p++;` or `v = *p; p++;`.
        let Some(&last) = body.last() else { continue };
        let step = re(&format!(r"^{v}\s*=\s*\*\s*({IDENT})\s*\+\+\s*;$"));
        let text = cs(&st(&c[last.0..last.1]));
        let (cursor, tail) = if let Some(k) = step.match_at(&text, 0) {
            (st(group(&text, &k, 1)), last.0)
        } else {
            let Some(&before) = body.len().checked_sub(2).and_then(|i| body.get(i)) else { continue };
            let two = cs(&format!("{}\n{}", st(&c[before.0..before.1]), st(&c[last.0..last.1])));
            let pair = re(&format!(r"^{v}\s*=\s*\*\s*({IDENT})\s*;\n(?:({IDENT})\s*\+\+|\+\+\s*({IDENT})|({IDENT})\s*\+=\s*1)\s*;$"));
            let Some(k) = pair.match_at(&two, 0) else { continue };
            let p = st(group(&two, &k, 1));
            let stepped = (2..5).map(|i| st(group(&two, &k, i))).find(|s| !s.is_empty()).unwrap_or_default();
            if p != stepped {
                continue;
            }
            (p, before.0)
        };
        if cursor == value || continues(c, brace + 1, tail) {
            continue;
        }
        // Above the loop in its own block: the first read and the cursor's start, in either order, among settings of others.
        let mut depth = 0;
        let Some(block) = (part.opening..at).rev().find(|&i| match c[i] {
            '}' => {
                depth += 1;
                false
            }
            '{' if depth == 0 => true,
            '{' => {
                depth -= 1;
                false
            }
            _ => false,
        }) else {
            continue;
        };
        let above = statements(c, block + 1, at);
        let p = st(&escape(&cs(&cursor)));
        let start = re(&format!(r"^{p}\s*=\s*(\(\s*(?:u8|s8|char|unsigned char|signed char)\s*\*\s*\)\s*)?({IDENT})\s*\+\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*;$"));
        let first = re(&format!(r"^{v}\s*=(?!=)\s*([\s\S]+?)\s*;$"));
        let set = re(&format!(r"^({IDENT})\s*=(?!=)\s*([\s\S]+?)\s*;$"));
        let (mut read, mut begin, mut others) = (None, None, vec![]);
        for &(a, b) in above.iter().rev() {
            let text = st(&c[a..b]);
            if read.is_none() && first.match_at(&cs(&text), 0).is_some() {
                read = Some((a, b, text));
            } else if begin.is_none() && start.match_at(&cs(&text), 0).is_some() {
                begin = Some((a, b, text));
            } else {
                others.push(text);
            }
            if read.is_some() && begin.is_some() {
                break;
            }
        }
        let (Some(read), Some(begin)) = (read, begin) else { continue };
        let begun = cs(&begin.2);
        let k = start.match_at(&begun, 0).unwrap();
        let (cast, base) = (st(group(&begun, &k, 1)), st(group(&begun, &k, 2)));
        let Some(n) = number(&st(group(&begun, &k, 3))) else { continue };
        if n < 1 || base == cursor || base == value {
            continue;
        }
        let text = cs(&read.2);
        let k = first.match_at(&text, 0).unwrap();
        let source_read = st(group(&text, &k, 1));
        if draft.is_none() {
            draft = Some(load_plain(source, header, &st(name)));
        }
        let Some(Some(d)) = draft.as_ref() else { break };
        // The others set a local nothing can reach but by its name, from a value that only reads.
        let effects = re(r"[A-Za-z_]\w*\s*\(|\+\+|--|(?<![=<>!])=(?!=)|(?:<<|>>)=|\]\s*\(|\{");
        let harmless = others.iter().all(|text| {
            let text = cs(text);
            let Some(k) = set.match_at(&text, 0) else { return false };
            let (to, from) = (st(group(&text, &k, 1)), st(group(&text, &k, 2)));
            let named = |w: &str, t: &str| re(&format!(r"(?<![\w.])(?<!->){}\b", st(&escape(&cs(w))))).search(&cs(t), 0).is_some();
            d.locals.iter().any(|l| l.name == to)
                && ![&value, &cursor, &base].contains(&&to)
                && effects.search(&cs(&from), 0).is_none()
                && !named(&value, &from)
                && !named(&cursor, &from)
                && !re(&format!(r"(?&)\s*{}\b(?!\s*(?:->|\.|\[))", st(&escape(&cs(&to))))).search(c, 0).is_some()
        });
        if !harmless {
            continue;
        }
        let byte = |t: &super::c_tree::Ty| t.ptr == 0 && t.dims.is_empty() && d.cx.unit.size(t) == Some(1);
        // The cursor's and the value's widths: the element is one byte, read the same way both times.
        let Some(element) = d.cx.vars.get(&cursor).and_then(|t| t.inner()).filter(|t| byte(t)) else { continue };
        let element = d.cx.unit.plain(&element);
        let Some(base_type) = d.cx.vars.get(&base) else { continue };
        // A cast to a byte pointer, or a base that already is one: otherwise `+ n` counts in records.
        let bytes = !cast.is_empty() || base_type.inner().is_some_and(|t| byte(&t));
        if !bytes {
            continue;
        }
        let b = st(&escape(&cs(&base)));
        let less = n - 1;
        let subscript = re(&format!(r"^(?:\(\s*\(\s*(?:u8|s8)\s*\*\s*\)\s*{b}\s*\)|{b})\s*\[\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\]$"));
        let field = re(&format!(r"^{b}\s*->\s*({IDENT})$"));
        let text = cs(&source_read);
        let same = if let Some(k) = subscript.match_at(&text, 0) {
            // A cast read has the cursor's own type: an `s8` read through a `u8` cursor changes the value's sign.
            let cast_as = re(r"^\(\s*\(\s*(u8|s8)\s*\*").match_at(&text, 0).map(|m| st(group(&text, &m, 1)));
            if cast_as.as_ref().is_some_and(|kind| re(&format!(r"(?<![\w.>]){kind}\s*\*\s*{p}(?!\w)")).search(c, 0).is_none()) {
                continue;
            }
            let typed = cast_as.is_some() || base_type.inner().is_some_and(|t| d.cx.unit.plain(&t).base == element.base);
            typed && number(&st(group(&text, &k, 1))) == Some(less)
        } else if let Some(k) = field.match_at(&text, 0) {
            let member = st(group(&text, &k, 1));
            base_type.inner().and_then(|t| d.cx.unit.record(&t)).and_then(|r| r.members.iter().find(|m| m.name == member))
                .is_some_and(|m| m.at == less && byte(&m.ty) && d.cx.unit.plain(&m.ty).base == element.base)
        } else {
            false
        };
        if !same {
            continue;
        }
        let from = if less == 0 {
            format!("{cursor} = {cast}{base};")
        } else {
            format!("{cursor} = {cast}{base} + {less};")
        };
        let line = |a: usize, b: usize| {
            let mut a = a;
            while a > 0 && matches!(source[a - 1], ' ' | '\t') {
                a -= 1;
            }
            (a, b + (source.get(b) == Some(&'\n')) as usize)
        };
        let (a, z) = line(read.0, read.1);
        let mut edits: Vec<Edit> = vec![(a, z, vec![]), (begin.0, begin.1, cs(&from))];
        edits.push((at, brace + 1, cs(&format!("while (({value} = *{cursor}++) != {stop}) {{"))));
        let (a, _) = line(tail, last.1);
        let z = last.1 + (source.get(last.1) == Some(&'\n')) as usize;
        edits.push((a, z, vec![]));
        edits.sort();
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "read_in_loop_condition.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct {\n    u16 kind;\n    u16 flags;\n    u8 pad[2];\n    u8 first;\n} Node;\n\nvoid f(Node *node) {\n    s32 op;\n    u8 *at;\n\n    op = node->first;\n    at = (u8 *) node + 7;\n    while (op != 6) {\n        while (op != 0) {\n            op--;\n            continue;\n        }\n        op = *at++;\n    }\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| st(&v.1)).collect()
    }

    #[test]
    fn the_member_before_the_cursor() {
        let out = all(SOURCE);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    at = (u8 *) node + 6;\n    while ((op = *at++) != 6) {") && !out[0].contains("node->first;") && !out[0].contains("op = *at++;\n"), "{}", out[0]);
        assert_eq!(all(&SOURCE.replace("op = node->first;", "op = ((u8 *) node)[6];")).len(), 1);
        assert!(all(&SOURCE.replace("op = node->first;", "op = ((s8 *) node)[6];")).is_empty());
    }

    #[test]
    fn another_byte_or_a_continue_stays() {
        assert!(all(&SOURCE.replace("+ 7;", "+ 8;")).is_empty());
        assert!(all(&SOURCE.replace("    u8 first;", "    s8 first;")).is_empty());
        assert!(all(&SOURCE.replace("        op = *at++;", "        if (op == 2) {\n            continue;\n        }\n        op = *at++;")).is_empty());
        assert!(all(&SOURCE.replace("    while (op != 6)", "    g();\n    while (op != 6)")).is_empty());
        assert!(all(&SOURCE.replace("    while (op != 6)", "    node->kind = 1;\n    while (op != 6)")).is_empty());
        let local = SOURCE.replace("    s32 op;\n", "    s32 op;\n    s32 n;\n").replace("    at = ", "    n = node->flags + (s32) node;\n    at = ");
        assert_eq!(all(&local).len(), 1);
        assert_eq!(all(&SOURCE.replace("    void f", "void f").replace("    op = node->first;", "    if (node->kind) {\n    op = node->first;").replace("        op = *at++;\n    }\n", "        op = *at++;\n    }\n    }\n")).len(), 1);
        assert!(all(&SOURCE.replace("(u8 *) node + 7", "node + 7")).is_empty());
    }
}
