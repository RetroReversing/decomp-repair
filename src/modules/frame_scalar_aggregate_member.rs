//! Rust-only repair: m2c frame scalars whose `spXX` offsets fall inside a frame aggregate declared at a lower
//! `spYY` are that aggregate's elements: write them as named members of a flat view of its type, and drop the scalars.
//!
//! ```text
//! typedef struct { f32 m[4][4]; } Mtx;          typedef struct { f32 m[4][4]; } Mtx;
//!                                               typedef struct { f32 m00; f32 m01; ... f32 m33; } MtxFields;
//! void *f(u8 *arg0) {                           void *f(u8 *arg0) {
//!     Mtx spA0;                                     Mtx spA0;
//!     Mtx sp60;                                     MtxFields sp60;
//!     f32 sp48;                                     f32 sp48;
//!     f32 sp90;                       ->
//!     ...                                           ...
//!     sp60 = spA0;                                  sp60 = *(MtxFields *)&spA0;
//!     sp90 = sp48;                                  sp60.m30 = sp48;
//!     guMtxF2L(&sp60.m[0][0], p);                   guMtxF2L(&sp60.m00, p);
//! ```
//!
//! Measured (IDO 5.3 `-O1 -mips1 -G 0`, a 214-instruction display-list and matrix builder in an N64 puzzle game,
//! 59 -> 53 after `packed_body_layout`, then 0 with `declaration_scope_hoist`, `ido_sp_declaration_order` and
//! `store_run_order`): m2c named the stores of a call's result into the matrix's translation row `sp90`, `sp94`,
//! `sp98`, three scalars beside a `Mtx sp60` whose 64 bytes already cover 0x60..0x9F. Declared as scalars they take
//! three more frame homes (the frame was 0xE8 where the target's is 0xE0) and move every slot below them. Written as
//! `sp60.m[3][0]`, `((f32 *)&sp60)[12]` or `*(f32 *)((s8 *)&sp60 + 0x30)` the frame is right, but IDO 5.3 at `-O1`
//! addresses a constant array element of a frame struct through a register (`addiu $t4, $sp, 0x60` then
//! `swc1 $f16, 0x30($t4)`; all three spellings 1350), while a named member of a frame struct is stored straight off
//! `$sp` (`swc1 $f16, 0x90($sp)`), as the target does. A flat struct of named members over the same bytes is what gave
//! that, so the original was presumably a named-member matrix type; the view is that type's layout, nothing more.
//!
//! Child, per aggregate: the aggregate is a `spXX` local whose type is a `typedef struct { T name[N]...; }` in the
//! source (one array member of a scalar type of known width); the scalars are `T spYY;` locals with
//! `XX < YY < XX + size`, at a multiple of `T`'s width, never address-taken. The child adds
//! `typedef struct { T name<i><j>; ... } <Type>Fields;` after the type's typedef, declares the aggregate with it,
//! writes each scalar as its element's member and each constant element `spXX.name[i][j]` as its member, copies whole
//! values of the original type through a cast (`sp60 = *(MtxFields *)&spA0;`, `spA0 = *(Mtx *)&sp60;`), and removes
//! the scalars' declarations. Any other use of the aggregate (a variable index, a member it does not have) declines.
//! With several such aggregates, the combination is one more child.
//!
//! A plain frame array is an aggregate too (`float sp10[4][4];`, `f32 sp7C[16];`, as m2c declares a matrix for GCC
//! and IDO 7.1). Measured (SN GCC 2.7.2 `-O2 -mips3`, a 109-instruction N64 matrix and display-list builder): m2c
//! declared the translation row of a rotation matrix `float sp10[4][4]` as `f32 sp40, sp44, sp48;`, three scalars
//! inside the matrix's 0x10..0x4F, so the frame was 0xB0 where the target's is 0xA0 and every slot above moved
//! (1110); written `sp10[3][0]`, `sp10[3][1]`, `sp10[3][2]` it is byte-identical. GCC stores a constant element of a
//! frame array straight off `$sp`, so no member view is needed. The same fold under IDO 7.1 `-O2` (a 179-instruction
//! N64 vehicle updater) took a block-local `f32 spAC[2]` into `f32 sp7C[16]` as `sp7C[12]`, `sp7C[13]`. The child
//! writes each scalar inside the array as its element, each constant element of a 1-D sub-array as the array's
//! element and a bare sub-array as the address of its first element, and removes their declarators (one of a comma
//! list, or the whole declaration). A local inside the extent of another type, or with a use it cannot rewrite (a
//! variable index), stays as it is. m2c sometimes types the matrix as integers (`s32 sp10[16]`) while the scalars in
//! it are floats: when the array is only ever passed by name or address, it takes the scalars' type; otherwise the
//! float scalars stay. A block's array takes only the locals whose every use is inside that block. A too-small array
//! handed to a call also grows over two or more never-assigned scalars above it (`grown`).
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_scalar_aggregate_member",
    families: &["frame_scalar_aggregate_member"],
    needs: &["source", "name"],
    order: 159,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_scalar_aggregate_member";
const MAX_ELEMENTS: usize = 256;

fn width(t: &str) -> Option<usize> {
    match t {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "f32" | "int" | "float" => Some(4),
        "s64" | "u64" | "f64" | "double" => Some(8),
        _ => None,
    }
}

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_ws_back(b: &[u8], mut i: usize) -> usize {
    // returns the index just after the previous non-space byte (0 when none)
    while i > 0 && b[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i
}

/// The identifier starting at `i`, as its end.
fn ident_end(b: &[u8], i: usize) -> Option<usize> {
    if i >= b.len() || !(b[i].is_ascii_alphabetic() || b[i] == b'_') {
        return None;
    }
    let mut j = i;
    while j < b.len() && word(b[j]) {
        j += 1;
    }
    Some(j)
}

/// The identifier ending at `end` (exclusive), as its start.
fn ident_start(b: &[u8], end: usize) -> Option<usize> {
    let mut i = end;
    while i > 0 && word(b[i - 1]) {
        i -= 1;
    }
    if i == end || b[i].is_ascii_digit() {
        None
    } else {
        Some(i)
    }
}

/// The index of the bracket that closes the one at `open`.
fn matching(b: &[u8], open: usize, o: u8, c: u8) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &ch) in b.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

