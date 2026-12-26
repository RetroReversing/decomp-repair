//! Rust-only repair: put a function's one stack buffer at the offset the target gives it, by choosing which scalar locals
//! are declared before it and how long it is, and writing a narrow local as its cast expression where one home is too many.
//!
//! ```text
//! s16 i;                                      u8 r, g, b;
//! u8 sp74[0x40];                              s16 i;
//! s32 bit;                                    s16 x;
//! u8 r, g, b;                          ->     s32 bit;
//! s16 x, y;                                   u8 sp74[0x40];
//! y = (bit / 4) * 0xF + 0x14;                 f(x, ((s16) ((bit / 4) * 0xF + 0x14)));
//! f(x, y);
//! ```
//!
//! Why (measured with IDO 5.3 `-O2 -mips2`; the compiler's source was not read): every declared scalar has a home, laid
//! out from the frame's top in declaration order at its own size and alignment, whether or not it lives in a register. So
//! `addiu $a0, $sp, K` in the target says how many bytes of homes stand between the frame's top and the buffer's end, and
//! a draft with the right instructions still differs in its stack rows. Two N64 functions: a debug bit display (199
//! instructions), 8 -> 0, needed the narrow local gone and the others above the buffer in size order; a result screen
//! (1,195 instructions), 28 -> 20, needed `char sp48[0x10]` as eight bytes below two of its six words.
//!
//! Not a rule: the layout is computed from the frame size and the offsets in the target's code.
//!
//! Offered when the target takes one stack address and the function has one array local, whose size is known, the other
//! leading declarations being plain scalars and pointers. A scalar is never dropped. A narrow local is inlined only with one
//! assignment, of an expression over other locals and constants, whose reads all follow in its block with no loop, label
//! or write to what it reads between. An array gets shorter only while the body names it bare (a call's argument).

//!
//! A draft that declares too many words gets them taken out first (`reduced`): the copy of a parameter at the entry, a
//! local that holds one product, a second local of a type whose uses all come before the other's, a 0/1 flag in an s32
//! (a halfword shares its word with another). Each alone leaves the frame wrong and the score where it was or worse
//! (17, 17, 8 and 17), so they come as one child, laid out so that the word the target spills belongs to a local of its
//! class: 17 -> 0 on a 209-instruction N64 function (IDO 5.3 `-O2`).

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_buffer_home_order";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<usize> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

fn size_of(base: &str) -> Option<usize> {
    Some(match base {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => 1,
        "u16" | "s16" | "short" | "unsigned short" => 2,
        "u32" | "s32" | "int" | "unsigned int" | "long" | "unsigned long" | "f32" | "float" => 4,
        "f64" | "double" | "s64" | "u64" => 8,
        _ => return None,
    })
}

#[derive(Clone, Debug)]
struct Local {
    base: String,
    stars: String,
    name: String,
    /// The number of elements, for the array.
    count: Option<usize>,
}

impl Local {
    fn unit(&self) -> usize {
        if self.stars.is_empty() { size_of(&self.base).unwrap_or(4) } else { 4 }
    }
}

/// The leading declarations: their locals and where the last one's line ends. `None` when one is something else.
fn declarations(body: &[char]) -> Option<(Vec<Local>, usize, usize)> {
    let line = re(r"\s*((?:unsigned |signed )?[A-Za-z_]\w*)\b([^;{}()=]*);");
    let one = re(r"\s*(\**)\s*([A-Za-z_]\w*)\s*(?:\[\s*(\w+)\s*\])?\s*\Z");
    let (mut locals, mut at, mut first): (Vec<Local>, usize, Option<usize>) = (vec![], 0, None);
    while let Some(m) = line.match_at(body, at) {
        let base = string(&body[m[2].unwrap()..m[3].unwrap()]);
        let rest = &body[m[4].unwrap()..m[5].unwrap()];
        if matches!(base.as_str(), "return" | "break" | "goto" | "continue") || rest.iter().all(|c| c.is_whitespace()) {
            break;
        }
        for item in rest.split(|&c| c == ',') {
            let d = one.match_at(item, 0)?;
            let part = |k: usize| d[2 * k].map(|a| string(&item[a..d[2 * k + 1].unwrap()]));
            let (stars, name) = (part(1)?, part(2)?);
            size_of(&base).filter(|_| stars.is_empty()).or((!stars.is_empty()).then_some(4))?;
            let count = match part(3) {
                Some(n) => Some(number(&n)?),
                None => None,
            };
            locals.push(Local { base: base.clone(), stars, name, count });
        }
        first = first.or(Some(m[2].unwrap()));
        at = m[1].unwrap();
    }
    Some((locals, first?, at))
}

