//! Rust-only repair: a `void` function whose body ends in one `if (A && B) { BODY }`, written as the guard clauses
//! the source had, `if (!A) { return; } if (!B) { return; } BODY`, alone and together with the search scaffolding
//! that imitated them (a `volatile` parameter, `* volatile *` read casts, a block-local copy of the parameter).
//!
//! IDO 5.3 `-O1` (no uopt) keeps every variable in its stack home, and ugen remembers which register holds a value it
//! loaded until a store, a call or a label (hypothesis from the output, IDO has no source). A conditional branch's
//! fall-through keeps that memory, so `if (A && B)` reads B with A's loads reused, while `if (c) return;` leaves a
//! label after its jump (the branch is turned into one `beq` to the epilogue later), so the next guard reloads the
//! parameter and the field. A search that only had the `&&` form reproduced the target's reloads with a `volatile`
//! parameter, and then needed a non-volatile block-local copy (`void *p = arg0;`) where the target does keep a
//! loaded field across an `if`, which costs a store the target lacks.
//!
//! Case: a 132-instruction N64 handler (IDO 5.3 `-O1 -mips1 -G 0`): saved best 100 (one extra `sw` of the copy).
//! The guard split alone 100, with the `volatile` dropped 100, the copy inlined alone 470, the copy inlined with the
//! split 470, all three together 0. Families:
//! * `ido_guard_return_split`: the guard clauses alone; with each guard as `!(...)` when a term is no single
//!   comparison `negate` inverts;
//! * `ido_guard_return_split_plain`: the guard clauses, `volatile` dropped from the parameters and from
//!   `(T * volatile *)` casts in the body, and each block-local copy of a parameter (`T *p = argN;` opening a block,
//!   neither assigned in it) replaced by the parameter; offered as one child, since each part alone is worse.
//!
//! Case 2: a 69-instruction N64 text-glyph drawer (IDO 5.3 `-O1 -mips1 -G 0`): `if (c >= 0x20 && c < 0x60) { c =
//! (s8) c - 0x20; call(...); }` with `u8 c` a parameter, saved best 200 (`lb` where the target reloads with `lbu`).
//! The search's `(s8)` cast imitated the target's reload after the test; the source had one guard, `if (c < 0x20 ||
//! c >= 0x60) { return; }`, whose label makes ugen reload `c` unsigned. The cast dropped alone 685 (no reload at
//! all), the one guard alone 200, two guards with the cast dropped 505 (they reload between the tests too), the one
//! guard with the cast dropped 0. Families:
//! * `ido_guard_return_single`: the conjunction's terms negated and joined into one guard, `if (!A || !B) {
//!   return; }`;
//! * `ido_guard_return_single_recast`: that guard with every same-width sign cast of a self-assignment dropped
//!   (`c = (s8) c - K;` for a `u8 c` is `c = c - K;`: the bits the narrow store keeps are the same), as one child.

use super::csource::strip;
use super::integer_repair_support::view;
use super::pattern_repairs::{negate, re, whole_group};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_guard_return_split",
    families: &[
        "ido_guard_return_split",
        "ido_guard_return_split_plain",
        "ido_guard_return_single",
        "ido_guard_return_single_recast",
    ],
    needs: &["source", "name"],
    order: 88,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_guard_return_split";
const FAMILY_PLAIN: &str = "ido_guard_return_split_plain";
const FAMILY_SINGLE: &str = "ido_guard_return_single";
const FAMILY_RECAST: &str = "ido_guard_return_single_recast";

pub(super) type Text = Vec<char>;

pub(super) fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Every match of `pattern` in `t` replaced by `repl`.
fn sub_all(pattern: &crate::pyre::Regex, t: &[char], repl: &[char]) -> Text {
    let (mut out, mut pos) = (vec![], 0);
    for m in pattern.find_all(t) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&t[pos..a]);
        out.extend_from_slice(repl);
        pos = b;
    }
    out.extend_from_slice(&t[pos..]);
    out
}

