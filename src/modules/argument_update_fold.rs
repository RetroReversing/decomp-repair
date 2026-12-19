//! Rust-only repair: a call argument built by updating locals in place just before the call, folded into one fresh
//! local set once, which the call and the later reads of the old value use.
//!
//! ```text
//! dz >>= 3;                               {
//! sz += dz;                          ->       s32 arg_dz = sz + (dz >> 3);
//! dz = sz;                                    r = angle(x, arg_dz);
//! r = angle(x, dz);                           d = arg_dz * arg_dz;
//! d = dz * dz;                                ...
//! ...                                     }
//! ```
//!
//! Why: GCC 2.7.2's first scheduler (`sched.c`, `adjust_priority`) gives an insn that sets a pseudo set exactly once,
//! and live, the highest priority in its block (`birthing_insn_p`). Updates in place set a local several times, so its
//! `sra`/`addu` stay at priority 1 and tie with the argument registers' moves. Ties go to the insn emitted last, which
//! is the `$a0` move: it lands after the arithmetic. The target sets `$a0` first, which only happens when the
//! arithmetic outranks the move, that is, when every value it computes is set once. A fresh local and the expression's
//! own temporaries are. On a 978-instruction N64 actor update (SN GCC 2.7.2 build 0001, `-G0 -mips3 -O2`) this took the
//! last three misplaced instructions before a call from 60 to 0. Folding only the last step (`sum = sz + dz` after
//! `dz >>= 3`) stayed at 60, and copying the fresh local back to the old names cost 75: the run has to go.
//!
//! Safe by construction: only a run of plain assignments (`v = e;`, `v op= e;`) over locals, with no calls, memory
//! writes or increments, immediately before the call, outside any loop, in a function with no `goto` and with no `&v`
//! of the run's locals. The fold is a symbolic evaluation of the run. A local the run changed is read as the fresh
//! local until its next plain assignment at the same level. A child is offered only when no read of a run local
//! would see a different value: one that needs another value is declined.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "argument_update_fold",
    families: &["argument_update_fold"],
    needs: &["source", "name"],
    order: 1003,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "argument_update_fold";
const LIMIT: usize = 6;
const KEYWORDS: &[&str] = &[
    "if", "for", "while", "switch", "return", "sizeof", "do", "else", "case", "goto", "break", "continue", "default",
];
const TYPE_WORDS: &[&str] = &[
    "const", "volatile", "unsigned", "signed", "struct", "union", "enum", "static", "register", "char", "short", "int",
    "long", "float", "double", "void",
];
const OPS: &[&str] = &["<<=", ">>=", "+=", "-=", "*=", "&=", "|=", "^=", "="];
type S = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(ident_char) && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// Identifier tokens of `text` with their offsets.
fn idents(text: &[char]) -> Vec<(usize, String)> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if ident_char(text[i]) && (i == 0 || !ident_char(text[i - 1])) {
            let n = text[i..].iter().take_while(|&&c| ident_char(c)).count();
            let w = st(&text[i..i + n]);
            if !w.starts_with(|c: char| c.is_ascii_digit()) {
                out.push((i, w));
            }
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// A right-hand side the fold may copy: identifiers, numbers, casts and arithmetic; no calls, subscripts, members,
/// assignments or increments.
fn plain_expression(e: &str) -> bool {
    if e.trim().is_empty() || e.contains("++") || e.contains("--") || e.contains('[') || e.contains('.') || e.contains("->") {
        return false;
    }
    if !e.chars().all(|c| ident_char(c) || " \t\n()+-*/%&|^<>~!".contains(c)) {
        return false;
    }
    // no call: an identifier directly followed by `(` that is not a type word in a cast
    let chars: S = e.chars().collect();
    for (at, w) in idents(&chars) {
        let mut j = at + w.len();
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        if j < chars.len() && chars[j] == '(' && !TYPE_WORDS.contains(&w.as_str()) {
            return false;
        }
    }
    true
}

/// `v op= e;` / `v = e;` → `(v, op, e)`.
fn assignment(stmt: &str) -> Option<(String, String, String)> {
    let s = stmt.trim();
    let n = s.chars().take_while(|&c| ident_char(c)).count();
    let v = &s[..n];
    if !is_ident(v) || KEYWORDS.contains(&v) || TYPE_WORDS.contains(&v) {
        return None;
    }
    let rest = s[n..].trim_start();
    for op in OPS {
        if let Some(e) = rest.strip_prefix(op) {
            if *op == "=" && e.starts_with('=') {
                return None;
            }
            return plain_expression(e).then(|| (v.to_string(), op.to_string(), e.trim().to_string()));
        }
    }
    None
}

/// `e` with each identifier that has a value in `vals` replaced by that value (parenthesised unless it is an atom).
fn substitute(e: &str, vals: &[(String, String)]) -> String {
    let chars: S = e.chars().collect();
    let mut out = String::new();
    let mut last = 0;
    for (at, w) in idents(&chars) {
        if let Some((_, v)) = vals.iter().find(|(n, _)| *n == w) {
            out.push_str(&st(&chars[last..at]));
            out.push_str(&wrap(v));
            last = at + w.len();
        }
    }
    out.push_str(&st(&chars[last..]));
    out
}

fn wrap(v: &str) -> String {
    let t = v.trim();
    if is_ident(t) || t.chars().all(|c| c.is_ascii_alphanumeric()) || enclosed(t) {
        t.to_string()
    } else {
        format!("({t})")
    }
}

/// Is `t` one parenthesised group, `( ... )` whose first `(` closes at the end?
fn enclosed(t: &str) -> bool {
    let c: Vec<char> = t.chars().collect();
    if c.first() != Some(&'(') || c.last() != Some(&')') {
        return false;
    }
    let mut depth = 0;
    for (i, &ch) in c.iter().enumerate() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                return i == c.len() - 1;
            }
        }
    }
    false
}