/// (the frame's size, the buffer's offset, the halfword and byte homes the target loads or stores) from the target's code.
fn frame(asm: &str) -> Option<(usize, usize, Vec<(usize, usize)>)> {
    let asm = cs(asm);
    let get = |m: &[Option<usize>], k: usize| string(&asm[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
    let size = re(r"\baddiu\s+\$sp,\s*\$sp,\s*-(\w+)").search(&asm, 0).and_then(|m| number(&get(&m, 1)))?;
    let mut taken: Vec<usize> = finditer(&re(r"\baddiu\s+\$(?!sp\b)\w+,\s*\$sp,\s*(\w+)"), &asm, 0, asm.len()).iter().filter_map(|m| number(&get(m, 1))).collect();
    taken.sort_unstable();
    taken.dedup();
    let [buffer] = taken[..] else { return None };
    let mut narrow: Vec<(usize, usize)> = finditer(&re(r"\b(lh|lhu|sh|lb|lbu|sb)\s+\$\w+,\s*(\w+)\(\$sp\)"), &asm, 0, asm.len())
        .iter()
        .filter_map(|m| Some((number(&get(m, 2))?, if get(m, 1).contains('h') { 2 } else { 1 })))
        .collect();
    narrow.sort_unstable();
    narrow.dedup();
    // an argument past the fourth, or a halfword of a parameter's home, is not one of the locals'
    narrow.retain(|&(at, _)| at < size && at >= buffer);
    (buffer < size).then_some((size, buffer, narrow))
}

fn mentions(text: &[char], name: &str) -> Vec<(usize, usize)> {
    finditer(&re(&format!(r"(?<![\w.]){name}\b")), text, 0, text.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(a, _)| a < 2 || text[a - 1] != '>' || text[a - 2] != '-')
        .collect()
}

/// The body with the narrow local `name` written as its cast expression, or `None` where that could be another program.
fn inlined(body: &[char], from: usize, local: &Local, others: &[Local]) -> Option<Text> {
    if local.count.is_some() || !local.stars.is_empty() || local.unit() > 2 {
        return None;
    }
    let uses: Vec<(usize, usize)> = mentions(body, &local.name).into_iter().filter(|u| u.0 >= from).collect();
    let set = re(&format!(r"(?<=[;{{}}])\s*{} = ([^;=]+);[ \t]*\n?", local.name)).search(body, from.saturating_sub(1))?;
    let (start, stop) = (set[0].unwrap(), set[1].unwrap());
    let value = string(&body[set[2].unwrap()..set[3].unwrap()]);
    let reads: Vec<_> = uses.iter().filter(|u| u.0 >= stop).collect();
    // one assignment, every other mention a later read
    if reads.is_empty() || reads.len() + 1 != uses.len() || value.contains(['[', '&', '>', '.', '?', '"', '\'', ',']) || value.contains("++") || value.contains("--") {
        return None;
    }
    let value_chars = cs(&value);
    let words = finditer(&re(r"[A-Za-z_]\w*"), &value_chars, 0, value_chars.len());
    let words: Vec<String> = words.iter().map(|m| string(&value_chars[m[0].unwrap()..m[1].unwrap()])).filter(|w| !w.starts_with(|c: char| c.is_ascii_digit())).collect();
    // locals and casts only; a digit's suffix (`0xF`) starts inside a number and is no name
    let is_number_tail = |w: &str| re(&format!(r"\d\w*{w}\b")).search(&value_chars, 0).is_some() && !others.iter().any(|o| o.name == w);
    if words.iter().any(|w| !is_number_tail(w) && size_of(w).is_none() && !others.iter().any(|o| o.name == *w && o.count.is_none())) {
        return None;
    }
    let last = reads.last()?.1;
    let between = &body[stop..last];
    let mut depth = 0i32;
    if between.iter().any(|&c| {
        depth += i32::from(c == '{') - i32::from(c == '}');
        depth < 0
    }) {
        return None; // a read outside the assignment's block
    }
    if re(r"\b(?:for|while|do|goto|case|default|switch)\b|^\s*\w+:").search(between, 0).is_some() {
        return None;
    }
    let written = |w: &str| re(&format!(r"(?<![\w.>])(?:(?:\+\+|--)\s*{w}\b|{w}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=)))")).search(between, 0).is_some();
    let taken = |w: &str| re(&format!(r"(?&)\s*{w}\b")).search(body, 0).is_some_and(|m| m[0].is_some_and(|a| body[..a].iter().rev().find(|c| !c.is_whitespace()).is_none_or(|c| "(,=".contains(*c))));
    if words.iter().any(|w| others.iter().any(|o| o.name == *w) && (written(w) || taken(w))) || written(&local.name) || taken(&local.name) {
        return None;
    }
    let text = cs(&format!("(({}) ({}))", local.base, value.trim()));
    let mut edits = vec![(start + body[start..stop].iter().take_while(|c| c.is_whitespace() && **c != '\n').count(), stop, vec!['\n'])];
    // (the assignment's own line goes with its newline)
    let line = body[start..stop].iter().position(|&c| c == '\n').map_or(start, |i| start + i);
    edits[0].0 = line;
    edits.extend(reads.iter().map(|&&(a, b)| (a, b, text.clone())));
    Some(edit(body, &edits))
}

/// Where the homes land from `top` down, in declaration order.
fn homes(locals: &[&Local], top: usize) -> Option<Vec<usize>> {
    let mut at = top;
    locals
        .iter()
        .map(|l| {
            let align = if l.count.is_some() { l.unit().max(4) } else { l.unit() };
            at = at.checked_sub(l.unit() * l.count.unwrap_or(1))? / align * align;
            Some(at)
        })
        .collect()
}

fn declared(local: &Local) -> String {
    let gap = if local.stars.is_empty() { " ".to_string() } else { format!(" {}", local.stars) };
    match local.count {
        Some(n) if n > 9 => format!("{}{gap}{}[0x{n:X}];", local.base, local.name),
        Some(n) => format!("{}{gap}{}[{n}];", local.base, local.name),
        None => format!("{}{gap}{};", local.base, local.name),
    }
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out = ordered(source, name, asm);
    for child in fitted(source, name, asm) {
        if !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

/// `text` with every match of `pattern` (its first group when it has one) replaced.
fn swapped(text: &[char], pattern: &str, by: &str) -> Text {
    let edits: Vec<_> = finditer(&re(pattern), text, 0, text.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), cs(by))).collect();
    edit(text, &edits)
}

/// The function's text from its name to its closing brace, and where it starts, with comments and literals blanked.
fn whole(source: &[char], name: &[char]) -> Option<(usize, usize, usize, Text)> {
    let part = view(source, name)?;
    let end = part.opening + 1 + part.body().len();
    if source[part.opening..end].iter().any(|c| matches!(c, '"' | '\'')) {
        return None; // (a literal is blank in the copy the steps rewrite)
    }
    let start = (0..part.opening).rev().find(|&k| part.clean[k..].starts_with(name))?;
    Some((start, part.opening, end, part.clean[start..end].to_vec()))
}

fn replaced(source: &[char], from: usize, to: usize, text: &[char]) -> Text {
    [&source[..from], text, &source[to..]].concat()
}

/// `T a = a_in; a_in = 0;`: the parameter itself.
fn without_entry_copy(source: &[char], name: &[char]) -> Option<Text> {
    let (start, _, end, text) = whole(source, name)?;
    let m = re(r"\n[ \t]*([A-Za-z_]\w*)\s*=\s*(\1_in)\s*;[ \t]*(?:\n[ \t]*\2\s*=\s*0\s*;)?").search(&text, 0)?;
    let own = string(&text[m[2]?..m[3]?]);
    let copied = format!("{own}_in");
    let left = edit(&text, &[(m[0]?, m[1]?, vec![])]);
    let left = swapped(&left, &format!(r"(?<=[;{{])\s*[A-Za-z_][\w \t]*[\s*]+{own}\s*;"), "");
    if mentions(&left, &copied).len() != 1 || re(&format!(r"\b[A-Za-z_]\w*[\s*]+{own}\s*;")).search(&left, 0).is_some_and(|m| !string(&left[m[0].unwrap()..m[1].unwrap()]).starts_with("return")) {
        return None;
    }
    Some(replaced(source, start, end, &swapped(&left, &format!(r"\b{copied}\b"), &own)))
}

/// Locals that hold one product of a local and a constant, written out where they are read.
fn without_product_locals(source: &[char], name: &[char]) -> Option<Text> {
    let (start, _, end, mut text) = whole(source, name)?;
    let before = text.clone();
    for m in finditer(&re(r"\n[ \t]*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*\*\s*(0[xX][0-9a-fA-F]+|\d+)\s*;"), &before, 0, before.len()) {
        let get = |k: usize| string(&before[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
        let (own, index, by) = (get(1), get(2), get(3));
        let set = re(&format!(r"\b{own}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\b{own}\s*(?:\+\+|--)|(?&)\s*{own}\b"));
        // a write to the index ends the product's life unless control leaves there
        let moved = finditer(&re(&format!(r"(?<![\w.>]){index}\s*=(?!=)[^;]*;\s*(\w+)")), &before, m[1].unwrap(), before.len());
        let last = mentions(&before, &own).last()?.0;
        if finditer(&set, &before, 0, before.len()).len() != 1
            || moved.iter().any(|w| w[0].unwrap() < last && !matches!(string(&before[w[2].unwrap()..w[3].unwrap()]).as_str(), "break" | "return" | "goto"))
        {
            continue;
        }
        let declaration = format!(r"(?<=[;{{])\s*(?:s32|u32|int)\s+{own}\s*;");
        if finditer(&re(&declaration), &text, 0, text.len()).len() != 1 {
            continue;
        }
        text = swapped(&text, &format!(r"\n[ \t]*{own}\s*=[^=;]+;"), "");
        text = swapped(&text, &declaration, "");
        text = swapped(&text, &format!(r"(?<![\w.>]){own}\b"), &format!("({index} * {by})"));
    }
    (text != before).then(|| replaced(source, start, end, &text))
}

/// Two float locals, every use of one before the other's first, as one: a block's own `f32 v = e;` too. A child a pair.
fn with_shared_float(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((start, opening, end, text)) = whole(source, name) else { return vec![] };
    let mut out = vec![];
    let body = opening - start;
    let floats: Vec<(usize, usize, String, bool)> = finditer(&re(r"(?<=[;{])\s*(?:f32|float)\s+([A-Za-z_]\w*)\s*([;=])"), &text, body, text.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), string(&text[m[2].unwrap()..m[3].unwrap()]), text[m[4].unwrap()] == '='))
        .collect();
    let uses = |f: &(usize, usize, String, bool)| -> Vec<usize> { mentions(&text, &f.2).into_iter().map(|u| u.0).filter(|&u| f.3 || u >= f.1 || u < f.0).collect() };
    let looped = |from: usize, to: usize| re(r"\b(?:for|while|do)\b").search(&text[from..to], 0).is_none();
    for a in floats.iter().filter(|f| !f.3) {
        for b in floats.iter().filter(|b| b.2 != a.2) {
            let (first, second) = (uses(a), uses(b));
            let (Some(&stop), Some(&go)) = (first.last(), second.first()) else { continue };
            // the first value is dead where the second is set, and no loop brings it back: none opened before the first's last use
            let after = &text[go + b.2.len()..];
            if stop >= go || !re(r"\s*=(?!=)").match_at(after, 0).is_some() || !looped(body, stop) {
                continue;
            }
            let mut edits: Vec<_> = if b.3 { vec![] } else { vec![(b.0, b.1, vec![])] };
            for u in second {
                edits.push((u, u + b.2.len(), cs(&a.2)));
            }
            let mut merged = edit(&text, &edits);
            if b.3 {
                merged = swapped(&merged, &format!(r"(?<=[;{{])(\s*)(?:f32|float)\s+{}\s*=", a.2), &format!("\n{} =", a.2));
            }
            out.push(replaced(source, start, end, &merged));
        }
    }
    out
}

/// An s32 that only ever takes literals, as an s16.
fn with_short_flags(source: &[char], name: &[char]) -> Option<Text> {
    let (start, _, end, text) = whole(source, name)?;
    let mut edits = vec![];
    for m in finditer(&re(r"(?<=[;{])\s*(s32|int)\s+([A-Za-z_]\w*)\s*;"), &text, 0, text.len()) {
        let own = string(&text[m[4].unwrap()..m[5].unwrap()]);
        let all = finditer(&re(&format!(r"(?<![\w.>]){own}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>]){own}\s*(?:\+\+|--)|(?&)\s*{own}\b")), &text, 0, text.len()).len();
        let literal = finditer(&re(&format!(r"(?<![\w.>]){own}\s*=\s*-?\d+\s*;")), &text, 0, text.len()).len();
        if all > 1 && all == literal {
            edits.push((m[2].unwrap(), m[3].unwrap(), cs("s16")));
        }
    }
    (!edits.is_empty()).then(|| replaced(source, start, end, &edit(&text, &edits)))
}

type Step = fn(&[char], &[char]) -> Option<Text>;

/// The source with its spare words taken out, all of them and all but one, laid out as the target's frame has them.
fn fitted(source: &[char], name: &[char], asm: &[char]) -> Vec<Text> {
    let code = string(asm);
    let Some((top, wanted, _)) = frame(&code) else { return vec![] };
    let steps: [Step; 3] = [without_entry_copy, without_product_locals, with_short_flags];
    let mut out: Vec<Text> = vec![];
    for skipped in (0..=steps.len()).rev() {
        let (mut text, mut taken) = (source.to_vec(), 0);
        for (k, step) in steps.iter().enumerate() {
            if let Some(next) = (k != skipped).then(|| step(&text, name)).flatten() {
                text = next;
                taken += 1;
            }
        }
        // then as many floats sharing a local as the target's words ask for
        let mut now = vec![text];
        for shared in 0..4 {
            if taken + shared > 1 {
                for child in now.iter().flat_map(|t| laid_out(t, name, &code, top, wanted)) {
                    if !out.contains(&child) {
                        out.push(child);
                    }
                }
            }
            now = now.iter().flat_map(|t| with_shared_float(t, name)).take(LIMIT).collect();
        }
    }
    out.truncate(LIMIT);
    out
}

/// `source` with its words above the buffer, the halfwords below, each choice of the local whose word the target spills.
fn laid_out(source: &[char], name: &[char], asm: &str, top: usize, wanted: usize) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    let Some((locals, first, last)) = declarations(body) else { return vec![] };
    let arrays: Vec<&Local> = locals.iter().filter(|l| l.count.is_some()).collect();
    let [buffer] = arrays[..] else { return vec![] };
    // a block's own locals have homes this doesn't place
    if re(r"(?<=[;{}])\s*(?:[su](?:8|16|32)|f32|f64|int|float|void)\b[\s*]+\w+\s*[;=\[]").search(body, last.saturating_sub(1)).is_some() {
        return vec![];
    }
    let own = buffer.unit() * buffer.count.unwrap_or(0);
    let Some(above) = (top - wanted).checked_sub(own).filter(|a| a % 4 == 0).map(|a| a / 4) else { return vec![] };
    let words: Vec<&Local> = locals.iter().filter(|l| l.count.is_none() && l.unit() == 4).collect();
    let narrow: Vec<&Local> = locals.iter().filter(|l| l.count.is_none() && l.unit() < 4).collect();
    if words.len() != above || locals.iter().any(|l| l.unit() > 4) {
        return vec![];
    }
    // the rest must end just above the saved registers
    let asm = cs(asm);
    let stored = |pattern: &str| -> Vec<(usize, String)> {
        finditer(&re(pattern), &asm, 0, asm.len()).iter().filter_map(|m| Some((number(&string(&asm[m[4]?..m[5]?]))?, string(&asm[m[2]?..m[3]?])))).collect()
    };
    let saves = stored(r"\b(sw)\s+\$(?:ra|fp|s[0-8]),\s*(\w+)\(\$sp\)").iter().map(|s| s.0 + 4).max().unwrap_or(0);
    let mut laid: Vec<&Local> = words.clone();
    laid.push(buffer);
    laid.extend(narrow.iter());
    if !homes(&laid, top).and_then(|h| h.last().copied()).is_some_and(|low| low >= saves && low - saves < 16) {
        return vec![];
    }
    let mut spilled: Vec<(usize, bool)> = stored(r"\b(sw|swc1)\s+\$\w+,\s*(\w+)\(\$sp\)")
        .into_iter()
        .filter(|(at, _)| *at >= wanted + own && *at < top)
        .map(|(at, op)| ((top - at) / 4 - 1, op == "swc1"))
        .collect();
    spilled.sort_unstable();
    spilled.dedup();
    let count = |l: &Local| mentions(body, &l.name).iter().filter(|u| u.0 >= last).count();
    // the value read least is the one worth a home; every choice for one spill, the likeliest for more
    let mut orders: Vec<Vec<&Local>> = vec![vec![]];
    for (_, float) in &spilled {
        let mut fits: Vec<&Local> = words.iter().copied().filter(|l| (l.stars.is_empty() && matches!(l.base.as_str(), "f32" | "float")) == *float).collect();
        fits.sort_by_key(|l| count(l));
        orders = orders.iter().flat_map(|o| fits.iter().filter(|l| !o.iter().any(|x| x.name == l.name)).map(|l| [o.clone(), vec![*l]].concat()).collect::<Vec<_>>()).take(LIMIT).collect();
    }
    orders
        .into_iter()
        .map(|chosen| {
            let mut rest = words.iter().copied().filter(|l| !chosen.iter().any(|c| c.name == l.name));
            let mut placed: Vec<&Local> = (0..words.len()).filter_map(|k| spilled.iter().position(|s| s.0 == k).map(|p| chosen[p]).or_else(|| rest.next())).collect();
            placed.push(buffer);
            placed.extend(narrow.iter());
            let lines: Vec<String> = placed.iter().map(|l| declared(l)).collect();
            let base = part.opening + 1;
            edit(source, &[(base + first, base + last, cs(&lines.join("\n    ")))])
        })
        .collect()
}

fn ordered(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (Some(part), Some((top, wanted, narrow))) = (view(source, name), frame(&string(asm))) else { return vec![] };
    let body = part.body();
    let Some((locals, first, last)) = declarations(body) else { return vec![] };
    let arrays: Vec<&Local> = locals.iter().filter(|l| l.count.is_some()).collect();
    let [buffer] = arrays[..] else { return vec![] };
    let scalars: Vec<Local> = locals.iter().filter(|l| l.count.is_none()).cloned().collect();
    // a comment or a literal in the rewritten part would be lost: only what the blanked copy shows whole
    let base = part.opening + 1;
    let raw = &source[base..base + body.len()];
    let bare = mentions(body, &buffer.name).iter().filter(|u| u.0 >= last).all(|&(a, b)| {
        let next = body[b..].iter().find(|c| !c.is_whitespace());
        let before = body[..a].iter().rev().find(|c| !c.is_whitespace());
        next.is_some_and(|c| ",)".contains(*c)) && before.is_some_and(|c| "(,)".contains(*c))
    });
    let own = buffer.unit() * buffer.count.unwrap_or(0);
    let mut out: Vec<(bool, Text)> = vec![];
    // the draft's own locals first, then with one narrow local written as its expression
    for gone in std::iter::once(None).chain((0..scalars.len()).map(Some)) {
        let rest: Vec<Local> = scalars.iter().enumerate().filter(|(k, _)| Some(*k) != gone).map(|(_, l)| l.clone()).collect();
        let text = match gone {
            None => raw.to_vec(),
            // (a body with a literal or a comment is inlined only when both copies agree on every character it reads)
            Some(k) if inlined(body, last, &scalars[k], &rest).is_some() => match inlined(raw, last, &scalars[k], &rest) {
                Some(text) => text,
                None => continue,
            },
            Some(_) => continue,
        };
        let mut orders: Vec<Vec<&Local>> = vec![rest.iter().collect()];
        let mut by_size: Vec<&Local> = rest.iter().collect();
        by_size.sort_by_key(|l| l.unit());
        orders.push(by_size.clone());
        by_size.sort_by_key(|l| std::cmp::Reverse(l.unit()));
        orders.push(by_size);
        for order in orders {
            for above in 0..=order.len() {
                let end = if above == 0 { top } else {
                    match homes(&order[..above], top) {
                        Some(at) => at[above - 1],
                        None => break,
                    }
                };
                let Some(room) = end.checked_sub(wanted).filter(|&r| r > 0) else { break };
                // the array ends at the next home down, within its alignment; or it is shortened to end there
                let count = if own <= room && (end - own) / 4 * 4 == wanted {
                    buffer.count
                } else if bare && room < own && room % buffer.unit() == 0 {
                    Some(room / buffer.unit())
                } else {
                    continue;
                };
                let array = Local { count, ..buffer.clone() };
                let mut laid = order.clone();
                laid.insert(above, &array);
                let Some(at) = homes(&laid, top) else { continue };
                // a narrow home the target reads must be a scalar of that width
                if !narrow.iter().all(|&(offset, width)| {
                    laid.iter().zip(&at).any(|(l, &h)| l.count.is_none() && h == offset && l.unit() == width || l.count.is_some() && h <= offset && offset < h + l.unit() * l.count.unwrap_or(1))
                }) {
                    continue;
                }
                let lines: Vec<String> = laid.iter().map(|l| declared(l)).collect();
                let child_body = edit(&text, &[(first, last, cs(&lines.join("\n    ")))]);
                let child = edit(source, &[(base, base + raw.len(), child_body)]);
                if child != source && !out.iter().any(|(_, c)| *c == child) {
                    out.push((count != buffer.count, child));
                }
            }
        }
    }
    // the buffer at its own length first: a shorter one is a guess the target can't refute
    out.sort_by_key(|(shorter, _)| *shorter);
    out.into_iter().take(LIMIT).map(|(_, child)| (cs(FAMILY), child)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_buffer_home_order.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_with_words_to_spare_loses_them_together() {
        let source = "void f(f32 x, Rec *r_in)\n{\n    u8 *p;\n    s32 ok;\n    Rec *r;\n    s32 off;\n    s16 i;\n    f32 m[16];\n    f32 q;\n    r = r_in;\n    r_in = 0;\n    q = x / r->k;\n    x = q * q;\n    p = g(r);\n    for (i = 0; i < 9; i += 1) {\n        off = i * 0x24;\n        ok = 0;\n        if (h(p + off)) { ok = 1; }\n        if (i == 0) {\n            f32 v = p[2] * x;\n            scale(m, v, v);\n        }\n        if (ok != 0) { h(p + off); }\n    }\n}\n";
        // two words above the buffer, the first spilled from an integer register
        let asm = "addiu $sp, $sp, -0x70\nsw $ra, 0x1C($sp)\nsw $v0, 0x6C($sp)\naddiu $s0, $sp, 0x28\n";
        let out: Vec<String> = fitted(&cs(source), &cs("f"), &cs(asm)).iter().map(|c| string(c)).collect();
        assert_eq!(out.len(), 1);
        let c = &out[0];
        assert!(c.contains("void f(f32 x, Rec *r)\n{\n    u8 *p;\n    f32 q;\n    f32 m[0x10];\n    s16 ok;\n    s16 i;\n    q = x / r->k;"), "{c}");
        assert!(c.contains("q = p[2] * x;\n            scale(m, q, q);") && c.contains("h(p + (i * 0x24))"), "{c}");
        // a frame with room for all of them is another program's
        assert!(fitted(&cs(source), &cs("f"), &cs(&asm.replace("-0x70", "-0x90"))).is_empty());
    }


    fn children(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const BITS: &str = "void f(void)\n{\n    s16 i;\n    u8 sp74[0x40];\n    s32 bit;\n    u8 r, g, b;\n    s16 x, y;\n\n    open(sp74);\n    i = 0;\n    do {\n        bit = 0x1F - i;\n        x = (i % 4) * 0xF;\n        y = (bit / 4) * 0xF + 0x14;\n        put(x, y, r, g, b);\n        put(x, y + 0xA, r, g, b);\n        i++;\n    } while (i < 0x20);\n}\n";
    const BITS_ASM: &str = "addiu $sp, $sp, -0xC0\naddiu $s0, $sp, 0x74\nsh $zero, 0xBA($sp)\nlh $s7, 0xBA($sp)\n";

    #[test]
    fn a_narrow_local_goes_and_the_rest_stand_above_the_buffer() {
        let out = children(BITS, BITS_ASM);
        let want = "    u8 r;\n    u8 g;\n    u8 b;\n    s16 i;\n    s16 x;\n    s32 bit;\n    u8 sp74[0x40];\n";
        let child = out.iter().find(|c| c.contains(want)).expect("the target's layout");
        // (orders that keep the buffer's length come before those that shorten it, and here they fill the list)
        assert!(out.len() == LIMIT && out.iter().all(|c| c.contains("sp74[0x40]")), "{out:?}");
        assert!(child.contains("put(x, ((s16) ((bit / 4) * 0xF + 0x14)), r, g, b);"), "{child}");
        assert!(child.contains("0x14)) + 0xA, r, g, b);") && !child.contains("y ="), "{child}");
        assert!(children(BITS, "addiu $sp, $sp, -0xC0\n").is_empty());
    }

    #[test]
    fn a_local_whose_operand_changes_is_kept() {
        let changed = BITS.replace("        put(x, y + 0xA, r, g, b);", "        bit--;\n        put(x, y + 0xA, r, g, b);");
        assert!(children(&changed, BITS_ASM).iter().all(|c| c.contains("y = (bit / 4)")));
        let called = BITS.replace("(bit / 4) * 0xF + 0x14", "next(bit)");
        assert!(children(&called, BITS_ASM).iter().all(|c| c.contains("y = next(bit);")));
    }

    #[test]
    fn a_call_buffer_is_shortened_to_the_homes_above_it() {
        let src = "void f(void *a) {\n    char sp48[0x10];\n    s32 t0;\n    s32 t1;\n    s32 t2;\n\n    print(sp48, \"%d\", 1);\n    t0 = g(sp48);\n}\n";
        let asm = "addiu $sp, $sp, -0x58\naddiu $a0, $sp, 0x48\naddiu $a2, $sp, 0x48\n";
        let out = children(src, asm);
        assert!(out.iter().any(|c| c.contains("{\n    s32 t0;\n    s32 t1;\n    char sp48[8];\n    s32 t2;\n\n    print(sp48, \"%d\", 1);")), "{out:?}");
        // an indexed buffer keeps its size
        assert!(children(&src.replace("g(sp48)", "sp48[9]"), asm).iter().all(|c| c.contains("sp48[0x10]")));
        // two stack addresses: which is the buffer's isn't known
        assert!(children(src, &format!("{asm}addiu $a1, $sp, 0x30\n")).is_empty());
    }
}
