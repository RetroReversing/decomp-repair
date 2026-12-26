//! Rust-only repair: per-field symbols read at `i * S + j * E` byte offsets, as an array of records with an inner array.
//!
//! ```text
//! t = i * 0x14C;
//! *(&D_8026925C + t)                                      D_8026925C[i].m0
//! *(&D_80269264 + ((j * 0xC) + t))                  ->    D_8026925C[i].items[j].m0
//! *(&D_80269268 + (((i * 0x53) + (j * 3)) * 4))           D_8026925C[i].items[j].m4
//! ```
//!
//! Without a loop, m2c names each field by the address of its first element and writes the scaled indices out. The outer
//! scale is the record's size, the inner one its inner element's, and the distances between the symbols are the members.
//! The base symbol is declared again as the array: the record type through a cast of its address makes GCC form the
//! address on its own, and is much worse than the untouched draft.
//!
//! One index alone over adjacent words that fill the scale (`*(&D_A + t)`, `*(&D_A4 + t)`, `t = i * 8`) is `D_A[i][k]`.
//!
//! Faithfulness: every offset must be linear in one outer index and at most one inner index, with the same two scales
//! everywhere; the symbols must lie within one record (by `D_<address>`, or by the listing's instruction words); no two fields may overlap; every use of the base symbol
//! in the function must be one of these reads. The width of `*(&D + x)` is the target's own load or store of `%lo(D)`.
//!
//! Cases: an N64 line-sound starter and a voice-group pan (KMC GCC 2.7.2 -O2 -g).
//!
//! Rule capability considered: a rule cannot reduce a scaled sum to its coefficients, nor lay a record out from the
//! addresses of several symbols.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_offsets_nested_records",
    families: &["symbol_offsets_nested_records"],
    needs: &["source", "name", "asm"],
    order: 67,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "symbol_offsets_nested_records";

type Text = Vec<char>;
/// A linear form: each index's coefficient, the constant under `""`.
type Linear = BTreeMap<String, i64>;
/// The locals that hold a scaled index, with their statement's place.
type Temps = BTreeMap<String, (Linear, (usize, usize))>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn width(ty: &str) -> Option<i64> {
    match ty {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        "f64" => Some(8),
        _ => None,
    }
}

/// `sum := product ('+' product)*; product := atom ('*' atom)*; atom := number | name | '(' sum ')'`.
struct Parser {
    toks: Vec<String>,
    at: usize,
}

impl Parser {
    fn read(t: &str) -> Option<Linear> {
        let c = cs(t);
        let found = finditer(&re(r"\w+|\S"), &c, 0, c.len());
        let mut p = Parser { toks: found.iter().map(|m| text(group(&c, m, 0))).collect(), at: 0 };
        let v = p.sum()?;
        (p.at == p.toks.len()).then_some(v)
    }
    fn next(&self) -> &str {
        self.toks.get(self.at).map_or("", |t| t)
    }
    fn sum(&mut self) -> Option<Linear> {
        let mut out = self.product()?;
        while self.next() == "+" {
            self.at += 1;
            for (k, v) in self.product()? {
                *out.entry(k).or_insert(0) += v;
            }
        }
        Some(out)
    }
    fn product(&mut self) -> Option<Linear> {
        let mut out = self.atom()?;
        while self.next() == "*" {
            self.at += 1;
            let right = self.atom()?;
            let constant = |l: &Linear| l.keys().all(|k| k.is_empty()).then(|| l.get("").copied().unwrap_or(0));
            let (scale, form) = match (constant(&out), constant(&right)) {
                (_, Some(n)) => (n, out),
                (Some(n), _) => (n, right),
                _ => return None,
            };
            out = form.into_iter().map(|(k, v)| (k, v * scale)).collect();
        }
        Some(out)
    }
    fn atom(&mut self) -> Option<Linear> {
        let t = self.next().to_string();
        self.at += 1;
        if t == "(" {
            let v = self.sum()?;
            (self.next() == ")").then_some(())?;
            self.at += 1;
            return Some(v);
        }
        if let Some(n) = number(&t) {
            return Some(BTreeMap::from([(String::new(), n)]));
        }
        re(&format!("^{IDENT}$")).search(&cs(&t), 0)?;
        Some(BTreeMap::from([(t, 1)]))
    }
}

