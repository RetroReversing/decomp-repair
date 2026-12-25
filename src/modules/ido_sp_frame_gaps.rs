//! Rust-only repair: give every `spXX` local of an IDO function the frame home its name says, by declaring the
//! `spXX` locals highest offset first and filling each hole between two homes with an unused pad local, or by
//! growing the lower local (an array, or an address-taken scalar made an array) up to the home above it.
//!
//! ```text
//! void f(OSThread *t) {                         void f(OSThread *t) {
//!     s32 sp5C;                                     s32 sp88C;
//!     s32 sp88C;                                    s32 pad884[2];
//!     OSMesg sp880;                                 OSMesg sp880;
//!     char sp68[0x7F0];                  ->         char sp68[0x7F0];
//!     s32 sp60;                                     s32 pad858[10];      (or sp68[0x818])
//!     u16 sp30;                                     s32 sp60; s32 sp5C; ...
//!     ...                                           u16 sp30[0xC];      (&sp30 -> sp30, sp30 -> sp30[0])
//!     osContGetReadData(&sp30);                     ...
//!     x = sp30;                                     osContGetReadData(sp30);
//! }                                                 x = sp30[0];
//! ```
//!
//! Why (N64 IDO 5.3 `-O1 -mips1 -G 0`, a 672-instruction fault-screen thread, 812 -> 400 with these edits alone, then
//! 0 with its matched predecessors as compiler context): at `-O1` every declared local has a frame home, laid out
//! top-down in declaration order. Measured with small probes under that compiler: a scalar takes its own size and
//! alignment (a `u16` after an `s32` at 0x2C sits at 0x2A, an `s32` after it at 0x24... aligned down), an `f64` aligns
//! to 8, and an array or struct aligns to at least 4 (`u8 p[0x12]` below 0x34 lands at 0x20, not 0x22). m2c names
//! each local by the target's offset, but drops the unused locals that pushed the homes apart (here two words at 0x884,
//! one at 0x64 and two at 0x50) and sizes buffers and pads from what it saw read (`u16 sp30` for a four-controller
//! `OSContPad` array at 0x30..0x48). `ido_sp_declaration_order` sorts the `spXX` locals but fills holes only with the
//! draft's own other locals, so the frame kept every home after the first hole wrong. A hole that a 4-aligned pad
//! cannot leave (a `u16` must start at 0x30 under a home at 0x48) is closed by growing the lower local into an array;
//! a scalar grown that way has its uses rewritten (`&x` -> `x`, `x` -> `x[0]`), which also gives the target's
//! `addiu; lhu 0(..)` read of the element instead of a direct `lhu 0x30($sp)`.
//!
//! With the target's code, the frame's top closes the last hole: the first home ends where the frame does (`addiu $sp,
//! $sp, -0x48`), so unused locals declared before every `spXX` one are padded too (`s32 pad20[10]; s16 sp1E; s16 sp1C;`),
//! and one `spXX` local is enough. Two twin 108-instruction updaters (N64 IDO 7.1 `-g3 -O1 -mips1`) were exact but for
//! those 40 bytes, 16 -> 0.
//!
//! A frame can be short with every home in place: an unread local declared after the last named one sits between it and
//! the saved registers (a 171-instruction N64 function, `-0x50` against `-0x58` with its buffer ending at the top,
//! 28 -> 0 with one `s32`). When the space between the highest register save and the lowest home is a word or more,
//! children with one and two unread words there are offered; the exact count isn't derived from the frame.
//!
//! Children: pads first (growing only where no pad fits), and growth first (a pad where nothing can grow). The draft's
//! other locals follow the named ones. A plain one nothing reads (`f32 temp;`, a search's `s32 __repair_unused_frame_0;`)
//! has a home as well and makes the frame larger, so when there is one, each child comes without those first, then
//! with them (27 -> 0 on a 138-instruction updater, whose hole of seven words was between `sp38` and `sp18`).
//!
//! A local kept in a register has a home at `-O1` too, so the holes are often the draft's own `register` locals: one more
//! child takes the `register` and `spXX` locals out of inner blocks, drops the scalars nothing reads and fills the holes
//! from the top down with the remaining locals, those named after `$s0`..`$s7` first and in that order, with a pad only
//! where none is left (N64 IDO 5.3 `-O1 -mips1`, a 231-instruction spawner, 70 -> 0; each of those edits alone is worse).
//!
//! An array or a word can't end a hole at a halfword or byte home (`s16 sp84` with calls writing the 22 bytes above it),
//! so that hole is words, then a halfword or byte pad down to the home (`s32 pad88[5]; s16 pad86; s16 sp84;`, 232 -> 0).
//!
//! The same pad is offered in an inner block, where the frame says nothing about the homes, when the code itself writes past
//! the named scalars: `bzero((u8 *)&sp7C + 0xE, 0x10)` beside `s16 sp84; s32 sp80; s32 sp7C;` is a record that ends at 0x9A,
//! of which m2c named three members (`written_past`; the 232 -> 0 above).
//!
//! Gaps and a pad below the lowest home can each leave the score unchanged and be exact together, so children with both
//! are offered: the whole room below that home and one and two words less, which ugen may keep for itself (a
//! 5608-instruction screen, 2884 -> 0 with a room of five words and three or four declared). Pads this module declared
//! before (`pad6C`) are dropped first, so a second run lays the frame out again instead of padding its pads.
//!
//! Sizes come from scalar and pointer types and from the simple typedefs of the header and the file (aliases and
//! structs of such members, `OSMesg` and `OSMesgQueue` here); a local of any other type keeps its home unchecked.
//! Hypothesis (IDO is proprietary): the same top-down layout holds at `-O2` for the locals that stay in memory;
//! the children are judged as usual.
use std::collections::{BTreeMap, HashMap, HashSet};

use super::csource::find;
use super::declaration_front::{declaration_block_of, is_declaration};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_sp_frame_gaps";
/// The largest hole this fills: a bigger one is more likely a missing aggregate than a pad.
const MAX_GAP: usize = 0x1000;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Debug)]
pub(super) struct Local {
    pub(super) line: String,
    pub(super) indent: String,
    pub(super) ty: String,
    pub(super) name: String,
    /// `Some(n)` for an array of `n` elements (one dimension; deeper arrays are left alone).
    pub(super) count: Option<usize>,
    /// Size of one element, when the type is a known scalar, pointer or simple typedef.
    pub(super) elem: Option<usize>,
    /// Alignment of one element.
    pub(super) elem_align: usize,
    /// A struct typedef: aligned like an array, to at least a word.
    pub(super) aggregate: bool,
    pub(super) offset: Option<usize>,
}

impl Local {
    pub(super) fn size(&self) -> Option<usize> {
        Some(self.elem? * self.count.unwrap_or(1))
    }
    pub(super) fn align(&self) -> Option<usize> {
        self.elem?;
        Some(if self.count.is_some() || self.aggregate { self.elem_align.max(4) } else { self.elem_align })
    }
}

fn parse_hex_offset(name: &str) -> Option<usize> {
    let hex = name.strip_prefix("sp")?;
    if hex.is_empty() || hex.len() > 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    usize::from_str_radix(hex, 16).ok()
}

