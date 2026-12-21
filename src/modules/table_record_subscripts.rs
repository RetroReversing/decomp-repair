//! Rust-only repair: raw byte addresses into a strided global table, written as members of a record array at every site
//! (`ent = T + G * 0x38; .. *(s32 *)(ent + 4)` becomes `T[G].m4`), with the typed element pointers of the same function
//! (`b = &order.b[i]; .. *b` becomes `order.b[i]`) in the same child.
//!
//! m2c holds an element's address in a local across calls; the source subscripted the table at every use, and the
//! compiler then recomputes (or does not strength-reduce) the address. Three SN64 GCC 2.7.2 functions of one N64 game
//! needed it: 1620 -> 195 (a global index the target reloads after a call), 2415 -> 0 (two loops, a record pointer and
//! a byte pointer per pass, worse with only the type changed) and 1270 -> 0 (sums, staged products, staged member
//! addresses and a second symbol inside the record, all one table; the record must be in the declaration).
//! `element_pointer_direct_index` takes only `P = &A[I];` read before any call, and `indexed_base_records` only
//! `M2C_FIELD(&T, T *, i * S + k)`.
//!
//! What makes a child the same program: a site is rewritten with the index expression read at the use instead of where
//! the pointer was set, so nothing on the way may change it. A local index whose address is never taken only needs no
//! assignment on the way. A global index with a call on the way is accepted only when the target itself loads the global
//! again after that call. Every use of a removed local must be understood, or there is no child.
//!
//! A JSON rule can't carry it: the number of sites varies, the record is computed from all their offsets and widths,
//! and the hazards need the paths from each assignment to its uses.
use super::renderer_loop_shapes::{apply, fresh, function, identifier, literal, occurrences, own_lines, Function, TYPES};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "table_record_subscripts";
const LIMIT: usize = 6;
const BYTES: &[&str] = &["u8", "s8", "char", "void"];
const KEYWORDS: &[&str] = &["if", "while", "for", "switch", "return", "sizeof", "do", "else", "case", "goto", "M2C_FIELD"];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 900,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn size_of(t: &str) -> Option<i64> {
    Some(match t {
        "s8" | "u8" | "char" | "void" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "f32" | "int" | "float" | "M2C_UNK" => 4,
        "s64" | "u64" | "f64" | "double" => 8,
        _ if t.ends_with('*') => 4,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Name,
    Number,
    Mark,
}

struct Token {
    start: usize,
    end: usize,
    kind: Kind,
}

fn tokenize(clean: &str, from: usize, to: usize) -> Vec<Token> {
    const MARKS: [&str; 21] = [
        "<<=", ">>=", "...", "->", "++", "--", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "+=", "-=", "*=", "/=", "|=", "&=", "^=",
    ];
    let b = clean.as_bytes();
    let mut out = vec![];
    let mut i = from;
    while i < to {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        let kind = if b[i].is_ascii_digit() || b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            while i < to && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || b[i] == b'_') {
                i += 1;
            }
            Kind::Number
        } else if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            while i < to && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            Kind::Name
        } else {
            i += MARKS.iter().find(|m| clean[i..to].starts_with(**m)).map_or(1, |m| m.len());
            Kind::Mark
        };
        out.push(Token { start, end: i, kind });
    }
    out
}

/// The index part of an address: its text, the names it reads, its stride in bytes, and where a local read it (`None`:
/// it is read at the site itself).
#[derive(Clone, Debug)]
struct Scale {
    text: String,
    names: Vec<String>,
    stride: i64,
    read_at: Option<usize>,
}

/// `base + scale * stride + offset`. `raw` is the offset with every constant taken as bytes (m2c prints byte offsets even
/// where the C's type would scale them); `pointee` is the pointed-to type when the value is a pointer.
#[derive(Clone, Debug, Default)]
struct Address {
    base: Option<String>,
    pointee: Option<String>,
    scale: Option<Scale>,
    offset: i64,
    raw: i64,
    locals: BTreeSet<String>,
    /// token indices of the names it consumed
    seen: Vec<usize>,
}

/// A local's assignment: the statement's span, the name's token and the right side's tokens.
#[derive(Clone, Debug)]
struct Set {
    start: usize,
    end: usize,
    name: usize,
    right: (usize, usize),
}

/// A local that may go away: its declared type, the declaration's statement (`None` when it shares one, or is the
/// initialised assignment itself) and its assignments.
#[derive(Clone, Debug)]
struct Local {
    ty: String,
    declared: usize,
    remove: Option<(usize, usize)>,
    sets: Vec<Set>,
}

/// One rewritten expression of a table.
#[derive(Clone, Debug)]
struct Site {
    span: (usize, usize),
    /// `None`: the address itself, a call's argument
    member: Option<String>,
    offset: i64,
    raw: i64,
    index: String,
    shift: i64,
}

#[derive(Default)]
struct Table {
    stride: i64,
    sites: Vec<Site>,
    locals: BTreeSet<String>,
    bases: BTreeSet<String>,
    seen: BTreeSet<usize>,
}

struct Reader<'a> {
    f: &'a Function,
    header: &'a str,
    asm: &'a str,
    start: usize,
    tokens: Vec<Token>,
    /// the matching bracket of each bracket token
    pair: Vec<usize>,
    locals: BTreeMap<String, Local>,
    declarations: std::cell::RefCell<BTreeMap<String, Option<(String, bool)>>>,
}