fn number(t: &str) -> Option<usize> {
    let t = t.trim().trim_end_matches(|c| c == 'u' || c == 'U');
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

/// A `typedef struct [tag] { T member[N]...; } Name;` with one array member of a scalar type.
struct Aggregate {
    name: String,
    elem: String,
    member: String,
    dims: Vec<usize>,
    end: usize,
}

impl Aggregate {
    fn count(&self) -> usize {
        self.dims.iter().product()
    }
    fn view(&self) -> String {
        format!("{}Fields", self.name)
    }
    fn member_name(&self, flat: usize) -> String {
        let mut idx = Vec::new();
        let mut rest = flat;
        for k in (0..self.dims.len()).rev() {
            idx.push(rest % self.dims[k]);
            rest /= self.dims[k];
        }
        idx.reverse();
        if self.dims.iter().all(|&d| d <= 10) {
            format!("{}{}", self.member, idx.iter().map(|i| i.to_string()).collect::<String>())
        } else {
            format!("{}_{}", self.member, idx.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("_"))
        }
    }
    fn typedef(&self) -> String {
        let members: Vec<String> = (0..self.count()).map(|k| format!("{} {};", self.elem, self.member_name(k))).collect();
        format!("\ntypedef struct {{ {} }} {};", members.join(" "), self.view())
    }
}

fn aggregates(t: &str) -> Vec<Aggregate> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = t[from..].find("typedef") {
        let at = from + p;
        from = at + 7;
        if (at > 0 && word(b[at - 1])) || (at + 7 < b.len() && word(b[at + 7])) {
            continue;
        }
        let mut i = skip_ws(b, at + 7);
        if !t[i..].starts_with("struct") || ident_end(b, i) != Some(i + 6) {
            continue;
        }
        i = skip_ws(b, i + 6);
        if let Some(e) = ident_end(b, i) {
            i = skip_ws(b, e);
        }
        if i >= b.len() || b[i] != b'{' {
            continue;
        }
        let Some(close) = matching(b, i, b'{', b'}') else { continue };
        let body = &t[i + 1..close];
        let mut j = skip_ws(b, close + 1);
        let Some(ne) = ident_end(b, j) else { continue };
        let name = t[j..ne].to_string();
        j = skip_ws(b, ne);
        if j >= b.len() || b[j] != b';' {
            continue;
        }
        let pieces: Vec<&str> = body.split(';').map(str::trim).filter(|s| !s.is_empty()).collect();
        if pieces.len() != 1 || !body.trim_end().ends_with(';') {
            continue;
        }
        let piece = pieces[0];
        let pb = piece.as_bytes();
        let Some(te) = ident_end(pb, 0) else { continue };
        let elem = piece[..te].to_string();
        if width(&elem).is_none() {
            continue;
        }
        let ms = skip_ws(pb, te);
        let Some(me) = ident_end(pb, ms) else { continue };
        let member = piece[ms..me].to_string();
        let mut dims = Vec::new();
        let mut k = skip_ws(pb, me);
        let mut ok = true;
        while k < pb.len() {
            if pb[k] != b'[' {
                ok = false;
                break;
            }
            let Some(c) = matching(pb, k, b'[', b']') else {
                ok = false;
                break;
            };
            match number(&piece[k + 1..c]) {
                Some(n) if n > 0 => dims.push(n),
                _ => {
                    ok = false;
                    break;
                }
            }
            k = skip_ws(pb, c + 1);
        }
        if !ok || dims.is_empty() || dims.iter().product::<usize>() > MAX_ELEMENTS {
            continue;
        }
        out.push(Aggregate { name, elem, member, dims, end: j + 1 });
    }
    out
}

/// The function's body as (index of `{`, index of its `}`).
fn body(t: &str, name: &str) -> Option<(usize, usize)> {
    let b = t.as_bytes();
    let mut from = 0;
    while let Some(p) = t[from..].find(name) {
        let at = from + p;
        from = at + name.len();
        if (at > 0 && word(b[at - 1])) || (from < b.len() && word(b[from])) {
            continue;
        }
        let i = skip_ws(b, from);
        if i >= b.len() || b[i] != b'(' {
            continue;
        }
        let Some(close) = matching(b, i, b'(', b')') else { continue };
        let j = skip_ws(b, close + 1);
        if j < b.len() && b[j] == b'{' {
            return Some((j, matching(b, j, b'{', b'}')?));
        }
    }
    None
}

/// A `T spXX;` declaration: type, name, offset, the span of the declaration `T spXX;`.
struct Decl {
    ty: String,
    name: String,
    offset: usize,
    start: usize,
    ty_end: usize,
    end: usize,
}

fn declarations(t: &str, open: usize, close: usize) -> Vec<Decl> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = open + 1;
    while i < close {
        if !(b[i].is_ascii_alphabetic() || b[i] == b'_') || word(b[i - 1]) {
            i += 1;
            continue;
        }
        let e = ident_end(b, i).unwrap();
        let id = &t[i..e];
        let semi = skip_ws(b, e);
        let hex = id.strip_prefix("sp").filter(|h| !h.is_empty() && h.bytes().all(|c| c.is_ascii_hexdigit()));
        if let (Some(hex), true) = (hex, semi < close && b[semi] == b';') {
            let te = skip_ws_back(b, i);
            if te < i {
                if let Some(ts) = ident_start(b, te) {
                    let before = skip_ws_back(b, ts);
                    if before == open + 1 || matches!(b[before - 1], b';' | b'{' | b'}') {
                        if let Ok(offset) = usize::from_str_radix(hex, 16) {
                            out.push(Decl {
                                ty: t[ts..te].to_string(),
                                name: id.to_string(),
                                offset,
                                start: ts,
                                ty_end: te,
                                end: semi + 1,
                            });
                        }
                    }
                }
            }
        }
        i = e;
    }
    out
}