fn parse_int(s: &str) -> Option<usize> {
    let t = s.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

fn scalar_size(ty: &str) -> Option<usize> {
    if ty.contains('*') {
        return Some(4);
    }
    let words: Vec<&str> =
        ty.split_whitespace().filter(|w| !matches!(*w, "const" | "volatile" | "register" | "signed")).collect();
    match words.as_slice() {
        // m2c's name for a type it could not tell: a word, or the width its suffix says.
        ["M2C_UNK"] | ["M2C_UNK32"] => Some(4),
        ["M2C_UNK16"] => Some(2),
        ["M2C_UNK8"] => Some(1),
        ["s8"] | ["u8"] | ["char"] | ["unsigned", "char"] => Some(1),
        ["s16"] | ["u16"] | ["short"] | ["unsigned", "short"] => Some(2),
        ["s32"] | ["u32"] | ["f32"] | ["int"] | ["float"] | ["long"] | ["unsigned"] | ["unsigned", "int"]
        | ["unsigned", "long"] => Some(4),
        ["s64"] | ["u64"] | ["f64"] | ["double"] | ["long", "long"] | ["unsigned", "long", "long"] => Some(8),
        _ => None,
    }
}

/// (size, alignment, is a struct) of the typedef names the source and header define simply enough to lay out.
pub(super) type Types = HashMap<String, (usize, usize, bool)>;

fn type_shape(ty: &str, types: &Types) -> Option<(usize, usize, bool)> {
    if let Some(size) = scalar_size(ty) {
        return Some((size, size, false));
    }
    let words: Vec<&str> =
        ty.split_whitespace().filter(|w| !matches!(*w, "const" | "volatile" | "register" | "struct")).collect();
    match words.as_slice() {
        [one] => types.get(*one).copied(),
        _ => None,
    }
}

/// Simple typedefs, in order: `typedef <scalar or pointer> T;` and `typedef struct [tag] { members } T;` whose members
/// are scalars, pointers, known typedefs or one-dimensional arrays of them (a struct tag is known by its typedef).
pub(super) fn typedefs(text: &str) -> Types {
    let mut types = Types::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while let Some(at) = text_find(&chars, "typedef", i) {
        let mut depth = 0i32;
        let mut end = at;
        while end < chars.len() {
            match chars[end] {
                '{' => depth += 1,
                '}' => depth -= 1,
                ';' if depth == 0 => break,
                _ => {}
            }
            end += 1;
        }
        let stmt: String = chars[at + 7..end.min(chars.len())].iter().collect();
        i = end + 1;
        let stmt = stmt.trim();
        let (body, name) = match (stmt.find('{'), stmt.rfind('}')) {
            (Some(open), Some(close)) if open < close => (Some((&stmt[..open], &stmt[open + 1..close])), stmt[close + 1..].trim()),
            _ => {
                let start = stmt.rfind(|c: char| !is_ident(c)).map_or(0, |k| k + 1);
                (None, &stmt[start..])
            }
        };
        if name.is_empty() || !name.chars().all(is_ident) {
            continue;
        }
        let shape = match body {
            None => {
                let ty = stmt[..stmt.len() - name.len()].trim();
                if ty.contains('(') || ty.contains('[') {
                    None
                } else {
                    type_shape(ty, &types)
                }
            }
            Some((head, members)) => {
                if !head.trim().starts_with("struct") {
                    None
                } else {
                    struct_shape(members, &types)
                }
            }
        };
        if let Some(shape) = shape {
            types.insert(name.to_string(), shape);
            if let Some((head, _)) = body {
                if let Some(tag) = head.trim().strip_prefix("struct").map(str::trim).filter(|t| !t.is_empty()) {
                    types.entry(tag.to_string()).or_insert(shape);
                }
            }
        }
    }
    types
}

fn text_find(chars: &[char], word: &str, from: usize) -> Option<usize> {
    let key: Vec<char> = word.chars().collect();
    (from..chars.len()).find(|&i| {
        chars[i..].starts_with(&key)
            && (i == 0 || !is_ident(chars[i - 1]))
            && chars.get(i + key.len()).map_or(true, |&c| !is_ident(c))
    })
}

fn struct_shape(members: &str, types: &Types) -> Option<(usize, usize, bool)> {
    let (mut size, mut align) = (0usize, 1usize);
    for member in members.split(';').map(str::trim).filter(|m| !m.is_empty()) {
        if member.contains(['{', '}', '(', ':']) {
            return None;
        }
        for (k, decl) in member.split(',').enumerate() {
            let decl = decl.trim();
            let (decl, count) = match decl.find('[') {
                Some(at) => (&decl[..at], parse_int(decl[at + 1..].trim_end_matches(']'))?),
                None => (decl, 1),
            };
            let start = decl.rfind(|c: char| !is_ident(c)).map_or(0, |i| i + 1);
            // `T a, *b;`: the type is the first declarator's text before its name.
            let ty = if k == 0 { decl[..start].to_string() } else { String::new() };
            let first: String = member[..member.find(|c: char| c == ',').unwrap_or(member.len())].to_string();
            let base = if k == 0 { ty } else {
                let s0 = first.rfind(|c: char| !is_ident(c)).map_or(0, |i| i + 1);
                first[..s0].trim_end_matches('*').to_string() + if decl[..start].contains('*') { "*" } else { "" }
            };
            let (msize, malign, _) = type_shape(base.trim(), types)?;
            size = size.div_ceil(malign) * malign + msize * count;
            align = align.max(malign);
        }
    }
    (size > 0).then(|| (size.div_ceil(align) * align, align, true))
}

/// `struct [tag] { members } name;` on one line, with members `struct_shape` can lay out.
fn parse_inline_struct(line: &str, body: &str, types: &Types) -> Option<Local> {
    let rest = body.strip_prefix("struct")?;
    let (open, close) = (rest.find('{')?, rest.rfind('}')?);
    let (tag, name) = (rest[..open].trim(), rest.get(close + 1..)?.trim());
    if !tag.chars().all(is_ident) || name.is_empty() || !name.chars().all(is_ident) {
        return None;
    }
    let (elem, elem_align, aggregate) = struct_shape(rest.get(open + 1..close)?, types)?;
    Some(Local {
        line: line.to_string(),
        indent: line.chars().take_while(|c| c.is_whitespace() && *c != '\n').collect(),
        ty: body[..body.len() - name.len()].trim().to_string(),
        name: name.to_string(),
        count: None,
        elem: Some(elem),
        elem_align,
        aggregate,
        offset: parse_hex_offset(name),
    })
}

/// `TYPE name;` or `TYPE name[N];`, one declarator, no initializer.
pub(super) fn parse_local(line: &str, types: &Types) -> Option<Local> {
    let body = line.trim().strip_suffix(';')?;
    if let Some(local) = parse_inline_struct(line, body, types) {
        return Some(local);
    }
    if let Some(name) = function_pointer(body) {
        return Some(Local {
            line: line.to_string(),
            indent: line.chars().take_while(|c| c.is_whitespace() && *c != '\n').collect(),
            ty: body.to_string(),
            name,
            count: None,
            elem: Some(4),
            elem_align: 4,
            aggregate: false,
            offset: None,
        });
    }
    if body.contains(['=', ',', '(', '{', '}'])
        || ["static ", "extern ", "typedef ", "struct {", "union "].iter().any(|p| body.starts_with(p))
    {
        return None;
    }
    let (decl, count) = match body.find('[') {
        Some(at) => {
            let rest = &body[at + 1..];
            let close = rest.find(']')?;
            if !rest[close + 1..].trim().is_empty() {
                return None;
            }
            (&body[..at], Some(parse_int(&rest[..close])?))
        }
        None => (body, None),
    };
    let decl = decl.trim_end();
    let start = decl.rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_').map_or(0, |i| i + 1);
    let name = &decl[start..];
    let ty = decl[..start].trim();
    if name.is_empty() || ty.is_empty() || name.as_bytes()[0].is_ascii_digit() {
        return None;
    }
    let indent: String = line.chars().take_while(|c| c.is_whitespace() && *c != '\n').collect();
    Some(Local {
        line: line.to_string(),
        indent,
        ty: ty.to_string(),
        name: name.to_string(),
        count,
        elem: type_shape(ty, types).map(|t| t.0),
        elem_align: type_shape(ty, types).map_or(1, |t| t.1),
        aggregate: type_shape(ty, types).is_some_and(|t| t.2),
        offset: parse_hex_offset(name),
    })
}

/// The name `T (*name)(args)` declares: a function pointer takes a word of the frame like any other scalar.
fn function_pointer(body: &str) -> Option<String> {
    let text = cs(body);
    let shape = re(r"^[A-Za-z_][\w ]*?[\s*]+\(\s*\*\s*([A-Za-z_]\w*)\s*\)\s*\([^(){};=]*\)$");
    let found = shape.search(&text, 0)?;
    Some(text[found[2]?..found[3]?].iter().collect())
}

/// A `static` or `extern` line among the locals: it declares nothing in the frame, so the layout is the others'.
pub(super) fn frameless(line: &str) -> bool {
    let t = line.trim();
    (t.starts_with("static ") || t.starts_with("extern ")) && t.ends_with(';')
}

/// A line without its comments (`u16 sp154;   /* compiler-managed */`, as m2c's own drafts write a local): what the
/// declaration says. A comment that does not end on the line is left, so the line reads as no declaration.
pub(super) fn uncommented(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        match (rest.find("/*"), rest.find("//")) {
            (Some(a), b) if b.is_none_or(|b| a < b) => {
                let Some(close) = rest[a + 2..].find("*/") else { break };
                out.push_str(&rest[..a]);
                rest = &rest[a + 2 + close + 2..];
            }
            (_, Some(b)) => {
                out.push_str(&rest[..b]);
                rest = &rest[rest.trim_end_matches(['\n', '\r']).len()..];
                break;
            }
            _ => break,
        }
    }
    out.push_str(rest);
    out
}

