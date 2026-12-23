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
    let taken = |w: &str| re(&format!(r"(?<!&)&\s*{w}\b")).search(body, 0).is_some_and(|m| m[0].is_some_and(|a| body[..a].iter().rev().find(|c| !c.is_whitespace()).is_none_or(|c| "(,=".contains(*c))));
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
