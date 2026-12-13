//! A float expression stored into a narrow integer field, converted through an `s32` first: as a cast in place, and as
//! one `s32` local per store set at the head of its block.
//!
//! ```text
//! v->x = ps * 150.0;            s32 conv0, conv1;
//! v->y = pc * 140.0;      ->    if (..) {
//!                                   conv0 = ps * 150.0;
//!                                   conv1 = pc * 140.0;
//!                                   ...
//!                                   v->x = conv0;
//!                                   v->y = conv1;
//! ```
//!
//! GCC 2.x has no float-to-halfword conversion: `(s16) d` is `fix:SI` into a new pseudo and a `subreg:HI` move, and
//! combine folds the two into one insn that sets `(subreg:SI (reg:HI))`. The first scheduler boosts an insn that makes
//! a register live (`birthing_insn_p` in sched.c, the `7f000001` priority) only when its destination is a plain REG set
//! once, so the folded conversion is never boosted: every `trunc.w.d` of a block bunches up after the multiplications,
//! each in its own register, and the long-lived results crowd the call-saved float registers out of the globals that
//! need them. Converted through an `s32` (a cast or a local set once), the conversion sets a REG, sched1 puts each
//! `trunc.w.d`/`mfc1` right before its store, and local-alloc hands them all `$v0`. An N64 game's ring-of-quads
//! builder (SN GCC 2.7.2, `-G0 -mips3 -O2`, twelve `sh` of `f32 * double literal` products into six vertices) went
//! from 15606 to 2370 with the casts alone.
//!
//! Setting the locals at the block's head is the second child: loop.c moves a loop's invariant constants to the
//! preheader in the order it meets them, so conversions written before the stores put the double literals (hoisted
//! into call-saved registers) ahead of the stores' integer constants, which is the preheader order the target had;
//! with the casts in place the literals interleaved with the field constants (270), with the locals it matched (0).
//!
//! Only stores whose field is declared with a narrow integer type in every structure the source or header defines it
//! in (or a `*(s16 *)`-style cast store) are rewritten, and only when the stored expression reads nothing but float
//! locals and parameters and number literals; a local is hoisted only when nothing between the block's head and its
//! store writes or takes the address of a variable it reads.

use super::csource::{blank, find};
use super::cs;
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_store_int_locals",
    families: &["float_store_int_cast", "float_store_int_locals"],
    needs: &["source", "name", "header"],
    order: 170,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const NARROW: &[&str] = &[
    "s16", "u16", "s8", "u8", "short", "char", "unsigned short", "signed short", "unsigned char", "signed char",
    "short int", "unsigned short int", "signed short int",
];
const FLOATS: &[&str] = &["f32", "f64", "float", "double"];

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn text_of(t: &[char]) -> String {
    t.iter().collect()
}

fn word_at(t: &[char], at: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    at + w.len() <= t.len()
        && t[at..at + w.len()] == w[..]
        && (at == 0 || !is_ident(t[at - 1]))
        && (at + w.len() == t.len() || !is_ident(t[at + w.len()]))
}

/// Identifiers (with their start offsets) in `t`, skipping the digits and suffixes of number literals.
fn idents(t: &[char]) -> Vec<(usize, Text)> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i].is_ascii_digit() || (t[i] == '.' && i + 1 < t.len() && t[i + 1].is_ascii_digit()) {
            while i < t.len() && (is_ident(t[i]) || t[i] == '.') {
                i += 1;
            }
            continue;
        }
        if is_ident(t[i]) {
            let a = i;
            while i < t.len() && is_ident(t[i]) {
                i += 1;
            }
            out.push((a, t[a..i].to_vec()));
            continue;
        }
        i += 1;
    }
    out
}