/// The function with the comments of its leading declarations taken out (m2c writes `u64 sp80;   /* compiler-managed */`),
/// for the modules that read those lines as they are: with one, the declarations ended at that line and the locals
/// after it were never laid out. `None` when no declaration has a comment.
pub(super) fn plain_declarations(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let (start, end) = find(source, name)?;
    let body: String = source[start..end].iter().collect();
    let mut out = String::with_capacity(body.len());
    let mut lines = body.split_inclusive('\n');
    for line in lines.by_ref() {
        out.push_str(line);
        if line.contains('{') {
            break;
        }
    }
    let (mut changed, mut declaring) = (false, true);
    for line in lines {
        if declaring && !line.trim().is_empty() {
            let code = uncommented(line);
            if !frame_line(&code) {
                declaring = false;
            } else if code != line {
                out.push_str(code.trim_end());
                out.push_str(&line[line.trim_end_matches(['\n', '\r']).len()..]);
                changed = true;
                continue;
            }
        }
        out.push_str(line);
    }
    changed.then(|| source[..start].iter().copied().chain(out.chars()).chain(source[end..].iter().copied()).collect())
}

/// A line of the leading declarations as the frame modules read them: a plain one, a function pointer, or a
/// `static`/`extern` (which may have an initializer).
pub(super) fn frame_line(line: &str) -> bool {
    is_declaration(line) || frameless(line) || line.trim().strip_suffix(';').is_some_and(|b| function_pointer(b).is_some())
}

fn align_down(value: usize, align: usize) -> usize {
    value / align * align
}

/// Where IDO puts a local of `size`/`align` declared right after one whose home starts at `cursor`.
pub(super) fn place(cursor: usize, size: usize, align: usize) -> Option<usize> {
    Some(align_down(cursor.checked_sub(size)?, align))
}

#[derive(Clone, Debug)]
enum Fix {
    /// An unused pad of this many bytes declared just above the local.
    Pad(usize),
    /// Words, then a halfword or byte pad or both, down to a home no array can end above.
    PadTail,
    /// The local grown to this many elements.
    Grow(usize),
}

/// The names the pads get: `pad` and the offset each starts at, never one the file has.
pub(super) struct Pads<'a> {
    pub(super) taken: &'a HashSet<String>,
}

impl Pads<'_> {
    fn name(&self, at: usize) -> String {
        let mut pad = format!("pad{at:X}");
        while self.taken.contains(&pad) {
            pad.push('_');
        }
        pad
    }

    /// The pad declarations above `local`, whose neighbour above starts at `cursor`.
    fn above(&self, local: &Local, fix: &Fix, cursor: usize) -> String {
        let (indent, end) = (&local.indent, local.offset.unwrap() + local.size().unwrap_or(0));
        let words_at = end.div_ceil(4) * 4;
        match fix {
            Fix::Grow(_) => String::new(),
            Fix::Pad(bytes) if bytes % 4 == 0 => format!("{indent}s32 {}[{}];\n", self.name(words_at), bytes / 4),
            Fix::Pad(bytes) => format!("{indent}u8 {}[{bytes:#X}];\n", self.name(words_at)),
            Fix::PadTail => {
                let mut out = String::new();
                let words = (cursor / 4).saturating_sub(words_at / 4);
                if words > 0 {
                    out.push_str(&format!("{indent}s32 {}[{words}];\n", self.name(words_at)));
                }
                if end.div_ceil(2) * 2 < words_at {
                    out.push_str(&format!("{indent}s16 {};\n", self.name(end.div_ceil(2) * 2)));
                }
                if end % 2 == 1 {
                    out.push_str(&format!("{indent}u8 {};\n", self.name(end)));
                }
                out
            }
        }
    }
}

/// The pad that puts a scalar at a home whose end no word boundary meets.
fn tail_fix(local: &Local, home: usize) -> Option<Fix> {
    (local.count.is_none() && !local.aggregate && (home + local.size()?) % 4 != 0).then_some(Fix::PadTail)
}

fn pad_fix(cursor: usize, size: usize, align: usize, home: usize) -> Option<Fix> {
    let hole = cursor - home;
    let fits = |bytes: usize| cursor.checked_sub(bytes).and_then(|low| place(align_down(low, 4), size, align)) == Some(home);
    (1..=hole / 4).map(|w| w * 4).find(|&b| fits(b)).or_else(|| (1..=hole).find(|&b| fits(b))).map(Fix::Pad)
}

fn grow_fix(local: &Local, cursor: usize, home: usize) -> Option<Fix> {
    let elem = local.elem?;
    if local.aggregate {
        return None;
    }
    let count = (cursor - home) / elem;
    if count <= local.count.unwrap_or(1) || count < 2 {
        return None;
    }
    (place(cursor, elem * count, local.elem_align.max(4)) == Some(home)).then_some(Fix::Grow(count))
}