impl<'a> Reader<'a> {
    fn new(f: &'a Function, start: usize, header: &'a str, asm: &'a str) -> Option<Reader<'a>> {
        let tokens = tokenize(&f.clean, f.open, f.end);
        let mut pair = vec![usize::MAX; tokens.len()];
        let mut open = vec![];
        for (i, t) in tokens.iter().enumerate() {
            match &f.clean[t.start..t.end] {
                "(" | "[" | "{" => open.push(i),
                ")" | "]" | "}" => {
                    let o = open.pop()?;
                    pair[o] = i;
                    pair[i] = o;
                }
                _ => {}
            }
        }
        if !open.is_empty() {
            return None;
        }
        let mut r = Reader { f, header, asm, start, tokens, pair, locals: BTreeMap::new(), declarations: Default::default() };
        r.locals = r.read_locals();
        Some(r)
    }

    fn t(&self, i: usize) -> &str {
        self.tokens.get(i).map_or("", |t| &self.f.clean[t.start..t.end])
    }
    fn is_name(&self, i: usize) -> bool {
        self.tokens.get(i).is_some_and(|t| t.kind == Kind::Name)
    }
    fn number(&self, i: usize) -> Option<i64> {
        (self.tokens.get(i)?.kind == Kind::Number).then(|| literal(self.t(i)))?
    }
    /// The first token of the statement token `i` is in (just past `;`, `{`, `}`, or `else`/a label's colon).
    fn statement(&self, i: usize) -> usize {
        let mut k = i;
        while k > 0 {
            match self.t(k - 1) {
                ";" | "{" | "}" | ":" => break,
                ")" | "]" => k = self.pair[k - 1],
                "(" | "[" => k -= 1, // inside a header or an argument list: the statement is the outer one
                _ => k -= 1,
            }
        }
        k
    }
    fn semicolon(&self, i: usize) -> Option<usize> {
        let mut k = i;
        while k < self.tokens.len() {
            match self.t(k) {
                ";" => return Some(k),
                "(" | "[" | "{" => k = self.pair[k] + 1,
                ")" | "]" | "}" => return None,
                _ => k += 1,
            }
        }
        None
    }
    /// One past the last token evaluated with token `i`: the statement's `;`, or the `{` of the block its header opens.
    fn evaluated(&self, i: usize) -> usize {
        let mut k = i;
        while k < self.tokens.len() {
            match self.t(k) {
                ";" | "{" | "}" => return k,
                "(" | "[" => k = self.pair[k] + 1,
                _ => k += 1,
            }
        }
        k
    }
    /// The `}` token of the block token `i` stands in.
    fn block_end(&self, i: usize) -> usize {
        let mut k = i;
        while k < self.tokens.len() {
            match self.t(k) {
                "(" | "[" | "{" => k = self.pair[k] + 1,
                "}" => return k,
                _ => k += 1,
            }
        }
        self.tokens.len()
    }

    fn read_locals(&self) -> BTreeMap<String, Local> {
        let mut out: BTreeMap<String, Local> = BTreeMap::new();
        let mut twice = BTreeSet::new();
        for i in 1..self.tokens.len() {
            if !self.is_name(i) || !matches!(self.t(i - 1), ";" | "{" | "}") {
                continue;
            }
            // `TYPE *name;` or `TYPE name = ..;`, or one name of `TYPE a, *b;`
            let Some(semi) = self.semicolon(i) else { continue };
            let known = TYPES.contains(&self.t(i)) || self.is_name(i + 1) || self.t(i + 1) == "*" && self.is_name(i + 2);
            if !known || KEYWORDS.contains(&self.t(i)) || matches!(self.t(i), "static" | "extern" | "typedef") {
                continue;
            }
            let alone = !(i..semi).any(|k| self.t(k) == ",");
            let simple = size_of(self.t(i)).is_some();
            let (mut k, mut stars) = (i + 1, 0);
            let mut expect = true;
            while k < semi {
                match self.t(k) {
                    "*" if expect => stars += 1,
                    "(" | "[" | "{" => k = self.pair[k],
                    "," => (stars, expect) = (0, true),
                    _ if expect && self.is_name(k) && !TYPES.contains(&self.t(k)) => {
                        expect = false;
                        let name = self.t(k).to_string();
                        let next = self.t(k + 1);
                        if out.contains_key(&name) {
                            twice.insert(name.clone());
                        }
                        let typed = simple && (next == "=" || next == ";" || next == ",") && k == i + 1 + stars || !alone;
                        let ty = if typed && simple { format!("{}{}", self.t(i), "*".repeat(stars)) } else { "?".into() };
                        let mut local = Local { ty, declared: k, remove: None, sets: vec![] };
                        if alone && next == ";" {
                            local.remove = Some((self.tokens[i].start, self.tokens[semi].end));
                        }
                        if alone && next == "=" {
                            local.sets.push(Set { start: self.tokens[i].start, end: self.tokens[semi].end, name: k, right: (k + 2, semi) });
                        } else if next == "=" {
                            local.ty = "?".into();
                        }
                        out.insert(name, local);
                    }
                    _ => {}
                }
                k += 1;
            }
        }
        out.retain(|n, _| !twice.contains(n));
        for i in 1..self.tokens.len() {
            let Some(local) = out.get_mut(self.t(i)) else { continue };
            if local.declared == i || self.t(i + 1) != "=" || !matches!(self.t(i - 1), ";" | "{" | "}" | ":") {
                continue;
            }
            if let Some(semi) = self.semicolon(i) {
                local.sets.push(Set { start: self.tokens[i].start, end: self.tokens[semi].end, name: i, right: (i + 2, semi) });
            }
        }
        for local in out.values_mut() {
            local.sets.sort_by_key(|s| s.start);
        }
        out
    }

    /// Whether a plain local or a parameter: something only this function's own assignments change.
    fn private(&self, name: &str) -> bool {
        let parameter = !occurrences(self.f.clean.as_bytes(), self.start, self.f.open, name).is_empty();
        let taken = (1..self.tokens.len()).any(|i| self.t(i) == name && self.t(i - 1) == "&");
        (parameter || self.locals.contains_key(name)) && !taken
    }

    /// A global's declared element type and whether it is an array, from the source outside the function and the header.
    fn declaration(&self, name: &str) -> Option<(String, bool)> {
        if let Some(known) = self.declarations.borrow().get(name) {
            return known.clone();
        }
        let mut found = vec![];
        for text in [&self.f.clean[..self.start], &self.f.clean[self.f.end..], self.header] {
            for at in occurrences(text.as_bytes(), 0, text.len(), name) {
                let line = text[..at].rfind(['\n', ';', '}']).map_or(0, |p| p + 1);
                let mut head = text[line..at].trim();
                head = head.strip_prefix("extern").unwrap_or(head).trim();
                let stars = head.chars().filter(|c| *c == '*').count();
                let ty = head.trim_end_matches([' ', '*']);
                if !identifier(ty) {
                    found.push(None); // a use, a struct, a qualified type: not a declaration this reads
                    continue;
                }
                let after = text[at + name.len()..].trim_start();
                let array = after.starts_with('[');
                if !array && !after.starts_with(';') {
                    found.push(None);
                    continue;
                }
                found.push(Some((format!("{ty}{}", "*".repeat(stars)), array)));
            }
        }
        found.dedup();
        let answer = if found.len() == 1 { found.pop().unwrap() } else { None };
        self.declarations.borrow_mut().insert(name.to_string(), answer.clone());
        answer
    }

    // ---- addresses ---------------------------------------------------------------------------------------------------

    /// `( TYPE * )`: the type text of the cast whose `(` is token `i`.
    fn cast(&self, i: usize) -> Option<String> {
        if self.t(i) != "(" {
            return None;
        }
        self.type_text(i + 1, self.pair[i])
    }
    fn type_text(&self, from: usize, to: usize) -> Option<String> {
        if from >= to || !self.is_name(from) || size_of(self.t(from)).is_none() || !(from + 1..to).all(|k| self.t(k) == "*") {
            return None;
        }
        Some(format!("{}{}", self.t(from), "*".repeat(to - from - 1)))
    }

    /// The assignment of `name` that reaches token `at`: the last one before it, in a block that holds it, with nothing
    /// that could jump past it.
    fn reaching(&self, name: &str, at: usize) -> Option<&Set> {
        let local = self.locals.get(name)?;
        let set = local.sets.iter().rev().find(|s| s.name < at)?;
        if set.right.1 >= at || self.block_end(set.right.1 + 1) < at {
            return None;
        }
        // `case X:` in the set's own block, or any label, lets another path in
        let mut k = set.right.1 + 1;
        while k < at {
            if matches!(self.t(k), "case" | "default") {
                return None;
            }
            if self.t(k) == "{" {
                if self.pair[k] > at {
                    break; // a switch opened after the assignment: every arm follows it
                }
                k = self.pair[k];
            }
            k += 1;
        }
        let label = |k: usize| self.t(k) == ":" && self.is_name(k - 1) && matches!(self.t(k - 2), ";" | "{" | "}") && self.t(k - 1) != "default";
        if (set.right.1 + 1..at).any(label) {
            return None;
        }
        // a loop around the use only: a later pass could come from another assignment
        for (from, to) in self.loops() {
            if set.name < from && from <= at && at < to && local.sets.iter().any(|s| from <= s.name && s.name < to) {
                return None;
            }
        }
        Some(set)
    }

    /// Every loop's first and last token. An unbraced body ends at its statement's end.
    fn loops(&self) -> Vec<(usize, usize)> {
        let mut out = vec![];
        for i in 0..self.tokens.len() {
            match self.t(i) {
                "do" => {
                    let end = if self.t(i + 1) == "{" { self.semicolon(self.pair[i + 1] + 1) } else { None };
                    out.push((i, end.unwrap_or(self.block_end(i + 1)) + 1));
                }
                "while" | "for" if self.t(i + 1) == "(" => {
                    if i > 0 && self.t(i - 1) == "}" && self.pair[i - 1] > 0 && self.t(self.pair[i - 1] - 1) == "do" {
                        continue;
                    }
                    let body = self.pair[i + 1] + 1;
                    let end = if self.t(body) == "{" { self.pair[body] } else { self.block_end(body) };
                    out.push((i, end + 1));
                }
                _ => {}
            }
        }
        out
    }

    fn address(&self, from: usize, to: usize, depth: usize) -> Option<Address> {
        if from >= to || depth > 40 {
            return None;
        }
        // the terms of a sum
        let mut terms = vec![];
        let (mut k, mut start, mut sign) = (from, from, 1);
        while k < to {
            match self.t(k) {
                "(" | "[" => k = self.pair[k],
                "+" | "-" if k > start => {
                    terms.push((start, k, sign));
                    sign = if self.t(k) == "-" { -1 } else { 1 };
                    start = k + 1;
                }
                _ => {}
            }
            k += 1;
        }
        terms.push((start, to, sign));
        if terms.len() == 1 && sign == 1 {
            return self.term(from, to, depth + 1);
        }
        let mut values = vec![];
        for (a, b, s) in terms {
            let v = self.term(a, b, depth + 1)?;
            if s < 0 && (v.base.is_some() || v.scale.is_some() || v.pointee.is_some()) {
                return None;
            }
            values.push((v, s));
        }
        let pointers = values.iter().filter(|(v, _)| v.pointee.is_some()).count();
        if pointers > 1 {
            return None;
        }
        let pointee = values.iter().find_map(|(v, _)| v.pointee.clone());
        let unit = match &pointee {
            Some(t) => size_of(t)?,
            None => 1,
        };
        let mut out = Address { pointee: pointee.clone(), ..Address::default() };
        for (v, s) in values {
            let by = if v.pointee.is_some() { 1 } else { unit };
            if v.base.is_some() {
                if out.base.is_some() || pointee.is_some() && v.pointee.is_none() {
                    return None;
                }
                out.base = v.base;
            }
            if let Some(mut scale) = v.scale {
                if out.scale.is_some() {
                    return None;
                }
                scale.stride *= by;
                out.scale = Some(scale);
            }
            out.offset += s * v.offset * by;
            out.raw += s * v.raw;
            out.locals.extend(v.locals);
            out.seen.extend(v.seen);
        }
        Some(out)
    }

    fn term(&self, from: usize, to: usize, depth: usize) -> Option<Address> {
        if from >= to || depth > 40 {
            return None;
        }
        if to == from + 1 {
            if let Some(n) = self.number(from) {
                return Some(Address { offset: n, raw: n, ..Address::default() });
            }
            return self.is_name(from).then(|| self.named(from, depth))?;
        }
        if let Some(ty) = self.cast(from) {
            let mut v = self.term(self.pair[from] + 1, to, depth + 1)?;
            match ty.strip_suffix('*') {
                Some(t) => v.pointee = Some(t.to_string()),
                None if matches!(ty.as_str(), "s32" | "u32" | "int") => v.pointee = None,
                None => return None,
            }
            return Some(v);
        }
        if self.t(from) == "(" && self.pair[from] == to - 1 {
            // `(tmp = address)`, where nothing else reads tmp
            if self.is_name(from + 1) && self.t(from + 2) == "=" {
                let name = self.t(from + 1);
                let local = self.locals.get(name)?;
                let uses = (0..self.tokens.len()).filter(|&i| self.t(i) == name).count();
                if uses != 2 || !local.sets.is_empty() || size_of(&local.ty)? != 4 {
                    return None;
                }
                let mut v = self.address(from + 3, to - 1, depth + 1)?;
                v.pointee = local.ty.strip_suffix('*').map(str::to_string);
                v.locals.insert(name.to_string());
                v.seen.push(from + 1);
                return Some(v);
            }
            return self.address(from + 1, to - 1, depth + 1);
        }
        if self.t(from) == "&" && to == from + 2 && self.is_name(from + 1) {
            let name = self.t(from + 1);
            if self.locals.contains_key(name) {
                return None;
            }
            let (ty, array) = self.declaration(name)?;
            let pointee = if array { "?".to_string() } else { ty };
            return Some(Address { base: Some(name.to_string()), pointee: Some(pointee), seen: vec![from + 1], ..Address::default() });
        }
        // INDEX * STRIDE
        let mut k = from;
        while k < to && self.t(k) != "*" {
            k = if matches!(self.t(k), "(" | "[") { self.pair[k] + 1 } else { k + 1 };
        }
        if k <= from || k + 1 >= to {
            return None;
        }
        let (stride, index) = if k + 2 == to && self.number(k + 1).is_some() {
            (self.number(k + 1)?, (from, k))
        } else if k == from + 1 {
            (self.number(from)?, (k + 1, to))
        } else {
            return None;
        };
        let (mut a, mut b) = index;
        while self.t(a) == "(" && self.pair[a] == b - 1 {
            (a, b) = (a + 1, b - 1);
        }
        if stride <= 0 || b > a + 1 && a == index.0 {
            return None; // `a + b * S`: not reached, sums are split first
        }
        let mut names = vec![];
        for i in a..b {
            let operand = (i - a) % 2 == 0;
            if operand && self.is_name(i) && !KEYWORDS.contains(&self.t(i)) {
                names.push(self.t(i).to_string());
            } else if !(operand && self.number(i).is_some() || !operand && matches!(self.t(i), "+" | "-")) {
                return None;
            }
        }
        if names.is_empty() || (b - a) % 2 == 0 {
            return None;
        }
        let text = self.f.text[self.tokens[a].start..self.tokens[b - 1].end].to_string();
        Some(Address { scale: Some(Scale { text, names, stride, read_at: None }), ..Address::default() })
    }

    /// A name used as an address: a global array, or a local holding (part of) one.
    fn named(&self, at: usize, depth: usize) -> Option<Address> {
        let name = self.t(at);
        if let Some(local) = self.locals.get(name) {
            if size_of(&local.ty)? != 4 || matches!(local.ty.as_str(), "f32" | "float") {
                return None;
            }
            let set = self.reaching(name, at)?;
            let mut v = self.address(set.right.0, set.right.1, depth + 1)?;
            if v.base.is_none() && v.scale.is_none() {
                return None;
            }
            v.pointee = local.ty.strip_suffix('*').map(str::to_string);
            if let Some(scale) = &mut v.scale {
                scale.read_at.get_or_insert(set.right.1);
            }
            v.locals.insert(name.to_string());
            v.seen = vec![at];
            return Some(v);
        }
        let (ty, array) = self.declaration(name)?;
        (array && !self.private(name)).then(|| Address {
            base: Some(name.to_string()),
            pointee: Some(ty),
            seen: vec![at],
            ..Address::default()
        })
    }

    /// The widest address expression around the name at token `at`: (first token, one past the last, value).
    fn widest(&self, at: usize) -> Option<(usize, usize, Address)> {
        let from = if at > 0 && self.t(at - 1) == "&" && !self.locals.contains_key(self.t(at)) { at - 1 } else { at };
        let mut best = self.term(from, at + 1, 0).map(|v| (from, at + 1, v));
        let (mut a, mut b) = (from, at + 1);
        loop {
            let stop = |t: &str| {
                matches!(t, "" | "(" | "[" | "{" | ")" | "]" | "}" | "," | ";" | "?" | ":" | "return" | "case" | "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" | "|" | "^" | "!")
                    || t.ends_with('=')
            };
            while a > 0 && (matches!(self.t(a - 1), ")" | "]") || !stop(self.t(a - 1))) {
                a = if matches!(self.t(a - 1), ")" | "]") { self.pair[a - 1] } else { a - 1 };
            }
            while b < self.tokens.len() && (matches!(self.t(b), "(" | "[") || !stop(self.t(b))) {
                b = if matches!(self.t(b), "(" | "[") { self.pair[b] + 1 } else { b + 1 };
            }
            match self.address(a, b, 0) {
                Some(v) => best = Some((a, b, v)),
                None => return best,
            }
            // out through `(tmp = ..)` and plain grouping, never a call's brackets
            if a > 1 && self.t(a - 1) == "=" && self.is_name(a - 2) && self.t(b) == ")" && a > 2 && self.t(a - 3) == "(" {
                a -= 2;
            }
            let grouped = a > 0 && self.t(a - 1) == "(" && self.t(b) == ")" && (a < 2 || !self.is_name(a - 2) && !matches!(self.t(a - 2), ")" | "]"))
                // `(T *)(address)`: the `)` before it closes a cast
                || a > 1 && self.t(a - 1) == "(" && self.t(b) == ")" && self.t(a - 2) == ")" && self.cast(self.pair[a - 2]).is_some();
            if !grouped {
                return best;
            }
            (a, b) = (a - 1, b + 1);
            match self.address(a, b, 0) {
                Some(v) => best = Some((a, b, v)),
                None => return best,
            }
        }
    }

    /// The call whose argument list (at its own level) holds tokens `a..b` as one whole argument.
    fn argument(&self, a: usize, b: usize) -> bool {
        if a == 0 || !matches!(self.t(a - 1), "(" | ",") || !matches!(self.t(b), "," | ")") {
            return false;
        }
        let mut k = a;
        while k > 0 {
            match self.t(k - 1) {
                ")" | "]" => k = self.pair[k - 1],
                "(" => return k > 1 && self.is_name(k - 2) && !KEYWORDS.contains(&self.t(k - 2)),
                ";" | "{" | "}" | "[" | "=" => return false,
                _ => k -= 1,
            }
        }
        false
    }

    /// How the address in tokens `a..b` is used: the rewritten span, the member's type (`None`: passed on) and the bytes
    /// the use itself adds.
    fn context(&self, a: usize, b: usize, v: &Address) -> Option<((usize, usize), Option<String>, i64)> {
        let span = |x: usize, y: usize| (self.tokens[x].start, self.tokens[y].end);
        if matches!(self.t(b), "->" | "." | "++" | "--" | "(") || a > 0 && matches!(self.t(a - 1), "++" | "--") {
            return None;
        }
        // M2C_FIELD(address, T *, K)
        if a > 1 && self.t(a - 1) == "(" && self.t(a - 2) == "M2C_FIELD" && self.t(b) == "," {
            let close = self.pair[a - 1];
            let comma = (b + 1..close).find(|&k| self.t(k) == ",")?;
            let ty = self.type_text(b + 1, comma)?;
            let ty = ty.strip_suffix('*')?.to_string();
            let k = self.address(comma + 1, close, 0)?;
            if k.base.is_some() || k.scale.is_some() || k.pointee.is_some() || ty == "void" {
                return None;
            }
            return Some((span(a - 2, close), Some(ty), k.offset));
        }
        // address[K]
        if self.t(b) == "[" {
            let ty = v.pointee.clone().filter(|t| t != "void")?;
            let close = self.pair[b];
            let k = self.address(b + 1, close, 0)?;
            let unary = a > 0 && matches!(self.t(a - 1), "*" | "&");
            if k.base.is_some() || k.scale.is_some() || self.t(close + 1) == "[" || unary {
                return None;
            }
            let size = size_of(&ty)?;
            return Some((span(a, close), Some(ty), k.offset * size));
        }
        // *(T *) address, *address
        if a > 1 && self.t(a - 1) == ")" {
            let open = self.pair[a - 1];
            let ty = self.cast(open)?.strip_suffix('*')?.to_string();
            return (open > 0 && self.t(open - 1) == "*" && ty != "void").then(|| (span(open - 1, b - 1), Some(ty), 0));
        }
        if a > 1 && self.t(a - 1) == "*" && (!self.is_name(a - 2) || KEYWORDS.contains(&self.t(a - 2))) && self.tokens[a - 2].kind != Kind::Number {
            let ty = v.pointee.clone().filter(|t| t != "void")?;
            return Some((span(a - 1, b - 1), Some(ty), 0));
        }
        self.argument(a, b).then(|| (span(a, b - 1), None, 0))
    }

    // ---- hazards -----------------------------------------------------------------------------------------------------

    /// The token runs that can execute between the assignment ending at token `set` and the use at token `at`: the arms the
    /// use is not in are left out, and a loop around the use only is taken whole.
    fn path(&self, set: usize, at: usize) -> Vec<bool> {
        let mut on: Vec<bool> = (0..self.tokens.len()).map(|k| set < k && k < at).collect();
        // `if (..) { x } else { use }`: x is not on the way
        for open in set + 1..at {
            if self.t(open) != "{" || self.pair[open] < at {
                continue;
            }
            let mut k = open;
            loop {
                if k > 0 && self.t(k - 1) == ")" {
                    let cond = self.pair[k - 1];
                    if cond < 2 || self.t(cond - 1) != "if" || self.t(cond - 2) != "else" {
                        break;
                    }
                    k = cond - 1;
                }
                if k < 2 || self.t(k - 1) != "else" || self.t(k - 2) != "}" {
                    break;
                }
                let shut = k - 2;
                let from = self.pair[shut];
                if from <= set {
                    break;
                }
                on[from..=shut].fill(false);
                k = from;
            }
        }
        for (from, to) in self.loops() {
            if from <= at && at < to && !(from <= set && set < to) {
                on[from..to.min(self.tokens.len())].fill(true);
            }
        }
        on
    }

    fn assigns(&self, k: usize, name: &str) -> bool {
        if self.t(k) != name || k > 0 && matches!(self.t(k - 1), "." | "->") {
            return false;
        }
        let next = self.t(k + 1);
        matches!(next, "++" | "--")
            || next.ends_with('=') && !matches!(next, "==" | "!=" | "<=" | ">=")
            || k > 0 && matches!(self.t(k - 1), "++" | "--" | "&")
    }

    /// A call's callee at token `k` (`""` for one through a pointer).
    fn callee(&self, k: usize) -> Option<&str> {
        if self.t(k) != "(" || k == 0 {
            return None;
        }
        if self.is_name(k - 1) {
            return (!KEYWORDS.contains(&self.t(k - 1))).then(|| self.t(k - 1));
        }
        if self.t(k - 1) == "]" {
            return Some("");
        }
        // `(*fp)(..)` and `((T (*)(..)) p)(..)`; a cast or an `if (..)` before a bracket is no call
        if self.t(k - 1) == ")" {
            let open = self.pair[k - 1];
            let header = open > 0 && matches!(self.t(open - 1), "if" | "while" | "for" | "switch");
            let function_type = (open + 1..k - 1).any(|i| self.t(i) == "(" && self.t(i + 1) == "*" && self.t(i + 2) == ")");
            return (!header && (self.t(open + 1) == "*" || function_type)).then_some("");
        }
        None
    }

    /// Whether the index read at token `set` still has its value at the site (tokens `a..b`).
    fn unchanged(&self, scale: &Scale, a: usize, b: usize) -> bool {
        let Some(set) = scale.read_at else { return true };
        let on = self.path(set, a);
        let (first, last) = (self.statement(a), self.evaluated(b));
        // the rest of the site's own statement has no order to rely on
        let mut own: Vec<usize> = (first.max(set + 1)..last.min(self.tokens.len())).collect();
        own.retain(|&k| !(a <= k && k < b));
        let walked = |k: usize| on[k] || own.contains(&k);
        for name in &scale.names {
            if (0..self.tokens.len()).any(|k| walked(k) && self.assigns(k, name)) {
                return false;
            }
            if self.private(name) {
                continue;
            }
            if self.declaration(name).is_none_or(|(ty, array)| array || size_of(&ty).is_none()) || !self.held_global(name, set, a, b, &on, &own) {
                return false;
            }
        }
        true
    }

    /// A global index on the way to a site: no store through a pointer, and after a call the target loads it again.
    fn held_global(&self, name: &str, set: usize, a: usize, b: usize, on: &[bool], own: &[usize]) -> bool {
        for k in (0..self.tokens.len()).filter(|&k| on[k]) {
            let t = self.t(k);
            if !(t.ends_with('=') && !matches!(t, "==" | "!=" | "<=" | ">=") || matches!(t, "++" | "--")) {
                continue;
            }
            let s = self.statement(k);
            let mut i = s;
            let plain = self.is_name(i) && {
                i += 1;
                if self.t(i) == "[" && (self.locals.contains_key(self.t(s)) || self.declaration(self.t(s)).is_some_and(|d| d.1)) {
                    i = self.pair[i] + 1;
                }
                while self.t(i) == "." && self.is_name(i + 1) {
                    i += 2;
                }
                i == k
            };
            // `for (i = 0; ..)`, `i++` of a loop header
            let header = k > 1 && (self.is_name(k - 1) && matches!(self.t(k - 2), "(" | ";" | ","));
            if !plain && !header {
                return false;
            }
        }
        // the calls on the way; the one the site is an argument of has not run yet
        let encloses = |k: usize| k < a && self.pair[k] >= b;
        let calls: Vec<usize> = (0..self.tokens.len()).filter(|&k| on[k] && self.callee(k).is_some() && !encloses(k)).collect();
        if own.iter().any(|&k| self.callee(k).is_some() && !encloses(k)) {
            return false;
        }
        let Some(&last) = calls.last() else { return true };
        // in a loop around the site only, "the last call" is not one place
        if self.loops().iter().any(|&(from, to)| from <= a && a < to && !(from <= set && set < to)) {
            return false;
        }
        let callee = self.callee(last).unwrap();
        let count = |upto: usize| (0..upto).filter(|&k| self.callee(k) == Some(callee)).count();
        if callee.is_empty() {
            return false;
        }
        // the source's own reads of the global before the next call would explain a load
        let next = (b..self.tokens.len()).find(|&k| self.callee(k).is_some() && !encloses(k)).unwrap_or(self.tokens.len());
        let others = (self.pair[last]..next).filter(|&k| self.t(k) == name).count();
        let lines: Vec<&str> = self.asm.lines().map(instruction).filter(|l| !l.is_empty()).collect();
        let jumps: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].split_whitespace().next() == Some("jal")).collect();
        let to_callee: Vec<usize> = jumps.iter().copied().filter(|&i| lines[i].split_whitespace().nth(1) == Some(callee)).collect();
        if to_callee.len() != count(self.tokens.len()) {
            return false;
        }
        let Some(&jump) = to_callee.get(count(last)) else { return false };
        let until = jumps.iter().copied().find(|&i| i > jump + 1).map_or(lines.len(), |i| (i + 2).min(lines.len()));
        let low = format!("%lo({name})");
        let loads = lines[(jump + 2).min(until)..until].iter().filter(|l| l.starts_with('l') && !l.starts_with("lui") && l.contains(&low)).count();
        loads > others
    }

    // ---- the target's addresses --------------------------------------------------------------------------------------

    /// A symbol's address: from its automatic name, else from the encoded `%hi`/`%lo` immediates of the target.
    fn symbol(&self, name: &str) -> Option<i64> {
        if let Some(h) = name.strip_prefix("D_").filter(|h| h.len() == 8) {
            return i64::from_str_radix(h, 16).ok();
        }
        let immediate = |mark: String| {
            self.asm.lines().find(|l| l.contains(&mark)).and_then(|l| {
                let words: Vec<&str> = l.split("*/").next()?.split_whitespace().collect();
                let word = words.last().filter(|w| w.len() == 8 && words[0] == "/*")?;
                Some(i64::from_str_radix(word, 16).ok()? & 0xFFFF)
            })
        };
        let (high, low) = (immediate(format!("%hi({name})"))?, immediate(format!("%lo({name})"))?);
        Some((high << 16) + if low >= 0x8000 { low - 0x10000 } else { low })
    }

    /// Whether the target adds the constant `k` somewhere.
    fn adds(&self, k: i64) -> bool {
        self.asm.lines().map(instruction).any(|l| l.starts_with("addiu") && l.rsplit(',').next().and_then(literal) == Some(k))
    }
}