/// The statement boundaries around `at`: the offset just after the previous `;`, `{` or `}` at paren depth 0.
fn statement_start(body: &[char], at: usize) -> usize {
    let mut depth = 0i32;
    let mut i = at;
    while i > 0 {
        let c = body[i - 1];
        match c {
            ')' => depth += 1,
            '(' => depth -= 1,
            ';' | '{' | '}' if depth <= 0 => return i,
            _ => {}
        }
        i -= 1;
    }
    0
}

/// Is there a statement label (`name:` at a statement start, not `case`/`default`) at or after `from`?
fn label_after(body: &[char], from: usize) -> bool {
    idents(body).into_iter().any(|(at, w)| {
        if at < from || w == "case" || w == "default" {
            return false;
        }
        let s = statement_start(body, at);
        let rest = st(&body[at + w.len()..]);
        let rest = rest.trim_start();
        st(&body[s..at]).trim().is_empty() && rest.starts_with(':') && !rest.starts_with("::")
    })
}

/// Offsets of the `{` of every block that encloses `at`.
fn enclosing_blocks(body: &[char], at: usize) -> Vec<usize> {
    let mut stack = vec![];
    for (i, &c) in body.iter().enumerate().take(at) {
        if c == '{' {
            stack.push(i);
        } else if c == '}' {
            stack.pop();
        }
    }
    stack
}

fn matching_close(body: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, &c) in body.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Is the block opened at `open` the body of a loop (its header names `for`, `while` or `do`)?
fn loop_block(body: &[char], open: usize) -> bool {
    let start = statement_start(body, open);
    let head = st(&body[start..open]);
    let words: Vec<String> = idents(&head.chars().collect::<S>()).into_iter().map(|x| x.1).collect();
    words.iter().any(|w| w == "for" || w == "while" || w == "do")
}

fn depth_at(body: &[char], at: usize) -> usize {
    enclosing_blocks(body, at).len()
}

/// One site: the run `[run_start, run_end)`, the fresh local's declaration and where it goes, and the reads to rename.
struct Site {
    run_start: usize,
    run_end: usize,
    /// Where the fresh declaration goes, and whether that opens a block of its own that closes at `scope_end`.
    decl_at: usize,
    own_block: bool,
    scope_end: usize,
    decl: String,
    renames: Vec<(usize, usize)>,
    fresh: String,
}

fn declared_type(body: &[char], v: &str) -> Option<String> {
    // `T v;`, `T v = ...;`, `T a, v;`: the words before the declarator, at a statement start
    for (at, w) in idents(body) {
        if w != v {
            continue;
        }
        let start = statement_start(body, at);
        let head = st(&body[start..at]);
        let head = head.trim();
        let head = head.split(',').next().unwrap_or("").trim();
        let words: Vec<&str> = head.split_whitespace().collect();
        if words.is_empty() || head.contains('=') || head.contains('(') || head.contains('*') {
            continue;
        }
        let last = *words.last().unwrap();
        if words.iter().all(|w| is_ident(w)) && !KEYWORDS.contains(&last) {
            // `T a, v`: the type is what precedes the first declarator
            let ty: Vec<&str> = if st(&body[start..at]).contains(',') { words[..words.len() - 1].to_vec() } else { words };
            if !ty.is_empty() {
                return Some(ty.join(" "));
            }
        }
    }
    None
}