pub(super) fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `&name` -> `name` and every other `name` -> `name[0]` in `code` (the statements after the declarations).
fn scalar_to_array_uses(code: &str, name: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    let key: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(code.len() + 16);
    let mut i = 0;
    while i < chars.len() {
        let at_word = chars[i..].starts_with(&key)
            && (i == 0 || !is_ident(chars[i - 1]))
            && chars.get(i + key.len()).map_or(true, |&c| !is_ident(c));
        if !at_word {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        // An address-of right before the name: drop it (the array decays to the same address).
        let trimmed = out.trim_end().to_string();
        let addr = trimmed.ends_with('&') && !trimmed.ends_with("&&");
        if addr {
            out.truncate(trimmed.len() - 1);
            out.push_str(name);
        } else {
            out.push_str(name);
            out.push_str("[0]");
        }
        i += key.len();
    }
    out
}

/// Whether `code` takes `name`'s address: only such a scalar may become an array (a register-kept one has no array
/// shape in the original's code).
fn address_taken(code: &str, name: &str) -> bool {
    let chars: Vec<char> = code.chars().collect();
    let key: Vec<char> = name.chars().collect();
    (0..chars.len()).any(|i| {
        chars[i..].starts_with(&key)
            && (i == 0 || !is_ident(chars[i - 1]))
            && chars.get(i + key.len()).map_or(true, |&c| !is_ident(c))
            && chars[..i].iter().rev().find(|c| !c.is_whitespace()) == Some(&'&')
            && (i < 2 || chars[..i].iter().rev().filter(|c| !c.is_whitespace()).nth(1) != Some(&'&'))
    })
}

/// The size of the frame the target opens (its first `addiu $sp, $sp, -N`): where the first local's home ends.
fn frame_top(asm: &str) -> Option<usize> {
    asm.lines().find_map(|line| {
        let words: Vec<&str> = line.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
        let at = words.windows(4).find(|w| w[0] == "addiu" && w[1] == "$sp" && w[2] == "$sp")?;
        parse_int(at[3].strip_prefix('-')?)
    })
}

/// Where the registers the prologue saves end (`sw $ra/$sN/$fp, X($sp)` before the first call).
fn saved_end(asm: &str) -> Option<usize> {
    asm.lines()
        .take_while(|line| !line.split_whitespace().any(|w| w == "jal" || w == "jalr"))
        .filter_map(|line| {
            let words: Vec<&str> = line.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
            let at = words.windows(3).find(|w| w[0] == "sw" && (w[1] == "$ra" || w[1] == "$fp" || w[1].starts_with("$s")) && w[1] != "$sp")?;
            Some(parse_int(at[2].strip_suffix("($sp)")?)? + 4)
        })
        .max()
}

fn layout(sp: &[Local], top: Option<usize>, prefer_pad: bool, code: &str) -> Vec<Option<Fix>> {
    let mut fixes = vec![None; sp.len()];
    for i in 0..sp.len() {
        // The first home ends at the frame's top, when the target's code says where that is.
        let Some(cursor) = (if i == 0 { top } else { sp[i - 1].offset }) else { continue };
        let local = &sp[i];
        let home = local.offset.unwrap();
        let (Some(size), Some(align)) = (local.size(), local.align()) else { continue };
        let Some(at) = place(cursor, size, align) else { continue };
        if at <= home || cursor - home > MAX_GAP {
            continue;
        }
        let pad = || pad_fix(cursor, size, align, home);
        let grow = || grow_fix(local, cursor, home);
        fixes[i] = if local.count.is_none() {
            // A scalar keeps its shape unless no pad can place it and its address is taken (a `u16 sp30` read
            // through `&sp30` was a four-controller `OSContPad` array).
            pad().or_else(|| if address_taken(code, &local.name) { grow() } else { tail_fix(local, home) })
        } else if prefer_pad {
            pad().or_else(grow)
        } else {
            grow().or_else(pad)
        };
    }
    fixes
}

/// `register T name;` and `T spXX;` declared in inner blocks of `code`, with `code` without them. A name declared twice,
/// or used before its declaration, stays where it is.
fn hoist(code: &str, types: &Types) -> (Vec<Local>, String) {
    let (mut found, mut out, mut from) = (Vec::new(), String::with_capacity(code.len()), 0);
    let mut start = 0;
    for (at, c) in code.char_indices() {
        if !matches!(c, ';' | '{' | '}') {
            continue;
        }
        let end = at + 1;
        let statement = &code[start..end];
        let lead = start + (statement.len() - statement.trim_start().len());
        start = end;
        if c != ';' || lead >= end {
            continue;
        }
        let text = &code[lead..end];
        if !is_declaration(text) {
            continue;
        }
        let Some(mut local) = parse_local(text, types) else { continue };
        let register = local.ty.split_whitespace().next() == Some("register");
        let once = |code: &str| code.split(|c: char| !is_ident(c)).filter(|w| *w == local.name).count();
        let declared_again = [" ", "*"].iter().any(|before| {
            code[end..].match_indices(&format!("{before}{};", local.name)).any(|(k, _)| {
                let line = code[..end + k].rfind([';', '{', '}']).map_or(0, |p| p + 1);
                is_declaration(&code[line..end + k + local.name.len() + 2])
            })
        });
        if !(register || local.offset.is_some()) || local.elem.is_none() || once(&code[..lead]) > 0 || declared_again {
            continue;
        }
        out.push_str(&code[from..lead]);
        from = end;
        local.indent = "    ".into();
        local.line = format!("    {text}\n");
        found.push(local);
    }
    out.push_str(&code[from..]);
    (found, out)
}

/// N of a local m2c named after `$sN` (`temp_s4`, `var_s2_3`): the order the original's registers were given out in.
fn saved_register(name: &str) -> usize {
    name.match_indices("_s")
        .find_map(|(at, _)| {
            let mut after = name[at + 2..].chars();
            let digit = after.next()?.to_digit(8)?;
            after.next().map_or(true, |c| c == '_').then_some(digit as usize)
        })
        .unwrap_or(8)
}

/// While `cursor` is inside a word, takes the next `u16`/`u8` filler that goes there and still leaves room (`keeps`).
fn pack(block: &mut String, left: &mut Vec<&Local>, mut cursor: usize, mut beside: usize, keeps: impl Fn(usize) -> bool) -> usize {
    while cursor % 4 != 0 {
        let first = |want: &dyn Fn(usize) -> bool| {
            left.iter().enumerate().find_map(|(k, filler)| {
                let (size, align) = (filler.size().filter(|&bytes| bytes < 4 && want(bytes))?, filler.align()?);
                let low = place(cursor, size, align)?;
                (low >= cursor / 4 * 4 && keeps(low)).then_some((k, low))
            })
        };
        // a local of the size just declared first: two `u16`s make the word a `u16` and two `u8`s would break
        let Some((k, low)) = first(&|bytes| bytes == beside).or_else(|| first(&|_| true)) else { break };
        beside = left[k].size().unwrap_or(4);
        block.push_str(&left.remove(k).line);
        cursor = low;
    }
    cursor
}

/// The declarations with every hole above a local's home (`offset`, highest first) filled from the top down by
/// `fillers`, by a pad where none fits, and how many fillers took one. The fillers left over follow.
pub(super) fn filled(sp: &[Local], fillers: &[Local], top: Option<usize>, pads: &Pads) -> Option<(String, usize)> {
    filled_to(sp, fillers, top, pads, false)
}

/// `filled`; `dense` also gives the bytes that only a 64-bit local's alignment leaves open to a filler that fits there.
/// The homes with a name are the same either way: the frame below them is shorter by what went in.
pub(super) fn filled_to(sp: &[Local], fillers: &[Local], top: Option<usize>, pads: &Pads, dense: bool) -> Option<(String, usize)> {
    let mut left: Vec<&Local> = fillers.iter().collect();
    let (mut block, mut above) = (String::new(), top);
    // The size of the local declared just above the hole being filled.
    let mut beside = 4;
    let paired: Vec<usize> = sp.iter().filter_map(Local::size).filter(|&bytes| bytes < 4).collect();
    for local in sp {
        let home = local.offset?;
        if let (Some(mut cursor), Some(size), Some(align)) = (above, local.size(), local.align()) {
            if dense {
                // the bytes left in the word above go first: a word declared now would lose them
                cursor = pack(&mut block, &mut left, cursor, beside, |low| place(low, size, align).is_some_and(|at| at >= home));
            }
            while place(cursor, size, align).is_some_and(|at| at > home || dense && at == home && cursor > home + size) {
                let fits = |filler: &&Local| {
                    let low = place(cursor, filler.size()?, filler.align()?)?;
                    (place(low, size, align)? >= home).then_some(low)
                };
                let first = |want: &dyn Fn(usize) -> bool| {
                    left.iter()
                        .enumerate()
                        .filter(|(_, filler)| filler.size().is_some_and(want))
                        .find_map(|(k, filler)| Some((k, fits(filler)?)))
                };
                // IDO packs a `u16` or `u8` into the word of the one declared just before it, so those go beside a
                // home of their size; a word hole elsewhere takes a word, not one halfword that costs the whole word.
                let found = (beside < 4).then(|| first(&|bytes| bytes == beside)).flatten()
                    // one that pairs with a home further down is kept for it
                    .or_else(|| first(&|bytes| bytes >= 4 || !paired.contains(&bytes)))
                    .or_else(|| first(&|_| true));
                if let Some((k, low)) = found {
                    beside = left[k].size().unwrap_or(4);
                    block.push_str(&left.remove(k).line);
                    cursor = low;
                    continue;
                }
                if cursor - home <= MAX_GAP && place(cursor, size, align) != Some(home) {
                    if let Some(fix) = pad_fix(cursor, size, align, home).or_else(|| tail_fix(local, home)) {
                        block.push_str(&pads.above(local, &fix, cursor));
                    }
                }
                break;
            }
            // The rest of a word a smaller filler opened goes to its like.
            pack(&mut block, &mut left, cursor, beside, |low| place(low, size, align).is_some_and(|at| at >= home));
        }
        block.push_str(&local.line);
        above = Some(home);
        beside = local.size().unwrap_or(4);
    }
    // Under the last home its word is shared too; what is left over goes smallest first, so it packs.
    if let Some(cursor) = above {
        pack(&mut block, &mut left, cursor, beside, |_| true);
    }
    let used = fillers.len() - left.len();
    left.sort_by_key(|filler| filler.size().is_some_and(|bytes| bytes >= 4));
    left.iter().for_each(|local| block.push_str(&local.line));
    Some((block, used))
}

/// The function with room above the named scalars of a record whose further bytes the code reaches as `&spXX + K`: the
/// record's end is what a call with a constant length or a field read past the scalar says.
fn written_past(body: &str, types: &Types, pads: &Pads) -> Option<String> {
    let number = r"(0[xX][0-9a-fA-F]+|\d+)";
    let text = cs(body);
    let part = |m: &[Option<usize>], k: usize| text[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
    let mut ends: BTreeMap<usize, usize> = BTreeMap::new();
    let mut reach = |base: String, end: usize| {
        if let Some(home) = parse_hex_offset(&base) {
            let to = ends.entry(home).or_insert(0);
            *to = (*to).max(home + end);
        }
    };
    let sized = re(&format!(r"\b\w+\(\s*\([us]8 \*\)\s*\(?&(sp[0-9A-Fa-f]+) \+ {number}\)?, (?:0, )?{number}\)"));
    for m in finditer(&sized, &text, 0, text.len()) {
        reach(part(&m, 1), parse_int(&part(&m, 2))? + parse_int(&part(&m, 3))?);
    }
    let field = re(&format!(r"\bM2C_FIELD\(&(sp[0-9A-Fa-f]+), ([\w ]+?\**) ?\*, {number}\)"));
    for m in finditer(&field, &text, 0, text.len()) {
        reach(part(&m, 1), parse_int(&part(&m, 3))? + type_shape(&part(&m, 2), types)?.0);
    }
    let mut lines: Vec<String> = body.split_inclusive('\n').map(str::to_string).collect();
    let locals: Vec<Option<Local>> =
        lines.iter().map(|l| if is_declaration(l) { parse_local(l, types).filter(|l| l.offset.is_some()) } else { None }).collect();
    let mut above: Vec<(usize, String)> = vec![];
    for (home, end) in ends {
        // the scalars that lie on one another from the address up, all declared in the one run of lines
        let Some(mut at) = locals.iter().position(|l| l.as_ref().is_some_and(|l| l.offset == Some(home) && l.count.is_none())) else { continue };
        let start = locals[..at].iter().rposition(Option::is_none).map_or(0, |k| k + 1);
        let stop = locals[at..].iter().position(Option::is_none).map_or(locals.len(), |k| at + k);
        let mut top = home + locals[at].as_ref()?.size()?;
        while let Some(next) = (start..stop).find(|&k| locals[k].as_ref().is_some_and(|l| l.offset == Some(top) && l.count.is_none())) {
            at = next;
            top += locals[at].as_ref()?.size()?;
        }
        let past = end > top;
        let end = end.next_multiple_of(4);
        let shared = locals.iter().flatten().any(|l| l.offset.is_some_and(|o| (top..end).contains(&o)));
        if past && !shared && end - top <= MAX_GAP {
            above.push((at, pads.above(locals[at].as_ref()?, &Fix::PadTail, end)));
        }
    }
    if above.is_empty() {
        return None;
    }
    for (at, pad) in above {
        lines[at].insert_str(0, &pad);
    }
    Some(lines.concat())
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let plain = plain_declarations(source, name);
    let source = plain.as_deref().unwrap_or(source);
    let mut out = homes(source, name, header, asm);
    let Some((start, end)) = find(source, name) else { return out };
    let types = typedefs(&header.iter().chain(source[..start].iter()).collect::<String>());
    let text: String = source.iter().collect();
    let taken: HashSet<String> = text.split(|c: char| !is_ident(c)).map(String::from).collect();
    if let Some(body) = written_past(&source[start..end].iter().collect::<String>(), &types, &Pads { taken: &taken }) {
        let child: Vec<char> = source[..start].iter().copied().chain(body.chars()).chain(source[end..].iter().copied()).collect();
        if !out.iter().any(|(_, t)| *t == child) {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

fn homes(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let body: String = source[start..end].iter().collect();
    let types = {
        let text: String = header.iter().chain(source[..start].iter()).collect();
        typedefs(&text)
    };
    let declares = |line: &str| {
        frame_line(line) || line.trim().strip_suffix(';').is_some_and(|b| parse_inline_struct(line, b, &types).is_some())
    };
    let Some((lines, decl_start, decl_end)) = declaration_block_of(&body, declares) else { return vec![] };
    if decl_end <= decl_start {
        return vec![];
    }
    let mut locals = Vec::new();
    let mut statics = String::new();
    for line in &lines[decl_start..decl_end] {
        if frameless(line) {
            statics.push_str(line);
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        let Some(local) = parse_local(line, &types) else { return vec![] };
        locals.push(local);
    }
    let (mut sp, rest): (Vec<Local>, Vec<Local>) = locals.into_iter().partition(|l| l.offset.is_some());
    let asm: String = asm.iter().collect();
    let top = frame_top(&asm);
    if sp.is_empty() || (sp.len() < 2 && top.is_none()) {
        return vec![];
    }
    sp.sort_by(|a, b| b.offset.cmp(&a.offset));
    if sp.windows(2).any(|w| w[0].offset == w[1].offset) {
        return vec![];
    }
    let taken: HashSet<String> = {
        let text: String = source.iter().collect();
        text.split(|c: char| !is_ident(c)).map(String::from).collect()
    };
    let prefix: String = source[..start].iter().collect();
    let suffix: String = source[end..].iter().collect();
    let head: String = lines[..decl_start].concat() + &statics;
    let tail: String = lines[decl_end..].concat();
    let original: String = lines[decl_start..decl_end].concat();

    let read: HashSet<&str> = tail.split(|c: char| !is_ident(c)).collect();
    // The pads of an earlier run are laid out again, not padded.
    let own_pad = |l: &Local| {
        let hex = l.name.strip_prefix("pad").map(|h| h.trim_end_matches('_'));
        hex.is_some_and(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit())) && !read.contains(l.name.as_str())
    };
    let (own, rest): (Vec<Local>, Vec<Local>) = rest.into_iter().partition(own_pad);
    let taken: HashSet<String> = taken.into_iter().filter(|t| !own.iter().any(|l| &l.name == t)).collect();
    let pads = Pads { taken: &taken };
    // An array nothing reads may be the frame's own padding, so only scalars go.
    let used: Vec<Local> = rest.iter().filter(|l| l.count.is_some() || read.contains(l.name.as_str())).cloned().collect();
    let mut others = vec![&used];
    if used.len() < rest.len() {
        others.push(&rest);
    }

    let mut out = Vec::new();
    let mut seen = HashSet::from([original]);
    for prefer_pad in [true, false] {
        let fixes = layout(&sp, top, prefer_pad, &tail);
        if fixes.iter().all(Option::is_none) {
            continue;
        }
        let mut block = String::new();
        let mut code = tail.clone();
        let mut above = top.unwrap_or(0);
        for (local, fix) in sp.iter().zip(&fixes) {
            match fix {
                Some(fix @ (Fix::Pad(_) | Fix::PadTail)) => {
                    block.push_str(&pads.above(local, fix, above));
                    block.push_str(&local.line);
                }
                Some(Fix::Grow(count)) => {
                    block.push_str(&format!("{}{} {}[{count:#X}];\n", local.indent, local.ty, local.name));
                    if local.count.is_none() {
                        code = scalar_to_array_uses(&code, &local.name);
                    }
                }
                None => block.push_str(&local.line),
            }
            above = local.offset.unwrap();
        }
        // The draft's other locals keep homes too: below the named ones, where they push no `spXX` home.
        for others in &others {
            let mut block = block.clone();
            for local in *others {
                block.push_str(&local.line);
            }
            if seen.insert(block.clone() + &code) {
                out.push((cs(FAMILY), cs(&format!("{prefix}{head}{block}{code}{suffix}"))));
            }
        }
    }
    // The holes as the draft's own locals, the ones in inner blocks too.
    {
        let (hoisted, code) = hoist(&tail, &types);
        let (inner_sp, inner): (Vec<Local>, Vec<Local>) = hoisted.into_iter().partition(|l| l.offset.is_some());
        let mut named: Vec<Local> = sp.iter().cloned().chain(inner_sp).collect();
        named.sort_by(|a, b| b.offset.cmp(&a.offset));
        let mut fillers: Vec<Local> = used.iter().cloned().chain(inner).collect();
        fillers.sort_by_key(|l| saved_register(&l.name));
        if !named.windows(2).any(|w| w[0].offset == w[1].offset) {
            if let Some((block, 1..)) = filled(&named, &fillers, top, &pads) {
                if seen.insert(block.clone() + &code) {
                    out.push((cs(FAMILY), cs(&format!("{prefix}{head}{block}{code}{suffix}"))));
                }
            }
        }
    }
    let lowest = &sp[sp.len() - 1];
    // The frame's size and the named homes fix the whole layout: drop the locals nothing reads (an earlier guess at the
    // frame), pad down to each home, then pad from the lowest home to where the saved registers end, or a little less.
    let kept: Vec<&Local> = rest.iter().filter(|l| read.contains(l.name.as_str())).collect();
    let fixes = layout(&sp, top, true, &tail);
    let kept_bytes: Option<usize> = kept.iter().map(|l| l.size().map(|s| (s + 3) & !3)).sum();
    if let (Some(top), Some(saved), Some(kept_bytes), Some(low)) = (top, saved_end(&asm), kept_bytes, lowest.offset) {
        let words = (low & !3).checked_sub(saved + kept_bytes).filter(|b| *b <= MAX_GAP).map_or(0, |b| b / 4);
        let moved = !own.is_empty() || kept.len() < rest.len() || fixes.iter().any(Option::is_some);
        if moved && !fixes.iter().any(|f| matches!(f, Some(Fix::Grow(_)))) {
            let (mut block, mut above) = (String::new(), top);
            for (local, fix) in sp.iter().zip(&fixes) {
                if let Some(fix) = fix {
                    block.push_str(&pads.above(local, fix, above));
                }
                block.push_str(&local.line);
                above = local.offset.unwrap();
            }
            for local in &kept {
                block.push_str(&local.line);
            }
            for words in (1..=words).rev().take(3) {
                let block = format!("{block}{}s32 {}[{words}];\n", lowest.indent, pads.name(saved));
                if seen.insert(block.clone() + &tail) {
                    out.push((cs(FAMILY), cs(&format!("{prefix}{head}{block}{tail}{suffix}"))));
                }
            }
        }
    }
    // Every home fits and the first ends at the frame's top, yet there is room below the last: an unread local.
    let fits = top.zip(sp[0].size().zip(sp[0].align())).is_some_and(|(top, (size, align))| place(top, size, align) == sp[0].offset);
    let room = saved_end(&asm).zip(lowest.offset).filter(|(saved, low)| low.saturating_sub(*saved) >= 4);
    if fits && layout(&sp, top, true, &tail).iter().all(Option::is_none) {
        if let Some((saved, _)) = room {
            let pad = pads.name(saved);
            let named: String = sp.iter().map(|l| l.line.as_str()).collect();
            for words in ["", "[2]"] {
                for others in &others {
                    let mut block = format!("{named}{}s32 {pad}{words};\n", lowest.indent);
                    for local in *others {
                        block.push_str(&local.line);
                    }
                    if seen.insert(block.clone() + &tail) {
                        out.push((cs(FAMILY), cs(&format!("{prefix}{head}{block}{tail}{suffix}"))));
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_sp_frame_gaps.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")), &text(a.get(3).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn takes_the_comments_out_of_the_leading_declarations_only() {
        assert_eq!(uncommented("    u16 a; /* x */ // y\n"), "    u16 a;  \n");
        assert_eq!(uncommented("    u16 a; /* open\n"), "    u16 a; /* open\n");
        let src = "void f(void) {\n    u16 sp1E;        /* compiler-managed */\n    s32 sp18; // word\n\n    g(&sp1E); /* kept */\n    h(&sp18);\n}\n";
        let plain: String = plain_declarations(&cs(src), &cs("f")).unwrap().iter().collect();
        assert_eq!(plain, "void f(void) {\n    u16 sp1E;\n    s32 sp18;\n\n    g(&sp1E); /* kept */\n    h(&sp18);\n}\n");
        assert!(plain_declarations(&cs(&plain), &cs("f")).is_none());
    }

    #[test]
    fn unread_pad_array_replaced_by_pads_from_the_frame() {
        let src = "void f(s32 a0) {\n  s32 pad[0x22];\n  volatile s16 sp7E;\n  sp7E = a0;\n  g(sp7E);\n}\n";
        let asm = "addiu $sp, $sp, -0xA8\nsw $ra, 0x14($sp)\nsh $zero, 0x7E($sp)\njal g\n";
        let want = "s32 pad80[10];\n  volatile s16 sp7E;\n  s32 pad18[25];";
        let out = super::variants(&crate::modules::cs(src), &crate::modules::cs("f"), &[], &crate::modules::cs(asm));
        assert!(out.iter().any(|(_, c)| c.iter().collect::<String>().contains(want)));
    }

    use super::*;

    const FAULT: &str = "\
void f(void *t) {
    s32 sp5C;
    s32 sp88C;
    s32 sp880;
    char sp68[0x7F0];
    s32 sp60;
    s32 sp4C;
    u16 sp4A;
    u16 sp48;
    u16 sp30;
    void *sp2C;

    sp2C = t;
    sp4C = 0;
    sp5C = 1;
    sp88C = 0;
    sp60 = sp880;
    g(sp68, &sp880);
    h(&sp30);
    sp48 = sp4A = sp30;
}
";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[], &[]).into_iter().map(|(f, t)| {
            assert_eq!(f.iter().collect::<String>(), FAMILY);
            t.iter().collect()
        }).collect()
    }

    #[test]
    fn pads_holes_and_grows_a_scalar_no_pad_can_place() {
        let res = children(FAULT);
        assert_eq!(res.len(), 2, "{res:#?}");
        // Pads first: two words above sp880, ten above the buffer, one above sp60, three above sp4C; sp30 can only
        // reach 0x30 under sp48 as an array (a 4-aligned pad would leave it at 0x32).
        let expected = "\
    s32 sp88C;
    s32 pad884[2];
    s32 sp880;
    s32 pad858[10];
    char sp68[0x7F0];
    s32 pad64[1];
    s32 sp60;
    s32 sp5C;
    s32 pad50[3];
    s32 sp4C;
    u16 sp4A;
    u16 sp48;
    u16 sp30[0xC];
    void *sp2C;
";
        assert!(res[0].contains(expected), "{}", res[0]);
        assert!(res[0].contains("h(sp30);") && res[0].contains("sp48 = sp4A = sp30[0];"), "{}", res[0]);
        assert!(res[0].contains("sp2C = t;"), "{}", res[0]);
        // Growth first: the buffer itself reaches sp880's home.
        assert!(res[1].contains("    char sp68[0x818];\n    s32 pad64[1];\n"), "{}", res[1]);
    }

    #[test]
    fn lays_out_simple_typedefs_from_the_header() {
        // OSMesg is a pointer and the queue a 24-byte struct in the header: the two words above the message are a hole.
        let header = "typedef void *OSMesg;\ntypedef struct OSMesgQueue_s { void *a; void *b; s32 c, d, e; OSMesg *m; } OSMesgQueue;\n";
        let src = "\
void f(void) {
    s32 sp88C;
    OSMesg sp880;
    OSMesgQueue sp868;
    char sp68[0x800];
    g(&sp88C, &sp880, &sp868, sp68);
}
";
        let res: Vec<String> =
            variants(&cs(src), &cs("f"), &cs(header), &[]).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(res.len(), 1, "{res:#?}");
        assert!(res[0].contains("    s32 sp88C;\n    s32 pad884[2];\n    OSMesg sp880;\n    OSMesgQueue sp868;\n"), "{}", res[0]);
        let types = typedefs(header);
        assert_eq!(types.get("OSMesgQueue"), Some(&(24, 4, true)));
        assert_eq!(types.get("OSMesg"), Some(&(4, 4, false)));
    }

    #[test]
    fn never_makes_an_array_of_a_scalar_whose_address_is_not_taken() {
        // sp30 under sp48 needs an array to start at 0x30, but nothing takes its address: words and a halfword above it.
        let src = "\
void f(void) {
    u16 sp48;
    u16 sp30;
    g(sp48, sp30);
}
";
        let res = children(src);
        assert_eq!(res.len(), 1, "{res:#?}");
        assert!(res[0].contains("    u16 sp48;\n    s32 pad34[5];\n    s16 pad32;\n    u16 sp30;\n    g(sp48, sp30);"), "{}", res[0]);
    }

    #[test]
    fn leaves_a_layout_that_already_fits() {
        let src = "\
void f(void) {
    s32 sp2C;
    u16 sp2A;
    u8 sp29;
    s32 sp24;
    g(&sp2C, &sp2A, &sp29, &sp24);
}
";
        assert!(children(src).is_empty());
    }

    #[test]
    fn aggregates_align_to_a_word() {
        // u8 p[0x12] declared under 0x34 lands at 0x20 (aligned down to 4), so sp20 needs no pad and sp1E none either.
        let src = "\
void f(void) {
    s32 sp34;
    u8 sp20[0x12];
    u16 sp1E;
    g(&sp34, sp20, &sp1E);
}
";
        assert!(children(src).is_empty());
    }

    #[test]
    fn skips_unparsed_declarations() {
        let src = "\
void f(void) {
    s32 sp34, sp30;
    s32 sp20;
    g(&sp34, &sp30, &sp20);
}
";
        assert!(children(src).is_empty());
    }

    fn with_asm(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[], &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn pads_up_to_the_target_frame_top() {
        let src = "\
void f(void *arg0) {
    s16 sp1E;
    s16 sp1C;

    sp1E = 0;
    sp1C = 0;
    g(arg0, sp1E, sp1C);
}
";
        let res = with_asm(src, "glabel f\n/* 0 80000000 27BDFFB8 */  addiu      $sp, $sp, -0x48\nsw $ra, 0x14($sp)\n");
        assert_eq!(res.len(), 2, "{res:#?}");
        assert!(res[0].contains("{\n    s32 pad20[10];\n    s16 sp1E;\n    s16 sp1C;\n\n"), "{}", res[0]);
        // The word between the lowest home and the saved $ra as well.
        assert!(res[1].contains("{\n    s32 pad20[10];\n    s16 sp1E;\n    s16 sp1C;\n    s32 pad18[1];\n"), "{}", res[1]);
        // The frame already ends at the first home, or its size is unknown: nothing to pad.
        assert!(with_asm(src, "addiu $sp, $sp, -0x20\n").is_empty());
        assert!(with_asm(src, "addiu $v0, $sp, -0x48\n").is_empty() && children(src).is_empty());
        // One named local is enough once the top is known.
        let one = "void f(void) {\n    s32 sp1C;\n    g(&sp1C);\n}\n";
        let res = with_asm(one, "addiu $sp,$sp,-40\n");
        assert_eq!(res.len(), 1, "{res:#?}");
        assert!(res[0].contains("    s32 pad20[2];\n    s32 sp1C;\n"), "{}", res[0]);
    }

    #[test]
    fn offers_an_unread_local_below_the_lowest_home() {
        let src = "void f(u32 a) {\n    char sp44[20];\n\n    g(sp44, a);\n}\n";
        let asm = "addiu $sp, $sp, -0x58\nsw $ra, 0x34($sp)\nsw $s0, 0x30($sp)\njal g\nsw $s1, 0x40($sp)\n";
        let res = with_asm(src, asm);
        assert_eq!(res.len(), 2, "{res:#?}");
        assert!(res[0].contains("    char sp44[20];\n    s32 pad38;\n"), "{}", res[0]);
        assert!(res[1].contains("    s32 pad38[2];\n"), "{}", res[1]);
        // No room under the home, or the home doesn't end at the top.
        assert!(with_asm(src, "addiu $sp, $sp, -0x58\nsw $ra, 0x40($sp)\n").is_empty());
    }

    #[test]
    fn drops_the_scalars_nothing_reads_first() {
        let src = "\
void f(void *arg0) {
    s32 __repair_unused_frame_0;
    f32 temp;
    f32 kept;
    s32 room[2];
    f32 sp3C;
    f32 sp38;
    f32 sp18;
    sp18 = g(arg0);
    kept = sp18;
    sp3C = sp38 = kept;
    h(sp3C, sp38);
}
";
        let res = with_asm(src, "addiu $sp, $sp, -0x40\n");
        assert_eq!(res.len(), 3, "{res:#?}");
        let homes = "    f32 sp3C;\n    f32 sp38;\n    s32 pad1C[7];\n    f32 sp18;\n";
        assert!(res[0].contains(&format!("{{\n{homes}    f32 kept;\n    s32 room[2];\n    sp18 =")), "{}", res[0]);
        assert!(res[1].contains(&format!("{{\n{homes}    s32 __repair_unused_frame_0;\n    f32 temp;\n")), "{}", res[1]);
        // The hole filled with the two that are read, a pad for the rest of it.
        assert!(res[2].contains("{\n    f32 sp3C;\n    f32 sp38;\n    f32 kept;\n    s32 room[2];\n    s32 pad1C[4];\n    f32 sp18;\n    sp18 ="), "{}", res[2]);
    }

    #[test]
    fn fills_the_holes_with_the_drafts_own_register_locals() {
        let src = "\
void f(s32 arg0) {
    register u8 *var_s0;
    register s32 temp_s2;
    struct triple { s32 w[3]; } sp38;
    s8 temp_t5;
    struct { s16 x, y, z; } sp28;

    var_s0 = g(&sp38, &sp28);
    { register u8 temp_s1; h(var_s0);
    temp_s1 = *var_s0;
    temp_s2 = temp_s1;
    }
}
";
        let res = with_asm(src, "addiu $sp, $sp, -0x48\nsw $ra, 0x14($sp)\njal g\n");
        let want = "\
void f(s32 arg0) {
    register u8 *var_s0;
    struct triple { s32 w[3]; } sp38;
    register u8 temp_s1;
    register s32 temp_s2;
    struct { s16 x, y, z; } sp28;