/// Whole-word occurrences of `name` in `t[from..to]`.
fn occurrences(t: &str, name: &str, from: usize, to: usize) -> Vec<usize> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut k = from;
    while let Some(p) = t[k..to].find(name) {
        let at = k + p;
        let end = at + name.len();
        if !(at > 0 && word(b[at - 1])) && !(end < b.len() && word(b[end])) && !(at > 0 && b[at - 1] == b'.') {
            out.push(at);
        }
        k = end;
    }
    out
}

/// The span to delete for a declaration: its whole line when nothing else is on it, else the text and the spaces after.
fn removal(t: &str, d: &Decl) -> (usize, usize) {
    let b = t.as_bytes();
    let line_start = t[..d.start].rfind('\n').map_or(0, |p| p + 1);
    let line_end = t[d.end..].find('\n').map_or(t.len(), |p| d.end + p);
    if t[line_start..d.start].trim().is_empty() && t[d.end..line_end].trim().is_empty() && line_end < t.len() {
        return (line_start, line_end + 1);
    }
    let mut e = d.end;
    while e < b.len() && b[e] == b' ' {
        e += 1;
    }
    (d.start, e)
}

type Edit = (usize, usize, String);

/// The edits that fold one aggregate's scalars into it, or `None` when a use of it is not understood.
fn fold(t: &str, open: usize, close: usize, decls: &[Decl], agg: &Aggregate, d: &Decl) -> Option<Vec<Edit>> {
    let b = t.as_bytes();
    let w = width(&agg.elem)?;
    let size = w * agg.count();
    let inside: Vec<&Decl> = decls.iter().filter(|o| o.offset > d.offset && o.offset < d.offset + size).collect();
    if inside.is_empty() {
        return None;
    }
    // every local inside the extent must be one of its elements
    if inside.iter().any(|o| o.ty != agg.elem || (o.offset - d.offset) % w != 0) {
        return None;
    }
    let mut edits: Vec<Edit> = vec![(d.start, d.ty_end, agg.view())];
    let declared = |n: &str| decls.iter().any(|o| o.name == n && o.ty == agg.name);
    for m in &inside {
        if decls.iter().filter(|o| o.name == m.name).count() != 1 {
            return None;
        }
        let member = format!("{}.{}", d.name, agg.member_name((m.offset - d.offset) / w));
        for at in occurrences(t, &m.name, open + 1, close) {
            if at >= m.start && at < m.end {
                continue;
            }
            let before = skip_ws_back(b, at);
            if before > 0 && b[before - 1] == b'&' {
                return None;
            }
            edits.push((at, at + m.name.len(), member.clone()));
        }
        let (s, e) = removal(t, m);
        edits.push((s, e, String::new()));
    }
    for at in occurrences(t, &d.name, open + 1, close) {
        if at >= d.start && at < d.end {
            continue;
        }
        let end = at + d.name.len();
        let next = skip_ws(b, end);
        // a constant element: name.member[i][j]
        if next < close && b[next] == b'.' {
            let ms = skip_ws(b, next + 1);
            let me = ident_end(b, ms)?;
            if t[ms..me] != agg.member {
                return None;
            }
            let mut k = skip_ws(b, me);
            let mut idx = Vec::new();
            while idx.len() < agg.dims.len() && k < close && b[k] == b'[' {
                let c = matching(b, k, b'[', b']')?;
                idx.push(number(&t[k + 1..c])?);
                k = skip_ws(b, c + 1);
            }
            if idx.len() != agg.dims.len() || idx.iter().zip(&agg.dims).any(|(i, n)| i >= n) {
                return None;
            }
            let last = t[..k].trim_end().len();
            let flat = idx.iter().zip(&agg.dims).fold(0, |acc, (i, n)| acc * n + i);
            edits.push((at, last, format!("{}.{}", d.name, agg.member_name(flat))));
            continue;
        }
        let before = skip_ws_back(b, at);
        let prev = if before > 0 { b[before - 1] } else { b' ' };
        // the address of the whole aggregate stays
        if prev == b'&' && !(next < close && (b[next] == b'[' || b[next] == b'.')) {
            continue;
        }
        // a whole copy into it: name = other;
        if next < close && b[next] == b'=' && b.get(next + 1) != Some(&b'=') && matches!(prev, b';' | b'{' | b'}') {
            let rs = skip_ws(b, next + 1);
            let re = ident_end(b, rs)?;
            let semi = skip_ws(b, re);
            if semi < close && b[semi] == b';' && declared(&t[rs..re]) && t[rs..re] != d.name {
                edits.push((rs, re, format!("*({} *)&{}", agg.view(), &t[rs..re])));
                continue;
            }
            return None;
        }
        // a whole copy out of it: other = name;
        if prev == b'=' && next < close && b[next] == b';' {
            let eq = before - 1;
            if eq > 0 && b"=<>!+-*/%&|^".contains(&b[eq - 1]) {
                return None;
            }
            let le = skip_ws_back(b, eq);
            let ls = ident_start(b, le)?;
            let lb = skip_ws_back(b, ls);
            if declared(&t[ls..le]) && t[ls..le] != d.name && (lb == 0 || matches!(b[lb - 1], b';' | b'{' | b'}')) {
                edits.push((at, end, format!("*({} *)&{}", agg.name, d.name)));
                continue;
            }
            return None;
        }
        return None;
    }
    Some(edits)
}

fn apply(t: &str, mut edits: Vec<Edit>) -> Option<String> {
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    for pair in edits.windows(2) {
        if pair[1].1 > pair[0].0 {
            return None;
        }
    }
    let mut out = t.to_string();
    for (s, e, r) in edits {
        out.replace_range(s..e, &r);
    }
    Some(out)
}

/// The value class of a scalar type: spellings of one type compare equal.
fn class(t: &str) -> Option<&'static str> {
    match t {
        "f32" | "float" => Some("f32"),
        "f64" | "double" => Some("f64"),
        "s32" | "int" | "signed" => Some("s32"),
        "u32" | "unsigned" => Some("u32"),
        "s16" | "short" => Some("s16"),
        "u16" => Some("u16"),
        "s8" | "char" => Some("s8"),
        "u8" => Some("u8"),
        "s64" => Some("s64"),
        "u64" => Some("u64"),
        _ => None,
    }
}

