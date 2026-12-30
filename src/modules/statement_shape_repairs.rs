//! Rust-only repair: statement shapes found matching a 1384-instruction N64 car-steering function (KMC GCC 2.7.2
//! `-O1 -fexpensive-optimizations -fforce-mem`), each a step no library child produced (before -> after scores).
//!
//! - `index_first_address_sum`: `&p->f[i]` written `((__typeof__(&(p->f)[0])) ((i) * sizeof((p->f)[0]) + (u32) (p->f)))`.
//!   With `-fforce-mem` the pointer field is loaded into a register before the sum, and optabs.c then keeps
//!   `addu $d, $base, $prod`; the target's `addu $d, $prod, $base` (and the allocation that follows) comes from a sum
//!   written index first (979 -> 454 over the twenty sites of one function's two path tables, one child per base).
//! - `local_index_inline`: `k = E; a = T[k]; b = U[k];` with `k` dead after, written with `E` at each use, cast to `k`'s
//!   type (`T[(s32) r]`): cse shares the conversion and the copy into the user variable's pseudo is gone (284 -> 274).
//!   The same for a local read once into a condition (`key = T[i][j]; if (key < 300.0f && key > 100.0f)`): a memory
//!   read in each conjunct keeps fold from merging the tests into one branch-free `&` (18179 -> 13709).
//! - `compound_product_step`, `minus_step`: `v = A * B;` as `v = A; v *= B;` and `v = A - B;` as `v = A; v -= B;`
//!   (the conversion and the product share `v`'s register, 274 -> 259; the narrow `s16` difference loaded first,
//!   8984 -> 8769); `minus_operand_first`: `v = A - B;` as `v = -(B) + A;`, which expands `B` first (8769 -> 8564).
//! - `call_arg_sum_steps`: `v = f(A + B);` as `v = A; v += B; v = f(v);` (`sqrtf`'s argument built in the
//!   argument register, 434 -> 284 with the preceding sum steps).
//! - `copy_use_fence`: after a copy `d = s;` whose source is read again before it dies, the next statement in a
//!   one-shot `do { } while (0);`: local-alloc.c `optimize_reg_copy_1` (under `-fexpensive-optimizations`) replaces
//!   the later reads of `s` with `d` up to `s`'s death and stops at a loop note, so the fence keeps the target's
//!   `swc1 $f22` of the source where the unfenced copy stored the copy's GPR (494 -> 284). Scaffolding.
//! - `switch_tail_into_cases`: `switch (x) { case 1: n = E1; break; ... } S1; S2;` (each case only setting `n`) with the
//!   statements after the switch written into every case with `n` replaced by that case's value: the target's case
//!   arms each load the field and jump to one cross-jumped tail (28994 -> 24134).
//! - `extern_volatile_global`: an `extern` hardware register a comparison reads, or one read and written across a loop, declared
//!   `volatile`: combine cannot fold the load into the comparison's zero-extension (`lhu; andi; li; bne`, 2924 -> 2649),
//!   and under IDO 7.1 `-O2` a loop-hoisted global address stays in its saved register for exit-block stores instead of
//!   reloading via `lui $at; sw %lo($at)` (300 -> 0 on `allocFromImgBlocks`).
//! - `disjoint_local_merge`: two float locals whose texts do not overlap (every mention of the first before the
//!   second's first assignment) written as one: one pseudo with both live ranges' references, which global.c ranks
//!   first (iz/d/ang in one variable took `$f20`; 24194 -> 23639 and the FP order after it).
use super::csource::{blank, find, unbraced_body};
use super::integer_repair_support::edit;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "statement_shape_repairs",
    families: &[
        "index_first_address_sum",
        "local_index_inline",
        "compound_product_step",
        "minus_step",
        "minus_operand_first",
        "call_arg_sum_steps",
        "copy_use_fence",
        "switch_tail_into_cases",
        "extern_volatile_global",
        "disjoint_local_merge",
    ],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 16;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn close_of(clean: &[char], open: usize, hi: usize) -> Option<usize> {
    let (a, b) = match clean.get(open) {
        Some('(') => ('(', ')'),
        Some('{') => ('{', '}'),
        Some('[') => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().take(hi).skip(open) {
        if ch == a {
            depth += 1;
        } else if ch == b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip_ws(clean: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word_at(clean: &[char], i: usize, w: &str) -> bool {
    let wc: Vec<char> = w.chars().collect();
    i + wc.len() <= clean.len()
        && clean[i..i + wc.len()] == wc[..]
        && (i == 0 || !is_ident(clean[i - 1]))
        && clean.get(i + wc.len()).map_or(true, |&c| !is_ident(c))
}

fn body(source: &[char], clean: &[char], name: &[char]) -> Option<(usize, usize)> {
    let (fstart, fend) = find(source, name)?;
    let m = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*\{{", s(name))).search(&clean[..fend.min(clean.len())], fstart)?;
    let open = m[1]? - 1;
    let close = close_of(clean, open, clean.len())?;
    Some((open + 1, close))
}

/// Whole-word positions of `name` in `clean[lo..hi]`, not member names (`.x`, `->x`).
fn mentions(clean: &[char], name: &str, lo: usize, hi: usize) -> Vec<usize> {
    let nc: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = lo;
    while i + nc.len() <= hi {
        if clean[i..i + nc.len()] == nc[..]
            && (i == 0 || (!is_ident(clean[i - 1]) && clean[i - 1] != '.' && !(clean[i - 1] == '>' && i >= 2 && clean[i - 2] == '-')))
            && clean.get(i + nc.len()).map_or(true, |&c| !is_ident(c))
        {
            out.push(i);
            i += nc.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the mention at `at` is a plain assignment `name = ...` (not `==`).
fn assigns_at(clean: &[char], at: usize, len: usize) -> bool {
    let j = skip_ws(clean, at + len, clean.len());
    clean.get(j) == Some(&'=') && clean.get(j + 1) != Some(&'=')
}

/// The plain statements `(start, end)` (end one past `;`) of every block: `x = ...;`, `f(...);`.
/// Compound statements are skipped over but their blocks are visited too.
fn simple_statements(clean: &[char], lo: usize, hi: usize) -> Vec<Vec<(usize, usize)>> {
    let mut blocks = vec![];
    let mut stack = vec![(lo, hi)];
    while let Some((a, b)) = stack.pop() {
        let mut run = vec![];
        let mut i = skip_ws(clean, a, b);
        while i < b {
            let c = clean[i];
            if c == '{' {
                let Some(e) = close_of(clean, i, b + 1) else { break };
                stack.push((i + 1, e));
                if !run.is_empty() {
                    blocks.push(std::mem::take(&mut run));
                }
                i = skip_ws(clean, e + 1, b);
                continue;
            }
            let kw = ["if", "for", "while", "switch", "do", "else", "case", "default", "return", "goto", "break", "continue"]
                .iter()
                .find(|k| word_at(clean, i, k))
                .copied();
            if let Some(k) = kw {
                if !run.is_empty() {
                    blocks.push(std::mem::take(&mut run));
                }
                let mut j = i + k.len();
                if ["if", "for", "while", "switch"].contains(&k) {
                    let po = skip_ws(clean, j, b);
                    let Some(pc) = close_of(clean, po, b) else { break };
                    j = pc + 1;
                } else if k == "case" || k == "default" {
                    while j < b && clean[j] != ':' {
                        j += 1;
                    }
                    i = skip_ws(clean, j + 1, b);
                    continue;
                } else if ["return", "goto", "break", "continue"].contains(&k) {
                    while j < b && clean[j] != ';' {
                        j += 1;
                    }
                    i = skip_ws(clean, j + 1, b);
                    continue;
                }
                i = skip_ws(clean, j, b);
                continue;
            }
            // a declaration or a plain statement up to its `;` at depth 0
            let mut j = i;
            let mut depth = 0i64;
            while j < b {
                match clean[j] {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    '{' if depth == 0 => break,
                    ';' if depth == 0 => break,
                    _ => {}
                }
                j += 1;
            }
            if j >= b || clean[j] != ';' {
                i = j;
                continue;
            }
            run.push((i, j + 1));
            i = skip_ws(clean, j + 1, b);
        }
        if !run.is_empty() {
            blocks.push(run);
        }
    }
    blocks
}

/// `v = rhs;` statement parts: (v, rhs start, rhs end) in `clean`.
fn assignment(clean: &[char], st: (usize, usize)) -> Option<(String, usize, usize)> {
    let m = re(r"([A-Za-z_]\w*)[ \t\n]*=(?!=)[ \t\n]*").match_at(clean, st.0)?;
    let (a, b) = (m[2]?, m[3]?);
    let v = s(&clean[a..b]);
    if ["return", "case", "else", "goto"].contains(&v.as_str()) {
        return None;
    }
    let rs = m[1]?;
    let mut re_ = st.1 - 1;
    while re_ > rs && clean[re_ - 1].is_whitespace() {
        re_ -= 1;
    }
    Some((v, rs, re_))
}

fn pure(expr: &str) -> bool {
    const TYPES: [&str; 10] = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "f64", "int", "float"];
    let ec = cs(expr);
    let mut i = 0;
    let call = re(r"([A-Za-z_]\w*)\s*\(");
    while let Some(m) = call.search(&ec, i) {
        let w = s(&ec[m[2].unwrap()..m[3].unwrap()]);
        if !TYPES.contains(&w.as_str()) && w != "sizeof" {
            return false;
        }
        i = m[1].unwrap();
    }
    !expr.contains("++") && !expr.contains("--") && re(r"[^=!<>]=[^=]").search(&ec, 0).is_none()
}

/// Declared type of local `v` in the function's text (`T v;` / `T a, v;`), as written.
fn declared_type(clean: &[char], lo: usize, hi: usize, v: &str) -> Option<String> {
    let rx = re(&format!(r"(?m)^\s*((?:unsigned\s+|signed\s+|volatile\s+|const\s+)*[A-Za-z_]\w*(?:\s*\*+)?)\s+(?:[A-Za-z_]\w*\s*,\s*)*{v}\s*[,;=]"));
    let m = rx.search(&clean[..hi], lo)?;
    let t = s(&clean[m[2]?..m[3]?]);
    if ["return", "else", "goto", "case"].contains(&t.trim()) {
        return None;
    }
    Some(t.trim().to_string())
}

fn index_first(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    // `&base[index]` where base is a member access (`p->f`, `p.f`)
    let rx = re(r"(?&)\s*([A-Za-z_]\w*(?:\s*(?:->|\.)\s*[A-Za-z_]\w*)+)\s*\[");
    let mut by_base: Vec<(String, Vec<(usize, usize, Text)>)> = vec![];
    let mut at = lo;
    while let Some(m) = rx.search(&clean[..hi], at) {
        at = m[1].unwrap();
        let base = s(&clean[m[2].unwrap()..m[3].unwrap()]).split_whitespace().collect::<String>();
        let ob = m[1].unwrap() - 1;
        let Some(cb) = close_of(clean, ob, hi) else { continue };
        // nothing may follow the subscript (`&p->f[i].x` takes a member)
        let after = skip_ws(clean, cb + 1, hi);
        if matches!(clean.get(after), Some('.') | Some('[')) || (clean.get(after) == Some(&'-') && clean.get(after + 1) == Some(&'>')) {
            continue;
        }
        let index = s(&source[ob + 1..cb]).trim().to_string();
        let text = format!("((__typeof__(&({base})[0])) (({index}) * sizeof(({base})[0]) + (u32) ({base})))");
        let e = (m[0].unwrap(), cb + 1, cs(&text));
        match by_base.iter_mut().find(|(b, _)| *b == base) {
            Some((_, v)) => v.push(e),
            None => by_base.push((base, vec![e])),
        }
    }
    let mut out = vec![];
    let mut all = vec![];
    for (_, edits) in &by_base {
        all.extend(edits.iter().cloned());
        if out.len() < LIMIT {
            out.push((cs("index_first_address_sum"), edit(source, edits)));
        }
    }
    if by_base.len() > 1 {
        out.push((cs("index_first_address_sum"), edit(source, &all)));
    }
    out
}

fn local_inline(source: &[char], clean: &[char], lo: usize, hi: usize, blocks: &[Vec<(usize, usize)>]) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for run in blocks {
        for (k, &st) in run.iter().enumerate() {
            let Some((v, rs, re_)) = assignment(clean, st) else { continue };
            let expr = s(&source[rs..re_]).trim().to_string();
            if unbraced_body(clean, st.0) || !pure(&expr) || mentions(clean, &v, rs, re_).len() > 0 {
                continue;
            }
            let Some(ty) = declared_type(clean, lo, hi, &v) else { continue };
            // the uses: in the statements that follow (a plain run or the condition of the next `if`), then dead
            let mut uses = mentions(clean, &v, st.1, hi);
            if let Some(k2) = uses.iter().position(|&u| assigns_at(clean, u, v.len())) {
                uses.truncate(k2);
            }
            if uses.len() < 2 {
                continue;
            }
            // the span the uses cover must end before the next statement that assigns an identifier of `expr`
            let last = *uses.last().unwrap();
            // the uses sit in the next few statements of the run, or in the next `if`'s condition
            let following: Vec<(usize, usize)> = run[k + 1..].iter().take(4).copied().collect();
            let in_run = uses.iter().all(|&u| following.iter().any(|&(a, b)| a <= u && u < b));
            let mut in_if = false;
            let nxt = skip_ws(clean, st.1, hi);
            if word_at(clean, nxt, "if") {
                let po = skip_ws(clean, nxt + 2, hi);
                if let Some(pc) = close_of(clean, po, hi) {
                    in_if = uses.iter().all(|&u| po < u && u < pc);
                }
            }
            if !in_run && !in_if {
                continue;
            }
            let span_end = last + v.len();
            let idents: Vec<String> = re(r"[A-Za-z_]\w*").search(&cs(&expr), 0).map(|_| {
                let mut v = vec![];
                let ec = cs(&expr);
                let mut i = 0;
                while let Some(m) = re(r"[A-Za-z_]\w*").search(&ec, i) {
                    v.push(s(&ec[m[0].unwrap()..m[1].unwrap()]));
                    i = m[1].unwrap();
                }
                v
            }).unwrap_or_default();
            if idents.iter().any(|w| mentions(clean, w, st.1, span_end).iter().any(|&p| assigns_at(clean, p, w.len()))) {
                continue;
            }
            let memory = expr.contains('[') || expr.contains("->") || expr.contains('*');
            if memory && has_call(clean, st.1, span_end) {
                continue;
            }
            let mut edits: Vec<(usize, usize, Text)> = vec![(st.0, st.1, vec![])];
            let rep = if memory || ty == "f32" { format!("({expr})") } else { format!("({ty}) {expr}") };
            for &u in &uses {
                edits.push((u, u + v.len(), cs(&rep)));
            }
            if out.len() < LIMIT {
                out.push((cs("local_index_inline"), edit(source, &edits)));
            }
        }
    }
    out
}

/// Whether `clean[lo..hi]` calls a function (a name before `(` that is not a keyword or a type in a cast).
fn has_call(clean: &[char], lo: usize, hi: usize) -> bool {
    const SKIP: [&str; 16] = ["if", "while", "for", "switch", "return", "sizeof", "s8", "u8", "s16", "u16", "s32", "u32", "f32", "f64", "int", "float"];
    let rx = re(r"([A-Za-z_]\w*)\s*\(");
    let mut i = lo;
    while let Some(m) = rx.search(&clean[..hi], i) {
        let w = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        if !SKIP.contains(&w.as_str()) {
            return true;
        }
        i = m[1].unwrap();
    }
    false
}

/// The top-level binary `op` of `expr` (one occurrence, two non-empty sides), as (left, right).
fn split_binary(expr: &[char], op: char) -> Option<(usize, usize)> {
    const TYPES: [&str; 10] = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "f64", "int", "float"];
    let (mut depth, mut found, mut prev_operand) = (0i64, None, false);
    let mut opens: Vec<usize> = vec![];
    let mut skip = false;
    for (i, &c) in expr.iter().enumerate() {
        if skip {
            skip = false;
            continue;
        }
        if c == '-' && expr.get(i + 1) == Some(&'>') {
            skip = true;
            prev_operand = false;
            continue;
        }
        match c {
            '(' | '[' => {
                depth += 1;
                opens.push(i);
                prev_operand = false;
            }
            ')' | ']' => {
                depth -= 1;
                let o = opens.pop().unwrap_or(i);
                // a cast's `)` is followed by an operand, not an operator: `(f32) -x` is unary
                let inner: String = expr[o + 1..i].iter().filter(|c| !c.is_whitespace() && **c != '*').collect();
                prev_operand = !(c == ')' && TYPES.contains(&inner.as_str()));
            }
            '?' | '=' | ',' | '<' | '>' if depth == 0 => return None,
            '|' | '&' if depth == 0 && expr.get(i + 1) == Some(&c) => return None,
            _ if c == op && depth == 0 && prev_operand => {
                if expr.get(i + 1) == Some(&c) || expr.get(i + 1) == Some(&'=') {
                    return None;
                }
                if found.is_some() {
                    return None;
                }
                found = Some(i);
                prev_operand = false;
            }
            '+' | '-' | '*' | '/' if depth == 0 => {
                if op == '*' && prev_operand {
                    return None; // a product whose top level also adds or divides
                }
                prev_operand = false;
            }
            _ if c.is_whitespace() => {}
            _ => prev_operand = is_ident(c) || c == '.',
        }
    }
    let f = found?;
    if expr[..f].iter().all(|c| c.is_whitespace()) || expr[f + 1..].iter().all(|c| c.is_whitespace()) {
        return None;
    }
    Some((f, f + 1))
}

fn compound_steps(source: &[char], clean: &[char], blocks: &[Vec<(usize, usize)>]) -> Vec<(Text, Text)> {
    let mut out = vec![];
    let call_sum = re(r"^([A-Za-z_]\w*)\s*\(([^()]*(?:\([^()]*\)[^()]*)*)\)$");
    for run in blocks {
        for &st in run {
            let Some((v, rs, re_)) = assignment(clean, st) else { continue };
            let expr: Text = clean[rs..re_].to_vec();
            if mentions(clean, &v, rs, re_).len() > 0 {
                // `v = f(v)` and the like
                continue;
            }
            let ind = {
                let mut k = st.0;
                while k > 0 && (clean[k - 1] == ' ' || clean[k - 1] == '\t') {
                    k -= 1;
                }
                s(&source[k..st.0])
            };
            let src = |a: usize, b: usize| s(&source[rs + a..rs + b]).trim().to_string();
            let alone = unbraced_body(clean, st.0);
            let block = |text: String| cs(&if alone { format!("{{ {text} }}") } else { text });
            for (op, fam) in [('*', "compound_product_step"), ('-', "minus_step")] {
                if let Some((l, r)) = split_binary(&expr, op) {
                    let a = src(0, l);
                    let b = src(r, expr.len());
                    let text = format!("{v} = {a};\n{ind}{v} {op}= {b};");
                    if out.len() < LIMIT * 2 {
                        out.push((cs(fam), edit(source, &[(st.0, st.1, block(text))])));
                    }
                    if op == '-' {
                        let text = format!("{v} = -({b}) + {a};");
                        out.push((cs("minus_operand_first"), edit(source, &[(st.0, st.1, cs(&text))])));
                    }
                }
            }
            // `v = f(A + B ...)`: the argument summed in `v` first
            if let Some(m) = call_sum.match_at(&expr, 0).filter(|m| m[1] == Some(expr.len())) {
                let f = s(&expr[m[2].unwrap()..m[3].unwrap()]);
                let (aa, ab) = (m[4].unwrap(), m[5].unwrap());
                let arg: Text = expr[aa..ab].to_vec();
                if let Some((l, r)) = split_binary(&arg, '+') {
                    let a = s(&source[rs + aa..rs + aa + l]).trim().to_string();
                    let b = s(&source[rs + aa + r..rs + ab]).trim().to_string();
                    let text = format!("{v} = {a};\n{ind}{v} += {b};\n{ind}{v} = {f}({v});");
                    out.push((cs("call_arg_sum_steps"), edit(source, &[(st.0, st.1, block(text))])));
                }
            }
        }
    }
    out
}

fn copy_fence(source: &[char], clean: &[char], hi: usize, blocks: &[Vec<(usize, usize)>]) -> Vec<(Text, Text)> {
    let mut out = vec![];
    let copy = re(r"^([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;$");
    for run in blocks {
        for k in 0..run.len().saturating_sub(1) {
            let st = run[k];
            let text: Text = clean[st.0..st.1].to_vec();
            let Some(m) = copy.match_at(&text, 0).filter(|m| m[1] == Some(text.len())) else { continue };
            let srcv = s(&text[m[4].unwrap()..m[5].unwrap()]);
            // the source is read again later (else the copy has nothing to replace)
            let later = mentions(clean, &srcv, st.1, hi);
            if later.first().map_or(true, |&p| assigns_at(clean, p, srcv.len())) {
                continue;
            }
            let next = run[k + 1];
            let stmt = s(&source[next.0..next.1]);
            if re(r"^\s*(?:[A-Za-z_]\w*\s+)+\**[A-Za-z_]\w*\s*[;=\[]").match_at(&cs(&stmt), 0).is_some() && !stmt.contains('=') {
                continue; // a declaration
            }
            let wrapped = format!("do {{\n        {}\n    }} while (0);", stmt.trim());
            if out.len() < LIMIT {
                out.push((cs("copy_use_fence"), edit(source, &[(next.0, next.1, cs(&wrapped))])));
            }
        }
    }
    out
}

fn switch_tail(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let mut out = vec![];
    let mut i = lo;
    while i < hi {
        if !word_at(clean, i, "switch") {
            i += 1;
            continue;
        }
        let at = i;
        i += 6;
        let po = skip_ws(clean, at + 6, hi);
        let Some(pc) = close_of(clean, po, hi) else { continue };
        let bo = skip_ws(clean, pc + 1, hi);
        if clean.get(bo) != Some(&'{') {
            continue;
        }
        let Some(bc) = close_of(clean, bo, hi) else { continue };
        // arms: labels, then `v = E; break;`
        let inner = s(&clean[bo + 1..bc]);
        let arm = re(r"((?:\s*(?:case\s+[^:]+|default)\s*:)+)\s*([A-Za-z_]\w*)\s*=\s*([^;]+);\s*break\s*;");
        let ic = cs(&inner);
        let mut arms: Vec<(String, String, (usize, usize))> = vec![];
        let mut var: Option<String> = None;
        let mut j = 0;
        let mut ok = true;
        while j < ic.len() {
            if ic[j].is_whitespace() {
                j += 1;
                continue;
            }
            let Some(m) = arm.match_at(&ic, j) else {
                ok = false;
                break;
            };
            let labels = s(&ic[m[2].unwrap()..m[3].unwrap()]);
            let v = s(&ic[m[4].unwrap()..m[5].unwrap()]);
            let e = (bo + 1 + m[6].unwrap(), bo + 1 + m[7].unwrap());
            if var.as_ref().map_or(false, |x| *x != v) {
                ok = false;
                break;
            }
            var = Some(v);
            arms.push((labels, String::new(), e));
            j = m[1].unwrap();
        }
        if !ok || arms.len() < 2 {
            continue;
        }
        let v = var.unwrap();
        // the tail: the statements after the switch up to the end of its block, which assign `v` nowhere
        let mut depth = 0i64;
        let mut end = bc + 1;
        while end < hi {
            match clean[end] {
                '{' => depth += 1,
                '}' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            end += 1;
        }
        let tail_lo = bc + 1;
        let tail = s(&source[tail_lo..end]);
        if tail.trim().is_empty() || tail.contains("case ") || tail.contains("break") || tail.contains("continue") || tail.contains("return") {
            continue;
        }
        let uses = mentions(clean, &v, tail_lo, end);
        if uses.is_empty() || uses.iter().any(|&u| assigns_at(clean, u, v.len())) {
            continue;
        }
        // `v` must be dead after the block (its next mention assigns it)
        if let Some(&n) = mentions(clean, &v, end, hi).first() {
            if !assigns_at(clean, n, v.len()) {
                continue;
            }
        }
        let mut text = String::new();
        text.push_str(&s(&source[at..bo + 1]));
        for (labels, _, e) in &arms {
            let value = s(&source[e.0..e.1]).trim().to_string();
            let mut t = String::new();
            let mut last = tail_lo;
            for &u in &uses {
                t.push_str(&s(&source[last..u]));
                t.push_str(&value);
                last = u + v.len();
            }
            t.push_str(&s(&source[last..end]));
            text.push_str(&format!("\n{}\n{}\n        break;", labels.trim(), t.trim_end()));
        }
        text.push_str("\n}\n");
        if out.len() < LIMIT {
            out.push((cs("switch_tail_into_cases"), edit(source, &[(at, end, cs(&text))])));
        }
    }
    out
}

/// Whether the symbol names a hardware register: by name (`MI_VERSION_REG`) or by an address in a console's register
/// space. `volatile` is for those only.
fn hardware_register(name: &str) -> bool {
    if name.ends_with("_REG") {
        return true;
    }
    let Some(address) = name.strip_prefix("D_").and_then(|h| h.get(..8)).and_then(|h| u32::from_str_radix(h, 16).ok()) else {
        return false;
    };
    matches!(address,
        0xA3F0_0000..=0xA48F_FFFF | 0xBFC0_07C0..=0xBFC0_07FF  // N64
        | 0x1F80_1000..=0x1F80_2FFF | 0xBF80_1000..=0xBF80_2FFF  // PS1
        | 0x1000_0000..=0x1000_FFFF | 0x1200_0000..=0x1200_1FFF  // PS2
        | 0xCC00_0000..=0xCD00_FFFF  // GameCube, Wii
        | 0x0400_0000..=0x0410_FFFF) // DS, GBA
}

fn extern_volatile(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let rx = re(r"(?m)^extern\s+((?:unsigned\s+|signed\s+)?(?:[us](?:8|16|32)|char|short|int|long))\s+([A-Za-z_]\w*)\s*;");
    let has_loop = re(r"\b(?:while|for|do)\b").search(&clean[..hi], lo).is_some();
    let mut out = vec![];
    let mut at = 0;
    while let Some(m) = rx.search(&clean[..lo.min(clean.len())], at) {
        at = m[1].unwrap();
        let name = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        if !hardware_register(&name) {
            continue;
        }
        // compared somewhere in the function, or read and written across a loop (3+ mentions with >= 1 write)
        let cmp = re(&format!(r"(?<![\w.>]){name}\s*(?:[!=]=|<|>)|(?:[!=]=|<|>)\s*{name}\b|switch\s*\(\s*{name}\b"));
        let loop_rw = has_loop && {
            let ms = mentions(clean, &name, lo, hi);
            let writes = ms.iter().filter(|&&p| assigns_at(clean, p, name.len())).count();
            writes >= 1 && ms.len() >= 3
        };
        if cmp.search(&clean[..hi], lo).is_none() && !loop_rw {
            continue;
        }
        let t = format!("extern volatile {} {};", s(&source[m[2].unwrap()..m[3].unwrap()]), name);
        if out.len() < LIMIT {
            out.push((cs("extern_volatile_global"), edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&t))])));
        }
    }
    out
}

fn disjoint_merge(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let decl = re(r"(?m)^\s*f32\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*;");
    let mut names = vec![];
    let mut at = lo;
    let mut decl_end = lo;
    while let Some(m) = decl.search(&clean[..hi], at) {
        at = m[1].unwrap();
        decl_end = at;
        for n in s(&clean[m[2].unwrap()..m[3].unwrap()]).split(',') {
            names.push(n.trim().to_string());
        }
    }
    let mut spans = vec![];
    for n in &names {
        let ms = mentions(clean, n, decl_end, hi);
        if ms.len() >= 2 {
            spans.push((n.clone(), ms[0], *ms.last().unwrap(), assigns_at(clean, ms[0], n.len())));
        }
    }
    let mut out = vec![];
    for a in &spans {
        for b in &spans {
            if a.0 == b.0 || !(a.2 < b.1) || !b.3 {
                continue;
            }
            // no loop may enclose both (a back edge would carry the first's value into the second)
            let between = s(&clean[a.1..b.2]);
            if between.contains("while") || between.contains("for") || between.contains("goto") {
                continue;
            }
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            for p in mentions(clean, &b.0, decl_end, hi) {
                edits.push((p, p + b.0.len(), cs(&a.0)));
            }
            if out.len() < LIMIT {
                out.push((cs("disjoint_local_merge"), edit(source, &edits)));
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some((lo, hi)) = body(source, &clean, name) else { return vec![] };
    let blocks = simple_statements(&clean, lo, hi);
    let mut out = index_first(source, &clean, lo, hi);
    out.extend(local_inline(source, &clean, lo, hi, &blocks));
    out.extend(compound_steps(source, &clean, &blocks));
    out.extend(copy_fence(source, &clean, hi, &blocks));
    out.extend(switch_tail(source, &clean, lo, hi));
    out.extend(extern_volatile(source, &clean, lo, hi));
    out.extend(disjoint_merge(source, &clean, lo, hi));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_shape_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, family: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| s(f) == family).map(|(_, t)| s(&t)).collect()
    }

    fn squash(t: &str) -> String {
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn writes_the_index_first() {
        let src = "void f(Car *car) {\n    Node *a;\n    Node *b;\n    a = &car->nodes[car->i];\n    b = &car->nodes[a->n];\n    g(a, b, &car->pairs[2].x);\n}\n";
        let out = run(src, "index_first_address_sum");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("a = ((__typeof__(&(car->nodes)[0])) ((car->i) * sizeof((car->nodes)[0]) + (u32) (car->nodes)));"), "{}", out[0]);
        assert!(out[0].contains("&car->pairs[2].x"), "{}", out[0]);
    }

    #[test]
    fn inlines_an_index_local() {
        let src = "void f(f32 r) {\n    s32 k;\n    f32 a;\n    f32 b;\n    k = r;\n    a = T[k];\n    b = U[k];\n    g(a, b);\n}\n";
        let out = run(src, "local_index_inline");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(squash(&out[0]).contains("a = T[(s32) r]; b = U[(s32) r];") && !out[0].contains("k = r;"), "{}", out[0]);
    }

    #[test]
    fn inlines_a_read_into_the_condition() {
        let src = "void f(Car *c, s32 i) {\n    f32 key;\n    key = K[c->x][i];\n    if (key < 300.0f && key > 100.0f) {\n        g();\n    }\n    key = 1.0f;\n}\n";
        let out = run(src, "local_index_inline");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(squash(&out[0]).contains("if ((K[c->x][i]) < 300.0f && (K[c->x][i]) > 100.0f)"), "{}", out[0]);
    }

    #[test]
    fn keeps_a_local_read_later() {
        let src = "void f(f32 r) {\n    s32 k;\n    k = r;\n    a = T[k];\n    b = U[k];\n    c = 1;\n    d = 2;\n    e = 3;\n    h(k);\n}\n";
        assert!(run(src, "local_index_inline").iter().all(|t| t.contains("k = r;")));
    }

    #[test]
    fn steps_products_and_differences() {
        let src = "void f(Car *c, f32 sign) {\n    f32 turn;\n    s16 pos;\n    turn = (f32) -c->t[3] * sign;\n    pos = c->a - c->b * 100;\n    g(turn, pos);\n}\n";
        let p = run(src, "compound_product_step");
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("turn = (f32) -c->t[3];\n    turn *= sign;"), "{}", p[0]);
        let m = run(src, "minus_step");
        assert_eq!(m.len(), 1, "{m:?}");
        assert!(m[0].contains("pos = c->a;\n    pos -= c->b * 100;"), "{}", m[0]);
        let o = run(src, "minus_operand_first");
        assert!(o[0].contains("pos = -(c->b * 100) + c->a;"), "{}", o[0]);
    }

    #[test]
    fn sums_a_call_argument_in_the_result() {
        let src = "void f(f32 x, f32 z) {\n    f32 d;\n    d = sqrtf(x * x + z * z);\n    g(d);\n}\n";
        let out = run(src, "call_arg_sum_steps");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("d = x * x;\n    d += z * z;\n    d = sqrtf(d);"), "{}", out[0]);
    }

    #[test]
    fn fences_the_statement_after_a_copy() {
        let src = "void f(f32 x, f32 z) {\n    f32 a;\n    f32 b;\n    f32 c;\n    a = z - x;\n    b = a;\n    c = -x;\n    g(a, c);\n    a = b * 2.0f;\n}\n";
        let out = run(src, "copy_use_fence");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(squash(&out[0]).contains("b = a; do { c = -x; } while (0); g(a, c);"), "{}", out[0]);
    }

    #[test]
    fn writes_the_tail_into_each_case() {
        let src = "void f(Node *n, u16 lane, Car *car) {\n    s32 i;\n    for (i = 0; i < 3; i++) {\n        switch (lane) {\n        case 1:\n            m = n->a;\n            break;\n        default:\n            m = n->b;\n            break;\n        }\n        p = &car->path[m];\n        n = &car->nodes[m];\n    }\n}\n";
        let out = run(src, "switch_tail_into_cases");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = squash(&out[0]);
        assert!(t.contains("case 1: p = &car->path[n->a]; n = &car->nodes[n->a]; break; default: p = &car->path[n->b]; n = &car->nodes[n->b]; break;"), "{t}");
    }

    #[test]
    fn declares_a_compared_global_volatile() {
        let src = "extern u16 D_A4600010;\nextern s32 other;\nvoid f(void) {\n    if (D_A4600010 != 9) {\n        g(other);\n    }\n}\n";
        let out = run(src, "extern_volatile_global");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("extern volatile u16 D_A4600010;"));
    }

    #[test]
    fn declares_a_loop_rw_global_volatile() {
        let src = "extern s32 D_CC006000;\nextern s32 total;\nextern s32 overflow;\ns32 f(s32 size, s32 align) {\n    s32 addr;\n    while (1) {\n        addr = ((D_CC006000 + align) - 1) & ~(align - 1);\n        if (addr + size <= total) {\n            D_CC006000 = addr + size;\n            overflow += size;\n            return addr;\n        }\n        D_CC006000 = 0;\n    }\n}\n";
        let out = run(src, "extern_volatile_global");
        assert!(out.iter().any(|t| t.contains("extern volatile s32 D_CC006000;")), "{out:?}");
        assert!(out.iter().all(|t| !t.contains("extern volatile s32 overflow;")), "{out:?}");
    }

    #[test]
    fn leaves_an_ordinary_global_alone() {
        let src = "extern u16 D_800C1234;\nvoid f(void) {\n    if (D_800C1234 != 9) {\n        g();\n    }\n}\n";
        assert!(run(src, "extern_volatile_global").is_empty());
    }

    #[test]
    fn merges_disjoint_float_locals() {
        let src = "void f(f32 x) {\n    f32 a;\n    f32 b;\n    a = x * 2.0f;\n    g(a);\n    b = x + 1.0f;\n    g(b);\n}\n";
        let out = run(src, "disjoint_local_merge");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(squash(&out[0]).contains("a = x + 1.0f; g(a);"), "{}", out[0]);
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p, s32 q, s32 *v) {\n    s32 a;\n    if (p)\n        a = p - q;\n    v[1] = a;\n    v[2] = a;\n}\n";
        assert!(run(src, "local_index_inline").is_empty());
        assert_eq!(run(&src.replace("    if (p)\n", ""), "local_index_inline").len(), 1);
        assert_eq!(run(src, "minus_step"), [src.replace("a = p - q;", "{ a = p;\n        a -= q; }")]);
    }
}