";
        let child = res.iter().find(|c| c.starts_with(want)).unwrap_or_else(|| panic!("{res:#?}"));
        assert!(child.contains("    {  h(var_s0);\n    temp_s1 = *var_s0;"), "{child}");
        // A second local of the name in another block stays, and so does this one.
        let twice = src.replace("    }\n}\n", "    }\n    { register u8 temp_s1; temp_s1 = 1; h(temp_s1); }\n}\n");
        assert!(with_asm(&twice, "addiu $sp, $sp, -0x48\n").iter().all(|c| c.matches("register u8 temp_s1;").count() == 2));
    }

    #[test]
    fn two_halfword_locals_share_the_word_under_a_halfword_home() {
        let mut taken = HashSet::new();
        taken.insert("x".to_string());
        let types = typedefs("");
        let local = |line: &str| parse_local(line, &types).unwrap();
        let mut named = [local("    u16 sp16C;\n"), local("    void *sp164;\n")];
        named[0].offset = Some(0x16C);
        named[1].offset = Some(0x164);
        let fillers = [local("    s32 word;\n"), local("    u16 a;\n"), local("    u16 b;\n")];
        let (block, _) = filled(&named, &fillers, Some(0x16E), &Pads { taken: &taken }).unwrap();
        assert!(block.starts_with("    u16 sp16C;\n    u16 a;\n    u16 b;\n    void *sp164;\n"), "{block}");
    }

    #[test]
    fn a_hole_above_a_halfword_home_is_words_and_a_halfword() {
        let src = "\
void f(void) {
    s32 sp9C;
    s16 sp84;
    u8 sp7D;
    g(&sp9C, sp84, sp7D);
}
";
        let res = children(src);
        assert!(res[0].contains("    s32 sp9C;\n    s32 pad88[5];\n    s16 pad86;\n    s16 sp84;\n    s32 pad80[1];\n    s16 pad7E;\n    u8 sp7D;\n"), "{}", res[0]);
        let odd = children("void f(void) {\n    s32 sp20;\n    u8 sp18;\n    g(&sp20, sp18);\n}\n");
        assert!(odd[0].contains("    s32 pad1C[1];\n    s16 pad1A;\n    u8 pad19;\n    u8 sp18;\n"), "{}", odd[0]);
    }

    #[test]
    fn gaps_and_the_room_below_come_together_and_own_pads_are_laid_out_again() {
        let src = "\
void f(void) {
    s32 sp4C;
    s32 pad40[1];
    s32 sp3C;
    g(&sp4C, &sp3C);
}
";
        let res = with_asm(src, "addiu $sp, $sp, -0x50\nsw $ra, 0x24($sp)\njal g\n");
        for words in [5, 4, 3] {
            let want = format!("{{\n    s32 sp4C;\n    s32 pad40[3];\n    s32 sp3C;\n    s32 pad28[{words}];\n    g(");
            assert!(res.iter().any(|c| c.contains(&want)), "{words}: {res:#?}");
        }
        assert!(res.iter().all(|c| !c.contains("pad40_") && !c.contains("pad40[1]")), "{res:#?}");
    }

    #[test]
    fn a_record_written_past_its_named_scalars_gets_its_room() {
        let src = "\
void f(u8 c) {
    s32 n = 0;
    if (c) {
        s16 sp84;
        s32 sp80;
        s32 sp7C;
        u8 k = 1;

        bzero((u8 *)&sp7C + 0xE, 0x10);
        M2C_FIELD(&sp7C, u8 *, 0xA) = k;
        sp84 = sp80 = n;
        g(&sp7C);
    }
}
";
        let res = children(src);
        assert_eq!(res.len(), 1, "{res:#?}");
        assert!(res[0].contains("    if (c) {\n        s32 pad88[5];\n        s16 pad86;\n        s16 sp84;\n        s32 sp80;"), "{}", res[0]);
        // Nothing past the scalars, or another local's home there.
        assert!(children(&src.replace("0xE, 0x10", "0x4, 0x6").replace("u8 *, 0xA", "u8 *, 0x4")).is_empty());
        assert!(children(&src.replace("s32 n = 0;", "s32 sp90;")).is_empty());
    }
}
