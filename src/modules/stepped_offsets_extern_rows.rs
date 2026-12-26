//! Rust-only repair: byte offsets and pointers stepped beside a counter, as subscripts of extern row arrays, all in one child.
//!
//! ```text
//! extern M2C_UNK D_E3; extern M2C_UNK D_A;         extern u8 D_E3[][4]; extern s32 D_A[][26];
//! i = 0; p = &D_A; off = 0;                        i = 0;
//! do {                                             do {
//!     if (*((u8 *)((s8 *)&D_E3 + off)) & 8)   ->       if (D_E3[i][0] & 8)
//!         f(p, i);                                         f(D_A[i], i);
//!     p += 26; i += 1; off += 4;                       i += 1;
//! } while (i < 4);                                 } while (i < 4);
//! ```
//!
//! m2c keeps one local for each address loop.c reduced. The declaration is what decides: GCC 2.7.2 expands a subscript of an
//! array *variable* to symbol plus register (`lui $at, %hi(D); addu $at, $at, $s2; sw %lo(D)($at)`), the offset an induction
//! variable of its own, while a cast or a pointer sum puts the symbol in a register, which is then hoisted. So one local alone,
//! or the subscript of a cast, is worse than the draft.
//!
//! Case: an N64 controller-pad set-up loop (KMC GCC 2.7.2 -G0 -mips3 -O2, 136 instructions): 2355 -> 0.
//!
//! Faithfulness: the counter starts at 0 and steps by 1 once, in the loop's own block; each local that goes is set once
//! before the loop and stepped once in that same block, and is read only before either step. Every mention of a retyped
//! symbol is one of the reads rewritten, all with one access type, whose size divides the step, or its bare address passed on.
//!
//! Rule capability considered: the number of stepped locals and of symbols read through each is open, and each symbol's extern
//! is retyped with step / sizeof(access) columns; a rule has a fixed list of sites. `global_offset_records` takes products
//! (`&SYM + K + (i * N)`), not stepped locals.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stepped_offsets_extern_rows",
    families: &["stepped_offsets_extern_rows"],
    needs: &["source", "name"],
    order: 72,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stepped_offsets_extern_rows";
type Text = Vec<char>;
type Span = (usize, usize);

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn size(kind: &str) -> Option<usize> {
    Some(match kind {
        "s8" | "u8" | "char" | "M2C_UNK8" => 1,
        "s16" | "u16" | "M2C_UNK16" => 2,
        "s32" | "u32" | "f32" | "M2C_UNK" | "M2C_UNK32" => 4,
        "s64" | "u64" | "f64" => 8,
        _ => return None,
    })
}

fn number(t: &str) -> Option<usize> {
    t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| usize::from_str_radix(h, 16).ok())
}

struct Body<'a> {
    clean: &'a [char],
    start: usize,
    end: usize,
}