fn fresh_name(clean: &[char], v: &str) -> Option<String> {
    let taken: Vec<String> = idents(clean).into_iter().map(|x| x.1).collect();
    ["arg_", "folded_"].iter().map(|p| format!("{p}{v}")).find(|n| !taken.contains(n))
}

fn site(body: &[char], clean_all: &[char], call_at: usize, arg: &str) -> Option<Site> {
    // the statement holding the call; a declaration opening a bare block counts as that block's statement
    let stmt_start = statement_start(body, call_at);
    let mut run_end = stmt_start;
    let mut decl_block: Option<usize> = None;
    if stmt_start > 0 && body[stmt_start - 1] == '{' {
        let open = stmt_start - 1;
        let header_start = statement_start(body, open);
        if !st(&body[header_start..open]).trim().is_empty() {
            return None; // an if/loop block: the run would not be straight-line before it
        }
        decl_block = Some(open);
        run_end = header_start;
    }
    // the run: whole statements before run_end, each a plain assignment
    let mut stmts: Vec<(usize, usize, (String, String, String))> = vec![];
    let mut end = run_end;
    loop {
        let mut k = end;
        while k > 0 && body[k - 1].is_whitespace() {
            k -= 1;
        }
        if k == 0 || body[k - 1] != ';' {
            break;
        }
        let s = statement_start(body, k - 1);
        let Some(a) = assignment(&st(&body[s..k - 1])) else { break };
        stmts.push((s, k, a));
        end = s;
    }
    stmts.reverse();
    // each statement starts at its first character, not at the blanks after the previous one
    for st_ in stmts.iter_mut() {
        while st_.0 < st_.1 && body[st_.0].is_whitespace() {
            st_.0 += 1;
        }
    }
    if stmts.len() < 2 || !stmts.iter().any(|(_, _, a)| a.0 == arg) {
        return None;
    }
    let run_start = stmts[0].0;
    let run_end = stmts.last().unwrap().1;
    // not inside a loop, no goto, no address taken
    if enclosing_blocks(body, run_start).iter().any(|&b| loop_block(body, b)) {
        return None;
    }
    let all = st(body);
    // a jump only matters at or after the run: a label there can be reached around it, and a goto there can go
    // back before it (a function whose draft has gotos earlier keeps its straight line here)
    if idents(body).iter().any(|x| x.0 >= run_start && x.1 == "goto") || label_after(body, run_start) {
        return None;
    }
    // symbolic evaluation
    let mut vals: Vec<(String, String)> = vec![];
    for (_, _, (v, op, e)) in &stmts {
        let e2 = substitute(e, &vals);
        let cur = vals.iter().find(|x| x.0 == *v).map_or(v.clone(), |x| x.1.clone());
        let new = if op == "=" { e2 } else { format!("{} {} {}", wrap(&cur), &op[..op.len() - 1], wrap(&e2)) };
        match vals.iter_mut().find(|x| x.0 == *v) {
            Some(x) => x.1 = new,
            None => vals.push((v.clone(), new)),
        }
    }
    let mut value = vals.iter().find(|x| x.0 == arg)?.1.trim().to_string();
    while enclosed(&value) {
        value = value[1..value.len() - 1].trim().to_string();
    }
    for x in vals.iter_mut() {
        let mut v = x.1.trim().to_string();
        while enclosed(&v) {
            v = v[1..v.len() - 1].trim().to_string();
        }
        x.1 = v;
    }
    for (v, _) in &vals {
        if all.contains(&format!("&{v}")) || all.contains(&format!("& {v}")) {
            return None;
        }
    }
    let ty = declared_type(body, arg)?;
    let fresh = fresh_name(clean_all, arg)?;
    // where the fresh local lives
    let (decl_at, own_block, scope_end) = match decl_block {
        Some(open) => (open + 1, false, matching_close(body, open)?),
        None => {
            let blocks = enclosing_blocks(body, run_start);
            let close = match blocks.last() {
                Some(&b) => matching_close(body, b)?,
                None => body.len(),
            };
            (run_start, true, close)
        }
    };
    // reads after the run: each run local is the fresh value (when its final value is the argument's) until its next
    // plain assignment at the scope's own level; anything else declines
    let scope_depth = if own_block { depth_at(body, run_start) } else { depth_at(body, decl_at) };
    let mut renames: Vec<(usize, usize)> = vec![];
    for (v, final_value) in &vals {
        let same = *final_value == value;
        let toks: Vec<(usize, String)> = idents(body).into_iter().filter(|x| x.0 >= run_end && x.1 == *v).collect();
        for (at, _) in toks {
            let s = statement_start(body, at);
            let lead = st(&body[s..at]).trim().is_empty();
            let after = st(&body[at + v.len()..]);
            let rest = after.trim_start();
            let before = st(&body[s..at]);
            let increments = rest.starts_with("++") || rest.starts_with("--") || before.trim_end().ends_with("++")
                || before.trim_end().ends_with("--");
            let plain = rest.starts_with('=') && !rest.starts_with("==");
            let compound = OPS.iter().any(|op| *op != "=" && rest.starts_with(op));
            if plain || compound || increments {
                if !(plain && lead) || at > scope_end || depth_at(body, at) != scope_depth {
                    return None; // written where the fresh local does not stand for it
                }
                // the right-hand side still reads the folded value
                let semi = (at..body.len()).find(|&k| body[k] == ';')?;
                for (rat, rw) in idents(&body[at + v.len()..semi]) {
                    if rw == *v {
                        if !same {
                            return None;
                        }
                        renames.push((at + v.len() + rat, v.len()));
                    }
                }
                break;
            }
            if at > scope_end || !same {
                return None;
            }
            renames.push((at, v.len()));
        }
    }
    // the call's own argument
    let decl = format!("{ty} {fresh} = {value};");
    Some(Site { run_start, run_end, decl_at, own_block, scope_end, decl, renames, fresh })
}