/// An assembly line without splat's comment prefix.
fn instruction(line: &str) -> &str {
    line.rsplit("*/").next().unwrap_or("").trim()
}

/// Reads every use of the tables and the locals pointing into them; a table with a use it can't read is left out.
fn tables(r: &Reader) -> BTreeMap<String, Table> {
    let mut out: BTreeMap<String, Table> = BTreeMap::new();
    let mut spoiled: BTreeSet<String> = BTreeSet::new(); // locals with a use this can't read
    let mut sites: Vec<(String, Address, Site)> = vec![];
    for at in 0..r.tokens.len() {
        if !r.is_name(at) || at > 0 && matches!(r.t(at - 1), "." | "->") {
            continue;
        }
        let name = r.t(at).to_string();
        let local = r.locals.get(&name);
        if local.is_some_and(|l| l.declared == at || l.sets.iter().any(|s| s.name == at)) {
            continue;
        }
        if local.is_none() && !matches!(r.declaration(&name), Some((ref t, _)) if size_of(t).is_some()) {
            continue;
        }
        // `(tmp = address)`: read from the address
        if local.is_some() && r.t(at + 1) == "=" && r.t(at - 1) == "(" {
            continue;
        }
        // the inner names of a wider address are found from it as well: keep one site per address
        if sites.iter().any(|(_, v, _)| v.seen.contains(&at)) {
            continue;
        }
        let within = |s: &Set| s.right.0 <= at && at < s.right.1;
        let found = r.widest(at);
        // the right side of a local that goes away: read when that local is
        if let Some((holder, set)) = r.locals.iter().find_map(|(n, l)| l.sets.iter().find(|s| within(s)).map(|s| (n, s))) {
            if found.as_ref().is_some_and(|(a, b, v)| (*a, *b) == set.right && (v.base.is_some() || v.scale.is_some())) && r.locals[holder].ty != "?" {
                continue;
            }
        }
        let Some((a, b, v)) = found else {
            if local.is_some() {
                spoiled.insert(name);
            }
            continue;
        };
        let read = (|| {
            let (span, member, more) = r.context(a, b, &v)?;
            let (base, scale) = (v.base.clone()?, v.scale.clone()?);
            r.unchanged(&scale, a, b).then(|| (base, Site { span, member, offset: v.offset + more, raw: v.raw + more, index: scale.text.clone(), shift: 0 }))
        })();
        match read {
            Some((base, site)) => sites.push((base, v, site)),
            None => spoiled.extend(v.locals),
        }
    }
    // locals read together go together (a local that stays and reads a removed one is caught by `covered`)
    loop {
        let before = spoiled.len();
        for (_, v, _) in &sites {
            if v.locals.iter().any(|l| spoiled.contains(l)) {
                spoiled.extend(v.locals.iter().cloned());
            }
        }
        if spoiled.len() == before {
            break;
        }
    }
    // symbols inside one record are one table
    let strides: BTreeMap<String, BTreeSet<i64>> = sites.iter().fold(BTreeMap::new(), |mut m, (b, v, _)| {
        m.entry(b.clone()).or_insert_with(BTreeSet::new).insert(v.scale.as_ref().unwrap().stride);
        m
    });
    let home = |base: &String| -> (String, i64) {
        let Some(at) = r.symbol(base) else { return (base.clone(), 0) };
        let mut best = (base.clone(), 0);
        for (other, s) in &strides {
            if let Some(o) = r.symbol(other).filter(|_| s == &strides[base] && s.len() == 1) {
                let gap = at - o;
                if gap > best.1 && gap < *s.first().unwrap() {
                    best = (other.clone(), gap);
                }
            }
        }
        best
    };
    let mut bad: BTreeSet<String> = BTreeSet::new();
    let mut owner: BTreeMap<String, String> = BTreeMap::new();
    for (base, v, mut site) in sites {
        let (table, gap) = home(&base);
        let stride = v.scale.as_ref().unwrap().stride;
        let entry = out.entry(table.clone()).or_insert_with(|| Table { stride, ..Table::default() });
        site.shift = gap;
        if entry.stride != stride || v.locals.iter().any(|l| spoiled.contains(l)) {
            bad.insert(table.clone());
        }
        for l in &v.locals {
            if owner.insert(l.clone(), table.clone()).is_some_and(|o| o != table) {
                bad.insert(table.clone());
                bad.insert(owner[l].clone());
            }
        }
        entry.bases.insert(base);
        entry.seen.extend(v.seen);
        entry.locals.extend(v.locals);
        entry.sites.push(site);
    }
    // a local two tables share would leave one of them half rewritten
    let shared: BTreeSet<String> = out.iter().flat_map(|(n, t)| t.locals.iter().map(move |l| (l.clone(), n.clone())))
        .fold(BTreeMap::<String, BTreeSet<String>>::new(), |mut m, (l, n)| { m.entry(l).or_default().insert(n); m })
        .into_values().filter(|n| n.len() > 1).flatten().collect();
    let covered = |t: &Table| {
        let gone = locals_removed(r, &t.locals);
        t.locals.iter().all(|l| {
            (0..r.tokens.len()).filter(|&i| r.t(i) == l && !matches!(r.t(i.max(1) - 1), "." | "->")).all(|i| {
                let p = r.tokens[i].start;
                i == r.locals[l].declared || gone.iter().any(|e| e.0 <= p && p < e.1) || t.sites.iter().any(|s| s.span.0 <= p && p < s.span.1)
            })
        })
    };
    out.retain(|n, t| !bad.contains(n) && covered(t) && !shared.contains(n) && settle(r, t) && (t.sites.len() > 1 || !t.locals.is_empty()));
    out
}