impl Body<'_> {
    fn all(&self, rx: &str) -> Vec<Vec<Option<usize>>> {
        finditer(&re(rx), self.clean, self.start, self.end).into_iter().map(|m| m.to_vec()).collect()
    }
    fn words(&self, name: &str) -> Vec<Span> {
        self.all(&format!(r"(?<![\w.>]){name}\b")).iter().filter_map(|m| Some((m[0]?, m[1]?))).collect()
    }
    fn writes(&self, name: &str) -> usize {
        self.all(&format!(r"(?<![\w.>]){name}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--|(?:^|[=(,;{{}}?:])\s*&)\s*{name}\b")).len()
    }
    /// The one whole-line statement `name = VALUE;` or `name += VALUE;`: its line and its value.
    fn statement(&self, name: &str, op: &str) -> Option<(Span, String)> {
        let found = self.all(&format!(r"(?m)^[ \t]*{name} {op} (?P<v>[^;{{}}=]+);[ \t]*\n"));
        let [m] = &found[..] else { return None };
        Some(((m[0]?, m[1]?), text(slice(self.clean, m[2]?, m[3]?)).trim().to_string()))
    }
    /// The opening brace of the innermost block that holds `at`.
    fn block(&self, at: usize) -> Option<usize> {
        let mut depth = 0i32;
        (self.start..at).rev().find(|&i| {
            depth += (self.clean[i] == '}') as i32 - (self.clean[i] == '{') as i32;
            depth < 0
        })
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = Body { clean: &part.clean, start: part.opening + 1, end };
    let mut out = vec![];
    for m in body.all(&format!(r"(?m)^[ \t]*(?:s32|int) (?P<n>{IDENT});[ \t]*\n")) {
        let counter = text(group(&part.clean, &m, 1));
        if let Some(child) = rows(source, &body, &counter) {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

fn rows(source: &[char], body: &Body, counter: &str) -> Option<Text> {
    let clean = body.clean;
    let (started, zero) = body.statement(counter, "=")?;
    let (stepped, one) = body.statement(counter, r"\+=")?;
    if zero != "0" || one != "1" || body.writes(counter) != 2 {
        return None;
    }
    let open = body.block(stepped.0)?;
    let before = slice(clean, body.start, open);
    if started.1 > open || re(r"(?:\bdo|\bwhile\s*\([^{};]*\)|\w\s*:)\s*\Z").search(before, 0).is_none() {
        return None;
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    // each symbol: its row's type and columns, and the reads rewritten
    let mut symbols: BTreeMap<String, (String, usize, usize)> = BTreeMap::new();
    for m in body.all(&format!(r"(?m)^[ \t]*(?P<t>{IDENT}) (?P<p>\*?)(?P<n>{IDENT});[ \t]*\n")) {
        let (kind, pointer, local) = (text(group(clean, &m, 1)), m[4]? != m[5]?, text(group(clean, &m, 3)));
        let declared = (m[0]?, m[1]?);
        if local == counter || body.writes(&local) != 2 {
            continue;
        }
        let (Some((set, start)), Some((step, by))) = (body.statement(&local, "="), body.statement(&local, r"\+=")) else { continue };
        let Some(by) = number(&by).filter(|&n| n > 0) else { continue };
        let first = step.0.min(stepped.0);
        let reads: Vec<Span> = body.words(&local).into_iter().filter(|r| ![declared, set, step].iter().any(|s| s.0 <= r.0 && r.0 < s.1)).collect();
        if set.1 > open || body.block(step.0) != Some(open) || reads.is_empty() || reads.iter().any(|r| r.0 < open || r.0 >= first) {
            continue;
        }
        let mut mine: Vec<(String, String, usize, Span, String)> = vec![];
        if pointer {
            let Some(symbol) = start.strip_prefix('&').filter(|s| re(&format!(r"^{IDENT}$")).search(&cs(s), 0).is_some()) else { continue };
            if size(&kind).is_none() {
                continue;
            }
            // the start names the symbol once more, and goes with its statement
            mine.push((symbol.to_string(), kind.clone(), by, set, String::new()));
            mine.extend(reads.iter().map(|&r| (symbol.to_string(), kind.clone(), by, r, format!("{symbol}[{counter}]"))));
        } else {
            if start != "0" {
                continue;
            }
            let access = re(&format!(r"\*\s*(?P<o>\(?)\(\s*(?P<t>{IDENT})\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*&\s*(?P<s>{IDENT})\s*\+\s*{local}\s*\)"));
            let found = finditer(&access, clean, open, first);
            if found.len() != reads.len() {
                continue;
            }
            for a in &found {
                let (t, symbol) = (text(group(clean, a, 2)), text(group(clean, a, 3)));
                let wide = size(&t).filter(|w| by % w == 0);
                let (from, mut to) = (a[0]?, a[1]?);
                if a[2]? != a[3]? {
                    if clean.get(to) != Some(&')') {
                        continue;
                    }
                    to += 1;
                }
                let Some(columns) = wide.map(|w| by / w) else { continue };
                let row = if columns == 1 { format!("{symbol}[{counter}]") } else { format!("{symbol}[{counter}][0]") };
                mine.push((symbol, t, columns, (from, to), row));
            }
            if mine.len() != reads.len() {
                continue;
            }
            edits.push((set.0, set.1, vec![]));
        }
        for (symbol, t, columns, span, written) in mine {
            let symbol_name = symbol.clone();
            let known = symbols.entry(symbol).or_insert((t.clone(), columns, 0));
            if known.0 != t || known.1 != columns {
                return None;
            }
            // a pointer local's reads do not mention the symbol, only its start does
            known.2 += re(&format!(r"\b{symbol_name}\b")).search(slice(clean, span.0, span.1), 0).is_some() as usize;
            edits.push((span.0, span.1, cs(&written)));
        }
        edits.extend([(declared.0, declared.1, vec![]), (step.0, step.1, vec![])]);
    }
    if symbols.is_empty() {
        return None;
    }
    for (symbol, (kind, columns, used)) in &symbols {
        let mentions = finditer(&re(&format!(r"\b{symbol}\b")), clean, 0, clean.len()).len();
        let externs = finditer(&re(&format!(r"(?m)^[ \t]*extern (?:const )?{IDENT} {symbol};")), clean, 0, body.start);
        let [line] = &externs[..] else { return None };
        // its bare address as an argument is the same address under any type
        let whole: Vec<usize> = finditer(&re(&format!(r"[(,]\s*&\s*{symbol}(?=\s*[,)])")), clean, 0, clean.len()).iter().filter_map(|m| m[1]).collect();
        let kept = whole.iter().filter(|&&at| !edits.iter().any(|e| e.0 < at && at <= e.1)).count();
        if mentions != used + 1 + kept {
            return None;
        }
        let shape = if *columns == 1 { String::new() } else { format!("[{columns}]") };
        edits.push((line[0]?, line[1]?, cs(&format!("extern {kind} {symbol}[]{shape};"))));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    Some(edit(source, &edits))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function] = a else {
        return None;
    };
    match name {
        "stepped_offsets_extern_rows.variants" => Some(list(&variants(&arg(source), &arg(function)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "extern M2C_UNK D_A;\nextern M2C_UNK D_E0;\nextern M2C_UNK D_E3;\nextern M2C_UNK D_T;\nvoid f(void) {\n    s32 i;\n    s32 off;\n    s32 four;\n    s32 *p;\n    i = 0;\n    p = &D_A;\n    off = 0;\n    four = 0;\n    do {\n        if (*((u8 *)((s8 *)&D_E3 + off)) & 8) {\n            *(u16 *)((s8 *)&D_E0 + off) = 5;\n            *((s32 *)((s8 *)&D_T + four)) = 1;\n            g(p, i);\n        }\n        p += 26;\n        i += 1;\n        off += 4;\n        four += 4;\n    } while (i < 4);\n}\n";

    fn child(source: &str) -> Option<String> {
        variants(&cs(source), &cs("f")).first().map(|c| text(&c.1))
    }

    #[test]
    fn every_stepped_local_becomes_a_subscript_and_its_externs_rows() {
        assert_eq!(child(DRAFT).unwrap(), "extern s32 D_A[][26];\nextern u16 D_E0[][2];\nextern u8 D_E3[][4];\nextern s32 D_T[];\nvoid f(void) {\n    s32 i;\n    i = 0;\n    do {\n        if (D_E3[i][0] & 8) {\n            D_E0[i][0] = 5;\n            D_T[i] = 1;\n            g(D_A[i], i);\n        }\n        i += 1;\n    } while (i < 4);\n}\n");
    }

    #[test]
    fn a_local_read_after_its_step_or_another_use_of_the_symbol_is_left() {
        let late = child(&DRAFT.replace("        i += 1;\n        off", "        h(p);\n        i += 1;\n        off")).unwrap();
        assert!(late.contains("p += 26;") && late.contains("extern M2C_UNK D_A;") && late.contains("D_E3[i][0]"), "{late}");
        assert!(child(&DRAFT.replace("i < 4);", "i < 4);\n    D_E0 = 1;")).is_none());
        assert!(child(&DRAFT.replace("    i = 0;", "    i = 1;")).is_none());
        // its bare address as an argument may stay, not a sum on it
        let passed = child(&DRAFT.replace("    i = 0;", "    h(&D_E0, 1);\n    i = 0;")).unwrap();
        assert!(passed.contains("h(&D_E0, 1);") && passed.contains("extern u16 D_E0[][2];"), "{passed}");
        assert!(child(&DRAFT.replace("    i = 0;", "    h(&D_E0 + 1);\n    i = 0;")).is_none());
        // two access types of one symbol
        assert!(child(&DRAFT.replace("g(p, i)", "g(p, *((s8 *)((s8 *)&D_T + four)))")).is_none());
    }
}
