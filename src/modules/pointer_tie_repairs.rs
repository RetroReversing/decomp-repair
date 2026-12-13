//! Four rewrites that move a function's saved registers by changing which pseudo global.c meets first, found matching a
//! 947-instruction N64 matrix-scaling routine by hand (SN64 GCC 2.7.2, `sn-n64-272-0001`, `-G0 -mips3 -O2`, 340 -> 0).
//!
//! - `late_declaration_nest`: a local declared at the top of a block and first assigned deep inside a later statement,
//!   declared instead in a block opened just before the statement that assigns it; the bare blocks around that point
//!   are extended to the end of the outer block so the new one holds every later use. Why: a local gets its pseudo when
//!   its block's declarations are expanded, so a local declared at the top is numbered before every address register
//!   the compiler makes while expanding the statements above its first assignment. global.c's `allocno_compare` breaks
//!   equal priorities by allocno number (pseudo order), so three pointers at priority 344 took `$s5`/`$s6`/`$s7` in the
//!   wrong order until the pointer was declared after the address of the third matrix's second column (100 -> 10).
//! - `self_update_local_split`: `v = f(v);` whose result is only read later in the same block, written to a fresh local
//!   (`n = f(v); ... n ...`). The update otherwise lands in `v`'s own register, a long-lived global pseudo (here the
//!   horizontal gain carried through all four matrices); a fresh block-local value takes the target's `$v0` (10 -> 0).
//! - `constant_pointer_substitute`: a pointer local assigned once from a constant address (`p = (u8 *)&T + K;`) read
//!   in another pointer's assignment (`q = p + 0x20;`) has its initializer written in place of the read, so `q` is a
//!   constant cse knows: it gets a REG_EQUIV, and update_equiv_regs doubles its live length, halving its priority.
//! - `store_stage_pointer_first`: `LHS = E; p = &T + K;` (a store, then a constant pointer) written
//!   `{ int v; v = E; p = &T + K; LHS = v; }`, so the pointer is set before the store and cse never relates the
//!   constant to the store's value register.
//! The last two only paid off together (210 -> 2140 and 210 -> 210 alone, 100 together): `constant_pointer_substitute_staged`
//! offers them as one child.
//!
//! Every rewrite is faithful: a block nest moves only the closing braces of plain `{ }` blocks (never a loop's, an
//! `if`'s or a `case`'s) and refuses when a moved statement would meet a name one of those blocks declares; the
//! split refuses a variable read after its block, in a loop or across a label; a substituted pointer is assigned once,
//! before the read, on every path; a staged value is an `int` expression of integer locals only.
use super::integer_repair_support::{edit, view, view_cached, View};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const LATE: &str = "late_declaration_nest";
const SELF_SPLIT: &str = "self_update_local_split";
const CONST: &str = "constant_pointer_substitute";
const STAGE: &str = "store_stage_pointer_first";
const BOTH: &str = "constant_pointer_substitute_staged";
/// At most this many children per family (a large function has many late declarations: more for that family).
const LIMIT: usize = 12;
const LATE_LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_tie_repairs",
    families: &[LATE, SELF_SPLIT, CONST, STAGE, BOTH],
    needs: &["source", "name"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const KEYWORDS: &[&str] = &[
    "return", "goto", "case", "default", "if", "else", "while", "for", "do", "switch", "break", "continue", "sizeof",
    "typedef",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A plain `{ }` statement (or the function's body).
    Bare,
    /// The body of a `for`, `while` or `do`.
    Loop,
    Switch,
    /// The arm of an `if`/`else`, or a block after a label.
    Other,
}

#[derive(Clone, Debug)]
struct Block {
    open: usize,
    /// The index of the closing `}`.
    close: usize,
    kind: Kind,
    stmts: Vec<(usize, usize)>,
    /// How many of `stmts` are leading declarations.
    decls: usize,
    /// The names those declarations declare.
    names: Vec<String>,
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_ws(c: &[char], mut i: usize, end: usize) -> usize {
    while i < end && c[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The identifier that starts at `i` (empty when none does).
fn word_at(c: &[char], i: usize) -> String {
    if i >= c.len() || !(c[i].is_ascii_alphabetic() || c[i] == '_') || (i > 0 && is_ident(c[i - 1])) {
        return String::new();
    }
    c[i..].iter().take_while(|&&x| is_ident(x)).collect()
}

/// The index of the bracket closing the one at `i`.
fn matching(c: &[char], i: usize) -> Option<usize> {
    let (open, shut) = match c[i] {
        '(' => ('(', ')'),
        '[' => ('[', ']'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0usize;
    for (k, &x) in c.iter().enumerate().skip(i) {
        if x == open {
            depth += 1;
        } else if x == shut {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The last non-space character before `i`, and its index.
fn before(c: &[char], i: usize) -> Option<(usize, char)> {
    (0..i).rev().find(|&k| !c[k].is_whitespace()).map(|k| (k, c[k]))
}

/// The identifier that ends just before `i` (spaces skipped).
fn word_before(c: &[char], i: usize) -> String {
    let Some((k, ch)) = before(c, i) else { return String::new() };
    if !is_ident(ch) {
        return String::new();
    }
    let mut s = k;
    while s > 0 && is_ident(c[s - 1]) {
        s -= 1;
    }
    c[s..=k].iter().collect()
}

/// What kind of block the `{` at `open` opens; `None` for an initializer or a struct body.
fn kind_of(c: &[char], open: usize, body_open: usize) -> Option<Kind> {
    if open == body_open {
        return Some(Kind::Bare);
    }
    let (k, ch) = before(c, open)?;
    match ch {
        ';' | '{' | '}' => Some(Kind::Bare),
        ':' => Some(Kind::Other),
        ')' => {
            let mut depth = 0usize;
            let mut start = None;
            for j in (0..=k).rev() {
                if c[j] == ')' {
                    depth += 1;
                } else if c[j] == '(' {
                    depth -= 1;
                    if depth == 0 {
                        start = Some(j);
                        break;
                    }
                }
            }
            match word_before(c, start?).as_str() {
                "for" | "while" => Some(Kind::Loop),
                "switch" => Some(Kind::Switch),
                "if" => Some(Kind::Other),
                _ => None,
            }
        }
        _ => match word_before(c, open).as_str() {
            "else" => Some(Kind::Other),
            "do" => Some(Kind::Loop),
            _ => None,
        },
    }
}

/// The statements of the block opened at `open` (closed at `close`), as spans; `None` when the text is not plain C.
fn statements(c: &[char], open: usize, close: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut i = open + 1;
    loop {
        i = skip_ws(c, i, close);
        if i >= close {
            return Some(out);
        }
        let start = i;
        let first = word_at(c, i);
        let is_do = first == "do";
        let typed = matches!(first.as_str(), "struct" | "union" | "enum");
        let mut body_done = false;
        loop {
            if i >= close {
                return None;
            }
            match c[i] {
                '(' | '[' => i = matching(c, i)? + 1,
                '{' => {
                    let e = matching(c, i)?;
                    let prev = before(c, i).map(|p| p.1);
                    let data = typed || matches!(prev, Some('=') | Some(','));
                    i = e + 1;
                    if data {
                        continue;
                    }
                    let j = skip_ws(c, i, close);
                    if word_at(c, j) == "else" {
                        i = j + 4;
                        continue;
                    }
                    if is_do && !body_done {
                        body_done = true;
                        continue;
                    }
                    out.push((start, i));
                    break;
                }
                ';' => {
                    i += 1;
                    let j = skip_ws(c, i, close);
                    if word_at(c, j) == "else" {
                        i = j + 4;
                        continue;
                    }
                    if is_do && !body_done {
                        body_done = true;
                        continue;
                    }
                    out.push((start, i));
                    break;
                }
                '}' => return None,
                _ => i += 1,
            }
        }
    }
}

/// The names a statement declares, when it is a declaration (`T a, *b = 1;`).
fn declared(c: &[char], span: (usize, usize)) -> Option<Vec<String>> {
    let (s, e) = span;
    let first = word_at(c, s);
    if first.is_empty() || KEYWORDS.contains(&first.as_str()) || c[e - 1] != ';' {
        return None;
    }
    let j = skip_ws(c, s + first.len(), e);
    if !(j < e && (c[j] == '*' || c[j].is_ascii_alphabetic() || c[j] == '_')) {
        return None;
    }
    // split at the commas outside brackets
    let mut parts = vec![];
    let (mut depth, mut from) = (0i32, s);
    for k in s..e - 1 {
        match c[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push((from, k));
                from = k + 1;
            }
            _ => {}
        }
    }
    parts.push((from, e - 1));
    let mut names = vec![];
    for (a, b) in parts {
        let stop = (a..b).find(|&k| c[k] == '=' || c[k] == '[').unwrap_or(b);
        if c[a..stop].contains(&'(') {
            return None;
        }
        let name = word_before(c, stop);
        if name.is_empty() {
            return None;
        }
        names.push(name);
    }
    Some(names)
}

/// Every block of the function whose body opens at `body_open`, ordered by their opening brace.
fn blocks(c: &[char], body_open: usize) -> Option<Vec<Block>> {
    let body_close = matching(c, body_open)?;
    let mut out = vec![];
    for open in body_open..body_close {
        if c[open] != '{' {
            continue;
        }
        let Some(kind) = kind_of(c, open, body_open) else { continue };
        let close = matching(c, open)?;
        let stmts = statements(c, open, close)?;
        let mut decls = 0;
        let mut names = vec![];
        for &st in &stmts {
            match declared(c, st) {
                Some(n) => {
                    decls += 1;
                    names.extend(n);
                }
                None => break,
            }
        }
        out.push(Block { open, close, kind, stmts, decls, names });
    }
    Some(out)
}

/// Every occurrence of the identifier `name` in `c[lo..hi]`, not as a member (`.name`, `->name`).
fn words(c: &[char], name: &str, lo: usize, hi: usize) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = lo;
    while i + n.len() <= hi {
        if c[i..i + n.len()] == n[..]
            && (i == 0 || !is_ident(c[i - 1]))
            && (i + n.len() >= c.len() || !is_ident(c[i + n.len()]))
        {
            let member = matches!(before(c, i), Some((_, '.')))
                || matches!(before(c, i), Some((k, '>')) if k > 0 && c[k - 1] == '-');
            if !member {
                out.push(i);
            }
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

/// The occurrence at `at` (of a name `len` long) is assigned, stepped or has its address taken.
fn written(c: &[char], at: usize, len: usize) -> bool {
    let j = skip_ws(c, at + len, c.len());
    let next: String = c[j..(j + 3).min(c.len())].iter().collect();
    let assigned = next.starts_with('=') && !next.starts_with("==");
    let compound = ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "++", "--"]
        .iter()
        .any(|op| next.starts_with(op));
    // `*(T *)p = v` and `(*p) = v` store through the pointer: they do not set it
    let through = matches!(before(c, at), Some((_, ')')) | Some((_, '*')));
    let assigned = assigned && !through;
    let prefix = match before(c, at) {
        Some((k, '+')) | Some((k, '-')) => k > 0 && c[k - 1] == c[k],
        Some((k, '&')) => !(k > 0 && c[k - 1] == '&'),
        _ => false,
    };
    assigned || compound || prefix
}

/// The blocks around `at`, outermost first.
fn around<'a>(all: &'a [Block], at: usize) -> Vec<&'a Block> {
    all.iter().filter(|b| b.open < at && at < b.close).collect()
}

/// A plain assignment statement `name = rhs;`: (name, start of rhs, end of rhs).
fn assignment(c: &[char], span: (usize, usize)) -> Option<(String, usize, usize)> {
    let (s, e) = span;
    let name = word_at(c, s);
    if name.is_empty() || KEYWORDS.contains(&name.as_str()) || c[e - 1] != ';' {
        return None;
    }
    let j = skip_ws(c, s + name.len(), e);
    if !(j + 1 < e && c[j] == '=' && c[j + 1] != '=') {
        return None;
    }
    Some((name, skip_ws(c, j + 1, e), e - 1))
}

/// The local declarations and parameters of the function: (name, declared type, block index). An array's type is
/// `array`, so it is never taken for a scalar or a pointer.
fn locals(c: &[char], all: &[Block], body_open: usize) -> Vec<(String, String, usize)> {
    let mut out: Vec<(String, String, usize)> = vec![];
    let mut spans: Vec<((usize, usize), usize, bool)> = vec![];
    // the parameters, as one declaration each in the body's block
    if let Some((close, ')')) = before(c, body_open) {
        let mut depth = 0usize;
        let mut open = close;
        for j in (0..=close).rev() {
            if c[j] == ')' {
                depth += 1;
            } else if c[j] == '(' {
                depth -= 1;
                if depth == 0 {
                    open = j;
                    break;
                }
            }
        }
        let mut from = open + 1;
        let mut d = 0i32;
        for k in open + 1..=close {
            match c[k] {
                '(' | '[' => d += 1,
                ')' | ']' if k < close => d -= 1,
                ',' if d == 0 => {
                    spans.push(((from, k), 0, true));
                    from = k + 1;
                }
                _ => {}
            }
        }
        spans.push(((from, close), 0, true));
    }
    for (bi, b) in all.iter().enumerate() {
        for &(s, e) in &b.stmts[..b.decls] {
            spans.push(((s, e), bi, false));
        }
    }
    for ((s, e), bi, param) in spans {
        let names = if param {
            let name = word_before(c, e);
            let text: String = c[s..e].iter().collect();
            if name.is_empty() || text.contains('(') || name == "void" || word_at(c, skip_ws(c, s, e)) == name {
                continue;
            }
            vec![name]
        } else {
            match declared(c, (s, e)) {
                Some(n) => n,
                None => continue,
            }
        };
        let Some(&at) = words(c, &names[0], s, e).first() else { continue };
        let mut base_end = at;
        while base_end > s && (c[base_end - 1] == '*' || c[base_end - 1].is_whitespace()) {
            base_end -= 1;
        }
        let base: String = c[s..base_end].iter().collect();
        let mut from = s;
        for name in &names {
            let Some(&k) = words(c, name, from, e).first() else { continue };
            let mut stars = 0;
            let mut j = k;
            while j > s && (c[j - 1] == '*' || c[j - 1].is_whitespace()) {
                if c[j - 1] == '*' {
                    stars += 1;
                }
                j -= 1;
            }
            let after = skip_ws(c, k + name.len(), e);
            let ty = if after < e && c[after] == '[' {
                "array".to_string()
            } else if stars > 0 {
                format!("{} {}", base.trim(), "*".repeat(stars))
            } else {
                base.trim().to_string()
            };
            out.push((name.clone(), ty, bi));
            from = k + name.len();
        }
    }
    out
}

/// The declaration of `name` seen at `at`: the one of the innermost block around `at` that declares it.
fn lookup<'a>(all: &[Block], vars: &'a [(String, String, usize)], name: &str, at: usize) -> Option<&'a (String, String, usize)> {
    vars.iter()
        .filter(|(n, _, b)| n == name && all[*b].open < at && at < all[*b].close)
        .max_by_key(|(_, _, b)| all[*b].open)
}

/// The whole statement span, widened to its own line when nothing else is on it.
fn line_span(c: &[char], (s, e): (usize, usize)) -> (usize, usize) {
    let mut a = s;
    while a > 0 && (c[a - 1] == ' ' || c[a - 1] == '\t') {
        a -= 1;
    }
    let mut b = e;
    while b < c.len() && (c[b] == ' ' || c[b] == '\t') {
        b += 1;
    }
    if (a == 0 || c[a - 1] == '\n') && b < c.len() && c[b] == '\n' {
        (a, b + 1)
    } else {
        (s, e)
    }
}

/// A name not yet used in the function.
fn fresh(c: &[char], stem: &str) -> String {
    let mut n = stem.to_string();
    let mut k = 2;
    while !words(c, &n, 0, c.len()).is_empty() {
        n = format!("{stem}{k}");
        k += 1;
    }
    n
}

/// `late_declaration_nest` children.
/// Pointers first, then the nests inside a statement (depth > 0) before the plain wraps, each in declaration order.
fn late_nests(source: &[char], c: &[char], all: &[Block]) -> Vec<Text> {
    let mut out: Vec<((bool, bool), Text)> = vec![];
    for b in all {
        if b.kind == Kind::Switch {
            continue;
        }
        for &d in &b.stmts[..b.decls] {
            let Some(names) = declared(c, d) else { continue };
            let text: String = c[d.0..d.1].iter().collect();
            if names.len() != 1 || text.contains('=') || text.contains('[') {
                continue;
            }
            let name = &names[0];
            let uses = words(c, name, d.1, b.close);
            let Some(&first) = uses.first() else { continue };
            // assigned first, never through its address, and never declared again inside
            let j = skip_ws(c, first + name.len(), b.close);
            if !(c[j] == '=' && c[j + 1] != '=') || uses.iter().any(|&u| matches!(before(c, u), Some((_, '&')))) {
                continue;
            }
            if all.iter().any(|x| x.open > b.open && x.close < b.close && x.names.contains(name)) {
                continue;
            }
            let chain: Vec<&Block> = around(all, first).into_iter().filter(|x| x.open > b.open).collect();
            let pointer = text.contains('*');
            let mut deepest = true;
            for depth in (0..=chain.len()).rev() {
                if chain[..depth].iter().any(|x| x.kind != Kind::Bare) {
                    continue;
                }
                let level = if depth == 0 { b } else { chain[depth - 1] };
                let Some(s) = level.stmts.iter().position(|&(a, e)| a <= first && first < e) else { continue };
                if s < level.decls {
                    continue;
                }
                // a moved statement must not meet a name the extended blocks declare
                let clash = chain[..depth].iter().any(|x| {
                    x.names.iter().any(|n| {
                        words(c, n, x.close + 1, b.close).iter().any(|&u| {
                            !all.iter().any(|y| y.open > x.close && y.open < u && u < y.close && y.names.contains(n))
                        })
                    })
                });
                if clash {
                    continue;
                }
                // just before the statement that assigns it, and one statement earlier at the deepest level only
                let earlier = if deepest && s > level.decls { vec![s, s - 1] } else { vec![s] };
                deepest = false;
                for k in earlier {
                    let at = level.stmts[k].0;
                    let (ds, de) = line_span(c, d);
                    let mut edits: Vec<Edit> = vec![(ds, de, vec![]), (at, at, cs(&format!("{{ {} ", text.trim())))];
                    for x in &chain[..depth] {
                        edits.push((x.close, x.close + 1, vec![]));
                    }
                    edits.push((b.close, b.close, cs(&format!("{} ", "}".repeat(depth + 1)))));
                    out.push(((!pointer, depth == 0), edit(source, &edits)));
                }
            }
        }
    }
    out.sort_by_key(|(rank, _)| *rank);
    out.into_iter().map(|(_, child)| child).collect()
}

/// `self_update_local_split` children.
fn self_splits(source: &[char], c: &[char], all: &[Block], vars: &[(String, String, usize)]) -> Vec<Text> {
    let mut out = vec![];
    let end = all[0].close;
    if !words(c, "goto", all[0].open, end).is_empty() {
        return out;
    }
    for x in all {
        if around(all, x.open + 1).iter().any(|y| y.kind == Kind::Loop) {
            continue;
        }
        for &st in &x.stmts[x.decls..] {
            let Some((name, rs, re_)) = assignment(c, st) else { continue };
            let Some((_, ty, home)) = lookup(all, vars, &name, st.0) else { continue };
            if words(c, &name, rs, re_).is_empty() || ty == "array" {
                continue;
            }
            let later = words(c, &name, st.1, x.close);
            let after_block = words(c, &name, x.close, all[*home].close);
            let tail: String = c[st.1..x.close].iter().collect();
            let labelled = ["case", "default"].iter().any(|w| !words(c, w, st.1, x.close).is_empty()) || tail.contains(':');
            if later.is_empty()
                || !after_block.is_empty()
                || labelled
                || later.iter().any(|&u| written(c, u, name.len()))
                || all.iter().any(|y| y.open > st.1 && y.close < x.close && y.names.contains(&name))
                || words(c, &name, all[*home].open, all[*home].close).iter().any(|&u| matches!(before(c, u), Some((_, '&'))))
            {
                continue;
            }
            let new = fresh(c, &format!("{name}_new"));
            let mut edits: Vec<Edit> = vec![(x.open + 1, x.open + 1, cs(&format!(" {ty} {new};"))), (st.0, st.0 + name.len(), cs(&new))];
            for &u in &later {
                edits.push((u, u + name.len(), cs(&new)));
            }
            out.push(edit(source, &edits));
        }
    }
    out
}

/// `text` is a constant address: one `&global` (members and constant indexes allowed) plus or minus constants, casts
/// to pointer types and `sizeof` terms. An absolute numeric address is allowed when requested.
fn constant_address(text: &str, vars: &[(String, String, usize)], allow_absolute: bool) -> bool {
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut addresses = 0;
    let mut number = false;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() || matches!(ch, '+' | '-' | ')') {
            i += 1;
        } else if ch == '(' {
            // a cast to a pointer type, or a group
            let Some(e) = matching(&c, i) else { return false };
            let inner: String = c[i + 1..e].iter().collect();
            let inner = inner.trim();
            if inner.ends_with('*')
                && inner.trim_end_matches(['*', ' ']).split_whitespace().all(|w| w.chars().all(is_ident))
            {
                i = e + 1;
            } else {
                i += 1;
            }
        } else if ch.is_ascii_digit() {
            number = true;
            while i < c.len() && is_ident(c[i]) {
                i += 1;
            }
        } else if ch == '&' {
            let j = skip_ws(&c, i + 1, c.len());
            let name = word_at(&c, j);
            if name.is_empty() || vars.iter().any(|(n, _, _)| *n == name) || KEYWORDS.contains(&name.as_str()) {
                return false;
            }
            i = j + name.len();
            loop {
                let k = skip_ws(&c, i, c.len());
                if k < c.len() && c[k] == '[' {
                    let Some(e) = matching(&c, k) else { return false };
                    let index: String = c[k + 1..e].iter().collect();
                    let index = index.trim();
                    if !index.starts_with(|x: char| x.is_ascii_digit()) || !index.chars().all(is_ident) {
                        return false;
                    }
                    i = e + 1;
                } else if k < c.len() && c[k] == '.' {
                    let m = skip_ws(&c, k + 1, c.len());
                    let field = word_at(&c, m);
                    if field.is_empty() {
                        return false;
                    }
                    i = m + field.len();
                } else {
                    break;
                }
            }
            addresses += 1;
        } else if word_at(&c, i) == "sizeof" {
            let j = skip_ws(&c, i + 6, c.len());
            if j >= c.len() || c[j] != '(' {
                return false;
            }
            let Some(e) = matching(&c, j) else { return false };
            i = e + 1;
        } else {
            return false;
        }
    }
    addresses == 1 || (allow_absolute && addresses == 0 && number)
}

/// Prove that re-evaluating the source gives the same object address. Indexing
/// can read a pointer, and `sizeof` can depend on a runtime array bound.
pub(super) fn fixed_object_address(part: &View, text: &str) -> bool {
    if text.contains('[') || text.contains("sizeof") {
        return false;
    }
    if !text.contains('&') {
        return constant_address(text, &[], true);
    }
    let declarations = view_cached(part, "pointer_tie_repairs.address_locals", || {
        let all = blocks(&part.clean, part.opening)?;
        Some(locals(&part.clean, &all, part.opening))
    });
    declarations.is_some_and(|vars| constant_address(text, &vars, false))
}

/// The constant-pointer substitutions: (start, end, replacement) of each read.
fn substitutions(c: &[char], all: &[Block], vars: &[(String, String, usize)]) -> Vec<Edit> {
    let mut out = vec![];
    if !words(c, "goto", all[0].open, all[0].close).is_empty() {
        return out;
    }
    for (name, ty, home) in vars {
        if !ty.contains('*') || vars.iter().filter(|(n, _, _)| n == name).count() != 1 {
            continue;
        }
        let every = words(c, name, all[*home].open, all[*home].close);
        let writes: Vec<usize> = every.iter().copied().filter(|&u| written(c, u, name.len())).collect();
        if writes.len() != 1 {
            continue;
        }
        // the one write is a statement `p = constant;` of a block
        let Some(home) = all.iter().filter(|b| b.open < writes[0] && writes[0] < b.close).last() else { continue };
        let Some(&st) = home.stmts.iter().find(|&&(a, _)| a == writes[0]) else { continue };
        let Some((_, rs, re_)) = assignment(c, st) else { continue };
        let init: String = c[rs..re_].iter().collect();
        if !constant_address(&init, vars, false) {
            continue;
        }
        for &u in every.iter().filter(|&&u| u > st.1) {
            // the read sits in another pointer local's assignment
            let Some(stmt) = all.iter().flat_map(|b| b.stmts.iter()).filter(|&&(a, e)| a <= u && u < e).max_by_key(|&&(a, _)| a)
            else {
                continue;
            };
            let Some((target, ts, _)) = assignment(c, *stmt) else { continue };
            if u < ts || target == *name || !lookup(all, vars, &target, u).is_some_and(|(_, t, _)| t.contains('*')) {
                continue;
            }
            // the write reaches it on every path: only plain blocks between them
            let reaches = around(all, writes[0])
                .iter()
                .filter(|b| !(b.open < u && u < b.close))
                .all(|b| b.kind == Kind::Bare);
            if reaches {
                out.push((u, u + name.len(), cs(&format!("({})", init.trim()))));
            }
        }
    }
    out
}

/// The staging sites `LHS = E; p = constant;`: the edit that rewrites the pair.
fn stagings(c: &[char], all: &[Block], vars: &[(String, String, usize)]) -> Vec<Edit> {
    const WORD: &[&str] = &["s8", "u8", "s16", "u16", "s32", "u32", "char", "short", "int", "unsigned", "signed"];
    let mut out = vec![];
    for b in all {
        for pair in b.stmts[b.decls..].windows(2) {
            let (first, second) = (pair[0], pair[1]);
            let Some((p, ps, pe)) = assignment(c, second) else { continue };
            let Some((_, pty, _)) = lookup(all, vars, &p, second.0) else { continue };
            let init: String = c[ps..pe].iter().collect();
            if !pty.contains('*') || !constant_address(&init, vars, false) {
                continue;
            }
            // `LHS = E;` storing to memory
            let (s, e) = first;
            let mut eq = None;
            let mut depth = 0i32;
            for k in s..e {
                match c[k] {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    '=' if depth == 0 => {
                        let prev = if k > s { c[k - 1] } else { ' ' };
                        if c[k + 1] != '=' && !"=!<>+-*/%&|^".contains(prev) {
                            eq = Some(k);
                        }
                        break;
                    }
                    _ => {}
                }
            }
            let Some(eq) = eq else { continue };
            let lhs: String = c[s..eq].iter().collect();
            let lhs = lhs.trim().to_string();
            let expr: String = c[eq + 1..e - 1].iter().collect();
            let memory = lhs.starts_with('*') || lhs.contains('[') || lhs.contains('.') || lhs.contains("->");
            if !memory || !words(c, &p, s, e).is_empty() {
                continue;
            }
            // E: integer locals, literals and arithmetic only
            let ec: Vec<char> = expr.chars().collect();
            let mut unsigned = false;
            let mut ok = true;
            let mut i = 0;
            while i < ec.len() {
                let w = word_at(&ec, i);
                if !w.is_empty() {
                    match lookup(all, vars, &w, s) {
                        Some((_, t, _)) if t.split_whitespace().all(|x| WORD.contains(&x)) => {
                            unsigned |= t == "u32" || t.starts_with("unsigned") && !t.contains("char") && !t.contains("short");
                        }
                        _ => ok = false,
                    }
                    i += w.len();
                } else if ec[i].is_ascii_digit() {
                    while i < ec.len() && is_ident(ec[i]) {
                        i += 1;
                    }
                } else if " \t\n+-*/%&|^~<>()".contains(ec[i]) {
                    i += 1;
                } else {
                    ok = false;
                    i += 1;
                }
            }
            if !ok {
                continue;
            }
            let v = fresh(c, "staged");
            let ty = if unsigned { "unsigned int" } else { "int" };
            let set: String = c[second.0..second.1].iter().collect();
            out.push((s, second.1, cs(&format!("{{ {ty} {v}; {v} = {}; {set} {lhs} = {v}; }}", expr.trim()))));
        }
    }
    out
}

fn overlap(a: &[Edit], b: &[Edit]) -> bool {
    a.iter().any(|x| b.iter().any(|y| x.0 < y.1.max(y.0 + 1) && y.0 < x.1.max(x.0 + 1)))
}

/// `variants(source, name)`: (family, child) pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let c = &part.clean;
    let Some(all) = blocks(c, part.opening) else { return vec![] };
    let vars = locals(c, &all, part.opening);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut add = |family: &str, children: Vec<Text>| {
        let mut n = 0;
        let limit = if family == LATE { LATE_LIMIT } else { LIMIT };
        for child in children {
            if n < limit && child != source && !out.iter().any(|(_, x)| *x == child) {
                out.push((cs(family), child));
                n += 1;
            }
        }
    };
    add(LATE, late_nests(source, c, &all));
    add(SELF_SPLIT, self_splits(source, c, &all, &vars));
    let subs = substitutions(c, &all, &vars);
    let stages = stagings(c, &all, &vars);
    let mut consts: Vec<Text> = subs.iter().map(|x| edit(source, std::slice::from_ref(x))).collect();
    if subs.len() > 1 {
        consts.insert(0, edit(source, &subs));
    }
    add(CONST, consts);
    let mut staged: Vec<Text> = stages.iter().map(|x| edit(source, std::slice::from_ref(x))).collect();
    if stages.len() > 1 {
        staged.insert(0, edit(source, &stages));
    }
    add(STAGE, staged);
    let mut both = vec![];
    if !subs.is_empty() && !stages.is_empty() && !overlap(&subs, &stages) {
        both.push(edit(source, &[subs.clone(), stages.clone()].concat()));
        for s in &stages {
            both.push(edit(source, &[subs.clone(), vec![s.clone()]].concat()));
        }
    }
    add(BOTH, both);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_tie_repairs.variants" => {
            Some(list(&variants(&super::fmt::text(a[0]), &super::fmt::text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{self, Context};

    fn run(source: &str, family: &str) -> Vec<String> {
        variants(&cs(source), &cs("scale"))
            .iter()
            .filter(|(f, _)| f.iter().collect::<String>() == family)
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    const NEST: &str = "void scale(s32 a) {
    u8 *row;

    { s32 t; t = a; D[0].m = t; }
    { s32 t; D[2].c = a; { s32 old; D[2].d = a; row = (u8 *)&D[2].e; *(s16 *)row = a; } D[2].f = a; }
    { s32 t; t = *(s16 *)(row + 0x20); D[3].g = t; }
}
";

    #[test]
    fn declares_a_late_pointer_in_a_block_opened_before_its_first_assignment() {
        // The 100 -> 10 step: the fourth matrix's row pointer declared after the third matrix's column address.
        let out = run(NEST, LATE);
        let want = "{ s32 t; D[2].c = a; { u8 *row; { s32 old; D[2].d = a; row = (u8 *)&D[2].e; *(s16 *)row = a; } D[2].f = a;";
        assert!(
            out.iter().any(|c| c.contains(want) && c.ends_with("D[3].g = t; }\n}} }\n") && !c.contains("    u8 *row;\n")),
            "{out:#?}"
        );
        // every child keeps every use inside the new block, and the braces balance
        for child in &out {
            assert_eq!(child.matches('{').count(), child.matches('}').count());
        }
    }

    #[test]
    fn never_extends_a_loop_or_a_block_whose_names_a_later_statement_reads() {
        let looped = NEST.replace("{ s32 t; D[2].c = a;", "while (a) { s32 t; D[2].c = a;");
        assert!(run(&looped, LATE).iter().all(|c| !c.contains("while (a) { s32 t; D[2].c = a; { u8 *row;")));
        let clash = NEST.replace("{ s32 t; t = *(s16 *)(row + 0x20); D[3].g = t; }", "D[3].g = *(s16 *)(row + 0x20) + t;");
        assert!(run(&clash, LATE).iter().all(|c| !c.contains("D[2].c = a; { u8 *row;")));
    }

    const UPDATE: &str = "void scale(s32 a) {
    s32 sx;

    sx = a * 2;
    D[0].m = sx;
    { s32 old; sx = sx * (D[3].p * a / 4096) / 4096; old = D[3].q; D[3].p = sx; D[3].q = old * a; }
}
";

    #[test]
    fn writes_a_dying_self_update_to_a_fresh_local() {
        // The 10 -> 0 step: the fourth matrix's m02 product left the horizontal gain's register.
        let out = run(UPDATE, SELF_SPLIT);
        let want = UPDATE.replace(
            "{ s32 old; sx = sx * (D[3].p * a / 4096) / 4096; old = D[3].q; D[3].p = sx;",
            "{ s32 sx_new; s32 old; sx_new = sx * (D[3].p * a / 4096) / 4096; old = D[3].q; D[3].p = sx_new;",
        );
        assert_eq!(out, vec![want]);
    }

    #[test]
    fn keeps_a_self_update_read_after_its_block_or_in_a_loop() {
        let read_later = UPDATE.replace("D[3].q = old * a; }\n", "D[3].q = old * a; }\n    D[4].m = sx;\n");
        assert!(run(&read_later, SELF_SPLIT).is_empty());
        let looped = UPDATE.replace("{ s32 old;", "while (a) { s32 old;");
        assert!(run(&looped, SELF_SPLIT).is_empty());
    }

    const POINTERS: &str = "void scale(s32 a) {
    u8 *older;
    u8 *third;
    u8 *late;
    s32 t;
    s32 sz;

    older = (u8 *)&D + sizeof(Mtx) + sizeof(D[0].m[0]);
    *(s16 *)older = a;
    t = D[1].m * a / 4096 + 0x1000;
    D[1].m = sz * (t - a) / 4096;
    late = (u8 *)&D + sizeof(Mtx);
    f(late);
    third = older + sizeof(Mtx) - sizeof(D[0].m[0]);
    f(third);
}
";

    #[test]
    fn substitutes_a_constant_pointer_and_stages_the_store_before_the_next_pointer() {
        // The 210 -> 100 step: alone each was 2140 or 210, together 100.
        let subst = POINTERS.replace(
            "third = older + sizeof",
            "third = ((u8 *)&D + sizeof(Mtx) + sizeof(D[0].m[0])) + sizeof",
        );
        assert_eq!(run(POINTERS, CONST), vec![subst.clone()]);
        let staged = "{ int staged; staged = sz * (t - a) / 4096; late = (u8 *)&D + sizeof(Mtx); D[1].m = staged; }";
        let stage = POINTERS.replace("D[1].m = sz * (t - a) / 4096;\n    late = (u8 *)&D + sizeof(Mtx);", staged);
        assert_eq!(run(POINTERS, STAGE), vec![stage]);
        let both = subst.replace("D[1].m = sz * (t - a) / 4096;\n    late = (u8 *)&D + sizeof(Mtx);", staged);
        assert_eq!(run(POINTERS, BOTH), vec![both]);
    }

    #[test]
    fn leaves_a_pointer_assigned_twice_or_a_store_through_the_pointer_alone() {
        let twice = POINTERS.replace("*(s16 *)older = a;", "older = older + 2;");
        assert!(run(&twice, CONST).is_empty());
        let through = POINTERS.replace("D[1].m = sz * (t - a) / 4096;", "late[4] = sz * (t - a) / 4096;");
        assert!(run(&through, STAGE).is_empty());
        let float = POINTERS.replace("s32 sz;", "f32 sz;");
        assert!(run(&float, STAGE).is_empty());
    }

    #[test]
    fn runs_through_the_registry() {
        let family = |source: &str, family: &str| {
            let context = Context::new(source, "scale");
            registry::run("pointer_tie_repairs", &context).unwrap().into_iter().filter(|(f, _)| f == family).count()
        };
        assert_eq!(family(POINTERS, BOTH), 1);
        assert_eq!(family(UPDATE, SELF_SPLIT), 1);
    }
}