/// Puts each site's offset inside the record; `false` when one doesn't fit.
fn settle(r: &Reader, t: &mut Table) -> bool {
    let stride = t.stride;
    for s in &mut t.sites {
        let size = s.member.as_deref().map_or(Some(1), size_of);
        let Some(size) = size else { return false };
        let fits = |k: i64| k >= 0 && k + size <= stride && k % size == 0;
        let (typed, bytes) = (s.offset + s.shift, s.raw + s.shift);
        if fits(typed) {
            s.offset = typed;
        } else if fits(bytes) && r.adds(s.raw) && !r.adds(s.offset) {
            // `&T + 0x20` with a word-typed T: past the record as C reads it, and the target adds 0x20 bytes
            s.offset = bytes;
        } else {
            return false;
        }
    }
    true
}

struct Record {
    text: String,
    /// offset -> (type, whether an array)
    members: BTreeMap<i64, (String, bool)>,
}

fn record(tag: &str, t: &Table) -> Option<Record> {
    let mut members: BTreeMap<i64, (String, bool)> = BTreeMap::new();
    for s in t.sites.iter() {
        if let Some(ty) = &s.member {
            let known = members.entry(s.offset).or_insert_with(|| (ty.clone(), false));
            if size_of(&known.0) != size_of(ty) {
                return None;
            }
        }
    }
    for s in t.sites.iter().filter(|s| s.member.is_none()) {
        members.entry(s.offset).or_insert_with(|| ("u8".into(), true)).1 = true;
    }
    let starts: Vec<i64> = members.keys().copied().chain([t.stride]).collect();
    let (mut text, mut at) = (String::from("typedef struct {\n"), 0);
    for (i, (offset, (ty, array))) in members.iter().enumerate() {
        let (size, next) = (size_of(ty)?, starts[i + 1]);
        if offset + size > next || t.stride % size.min(8) != 0 {
            return None;
        }
        if *offset > at {
            text.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", offset - at));
        }
        let gap = if ty.ends_with('*') { "" } else { " " };
        if *array {
            text.push_str(&format!("    {ty}{gap}m{offset:X}[0x{:X}];\n", (next - offset) / size));
            at = offset + (next - offset) / size * size;
        } else {
            text.push_str(&format!("    {ty}{gap}m{offset:X};\n"));
            at = offset + size;
        }
    }
    if t.stride > at {
        text.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", t.stride - at));
    }
    text.push_str(&format!("}} {tag};\n"));
    Some(Record { text, members })
}