/// `' '.join(type.split())`.
fn norm(t: &[char]) -> String {
    text_of(t).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn narrow(ty: &str) -> bool {
    NARROW.contains(&ty)
}

/// Member names declared inside `{ ... }` bodies of structures/unions in `c`, each with whether every declaration of
/// that name has a narrow integer type (a name declared narrow in one structure and wide in another is not narrow).
fn member_types(c: &[char]) -> Vec<(Text, bool)> {
    let mut out: Vec<(Text, bool)> = vec![];
    let mut i = 0;
    while i < c.len() {
        if word_at(c, i, "struct") || word_at(c, i, "union") {
            let Some(open) = (i..c.len()).find(|&j| matches!(c[j], '{' | ';' | ')' | '(' | '=')) else { break };
            if c[open] != '{' {
                i += 1;
                continue;
            }
            let mut depth = 0i64;
            let mut close = None;
            for (j, &ch) in c.iter().enumerate().skip(open) {
                if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(j);
                        break;
                    }
                }
            }
            let Some(close) = close else { break };
            // Only the top level of the body; nested structures are visited by the outer loop on their own.
            let mut start = open + 1;
            let mut depth = 0i64;
            for j in open + 1..close {
                match c[j] {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            start = j + 1;
                        }
                    }
                    ';' if depth == 0 => {
                        member_decl(&c[start..j], &mut out);
                        start = j + 1;
                    }
                    _ => {}
                }
            }
            i = open + 1;
            continue;
        }
        i += 1;
    }
    out
}

/// One member declaration `type a, b[3], *c : 4` added to `out`.
fn member_decl(decl: &[char], out: &mut Vec<(Text, bool)>) {
    let parts: Vec<&[char]> = decl.split(|&ch| ch == ',').collect();
    let first = parts[0];
    let words = idents(first);
    if words.len() < 2 {
        return;
    }
    let (last_at, _) = words[words.len() - 1];
    let ty = norm(&first[..last_at]);
    let base: String = ty.replace('*', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut names = vec![(first[last_at..].to_vec(), ty.contains('*'))];
    for p in &parts[1..] {
        names.push((p.to_vec(), false));
    }
    for (decl_part, star) in names {
        let ids = idents(&decl_part);
        let Some((at, nm)) = ids.first() else { continue };
        let pointer = star || decl_part[..*at].contains(&'*');
        let array = decl_part.contains(&'[');
        let is_narrow = narrow(&base) && !pointer && !array;
        match out.iter_mut().find(|(n, _)| *n == *nm) {
            Some(entry) => entry.1 &= is_narrow,
            None => out.push((nm.clone(), is_narrow)),
        }
    }
}

/// Names the function declares (or takes) as plain `f32`/`f64`/`float`/`double` values, not pointers or arrays.
fn float_names(c: &[char], start: usize, end: usize) -> Vec<Text> {
    let mut out = vec![];
    let mut i = start;
    while i < end {
        let Some(kw) = FLOATS.iter().find(|k| word_at(c, i, k)) else {
            i += 1;
            continue;
        };
        let mut j = i + kw.len();
        // A declarator list runs to `;` (a declaration) or `,`/`)` (a parameter).
        loop {
            while j < end && c[j].is_whitespace() {
                j += 1;
            }
            if j >= end || !is_ident(c[j]) {
                break;
            }
            let a = j;
            while j < end && is_ident(c[j]) {
                j += 1;
            }
            let nm = c[a..j].to_vec();
            while j < end && c[j].is_whitespace() {
                j += 1;
            }
            if j < end && matches!(c[j], ',' | ';' | ')' | '=') {
                out.push(nm);
            }
            // Skip an initializer to the next `,` at this level, or stop.
            let mut depth = 0i64;
            while j < end {
                match c[j] {
                    '(' => depth += 1,
                    ')' if depth == 0 => break,
                    ')' => depth -= 1,
                    ';' if depth == 0 => break,
                    ',' if depth == 0 => break,
                    _ => {}
                }
                j += 1;
            }
            if j < end && c[j] == ',' && !is_param_list(c, i) {
                j += 1;
                continue;
            }
            break;
        }
        i = j.max(i + 1);
    }
    out
}

/// Whether the keyword at `at` sits in a parameter list (its `,` starts another parameter, not another declarator).
fn is_param_list(c: &[char], at: usize) -> bool {
    let mut depth = 0i64;
    for j in (0..at).rev() {
        match c[j] {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            }
            ';' | '{' | '}' => return false,
            _ => {}
        }
    }
    false
}

/// The destination is a narrow integer: a `*(s16 *)...` store, or a member every structure declares narrow.
fn narrow_lvalue(lhs: &[char], members: &[(Text, bool)]) -> bool {
    let l = norm(lhs);
    if l.contains('=') || l.contains('(') && !l.starts_with("*(") {
        return false;
    }
    if let Some(rest) = l.strip_prefix("*(") {
        let Some(close) = rest.find(')') else { return false };
        let ty = rest[..close].trim();
        let Some(base) = ty.strip_suffix('*') else { return false };
        return narrow(base.trim()) && !rest[close + 1..].contains('[');
    }
    let chars: Vec<char> = l.chars().collect();
    let mut e = chars.len();
    if e == 0 || !is_ident(chars[e - 1]) {
        return false;
    }
    let mut a = e;
    while a > 0 && is_ident(chars[a - 1]) {
        a -= 1;
    }
    let member = chars[a..e].to_vec();
    e = a;
    let accessor = (e >= 2 && chars[e - 2] == '-' && chars[e - 1] == '>') || (e >= 1 && chars[e - 1] == '.');
    accessor && members.iter().any(|(n, ok)| *n == member && *ok)
}