/// The start of the line holding `at`, when only blanks precede `at` on it; otherwise `at`.
fn out_line_start(body: &[char], at: usize) -> usize {
    let ls = body[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    if body[ls..at].iter().all(|c| c.is_whitespace()) { ls } else { at }
}

fn build(source: &[char], opening: usize, end: usize, site: &Site) -> S {
    let body: S = source[opening + 1..end].to_vec();
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for &(at, n) in &site.renames {
        edits.push((at, at + n, site.fresh.clone()));
    }
    // the run goes; its trailing newline and indent go with it
    let mut run_to = site.run_end;
    while run_to < body.len() && body[run_to] == ' ' {
        run_to += 1;
    }
    if run_to < body.len() && body[run_to] == '\n' {
        run_to += 1;
    }
    let indent: String = {
        let line_start = body[..site.run_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        st(&body[line_start..site.run_start])
    };
    if site.own_block {
        edits.push((site.run_start, run_to, format!("{{\n{indent}    {}\n", site.decl)));
        // the block closes on a line of its own, before the enclosing block's closing line
        let line = out_line_start(&body, site.scope_end);
        edits.push((line, line, format!("{indent}}}\n")));
    } else {
        edits.push((out_line_start(&body, site.run_start), run_to, String::new()));
        let inner = format!("{indent}    ");
        edits.push((site.decl_at, site.decl_at, format!("\n{inner}{}", site.decl)));
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out_body = body;
    for (a, b, text) in edits {
        out_body.splice(a..b, text.chars());
    }
    let mut out = source[..opening + 1].to_vec();
    out.extend(out_body);
    out.extend_from_slice(&source[end..]);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi_c = hi.min(clean.len());
    let Some(opening) = (lo..hi_c).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(close) = matching_close(&clean, opening) else { return vec![] };
    let hi = close;
    let body: S = clean[opening + 1..close].to_vec();
    let mut out: Vec<(S, S)> = vec![];
    let mut seen: Vec<usize> = vec![];
    for (at, w) in idents(&body) {
        if out.len() >= LIMIT {
            break;
        }
        if KEYWORDS.contains(&w.as_str()) || TYPE_WORDS.contains(&w.as_str()) {
            continue;
        }
        let mut j = at + w.len();
        while j < body.len() && body[j].is_whitespace() {
            j += 1;
        }
        if j >= body.len() || body[j] != '(' {
            continue;
        }
        // the call's arguments at depth 1
        let mut depth = 0;
        let mut args: Vec<(usize, usize)> = vec![];
        let mut arg_start = j + 1;
        let mut k = j;
        while k < body.len() {
            match body[k] {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        args.push((arg_start, k));
                        break;
                    }
                }
                ',' if depth == 1 => {
                    args.push((arg_start, k));
                    arg_start = k + 1;
                }
                _ => {}
            }
            k += 1;
        }
        for (a, b) in args {
            let text = st(&body[a..b]);
            let arg = text.trim();
            if !is_ident(arg) {
                continue;
            }
            let Some(mut s) = site(&body, &clean, at, arg) else { continue };
            if seen.contains(&s.run_start) {
                continue;
            }
            seen.push(s.run_start);
            // the argument itself reads the fresh local
            let arg_at = a + text.find(arg).unwrap();
            if !s.renames.iter().any(|r| r.0 == arg_at) {
                s.renames.push((arg_at, arg.len()));
            }
            out.push((cs(FAMILY), build(source, opening, hi, &s)));
        }
    }
    out.into_iter().filter(|i| i.1 != source).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "argument_update_fold.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    const DECL: &str = "s32 angle(s32 x, s32 z);\nvoid f(s32 x, s32 a, s32 sz) {\n    s32 dz;\n    s32 d;\n\n    dz = a - 0x80;\n    dz >>= 3;\n    sz += dz;\n    dz = sz;\n    {\n        s32 r = angle(x, dz);\n\n        d = dz * dz;\n        dz = r;\n    }\n    out(d, dz);\n}\n";

    #[test]
    fn folds_the_run_into_the_blocks_first_declaration() {
        let k = kids(DECL);
        assert_eq!(k.len(), 1, "{k:#?}");
        let want = "s32 angle(s32 x, s32 z);\nvoid f(s32 x, s32 a, s32 sz) {\n    s32 dz;\n    s32 d;\n\n    {\n        s32 arg_dz = sz + ((a - 0x80) >> 3);\n        s32 r = angle(x, arg_dz);\n\n        d = arg_dz * arg_dz;\n        dz = r;\n    }\n    out(d, dz);\n}\n";
        assert_eq!(k[0], want);
    }

    #[test]
    fn folds_a_statement_call_into_a_block_of_its_own() {
        let src = "void f(s32 x, s32 a) {\n    s32 dz;\n    s32 r;\n\n    dz = a;\n    dz += 7;\n    r = angle(x, dz);\n    use(r);\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:#?}");
        let want = "void f(s32 x, s32 a) {\n    s32 dz;\n    s32 r;\n\n    {\n        s32 arg_dz = a + 7;\n    r = angle(x, arg_dz);\n    use(r);\n    }\n}\n";
        assert_eq!(k[0], want);
        assert!(!k[0].contains("dz += 7"), "{}", k[0]);
    }

    #[test]
    fn declines_unsafe_runs() {
        // a read of another run local whose value is not the argument's
        let other = DECL.replace("    out(d, dz);\n", "    out(d, sz);\n").replace("dz = sz;", "dz = sz + 1;");
        assert!(kids(&other).is_empty(), "{:#?}", kids(&other));
        // inside a loop
        let looped = DECL.replace("    dz = a - 0x80;\n", "    while (a) {\n    dz = a - 0x80;\n").replace("    out(d, dz);\n", "    }\n    out(d, dz);\n");
        assert!(kids(&looped).is_empty(), "{:#?}", kids(&looped));
        // a call in the run, an address taken, a goto
        let call = DECL.replace("dz >>= 3;", "dz >>= g(3);");
        assert!(kids(&call).iter().all(|k| k.contains("dz >>= g(3)")), "{:#?}", kids(&call));
        let addr = DECL.replace("    out(d, dz);\n", "    out(d, dz);\n    take(&dz);\n");
        assert!(kids(&addr).is_empty(), "{:#?}", kids(&addr));
        let jump = DECL.replace("    out(d, dz);\n", "    goto end;\nend:\n    out(d, dz);\n");
        assert!(kids(&jump).is_empty(), "{:#?}", kids(&jump));
        let label = DECL.replace("    out(d, dz);\n", "end:\n    out(d, dz);\n");
        assert!(kids(&label).is_empty(), "{:#?}", kids(&label));
        // a goto and its label wholly before the run leave it straight-line
        let early = DECL.replace("    dz = a - 0x80;\n", "    if (a) goto skip;\n    a = 1;\nskip:\n    dz = a - 0x80;\n");
        assert_eq!(kids(&early).len(), 1, "{:#?}", kids(&early));
        // a conditional reassignment before a later read
        let cond = DECL.replace("        dz = r;\n", "        if (r) dz = r;\n");
        assert!(kids(&cond).is_empty(), "{:#?}", kids(&cond));
    }

    #[test]
    fn needs_a_run_of_two_and_the_argument_in_it() {
        let one = "void f(s32 x, s32 a) {\n    s32 dz;\n\n    dz = a;\n    angle(x, dz);\n}\n";
        assert!(kids(one).is_empty(), "{:#?}", kids(one));
        let unrelated = "void f(s32 x, s32 a) {\n    s32 dz;\n    s32 q;\n\n    dz = a;\n    q = a;\n    q += 1;\n    angle(x, dz);\n    use(q);\n}\n";
        assert!(kids(unrelated).iter().all(|k| k.contains("dz")), "{:#?}", kids(unrelated));
    }
}