/// How the target loads or stores each symbol's own address.
fn symbol_types(asm: &[char]) -> BTreeMap<String, &'static str> {
    let mut out: BTreeMap<String, &'static str> = BTreeMap::new();
    let mut mixed = BTreeSet::new();
    for m in finditer(&re(r"\b(?P<op>lw|sw|lwc1|swc1|lbu|lb|sb|lhu|lh|sh|ldc1|sdc1)\s+\$\w+\s*,\s*%lo\((?P<s>\w+)\)\("), asm, 0, asm.len()) {
        let ty = match text(group(asm, &m, 1)).as_str() {
            "lw" | "sw" => "s32",
            "lwc1" | "swc1" => "f32",
            "lbu" | "sb" => "u8",
            "lb" => "s8",
            "lhu" | "sh" => "u16",
            "lh" => "s16",
            _ => "f64",
        };
        let symbol = text(group(asm, &m, 2));
        if out.insert(symbol.clone(), ty).is_some_and(|t| t != ty) {
            mixed.insert(symbol);
        }
    }
    out.retain(|s, _| !mixed.contains(s));
    out
}

/// Where each symbol is linked: `D_<address>` says so itself, a named one through the listing's `%hi`/`%lo` words.
fn addresses(asm: &[char]) -> BTreeMap<String, i64> {
    let mut high: BTreeMap<String, i64> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for m in finditer(&re(r"(?m)^[ \t]*/\*[^*\n]*\b(?P<w>[0-9A-Fa-f]{8}) ?\*/[^\n%]*%(?P<k>hi|lo)\((?P<s>\w+)\)"), asm, 0, asm.len()) {
        let Ok(word) = i64::from_str_radix(&text(group(asm, &m, 1)), 16) else { continue };
        let (low, symbol) = (word & 0xFFFF, text(group(asm, &m, 3)));
        if text(group(asm, &m, 2)) == "hi" {
            high.insert(symbol, low << 16);
        } else if let Some(h) = high.get(&symbol) {
            out.insert(symbol, h + if low >= 0x8000 { low - 0x10000 } else { low });
        }
    }
    out
}

struct Read {
    span: (usize, usize),
    symbol: String,
    address: i64,
    ty: String,
    form: Linear,
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    build(source, name, asm).map(|c| vec![(cs(FAMILY), c)]).unwrap_or_default()
}

