//! Rust-only repairs: three source shapes that change which invariants GCC 2.7.2's loop.c moves out of a large loop,
//! and their combination.
//!
//! loop.c (`move_movables`) moves an invariant only while `threshold * savings * lifetime >= insn_count`, where the
//! threshold starts at `(loop_has_call ? 1 : 2) * (1 + n_non_fixed_regs)` and drops by 3 for every register already
//! moved, in the order the movables appear in the loop. In a 1,069-instruction N64 draw-list walker (SN GCC 2.7.2
//! build 0001, `-G0 -mips3 -O2`) the game builds its two link-lane addresses (`list + 0x800`, `list + 0x802`) in
//! `$v0` right before each store, never hoisted; every spelling that kept those addresses as constants of their own
//! let loop.c hoist the first lane into a saved register (and spill something else), because only four registers
//! had been moved before it. The match needed, together:
//!
//! - `constant_address_local_inline`: a pointer local that only ever holds a constant address (`FList *list =
//!   &gList;`, `u16 *lane = &list->link[0];`) read through the address itself (`gList.head[id]`,
//!   `(&gList.link[0])[n]`). The locals made the lanes plain registers set before the `if`, the game's lanes are
//!   constants cse rebuilds from the list base at each store.
//! - `loop_top_pointer_init`: a pointer to a stack object set once before the loop (`FMtx *scratch = &spD8;`), set
//!   instead as the first statement of the loop body (declared at the top of the function): a movable loop.c moves
//!   back out first, lowering the threshold for the movables after it.
//! - `loop_body_table_base_local`: a global table indexed in a call argument inside the loop (`&gTable[k]`) read
//!   through a block-local pointer set to the table at that statement (`{ FMtx *tbl = gTable; f(&tbl[k]); }`): a
//!   user variable whose lifetime makes it worth moving, one more register moved before the lanes.
//!
//! Each step alone made that function worse (5460 -> 6771 with the lanes inlined); the three together took it from
//! 5460 to 722, so `loop_hoist_lever_chain` offers them as one child. Hypothesis, from loop.c's source and its
//! `-dL` dump (moved/"not desirable" lines): the extra moved registers lower the threshold below the lanes' product.
//!
//! Every child is the same program: an inlined local only ever held the address it is replaced by (never assigned
//! again, never address-taken), a pointer set at the top of the loop is read only inside the loop and gets the same
//! constant address, and a block-local table pointer holds the table's address.
use super::integer_repair_support::{edit, view};
use super::csource::blank;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_hoist_threshold_shapes",
    families: &["constant_address_local_inline", "loop_top_pointer_init", "loop_body_table_base_local", "loop_hoist_lever_chain"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const INLINE: &str = "constant_address_local_inline";
const LOOP_TOP: &str = "loop_top_pointer_init";
const TABLE: &str = "loop_body_table_base_local";
const CHAIN: &str = "loop_hoist_lever_chain";
const LIMIT: usize = 8;

type Text = Vec<char>;

const KEYWORDS: &[&str] = &[
    "return", "goto", "case", "default", "else", "do", "if", "while", "for", "switch", "sizeof", "break", "continue",
    "typedef",
];
const QUALIFIERS: &[&str] = &["const", "volatile", "static", "extern", "register", "unsigned", "signed", "struct", "union", "enum"];

fn w(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn skip_ws(t: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn skip_ws_back(t: &[char], mut i: usize, lo: usize) -> usize {
    // returns the index just past the previous non-space character
    while i > lo && t[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

/// The identifier starting at `i` (empty when none).
fn ident_at(t: &[char], i: usize, hi: usize) -> (usize, String) {
    if i >= hi || !(t[i].is_ascii_alphabetic() || t[i] == '_') {
        return (i, String::new());
    }
    let mut j = i;
    while j < hi && w(t[j]) {
        j += 1;
    }
    (j, st(&t[i..j]))
}

/// Whole-word occurrences of `name` in `[lo, hi)`.
fn occurrences(t: &[char], lo: usize, hi: usize, name: &str) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = lo;
    while i + n.len() <= hi {
        if t[i..i + n.len()] == n[..] && (i == 0 || !w(t[i - 1])) && (i + n.len() >= t.len() || !w(t[i + n.len()])) {
            out.push(i);
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the occurrence at `i` is a member name (`x.name`, `p->name`).
fn member(t: &[char], i: usize, lo: usize) -> bool {
    let p = skip_ws_back(t, i, lo);
    p > lo && (t[p - 1] == '.' || (t[p - 1] == '>' && p >= 2 && t[p - 2] == '-'))
}

/// The matching close of the bracket at `open`.
fn close_of(t: &[char], open: usize, hi: usize) -> Option<usize> {
    let (o, c) = match t[open] {
        '(' => ('(', ')'),
        '[' => ('[', ']'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for k in open..hi {
        if t[k] == o {
            depth += 1;
        } else if t[k] == c {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The matching open of the bracket at `close`.
fn open_of(t: &[char], close: usize, lo: usize) -> Option<usize> {
    let (o, c) = match t[close] {
        ')' => ('(', ')'),
        ']' => ('[', ']'),
        '}' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    let mut k = close + 1;
    while k > lo {
        k -= 1;
        if t[k] == c {
            depth += 1;
        } else if t[k] == o {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The start of the statement holding `p`: just past the previous `;`, `{` or `}` outside parentheses, spaces skipped.
fn stmt_start(t: &[char], p: usize, lo: usize) -> usize {
    let mut depth = 0i32;
    let mut k = p;
    while k > lo {
        let c = t[k - 1];
        match c {
            ')' | ']' => depth += 1,
            '(' | '[' => {
                if depth == 0 {
                    break;
                }
                depth -= 1
            }
            ';' | '{' | '}' if depth == 0 => break,
            _ => {}
        }
        k -= 1;
    }
    // a macro continuation backslash is not part of the statement
    let mut s = k;
    loop {
        s = skip_ws(t, s, p);
        if s < p && t[s] == '\\' {
            s += 1;
            continue;
        }
        break;
    }
    s
}

/// The start of the whole statement holding `p`, through any call or condition parentheses it sits in.
fn full_stmt_start(t: &[char], p: usize, lo: usize) -> usize {
    let mut depth = 0i32;
    let mut k = p;
    while k > lo {
        match t[k - 1] {
            ')' | ']' => depth += 1,
            '(' | '[' => depth -= 1,
            ';' | '{' | '}' if depth <= 0 => break,
            _ => {}
        }
        k -= 1;
    }
    skip_ws(t, k, p)
}

/// The `;` ending the statement holding `p`, outside parentheses.
fn stmt_end(t: &[char], p: usize, hi: usize) -> Option<usize> {
    let mut depth = 0i32;
    for k in p..hi {
        match t[k] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' if depth <= 0 => return None,
            ';' if depth <= 0 => return Some(k),
            _ => {}
        }
    }
    None
}

/// A declaration `[qualifiers] TYPE [*...] NAME` starting at `s`: (pointer depth, name, position just after the name).
fn declaration_at(t: &[char], s: usize, hi: usize) -> Option<(usize, String, usize, usize)> {
    let mut i = s;
    loop {
        let (j, word) = ident_at(t, i, hi);
        if word.is_empty() {
            return None;
        }
        if QUALIFIERS.contains(&word.as_str()) {
            i = skip_ws(t, j, hi);
            continue;
        }
        if KEYWORDS.contains(&word.as_str()) {
            return None;
        }
        // the type word, then stars and the name
        let mut k = j;
        let mut stars = 0;
        let mut gap = false;
        loop {
            if k < hi && t[k].is_whitespace() {
                gap = true;
                k += 1;
            } else if k < hi && t[k] == '*' {
                stars += 1;
                gap = true;
                k += 1;
            } else {
                break;
            }
        }
        let (e, name) = ident_at(t, k, hi);
        if !gap || name.is_empty() || KEYWORDS.contains(&name.as_str()) || QUALIFIERS.contains(&name.as_str()) {
            return None;
        }
        let after = skip_ws(t, e, hi);
        if after < hi && matches!(t[after], '=' | ';' | '[' | ',' | ')') && !(t[after] == '=' && t.get(after + 1) == Some(&'=')) {
            return Some((stars, name, k, e));
        }
        return None;
    }
}

/// Every name declared in `[lo, hi)` (locals, parameters, macro locals).
fn declared(t: &[char], lo: usize, hi: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut i = lo;
    while i < hi {
        let starts = i == lo || matches!(t[i - 1], ';' | '{' | '}' | '(' | ',' | '\\') || t[i - 1].is_whitespace() && {
            let p = skip_ws_back(t, i, lo);
            p == lo || matches!(t[p - 1], ';' | '{' | '}' | '(' | ',' | '\\')
        };
        if starts && (t[i].is_ascii_alphabetic() || t[i] == '_') && (i == lo || !w(t[i - 1])) {
            if let Some((_, name, _, _)) = declaration_at(t, i, hi) {
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
        i += 1;
    }
    out
}

/// The `#define` bodies the function's body names: `(start, end)` spans of the macro text after its name.
fn macro_regions(clean: &[char], body: (usize, usize)) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = 0;
    while i < clean.len() {
        let line_start = i == 0 || clean[i - 1] == '\n';
        if line_start {
            let s = skip_ws(clean, i, clean.len());
            let d: Vec<char> = "#define".chars().collect();
            if clean.len() >= s + d.len() && clean[s..s + d.len()] == d[..] {
                let n0 = skip_ws(clean, s + d.len(), clean.len());
                let (n1, name) = ident_at(clean, n0, clean.len());
                // the define's end: the first newline not escaped by a backslash
                let mut e = n1;
                while e < clean.len() {
                    if clean[e] == '\n' {
                        let p = skip_ws_back(clean, e, n1);
                        let q = {
                            let mut q = e;
                            while q > n1 && (clean[q - 1] == ' ' || clean[q - 1] == '\t') {
                                q -= 1;
                            }
                            q
                        };
                        let _ = p;
                        if q > n1 && clean[q - 1] == '\\' {
                            e += 1;
                            continue;
                        }
                        break;
                    }
                    e += 1;
                }
                if !name.is_empty() && !occurrences(clean, body.0, body.1, &name).is_empty() {
                    out.push((n1, e));
                }
                i = e;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Whether the read at `i` of a `len`-long name is only a read (no assignment, increment or address).
fn plain_read(t: &[char], i: usize, len: usize, lo: usize, hi: usize) -> bool {
    let a = skip_ws(t, i + len, hi);
    if a < hi && t[a] == '=' && t.get(a + 1) != Some(&'=') {
        return false;
    }
    if a + 1 < hi && ((t[a] == '+' && t[a + 1] == '+') || (t[a] == '-' && t[a + 1] == '-')) {
        return false;
    }
    if a + 1 < hi && "+-*/%&|^".contains(t[a]) && t[a + 1] == '=' {
        return false;
    }
    if a + 2 < hi && ((t[a] == '<' && t[a + 1] == '<') || (t[a] == '>' && t[a + 1] == '>')) && t[a + 2] == '=' {
        return false;
    }
    let b = skip_ws_back(t, i, lo);
    // `&p` takes the local's address; `&p->f`, `&p[k]` and `&p.f` take an object's, which reads `p`
    let postfix = a < hi && (t[a] == '[' || t[a] == '.' || (t[a] == '-' && t.get(a + 1) == Some(&'>')));
    if b > lo && t[b - 1] == '&' && !(b >= lo + 2 && t[b - 2] == '&') && !postfix {
        return false;
    }
    if b >= lo + 2 && ((t[b - 1] == '+' && t[b - 2] == '+') || (t[b - 1] == '-' && t[b - 2] == '-')) {
        return false;
    }
    true
}

/// A constant address `&GLOBAL(.member|[number])*` in `t[a..e]`, or `None`.
fn constant_address(t: &[char], a: usize, e: usize, locals: &[String]) -> Option<String> {
    let a = skip_ws(t, a, e);
    if a >= e || t[a] != '&' {
        return None;
    }
    let mut i = skip_ws(t, a + 1, e);
    let (j, base) = ident_at(t, i, e);
    if base.is_empty() || locals.contains(&base) || KEYWORDS.contains(&base.as_str()) {
        return None;
    }
    i = j;
    loop {
        let k = skip_ws(t, i, e);
        if k >= e {
            break;
        }
        if t[k] == '.' {
            let (j, m) = ident_at(t, skip_ws(t, k + 1, e), e);
            if m.is_empty() {
                return None;
            }
            i = j;
        } else if t[k] == '[' {
            let c = close_of(t, k, e)?;
            let inner = st(&t[k + 1..c]);
            let inner = inner.trim();
            let number = !inner.is_empty()
                && (inner.chars().all(|ch| ch.is_ascii_digit())
                    || (inner.starts_with("0x") || inner.starts_with("0X")) && inner.len() > 2 && inner[2..].chars().all(|ch| ch.is_ascii_hexdigit()));
            if !number {
                return None;
            }
            i = c + 1;
        } else {
            return None;
        }
    }
    let text: String = st(&t[a + 1..e]).split_whitespace().collect::<Vec<_>>().join(" ");
    Some(text)
}

/// The line span `[start, end)` (end past the newline) when `[s, e)` is alone on its line (a trailing macro
/// backslash allowed); otherwise `[s, e)`.
fn removal_span(t: &[char], s: usize, e: usize) -> (usize, usize) {
    let mut ls = s;
    while ls > 0 && t[ls - 1] != '\n' {
        ls -= 1;
    }
    let mut le = e;
    while le < t.len() && t[le] != '\n' {
        le += 1;
    }
    let before = st(&t[ls..s]);
    let after = st(&t[e..le]);
    let after = after.trim();
    if before.trim().is_empty() && (after.is_empty() || after == "\\") {
        (ls, (le + 1).min(t.len()))
    } else {
        (s, e)
    }
}

/// One inlining step for every constant-address pointer local: `[(name, new_source)]`.
fn inline_steps(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let body = (part.opening, part.end.min(clean.len()));
    let mut regions = vec![body];
    regions.extend(macro_regions(&clean, body));
    // the parameters count as declared names
    let open = clean[..body.0].iter().rposition(|&c| c == '(').unwrap_or(body.0);
    let mut locals = declared(&clean, open + 1, body.0);
    for &(lo, hi) in &regions {
        for n in declared(&clean, lo, hi) {
            if !locals.contains(&n) {
                locals.push(n);
            }
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for local in locals.clone() {
        // its declarations: all `T *local = &CONST;` with the same address, and no other
        let mut decls: Vec<(usize, usize, usize)> = vec![]; // (stmt start, name position, semicolon)
        let mut address: Option<String> = None;
        let mut ok = true;
        let mut uses: Vec<usize> = vec![];
        for &(lo, hi) in &regions {
            for p in occurrences(&clean, lo, hi, &local) {
                if member(&clean, p, lo) {
                    continue;
                }
                let s = stmt_start(&clean, p, lo);
                if let Some((stars, n, at, _)) = declaration_at(&clean, s, hi) {
                    if n == local && at == p {
                        let Some(semi) = stmt_end(&clean, p, hi) else {
                            ok = false;
                            break;
                        };
                        let eq = skip_ws(&clean, p + local.len(), semi);
                        if stars != 1 || eq >= semi || clean[eq] != '=' {
                            ok = false;
                            break;
                        }
                        let Some(a) = constant_address(&clean, eq + 1, semi, &locals) else {
                            ok = false;
                            break;
                        };
                        if address.as_ref().map_or(false, |x| *x != a) {
                            ok = false;
                            break;
                        }
                        address = Some(a);
                        decls.push((s, p, semi));
                        continue;
                    }
                }
                if !plain_read(&clean, p, local.len(), lo, hi) {
                    ok = false;
                    break;
                }
                uses.push(p);
            }
            if !ok {
                break;
            }
        }
        let Some(address) = address else { continue };
        if !ok || decls.is_empty() || uses.is_empty() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for &(s, _, semi) in &decls {
            let (a, b) = removal_span(source, s, semi + 1);
            edits.push((a, b, vec![]));
        }
        for &p in &uses {
            let a = skip_ws(&clean, p + local.len(), clean.len());
            if a + 1 < clean.len() && clean[a] == '-' && clean[a + 1] == '>' {
                edits.push((p, a + 2, cs(&format!("{address}."))));
            } else {
                edits.push((p, p + local.len(), cs(&format!("(&{address})"))));
            }
        }
        edits.sort();
        if edits.windows(2).any(|x| x[0].1 > x[1].0) {
            continue;
        }
        let candidate = edit(source, &edits);
        if candidate.as_slice() != source {
            out.push((local, candidate));
        }
    }
    out
}

/// Every constant-address local inlined, step by step, until none is left.
fn inline_all(source: &[char], name: &[char]) -> Option<Text> {
    let mut current = source.to_vec();
    let mut changed = false;
    for _ in 0..12 {
        let steps = inline_steps(&current, name);
        let Some((_, next)) = steps.into_iter().next() else { break };
        current = next;
        changed = true;
    }
    changed.then_some(current)
}

/// The end of the leading declarations of the block opened at `open` (just past the last one's `;`), or `open + 1`.
fn declarations_end(t: &[char], open: usize, hi: usize) -> usize {
    let mut at = open + 1;
    loop {
        let a = skip_ws(t, at, hi);
        if a >= hi || !(t[a].is_ascii_alphabetic() || t[a] == '_') {
            break;
        }
        if declaration_at(t, a, hi).is_none() {
            break;
        }
        let Some(semi) = stmt_end(t, a, hi) else { break };
        at = semi + 1;
    }
    at
}

fn line_indent(t: &[char], pos: usize) -> String {
    let mut ls = pos;
    while ls > 0 && t[ls - 1] != '\n' {
        ls -= 1;
    }
    t[ls..].iter().take_while(|&&c| c == ' ' || c == '\t').collect()
}

/// The loop statement starting at `s`: the span of its body braces.
fn loop_body_at(t: &[char], s: usize, hi: usize) -> Option<(usize, usize)> {
    let (j, word) = ident_at(t, s, hi);
    let open = match word.as_str() {
        "do" => skip_ws(t, j, hi),
        "while" | "for" => {
            let p = skip_ws(t, j, hi);
            if p >= hi || t[p] != '(' {
                return None;
            }
            skip_ws(t, close_of(t, p, hi)? + 1, hi)
        }
        _ => return None,
    };
    if open >= hi || t[open] != '{' {
        return None;
    }
    Some((open, close_of(t, open, hi)?))
}

/// Whether the brace at `open` opens a loop body.
fn opens_loop(t: &[char], open: usize, lo: usize) -> bool {
    let p = skip_ws_back(t, open, lo);
    if p == lo {
        return false;
    }
    if t[p - 1] == ')' {
        let Some(o) = open_of(t, p - 1, lo) else { return false };
        let q = skip_ws_back(t, o, lo);
        let mut r = q;
        while r > lo && w(t[r - 1]) {
            r -= 1;
        }
        let word = st(&t[r..q]);
        return word == "while" || word == "for";
    }
    let mut r = p;
    while r > lo && w(t[r - 1]) {
        r -= 1;
    }
    st(&t[r..p]) == "do"
}

/// Whether `p` lies inside a loop body within `[lo, ..)`.
fn inside_loop(t: &[char], p: usize, lo: usize) -> bool {
    let mut depth = 0i32;
    let mut k = p;
    while k > lo {
        k -= 1;
        match t[k] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    if opens_loop(t, k, lo) {
                        return true;
                    }
                } else {
                    depth -= 1;
                }
            }
            _ => {}
        }
    }
    false
}

/// `T *p = &x;` set before a loop and read only in it, set instead at the top of the loop body.
/// `hoist_declaration`: the declaration moves to the function's leading declarations.
fn loop_top_children(source: &[char], name: &[char]) -> Vec<(bool, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end.min(clean.len()));
    let head_end = declarations_end(clean, lo, hi);
    let mut out = vec![];
    let mut i = lo + 1;
    while i < hi {
        if !(clean[i].is_ascii_alphabetic() || clean[i] == '_') || w(clean[i - 1]) {
            i += 1;
            continue;
        }
        let s = stmt_start(clean, i, lo + 1);
        if s != i {
            i += 1;
            continue;
        }
        let Some((stars, local, at, after)) = declaration_at(clean, s, hi) else {
            i += 1;
            continue;
        };
        let Some(semi) = stmt_end(clean, s, hi) else { break };
        let eq = skip_ws(clean, after, semi);
        if stars != 1 || eq >= semi || clean[eq] != '=' || clean.get(eq + 1) == Some(&'=') {
            i = semi + 1;
            continue;
        }
        // `&name` or `&name.member...`
        let value_start = skip_ws(clean, eq + 1, semi);
        let value = st(&clean[value_start..semi]).trim().to_string();
        let plain = value.starts_with('&')
            && value[1..].trim().split('.').all(|p| !p.is_empty() && p.chars().all(w) && !p.starts_with(|c: char| c.is_ascii_digit()));
        if !plain {
            i = semi + 1;
            continue;
        }
        // the next statements of the block: declarations, then a loop
        let mut k = semi + 1;
        let mut body = None;
        loop {
            let a = skip_ws(clean, k, hi);
            if a >= hi || !(clean[a].is_ascii_alphabetic() || clean[a] == '_') {
                break;
            }
            if let Some(b) = loop_body_at(clean, a, hi) {
                body = Some(b);
                break;
            }
            if declaration_at(clean, a, hi).is_none() {
                break;
            }
            let Some(e) = stmt_end(clean, a, hi) else { break };
            k = e + 1;
        }
        let Some((bo, bc)) = body else {
            i = semi + 1;
            continue;
        };
        // every other mention is a read inside the loop body
        let mentions: Vec<usize> = occurrences(clean, lo, hi, &local).into_iter().filter(|&p| p != at && !member(clean, p, lo)).collect();
        if mentions.is_empty() || mentions.iter().any(|&p| p < bo || p > bc || !plain_read(clean, p, local.len(), lo, hi)) {
            i = semi + 1;
            continue;
        }
        let ty = st(&source[s..at]).trim_end().to_string();
        let decl_text = format!("{ty}{local};");
        let first = skip_ws(clean, bo + 1, bc);
        let indent = line_indent(source, first);
        let d_end = declarations_end(clean, bo, bc);
        let set = if d_end > bo + 1 { format!("\n\n{indent}{local} = {value};") } else { format!("\n{indent}{local} = {value};") };
        // keep the declaration where it is, without its value
        let kept = vec![(s, semi + 1, cs(&decl_text)), (d_end, d_end, cs(&set))];
        out.push((false, edit(source, &kept)));
        // or declare it with the function's own locals
        if s > head_end {
            let fn_indent = line_indent(source, skip_ws(clean, lo + 1, hi));
            let (ra, rb) = removal_span(source, s, semi + 1);
            let moved = vec![(head_end, head_end, cs(&format!("\n{fn_indent}{decl_text}"))), (ra, rb, vec![]), (d_end, d_end, cs(&set))];
            out.push((true, edit(source, &moved)));
        }
        i = semi + 1;
    }
    out
}

/// The element type of `table` from an `extern T table[...]` / `T table[...]` declaration in the file.
fn element_type(clean: &[char], source: &[char], table: &str, before: usize) -> Option<String> {
    for p in occurrences(clean, 0, before, table) {
        let after = skip_ws(clean, p + table.len(), before);
        if after >= before || clean[after] != '[' {
            continue;
        }
        let s = stmt_start(clean, p, 0);
        let Some((stars, n, at, _)) = declaration_at(clean, s, before) else { continue };
        if n != table || at != p {
            continue;
        }
        let mut ty = st(&source[s..p]).trim().to_string();
        for q in ["extern ", "static "] {
            if let Some(r) = ty.strip_prefix(q) {
                ty = r.trim().to_string();
            }
        }
        let _ = stars;
        if ty.is_empty() {
            continue;
        }
        return Some(ty);
    }
    None
}

/// `&TABLE[k]` statements in a loop body, each wrapped in a block that reads the table through a pointer local.
/// `[(table, all_sites, new_source)]`.
fn table_children(source: &[char], name: &[char]) -> Vec<(String, bool, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end.min(clean.len()));
    let open = clean[..lo].iter().rposition(|&c| c == '(').unwrap_or(lo);
    let mut locals = declared(clean, open + 1, lo);
    locals.extend(declared(clean, lo, hi));
    let words_in = |a: usize, b: usize| -> Vec<String> {
        let mut v = vec![];
        let mut i = a;
        while i < b {
            let (j, word) = ident_at(clean, i, b);
            if !word.is_empty() && (i == 0 || !w(clean[i - 1])) {
                v.push(word);
                i = j;
            } else {
                i += 1;
            }
        }
        v
    };
    let body_words = words_in(lo, hi);
    let Some(tbl) = ["tbl", "table", "tbase", "tab"].iter().find(|n| !body_words.iter().any(|x| x == *n)) else { return vec![] };
    // sites: (table, statement line start, statement end)
    let mut sites: Vec<(String, usize, usize)> = vec![];
    let mut i = lo;
    while i < hi {
        if clean[i] != '&' || (i > 0 && clean[i - 1] == '&') || clean.get(i + 1) == Some(&'&') {
            i += 1;
            continue;
        }
        let a = skip_ws(clean, i + 1, hi);
        let (j, table) = ident_at(clean, a, hi);
        let b = skip_ws(clean, j, hi);
        if table.is_empty() || b >= hi || clean[b] != '[' || locals.contains(&table) || KEYWORDS.contains(&table.as_str()) || !inside_loop(clean, i, lo + 1) {
            i += 1;
            continue;
        }
        let s = full_stmt_start(clean, i, lo + 1);
        let (first_end, first) = ident_at(clean, s, hi);
        let _ = first_end;
        let Some(semi) = stmt_end(clean, i, hi) else {
            i += 1;
            continue;
        };
        let mut ls = s;
        while ls > 0 && source[ls - 1] != '\n' {
            ls -= 1;
        }
        let mut le = semi + 1;
        while le < source.len() && source[le] != '\n' {
            le += 1;
        }
        let alone = st(&source[ls..s]).trim().is_empty() && st(&source[semi + 1..le]).trim().is_empty();
        if !alone || KEYWORDS.contains(&first.as_str()) || declaration_at(clean, s, hi).is_some() {
            i = semi + 1;
            continue;
        }
        if !sites.iter().any(|x| x.1 == s) {
            sites.push((table, s, semi));
        }
        i = semi + 1;
    }
    let mut tables: Vec<String> = vec![];
    for (t, _, _) in &sites {
        if !tables.contains(t) {
            tables.push(t.clone());
        }
    }
    let wrap = |chosen: &[&(String, usize, usize)]| -> Text {
        let mut edits = vec![];
        for (table, s, semi) in chosen.iter().map(|x| (&x.0, x.1, x.2)) {
            let indent = line_indent(source, s);
            let ty = element_type(clean, source, table, part.opening).map(|t| format!("{t} *")).unwrap_or_else(|| format!("__typeof__({table}[0]) *"));
            let stmt = st(&source[s..semi + 1]);
            let pattern: Vec<char> = format!("&{table}[").chars().collect();
            let mut replaced = String::new();
            let sc: Vec<char> = stmt.chars().collect();
            let mut k = 0;
            while k < sc.len() {
                if sc[k..].starts_with(&pattern) && (k + pattern.len() <= sc.len()) {
                    replaced.push_str(&format!("&{tbl}["));
                    k += pattern.len();
                } else if sc[k] == '&' && {
                    // `& TABLE[` with spaces
                    let a = skip_ws(&sc, k + 1, sc.len());
                    let (j, word) = ident_at(&sc, a, sc.len());
                    word == *table && skip_ws(&sc, j, sc.len()) < sc.len() && sc[skip_ws(&sc, j, sc.len())] == '['
                } {
                    let a = skip_ws(&sc, k + 1, sc.len());
                    let (j, _) = ident_at(&sc, a, sc.len());
                    replaced.push_str(&format!("&{tbl}"));
                    k = j;
                } else {
                    replaced.push(sc[k]);
                    k += 1;
                }
            }
            let block = format!("{{\n{indent}    {ty}{tbl} = {table};\n{indent}    {replaced}\n{indent}}}");
            edits.push((s, semi + 1, cs(&block)));
        }
        edit(source, &edits)
    };
    let mut out = vec![];
    for table in &tables {
        let own: Vec<&(String, usize, usize)> = sites.iter().filter(|x| x.0 == *table).collect();
        out.push((table.clone(), true, wrap(&own)));
        if own.len() > 1 {
            for one in own.iter().take(2) {
                out.push((table.clone(), false, wrap(&[*one])));
            }
        }
    }
    out
}

/// `variants(source, name)`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |family: &str, text: Text, out: &mut Vec<(Text, Text)>| {
        if text.as_slice() != source && !out.iter().any(|(_, t)| *t == text) && out.len() < LIMIT * 3 {
            out.push((cs(family), text));
        }
    };
    let steps = inline_steps(source, name);
    for (_, text) in steps.iter().take(LIMIT) {
        push(INLINE, text.clone(), &mut out);
    }
    let all = inline_all(source, name);
    if let Some(text) = &all {
        push(INLINE, text.clone(), &mut out);
    }
    let tops = loop_top_children(source, name);
    for (_, text) in tops.iter().take(LIMIT) {
        push(LOOP_TOP, text.clone(), &mut out);
    }
    for (_, _, text) in table_children(source, name).into_iter().take(LIMIT) {
        push(TABLE, text, &mut out);
    }
    // the three together: every constant-address local inlined, the loop-top pointer declared with the function's
    // locals, and each table's sites through a block-local pointer (one child per table)
    let inlined = all.clone().unwrap_or_else(|| source.to_vec());
    let topped = loop_top_children(&inlined, name)
        .into_iter()
        .find(|(hoisted, _)| *hoisted)
        .or_else(|| loop_top_children(&inlined, name).into_iter().next())
        .map(|(_, t)| t);
    let parts_before = all.is_some() as usize + topped.is_some() as usize;
    let base = topped.unwrap_or(inlined);
    if parts_before >= 1 {
        for (_, every, text) in table_children(&base, name) {
            if every {
                push(CHAIN, text, &mut out);
            }
        }
        if parts_before == 2 {
            push(CHAIN, base, &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_hoist_threshold_shapes.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (f.iter().collect(), t.iter().collect())).collect()
    }

    fn family<'a>(got: &'a [(String, String)], name: &str) -> Vec<&'a String> {
        got.iter().filter(|(f, _)| f == name).map(|(_, t)| t).collect()
    }

    const SRC: &str = r#"typedef struct { u16 head[0x400]; u16 link[0x1000]; } List;
extern List gList;
extern s32 gCount;
extern Mtx gTable[];
#define LINK(id) \
    { \
    u16 *lane = &list->link[0]; \
    if (list->head[id] == 0) { \
        list->head[id] = gCount; \
        lane[gCount] = 1; \
    } \
    }

void f(s32 *items, s32 n) {
    Mtx sp40;
    s32 i;

    i = 0;
    if (i < n) {
        Mtx *scratch = &sp40;
        List *list = &gList;
        do {
            s32 id = items[i];

            g(scratch, &gTable[id >> 2]);
            LINK(id);
        } while (++i < n);
    }
}
"#;

    #[test]
    fn inlines_constant_address_locals_into_the_macro() {
        let got = run(SRC);
        let inl = family(&got, INLINE);
        // one step: the list local (the lane's value still names it), then both
        assert!(inl.iter().any(|t| t.contains("    if (gList.head[id] == 0) { \\\n") && t.contains("    u16 *lane = &gList.link[0]; \\\n") && !t.contains("List *list")), "{inl:#?}");
        let all = inl.iter().find(|t| !t.contains("u16 *lane")).expect("fixed point");
        assert!(all.contains("        (&gList.link[0])[gCount] = 1; \\\n"), "{all}");
        assert!(all.contains("    { \\\n    if (gList.head[id] == 0) { \\\n"), "{all}");
    }

    #[test]
    fn sets_the_stack_pointer_at_the_loop_top() {
        let got = run(SRC);
        let top = family(&got, LOOP_TOP);
        assert!(top.iter().any(|t| t.contains("        Mtx *scratch;\n") && t.contains("            s32 id = items[i];\n\n            scratch = &sp40;\n")), "{top:#?}");
        assert!(top.iter().any(|t| t.contains("    s32 i;\n    Mtx *scratch;\n") && !t.contains("        Mtx *scratch") && t.contains("            scratch = &sp40;\n")), "{top:#?}");
    }

    #[test]
    fn reads_the_table_through_a_block_local_pointer() {
        let got = run(SRC);
        let tab = family(&got, TABLE);
        assert_eq!(tab.len(), 1, "{tab:#?}");
        assert!(tab[0].contains("            {\n                Mtx *tbl = gTable;\n                g(scratch, &tbl[id >> 2]);\n            }\n"), "{}", tab[0]);
    }

    #[test]
    fn chains_the_three() {
        let got = run(SRC);
        let chain = family(&got, CHAIN);
        assert!(!chain.is_empty(), "{got:#?}");
        let c = chain[0];
        assert!(c.contains("    s32 i;\n    Mtx *scratch;\n"), "{c}");
        assert!(!c.contains("List *list") && !c.contains("u16 *lane"), "{c}");
        assert!(c.contains("                Mtx *tbl = gTable;\n                g(scratch, &tbl[id >> 2]);\n"), "{c}");
    }

    #[test]
    fn leaves_reassigned_or_address_taken_locals() {
        let assigned = SRC.replace("            LINK(id);\n", "            LINK(id);\n            list = 0;\n");
        assert!(family(&run(&assigned), INLINE).iter().all(|t| t.contains("List *list")));
        let taken = SRC.replace("            LINK(id);\n", "            LINK(id);\n            h(&list);\n");
        assert!(family(&run(&taken), INLINE).iter().all(|t| t.contains("List *list")));
        // a pointer read after the loop stays where it is
        let after = SRC.replace("        } while (++i < n);\n", "        } while (++i < n);\n        h(scratch);\n");
        assert!(family(&run(&after), LOOP_TOP).is_empty());
        // a table outside any loop
        let flat = "extern Mtx gTable[];\nvoid f(s32 id) {\n    g(&gTable[id]);\n}\n";
        assert!(family(&run(flat), TABLE).is_empty());
    }
}
