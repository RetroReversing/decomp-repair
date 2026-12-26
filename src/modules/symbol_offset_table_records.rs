//! symbol_offset_table_records: the fields of one record table, each declared as a symbol of its own and read at one
//! `i * STRIDE` byte offset (`D_8013EE00[off]`, `*(s32 *)(D_8013EE08 + off)`, `g(off + D_8013EE0C)`), written back as
//! `D_8013EE00[i].field`.
//!
//! The case (KMC GCC 2.7.2, `-O2`, a 425-instruction N64 slot updater): m2c declares one `extern char D_X[];` per field
//! of a 0x3C-byte record, the first one as a scalar, and one of them under the name somebody gave it. With one symbol the
//! compiler forms one offset per extended block, as the target does. `indexed_symbol_records` reads only dereferences
//! through address-named symbols; this also takes subscripts of byte symbols, bare addresses passed on, the scalar first
//! field, and one renamed symbol, placed at the only address the target reads in the record that the C does not name.
//! An offset added to a symbol's address (`off + (u8 *)&D_X`, `off + ((T *)((s8 *)&D_X + 0x24))`) is the row's address,
//! or that of the array 0x24 into it.
//! Field widths come from the target's loads and stores. At most one child.
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, re_m};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_offset_table_records",
    families: &["symbol_offset_table_records"],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "symbol_offset_table_records";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|[0-9]+)";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn address(symbol: &str) -> Option<i64> {
    let h = symbol.strip_prefix("D_")?;
    if h.len() != 8 {
        return None;
    }
    i64::from_str_radix(h, 16).ok()
}

/// Every match of `pattern` as (start, end, groups).
fn matches(pattern: &str, text: &[char], lines: bool) -> Vec<(usize, usize, Vec<String>)> {
    let r = if lines { re_m(pattern) } else { re(pattern) };
    r.find_all(text)
        .iter()
        .map(|m| {
            let groups = (0..m.len() / 2)
                .map(|k| match (m[2 * k], m[2 * k + 1]) {
                    (Some(a), Some(b)) => st(&text[a..b]),
                    _ => String::new(),
                })
                .collect();
            (m[0].unwrap(), m[1].unwrap(), groups)
        })
        .collect()
}

/// `text` without its casts to byte pointers, `&`s and the parentheses around the whole of it.
fn bare(text: &str) -> String {
    let mut t = text.trim().to_string();
    loop {
        let before = t.clone();
        let c = cs(&t);
        if let Some((_, end, _)) = matches(r"^\(\s*(?:char|s8|u8)\s*\*\s*\)", &c, false).first() {
            t = st(&c[*end..]).trim().to_string();
        }
        if let Some(rest) = t.strip_prefix('&') {
            t = rest.trim().to_string();
        }
        let c = cs(&t);
        if c.first() == Some(&'(') && close(&c, 0, '(', ')') == Some(c.len()) {
            t = st(&c[1..c.len() - 1]).trim().to_string();
        }
        if t == before {
            return t;
        }
    }
}

/// The terms of a top-level sum.
fn terms(text: &str) -> Vec<String> {
    let (mut out, mut depth, mut now) = (vec![], 0i32, String::new());
    for ch in text.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' if depth == 0 => {
                out.push(std::mem::take(&mut now));
                continue;
            }
            _ => {}
        }
        now.push(ch);
    }
    out.push(now);
    out.iter().flat_map(|p| { let b = bare(p); if b != p.trim() && b.contains('+') { terms(&b) } else { vec![b] } }).collect()
}

struct Offsets {
    /// offset variable -> (the index it scales, the stride)
    vars: BTreeMap<String, (String, i64)>,
}

impl Offsets {
    fn read(&self, term: &str) -> Option<(String, i64)> {
        if let Some(v) = self.vars.get(term) {
            return Some(v.clone());
        }
        let c = cs(term);
        let m = matches(&format!(r"^(\w+|\([^()]*\))\s*\*\s*({NUM})$"), &c, false);
        let (_, _, g) = m.first()?;
        Some((bare(&g[1]), number(&g[2])?))
    }
}

#[derive(Clone)]
struct Access {
    start: usize,
    end: usize,
    symbol: String,
    constant: i64,
    index: Option<(String, i64)>,
    /// the type read or written; None where the address itself is used
    kind: Option<String>,
}