fn build(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end.min(clean.len()));
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    let types = symbol_types(asm);
    let linked = addresses(asm);
    // `t = i * S;`, set once: read where nothing since could have changed `i`
    let mut temps: Temps = BTreeMap::new();
    for m in all(&format!(r"(?m)^[ \t]*(?P<v>{IDENT}) = (?P<e>[\w \t()*+]+);[ \t]*\n")) {
        let v = text(group(clean, &m, 1));
        if let Some(form) = Parser::read(&text(group(clean, &m, 2))) {
            if all(&format!(r"\b{v} [-+*]?=(?!=)")).len() == 1 && form.keys().any(|k| !k.is_empty()) {
                temps.insert(v, (form, (m[0]?, m[1]?)));
            }
        }
    }
    // a call can change a global index, not a local or parameter whose address is never taken
    let own = |v: &str| {
        let from = (0..part.opening).rev().find(|&i| matches!(clean[i], ';' | '}')).map_or(0, |i| i + 1);
        re(&format!(r"\b\w+ {v}\s*[,)]")).search(slice(clean, from, part.opening), 0).is_some() || all(&format!(r"(?m)^[ \t]*(?:static )?{IDENT} {v};")).iter().any(|m| !text(group(clean, m, 0)).contains("static "))
    };
    let kept = |v: &str| own(v) && all(&format!(r"(?&)\s*{v}\b")).is_empty();
    let same_since = |v: &str, from: usize, to: usize| {
        let between = slice(clean, from, to);
        re(&format!(r"\b{v}\s*(?:[-+*]?=(?!=)|\+\+|--)")).search(between, 0).is_none()
            && (kept(v) || !finditer(&re(&format!(r"\b(?P<f>{IDENT})\s*\(")), between, 0, between.len())
                .iter()
                .any(|m| !matches!(text(group(between, m, 1)).as_str(), "if" | "while" | "for" | "switch" | "M2C_FIELD" | "return")))
    };
    let close = |open: usize| {
        let mut depth = 0;
        (open..end).find(|&i| {
            depth += match clean[i] {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            depth == 0
        })
    };
    let mut reads: Vec<Read> = vec![];
    let mut used: BTreeSet<String> = BTreeSet::new();
    for m in all(&format!(r"\*(?P<cast>\((?P<t>[suf]\d+) \*\))?\((?:\([su]8 \*\) ?)?&(?P<s>{IDENT}) \+ ")) {
        let open = m[0]? + 1 + m[2].map_or(0, |_| m[3].unwrap_or(0) - m[2].unwrap_or(0));
        let stop = close(open)?;
        let symbol = text(group(clean, &m, 3));
        let named = symbol.strip_prefix("D_").filter(|h| h.len() == 8).and_then(|h| i64::from_str_radix(h, 16).ok());
        let Some(address) = named.or_else(|| linked.get(&symbol).copied()) else { continue };
        let Some(raw) = Parser::read(&text(slice(clean, m[1]?, stop))) else { continue };
        let mut form = Linear::new();
        let mut through = vec![];
        for (k, v) in raw {
            match temps.get(&k) {
                Some((t, at)) if at.1 <= m[0]? && t.keys().all(|x| x.is_empty() || same_since(x, at.1, m[0].unwrap_or(0))) => {
                    for (x, c) in t {
                        *form.entry(x.clone()).or_insert(0) += c * v;
                    }
                    through.push(k);
                }
                _ => *form.entry(k).or_insert(0) += v,
            }
        }
        form.retain(|_, v| *v != 0);
        let ty = match m[4] {
            Some(_) => text(group(clean, &m, 2)),
            None if !form.contains_key("") => match types.get(&symbol) {
                Some(t) => t.to_string(),
                None => continue,
            },
            None => continue,
        };
        used.extend(through);
        reads.push(Read { span: (m[0]?, stop + 1), address, symbol, ty, form });
    }
    // The two scales: of the reads with two indices, the larger is the record's.
    let indices = |f: &Linear| f.iter().filter(|(k, _)| !k.is_empty()).map(|(k, v)| (k.clone(), *v)).collect::<Vec<_>>();
    let Some(mut pair) = reads.iter().find_map(|r| <[(String, i64); 2]>::try_from(indices(&r.form)).ok()) else {
        return rows(source, clean, &part, &reads, &used, &temps);
    };
    pair.sort_by_key(|p| -p.1);
    let [(outer, size), (inner, unit)] = pair;
    let mine: Vec<&Read> = reads
        .iter()
        .filter(|r| {
            let f = indices(&r.form);
            f.iter().all(|(k, v)| (*k == outer && *v == size) || (*k == inner && *v == unit)) && f.iter().any(|(k, _)| *k == outer)
        })
        .collect();
    let base = mine.iter().min_by_key(|r| r.address)?;
    let offset = |r: &Read| r.address - base.address + r.form.get("").copied().unwrap_or(0);
    let nested = |r: &Read| r.form.contains_key(&inner);
    if mine.len() < 2 || unit < 4 || unit * 2 > size || mine.iter().any(|r| offset(r) < 0 || offset(r) >= size) {
        return None;
    }
    let first = mine.iter().filter(|r| nested(r)).map(|r| offset(r)).min()?;
    let mut head: BTreeMap<i64, String> = BTreeMap::new();
    let mut item: BTreeMap<i64, String> = BTreeMap::new();
    for r in &mine {
        let (at, fields) = if nested(r) { (offset(r) - first, &mut item) } else { (offset(r), &mut head) };
        if fields.insert(at, r.ty.clone()).is_some_and(|t| t != r.ty) {
            return None;
        }
    }
    let limit = head.keys().copied().find(|&o| o > first).unwrap_or(size);
    let count = (limit - first) / unit;
    if count < 2 || head.contains_key(&first) || first % 4 != 0 {
        return None;
    }
    let layout = |fields: &BTreeMap<i64, String>, from: i64, to: i64| -> Option<String> {
        let mut out = String::new();
        let mut at = from;
        for (&o, t) in fields.range(from..to) {
            let w = width(t)?;
            if o < at || o % w != 0 || o + w > to {
                return None;
            }
            if o > at {
                out.push_str(&format!(" u8 gap{at:X}[{:#x}];", o - at));
            }
            out.push_str(&format!(" {t} m{o:X};"));
            at = o + w;
        }
        if to > at {
            out.push_str(&format!(" u8 gap{at:X}[{:#x}];", to - at));
        }
        Some(out)
    };
    let mut fresh = String::from("SymTable");
    while re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
        fresh.push('_');
    }
    let record = format!(
        "typedef struct {{{} struct {{{} }} items[{count}];{} }} {fresh};\nextern {fresh} {}[];",
        layout(&head, 0, first)?,
        layout(&item, 0, unit)?,
        layout(&head, first + count * unit, size)?,
        base.symbol
    );
    let declared = finditer(&re(&format!(r"(?m)^extern \w+ {}(?:\[\])?;", base.symbol)), clean, 0, part.opening).into_iter().next()?;
    let mut edits: Vec<(usize, usize, Text)> = vec![(declared[0]?, declared[1]?, cs(&record))];
    for r in &mine {
        let to = if nested(r) { format!("items[{inner}].m{:X}", offset(r) - first) } else { format!("m{:X}", offset(r)) };
        edits.push((r.span.0, r.span.1, cs(&format!("{}[{outer}].{to}", base.symbol))));
    }
    finish(source, clean, &part, &mine, &used, &temps, &base.symbol, edits)
}