/// The edit that removes a statement: its whole line when it stands alone there.
fn removed(text: &str, start: usize, end: usize) -> (usize, usize, String) {
    let (a, b) = own_lines(text, start, end).unwrap_or_else(|| {
        let spaces = text[end..].len() - text[end..].trim_start_matches(' ').len();
        (start, end + spaces)
    });
    (a, b, String::new())
}

fn locals_removed(r: &Reader, names: &BTreeSet<String>) -> Vec<(usize, usize, String)> {
    let mut edits = vec![];
    for name in names {
        let l = &r.locals[name];
        edits.extend(l.remove.map(|(a, b)| removed(&r.f.text, a, b)));
        edits.extend(l.sets.iter().map(|s| removed(&r.f.text, s.start, s.end)));
    }
    edits
}

type Edits = Vec<(usize, usize, String)>;

/// One table's edits, the record in the table's declaration (`declare`) or in a cast of it.
fn table_edits(r: &Reader, name: &str, t: &Table, tag: &str, declare: bool) -> Option<Edits> {
    let rec = record(tag, t)?;
    let mut edits = locals_removed(r, &t.locals);
    let row = if declare {
        // every other mention would read the new type
        let b = r.f.clean.as_bytes();
        let all = occurrences(b, 0, b.len(), name);
        let mut outside = all.iter().filter(|&&p| p < r.f.open || p >= r.f.end);
        let (Some(&at), None) = (outside.next(), outside.next()) else { return None };
        let start = r.f.clean[..at].rfind(['\n', ';', '}']).map_or(0, |p| p + 1);
        let end = at + r.f.clean[at..].find(';')? + 1;
        let inside_removed = |p: usize| edits.iter().any(|e| e.0 <= p && p < e.1) || t.sites.iter().any(|s| s.span.0 <= p && p < s.span.1);
        if !r.f.clean[start..at].trim_start().starts_with("extern ") || at > r.start || all.iter().any(|&p| p != at && !inside_removed(p)) {
            return None;
        }
        edits.push((start, end, format!("{}extern {tag} {name}[];", rec.text)));
        name.to_string()
    } else {
        let line = r.f.text[..r.start].rfind('\n').map_or(0, |p| p + 1);
        edits.push((line, line, rec.text.clone()));
        let amp = if r.declaration(name)?.1 { "" } else { "&" };
        format!("(({tag} *){amp}{name})")
    };
    for s in &t.sites {
        let (ty, array) = &rec.members[&s.offset];
        let m = format!("{row}[{}].m{:X}{}", s.index, s.offset, if *array && s.member.is_some() { "[0]" } else { "" });
        let text = match &s.member {
            Some(want) if want != ty => format!("(*({want} *)&{m})"),
            _ => m,
        };
        edits.push((s.span.0, s.span.1, text));
    }
    Some(edits)
}