/// `inner` as `symbol + offset + constant`.
fn sum(inner: &str, symbols: &BTreeMap<String, (String, bool)>, offsets: &Offsets) -> Option<(String, (String, i64), i64)> {
    let (mut symbol, mut index, mut constant) = (None, None, 0i64);
    for t in terms(inner) {
        if symbols.contains_key(&t) && symbol.is_none() {
            symbol = Some(t);
        } else if let Some(n) = number(&t) {
            constant += n;
        } else if index.is_none() {
            index = Some(offsets.read(&t)?);
        } else {
            return None;
        }
    }
    Some((symbol?, index?, constant))
}

/// Byte arithmetic only: a byte symbol, one behind a byte pointer cast, or `&symbol` behind one.
fn bytes(inner: &str, symbol: &str, symbols: &BTreeMap<String, (String, bool)>) -> bool {
    matches!(symbols[symbol].0.as_str(), "char" | "u8" | "s8")
        || matches(&format!(r"\(\s*(?:char|s8|u8)\s*\*\s*\)\s*&?\s*{symbol}\b"), &cs(inner), false).len() == 1
}

fn accesses(body: &[char], symbols: &BTreeMap<String, (String, bool)>, offsets: &Offsets) -> Vec<Access> {
    let mut out: Vec<Access> = vec![];
    let free = |out: &[Access], a: usize, b: usize| out.iter().all(|x| b <= x.start || a >= x.end);
    // *(T *)(sum), and *((T *)(sum))
    for (start, at, g) in matches(r"\*\s*(\()?\s*\(\s*(\w+)\s*(\*(?:\s*\*)*)\s*\)\s*(?=\()", body, false) {
        let Some(stop) = close(body, at, '(', ')') else { continue };
        let inner = st(&body[at + 1..stop - 1]);
        let mut end = stop;
        if g[1] == "(" {
            while end < body.len() && body[end].is_whitespace() {
                end += 1;
            }
            if body.get(end) != Some(&')') {
                continue;
            }
            end += 1;
        }
        let Some((symbol, index, constant)) = sum(&inner, symbols, offsets) else { continue };
        if !bytes(&inner, &symbol, symbols) {
            continue;
        }
        let stars = g[3].matches('*').count();
        let kind = if stars == 1 { g[2].clone() } else { format!("{} {}", g[2], "*".repeat(stars - 1)) };
        out.push(Access { start, end, symbol, constant, index: Some(index), kind: Some(kind) });
    }
    let names: Vec<&str> = symbols.keys().map(|s| s.as_str()).collect();
    let alt = names.join("|");
    // symbol[offset + constant]
    for (start, at, g) in matches(&format!(r"\b({alt})\s*(?=\[)"), body, false) {
        let Some(stop) = close(body, at, '[', ']') else { continue };
        let symbol = g[1].clone();
        let (kind, array) = symbols[&symbol].clone();
        if !array || !matches!(kind.as_str(), "char" | "u8" | "s8") || !free(&out, start, stop) {
            continue;
        }
        let Some((_, index, constant)) = sum(&format!("{symbol} + {}", st(&body[at + 1..stop - 1])), symbols, offsets) else { continue };
        out.push(Access { start, end: stop, symbol, constant, index: Some(index), kind: Some(kind) });
    }
    // symbol + offset, offset + symbol
    let mut offset = format!(r"(?:\w+\s*\*\s*{NUM}|\(\w+\s*\*\s*{NUM}\)");
    for v in offsets.vars.keys() {
        offset.push_str(&format!("|{v}"));
    }
    offset.push(')');
    let tail = format!(r"(?:\s*\+\s*{NUM})?");
    for p in [format!(r"(?<![\w.])(?:{alt})\s*\+\s*{offset}\b{tail}"), format!(r"(?<![\w.]){offset}\s*\+\s*(?:{alt})\b{tail}")] {
        for (start, end, g) in matches(&p, body, false) {
            if !free(&out, start, end) {
                continue;
            }
            let Some((symbol, index, constant)) = sum(&g[0], symbols, offsets) else { continue };
            if !bytes(&g[0], &symbol, symbols) {
                continue;
            }
            out.push(Access { start, end, symbol, constant, index: Some(index), kind: None });
        }
    }
    // offset + (u8 *)&symbol, offset + ((T *)((s8 *)&symbol + constant)): m2c's address of a row or of an array in it
    for (start, at, g) in matches(&format!(r"(?<![\w.]){offset}\s*\+\s*(?=\()"), body, false) {
        let Some(end) = operand(body, at) else { continue };
        if !free(&out, start, end) {
            continue;
        }
        // (the offset counts bytes, so whatever pointer type the operand is cast to scales nothing)
        let inner = st(&super::csource::sub(&re(r"\(\s*\w+(?:\s*\*)+\s*\)(?=\s*\()"), &body[at..end], &[]));
        let Some((symbol, index, constant)) = sum(&format!("{}{inner}", g[0]), symbols, offsets) else { continue };
        if !bytes(&inner, &symbol, symbols) {
            continue;
        }
        out.push(Access { start, end, symbol, constant, index: Some(index), kind: None });
    }
    out
}