/// One declarator of a plain declaration `T a, b[N], c[R][C];` whose name is an m2c frame name `spXX`.
struct Plain {
    ty: String,
    name: String,
    offset: usize,
    dims: Vec<usize>,
    /// The declaration statement: from its type to just after its `;`.
    stmt: (usize, usize),
    /// The span of the type, for a retype.
    ty_span: (usize, usize),
    /// This declarator's span (name through its last `]`), and every declarator span of the statement.
    span: (usize, usize),
    siblings: Vec<(usize, usize)>,
    depth: usize,
}

impl Plain {
    fn count(&self) -> usize {
        self.dims.iter().product::<usize>().max(1)
    }
}

/// The plain declarations in the body: statements `T d1, d2...;` whose type is a scalar type (or one of m2c's
/// unknown-type names) and whose declarators are names with constant array bounds. Only `spXX` declarators are kept.
fn plain_declarations(t: &str, open: usize, close: usize) -> Vec<Plain> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = true;
    let mut i = open + 1;
    while i < close {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'{' || c == b'}' || c == b';' {
            if c == b'{' {
                depth += 1;
            } else if c == b'}' {
                depth = depth.saturating_sub(1);
            }
            start = true;
            i += 1;
            continue;
        }
        if !start {
            i += 1;
            continue;
        }
        start = false;
        let Some(te) = ident_end(b, i) else {
            i += 1;
            continue;
        };
        let ty = &t[i..te];
        if class(ty).is_none() && !ty.starts_with("M2C_UNK") {
            i = te;
            continue;
        }
        // the declarators
        let mut k = skip_ws(b, te);
        let mut decls: Vec<(String, Vec<usize>, (usize, usize))> = Vec::new();
        let mut ok = true;
        loop {
            let Some(ne) = ident_end(b, k) else {
                ok = false;
                break;
            };
            let ns = k;
            let mut dims = Vec::new();
            let mut j = skip_ws(b, ne);
            let mut last = ne;
            while j < close && b[j] == b'[' {
                let Some(cl) = matching(b, j, b'[', b']') else {
                    ok = false;
                    break;
                };
                match number(&t[j + 1..cl]) {
                    Some(n) if n > 0 => dims.push(n),
                    _ => {
                        ok = false;
                        break;
                    }
                }
                last = cl + 1;
                j = skip_ws(b, cl + 1);
            }
            if !ok {
                break;
            }
            decls.push((t[ns..ne].to_string(), dims, (ns, last)));
            if j < close && b[j] == b',' {
                k = skip_ws(b, j + 1);
                continue;
            }
            if j < close && b[j] == b';' {
                k = j + 1;
                break;
            }
            ok = false;
            break;
        }
        if !ok || decls.is_empty() {
            i = te;
            continue;
        }
        let siblings: Vec<(usize, usize)> = decls.iter().map(|d| d.2).collect();
        for (name, dims, span) in decls {
            let hex = name.strip_prefix("sp").filter(|h| !h.is_empty() && h.bytes().all(|c| c.is_ascii_hexdigit()));
            let Some(offset) = hex.and_then(|h| usize::from_str_radix(h, 16).ok()) else { continue };
            out.push(Plain {
                ty: ty.to_string(),
                name,
                offset,
                dims,
                stmt: (i, k),
                ty_span: (i, te),
                span,
                siblings: siblings.clone(),
                depth,
            });
        }
        start = true;
        i = k;
    }
    out
}

/// `[i][j]...` for the flat element `flat` of an array with `dims`.
fn subscript(dims: &[usize], flat: usize) -> String {
    let mut idx = Vec::new();
    let mut rest = flat;
    for k in (0..dims.len()).rev() {
        idx.push(rest % dims[k]);
        rest /= dims[k];
    }
    idx.reverse();
    idx.iter().map(|i| format!("[{i}]")).collect()
}

/// The edits that rewrite one local inside the plain array `agg` as its elements, or `None` when a use is not understood.
fn plain_member(t: &str, open: usize, close: usize, agg: &Plain, m: &Plain, w: usize) -> Option<Vec<Edit>> {
    let b = t.as_bytes();
    let base = (m.offset - agg.offset) / w;
    let mut edits = Vec::new();
    for at in occurrences(t, &m.name, open + 1, close) {
        if at >= m.stmt.0 && at < m.stmt.1 {
            continue;
        }
        let end = at + m.name.len();
        let before = skip_ws_back(b, at);
        let prev = if before > 0 { b[before - 1] } else { b' ' };
        if prev == b'>' && before > 1 && b[before - 2] == b'-' {
            return None;
        }
        let next = skip_ws(b, end);
        if m.dims.is_empty() {
            if next < close && (b[next] == b'[' || b[next] == b'.') {
                return None;
            }
            edits.push((at, end, format!("{}{}", agg.name, subscript(&agg.dims, base))));
        } else if next < close && b[next] == b'[' {
            let cl = matching(b, next, b'[', b']')?;
            let k = number(&t[next + 1..cl])?;
            if k >= m.dims[0] {
                return None;
            }
            edits.push((at, cl + 1, format!("{}{}", agg.name, subscript(&agg.dims, base + k))));
        } else {
            // a bare sub-array decays to the address of its first element
            if prev == b'&' || (next < close && b[next] == b'.') {
                return None;
            }
            edits.push((at, end, format!("&{}{}", agg.name, subscript(&agg.dims, base))));
        }
    }
    Some(edits)
}