/// The stored value reads only the function's float names and number literals, with at least one float name, and
/// uses only arithmetic.
fn float_expression(rhs: &[char], floats: &[Text]) -> bool {
    if rhs.iter().any(|&ch| !(is_ident(ch) || ch.is_whitespace() || "+-*/().".contains(ch))) {
        return false;
    }
    let ids = idents(rhs);
    !ids.is_empty() && ids.iter().all(|(_, n)| floats.contains(n))
}

/// Whether `[from, to)` writes `name` or takes its address.
fn written(c: &[char], from: usize, to: usize, name: &[char]) -> bool {
    let mut i = from;
    let n = name.len();
    while i + n <= to {
        if c[i..i + n] == *name && (i == 0 || !is_ident(c[i - 1])) && (i + n >= c.len() || !is_ident(c[i + n])) {
            let before = (from..i).rev().find(|&k| !c[k].is_whitespace());
            // A member of the same name (`v->s = 0` beside a local `s`) is another object.
            if let Some(b) = before {
                if c[b] == '.' || (c[b] == '>' && b > 0 && c[b - 1] == '-') {
                    i += n;
                    continue;
                }
            }
            if let Some(b) = before {
                if c[b] == '&' && (b == 0 || c[b - 1] != '&') {
                    return true;
                }
                if (c[b] == '+' || c[b] == '-') && b > 0 && c[b - 1] == c[b] {
                    return true;
                }
            }
            let mut k = i + n;
            while k < to && c[k].is_whitespace() {
                k += 1;
            }
            if k < to {
                let next = c.get(k + 1).copied().unwrap_or(' ');
                if c[k] == '=' && next != '=' {
                    return true;
                }
                if "+-*/%&|^".contains(c[k]) && next == '=' {
                    return true;
                }
                if (c[k] == '+' || c[k] == '-') && next == c[k] {
                    return true;
                }
                if (c[k] == '<' || c[k] == '>') && next == c[k] && c.get(k + 2) == Some(&'=') {
                    return true;
                }
            }
            i += n;
            continue;
        }
        i += 1;
    }
    false
}

struct Store {
    /// The statement's first character, the value's span, and the `{` of the innermost block holding it.
    stmt: usize,
    rhs: (usize, usize),
    block: usize,
}