/// The end of the operand at `at`: its casts, then a parenthesis, or a name with its `&`. None when it goes on.
fn operand(body: &[char], at: usize) -> Option<usize> {
    let mut end = at;
    loop {
        let (_, casted, _) = matches(r"^\s*\(\s*\w+(?:\s*\*)+\s*\)\s*", &body[end..], false).into_iter().next().unwrap_or((0, 0, vec![]));
        if casted == 0 {
            break;
        }
        end += casted;
    }
    end = if body.get(end) == Some(&'(') {
        close(body, end, '(', ')')?
    } else {
        end + matches(r"^&?\s*\w+", &body[end..], false).first()?.1
    };
    let next = body[end..].iter().find(|c| !c.is_whitespace())?;
    matches!(next, ';' | ',' | ')').then_some(end)
}

fn target_ops(asm: &[char]) -> BTreeMap<i64, BTreeSet<String>> {
    let mut out: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
    for (_, _, g) in matches(&format!(r"\b(lb|lbu|lh|lhu|lw|sb|sh|sw|lwc1|swc1|addiu)\s+[^\n]*?%lo\(\s*(D_[0-9A-Fa-f]{{8}})\s*(?:\+\s*({NUM}))?\s*\)"), asm, false) {
        let Some(a) = address(&g[2]) else { continue };
        out.entry(a + number(&g[3]).unwrap_or(0)).or_default().insert(g[1].clone());
    }
    out
}

/// Whether the target stores to `address` only through an index register (`addu $at, $at, $s1` before every store).
fn stores_indexed(asm: &[char], address: i64) -> bool {
    let text = st(asm);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let symbol = format!("%lo(D_{address:08X})");
    let mut seen = false;
    for (i, l) in lines.iter().enumerate() {
        let c = cs(l);
        if !l.contains(&symbol) || matches(r"\b(sb|sh|sw|swc1)\s", &c, false).is_empty() {
            continue;
        }
        if i == 0 || matches(r"\baddu\s+\$at,\s*\$at,", &cs(lines[i - 1]), false).is_empty() {
            return false;
        }
        seen = true;
    }
    seen
}

fn width(kind: &str) -> i64 {
    match kind {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" => 2,
        _ => 4,
    }
}

/// The member type at an address: what the target's loads and stores say, else what the C reads there.
fn member_type(ops: Option<&BTreeSet<String>>, casts: &[String]) -> Option<String> {
    let has = |op: &str| ops.is_some_and(|o| o.contains(op));
    let pointer = casts.iter().find(|c| c.contains('*'));
    let seen = if has("lwc1") || has("swc1") {
        Some("f32")
    } else if has("lbu") {
        Some("u8")
    } else if has("lb") {
        Some("s8")
    } else if has("lhu") {
        Some("u16")
    } else if has("lh") {
        Some("s16")
    } else if has("sb") {
        Some(if casts.iter().any(|c| c == "s8") { "s8" } else { "u8" })
    } else if has("sh") {
        Some("s16")
    } else if has("lw") || has("sw") {
        Some(if casts.iter().any(|c| c == "f32") { "f32" } else { "s32" })
    } else {
        None
    };
    match (seen, pointer) {
        (Some("s32") | None, Some(p)) => Some(p.clone()),
        (Some(s), _) => Some(s.to_string()),
        (None, None) => casts.first().cloned(),
    }
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    rewrite(source, name, asm).map(|t| vec![(cs(FAMILY), cs(&t))]).unwrap_or_default()
}