/// `P = &ARRAY[INDEX];` read as `*P` or `P->member`: (local, its edits, whether a call or a second assignment kept
/// `element_pointer_direct_index` from it).
fn element_pointers(r: &Reader) -> Vec<(String, Edits, bool)> {
    let mut out = vec![];
    'locals: for (name, l) in &r.locals {
        if l.sets.is_empty() || !l.sets.iter().all(|s| r.t(s.right.0) == "&") || !r.private(name) {
            continue;
        }
        let head = r.locals[name].remove;
        let Some((from, _)) = head else { continue };
        let ty = r.f.clean[from..r.tokens[l.declared].start].trim().to_string();
        let Some(pointee) = ty.strip_suffix('*').map(|t| t.trim().to_string()).filter(|t| identifier(t)) else { continue };
        let mut elements = vec![];
        for s in &l.sets {
            // `& object(.member)* [ index ]`
            let first = s.right.0 + 1;
            let mut k = first + 1;
            while r.t(k) == "." && r.is_name(k + 1) {
                k += 2;
            }
            if !r.is_name(first) || r.t(k) != "[" || r.pair[k] + 1 != s.right.1 {
                continue 'locals;
            }
            let array = r.t(k - 1);
            let index: Vec<usize> = (k + 1..r.pair[k]).collect();
            let good = index.iter().enumerate().all(|(n, &i)| {
                if n % 2 == 0 { r.is_name(i) || r.number(i).is_some() } else { matches!(r.t(i), "+" | "-") }
            });
            let names: Vec<String> = index.iter().filter(|&&i| r.is_name(i)).map(|&i| r.t(i).to_string()).collect();
            if !good || index.len() % 2 == 0 || names.is_empty() || !element_type(r, array, &pointee) {
                continue 'locals;
            }
            // the object itself, not a pointer that could move
            if k == first + 1 && r.locals.contains_key(array) == false && !r.declaration(array).is_some_and(|d| d.1) {
                continue 'locals;
            }
            let text = r.f.text[r.tokens[first].start..r.tokens[s.right.1 - 1].end].to_string();
            elements.push((text, names));
        }
        let mut edits = locals_removed(r, &BTreeSet::from([name.clone()]));
        let mut held = l.sets.len() > 1;
        let mut uses = 0;
        for at in (0..r.tokens.len()).filter(|&i| r.t(i) == name && i != l.declared && !l.sets.iter().any(|s| s.name == i)) {
            if at > 0 && matches!(r.t(at - 1), "." | "->") {
                continue;
            }
            let Some(set) = r.reaching(name, at) else { continue 'locals };
            let (text, names) = &elements[l.sets.iter().position(|s| s.name == set.name).unwrap()];
            let scale = Scale { text: text.clone(), names: names.clone(), stride: 1, read_at: Some(set.right.1) };
            if !r.unchanged(&scale, at, at + 1) {
                continue 'locals;
            }
            held |= r.path(set.right.1, at).iter().enumerate().any(|(k, &on)| on && r.callee(k).is_some_and(|_| r.pair[k] < at));
            uses += 1;
            let next = r.t(at + 1);
            if next == "->" {
                edits.push((r.tokens[at].start, r.tokens[at + 1].end, format!("{text}.")));
            } else if at > 0 && r.t(at - 1) == "*" && !matches!(next, "[" | "(" | "++" | "--" | ".") {
                edits.push((r.tokens[at - 1].start, r.tokens[at].end, text.clone()));
            } else {
                continue 'locals;
            }
        }
        if uses > 0 {
            out.push((name.clone(), edits, held));
        }
    }
    out
}

