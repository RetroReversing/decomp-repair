//! A pointer cursor dereferenced and stepped as `*q++` in the same block that steps a counter (`n++`), both set
//! together beforehand (`q = BASE; n = 0;`), written as `BASE[n]`: the counter indexes the array the cursor walked.
//!
//! Why: GCC 2.7.2's loop pass makes the address of `BASE[n]` a giv of the counter and gives that giv its own saved
//! register, copied from the array's base, while a source cursor is a separate user variable allocated by its own
//! priority. In a coroutine-style effect script (an N64 game, KMC GCC 2.7.2 -O2) a do-while launched one effect
//! every few frames with `(*cursor++)->frames = list; launched++;`; the target kept the base in `$s3` and the walk
//! in `$s4 = $s3`, which only the indexed form `objs[launched]` gives (492 -> 467, and with the counter merged into
//! the earlier loops' `i` the function matched). The rewrite is exact: after both start values, every write of the
//! cursor is the `*q++` and every write of the counter is the `n++` that follows it in straight-line code, so
//! `q == BASE + n` holds wherever the cursor is read.
//!
//! `cursor_counter_index` (lockstep_cursor_index.rs) does this for a plain `*q` beside a `q++;` statement in a loop
//! body whose counter steps at the same depth; it leaves a post-increment inside the dereference, and a step inside
//! an arm of the loop, which is where this one applies.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, slice, span, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "postinc_cursor_index";
const MAX_CHILDREN: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "postinc_cursor_index",
    families: &["postinc_cursor_index"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// Every write of `name` in `text`: assignments (plain or compound) and increments or decrements.
fn writes(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>])(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ))
    .find_all(text)
    .iter()
    .map(|m| span(m, 0))
    .collect()
}

/// `&name` as an address: not the second `&` of `&&` (`a && name`), nor a bitwise `x & name` (after `)` it may
/// follow a cast, so it counts).
fn address_taken(text: &[char], name: &[char]) -> bool {
    re(&format!(r"(?&)\s*{}\b", esc(name))).find_all(text).iter().any(|m| {
        let at = m[0].unwrap();
        !matches!(text[..at].iter().rev().find(|c| !c.is_whitespace()), Some(c) if c.is_alphanumeric() || "_]&".contains(*c))
    })
}

/// Every mention of `name` in `text` that is not a member name (`.name`, `->name`).
fn mentions(text: &[char], name: &[char]) -> Vec<usize> {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).iter().map(|m| m[0].unwrap()).collect()
}

/// Straight-line code: no block, no jump, no label, no conditional expression.
fn straight(text: &[char]) -> bool {
    !text.iter().any(|c| matches!(c, '{' | '}' | '?' | ':'))
        && re(r"\b(?:if|else|for|while|do|switch|case|default|goto|return|break|continue)\b").search(text, 0).is_none()
}