/// One index alone: adjacent words that fill the record are a two-dimensional array, `T[i][k]`.
fn rows(source: &[char], clean: &[char], part: &View, reads: &[Read], used: &BTreeSet<String>, temps: &Temps) -> Option<Text> {
    let form = |r: &Read| {
        let mut f = r.form.iter().filter(|(k, _)| !k.is_empty());
        f.next().filter(|_| f.next().is_none()).map(|(k, v)| (k.clone(), *v))
    };
    let mut indices: BTreeSet<String> = BTreeSet::new();
    let base = reads.iter().min_by_key(|r| r.address)?;
    let (_, size) = form(base)?;
    let w = width(&base.ty)?;
    let mut columns: BTreeSet<i64> = BTreeSet::new();
    for r in reads {
        let (index, scale) = form(r)?;
        let at = r.address - base.address + r.form.get("").copied().unwrap_or(0);
        if scale != size || r.ty != base.ty || at < 0 || at >= size || at % w != 0 {
            return None;
        }
        indices.insert(index);
        columns.insert(at / w);
    }
    let count = size / w;
    if size % w != 0 || !(2..=8).contains(&count) || columns.len() as i64 != count {
        return None;
    }
    let declared = finditer(&re(&format!(r"(?m)^extern \w+ {}(?:\[\])?;", base.symbol)), clean, 0, part.opening).into_iter().next()?;
    let mut edits: Vec<(usize, usize, Text)> = vec![(declared[0]?, declared[1]?, cs(&format!("extern {} {}[][{count}];", base.ty, base.symbol)))];
    for r in reads {
        let at = r.address - base.address + r.form.get("").copied().unwrap_or(0);
        edits.push((r.span.0, r.span.1, cs(&format!("{}[{}][{}]", base.symbol, form(r)?.0, at / w))));
    }
    finish(source, clean, part, &reads.iter().collect::<Vec<_>>(), used, temps, &base.symbol, edits)
}