/// Whether every array called `array` that the source or header declares has elements of type `ty`.
fn element_type(r: &Reader, array: &str, ty: &str) -> bool {
    let mut found = false;
    for text in [r.f.clean.as_str(), r.header] {
        let b = text.as_bytes();
        for at in occurrences(b, 0, b.len(), array) {
            let line = text[..at].rfind([';', '{', '}', '\n']).map_or(0, |p| p + 1);
            let head = text[line..at].trim().trim_start_matches("extern ").trim();
            if !text[at + array.len()..].trim_start().starts_with('[') || !identifier(head) || head == "return" || head == "else" {
                continue;
            }
            if head != ty {
                return false;
            }
            found = true;
        }
    }
    found
}

/// `(family, child)`: every table and element pointer together, then each alone; the record declared, then in casts.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(f) = function(source, name) else { return vec![] };
    let Some((start, _)) = super::csource::find(source, name) else { return vec![] };
    let (header, asm): (String, String) = (header.iter().collect(), asm.iter().collect());
    let Some(r) = Reader::new(&f, start, &header, &asm) else { return vec![] };
    let tables = tables(&r);
    let pointers = element_pointers(&r);
    let everything = format!("{}\n{header}", f.text);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut add = |chosen: &[(&String, &Table)], pointers: &[&(String, Edits, bool)], declare: bool| {
        let mut edits: Edits = vec![];
        for (n, (name, t)) in chosen.iter().enumerate() {
            let tag = fresh(&everything, &if n == 0 { "TableRecord".to_string() } else { format!("TableRecord{}_", n + 1) });
            let Some(e) = table_edits(&r, name, t, &tag, declare).or_else(|| table_edits(&r, name, t, &tag, false)) else { return };
            edits.extend(e);
        }
        for p in pointers {
            edits.extend(p.1.iter().cloned());
        }
        if edits.is_empty() {
            return;
        }
        if let Some(child) = apply(&f.text, edits) {
            let child = (cs(FAMILY), cs(&child));
            if out.len() < LIMIT && !out.contains(&child) {
                out.push(child);
            }
        }
    };
    let all: Vec<(&String, &Table)> = tables.iter().collect();
    let every: Vec<&(String, Edits, bool)> = pointers.iter().collect();
    if !all.is_empty() || every.iter().any(|p| p.2) {
        add(&all, &every, true);
        if !all.is_empty() {
            add(&all, &every, false);
        }
    }
    if all.len() + every.len() > 1 {
        for one in &all {
            add(&[*one], &[], true);
        }
        for p in every.iter().filter(|p| p.2) {
            add(&[], &[p], true);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_record_subscripts.variants" => {
            let rest = |i: usize| a.get(i).map_or(vec![], |t| text(t));
            let v = variants(&text(a[0]), &text(a[1]), &rest(2), &rest(3));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[], &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    // a global index read before a call and used after it, the address passed on too
    const HELD: &str = "extern char gTable[];\nextern s32 gIndex;\nextern s8 gOut;\nextern u16 gFlags;\n\nvoid f(void) {\n    char *ent;\n    s32 idx;\n    s32 r;\n\n    idx = gIndex * 0x38;\n    ent = gTable + idx;\n    gFlags |= 2;\n    r = ask(1, *(u16 *)(ent + 8), *(s32 *)(ent + 4), ent + 0xE, ent + 0xA);\n    if (*(u8 *)(ent + 0x37) != 0) {\n        gOut = conv(*(u8 *)(ent + 0xA));\n    }\n    done(r);\n}\n";
    const RELOADS: &str = "lw $v1, %lo(gIndex)($s1)\njal ask\nnop\nlw $a0, %lo(gIndex)($s1)\nlbu $v1, 0x37($a0)\njal conv\nnop\njal done\nnop\n";

    #[test]
    fn a_global_index_the_target_reads_again_is_subscripted_at_every_use() {
        let out = run(HELD, RELOADS);
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[0].starts_with("typedef struct {\n    u8 pad0[0x4];\n    s32 m4;\n    u16 m8;\n    u8 mA[0x4];\n    u8 mE[0x29];\n    u8 m37;\n} TableRecord;\nextern TableRecord gTable[];\n"), "{}", out[0]);
        assert!(out[0].contains("    s32 r;\n\n    gFlags |= 2;\n    r = ask(1, gTable[gIndex].m8, gTable[gIndex].m4, gTable[gIndex].mE, gTable[gIndex].mA);\n    if (gTable[gIndex].m37 != 0) {\n        gOut = conv(gTable[gIndex].mA[0]);\n"), "{}", out[0]);
        assert!(!out[0].contains("ent") && !out[0].contains("idx"), "{}", out[0]);
        assert!(out[1].contains("extern char gTable[];") && out[1].contains("((TableRecord *)gTable)[gIndex].m8"), "{}", out[1]);
    }

    #[test]
    fn a_global_index_needs_the_target_to_read_it_again() {
        // no evidence, no reload after the call, or a reload the source's own read explains
        assert!(run(HELD, "").is_empty());
        assert!(run(HELD, "lw $v1, %lo(gIndex)($s1)\njal ask\nnop\nlbu $v1, 0x37($a0)\njal conv\nnop\njal done\nnop\n").is_empty());
        assert!(run(&HELD.replace("    done(r);", "    gOut = gIndex;\n    done(r);"), RELOADS).is_empty());
        // assigned, or possibly written through a pointer, on the way
        assert!(run(&HELD.replace("gFlags |= 2;", "gIndex = 2;"), RELOADS).is_empty());
        assert!(run(&HELD.replace("gFlags |= 2;", "*where = 2;"), RELOADS).is_empty());
        // another call in the statement of the use
        assert!(run(&HELD.replace("!= 0)", "!= other())"), RELOADS).is_empty());
        // a use that isn't understood
        assert!(run(&HELD.replace("done(r);", "keep = ent;"), RELOADS).is_empty());
        assert!(run(&HELD.replace("done(r);", "ent += 0x38;"), RELOADS).is_empty());
        // a member past the record, and one across another
        assert!(run(&HELD.replace("0x37", "0x38"), RELOADS).is_empty());
        assert!(run(&HELD.replace("*(u16 *)(ent + 8)", "*(u16 *)(ent + 6)"), RELOADS).is_empty());
    }

    const LOOPS: &str = "typedef struct { u8 b[4]; } Order;\nextern Order gStart;\nextern char gRows[];\nextern s8 gScore[];\n\nvoid f(void) {\n    Order order = gStart;\n    s32 i;\n    s32 n; char *row; u8 *b;\n\n    if (gPhase == 4) {\n        for (i = 0; i <= gCount; i++) {\n            b = &order.b[i];\n            row = (i + 1) * 0x24 + gRows;\n            print(*(s32 *)(row + 0x0), *b + 1, gScore[*b]);\n            print(*(s32 *)(row + 0x4), *b + 1, gScore[*b]);\n        }\n    } else {\n        for (i = 0; i <= gCount; i++) {\n            b = &order.b[i];\n            row = (i + 1) * 0x24 + gRows;\n            n = *b;\n            print(*(s32 *)(row + 0x4), *b + 1, n);\n        }\n    }\n}\n";

    #[test]
    fn a_local_index_crosses_calls_and_each_loop_has_its_own_pointers() {
        let out = run(LOOPS, "");
        assert!(out[0].contains("extern TableRecord gRows[];"), "{}", out[0]);
        assert!(out[0].contains("            print(gRows[i + 1].m0, order.b[i] + 1, gScore[order.b[i]]);\n            print(gRows[i + 1].m4, order.b[i] + 1, gScore[order.b[i]]);\n"), "{}", out[0]);
        assert!(out[0].contains("            n = order.b[i];\n            print(gRows[i + 1].m4, order.b[i] + 1, n);\n"), "{}", out[0]);
        assert!(!out[0].contains("row") && !out[0].contains("*b"), "{}", out[0]);
        assert_eq!(out.len(), 4, "both, both in casts, the rows, the bytes: {out:#?}");
    }

    #[test]
    fn a_local_index_that_changes_or_escapes_makes_no_child() {
        for (from, to) in [
            ("            n = *b;\n", "            i++;\n            n = *b;\n"),
            ("            n = *b;\n", "            n = *b;\n            touch(&i);\n"),
            ("            n = *b;\n", "            while (n) {\n                n = *b + *(s32 *)row;\n                i += 2;\n            }\n"),
            ("            n = *b;\n", "            n = *b;\nagain:\n"),
        ] {
            let src = LOOPS.replace(from, to);
            assert_ne!(src, LOOPS);
            assert!(run(&src, "").is_empty(), "{to}: {:#?}", run(&src, ""));
        }
        // `*b` through another width isn't the array's element
        let out = run(&LOOPS.replace("u8 *b;", "s8 *b;"), "");
        assert!(!out.is_empty() && out.iter().all(|c| c.contains("b = &order.b[i];")), "{out:#?}");
    }

    // four spellings of one table: a sum, a staged product, a staged member address and a second symbol in the record
    const SUMS: &str = "extern char D_80100020[];\nextern s32 gSaves;\nextern s32 gIndex;\n\nvoid f(void) {\n    char *__repair_addr;\n    s32 t;\n    void *p;\n\n    copy(gText, ((gIndex * 0x38) + (u8 *)&D_80100020));\n    t = gIndex * 0x38;\n    if (M2C_FIELD((D_80100020 + t), u8 *, 0x16) != 0) {\n        save();\n        gIndex = 0;\n    } else {\n        say(t + (u8 *)&D_80100020);\n    }\n    if (M2C_FIELD((__repair_addr = (char *)(((gIndex * 0x38) + (u8 *)&gSaves))), u8 *, 0x36) == 5) {\n        p = &gSaves + 0x20;\n        say((gIndex * 0x38) + p);\n        copy(gText, (gIndex * 0x38) + p);\n    }\n}\n";
    const PLACES: &str = "/* 10 80200000 3C028010 */  lui        $v0, %hi(gSaves)\n/* 14 80200004 24500000 */  addiu      $s0, $v0, %lo(gSaves)\n/* 18 80200008 26100020 */  addiu      $s0, $s0, 0x20\n";

    #[test]
    fn every_spelling_of_one_table_becomes_its_member() {
        let out = run(SUMS, PLACES);
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[0].contains("typedef struct {\n    u8 pad0[0x20];\n    u8 m20[0x16];\n    u8 m36;\n    u8 pad37[0x1];\n} TableRecord;\nextern TableRecord gSaves[];\n"), "{}", out[0]);
        assert!(out[0].contains("{\n\n    copy(gText, gSaves[gIndex].m20);\n    if (gSaves[gIndex].m36 != 0) {"), "{}", out[0]);
        assert!(out[0].contains("        say(gSaves[gIndex].m20);\n    }\n    if (gSaves[gIndex].m36 == 5) {\n        say(gSaves[gIndex].m20);\n        copy(gText, gSaves[gIndex].m20);\n"), "{}", out[0]);
        assert!(out[1].contains("((TableRecord *)&gSaves)[gIndex].m36"), "{}", out[1]);
    }

    #[test]
    fn a_scaled_constant_is_read_as_bytes_only_when_the_target_adds_those() {
        // C reads `&gSaves + 0x20` as 0x80 bytes, past the 0x38-byte record
        let without = PLACES.lines().take(2).collect::<Vec<_>>().join("\n");
        assert!(run(SUMS, &without).iter().all(|c| c.contains("p = &gSaves + 0x20;")));
        // two symbols are one table only when their addresses say so
        assert!(run(SUMS, "").iter().all(|c| !c.contains("gSaves[gIndex]")));
    }
}