/// The innermost `{` that encloses `at` in `clean`, searched from `from`.
fn enclosing(clean: &[char], from: usize, at: usize) -> Option<usize> {
    let mut stack = vec![];
    for (i, c) in clean.iter().enumerate().take(at).skip(from) {
        match c {
            '{' => stack.push(i),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.pop()
}

/// The start of the statement holding `at`: just past the previous `;`, `{` or `}`.
fn statement_start(clean: &[char], at: usize) -> usize {
    clean[..at].iter().rposition(|c| matches!(c, ';' | '{' | '}')).map_or(0, |p| p + 1)
}

/// `name = VALUE;` as a whole statement starting at a write `w`: the statement's span and VALUE.
fn plain_assignment(clean: &[char], w: (usize, usize), name: &[char]) -> Option<((usize, usize), Text)> {
    let start = statement_start(clean, w.0);
    if !slice(clean, start, w.0).iter().all(|c| c.is_whitespace()) {
        return None;
    }
    let m = re(&format!(r"{}\s*=(?!=)\s*([^;]*);", esc(name))).match_at(clean, w.0)?;
    Some(((w.0, m[1].unwrap()), group(clean, &m, 1).iter().copied().filter(|c| !c.is_whitespace()).collect()))
}

/// The whole line of a statement when it stands alone on it, else the statement itself.
fn line(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let a = source[..start].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
    let b = source.iter().skip(end).position(|c| *c == '\n').map_or(source.len(), |p| end + p);
    if slice(source, a, start).iter().all(|c| c.is_whitespace()) && slice(source, end, b).iter().all(|c| c.is_whitespace()) {
        return (a, (b + 1).min(source.len()));
    }
    (start, end)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    if re(r"\b(?:asm|goto)\b").search(slice(clean, lo, hi), 0).is_some() {
        return vec![];
    }
    let body = slice(clean, 0, hi);
    let mut out: Vec<(Text, Text)> = vec![];
    let deref = re(&format!(r"\*\s*({IDENT})\s*\+\+"));
    for m in re(&format!(r"\*\s*{IDENT}\s*\+\+")).find_all(slice(clean, 0, hi)) {
        let (ds, de) = span(&m, 0);
        if ds < lo {
            continue;
        }
        // A unary `*`: the character before it opens an expression (not `a * q++`).
        match clean[..ds].iter().rev().find(|c| !c.is_whitespace()) {
            Some(c) if "(;{}=,!".contains(*c) => {}
            _ => continue,
        }
        let Some(d) = deref.match_at(clean, ds) else { continue };
        let q = group(clean, &d, 1).to_vec();
        // The cursor: written twice (its start and this step), read nowhere else, its address never taken.
        let qw = writes(slice(body, lo, hi), &q);
        let decl = re_m(&format!(r"^[ \t]*(?:{IDENT}\s+)+\**\s*{}\s*;[ \t]*\n", esc(&q)));
        let declared = decl.find_all(slice(source, lo, hi));
        if qw.len() != 2
            || mentions(slice(body, lo, hi), &q).len() != 2 + declared.len()
            || address_taken(slice(body, lo, hi), &q)
        {
            continue;
        }
        let init_w = (qw[0].0 + lo, qw[0].1 + lo);
        if init_w.0 >= ds {
            continue;
        }
        let Some((init, base)) = plain_assignment(clean, init_w, &q) else { continue };
        let base_name: Text = if let Some(b) = re(&format!(r"^({IDENT})$")).match_at(&base, 0) {
            group(&base, &b, 1).to_vec()
        } else if let Some(b) = re(&format!(r"^(?&)({IDENT})\[0\]$")).match_at(&base, 0) {
            group(&base, &b, 1).to_vec()
        } else {
            continue;
        };
        if base_name == q || !writes(slice(body, init.1, hi), &base_name).is_empty() {
            continue;
        }
        // The deref's statement and the counter step after it, in the same block, with straight-line code between.
        let Some(open) = enclosing(clean, lo, ds) else { continue };
        let Some(shut) = close(clean, open, '{', '}') else { continue };
        let stmt_end = match clean[de..shut].iter().position(|c| *c == ';') {
            Some(p) => de + p + 1,
            None => continue,
        };
        if !straight(slice(clean, statement_start(clean, ds), ds)) || !straight(slice(clean, de, stmt_end)) {
            continue;
        }
        let step = re(&format!(r"(?:\+\+\s*({IDENT})|(?<![\w.>])({IDENT})\s*(?:\+\+|\+=\s*1))\s*;"));
        let mut found = None;
        let mut at = stmt_end;
        while let Some(s) = step.search(slice(clean, 0, shut - 1), at) {
            let n = if s[2].is_some() { group(clean, &s, 1) } else { group(clean, &s, 2) };
            let (ss, se) = span(&s, 0);
            if !straight(slice(clean, stmt_end, ss)) {
                break;
            }
            if n != &q[..] && slice(clean, statement_start(clean, ss), ss).iter().all(|c| c.is_whitespace()) {
                found = Some((n.to_vec(), (ss, se)));
                break;
            }
            at = se;
        }
        let Some((n, (ns, ne))) = found else { continue };
        if n == base_name || address_taken(slice(body, lo, hi), &n) {
            continue;
        }
        // The counter's start: `n = 0;` beside the cursor's start, straight-line code between them.
        let nw: Vec<(usize, usize)> = writes(slice(body, lo, hi), &n).iter().map(|(a, b)| (a + lo, b + lo)).collect();
        let Some(zero_w) = nw.iter().rev().find(|w| w.0 < init.0).copied().or_else(|| nw.iter().find(|w| w.0 > init.1 && w.0 < ds).copied()) else {
            continue;
        };
        let Some((zero, value)) = plain_assignment(clean, zero_w, &n) else { continue };
        if value != ['0'] {
            continue;
        }
        let (first, last) = if zero.0 < init.0 { (zero, init) } else { (init, zero) };
        if !straight(slice(clean, first.1, last.0)) {
            continue;
        }
        if nw.iter().any(|w| w.0 > last.1 && w.0 != ns && !(w.0 >= first.0 && w.0 < last.1)) || !nw.iter().any(|w| w.0 >= ns && w.0 < ne) {
            continue;
        }
        if nw.iter().any(|w| w.0 > zero.1 && w.0 < last.1) {
            continue;
        }
        // Remove the cursor's start and its declaration.
        let mut common: Vec<Edit> = vec![];
        let (a, b) = line(source, init.0, init.1);
        common.push((a, b, vec![]));
        for dm in &declared {
            common.push((lo + dm[0].unwrap(), lo + dm[1].unwrap(), vec![]));
        }
        let (bn, nn) = (txt(&base_name), txt(&n));
        // `BASE[n]`, the counter step left where it is.
        let mut indexed = common.clone();
        indexed.push((ds, de, cs(&format!("{bn}[{nn}]"))));
        // `BASE[n++]` when nothing reads the counter between the deref and its step.
        let mut post = common.clone();
        let between = slice(clean, de, ns);
        if mentions(between, &n).is_empty() {
            post.push((ds, de, cs(&format!("{bn}[{nn}++]"))));
            let (a, b) = line(source, ns, ne);
            post.push((a, b, vec![]));
        } else {
            post.clear();
        }
        for edits in [indexed, post] {
            if edits.is_empty() {
                continue;
            }
            let text = edit(source, &edits);
            if text != source && !out.iter().any(|(_, t)| t == &text) {
                out.push((cs(FAMILY), text));
            }
        }
        if out.len() >= MAX_CHILDREN {
            break;
        }
    }
    out.truncate(MAX_CHILDREN);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "postinc_cursor_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct Effect { int pad; void *frames; } Effect;
extern char D_8005A3E8[];
void playSfx(int);
void waitFrames(int);
void f(Effect **list, unsigned short count) {
    Effect *objs[16];
    Effect **cursor;
    unsigned int launched;
    unsigned short sinceLast;
    unsigned short frame;

    sinceLast = 4;
    frame = 0;
    launched = 0;
    cursor = objs;
    do {
        if (sinceLast == 4 && launched < count) {
            playSfx(0x13);
            (*cursor++)->frames = D_8005A3E8;
            launched++;
            sinceLast = 0;
        }
        waitFrames(1);
        sinceLast++;
        frame++;
    } while (frame < count * 4 + 0x1A);
}
";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| txt(&t)).collect()
    }

    #[test]
    fn indexes_the_array_by_the_counter() {
        let got = children(SRC);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[0].contains("(objs[launched])->frames = D_8005A3E8;\n            launched++;"), "{}", got[0]);
        assert!(!got[0].contains("cursor"), "{}", got[0]);
        assert!(got[1].contains("(objs[launched++])->frames = D_8005A3E8;\n            sinceLast = 0;"), "{}", got[1]);
        assert!(!got[1].contains("cursor"), "{}", got[1]);
    }

    #[test]
    fn leaves_a_counter_written_elsewhere() {
        let src = SRC.replace("        waitFrames(1);\n", "        waitFrames(1);\n        launched += 2;\n");
        assert!(children(&src).is_empty());
    }

    #[test]
    fn leaves_a_cursor_read_after_the_loop() {
        let src = SRC.replace("    } while (frame < count * 4 + 0x1A);\n", "    } while (frame < count * 4 + 0x1A);\n    playSfx((int) cursor);\n");
        assert!(children(&src).is_empty());
    }

    #[test]
    fn leaves_a_counter_that_does_not_start_at_zero() {
        let src = SRC.replace("    launched = 0;\n", "    launched = 1;\n");
        assert!(children(&src).is_empty());
    }

    #[test]
    fn leaves_a_counter_whose_address_is_taken() {
        let src = SRC.replace("        waitFrames(1);\n", "        waitFrames((int) &launched);\n");
        assert!(children(&src).is_empty());
    }

    #[test]
    fn leaves_a_step_in_another_block() {
        let src = SRC.replace("            launched++;\n            sinceLast = 0;\n        }\n", "            sinceLast = 0;\n        }\n        launched++;\n");
        assert!(children(&src).is_empty());
    }
}