pub(super) fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn prev_non_ws(t: &[char], at: usize) -> Option<usize> {
    (0..at).rev().find(|&i| !t[i].is_whitespace())
}

/// The position of the bracket that opens the one closing at `close_at`, scanning backwards.
fn open_of(t: &[char], close_at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in (0..=close_at).rev() {
        if t[i] == right {
            depth += 1;
        } else if t[i] == left {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The position just past the bracket that closes the one at `open_at`.
fn close_of(t: &[char], open_at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open_at) {
        if c == left {
            depth += 1;
        } else if c == right {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// The function's parameter list `(start, end)` (inside the parentheses) and whether it returns `void`.
fn signature(clean: &[char], opening: usize) -> Option<(usize, usize, bool)> {
    let close = prev_non_ws(clean, opening)?;
    if clean[close] != ')' {
        return None;
    }
    let open = open_of(clean, close, '(', ')')?;
    let name_end = prev_non_ws(clean, open)? + 1;
    let mut name_start = name_end;
    while name_start > 0 && is_ident(clean[name_start - 1]) {
        name_start -= 1;
    }
    let line_start = clean[..name_start].iter().rposition(|&c| c == ';' || c == '}' || c == '\n').map_or(0, |i| i + 1);
    let head = st(&clean[line_start..name_start]);
    let head = head.trim_end();
    let void = !head.contains('*')
        && head.strip_suffix("void").is_some_and(|rest| rest.is_empty() || rest.ends_with(char::is_whitespace));
    Some((open + 1, close, void))
}

/// Split `cond` at its top-level `&&`.
pub(super) fn conjuncts(cond: &[char]) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    let mut i = 0;
    while i < cond.len() {
        match cond[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '&' if depth == 0 && i + 1 < cond.len() && cond[i + 1] == '&' => {
                out.push((start, i));
                start = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push((start, cond.len()));
    out
}

pub(super) fn negated(term: &[char], plain_only: bool) -> Text {
    let term = strip(term);
    if !term.is_empty() && term.iter().all(|&c| is_ident(c)) {
        let mut out = vec!['!'];
        out.extend_from_slice(term);
        return out;
    }
    if !plain_only {
        let mut inner = term;
        while whole_group(inner) {
            inner = strip(&inner[1..inner.len() - 1]);
        }
        if let Some(n) = negate(inner) {
            if !n.is_empty() {
                return n;
            }
        }
    }
    if whole_group(term) {
        let mut out = vec!['!'];
        out.extend_from_slice(term);
        return out;
    }
    let mut out = cs("!(");
    out.extend_from_slice(term);
    out.push(')');
    out
}

/// A first statement that declares a local (`u8 *p = ...;`, `s32 i;`): the block must stay a block.
fn starts_with_declaration(body: &[char]) -> bool {
    // the words (identifiers and `*`) that open the first statement, and the character after them
    let mut idents = 0;
    let mut i = 0;
    while i < body.len() {
        let c = body[i];
        if c.is_whitespace() || c == '*' {
            i += 1;
        } else if is_ident(c) && !c.is_ascii_digit() {
            while i < body.len() && is_ident(body[i]) {
                i += 1;
            }
            idents += 1;
        } else {
            return idents >= 2 && matches!(c, '=' | ';' | ',' | '[');
        }
    }
    false
}

/// Where the function's last statement, `if (COND) { BODY }`, sits in a `void` function: the positions of `if`, the
/// condition's parentheses, the block's braces, and the indentation of the `if`'s line. Shared with
/// `ido_guard_prefix_return`, which splits only a leading part of the condition off.
pub(super) struct LastIf {
    pub if_at: usize,
    pub paren_open: usize,
    pub paren_close: usize,
    pub block_open: usize,
    pub if_close: usize,
    pub indent: Text,
    pub clean: Text,
}

pub(super) fn last_if(source: &[char], name: &[char]) -> Option<LastIf> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (_, _, void) = signature(clean, part.opening)?;
    if !void {
        return None;
    }
    let body_close = prev_non_ws(clean, part.end.min(clean.len()))?;
    if clean[body_close] != '}' || body_close <= part.opening {
        return None;
    }
    let if_close = prev_non_ws(clean, body_close)?;
    if if_close <= part.opening || clean[if_close] != '}' {
        return None;
    }
    let block_open = open_of(clean, if_close, '{', '}')?;
    if block_open <= part.opening {
        return None;
    }
    let paren_close = prev_non_ws(clean, block_open)?;
    if clean[paren_close] != ')' {
        return None;
    }
    let paren_open = open_of(clean, paren_close, '(', ')')?;
    let kw_end = prev_non_ws(clean, paren_open)? + 1;
    if kw_end < 2 || st(&clean[kw_end - 2..kw_end]) != "if" || (kw_end > 2 && is_ident(clean[kw_end - 3])) {
        return None;
    }
    let if_at = kw_end - 2;
    let before = prev_non_ws(clean, if_at)?;
    if !matches!(clean[before], ';' | '{' | '}') || before < part.opening {
        return None;
    }
    let line_start = source[..if_at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent: Text = source[line_start..if_at].to_vec();
    if indent.iter().any(|c| !c.is_whitespace()) {
        return None;
    }
    Some(LastIf { if_at, paren_open, paren_close, block_open, if_close, indent, clean: clean.clone() })
}

/// The `if`'s block after `out` (which ends where the `if` was), one level shallower, then the rest of the source.
pub(super) fn append_unwrapped_block(source: &[char], at: &LastIf, mut out: Text) -> Text {
    let (clean, indent) = (&at.clean, &at.indent);
    let (block_open, if_close) = (at.block_open, at.if_close);
    let inner = &source[block_open + 1..if_close];
    if starts_with_declaration(&clean[block_open + 1..if_close]) {
        out.extend_from_slice(indent);
        out.extend_from_slice(&source[block_open..if_close + 1]);
    } else {
        // the block's lines, one level shallower
        let text = st(inner);
        let text = text.strip_prefix('\n').unwrap_or(&text).to_string();
        let deeper = format!("{}    ", st(indent));
        let tab = format!("{}\t", st(indent));
        let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        if lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        for line in &lines {
            let line = if let Some(rest) = line.strip_prefix(&deeper) {
                format!("{}{}", st(indent), rest)
            } else if let Some(rest) = line.strip_prefix(&tab) {
                format!("{}{}", st(indent), rest)
            } else {
                line.clone()
            };
            out.extend(line.chars());
            out.push('\n');
        }
        // drop the indent the closing brace's line had: the function's own `}` follows
        while out.len() >= 2 && out[out.len() - 1] == '\n' && out[out.len() - 2] == '\n' {
            out.pop();
        }
        out.pop();
    }
    out.extend_from_slice(&source[if_close + 1..]);
    out
}

/// The one-guard form of the function's last statement, `if (A && B) { BODY }`: `if (!A || !B) { return; } BODY`.
/// `negate_terms` as in `split`.
fn single_guard(source: &[char], name: &[char], negate_terms: bool) -> Option<Text> {
    let at = last_if(source, name)?;
    let (clean, indent) = (&at.clean, &at.indent);
    let cond = &source[at.paren_open + 1..at.paren_close];
    let clean_cond = &clean[at.paren_open + 1..at.paren_close];
    if clean_cond.contains(&'?') || st(clean_cond).contains("||") && conjuncts(clean_cond).len() == 1 {
        return None;
    }
    let terms = conjuncts(clean_cond);
    if terms.len() < 2 {
        return None;
    }
    let mut joined: Text = vec![];
    for (k, &(a, b)) in terms.iter().enumerate() {
        if strip(&clean_cond[a..b]).is_empty() {
            return None;
        }
        let n = negated(&cond[a..b], !negate_terms);
        if k > 0 {
            joined.extend(cs(" || "));
        }
        // a negated `a || b` comes back as `a' && b'`: keep it one operand of the `||`
        if st(&n).contains("&&") && !whole_group(&n) {
            joined.push('(');
            joined.extend(n);
            joined.push(')');
        } else {
            joined.extend(n);
        }
    }
    let mut out: Text = source[..at.if_at].to_vec();
    out.extend(cs("if ("));
    out.extend(joined);
    out.extend(cs(") {\n"));
    out.extend_from_slice(indent);
    out.extend(cs("    return;\n"));
    out.extend_from_slice(indent);
    out.extend(cs("}\n"));
    let out = append_unwrapped_block(source, &at, out);
    (out != source).then_some(out)
}

/// The guard-clause form of the function's last statement, `if (A && B) { BODY }`. `negate_terms`: comparisons
/// inverted (`a != b`), otherwise each guard is `!(...)`.
fn split(source: &[char], name: &[char], negate_terms: bool) -> Option<Text> {
    let at = last_if(source, name)?;
    let (clean, indent) = (&at.clean, &at.indent);
    let cond = &source[at.paren_open + 1..at.paren_close];
    let clean_cond = &clean[at.paren_open + 1..at.paren_close];
    if clean_cond.contains(&'?') || st(clean_cond).contains("||") && conjuncts(clean_cond).len() == 1 {
        return None;
    }
    let terms = conjuncts(clean_cond);
    let mut guards: Text = vec![];
    for (k, &(a, b)) in terms.iter().enumerate() {
        if strip(&clean_cond[a..b]).is_empty() {
            return None;
        }
        if k > 0 {
            guards.extend_from_slice(indent);
        }
        guards.extend(cs("if ("));
        guards.extend(negated(&cond[a..b], !negate_terms));
        guards.extend(cs(") {\n"));
        guards.extend_from_slice(indent);
        guards.extend(cs("    return;\n"));
        guards.extend_from_slice(indent);
        guards.extend(cs("}\n"));
    }
    let mut out: Text = source[..at.if_at].to_vec();
    out.extend(guards);
    let out = append_unwrapped_block(source, &at, out);
    (out != source).then_some(out)
}

/// The parameters' names and their types without `volatile`, and the source with `volatile` dropped from the
/// parameter list (`void * volatile arg0` -> `void *arg0`).
fn parameters(source: &[char], name: &[char]) -> Option<(Vec<(String, String)>, Text)> {
    let part = view(source, name)?;
    let (start, end, _) = signature(&part.clean, part.opening)?;
    let list = st(&source[start..end]);
    let mut params = vec![];
    let mut rewritten = vec![];
    for p in list.split(',') {
        let plain = sub_all(&re(r"\s*\*\s*volatile\s+"), &cs(p), &cs(" *"));
        let plain = st(&plain);
        let plain = plain.replace("volatile ", "");
        let words: String = plain.trim().to_string();
        if let Some(at) = words.rfind(|c: char| !is_ident(c)) {
            let pname = words[at + 1..].to_string();
            let ptype: String = words[..at + 1].chars().filter(|c| !c.is_whitespace()).collect();
            if !pname.is_empty() && pname != "void" {
                params.push((pname, ptype));
            }
        }
        let lead: String = p.chars().take_while(|c| c.is_whitespace()).collect();
        let fixed = if p.contains("volatile") {
            format!("{lead}{}", plain.trim().replace("* ", "*").replace(" *", " *"))
        } else {
            p.to_string()
        };
        rewritten.push(fixed);
    }
    let new_list = rewritten.join(",");
    let mut out = source[..start].to_vec();
    out.extend(new_list.chars());
    out.extend_from_slice(&source[end..]);
    Some((params, out))
}

/// Each block that opens with a copy of a parameter (`T *p = argN;`, the same type), neither assigned in the
/// block, written with the parameter itself.
fn inline_parameter_copies(source: &[char], name: &[char], params: &[(String, String)]) -> Option<Text> {
    let mut text = source.to_vec();
    let mut changed = false;
    for _ in 0..8 {
        let part = view(&text, name)?;
        let clean = part.clean.clone();
        let decl = re(r"\{\s*(?:register\s+)?([A-Za-z_][\w\s*]*?)\b([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;");
        let mut done = false;
        let mut at = part.opening + 1;
        while let Some(m) = decl.search(&clean[..part.end], at) {
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            at = ms + 1;
            let ty: String = clean[m[2].unwrap()..m[3].unwrap()].iter().filter(|c| !c.is_whitespace()).collect();
            let ty = ty.replace("volatile", "");
            let alias = st(&clean[m[4].unwrap()..m[5].unwrap()]);
            let param = st(&clean[m[6].unwrap()..m[7].unwrap()]);
            let Some((_, ptype)) = params.iter().find(|(n, _)| *n == param) else { continue };
            if ty != *ptype || ty.is_empty() || alias == param {
                continue;
            }
            let Some(block_end) = close_of(&clean, ms, '{', '}') else { continue };
            let inside = st(&clean[me..block_end]);
            let assigned = |v: &str| {
                re(&format!(r"(?:\b{v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{v}\b|--\s*{v}\b|\b{v}\s*(?:\+\+|--)|(?&)\s*\(*\s*{v}\b)"))
                    .search(&cs(&inside), 0)
                    .is_some()
            };
            if assigned(&alias) || assigned(&param) {
                continue;
            }
            // the declaration goes, with the rest of its line when nothing else is on it
            let decl_start = m[2].unwrap();
            let decl_start = (ms + 1..decl_start).find(|&i| !clean[i].is_whitespace()).unwrap_or(decl_start);
            let mut cut_end = me;
            let rest_blank = clean[me..].iter().take_while(|&&c| c != '\n').all(|c| c.is_whitespace());
            let line_start = clean[..decl_start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let lead_blank = clean[line_start..decl_start].iter().all(|c| c.is_whitespace()) && line_start > ms;
            let cut_start = if rest_blank && lead_blank {
                cut_end = me + clean[me..].iter().position(|&c| c == '\n').map_or(clean.len() - me, |i| i + 1);
                line_start
            } else {
                decl_start
            };
            let word = re(&format!(r"\b{alias}\b"));
            let mut out = text[..cut_start].to_vec();
            let tail = &text[cut_end..block_end];
            let tail_clean = &clean[cut_end..block_end];
            let mut pos = 0;
            for w in word.find_all(tail_clean) {
                let (a, b) = (w[0].unwrap(), w[1].unwrap());
                out.extend_from_slice(&tail[pos..a]);
                out.extend(param.chars());
                pos = b;
            }
            out.extend_from_slice(&tail[pos..]);
            out.extend_from_slice(&text[block_end..]);
            text = out;
            changed = true;
            done = true;
            break;
        }
        if !done {
            break;
        }
    }
    changed.then_some(text)
}

/// `(T * volatile *)` casts in the function's body read through a plain pointer type.
fn plain_casts(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = &source[part.opening..part.end];
    let cast = re(r"\*\s*volatile\s*\*\s*\)");
    let replaced = sub_all(&cast, body, &cs("**)"));
    if replaced == body {
        return None;
    }
    let mut out = source[..part.opening].to_vec();
    out.extend(replaced);
    out.extend_from_slice(&source[part.end..]);
    Some(out)
}

/// The declared integer type of `var` in the function (a parameter or a local), as one of the fixed-width names.
fn declared_int(clean: &[char], part_opening: usize, part_end: usize, var: &str) -> Option<String> {
    let head_start = clean[..part_opening].iter().rposition(|&c| c == ';' || c == '}').map_or(0, |i| i + 1);
    let scope = &clean[head_start..part_end.min(clean.len())];
    let decl = re(&format!(r"\b(?:register\s+)?(s8|u8|s16|u16|s32|u32)\s+{var}\b"));
    let m = decl.search(scope, 0)?;
    Some(st(&scope[m[2].unwrap()..m[3].unwrap()]))
}

fn width(t: &str) -> usize {
    t.trim_start_matches(['s', 'u']).parse().unwrap_or(0)
}

/// Every self-assignment `x = (T) x OP E;` whose cast `T` has `x`'s width and the other sign, written without the
/// cast. With `OP` one of `+ - * & | ^ <<` and nothing in `E` that compares, divides or shifts right, the bits the
/// store keeps are the same, so the cast only changed how the compiler loads `x` (`lb` for `lbu`).
fn drop_self_sign_casts(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let assign = re(r"\b([A-Za-z_]\w*)\s*=\s*\(\s*(s8|u8|s16|u16|s32|u32)\s*\)\s*([A-Za-z_]\w*)\s*(<<|[-+*&|^])([^;]*);");
    let mut cuts: Vec<(usize, usize)> = vec![];
    let mut at = part.opening;
    while let Some(m) = assign.search(&clean[..part.end.min(clean.len())], at) {
        at = m[1].unwrap();
        let var = st(&clean[m[2].unwrap()..m[3].unwrap()]);
        let cast = st(&clean[m[4].unwrap()..m[5].unwrap()]);
        let read = st(&clean[m[6].unwrap()..m[7].unwrap()]);
        let rest = st(&clean[m[10].unwrap()..m[11].unwrap()]);
        if var != read || rest.contains(['<', '>', '=', '!', '?', '/', '%']) || rest.contains("&&") || rest.contains("||") {
            continue;
        }
        let Some(ty) = declared_int(clean, part.opening, part.end, &var) else { continue };
        if width(&ty) != width(&cast) || ty == cast {
            continue;
        }
        // the cast's span: from its `(` to the read of `x`
        let open = (m[3].unwrap()..m[4].unwrap()).rev().find(|&i| clean[i] == '(')?;
        cuts.push((open, m[6].unwrap()));
    }
    if cuts.is_empty() {
        return None;
    }
    let mut out = vec![];
    let mut pos = 0;
    for (a, b) in cuts {
        out.extend_from_slice(&source[pos..a]);
        pos = b;
    }
    out.extend_from_slice(&source[pos..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |family: &str, cand: Text| {
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(family), cand));
        }
    };
    if view(source, name).is_none() {
        return out;
    }
    for negate_terms in [true, false] {
        let Some(single) = single_guard(source, name, negate_terms) else { continue };
        push(FAMILY_SINGLE, single.clone());
        if let Some(recast) = drop_self_sign_casts(&single, name) {
            push(FAMILY_RECAST, recast);
        }
    }
    for negate_terms in [true, false] {
        let Some(guarded) = split(source, name, negate_terms) else { continue };
        push(FAMILY, guarded.clone());
        let Some((params, plain)) = parameters(&guarded, name) else { continue };
        let plain = plain_casts(&plain, name).unwrap_or(plain);
        let plain = inline_parameter_copies(&plain, name, &params).unwrap_or(plain);
        push(FAMILY_PLAIN, plain);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_guard_return_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = concat!(
        "extern u8 D_800D2D80[];\n",
        "extern u32 D_800D2D98;\n",
        "extern s16 D_800D2E1C;\n",
        "s32 func_8007A078(void *, s32);\n",
        "\n",
        "void f(void * volatile arg0) {\n",
        "    s32 i;\n",
        "\n",
        "    if ((*((u32 **)((u8 *)arg0 + 8)) != &D_800D2D98) &&\n",
        "        (((*(u8 * volatile *)((u8 *)arg0 + 8))[0xB] & 0x10) == 0x10)) {\n",
        "        D_800D2E1C = 0;\n",
        "        {\n",
        "            void *nvarg0 = arg0;\n",
        "            if (*((u32 **)((u8 *)nvarg0 + 8)) == (u32 *)&D_800D2D80) {\n",
        "                (*(u8 **)((u8 *)nvarg0 + 8))[0xB] = 0xE;\n",
        "            }\n",
        "        }\n",
        "        func_8007A078(*((u8 **)((u8 *)arg0 + 8)), 0);\n",
        "        ((u8 *)arg0)[0x61] = 0;\n",
        "    }\n",
        "}\n",
    );


    fn children(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, c)| (st(&f), st(&c))).collect()
    }

    #[test]
    fn splits_the_conjunction_into_guard_returns() {
        let res = children(BEFORE);
        let (_, guarded) = res.iter().find(|(f, _)| f == FAMILY).expect("guard child");
        assert!(guarded.contains("    if (*((u32 **)((u8 *)arg0 + 8)) == &D_800D2D98) {\n        return;\n    }\n"), "{guarded}");
        assert!(guarded.contains("        return;\n    }\n    D_800D2E1C = 0;\n"), "{guarded}");
        assert!(guarded.contains("void f(void * volatile arg0)"));
        assert!(guarded.ends_with("    ((u8 *)arg0)[0x61] = 0;\n}\n"), "{guarded}");
    }

    #[test]
    fn plain_child_drops_volatile_and_the_parameter_copy_together() {
        let res = children(BEFORE);
        let plain: Vec<&String> = res.iter().filter(|(f, _)| f == FAMILY_PLAIN).map(|(_, c)| c).collect();
        assert!(!plain.is_empty());
        let p = plain[0];
        assert!(p.contains("void f(void *arg0) {"), "{p}");
        assert!(!p.contains("volatile"), "{p}");
        assert!(!p.contains("nvarg0"), "{p}");
        assert!(p.contains("    {\n        if (*((u32 **)((u8 *)arg0 + 8)) == (u32 *)&D_800D2D80) {\n            (*(u8 **)((u8 *)arg0 + 8))[0xB] = 0xE;"), "{p}");
        assert!(p.contains("    if (*((u32 **)((u8 *)arg0 + 8)) == &D_800D2D98) {\n        return;\n    }\n"), "{p}");
    }

    #[test]
    fn single_test_and_non_void_and_else() {
        let one = "void f(u8 *p) {\n    if (p[0] == 3) {\n        p[1] = 0;\n    }\n}\n";
        let res = children(one);
        assert!(res.iter().any(|(_, c)| c == "void f(u8 *p) {\n    if (p[0] != 3) {\n        return;\n    }\n    p[1] = 0;\n}\n"), "{res:?}");
        assert!(children("s32 f(u8 *p) {\n    if (p[0] == 3) {\n        p[1] = 0;\n    }\n}\n").is_empty());
        assert!(children("void f(u8 *p) {\n    if (p[0] == 3) {\n        p[1] = 0;\n    } else {\n        p[1] = 1;\n    }\n}\n").is_empty());
        assert!(children("void f(u8 *p) {\n    if (p[0] == 3) {\n        p[1] = 0;\n    }\n    p[2] = 1;\n}\n").is_empty());
    }

    #[test]
    fn keeps_a_block_that_declares() {
        let src = "void f(u8 *p) {\n    if (p && p[0]) {\n        u8 v = p[1];\n        p[2] = v;\n    }\n}\n";
        let res = children(src);
        assert!(res.iter().any(|(_, c)| c.contains("    if (!p) {\n        return;\n    }\n    if (!(p[0])) {\n        return;\n    }\n    {\n        u8 v = p[1];")), "{res:?}");
    }

    #[test]
    fn parameter_copy_distinguishes_address_of_from_and() {
        let params = [("a".to_owned(), "u32".to_owned())];
        let plain = cs("void f(u32 a) { { u32 q = a; observe(mask & q, flag && q); } }");
        let result = inline_parameter_copies(&plain, &cs("f"), &params).unwrap();
        assert!(st(&result).contains("observe(mask & a, flag && a)"));

        let addressed = cs("void f(u32 a) { { u32 q = a; observe(&(q)); } }");
        assert!(inline_parameter_copies(&addressed, &cs("f"), &params).is_none());
    }

    const GLYPH: &str = concat!(
        "void f(u8 *arg0, u8 arg1, s32 arg2) {\n",
        "    if (arg1 >= 0x61 && arg1 < 0x7B) {\n",
        "        arg1 = arg1 - 0x20;\n",
        "    }\n",
        "    if (arg1 >= 0x20 && arg1 < 0x60) {\n",
        "        arg1 = (s8)arg1 - 0x20;\n",
        "        g(arg2, *(s32 *)arg0, D_800D2CF0[arg1]);\n",
        "    }\n",
        "}\n",
    );

    #[test]
    fn one_guard_with_the_sign_cast_dropped() {
        let res = children(GLYPH);
        let single = res.iter().find(|(f, _)| f == FAMILY_SINGLE).map(|(_, c)| c.clone()).expect("single guard");
        assert!(single.contains("    if (arg1 < 0x20 || arg1 >= 0x60) {\n        return;\n    }\n    arg1 = (s8)arg1 - 0x20;\n"), "{single}");
        let recast = res.iter().find(|(f, _)| f == FAMILY_RECAST).map(|(_, c)| c.clone()).expect("recast child");
        assert!(recast.contains("    if (arg1 < 0x20 || arg1 >= 0x60) {\n        return;\n    }\n    arg1 = arg1 - 0x20;\n    g(arg2"), "{recast}");
        // the first `if` is not the last statement: untouched
        assert!(recast.contains("    if (arg1 >= 0x61 && arg1 < 0x7B) {\n        arg1 = arg1 - 0x20;\n    }\n"), "{recast}");
    }

    #[test]
    fn sign_cast_kept_when_it_changes_the_value() {
        // a right shift, a compare, a cast of another width or another variable: all kept
        for body in [
            "arg1 = (s8)arg1 >> 1;",
            "arg1 = (s8)arg1 - 1 > 0;",
            "arg1 = (s16)arg1 - 1;",
            "arg1 = (s8)arg2 - 1;",
            "arg1 = (u8)arg1 - 1;",
        ] {
            let src = format!("void f(u8 arg1, u8 arg2) {{\n    {body}\n}}\n");
            assert!(drop_self_sign_casts(&cs(&src), &cs("f")).is_none(), "{body}");
        }
        let src = "void f(s16 x) {\n    x = (u16)x + 4;\n}\n";
        assert_eq!(st(&drop_self_sign_casts(&cs(src), &cs("f")).unwrap()), "void f(s16 x) {\n    x = x + 4;\n}\n");
    }

    #[test]
    fn single_guard_needs_two_terms() {
        let one = "void f(u8 *p) {\n    if (p[0] == 3) {\n        p[1] = 0;\n    }\n}\n";
        assert!(children(one).iter().all(|(f, _)| f != FAMILY_SINGLE && f != FAMILY_RECAST));
    }

    #[test]
    fn copy_assigned_in_its_block_stays() {
        let src = "void f(void * volatile a) {\n    if (a != 0 && *(u8 *)a) {\n        {\n            void *q = a;\n            q = 0;\n            *(u8 *)a = 1;\n        }\n    }\n}\n";
        let res = children(src);
        let plain = res.iter().find(|(f, _)| f == FAMILY_PLAIN).map(|(_, c)| c.clone()).unwrap();
        assert!(plain.contains("void *q = a;"), "{plain}");
        assert!(plain.contains("void f(void *a)"), "{plain}");
    }
}