/// The edits applied, with the scaled indices nothing else reads gone; nothing when the base symbol is used any other way.
#[allow(clippy::too_many_arguments)]
fn finish(source: &[char], clean: &[char], part: &View, mine: &[&Read], used: &BTreeSet<String>, temps: &Temps, symbol: &str, mut edits: Vec<(usize, usize, Text)>) -> Option<Text> {
    let (start, end) = (part.opening + 1, part.end.min(clean.len()));
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    let inside = |p: usize| mine.iter().any(|r| r.span.0 <= p && p < r.span.1);
    if all(&format!(r"\b{}\b", symbol)).iter().any(|m| !inside(m[0].unwrap_or(0))) {
        return None;
    }
    // A scaled index nothing else reads goes with its reads.
    for v in used {
        let at = temps[v].1;
        let decl = all(&format!(r"(?m)^[ \t]*{IDENT} {v};[ \t]*\n"));
        let [d] = &decl[..] else { continue };
        let d = (d[0]?, d[1]?);
        let within = |p: usize, r: (usize, usize)| r.0 <= p && p < r.1;
        if all(&format!(r"\b{v}\b")).iter().filter_map(|m| m[0]).all(|p| inside(p) || within(p, at) || within(p, d)) {
            edits.push((at.0, at.1, vec![]));
            edits.push((d.0, d.1, vec![]));
        }
    }
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    Some(edit(source, &edits))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function, asm] = a else {
        return None;
    };
    match name {
        "symbol_offsets_nested_records.variants" => Some(list(&variants(&arg(source), &arg(function), &arg(asm)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "extern M2C_UNK D_80001000;
extern M2C_UNK D_80001008;
extern M2C_UNK D_8000100C;
extern s32 gI;

s32 f(s32 j) {
    s32 t;

    t = gI * 0x50;
    if (*(&D_80001000 + t) == 1) {
        return *(&D_80001008 + ((j * 0xC) + t));
    }
    return *(&D_8000100C + (((gI * 0x14) + (j * 3)) * 4)) > 1.0f;
}
";
    const ASM: &str = "lbu $v0, %lo(D_80001000)($v0)\nlw $v0, %lo(D_80001008)($v0)\nlwc1 $f0, %lo(D_8000100C)($at)\n";

    fn child(source: &str) -> Option<String> {
        variants(&cs(source), &cs("f"), &cs(ASM)).first().map(|c| c.1.iter().collect())
    }

    #[test]
    fn two_scales_are_a_record_and_its_items() {
        let c = child(DRAFT).unwrap();
        assert!(c.contains("typedef struct { u8 m0; u8 gap1[0x7]; struct { s32 m0; f32 m4; u8 gap8[0x4]; } items[6]; } SymTable;\nextern SymTable D_80001000[];"), "{c}");
        assert!(c.contains("if (D_80001000[gI].m0 == 1)") && c.contains("return D_80001000[gI].items[j].m0;"), "{c}");
        assert!(c.contains("return D_80001000[gI].items[j].m4 > 1.0f;") && !c.contains(" t"), "{c}");
    }

    #[test]
    fn a_named_symbol_is_placed_by_the_listings_words() {
        let asm = "    /* 0 80000000 3C018000 */  lui $at, %hi(gRows)\n    /* 4 80000004 90221000 */  lbu $v0, %lo(gRows)($at)\n".to_string() + ASM;
        let c = variants(&cs(&DRAFT.replace("D_80001000", "gRows")), &cs("f"), &cs(&asm));
        assert!(c[0].1.iter().collect::<String>().contains("return gRows[gI].items[j].m0;"));
    }

    #[test]
    fn adjacent_words_at_one_index_are_rows() {
        let one = "extern M2C_UNK D_80001008;\nextern M2C_UNK D_8000100C;\n\ns32 f(s32 i) {\n    s32 t;\n\n    t = i * 8;\n    g(*(&D_80001008 + t));\n    return *(&D_8000100C + t);\n}\n";
        let asm = "lw $v0, %lo(D_80001008)($v0)\nlw $v0, %lo(D_8000100C)($v0)\n";
        let get = |s: &str| variants(&cs(s), &cs("f"), &cs(asm)).first().map(|c| c.1.iter().collect::<String>());
        let c = get(one).unwrap();
        assert!(c.contains("extern s32 D_80001008[][2];") && c.contains("    g(D_80001008[i][0]);\n    return D_80001008[i][1];") && !c.contains(" t"), "{c}");
        // a column nothing reads, and an index the call may change
        assert!(get(&one.replace("i * 8", "i * 0xC")).is_none());
        assert!(!get(&one.replace("f(s32 i)", "f(void)")).is_some_and(|c| c.contains("[i][1]")));
    }

    #[test]
    fn nothing_where_the_index_may_have_changed_or_the_symbol_is_used_whole() {
        // a call between: the held product is another index's
        assert!(!child(&DRAFT.replace("    if (*", "    step();\n    if (*")).is_some_and(|c| c.contains("items[j].m0;")));
        assert!(child(&DRAFT.replace("    if (*", "    step(&D_80001000);\n    if (*")).is_none());
    }
}