/// The edits removing the declarators `gone` from their statements: the whole statement when none is left, else
/// the declarator list rewritten without them.
fn remove_declarators(t: &str, gone: &[&Plain]) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut stmts: Vec<(usize, usize)> = gone.iter().map(|p| p.stmt).collect();
    stmts.sort();
    stmts.dedup();
    for stmt in stmts {
        let here: Vec<(usize, usize)> = gone.iter().filter(|p| p.stmt == stmt).map(|p| p.span).collect();
        let siblings = &gone.iter().find(|p| p.stmt == stmt).unwrap().siblings;
        let kept: Vec<&str> = siblings.iter().filter(|s| !here.contains(s)).map(|s| &t[s.0..s.1]).collect();
        if kept.is_empty() {
            let d = Decl { ty: String::new(), name: String::new(), offset: 0, start: stmt.0, ty_end: stmt.0, end: stmt.1 };
            let (s, e) = removal(t, &d);
            edits.push((s, e, String::new()));
        } else {
            edits.push((siblings[0].0, siblings[siblings.len() - 1].1, kept.join(", ")));
        }
    }
    edits
}

/// The edits that fold the locals lying inside the plain frame array `agg` into it, or `None` when none can be.
fn plain_fold(t: &str, open: usize, close: usize, all: &[Plain], agg: &Plain) -> Option<Vec<Edit>> {
    let b = t.as_bytes();
    if agg.dims.is_empty() {
        return None;
    }
    // a block's array takes only the locals used inside that block
    let block = (agg.depth > 0).then(|| enclosing_block(b, open, agg.stmt.0)).flatten();
    if agg.depth > 0 && block.is_none() {
        return None;
    }
    let w = width(class(&agg.ty)?)?;
    let size = w * agg.count();
    let unique = |n: &str| all.iter().filter(|o| o.name == n).count() == 1;
    if !unique(&agg.name) {
        return None;
    }
    // m2c's integer-typed matrix holding float scalars: retype it only when it is used by name alone
    let agg_class = class(&agg.ty)?;
    let by_name_only = || {
        agg.siblings.len() == 1
            && occurrences(t, &agg.name, open + 1, close).into_iter().all(|at| {
                if at >= agg.stmt.0 && at < agg.stmt.1 {
                    return true;
                }
                let mut before = skip_ws_back(b, at);
                if before > 0 && b[before - 1] == b'&' {
                    before = skip_ws_back(b, before - 1);
                }
                let next = skip_ws(b, at + agg.name.len());
                before > 0 && matches!(b[before - 1], b'(' | b',') && next < close && matches!(b[next], b')' | b',')
            })
    };
    // the locals that lie wholly inside it, on its element grid, of its width
    let inside: Vec<(&Plain, &'static str)> = all
        .iter()
        .filter(|m| m.name != agg.name && m.offset > agg.offset && m.offset < agg.offset + size)
        .filter(|m| m.dims.len() <= 1 && unique(&m.name))
        .filter_map(|m| class(&m.ty).map(|c| (m, c)))
        .filter(|(m, c)| {
            width(c) == Some(w) && (m.offset - agg.offset) % w == 0 && m.offset + w * m.count() <= agg.offset + size
        })
        .collect();
    // the class the folded locals have: the array's own, or float when the array is an integer matrix m2c mistyped
    let mut want = agg_class;
    let mut retype: Option<String> = None;
    if matches!(agg_class, "s32" | "u32") && !inside.iter().any(|(_, c)| *c == agg_class) {
        if let Some((m, _)) = inside.iter().find(|(_, c)| *c == "f32") {
            if by_name_only() {
                want = "f32";
                retype = Some(m.ty.clone());
            }
        }
    }
    let mut edits: Vec<Edit> = Vec::new();
    let mut gone: Vec<&Plain> = Vec::new();
    for (m, c) in inside {
        if c != want {
            continue;
        }
        if block.is_some_and(|(s, e)| occurrences(t, &m.name, open + 1, close).into_iter().any(|at| !(at > s && at < e) && !(at >= m.stmt.0 && at < m.stmt.1))) {
            continue;
        }
        let Some(e) = plain_member(t, open, close, agg, m, w) else { continue };
        edits.extend(e);
        gone.push(m);
    }
    if gone.is_empty() {
        return None;
    }
    if let Some(r) = retype {
        edits.push((agg.ty_span.0, agg.ty_span.1, r));
    }
    edits.extend(remove_declarators(t, &gone));
    Some(edits)
}

/// The innermost block holding `at`, as (its `{`, its `}`).
fn enclosing_block(b: &[u8], open: usize, at: usize) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let start = (open + 1..at).rev().find(|&i| match b[i] {
        b'}' => {
            depth += 1;
            false
        }
        b'{' if depth == 0 => true,
        b'{' => {
            depth -= 1;
            false
        }
        _ => false,
    })?;
    Some((start, matching(b, start, b'{', b'}')?))
}