fn stores(c: &[char], body_open: usize, body_close: usize, members: &[(Text, bool)], floats: &[Text]) -> Vec<Store> {
    let mut out = vec![];
    let mut blocks = vec![body_open];
    let mut stmt = body_open + 1;
    let mut paren = 0i64;
    let mut i = body_open + 1;
    while i < body_close {
        match c[i] {
            '(' => paren += 1,
            ')' => paren -= 1,
            '{' if paren == 0 => {
                blocks.push(i);
                stmt = i + 1;
            }
            '}' if paren == 0 => {
                blocks.pop();
                stmt = i + 1;
            }
            ';' if paren == 0 => {
                let s = &c[stmt..i];
                // The plain `=` at the top level of the statement.
                let mut depth = 0i64;
                let mut eq = None;
                for (k, &ch) in s.iter().enumerate() {
                    match ch {
                        '(' | '[' => depth += 1,
                        ')' | ']' => depth -= 1,
                        '=' if depth == 0 => {
                            let prev = if k > 0 { s[k - 1] } else { ' ' };
                            let next = s.get(k + 1).copied().unwrap_or(' ');
                            if next != '=' && !"=!<>+-*/%&|^".contains(prev) {
                                eq = Some(k);
                            }
                            break;
                        }
                        _ => {}
                    }
                }
                if let Some(k) = eq {
                    let lhs = &s[..k];
                    let rhs = &s[k + 1..];
                    let first = stmt + (0..s.len()).find(|&q| !s[q].is_whitespace()).unwrap_or(0);
                    let lead = lhs.iter().position(|ch| !ch.is_whitespace()).unwrap_or(0);
                    let control = ["if", "else", "while", "for", "do", "return", "case", "default"]
                        .iter()
                        .any(|w| word_at(lhs, lead, w));
                    if !control && narrow_lvalue(lhs, members) && float_expression(rhs, floats) {
                        let ra = stmt + k + 1 + rhs.iter().position(|ch| !ch.is_whitespace()).unwrap_or(0);
                        let rb = stmt + k + 1 + rhs.iter().rposition(|ch| !ch.is_whitespace()).map_or(0, |q| q + 1);
                        out.push(Store { stmt: first, rhs: (ra, rb), block: *blocks.last().unwrap() });
                    }
                }
                stmt = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// A local name the function does not use yet: `conv`, `conv_1`, ...
fn fresh(c: &[char], base: &str, taken: &mut Vec<String>) -> String {
    let mut k = 0;
    loop {
        let nm = if k == 0 { base.to_string() } else { format!("{base}_{k}") };
        let used = idents(c).iter().any(|(_, n)| text_of(n) == nm);
        if !used && !taken.contains(&nm) {
            taken.push(nm.clone());
            return nm;
        }
        k += 1;
    }
}

fn indent_at(source: &[char], at: usize) -> Text {
    let line = (0..at).rev().find(|&k| source[k] == '\n').map_or(0, |k| k + 1);
    source[line..at].iter().take_while(|ch| **ch == ' ' || **ch == '\t').copied().collect()
}

/// `variants(source, name, header)`: the cast child, then the block-head locals child.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let c = blank(source);
    let Some(open) = (start..end.min(c.len())).find(|&k| c[k] == '{') else { return vec![] };
    let Some(close) = (open..end.min(c.len())).rev().find(|&k| c[k] == '}') else { return vec![] };
    let mut members = member_types(&blank(header));
    for (nm, ok) in member_types(&c) {
        match members.iter_mut().find(|(n, _)| *n == nm) {
            Some(entry) => entry.1 &= ok,
            None => members.push((nm, ok)),
        }
    }
    let floats = float_names(&c, start, close);
    if floats.is_empty() {
        return vec![];
    }
    let found = stores(&c, open, close, &members, &floats);
    if found.is_empty() {
        return vec![];
    }
    let mut out = vec![];

    // Child 1: `(s32)(value)` at every store.
    let mut text = source.to_vec();
    for st in found.iter().rev() {
        let (a, b) = st.rhs;
        let mut new = cs("(s32)(");
        new.extend_from_slice(&source[a..b]);
        new.push(')');
        text.splice(a..b, new);
    }
    out.push((cs("float_store_int_cast"), text));

    // Child 2: one `s32` local per store, set at the head of the store's block in statement order.
    let mut taken = vec![];
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut heads: Vec<(usize, Text)> = vec![];
    let mut names = vec![];
    for st in &found {
        let (a, b) = st.rhs;
        let reads = idents(&c[a..b]);
        if reads.iter().any(|(_, n)| written(&c, st.block + 1, st.stmt, n)) {
            continue;
        }
        let nm = fresh(&c, "conv", &mut taken);
        edits.push((a, b, cs(&nm)));
        let mut line = cs("\n");
        line.extend(indent_at(source, st.stmt));
        line.extend(cs(&nm));
        line.extend(cs(" = "));
        line.extend_from_slice(&source[a..b]);
        line.push(';');
        match heads.iter_mut().find(|(blk, _)| *blk == st.block) {
            Some(entry) => entry.1.extend(line),
            None => heads.push((st.block, line)),
        }
        names.push(nm);
    }
    if !names.is_empty() {
        for (blk, lines) in heads {
            edits.push((blk + 1, blk + 1, lines));
        }
        let mut decl = cs("\n");
        let first = (open + 1..close).find(|&k| !c[k].is_whitespace()).unwrap_or(open + 1);
        let ind = indent_at(source, first);
        decl.extend(if ind.is_empty() { cs("    ") } else { ind });
        decl.extend(cs("s32 "));
        decl.extend(cs(&names.join(", ")));
        decl.push(';');
        edits.push((open + 1, open + 1, decl));
        edits.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.cmp(&x.1)));
        let mut text = source.to_vec();
        for (a, b, r) in edits {
            text.splice(a..b, r);
        }
        out.push((cs("float_store_int_locals"), text));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "float_store_int_locals.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef struct { s16 x; s16 y; s16 z; u16 flag; s32 wide; f32 fx; } Vtx;\nextern Vtx *gCursor;\n";

    fn run(src: &str, header: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"), &cs(header))
            .into_iter()
            .map(|(f, t)| (f.iter().collect(), t.iter().collect()))
            .collect()
    }

    #[test]
    fn halfword_float_stores_get_a_cast_and_block_head_locals() {
        let src = "void f(f32 a) {\n    f32 s, c;\n    s = sinf(a);\n    c = cosf(a);\n    if (a != 0.0) {\n        g();\n        gCursor->x = s * 150.0;\n        gCursor->y = c * 140.0;\n        *(s16 *)gCursor = s * 80.0;\n        gCursor++;\n    }\n}\n";
        let out = run(src, HEADER);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, "float_store_int_cast");
        assert!(out[0].1.contains("gCursor->x = (s32)(s * 150.0);\n        gCursor->y = (s32)(c * 140.0);\n        *(s16 *)gCursor = (s32)(s * 80.0);"));
        assert_eq!(out[1].0, "float_store_int_locals");
        assert!(out[1].1.contains("void f(f32 a) {\n    s32 conv, conv_1, conv_2;\n    f32 s, c;"));
        assert!(out[1].1.contains("if (a != 0.0) {\n        conv = s * 150.0;\n        conv_1 = c * 140.0;\n        conv_2 = s * 80.0;\n        g();\n        gCursor->x = conv;\n        gCursor->y = conv_1;\n        *(s16 *)gCursor = conv_2;"));
    }

    #[test]
    fn wide_float_and_ambiguous_fields_are_left_alone() {
        // `wide` is s32 and `fx` a float: converting through s32 changes nothing or truncates a float store.
        let src = "void f(f32 s) {\n    gCursor->wide = s * 2.0;\n    gCursor->fx = s * 2.0;\n}\n";
        assert!(run(src, HEADER).is_empty());
        // `x` declared narrow in one structure and wide in another: the destination's type is unknown.
        let header = "typedef struct { s16 x; } A;\ntypedef struct { f32 x; } B;\n";
        let src = "void f(f32 s, A *p) {\n    p->x = s * 2.0;\n}\n";
        assert!(run(src, header).is_empty());
    }

    #[test]
    fn values_reading_globals_calls_or_casts_are_skipped() {
        let src = "extern f32 G;\nvoid f(f32 s) {\n    gCursor->x = G * 2.0;\n    gCursor->y = sqrtf(s);\n    gCursor->z = (s32)(s * 2.0);\n}\n";
        assert!(run(src, HEADER).is_empty());
    }

    #[test]
    fn a_value_written_before_its_store_is_not_hoisted() {
        let src = "void f(f32 s, f32 c) {\n    if (s != 0.0f) {\n        s = s + 1.0f;\n        gCursor->x = s * 2.0;\n        gCursor->y = c * 2.0;\n    }\n}\n";
        let out = run(src, HEADER);
        assert_eq!(out.len(), 2);
        assert!(out[0].1.contains("gCursor->x = (s32)(s * 2.0);"));
        assert!(out[1].1.contains("{\n        conv = c * 2.0;\n        s = s + 1.0f;\n        gCursor->x = s * 2.0;\n        gCursor->y = conv;"));
        assert!(out[1].1.contains("void f(f32 s, f32 c) {\n    s32 conv;\n"));
    }

    #[test]
    fn a_member_named_like_a_float_local_is_not_a_write() {
        // The ring builder's vertices have an `s` texture coordinate and the function a sine `s`.
        let header = "typedef struct { s16 x; s16 s; } V;\nextern V *gCursor;\n";
        let src = "void f(f32 s) {\n    if (s != 0.0) {\n        gCursor->s = 0;\n        gCursor->x = s * 80.0;\n    }\n}\n";
        let out = run(src, header);
        assert_eq!(out.len(), 2);
        assert!(out[1].1.contains("{\n        conv = s * 80.0;\n        gCursor->s = 0;\n        gCursor->x = conv;"));
    }

    #[test]
    fn dispatch_answers_variants() {
        let src = "void f(f32 s) {\n    gCursor->x = s * 2.0;\n}\n";
        let reply = dispatch("float_store_int_locals.variants", &[src, "f", HEADER]);
        assert!(reply.is_some());
        assert!(dispatch("other.variants", &[src, "f"]).is_none());
    }
}
