//! Rust-only repair: a run of top-level blocks that do the same thing to records a constant stride apart, written by
//! m2c as `M2C_FIELD(p, T *, off)` reads off one base (and, after IDO's peeled iterations, off a second pointer set
//! to `base + R * STRIDE`), rolled back into `for (i = 0; i < N; i++)` over a record type the module writes from the
//! offsets: `typedef struct { s16 f0; u8 pad2[0x34]; s16 f36; u8 pad38; u8 f39; } __rec_3A;` and
//! `((__rec_3A *)(base + MIN))[i].f36`.
//!
//! IDO 7.1 -O2 unrolls a counted loop by four after peeling `N % 4` iterations, so a 6-row loop comes out as two blocks
//! off the base and four off `base + 2 * STRIDE`; recompiling the blocks as written gives other registers, other
//! branches and no loop at all. Case: an N64 flight game's text-row update (IDO 7.1 -O2 -mips2, 80 instructions),
//! six rows of 0x3A bytes from 0x1A2: 1095 -> 65 (the first block's temporary kept), 1095 -> 0 (its field
//! temporaries read in place). `ido_unrolled_indexed_field_loop` re-rolls only byte stores through one pointer field.
//!
//! Blocks match when they read and write the same fields (type and offset within the record, in any order), the same
//! globals and the same numbers; the first block's text is the loop body, so a block a matcher reordered or staged
//! through other temporaries still joins the run. A pointer assignment `q = base + K;` between blocks (alone, or ending
//! both arms of an if/else, as a saved best had it) only says where `q` points.
//!
//! Rule capability considered: a rule would have to match a run of any number of blocks, compare them field by field
//! at a stride it computes, and write a struct whose padding is the difference of offsets: arithmetic and comparison
//! across matches that templates do not have.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "strided_record_blocks_loop",
    families: &["strided_record_blocks_loop"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "strided_record_blocks_loop";

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn parse_int(t: &str) -> Option<i64> {
    let t = t.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r.trim()),
        None => (false, t),
    };
    let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse::<i64>().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// `K`, `(K)`, `(R * S)` or `R * S`: a constant offset.
fn constant(t: &str) -> Option<i64> {
    let mut t = t.trim();
    while t.starts_with('(') && t.ends_with(')') && matching(t, 0) == Some(t.len() - 1) {
        t = t[1..t.len() - 1].trim();
    }
    if let Some(v) = parse_int(t) {
        return Some(v);
    }
    let (a, b) = t.split_once('*')?;
    Some(constant(a)? * constant(b)?)
}