/// Grow a too-small out-buffer: m2c's `f32 sp20[2];` handed to a call, with `sp30` and `sp3C` read and never assigned
/// above it, is the one array the call wrote. Each child folds them in as elements of the array grown over them (to the
/// last one, and one past it), without the search's unnamed `volatile` frame filler.
fn grown(t: &str, open: usize, close: usize, all: &[Plain], agg: &Plain) -> Vec<Vec<Edit>> {
    let b = t.as_bytes();
    let Some(w) = class(&agg.ty).and_then(width) else { return vec![] };
    if agg.dims.len() != 1 || agg.depth != 0 || agg.siblings.len() != 1 || all.iter().filter(|o| o.name == agg.name).count() != 1 {
        return vec![];
    }
    let passed = occurrences(t, &agg.name, open + 1, close).into_iter().any(|at| {
        let before = skip_ws_back(b, at);
        let next = skip_ws(b, at + agg.name.len());
        !(at >= agg.stmt.0 && at < agg.stmt.1) && before > 0 && matches!(b[before - 1], b'(' | b',') && next < close && matches!(b[next], b')' | b',')
    });
    if !passed {
        return vec![];
    }
    let end = agg.offset + w * agg.count();
    // never plainly assigned and never address-taken: what it reads first (`sp30 *= k`), another name's write put there
    let unset = |m: &Plain| {
        m.dims.is_empty()
            && all.iter().filter(|o| o.name == m.name).count() == 1
            && occurrences(t, &m.name, open + 1, close).into_iter().all(|at| {
                let next = skip_ws(b, at + m.name.len());
                let assigned = b.get(next) == Some(&b'=') && b.get(next + 1) != Some(&b'=');
                let before = skip_ws_back(b, at);
                (at >= m.stmt.0 && at < m.stmt.1) || (!assigned && !(before > 0 && b[before - 1] == b'&'))
            })
    };
    let mut above: Vec<&Plain> = all.iter().filter(|m| m.offset >= end).collect();
    above.sort_by_key(|m| m.offset);
    let inside: Vec<&Plain> = above
        .into_iter()
        .take_while(|m| class(&m.ty) == class(&agg.ty) && (m.offset - agg.offset) % w == 0 && unset(m))
        .collect();
    // one stray read is weak evidence: m2c names each word the callee wrote that the body touches
    let Some(last) = inside.last().filter(|_| inside.len() > 1) else { return vec![] };
    let needed = (last.offset - agg.offset) / w + 1;
    if needed > MAX_ELEMENTS {
        return vec![];
    }
    let mut out = vec![];
    for size in [needed, needed + 1] {
        let wide = Plain { ty: agg.ty.clone(), name: agg.name.clone(), offset: agg.offset, dims: vec![size], stmt: agg.stmt, ty_span: agg.ty_span, span: agg.span, siblings: agg.siblings.clone(), depth: 0 };
        let mut edits: Vec<Edit> = vec![(agg.span.0, agg.span.1, format!("{}[{size}]", agg.name))];
        let mut gone = vec![];
        for m in &inside {
            let Some(e) = plain_member(t, open, close, &wide, m, w) else { return vec![] };
            edits.extend(e);
            gone.push(*m);
        }
        edits.extend(remove_declarators(t, &gone));
        let mut from = open + 1;
        while let Some(p) = t[from..close].find("volatile ") {
            let at = from + p;
            let stop = at + t[at..close].find(';').unwrap_or(0);
            from = at + 9;
            let Some(name) = t[at..stop].split('[').next().and_then(|d| d.split_whitespace().last()) else { continue };
            if t[at..stop].ends_with(']') && occurrences(t, name, open + 1, close).len() == 1 {
                let d = Decl { ty: String::new(), name: String::new(), offset: 0, start: at, ty_end: at, end: stop + 1 };
                let (s, e) = removal(t, &d);
                edits.push((s, e, String::new()));
            }
        }
        out.push(edits);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = struct_variants(source, name);
    let t: String = source.iter().collect();
    let name: String = name.iter().collect();
    if name.is_empty() || !t.is_ascii() {
        return out;
    }
    let Some((open, close)) = body(&t, &name) else { return out };
    let plain = plain_declarations(&t, open, close);
    let folds: Vec<Vec<Edit>> = plain.iter().filter_map(|a| plain_fold(&t, open, close, &plain, a)).collect();
    let mut push = |edits: Vec<Edit>| {
        if let Some(child) = apply(&t, edits) {
            let child: Vec<char> = child.chars().collect();
            if child != source && !out.iter().any(|(_, c)| c == &child) {
                out.push((cs(FAMILY), child));
            }
        }
    };
    for f in &folds {
        push(f.clone());
    }
    for edits in plain.iter().flat_map(|a| grown(&t, open, close, &plain, a)) {
        push(edits);
    }
    if folds.len() > 1 {
        push(folds.concat());
    }
    out
}

fn struct_variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let t: String = source.iter().collect();
    let name: String = name.iter().collect();
    if name.is_empty() || !t.is_ascii() {
        return Vec::new();
    }
    let Some((open, close)) = body(&t, &name) else { return Vec::new() };
    let types = aggregates(&t[..open]);
    if types.is_empty() {
        return Vec::new();
    }
    let decls = declarations(&t, open, close);
    let mut folds: Vec<(usize, Vec<Edit>)> = Vec::new();
    for d in &decls {
        let Some(k) = types.iter().position(|a| a.name == d.ty) else { continue };
        if t.contains(&types[k].view()) {
            continue;
        }
        if let Some(edits) = fold(&t, open, close, &decls, &types[k], d) {
            folds.push((k, edits));
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut push = |chosen: &[&(usize, Vec<Edit>)]| {
        let mut edits: Vec<Edit> = Vec::new();
        let mut kinds: Vec<usize> = Vec::new();
        for (k, e) in chosen {
            edits.extend(e.iter().cloned());
            if !kinds.contains(k) {
                kinds.push(*k);
            }
        }
        for k in kinds {
            edits.push((types[k].end, types[k].end, types[k].typedef()));
        }
        if let Some(child) = apply(&t, edits) {
            let child: Vec<char> = child.chars().collect();
            if child != source && !out.iter().any(|(_, c)| c == &child) {
                out.push((cs(FAMILY), child));
            }
        }
    };
    for f in &folds {
        push(&[f]);
    }
    if folds.len() > 1 {
        let all: Vec<&(usize, Vec<Edit>)> = folds.iter().collect();
        push(&all);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_scalar_aggregate_member.variants" => {
            if a.len() < 2 {
                return None;
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    // the display-list builder's loop (IDO 5.3 -O1), laid out one statement per line, as it stood at 59
    const BUILDER: &str = "typedef struct { f32 m[4][4]; } Mtx;\nextern s32 guMtxF2L(void *, void *);\nextern void func_800AFBBC(void *, void *, void *);\nextern void func_800B04BC(f32 *, f32, f32, f32);\nextern char D_8011FEB0[];\n\nvoid *f(u8 *arg0) {\n    Mtx spA0;\n    Mtx sp60;\n    s32 sp44;\n    f32 sp48;\n    f32 sp4C;\n    f32 sp50;\n    f32 sp54;\n    f32 sp5C;\n    f32 sp58;\n    f32 sp90;\n    f32 sp94;\n    f32 sp98;\n    func_800B04BC(&spA0.m[0][0], 0.0f, 0.0f, 1.0f);\n    sp60 = spA0;\n    sp44 = 0;\n    do {\n    sp54 = sp44 * 16.0f;\n    func_800AFBBC(&sp48, &spA0.m[0][0], &sp54);\n    sp90 = sp48;\n    sp94 = sp4C;\n    sp98 = sp50;\n    guMtxF2L(&sp60.m[0][0], (sp44 << 6) + D_8011FEB0);\n    } while (++sp44 < 8);\n    return arg0;\n}\n";

    #[test]
    fn translation_row_scalars_become_matrix_members() {
        let out = kids(BUILDER, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        let c = &out[0];
        assert!(c.contains("typedef struct { f32 m[4][4]; } Mtx;\ntypedef struct { f32 m00; f32 m01;"), "{c}");
        assert!(c.contains("f32 m33; } MtxFields;\n"), "{c}");
        assert!(c.contains("    Mtx spA0;\n    MtxFields sp60;\n    s32 sp44;\n"), "{c}");
        assert!(c.contains("    f32 sp58;\n    func_800B04BC(&spA0.m[0][0], 0.0f, 0.0f, 1.0f);\n"), "{c}");
        assert!(c.contains("    sp60 = *(MtxFields *)&spA0;\n"), "{c}");
        assert!(c.contains("    sp60.m30 = sp48;\n    sp60.m31 = sp4C;\n    sp60.m32 = sp50;\n"), "{c}");
        assert!(c.contains("    guMtxF2L(&sp60.m00, (sp44 << 6) + D_8011FEB0);\n"), "{c}");
        assert!(!c.contains("sp90") && !c.contains("sp94") && !c.contains("sp98"), "{c}");
        // spA0 covers 0xA0..0xDF: nothing of it changes
        assert!(!c.contains("spA0.m3"));
    }

    #[test]
    fn packed_declarations_are_removed_in_place() {
        let src = "typedef struct { f32 m[4][4]; } Mtx;\nvoid f(void) {\n    Mtx sp60; f32 sp90; f32 sp48; sp90 = sp48; g(&sp60.m[0][0]);\n}\n";
        let out = kids(src, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("    MtxFields sp60; f32 sp48; sp60.m30 = sp48; g(&sp60.m00);\n"), "{}", out[0]);
    }

    #[test]
    fn copies_out_of_the_aggregate_are_cast_back() {
        let src = "typedef struct { s32 w[4]; } Q;\nvoid f(void) {\n    Q sp20;\n    Q sp10;\n    s32 sp28;\n    sp28 = 3;\n    sp10 = sp20;\n    h(&sp10);\n}\n";
        let out = kids(src, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        let c = &out[0];
        assert!(c.contains("typedef struct { s32 w0; s32 w1; s32 w2; s32 w3; } QFields;"), "{c}");
        assert!(c.contains("    QFields sp20;\n    Q sp10;\n    sp20.w2 = 3;\n    sp10 = *(Q *)&sp20;\n    h(&sp10);\n"), "{c}");
    }

    #[test]
    fn declines_what_it_cannot_rewrite() {
        // an address-taken scalar
        let a = "typedef struct { f32 m[4][4]; } Mtx;\nvoid f(void) {\n    Mtx sp60;\n    f32 sp90;\n    g(&sp90);\n}\n";
        assert!(kids(a, "f").is_empty());
        // a variable element index
        let b = "typedef struct { f32 m[4][4]; } Mtx;\nvoid f(s32 i) {\n    Mtx sp60;\n    f32 sp90;\n    sp90 = sp60.m[i][0];\n}\n";
        assert!(kids(b, "f").is_empty());
        // a scalar of another type inside the extent
        let c = "typedef struct { f32 m[4][4]; } Mtx;\nvoid f(void) {\n    Mtx sp60;\n    s16 sp90;\n    sp90 = 1;\n}\n";
        assert!(kids(c, "f").is_empty());
        // a scalar off the element grid
        let d = "typedef struct { s32 w[4]; } Q;\nvoid f(void) {\n    Q sp20;\n    s32 sp22;\n    sp22 = 1;\n}\n";
        assert!(kids(d, "f").is_empty());
        // nothing inside the aggregate
        let e = "typedef struct { f32 m[4][4]; } Mtx;\nvoid f(void) {\n    Mtx sp60;\n    f32 sp58;\n    sp58 = 1.0f;\n}\n";
        assert!(kids(e, "f").is_empty());
        // a type that is not one scalar array
        let g = "typedef struct { f32 x; f32 y; } V;\nvoid f(void) {\n    V sp60;\n    f32 sp64;\n    sp64 = 1.0f;\n}\n";
        assert!(kids(g, "f").is_empty());
    }

    #[test]
    fn two_aggregates_give_each_and_both() {
        let src = "typedef struct { s32 w[4]; } Q;\nvoid f(void) {\n    Q sp40;\n    s32 sp44;\n    Q sp20;\n    s32 sp2C;\n    sp44 = 1;\n    sp2C = 2;\n}\n";
        let out = kids(src, "f");
        assert_eq!(out.len(), 3, "{out:#?}");
        let both = out.iter().find(|c| c.contains("sp40.w1 = 1;") && c.contains("sp20.w3 = 2;")).expect("combined child");
        assert_eq!(both.matches("} QFields;").count(), 1, "{both}");
    }

    // the GCC matrix builder (SN GCC 2.7.2 -O2): the translation row as three scalars inside a plain 4x4 array
    const GCC_MATRIX: &str = "void guRotateRPYF(float mf[4][4], float r, float p, float h);\nvoid guScaleF(float mf[4][4], f32 x, f32 y, f32 z);\nvoid guMtxCatF(float a[4][4], float b[4][4], float c[4][4]);\nextern f32 D_1, D_2, D_3, D_4;\n\nvoid f(void *mtx) {\n    float sp10[4][4];\n    f32 sp40, sp44, sp48;\n    float sp50[4][4];\n\n    guRotateRPYF(sp10, 0.0f, D_4, 0.0f);\n    sp40 = D_1;\n    sp44 = D_2;\n    sp48 = D_3;\n    guScaleF(sp50, D_4, 1.0f, D_4);\n    guMtxCatF(sp50, sp10, sp10);\n}\n";

    #[test]
    fn scalars_inside_a_plain_matrix_become_its_elements() {
        let out = kids(GCC_MATRIX, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        let c = &out[0];
        assert!(c.contains("void f(void *mtx) {\n    float sp10[4][4];\n    float sp50[4][4];\n\n"), "{c}");
        assert!(c.contains("    sp10[3][0] = D_1;\n    sp10[3][1] = D_2;\n    sp10[3][2] = D_3;\n"), "{c}");
        assert!(c.contains("    guMtxCatF(sp50, sp10, sp10);\n"), "{c}");
        assert!(!c.contains("sp40") && !c.contains("sp44") && !c.contains("sp48"), "{c}");
    }

    #[test]
    fn a_block_local_sub_array_folds_and_another_type_stays() {
        // IDO 7.1: `f32 spAC[2]` (block-local) lies at sp7C[12..13]; spB4 (an unknown type) is left alone
        let src = "void f(s32 a) {\n    M2C_UNK32 spB4;\n    f32 sp7C[16];\n    if (a == 0) {\n        f32 spAC[2];\n        ident(&sp7C);\n        spAC[0] = D_1;\n        spAC[1] = 500.0f;\n        spB4 = D_2;\n        g(spAC[0], spAC[1], spB4);\n        h(spAC);\n    }\n}\n";
        let out = kids(src, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        let c = &out[0];
        assert!(c.contains("    if (a == 0) {\n        ident(&sp7C);\n        sp7C[12] = D_1;\n        sp7C[13] = 500.0f;\n"), "{c}");
        assert!(c.contains("        g(sp7C[12], sp7C[13], spB4);\n        h(&sp7C[12]);\n"), "{c}");
        assert!(c.contains("    M2C_UNK32 spB4;\n") && !c.contains("spAC"), "{c}");
    }

    #[test]
    fn an_integer_matrix_passed_by_name_takes_the_float_type() {
        let src = "void f(void) {\n    s32 sp10[16];\n    f32 sp40;\n    rot(sp10, 1.0f);\n    sp40 = D_1;\n    out(&sp10, 0);\n}\n";
        let out = kids(src, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("    f32 sp10[16];\n    rot(sp10, 1.0f);\n    sp10[12] = D_1;\n    out(&sp10, 0);\n"), "{}", out[0]);
        // indexed as integers somewhere: the float scalar stays outside it
        let used = "void f(void) {\n    s32 sp10[16];\n    f32 sp40;\n    sp10[0] = 1;\n    sp40 = D_1;\n}\n";
        assert!(kids(used, "f").is_empty());
    }

    #[test]
    fn one_declarator_of_a_list_is_removed() {
        let src = "void f(void) {\n    f32 sp30[8];\n    f32 sp44, sp60, sp48;\n    g(sp30);\n    sp44 = 1.0f;\n    sp48 = sp60;\n}\n";
        let out = kids(src, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("    f32 sp30[8];\n    f32 sp60;\n    g(sp30);\n    sp30[5] = 1.0f;\n    sp30[6] = sp60;\n"), "{}", out[0]);
    }

    #[test]
    fn plain_arrays_decline_what_they_cannot_rewrite() {
        // a variable index into the sub-array
        let a = "void f(s32 i) {\n    f32 sp10[16];\n    f32 sp40[2];\n    sp40[i] = 1.0f;\n    g(sp10);\n}\n";
        assert!(kids(a, "f").is_empty());
        // the array is declared in a block and the scalar is used outside it
        let b = "void f(s32 i) {\n    f32 sp40;\n    if (i) {\n        f32 sp10[16];\n        g(sp10);\n    }\n    sp40 = 1.0f;\n}\n";
        assert!(kids(b, "f").is_empty());
        // off the element grid, another width, past the end, nothing inside
        let c = "void f(void) {\n    f32 sp10[4];\n    f32 sp12;\n    s16 sp14;\n    f32 sp1C[2];\n    f32 sp24;\n    sp12 = sp24; sp14 = 1; sp1C[0] = 0.0f;\n    g(sp10);\n}\n";
        assert!(kids(c, "f").is_empty());
        // a scalar that is subscripted is not a scalar m2c split off
        let d = "void f(void) {\n    f32 sp10[4];\n    f32 *sp14;\n    g(sp10);\n}\n";
        assert!(kids(d, "f").is_empty());
    }

    #[test]
    fn a_block_array_takes_the_scalar_used_inside_it() {
        let src = "void f(s32 i) {\n    f32 sp50;\n    if (i) {\n        f32 sp48[4];\n        mul(sp48);\n        g(sp50);\n    }\n}\n";
        let out = kids(src, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("        f32 sp48[4];\n        mul(sp48);\n        g(sp48[2]);\n") && !out[0].contains("sp50"), "{}", out[0]);
    }

    #[test]
    fn an_out_buffer_grows_over_the_scalars_the_call_wrote() {
        let src = "void f(f32 k) {\n    f32 sp20[2];\n    f32 sp30;\n    f32 sp3C;\n    volatile s32 pad[7];\n    copy(src, sp20);\n    sp20[1] *= k;\n    sp30 *= k;\n    sp3C *= k;\n}\n";
        let assigned = src.replace("sp30 *= k;", "sp30 = k;");
        assert!(kids(&assigned, "f").is_empty(), "a scalar the body sets is its own value");
        let out = kids(src, "f");
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[0].contains("f32 sp20[8];") && out[1].contains("f32 sp20[9];"), "{out:#?}");
        assert!(out[1].contains("sp20[4] *= k;") && out[1].contains("sp20[7] *= k;") && !out[1].contains("pad") && !out[1].contains("sp30"), "{}", out[1]);
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        let src = "u:typedef struct \\B s32 w\\L4\\R; \\D Q;\\Nvoid f\\Pvoid\\Q \\B\\N    Q sp20;\\N    s32 sp24;\\N    sp24 \\E 1;\\N\\D\\N";
        let answer = dispatch("frame_scalar_aggregate_member.variants", &[src, "u:f"]).unwrap();
        assert!(answer.starts_with("[(") && answer != "[]", "{answer}");
        assert!(dispatch("frame_scalar_aggregate_member.variants", &["u:x"]).is_none());
    }
}