fn rewrite(source: &[char], name: &[char], asm: &[char]) -> Option<String> {
    let (from, to) = find(source, name)?;
    let body = blank(&source[from..to]);
    let head = st(&source[..from]);
    let tail = st(&source[to..]);
    let mut symbols: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for (_, _, g) in matches(r"^extern[ \t]+(\w+)[ \t]+(\w+)[ \t]*(\[\])?[ \t]*;", &source[..from], true) {
        symbols.insert(g[2].clone(), (g[1].clone(), !g[3].is_empty()));
    }
    if symbols.len() < 3 {
        return None;
    }
    // variables that only ever hold `index * stride`
    let mut offsets = Offsets { vars: BTreeMap::new() };
    for (_, _, g) in matches(&format!(r"^[ \t]*(\w+)[ \t]*=[ \t]*(\w+|\([^()\n]*\))[ \t]*\*[ \t]*({NUM});"), &body, true) {
        let value = (bare(&g[2]), number(&g[3])?);
        let writes = matches(&format!(r"\b{}[ \t]*(?:[-+*/|&^]|<<|>>)?=(?!=)|\b{}[ \t]*(?:\+\+|--)|&[ \t]*{}\b", g[1], g[1], g[1]), &body, false).len();
        let same = matches(&format!(r"\b{}[ \t]*=[ \t]*{}[ \t]*\*[ \t]*{};", g[1], super::escape(&cs(&g[2])).iter().collect::<String>(), g[3]), &body, false).len();
        if writes == same {
            offsets.vars.insert(g[1].clone(), value);
        }
    }
    let mut found = accesses(&body, &symbols, &offsets);
    // m2c's M2C_UNK is a name for s32: read through a cast instead of as the member, GCC takes it for no part of a record
    let aliases: BTreeMap<String, String> = matches(r"^[ \t]*typedef[ \t]+([sfu](?:8|16|32))[ \t]+(\w+)[ \t]*;", &source[..from], true)
        .into_iter()
        .map(|(_, _, g)| (g[2].clone(), g[1].clone()))
        .collect();
    for a in found.iter_mut() {
        if let Some(plain) = a.kind.as_ref().and_then(|k| aliases.get(k)) {
            a.kind = Some(plain.clone());
        }
    }
    // the stride most accesses use
    let mut strides: BTreeMap<i64, usize> = BTreeMap::new();
    for a in &found {
        *strides.entry(a.index.as_ref()?.1).or_default() += 1;
    }
    let stride = *strides.iter().max_by_key(|x| x.1)?.0;
    found.retain(|a| a.index.as_ref().is_some_and(|i| i.1 == stride));
    let members: BTreeSet<String> = found.iter().map(|a| a.symbol.clone()).collect();
    if members.len() < 3 || stride < 4 || stride > 0x1000 {
        return None;
    }
    // a carried offset is only `index * stride` while the index keeps its value
    for index in offsets.vars.values().map(|i| i.0.clone()).collect::<BTreeSet<_>>() {
        if index.chars().all(|c| c.is_alphanumeric() || c == '_')
            && matches(&format!(r"\b{index}[ \t]*(?:[-+*/|&^]|<<|>>)?=(?!=)|\b{index}[ \t]*(?:\+\+|--)"), &body, false).len() > 1
        {
            return None;
        }
    }
    let ops = target_ops(asm);
    let mut at: BTreeMap<String, i64> = members.iter().filter_map(|s| Some((s.clone(), address(s)?))).collect();
    let base = *at.values().min()?;
    // a member under a name somebody gave it: the target still says `D_X`, so it takes the address in the record that
    // the C does not name and whose loads and stores have its width, when only one way of doing that fits
    let renamed: Vec<String> = members.iter().filter(|s| !at.contains_key(*s)).cloned().collect();
    if !renamed.is_empty() {
        if renamed.len() > 3 {
            return None;
        }
        let top = *at.values().max()?;
        let taken: BTreeSet<i64> = at.values().copied().collect();
        let free: Vec<i64> = ops.keys().copied().filter(|a| *a > top - stride && *a < base + stride && !taken.contains(a)).collect();
        let fits = |symbol: &String, a: i64| {
            let kinds = found.iter().filter(|x| &x.symbol == symbol && x.constant == 0).filter_map(|x| x.kind.clone());
            // the declared type of a scalar is what its plain uses read
            let declared = (!symbols[symbol].1).then(|| symbols[symbol].0.clone());
            let widths: BTreeSet<i64> = declared.map_or_else(|| kinds.map(|k| width(&k)).collect(), |d| BTreeSet::from([width(&d)]));
            let target: BTreeSet<i64> = ops[&a].iter().filter(|o| *o != "addiu").map(|o| match o.as_str() {
                "lb" | "lbu" | "sb" => 1,
                "lh" | "lhu" | "sh" => 2,
                _ => 4,
            }).collect();
            widths.is_empty() || target.is_empty() || !widths.is_disjoint(&target)
        };
        let mut ways: Vec<Vec<i64>> = vec![vec![]];
        for symbol in &renamed {
            ways = ways.iter().flat_map(|w| free.iter().filter(|a| !w.contains(a) && fits(symbol, **a)).map(|a| {
                let mut next = w.clone();
                next.push(*a);
                next
            })).collect();
        }
        if ways.len() != 1 {
            return None;
        }
        at.extend(renamed.iter().cloned().zip(ways[0].iter().copied()));
    }
    let base = *at.values().min()?;
    if at.values().any(|a| *a - base >= stride) {
        return None;
    }
    // every other use of a member must be its scalar value or address; anything else is left unexplained
    let alt = members.iter().cloned().collect::<Vec<_>>().join("|");
    for (start, end, g) in matches(&format!(r"(&[ \t]*)?(?<![\w.])({alt})\b([ \t]*\[)?"), &body, false) {
        if found.iter().any(|a| start >= a.start && end <= a.end) {
            continue;
        }
        let (kind, array) = symbols[&g[2]].clone();
        if array || !g[3].is_empty() {
            return None;
        }
        let kind = if g[1].is_empty() { Some(kind) } else { None };
        found.push(Access { start, end, symbol: g[2].clone(), constant: 0, index: None, kind });
    }
    let mut casts: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for a in &found {
        let offset = at[&a.symbol] + a.constant - base;
        if offset < 0 || offset >= stride {
            return None;
        }
        let list = casts.entry(offset).or_default();
        if let Some(k) = &a.kind {
            list.push(k.clone());
        }
    }
    let offs: Vec<i64> = casts.keys().copied().collect();
    // the table keeps the name of the symbol at its start, so that it links where that one did
    let rows = at.iter().find(|(_, a)| **a == base).map_or_else(|| format!("D_{base:08X}"), |(s, _)| s.clone());
    let row = format!("OffsetRow_{base:08X}");
    let (mut lines, mut types, mut cursor): (Vec<String>, BTreeMap<i64, (String, bool)>, i64) = (vec![], BTreeMap::new(), 0);
    for (i, &o) in offs.iter().enumerate() {
        if o < cursor {
            return None;
        }
        if o > cursor {
            lines.push(format!("    char pad{cursor:X}[0x{:X}];", o - cursor));
        }
        let next = offs.get(i + 1).copied().unwrap_or(stride);
        match member_type(ops.get(&(base + o)), &casts[&o]) {
            Some(kind) => {
                let w = width(if kind.contains('*') { "s32" } else { &kind });
                if o % w != 0 || o + w > next {
                    return None;
                }
                lines.push(format!("    {kind} f{o:X};"));
                types.insert(o, (kind, false));
                cursor = o + w;
            }
            None => {
                lines.push(format!("    char f{o:X}[0x{:X}];", next - o));
                types.insert(o, ("char".to_string(), true));
                cursor = next;
            }
        }
    }
    if cursor < stride {
        lines.push(format!("    char pad{cursor:X}[0x{:X}];", stride - cursor));
    }
    // m2c loses the index of the first field: it reads a scalar. Where the target indexes every store to it, the
    // stores take the index of the access that follows them
    let first: Vec<usize> = found
        .iter()
        .enumerate()
        .filter(|(_, a)| a.index.is_none() && a.kind.is_some() && at[&a.symbol] == base && stores_indexed(asm, base))
        .filter(|(_, a)| !matches(r"^\s*=(?!=)", &body[a.end..], false).is_empty())
        .map(|(i, _)| i)
        .collect();
    for i in first {
        let after = found[i].end;
        found[i].index = found.iter().filter(|a| a.start >= after && a.index.is_some()).min_by_key(|a| a.start).and_then(|a| a.index.clone());
    }
    let original = &source[from..to];
    let mut out: Text = original.to_vec();
    found.sort_by_key(|a| a.start);
    for a in found.iter().rev() {
        let offset = at[&a.symbol] + a.constant - base;
        let index = a.index.as_ref().map_or("0".to_string(), |i| i.0.clone());
        let member = format!("{rows}[{index}].f{offset:X}");
        let (kind, array) = &types[&offset];
        // `*(s32 *)(SCALAR + off)` on a byte scalar is m2c adding the scalar's value: the target reads the byte
        let misread = !symbols[&a.symbol].1
            && width(kind) == 1
            && !ops.get(&(base + offset)).is_some_and(|o| o.contains("lw") || o.contains("sw"));
        let new = match &a.kind {
            Some(_) if misread && !array => member,
            Some(k) if (k == kind || k == "char" && width(kind) == 1) && !array => member,
            Some(k) => format!("(*({} *)&{member})", k),
            None if *array => member,
            None => format!("&{member}"),
        };
        out.splice(a.start..a.end, cs(&new));
    }
    let mut out = st(&out);
    // the offsets nothing reads any more
    for v in offsets.vars.keys() {
        let text = cs(&out);
        let uses = matches(&format!(r"\b{v}\b"), &text, false).len();
        let writes = matches(&format!(r"^[ \t]*{v}[ \t]*=[^=;\n]*;[ \t]*\n"), &text, true).len();
        let declared = matches(&format!(r"^[ \t]*\w+[ \t]+{v}[ \t]*;[ \t]*\n"), &text, true).len();
        if uses == writes + declared {
            let line = re_m(&format!(r"^[ \t]*(?:\w+[ \t]+{v}[ \t]*;|{v}[ \t]*=[^=;\n]*;)[ \t]*\n"));
            out = st(&super::csource::sub(&line, &text, &[]));
        }
    }
    let struct_text = format!("typedef struct {{\n{}\n}} {row};\nextern {row} {rows}[];\n", lines.join("\n"));
    let mut head = head;
    for s in &members {
        let pattern = re_m(&format!(r"^extern[ \t]+\w+[ \t]+{s}[ \t]*(?:\[\])?[ \t]*;[^\n]*\n"));
        let text = cs(&head);
        let m = pattern.find_all(&text).first().map(|m| (m[0].unwrap(), m[1].unwrap()))?;
        let rest = format!("{}{}", st(&text[..m.0]), st(&text[m.1..]));
        if *s != rows && !matches(&format!(r"\b{s}\b"), &cs(&format!("{rest}{tail}")), false).is_empty() {
            return None;
        }
        head = rest;
    }
    // the record goes above the function, after every type it may use
    if !head.is_empty() && !head.ends_with('\n') {
        head.push('\n');
    }
    head.push_str(&struct_text);
    head.push('\n');
    Some(format!("{head}{out}{tail}"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_offset_table_records.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "lbu $v0, %lo(D_80010000)($v0)\nlbu $v0, %lo(D_80010001)($at)\nlw $v0, %lo(D_80010004)($at)\nlwc1 $f0, %lo(D_80010008)($at)\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(ASM)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn byte_symbols_at_one_offset_become_a_record_table() {
        let src = "extern u8 D_80010000;\nextern char D_80010001[];\nextern char gThing[];\nextern char D_80010008[];\nextern char D_8001000C[];\n\nvoid f(s16 arg0) {\n    s32 off;\n\n    off = arg0 * 0x14;\n    if (D_80010001[off] == 0 && *(s32 *)(D_80010000 + off) != 0) {\n        D_80010000 = 1;\n        g(off + D_8001000C);\n        *(f32 *)(D_80010008 + off) = 1.0f;\n        *(s32 *)(gThing + off) = 0;\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1);
        assert!(k[0].contains("    u8 f0;\n    u8 f1;\n    char pad2[0x2];\n    s32 f4;\n    f32 f8;\n    char fC[0x8];\n} OffsetRow_80010000;"), "{}", k[0]);
        assert!(k[0].contains("if (D_80010000[arg0].f1 == 0 && D_80010000[arg0].f0 != 0)"), "{}", k[0]);
        assert!(k[0].contains("D_80010000[0].f0 = 1;\n        g(D_80010000[arg0].fC);\n        D_80010000[arg0].f8 = 1.0f;\n        D_80010000[arg0].f4 = 0;"), "{}", k[0]);
        assert!(!k[0].contains("off"), "{}", k[0]);
    }

    #[test]
    fn the_first_field_read_as_a_scalar_takes_the_index() {
        let asm = "lbu $v0, %lo(D_80010000)($v0)\nlui $at, %hi(D_80010000)\naddu $at, $at, $s1\nsb $zero, %lo(D_80010000)($at)\nlbu $v0, %lo(D_80010001)($at)\nlbu $v0, %lo(D_80010002)($at)\n";
        let src = "extern u8 D_80010000;\nextern char D_80010001[];\nextern char D_80010002[];\nvoid f(s32 i) {\n    if (*(s32 *)(D_80010000 + (i * 8)) != 0) {\n        D_80010000 = 0;\n        D_80010001[i * 8] = D_80010002[i * 8];\n    }\n    g(D_80010000);\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        let c = st(&out[0].1);
        assert!(c.contains("if (D_80010000[i].f0 != 0)") && c.contains("D_80010000[i].f0 = 0;") && c.contains("g(D_80010000[0].f0);"), "{c}");
    }

    #[test]
    fn renamed_members_take_the_address_their_width_fits() {
        let src = "extern u8 gState;\nextern char D_80010001[];\nextern char gPointers[];\nextern char D_80010008[];\nvoid f(s32 i) {\n    D_80010001[i * 0x10] = gState;\n    *(s32 *)(gPointers + (i * 0x10)) = 0;\n    gState = D_80010008[i * 0x10] + *(u8 *)(gState + (i * 0x10));\n}\n";
        let asm = "lbu $v0, %lo(D_80010000)($v0)\nsw $zero, %lo(D_80010004)($at)\nsb $v0, %lo(D_80010001)($at)\nlbu $v0, %lo(D_80010008)($at)\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        let c = st(&out[0].1);
        assert!(c.contains("extern OffsetRow_80010000 gState[];") && c.contains("gState[i].f4 = 0;") && c.contains("gState[0].f0"), "{c}");
    }

    #[test]
    fn a_stride_local_added_to_a_symbols_address_is_the_row() {
        let src = "extern s32 D_80010000;\nextern s32 D_80010004;\nextern s32 D_80010008;\nvoid f(s32 i, s32 v) {\n    s32 off;\n    void *row;\n    void *items;\n\n    off = i * 0x40;\n    row = off + (u8 *)&D_80010000;\n    *((s32 *)((s8 *)&D_80010000 + off)) = v;\n    *((s32 *)((s8 *)&D_80010004 + off)) = v;\n    *((s32 *)((s8 *)&D_80010008 + off)) = v;\n    items = off + ((s32 *)((s8 *)&D_80010000 + 0x24));\n    g(row, items);\n}\n";
        let asm = "sw $a1, %lo(D_80010000)($at)\nsw $a1, %lo(D_80010004)($at)\nsw $a1, %lo(D_80010008)($at)\naddiu $v0, $v0, %lo(D_80010000 + 0x24)\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        let c = st(&out[0].1);
        assert!(c.contains("row = &D_80010000[i].f0;") && c.contains("items = D_80010000[i].f24;") && c.contains("D_80010000[i].f8 = v;"), "{c}");
        assert!(!c.contains("off"), "{c}");
        // a name for the member's type is that type, no cast
        let unknown = format!("typedef s32 M2C_UNK;\n{}", src.replace("*((s32 *)((s8 *)&D_80010008", "*((M2C_UNK *)((s8 *)&D_80010008"));
        assert!(st(&variants(&cs(&unknown), &cs("f"), &cs(asm))[0].1).contains("D_80010000[i].f8 = v;"));
        // an operand that goes on is not the row's address
        let more = src.replace("(u8 *)&D_80010000;", "(u8 *)&D_80010000 + v;");
        assert!(variants(&cs(&more), &cs("f"), &cs(asm)).iter().all(|(_, t)| !st(t).contains("row = &D_80010000[i]")));
    }

    #[test]
    fn two_symbols_or_a_changing_offset_are_left_alone() {
        assert!(kids("extern char D_80010000[];\nextern char D_80010001[];\nextern s32 D_80010020;\nvoid f(s32 i) {\n    g(D_80010000[i * 8], D_80010001[i * 8]);\n}\n").is_empty());
        assert!(kids("extern char D_80010000[];\nextern char D_80010001[];\nextern char D_80010002[];\nvoid f(s32 i) {\n    s32 off;\n    off = i * 8;\n    i = 1;\n    i = 2;\n    g(D_80010000[off], D_80010001[off], D_80010002[off]);\n}\n").is_empty());
    }
}