/// The index of the bracket closing the one at `open` (any of `(`, `{`, `[`).
fn matching(t: &str, open: usize) -> Option<usize> {
    let bytes = t.as_bytes();
    let (o, c) = match bytes[open] {
        b'(' => (b'(', b')'),
        b'{' => (b'{', b'}'),
        b'[' => (b'[', b']'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in bytes.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The top-level statements of `t` as byte spans: `...;`, `{...}`, and `if (...) {...} [else {...} | else stmt]`.
fn statements(t: &str) -> Option<Vec<(usize, usize)>> {
    let bytes = t.as_bytes();
    let mut out = vec![];
    let mut at = 0;
    let skip_ws = |mut i: usize| {
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        i
    };
    loop {
        at = skip_ws(at);
        if at >= bytes.len() {
            return Some(out);
        }
        let start = at;
        let mut end = statement_end(t, at)?;
        // `else` continues an if
        loop {
            let next = skip_ws(end);
            if t[next..].starts_with("else") && !t[next + 4..].starts_with(|c: char| is_ident_char(c)) {
                end = statement_end(t, skip_ws(next + 4))?;
            } else {
                break;
            }
        }
        out.push((start, end));
        at = end;
    }
}

/// The end of the one statement starting at `at` (an if/while/for with its body, a block, or up to `;`).
fn statement_end(t: &str, at: usize) -> Option<usize> {
    let bytes = t.as_bytes();
    if bytes.get(at) == Some(&b'{') {
        return Some(matching(t, at)? + 1);
    }
    for kw in ["if", "while", "for", "switch"] {
        if t[at..].starts_with(kw) && !t[at + kw.len()..].starts_with(|c: char| is_ident_char(c)) {
            let open = at + kw.len() + t[at + kw.len()..].find('(')?;
            if !t[at + kw.len()..open].trim().is_empty() {
                return None;
            }
            let close = matching(t, open)?;
            let mut b = close + 1;
            while b < bytes.len() && (bytes[b] as char).is_whitespace() {
                b += 1;
            }
            return statement_end(t, b);
        }
    }
    let mut depth = 0i64;
    for (i, &ch) in bytes.iter().enumerate().skip(at) {
        match ch {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b';' if depth == 0 => return Some(i + 1),
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    None
}

/// One `M2C_FIELD(E, T *, off)` in a text: where it is, its base name, its pointee type and offset.
struct Field {
    start: usize,
    end: usize,
    base: String,
    ty: String,
    offset: i64,
}

fn fields(t: &str) -> Option<Vec<Field>> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(p) = t[from..].find("M2C_FIELD(") {
        let start = from + p;
        let open = start + "M2C_FIELD".len();
        let close = matching(t, open)?;
        let inner = &t[open + 1..close];
        let parts: Vec<&str> = inner.splitn(3, ',').collect();
        if parts.len() != 3 {
            return None;
        }
        let base = parts[0].trim().trim_start_matches("(u8 *)").trim().to_string();
        if !base.chars().next().is_some_and(is_ident_start) || !base.chars().all(is_ident_char) {
            return None;
        }
        let ty = parts[1].trim().strip_suffix('*')?.trim().to_string();
        let offset = constant(parts[2])?;
        out.push(Field { start, end: close + 1, base, ty, offset });
        from = close + 1;
    }
    Some(out)
}

fn size_of(ty: &str) -> Option<i64> {
    match ty {
        "s8" | "u8" | "M2C_UNK8" | "char" | "signed char" | "unsigned char" => Some(1),
        "s16" | "u16" | "M2C_UNK16" | "short" | "unsigned short" => Some(2),
        "s32" | "u32" | "M2C_UNK" | "M2C_UNK32" | "f32" | "int" | "unsigned int" => Some(4),
        _ if ty.ends_with('*') => Some(4),
        _ => None,
    }
}

/// The identifiers of a text, in order (not the members after `.` or `->`).
fn idents(t: &str) -> Vec<(usize, usize)> {
    let bytes = t.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if is_ident_start(c) && (i == 0 || !is_ident_char(bytes[i - 1] as char)) {
            let mut j = i;
            while j < bytes.len() && is_ident_char(bytes[j] as char) {
                j += 1;
            }
            let member = i > 0 && (bytes[i - 1] == b'.' || (i > 1 && &t[i - 2..i] == "->"));
            if !member {
                out.push((i, j));
            }
            i = j;
        } else if c.is_ascii_digit() {
            while i < bytes.len() && is_ident_char(bytes[i] as char) {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// What a block is, for comparing it with its neighbours: its fields (type, absolute offset) sorted, the names it uses
/// that are not locals, and its numbers, sorted.
struct Shape {
    fields: Vec<(String, i64)>,
    names: Vec<String>,
    numbers: Vec<String>,
}

const KEYWORDS: &[&str] = &[
    "if", "else", "while", "for", "do", "return", "switch", "case", "default", "break", "continue", "goto", "sizeof",
    "s8", "u8", "s16", "u16", "s32", "u32", "f32", "f64", "int", "char", "short", "long", "unsigned", "signed", "void",
    "M2C_FIELD", "M2C_UNK", "M2C_UNK8", "M2C_UNK16", "M2C_UNK32",
];

const TYPES: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "f32", "f64", "int", "char", "short", "long", "unsigned", "signed", "void",
    "M2C_UNK", "M2C_UNK8", "M2C_UNK16", "M2C_UNK32", "struct", "union",
];

fn shape(t: &str, bases: &BTreeMap<String, i64>, locals: &[String]) -> Option<Shape> {
    let fs = fields(t)?;
    let mut out = Shape { fields: vec![], names: vec![], numbers: vec![] };
    for f in &fs {
        let at = bases.get(&f.base)?;
        out.fields.push((f.ty.clone(), at + f.offset));
    }
    // the text with the fields blanked
    let mut rest = String::with_capacity(t.len());
    let mut at = 0;
    for f in &fs {
        rest.push_str(&t[at..f.start]);
        rest.push_str(" @F ");
        at = f.end;
    }
    rest.push_str(&t[at..]);
    for (a, b) in idents(&rest) {
        let name = &rest[a..b];
        if name == "F" || KEYWORDS.contains(&name) || locals.iter().any(|l| l == name) {
            continue;
        }
        if bases.contains_key(name) {
            return None;
        }
        out.names.push(name.to_string());
    }
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !is_ident_char(bytes[i - 1] as char)) {
            let mut j = i;
            while j < bytes.len() && is_ident_char(bytes[j] as char) {
                j += 1;
            }
            out.numbers.push(parse_int(&rest[i..j]).map_or_else(|| rest[i..j].to_string(), |v| v.to_string()));
            i = j;
        } else {
            i += 1;
        }
    }
    out.names.sort();
    out.numbers.sort();
    Some(out)
}

/// `q = b + K;` with `b` a known base: (q, offset).
fn pointer_step(t: &str, bases: &BTreeMap<String, i64>) -> Option<(String, i64)> {
    let t = t.trim().strip_suffix(';')?;
    let (lhs, rhs) = t.split_once('=')?;
    let lhs = lhs.trim();
    if !lhs.chars().next().is_some_and(is_ident_start) || !lhs.chars().all(is_ident_char) {
        return None;
    }
    let rhs = rhs.trim();
    let rhs = rhs.strip_prefix("(void *)").or_else(|| rhs.strip_prefix("(u8 *)")).unwrap_or(rhs).trim();
    let (b, k) = rhs.split_once('+')?;
    let at = bases.get(b.trim())?;
    Some((lhs.to_string(), at + constant(k)?))
}

/// `if (c) { ...; q = b + K; } else { q = b + K; }`: the if without the step, and the step.
fn split_trailing_step(t: &str, bases: &BTreeMap<String, i64>) -> Option<(String, (String, i64))> {
    let else_at = t.rfind("else")?;
    let tail = t[else_at + 4..].trim();
    let tail = tail.strip_prefix('{')?.strip_suffix('}')?.trim();
    let step = pointer_step(tail, bases)?;
    let head = t[..else_at].trim_end();
    let head = head.strip_suffix('}')?;
    let last = head.trim_end().strip_suffix(';')?;
    let semi = last.rfind([';', '{', '}'])?;
    let stmt = format!("{};", &last[semi + 1..]);
    if pointer_step(&stmt, bases)? != step {
        return None;
    }
    Some((format!("{}\n}}", head[..semi + 1].trim_end()), step))
}

fn indent_of(t: &str, at: usize) -> String {
    let line = t[..at].rfind('\n').map_or(0, |p| p + 1);
    t[line..at].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    // the body between its braces (`end` may run past the closing brace)
    let Some(close) = part.clean[..part.end.min(part.clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (from, to) = (part.opening + 1, close);
    if to <= from {
        return vec![];
    }
    let body: String = s(&part.clean[from..to]);
    let original: String = s(&source[from..to]);
    if !body.is_ascii() || body.len() != original.len() {
        return vec![];
    }
    let Some(stmts) = statements(&body) else { return vec![] };
    // the parameters and locals: a pointer parameter or local is a base at offset 0
    let head_line = source[..part.opening].iter().collect::<String>();
    let params = head_line.rfind('(').map(|p| head_line[p..].to_string()).unwrap_or_default();
    let mut locals: Vec<String> = vec![];
    let mut pointers: Vec<String> = vec![];
    let decl_names = |text: &str| -> Option<(String, bool)> {
        let t = text.trim().strip_suffix(';').unwrap_or(text.trim());
        if t.contains('=') || t.contains('(') || t.contains(',') {
            return None;
        }
        let idents = idents(t);
        let (a, b) = *idents.last()?;
        if idents.len() < 2 || b != t.len() {
            return None;
        }
        Some((t[a..b].to_string(), t.contains('*')))
    };
    for p in params.trim_start_matches('(').trim_end_matches(|c| c == ')' || c == ' ' || c == '\n').split(',') {
        if let Some((n, ptr)) = decl_names(p) {
            if ptr {
                pointers.push(n);
            }
        }
    }
    let mut first_statement = stmts.len();
    for (k, &(a, b)) in stmts.iter().enumerate() {
        let text = &body[a..b];
        match decl_names(text) {
            Some((n, ptr)) if !KEYWORDS.contains(&n.as_str()) && text.trim_start().starts_with(|c: char| is_ident_start(c)) => {
                if ptr {
                    pointers.push(n.clone());
                }
                locals.push(n);
            }
            _ => {
                first_statement = k;
                break;
            }
        }
    }
    // block locals too: they are temporaries, not names a block shares with its neighbours
    for &(a, b) in &stmts[first_statement..] {
        let text = &body[a..b];
        for line in text.split(['{', ';', '}']) {
            if let Some((n, _)) = decl_names(&format!("{};", line.trim())) {
                if !KEYWORDS.contains(&n.as_str()) && line.trim().starts_with(|c: char| is_ident_start(c)) && !locals.contains(&n) {
                    let words = idents(line.trim());
                    if words.len() >= 2 && TYPES.contains(&&line.trim()[words[0].0..words[0].1]) {
                        locals.push(n);
                    }
                }
            }
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for base in &pointers {
        let mut bases: BTreeMap<String, i64> = BTreeMap::new();
        bases.insert(base.clone(), 0);
        // walk the statements: a block, or a pointer step (alone or ending an if/else)
        struct Block {
            start: usize,
            end: usize,
            text: String,
            shape: Shape,
            bases: BTreeMap<String, i64>,
        }
        let mut runs: Vec<Vec<Block>> = vec![vec![]];
        for &(a, b) in &stmts[first_statement..] {
            let text = &body[a..b];
            if let Some((q, k)) = pointer_step(text, &bases) {
                if q != *base {
                    bases.insert(q, k);
                    continue;
                }
            }
            let (block_text, step) = match split_trailing_step(text, &bases) {
                Some((t, step)) => (t, Some(step)),
                None => (text.to_string(), None),
            };
            match shape(&block_text, &bases, &locals) {
                Some(sh) if !sh.fields.is_empty() && block_text.trim_start().starts_with("if") => {
                    runs.last_mut().unwrap().push(Block { start: a, end: b, text: block_text, shape: sh, bases: bases.clone() });
                }
                _ => runs.push(vec![]),
            }
            if let Some((q, k)) = step {
                bases.insert(q, k);
            }
        }
        for run in runs {
            if run.len() < 3 {
                continue;
            }
            // the stride from the first two blocks, the rest at the same stride, with the same names and numbers
            let first = &run[0].shape;
            let Some(&(_, o0)) = first.fields.iter().min_by_key(|f| f.1) else { continue };
            let Some(&(_, o1)) = run[1].shape.fields.iter().min_by_key(|f| f.1) else { continue };
            let stride = o1 - o0;
            if stride <= 0 {
                continue;
            }
            let same = run.iter().enumerate().all(|(k, blk)| {
                let mut shifted: Vec<(String, i64)> = blk.shape.fields.iter().map(|(t, o)| (t.clone(), o - k as i64 * stride)).collect();
                let mut want = first.fields.clone();
                shifted.sort();
                want.sort();
                shifted == want && blk.shape.names == first.names && blk.shape.numbers == first.numbers
            });
            if !same {
                continue;
            }
            // the record: one field per distinct offset, natural alignment, `stride` bytes
            let mut members: BTreeMap<i64, String> = BTreeMap::new();
            let mut fits = true;
            for (ty, o) in &first.fields {
                let rel = o - o0;
                match members.get(&rel) {
                    Some(t) if size_of(t) != size_of(ty) => fits = false,
                    Some(_) => {}
                    None => {
                        members.insert(rel, ty.clone());
                    }
                }
            }
            let mut align = 1;
            let mut at = 0i64;
            let mut decl = String::new();
            for (rel, ty) in &members {
                let Some(size) = size_of(ty) else {
                    fits = false;
                    break;
                };
                if rel % size != 0 || (o0 + rel) % size != 0 || *rel < at {
                    fits = false;
                    break;
                }
                align = align.max(size);
                if *rel > at {
                    let gap = rel - at;
                    decl.push_str(&if gap == 1 { format!(" u8 pad{at:X};") } else { format!(" u8 pad{at:X}[0x{gap:X}];") });
                }
                decl.push_str(&format!(" {ty} f{rel:X};"));
                at = rel + size;
            }
            if !fits || stride % align != 0 || o0 % align != 0 || at > stride {
                continue;
            }
            if stride > at {
                let gap = stride - at;
                decl.push_str(&if gap == 1 { format!(" u8 pad{at:X};") } else { format!(" u8 pad{at:X}[0x{gap:X}];") });
            }
            let record = format!("__rec_{stride:X}_{o0:X}");
            let typedef = format!("typedef struct {{{decl} }} {record};\n");
            // the loop body: the first block, its fields read through the record
            let blk = &run[0];
            let Some(fs) = fields(&blk.text) else { continue };
            let counter = if locals.iter().any(|l| l == "i") || body.contains(" i ") { "__i".to_string() } else { "i".to_string() };
            let element = |f: &Field| {
                let rel = blk.bases[&f.base] + f.offset - o0;
                let base_text = if o0 == 0 { base.clone() } else { format!("{base} + 0x{o0:X}") };
                format!("(({record} *)({base_text}))[{counter}].f{rel:X}")
            };
            let mut text = String::new();
            let mut at = 0;
            for f in &fs {
                text.push_str(&blk.text[at..f.start]);
                text.push_str(&element(f));
                at = f.end;
            }
            text.push_str(&blk.text[at..]);
            let indent = indent_of(&body, blk.start);
            let inner: String = text.lines().enumerate().map(|(k, l)| if k == 0 { l.to_string() } else { format!("    {l}") }).collect::<Vec<_>>().join("\n");
            let looped = format!("for ({counter} = 0; {counter} < {}; {counter}++) {{\n{indent}    {inner}\n{indent}}}", run.len());
            // children: the block as written, and with its temporaries that only hold a field read in place
            let mut bodies = vec![looped.clone()];
            if let Some(folded) = fold_field_temps(&looped, &locals) {
                bodies.insert(0, folded);
            }
            let (ra, rb) = (run[0].start, run.last().unwrap().end);
            let top = crate::modules::csource::find(source, name).map(|f| f.0).unwrap_or(0);
            let top = source[..top].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            for looped in bodies {
                let mut new_body = format!("{}{}{}", &original[..ra], looped, &original[rb..]);
                // the locals nothing names now go; the counter is declared
                new_body = drop_unused_locals(&new_body, &locals);
                let decl_at = new_body.find('\n').map_or(0, |p| p + 1);
                new_body.insert_str(decl_at, &format!("{}s32 {counter};\n", indent_of(&body, stmts[0].0)));
                let edits = vec![(top, top, cs(&typedef)), (from, to, cs(&new_body))];
                out.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    out
}

/// A temporary set from one field read, `t = F;`, then only read: every read becomes `F` and the assignment goes.
fn fold_field_temps(text: &str, locals: &[String]) -> Option<String> {
    let mut out = text.to_string();
    let mut changed = false;
    for l in locals {
        let set = format!("{l} = ");
        let Some(at) = out.find(&set).filter(|&a| a == 0 || !is_ident_char(out.as_bytes()[a - 1] as char)) else { continue };
        let end = at + out[at..].find(';')?;
        let value = out[at + set.len()..end].trim().to_string();
        if !value.starts_with("((__rec_") || value.contains(&**l) {
            continue;
        }
        let rest_mentions = idents(&out).iter().filter(|&&(a, b)| &out[a..b] == l).count();
        // only this write; no other write of the temporary
        if out.matches(&set).count() != 1 || rest_mentions < 2 {
            continue;
        }
        let line_start = out[..at].rfind('\n').map_or(0, |p| p + 1);
        let line_end = out[end..].find('\n').map_or(out.len(), |p| end + p + 1);
        if !out[line_start..at].trim().is_empty() || !out[end + 1..line_end].trim().is_empty() {
            continue;
        }
        let mut next = String::new();
        next.push_str(&out[..line_start]);
        next.push_str(&out[line_end..]);
        let spans = idents(&next);
        let mut rebuilt = String::new();
        let mut cur = 0;
        for (a, b) in spans {
            if &next[a..b] == l {
                rebuilt.push_str(&next[cur..a]);
                rebuilt.push_str(&value);
                cur = b;
            }
        }
        rebuilt.push_str(&next[cur..]);
        out = rebuilt;
        changed = true;
    }
    changed.then_some(out)
}

/// The declarations (`T name;`, alone on their line) of locals no longer named anywhere else in the body.
fn drop_unused_locals(body: &str, locals: &[String]) -> String {
    let mut out = body.to_string();
    for l in locals {
        let named = idents(&out).iter().filter(|&&(a, b)| &out[a..b] == l).count();
        if named != 1 {
            continue;
        }
        let Some((a, _)) = idents(&out).into_iter().find(|&(a, b)| &out[a..b] == l) else { continue };
        let line_start = out[..a].rfind('\n').map_or(0, |p| p + 1);
        let line_end = out[a..].find('\n').map_or(out.len(), |p| a + p + 1);
        let line = out[line_start..line_end].trim();
        if line.ends_with(&format!("{l};")) && !line.contains('=') && !line.contains('(') {
            out.replace_range(line_start..line_end, "");
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "strided_record_blocks_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    fn block(base: &str, t: &str, off: i64) -> String {
        format!(
            "    if (M2C_FIELD({base}, u8 *, 0x{:X}) != 0) {{\n        {t} = M2C_FIELD({base}, s16 *, 0x{:X});\n        if ({t} < (M2C_FIELD({base}, s16 *, 0x{:X}) - 1)) {{\n            M2C_FIELD({base}, s16 *, 0x{:X}) = (s16) ({t} + 1);\n            g = 0;\n        }}\n    }}\n",
            off + 0x39,
            off + 0x36,
            off,
            off + 0x36
        )
    }

    fn src() -> String {
        let mut s = String::from("extern s8 g;\nvoid f(u8 *a) {\n    s16 t0;\n    s16 t1;\n    s16 t2;\n    void *q;\n\n");
        s += &block("a", "t0", 0x1A2);
        s += &block("a", "t1", 0x1A2 + 0x3A);
        s += "    q = a + (2 * 0x3A);\n";
        s += &block("q", "t2", 0x1A2);
        s += &block("q", "t2", 0x1A2 + 0x3A);
        s += "}\n";
        s
    }

    #[test]
    fn blocks_a_stride_apart_roll_into_a_loop_over_a_record() {
        let got = run(&src());
        assert_eq!(got.len(), 2, "{got:?}");
        let folded = &got[0];
        assert!(folded.contains("typedef struct { s16 f0; u8 pad2[0x34]; s16 f36; u8 pad38; u8 f39; } __rec_3A_1A2;\nvoid f(u8 *a) {"), "{folded}");
        assert!(
            folded.contains("void f(u8 *a) {\n    s32 i;\n\n    for (i = 0; i < 4; i++) {\n        if (((__rec_3A_1A2 *)(a + 0x1A2))[i].f39 != 0) {\n            if (((__rec_3A_1A2 *)(a + 0x1A2))[i].f36 < (((__rec_3A_1A2 *)(a + 0x1A2))[i].f0 - 1)) {\n                ((__rec_3A_1A2 *)(a + 0x1A2))[i].f36 = (s16) (((__rec_3A_1A2 *)(a + 0x1A2))[i].f36 + 1);\n"),
            "{folded}"
        );
        assert!(!folded.contains("t0") && !folded.contains("void *q;"), "{folded}");
        assert!(got[1].contains("            t0 = ((__rec_3A_1A2 *)(a + 0x1A2))[i].f36;\n") && got[1].contains("    s16 t0;\n"), "{}", got[1]);
    }

    #[test]
    fn a_pointer_step_that_ends_both_arms_of_an_if_else_still_places_its_blocks() {
        let mut s = String::from("extern s8 g;\nvoid f(u8 *a) {\n    s16 t0;\n    s16 t1;\n    void *q;\n\n");
        s += &block("a", "t0", 0x1A2);
        let second = block("a", "t1", 0x1A2 + 0x3A);
        let second = second.trim_end().strip_suffix('}').unwrap().to_string();
        s += &format!("{second}    q = a + (2 * 0x3A);\n    }}\n    else\n    {{\n      q = a + (2 * 0x3A);\n    }}\n");
        s += &block("q", "t1", 0x1A2);
        s += "}\n";
        let got = run(&s);
        assert!(got.iter().any(|c| c.contains("i < 3; i++")), "{got:?}");
    }

    #[test]
    fn blocks_that_differ_or_are_too_few_are_left_alone() {
        // a different global in one block
        let changed = src().replacen("            g = 0;\n", "            h = 0;\n", 1);
        assert!(run(&changed).is_empty());
        // two blocks only
        let mut two = String::from("extern s8 g;\nvoid f(u8 *a) {\n    s16 t0;\n\n");
        two += &block("a", "t0", 0x1A2);
        two += &block("a", "t0", 0x1A2 + 0x3A);
        two += "}\n";
        assert!(run(&two).is_empty());
    }
}
