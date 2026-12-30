//! Rust-only repair: a loop whose byte offset or byte cursors step by one record's size over data symbols, written as a
//! counted loop over a record array declared at the lowest of those addresses:
//!
//! ```c
//! t = t * 0x28; off = t; i = 0;                  for (i = 0; i < n; i++) {
//! if (n > 0) while (1) { i += 1;                     if (D_80010000[t][i].m0 ...
//!     ... *(s32 *)((u8 *)&D_80010004 + off) ...  ->      ... D_80010000[t][i].m4 ...
//!     v = i < n; off += 8; if (!v) goto out; }   }
//! ```
//!
//! Every address in the loop is read as a linear sum (symbol + row * K + counter * S + constant), so an offset local, a
//! `row * K` term written any way (`(g + (g << 2)) << 5`) and pointer cursors at different biases from one symbol are
//! one case. The record's members come from the constants and the access types. A rule can't compute them. Cases: an
//! N64 racing game, KMC GCC 2.7.2 `-O2`: a guarded `while (1)` with a row term (125 -> 0), a `goto` loop with a global
//! row (442 -> 0) and two pointer cursors with an end pointer (330 -> 0).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re_m, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, ARRAYS],
    needs: &["source", "name"],
    order: 191,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stepped_offset_record_rows";
/// The fallback when the symbols don't make one record: an array for each, however its offset steps.
const ARRAYS: &str = "stepped_symbol_arrays";

type Text = Vec<char>;
/// Coefficient of each name; the constant is under "".
type Linear = BTreeMap<String, i64>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Each match as character positions and its groups.
fn all(text: &str, pattern: &str) -> Vec<(usize, usize, Vec<String>)> {
    let chars = cs(text);
    let pattern = re_m(pattern);
    finditer(&pattern, &chars, 0, chars.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(&chars, m, i))).collect()))
        .collect()
}

fn word(name: &str) -> String {
    format!(r"(?<![\w.>]){name}\b")
}

fn uses(text: &str, name: &str) -> usize {
    all(text, &word(name)).len()
}

fn cut(text: &str, spans: &[(usize, usize)]) -> String {
    let chars = cs(text);
    let mut spans = spans.to_vec();
    spans.sort();
    let (mut out, mut at) = (String::new(), 0);
    for (start, end) in spans {
        if start >= at {
            out.push_str(&s(&chars[at..start]));
            at = end;
        }
    }
    out.push_str(&s(&chars[at..]));
    out
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(['U', 'u', 'L', 'l']);
    t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())
}

fn size_of(ty: &str) -> Option<i64> {
    Some(match ty {
        _ if ty.ends_with('*') => 4,
        "u8" | "s8" | "char" | "M2C_UNK8" => 1,
        "u16" | "s16" | "M2C_UNK16" => 2,
        "s32" | "u32" | "int" | "f32" | "M2C_UNK" | "M2C_UNK32" => 4,
        "f64" | "s64" | "u64" => 8,
        _ => return None,
    })
}

fn tokens(text: &str) -> Option<Vec<String>> {
    let mut out = vec![];
    for (start, end, _) in all(text, r"[A-Za-z_]\w*|0[xX][0-9A-Fa-f]+[uUlL]*|\d+[uUlL]*|<<|\S") {
        out.push(s(&cs(text)[start..end]));
    }
    (!out.is_empty()).then_some(out)
}

/// `text` as a sum of names times constants. `known` gives a name's own sum; casts to a byte pointer, `s32` or `u32`
/// and `&` are dropped.
fn linear(text: &str, known: &BTreeMap<String, Linear>) -> Option<Linear> {
    let cast = re_m(r"\(\s*(?:(?:s8|u8|char)\s*\*|s32|u32|int)\s*\)");
    let chars = cs(text);
    let mut plain = String::new();
    let mut at = 0;
    for m in finditer(&cast, &chars, 0, chars.len()) {
        plain.push_str(&s(&chars[at..m[0].unwrap()]));
        at = m[1].unwrap();
    }
    plain.push_str(&s(&chars[at..]));
    let toks = tokens(&plain)?;
    let mut at = 0;
    let out = shifted(&toks, &mut at, known)?;
    (at == toks.len()).then_some(out)
}

fn constant(value: &Linear) -> Option<i64> {
    value.keys().all(|k| k.is_empty()).then(|| value.get("").copied().unwrap_or(0))
}

fn scale(value: Linear, by: i64) -> Linear {
    value.into_iter().map(|(k, v)| (k, v.wrapping_mul(by))).filter(|(_, v)| *v != 0).collect()
}

fn add(mut a: Linear, b: Linear, sign: i64) -> Linear {
    for (k, v) in b {
        *a.entry(k).or_insert(0) += sign * v;
    }
    a.retain(|_, v| *v != 0);
    a
}

fn shifted(t: &[String], at: &mut usize, known: &BTreeMap<String, Linear>) -> Option<Linear> {
    let mut value = summed(t, at, known)?;
    while t.get(*at).is_some_and(|x| x == "<<") {
        *at += 1;
        let by = constant(&summed(t, at, known)?).filter(|n| (0..31).contains(n))?;
        value = scale(value, 1 << by);
    }
    Some(value)
}

fn summed(t: &[String], at: &mut usize, known: &BTreeMap<String, Linear>) -> Option<Linear> {
    let mut value = product(t, at, known)?;
    while let Some(sign) = t.get(*at).and_then(|x| match x.as_str() {
        "+" => Some(1),
        "-" => Some(-1),
        _ => None,
    }) {
        *at += 1;
        value = add(value, product(t, at, known)?, sign);
    }
    Some(value)
}

fn product(t: &[String], at: &mut usize, known: &BTreeMap<String, Linear>) -> Option<Linear> {
    let mut value = atom(t, at, known)?;
    while t.get(*at).is_some_and(|x| x == "*") {
        *at += 1;
        let other = atom(t, at, known)?;
        value = match (constant(&value), constant(&other)) {
            (_, Some(n)) => scale(value, n),
            (Some(n), _) => scale(other, n),
            _ => return None,
        };
    }
    Some(value)
}

fn atom(t: &[String], at: &mut usize, known: &BTreeMap<String, Linear>) -> Option<Linear> {
    let token = t.get(*at)?.clone();
    *at += 1;
    match token.as_str() {
        "(" => {
            let value = shifted(t, at, known)?;
            (t.get(*at)? == ")").then(|| *at += 1)?;
            Some(value)
        }
        "&" => atom(t, at, known),
        "-" => Some(scale(atom(t, at, known)?, -1)),
        x if x.starts_with(|c: char| c.is_ascii_digit()) => {
            Some(number(x).filter(|n| *n != 0).map_or_else(Linear::new, |n| Linear::from([(String::new(), n)])))
        }
        x if x.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => {
            Some(known.get(x).cloned().unwrap_or_else(|| Linear::from([(x.to_string(), 1)])))
        }
        _ => None,
    }
}

fn symbol_address(name: &str) -> Option<i64> {
    let hex = name.strip_prefix("D_")?;
    (hex.len() == 8).then(|| i64::from_str_radix(hex, 16).ok()).flatten()
}

enum Bound {
    /// `i < bound`, the counter the loop already steps.
    Counter(String, String),
    /// A pointer cursor and the pointer it stops at.
    End(String, String),
}

struct Loop {
    /// What the new loop replaces, in the body.
    start: usize,
    end: usize,
    inner: String,
    bound: Bound,
    /// Written after the loop (`return;` of a `for (;;)`).
    after: String,
    /// The original tests at the bottom, so `do`/`while` says it too.
    bottom: bool,
}

/// The position after the block `{` at `open`.
fn block(chars: &[char], open: usize) -> Option<usize> {
    close(chars, open, '{', '}')
}

fn unbraced(text: &str) -> String {
    let t = text.trim();
    let chars = cs(t);
    if t.starts_with('{') && block(&chars, 0) == Some(chars.len()) {
        return s(&chars[1..chars.len() - 1]);
    }
    text.to_string()
}

/// Splits `inner` at the exit test ending it, `if (A >= B) return;` or `if (flag == 0) { goto out; }`.
fn last_exit(inner: &str) -> Option<(String, String, String)> {
    let found = all(
        inner,
        r"\bif\s*\(\s*((?:[^()]|\((?:[^()]|\([^()]*\))*\))+?)\s*\)\s*(?:\{\s*)?(break|return(?:\s+[^;{}]+)?|goto\s+[A-Za-z_]\w*)\s*;\s*(?:\}\s*)?\Z",
    );
    let (start, _, g) = found.first()?;
    Some((s(&cs(inner)[..*start]), g[0].clone(), g[1].clone()))
}

/// The loop found, when what it holds is one loop's body. Braces left open mean the test was in an arm the other ways
/// leave by (`if (hit) {..} else { step; goto loop; }`: a counted loop would go on past the hit), and a `continue`, or
/// a `break` in a `goto` loop, would reach the new loop.
fn find_loop(body: &str) -> Option<Loop> {
    let found = found_loop(body)?;
    let inner = found.inner.rsplit('\u{1}').next()?.trim();
    let (mut depth, mut lowest_after_first) = (0i64, i64::MAX);
    for (i, c) in inner.char_indices() {
        depth += i64::from(c == '{') - i64::from(c == '}');
        if depth < 0 {
            return None;
        }
        if i > 0 {
            lowest_after_first = lowest_after_first.min(depth);
        }
    }
    // a label's block may close after the test: its `{` leads the body and its `}` follows the loop
    let open_block = depth == 1 && inner.starts_with('{') && lowest_after_first >= 1 && s(&cs(body)[found.end..]).trim_start().starts_with('}');
    if depth != 0 && !open_block {
        return None;
    }
    let by_goto = found.bottom && !all(body, r"^[ \t]*do\s*(?=\{)").iter().any(|d| d.0 == found.start);
    if uses(inner, "continue") > 0 || by_goto && uses(inner, "break") > 0 {
        return None;
    }
    Some(found)
}

/// Whether `text` takes `symbol`'s address at every use: an array's name is one, a scalar's is its value.
fn by_address(before: &str, text: &str, symbol: &str) -> bool {
    !all(before, &format!(r"^extern[ \t]+[A-Za-z_][\w \t\*]*\b{symbol}[ \t]*\[")).is_empty()
        || all(text, &word(symbol)).len() == all(text, &format!(r"(?&)\s*{symbol}\b")).len()
}

fn found_loop(body: &str) -> Option<Loop> {
    let chars = cs(body);
    // `L: ... if (i < n) goto L;`
    let back = all(body, r"^[ \t]*if\s*\(\s*([A-Za-z_]\w*)\s*(?:<|!=)\s*(\w+)\s*\)\s*(?:\{\s*goto\s+([A-Za-z_]\w*)\s*;\s*\}|goto\s+([A-Za-z_]\w*)\s*;)");
    for (start, end, g) in &back {
        let mut g = g.clone();
        if g[2].is_empty() {
            g[2] = g[3].clone();
        }
        let label = all(body, &format!(r"^[ \t]*{}\s*:", g[2]));
        if let Some(label) = label.first().filter(|l| l.0 < *start) {
            if all(body, &format!(r"\bgoto\s+{}\b", g[2])).len() == 1 {
                // The label's block may close after the test or before it.
                let inner = unbraced(&s(&chars[label.1..*start]));
                return Some(Loop { start: label.0, end: *end, inner, bound: Bound::Counter(g[0].clone(), g[1].clone()), after: String::new(), bottom: true });
            }
        }
    }
    // `do { ... } while (i < n);` and `while ((s32) p < (s32) end);`
    for (start, end, _) in all(body, r"^[ \t]*do\s*(?=\{)") {
        let _ = start;
        let Some(closing) = block(&chars, end) else { continue };
        let tail = s(&chars[closing..]);
        let test = all(&tail, r"\A\s*while\s*\(\s*(?:\(\s*(?:s32|u32)\s*\)\s*)?([A-Za-z_]\w*)\s*(<|!=)\s*(?:\(\s*(?:s32|u32)\s*\)\s*)?(\w+)\s*\)\s*;");
        let Some((_, test_end, g)) = test.first() else { continue };
        let pointer = !all(body, &format!(r"^[ \t]*{}\s*=\s*\([^;]*;", g[2])).is_empty();
        let bound = if pointer { Bound::End(g[0].clone(), g[2].clone()) } else { Bound::Counter(g[0].clone(), g[2].clone()) };
        return Some(Loop { start, end: closing + test_end, inner: s(&chars[end + 1..closing - 1]), bound, after: String::new(), bottom: true });
    }
    // `for (;;)` or `while (1)` left by a last test.
    let forever = all(body, r"^[ \t]*(?:for\s*\(\s*;\s*;\s*\)|while\s*\(\s*1\s*\))\s*(?=\{)");
    let [(start, open, _)] = forever.as_slice() else { return None };
    let closing = block(&chars, *open)?;
    let (rest, test, exit) = last_exit(&s(&chars[*open + 1..closing - 1]))?;
    if let Some(g) = all(&test, r"\A(?:\(\s*(?:s32|u32)\s*\)\s*)?([A-Za-z_]\w*)\s*>=\s*(?:\(\s*(?:s32|u32)\s*\)\s*)?([A-Za-z_]\w*)\Z").first() {
        let after = if exit.starts_with("return ") { format!("{exit};") } else if exit.starts_with("goto") { return None } else { String::new() };
        return Some(Loop { start: *start, end: closing, inner: rest, bound: Bound::End(g.2[0].clone(), g.2[1].clone()), after, bottom: false });
    }
    // `flag = i < n; ... if (flag == 0) goto out;` inside `if (n > 0) { ... }`, `out:` right after it.
    let flag = all(&test, r"\A(?:([A-Za-z_]\w*)\s*==\s*0|!\s*([A-Za-z_]\w*))\Z");
    let flag = flag.first().map(|f| format!("{}{}", f.2[0], f.2[1]))?;
    let out = exit.strip_prefix("goto")?.trim().to_string();
    let set = all(&rest, &format!(r"^[ \t]*{flag}\s*=\s*([A-Za-z_]\w*)\s*<\s*(\w+)\s*;[ \t]*\r?\n?"));
    let [(set_start, set_end, g)] = set.as_slice() else { return None };
    let (counter, bound) = (g[0].clone(), g[1].clone());
    if uses(&body, &flag) != 3 || all(body, &format!(r"\bgoto\s+{out}\b")).len() != 1 {
        return None;
    }
    let guards = all(body, &format!(r"^[ \t]*if\s*\(\s*{bound}\s*>\s*0\s*\)\s*(?=\{{)"));
    let [(guard_start, guard_open, _)] = guards.as_slice() else { return None };
    let guard_close = block(&chars, *guard_open)?;
    if !(*guard_open < *start && closing < guard_close) || !s(&chars[closing..guard_close - 1]).trim().is_empty() {
        return None;
    }
    let label = all(&s(&chars[guard_close..]), &format!(r"\A\s*{out}\s*:"));
    let label_end = label.first()?.1;
    // What the guard does before the loop stays in the text before it.
    let pre = s(&chars[*guard_open + 1..*start]);
    let inner = cut(&rest, &[(*set_start, *set_end)]);
    let inner = format!("\u{1}{}\u{1}{inner}", pre.trim_end());
    Some(Loop { start: *guard_start, end: guard_close + label_end, inner, bound: Bound::Counter(counter, bound), after: String::new(), bottom: false })
}

struct Access {
    start: usize,
    end: usize,
    ty: String,
    address: Linear,
    cursor: Vec<String>,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out = build(source, name).unwrap_or_default();
    out.extend(arrays(source, name).unwrap_or_default());
    out
}

/// A symbol one loop indexes: its own element size and the types read at each offset in it.
struct Column {
    stride: i64,
    declared: String,
    members: BTreeMap<i64, String>,
}

struct Use {
    start: usize,
    end: usize,
    symbol: String,
    offset: i64,
    /// Empty where only the address is taken.
    ty: String,
}

/// The `stepped_symbol_arrays` children (at most two): every symbol reached through a stepped offset or byte cursor is
/// an array of elements as wide as that step, subscripted by the counter. Offsets of different steps may share a loop,
/// and the symbols need no address in their names. Case: an N64 racing game, KMC GCC 2.7.2 `-O2 -g`, steps 6 and 4
/// beside one counter (3080 -> 80, then the two stores swapped match).
fn arrays(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let part = view(source, name)?;
    let (lo, hi) = (part.opening + 1, part.end);
    let body = s(&source[lo..hi]);
    let before = s(&source[..part.opening]);
    let found = find_loop(&body)?;
    let Bound::Counter(counter, limit) = &found.bound else { return None };
    // The guarded forever form carries the guard's statements; the record path handles it.
    if found.inner.starts_with('\u{1}') {
        return None;
    }
    let chars = cs(&body);
    let mut head = s(&chars[..found.start]);
    let mut inner = found.inner.clone();
    let mut tail = s(&chars[found.end..]);

    let step = r"^[ \t]*(?:\(\s*(?:s8|u8|char)\s*\*\s*\)\s*)?([A-Za-z_]\w*)\s*(?:\+=\s*(0x[0-9A-Fa-f]+|\d+)|\+\+)\s*;[ \t]*\r?\n?";
    let mut steps: BTreeMap<String, Vec<(usize, usize, i64)>> = BTreeMap::new();
    for (start, end, g) in all(&inner, step) {
        let amount = if g[1].is_empty() { 1 } else { number(&g[1])? };
        steps.entry(g[0].clone()).or_default().push((start, end, amount));
    }
    let [(count_start, count_end, 1)] = steps.remove(counter)?[..] else { return None };
    // A step per arm of one if/else is one step a turn.
    for list in steps.values() {
        match list.as_slice() {
            [_] => {}
            [a, b] if a.2 == b.2 && !all(&s(&cs(&inner)[a.1..b.0]), r"\}\s*else\s*\{").is_empty() => {}
            _ => return None,
        }
    }
    let declared = |symbol: &str| -> Option<(String, bool)> {
        let d = all(&before, &format!(r"^extern[ \t]+([A-Za-z_]\w*)[ \t]+{symbol}[ \t]*(\[[^\]\n]*\])?[ \t]*;"));
        d.first().map(|d| (d.2[0].clone(), !d.2[1].is_empty()))
    };
    let plain = |ty: &str| if ty.starts_with("M2C_UNK") { ty.replace("M2C_UNK32", "s32").replace("M2C_UNK16", "s16").replace("M2C_UNK8", "s8").replace("M2C_UNK", "s32") } else { ty.to_string() };

    // Offsets start at zero; byte cursors start at a symbol.
    let mut offsets: Vec<(String, i64)> = vec![];
    let mut cursors: Vec<(String, i64, String)> = vec![];
    let mut inits: Vec<(usize, usize)> = vec![];
    for (v, list) in &steps {
        let init = all(&head, &format!(r"^[ \t]*{v}\s*=(?!=)\s*(?:\(\s*(?:s8|u8|char|void)\s*\*\s*\)\s*)?(0|&?\s*[A-Za-z_]\w*)\s*;[ \t]*\r?\n?"));
        let Some((a, b, g)) = init.last() else { continue };
        inits.push((*a, *b));
        let value = g[0].trim_start_matches('&').trim();
        if value == "0" {
            offsets.push((v.clone(), list[0].2));
        } else {
            let (_, array) = declared(value)?;
            if !array && !g[0].starts_with('&') {
                return None;
            }
            cursors.push((v.clone(), list[0].2, value.to_string()));
        }
    }
    if offsets.is_empty() && cursors.is_empty() {
        return None;
    }

    let mut uses_of: Vec<Use> = vec![];
    let mut columns: BTreeMap<String, Column> = BTreeMap::new();
    let cast = r"\(\s*(?:s8|u8|char)\s*\*\s*\)\s*";
    let ty = r"(?:volatile\s+)?([A-Za-z_]\w*(?:\s*\*+)?)\s*\*";
    for (v, stride) in &offsets {
        let sum = format!(r"(?:{cast})?(&\s*)?\b([A-Za-z_]\w*)\s*\+\s*{v}\b");
        // `*((T *)((s8 *)&S + v))`, `*(T *)((s8 *)&S + v)`, `*(&S + v)`, then the bare address.
        let forms = [
            (format!(r"\*\s*\(\s*\(\s*{ty}\s*\)\s*\(\s*{sum}\s*\)\s*\)"), 0),
            (format!(r"\*\s*\(\s*{ty}\s*\)\s*\(\s*{sum}\s*\)"), 0),
            (format!(r"\*\s*\(\s*{sum}\s*\)"), 1),
            (sum.clone(), 2),
        ];
        for (pattern, kind) in &forms {
            for (start, end, g) in all(&inner, pattern) {
                if uses_of.iter().any(|u| start < u.end && u.start < end) {
                    continue;
                }
                let (access, symbol) = match kind {
                    0 => (plain(&g[0].replace(' ', "")), g[2].clone()),
                    _ => (String::new(), g[1].clone()),
                };
                let (element, array) = declared(&symbol)?;
                // m2c's `&S + v` over an unknown symbol counts bytes; a typed scalar's would count elements.
                let by_address = if *kind == 0 { !g[1].is_empty() } else { !g[0].is_empty() };
                // without `&`, a scalar's name is the pointer it holds, not where it is
                if !by_address && !array {
                    return None;
                }
                let bytes = size_of(&element) == Some(1);
                let access = if *kind == 1 {
                    if !(element.starts_with("M2C_UNK") || (bytes && array && !by_address)) {
                        return None;
                    }
                    // m2c's `char` is an unknown byte; what reads it as signed casts it.
                    if element == "char" { "u8".to_string() } else { plain(&element) }
                } else {
                    access
                };
                if *kind != 0 && !element.starts_with("M2C_UNK") && !(bytes && array) {
                    return None;
                }
                let column = columns.entry(symbol.clone()).or_insert(Column { stride: *stride, declared: plain(&element), members: BTreeMap::new() });
                if column.stride != *stride {
                    return None;
                }
                if !access.is_empty() {
                    column.members.entry(0).or_insert_with(|| access.clone());
                }
                uses_of.push(Use { start, end, symbol, offset: 0, ty: access });
            }
        }
    }
    for (v, stride, symbol) in &cursors {
        let (element, _) = declared(symbol)?;
        for (start, end, g) in all(&inner, &format!(r"\bM2C_FIELD\(\s*{v}\s*,\s*{ty}\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)")) {
            let (access, offset) = (plain(&g[0].replace(' ', "")), number(&g[1])?);
            let column = columns.entry(symbol.clone()).or_insert(Column { stride: *stride, declared: plain(&element), members: BTreeMap::new() });
            if column.stride != *stride {
                return None;
            }
            // A cursor member outranks the offset reads' type at the same place.
            column.members.insert(offset, access.clone());
            uses_of.push(Use { start, end, symbol: symbol.clone(), offset, ty: access });
        }
    }
    if uses_of.is_empty() {
        return None;
    }

    let mut types: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for (symbol, column) in &mut columns {
        if column.declared == "char" {
            column.declared = "u8".into();
        }
        if column.members.is_empty() {
            column.members.insert(0, column.declared.clone());
        }
        let first = column.members.get(&0).cloned();
        if let (1, Some(only)) = (column.members.len(), first) {
            if size_of(&only)? == column.stride {
                types.insert(symbol.clone(), (format!("extern {only} {symbol}[];"), true));
                continue;
            }
        }
        let (mut fields, mut size) = (vec![], 0);
        for (offset, ty) in &column.members {
            let width = size_of(ty)?;
            if *offset < size || offset % width != 0 || column.stride % width != 0 {
                return None;
            }
            if *offset > size {
                fields.push(format!("u8 pad{size:X}[{:#x}];", offset - size));
            }
            fields.push(format!("{ty} m{offset:X};"));
            size = offset + width;
        }
        if size > column.stride {
            return None;
        }
        if size < column.stride {
            fields.push(format!("u8 pad{size:X}[{:#x}];", column.stride - size));
        }
        let record = format!("Rec_{symbol}");
        types.insert(symbol.clone(), (format!("typedef struct {{ {} }} {record};\nextern {record} {symbol}[];", fields.join(" ")), false));
    }

    // Replace from the back, moving the step lines that follow each use.
    let mut drops: Vec<(usize, usize)> = steps
        .iter()
        .filter(|(v, _)| offsets.iter().any(|x| x.0 == **v) || cursors.iter().any(|x| x.0 == **v))
        .flat_map(|(_, list)| list.iter().map(|x| (x.0, x.1)))
        .chain([(count_start, count_end)])
        .collect();
    drops.sort();
    uses_of.sort_by_key(|u| u.start);
    for u in uses_of.iter().rev() {
        let column = &columns[&u.symbol];
        let element = format!("{}[{counter}]", u.symbol);
        let member = if types[&u.symbol].1 { element.clone() } else { format!("{element}.m{:X}", u.offset) };
        let text = if u.ty.is_empty() {
            format!("(void *) &{element}")
        } else if column.members.get(&u.offset) == Some(&u.ty) {
            member
        } else {
            format!("*({} *)&{member}", u.ty)
        };
        let delta = cs(&text).len() as isize - (u.end - u.start) as isize;
        for d in &mut drops {
            if d.0 >= u.end {
                *d = ((d.0 as isize + delta) as usize, (d.1 as isize + delta) as usize);
            }
        }
        let now = cs(&inner);
        inner = format!("{}{text}{}", s(&now[..u.start]), s(&now[u.end..]));
    }
    inner = cut(&inner, &drops);
    head = cut(&head, &inits);
    let zero = all(&head, &format!(r"^[ \t]*{counter}\s*=\s*0\s*;[ \t]*\r?\n?"));
    let [(a, b, _)] = zero.as_slice() else { return None };
    head = cut(&head, &[(*a, *b)]);

    // `if (n > 0) {` around nothing but the loop is the loop's own test.
    let guard = all(&head, &format!(r"^[ \t]*if\s*\(\s*(?:{limit}\s*>\s*0|0\s*<\s*{limit})\s*\)\s*\{{\s*\Z"));
    if let (Some(g), Some(rest)) = (guard.first(), tail.trim_start().strip_prefix('}')) {
        head = s(&cs(&head)[..g.0]);
        tail = rest.to_string();
    }
    for v in offsets.iter().map(|x| &x.0).chain(cursors.iter().map(|x| &x.0)) {
        let lines: Vec<(usize, usize)> = all(&head, &format!(r"^[ \t]*[A-Za-z_]\w*[ \t]*\**[ \t]*{v}\s*;[ \t]*\r?\n")).iter().map(|x| (x.0, x.1)).collect();
        head = cut(&head, &lines);
        if uses(&head, v) + uses(&inner, v) + uses(&tail, v) > 0 {
            return None;
        }
    }
    // A symbol's other readers may only take its address.
    let rest = format!("{head}\n{inner}\n{tail}");
    for symbol in columns.keys() {
        if all(&rest, &format!(r"(?<![&\w.>]){symbol}\b(?!\s*\[)")).len() > 0 {
            return None;
        }
    }

    let mut spans: Vec<(usize, usize, String)> = vec![];
    for (symbol, (declaration, _)) in &types {
        let old = all(&before, &format!(r"^extern[ \t]+[A-Za-z_]\w*[ \t\*]+{symbol}[ \t]*(?:\[[^\]\n]*\])*[ \t]*;"));
        let [(a, b, _)] = old.as_slice() else { return None };
        spans.push((*a, *b, declaration.clone()));
    }
    spans.sort();
    let indent: String = chars[found.start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    let inner = inner.trim_start_matches(['\n', '\r']).trim_end();
    let tail = tail.trim_start_matches(['\n', '\r']);
    let loops = [
        format!("{indent}for ({counter} = 0; {counter} < {limit}; {counter}++) {{\n{inner}\n{indent}}}\n"),
        format!("{indent}{counter} = 0;\n{indent}if ({limit} > 0) {{\n{indent}    do {{\n{inner}\n{indent}        {counter}++;\n{indent}    }} while ({counter} < {limit});\n{indent}}}\n"),
    ];
    let out = loops
        .iter()
        .map(|text| {
            let new_body = format!("{}\n{text}{tail}", head.trim_end());
            let mut edits: Vec<Edit> = vec![(lo, hi, cs(&new_body))];
            edits.extend(spans.iter().map(|(a, b, t)| (*a, *b, cs(t))));
            (cs(ARRAYS), edit(source, &edits))
        })
        .collect();
    Some(out)
}

fn build(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let part = view(source, name)?;
    let (lo, hi) = (part.opening + 1, part.end);
    let body = s(&source[lo..hi]);
    let found = find_loop(&body)?;
    let chars = cs(&body);
    // The guard's own statements run before the loop.
    let (pre, mut inner) = match found.inner.strip_prefix('\u{1}') {
        Some(rest) => rest.split_once('\u{1}').map(|(a, b)| (a.to_string(), b.to_string()))?,
        None => (String::new(), found.inner.clone()),
    };
    let mut head = format!("{}{pre}\n", s(&chars[..found.start]));
    let tail = s(&chars[found.end..]);

    // Steps: `v += K;`, `v++;`, `(s8 *)v += K;`.
    let step = r"^[ \t]*(\(\s*(?:s8|u8|char)\s*\*\s*\)\s*)?([A-Za-z_]\w*)\s*(?:\+=\s*(0x[0-9A-Fa-f]+|\d+)|\+\+)\s*;[ \t]*\r?\n?";
    let mut steps: BTreeMap<String, (i64, bool, usize, usize)> = BTreeMap::new();
    for (start, end, g) in all(&inner, step) {
        let amount = if g[2].is_empty() { 1 } else { number(&g[2])? };
        if steps.insert(g[1].clone(), (amount, !g[0].is_empty(), start, end)).is_some() {
            return None;
        }
    }
    let pointer = |v: &str| -> Option<i64> {
        let d = all(&body, &format!(r"^[ \t]*([A-Za-z_]\w*)\s*\*\s*{v}\s*;"));
        d.first().and_then(|d| size_of(&d.2[0]))
    };
    let counter = match &found.bound {
        Bound::Counter(c, _) => {
            steps.get(c).filter(|x| x.0 == 1)?;
            if uses(&inner, c) != 1 {
                return None;
            }
            Some(c.clone())
        }
        Bound::End(..) => None,
    };
    let index = counter.clone().unwrap_or_else(|| if uses(&body, "i") == 0 { "i".into() } else { "record_i".into() });
    let mut strides: Vec<i64> = vec![];
    let mut cursors: Vec<String> = vec![];
    for (v, (amount, bytes, _, _)) in &steps {
        if Some(v) == counter.as_ref() {
            continue;
        }
        let element = if *bytes { 1 } else { pointer(v).unwrap_or(1) };
        strides.push(amount * element);
        cursors.push(v.clone());
    }
    let stride = *strides.first()?;
    if stride < 2 || strides.iter().any(|x| *x != stride) {
        return None;
    }

    // Each cursor's value before the loop, and a `row = row * K;` it was taken from.
    let mut known: BTreeMap<String, Linear> = BTreeMap::new();
    let mut drop_head: Vec<(usize, usize)> = vec![];
    let init_of = |v: &str| -> Option<(usize, usize, String)> {
        let found = all(&head, &format!(r"^[ \t]*{v}\s*=(?!=)\s*([^;{{}}]+);[ \t]*\r?\n?"));
        found.last().map(|(a, b, g)| (*a, *b, g[0].clone()))
    };
    let start_of = |v: &str, drop: &mut Vec<(usize, usize)>| -> Option<Linear> {
        let (a, b, text) = init_of(v)?;
        drop.push((a, b));
        let mut value = linear(&text, &BTreeMap::new())?;
        let names: Vec<String> = value.keys().filter(|k| !k.is_empty() && symbol_address(k).is_none()).cloned().collect();
        for t in names {
            let Some((a2, b2, text)) = init_of(&t) else { continue };
            let scaled = linear(&text, &BTreeMap::new())?;
            // `t = t * K;` whose only reader is this cursor.
            if b2 <= a && scaled.len() == 1 && scaled.contains_key(&t) && uses(&s(&cs(&head)[b2..]), &t) == 1 && uses(&inner, &t) == 0 && uses(&tail, &t) == 0 {
                drop.push((a2, b2));
                let by = scaled[&t];
                let coefficient = value.get(&t).copied().unwrap_or(0);
                value.insert(t.clone(), coefficient * by);
            }
        }
        Some(value)
    };
    for v in &cursors {
        let mut value = start_of(v, &mut drop_head)?;
        *value.entry(index.clone()).or_insert(0) += stride;
        known.insert(v.clone(), value);
    }
    let stop = match &found.bound {
        Bound::End(_, end) => Some(start_of(end, &mut vec![])?),
        Bound::Counter(..) => None,
    };
    // `t = cursor + row * K;` inside the loop.
    let mut temps: Vec<String> = vec![];
    let mut drop_inner: Vec<(usize, usize)> = steps.values().map(|x| (x.2, x.3)).collect();
    for (start, end, g) in all(&inner, r"^[ \t]*([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}]+);[ \t]*\r?\n?") {
        let Some(value) = linear(&g[1], &known) else { continue };
        if value.get(&index) == Some(&stride) && !temps.contains(&g[0]) && !cursors.contains(&g[0]) {
            temps.push(g[0].clone());
            known.insert(g[0].clone(), value);
            drop_inner.push((start, end));
        }
    }

    // `M2C_FIELD(cursor, T *, K)` as the cast it stands for.
    let inner_chars = cs(&inner);
    let mut accesses: Vec<Access> = vec![];
    for (start, end, g) in all(&inner, r"\*\s*\(\s*(?:volatile\s+)?([A-Za-z_]\w*(?:\s*\*+)?)\s*\*\s*\)\s*(?=[\w(])") {
        let _ = start;
        let _ = &g;
        let operand_end = if inner_chars.get(end) == Some(&'(') {
            close(&inner_chars, end, '(', ')')?
        } else {
            end + inner_chars[end..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').count()
        };
        let operand = s(&inner_chars[end..operand_end]);
        let through: Vec<String> = cursors.iter().chain(&temps).filter(|v| uses(&operand, v) > 0).cloned().collect();
        if through.is_empty() {
            continue;
        }
        accesses.push(Access { start, end: operand_end, ty: g[0].replace(' ', ""), address: linear(&operand, &known)?, cursor: through });
    }
    for (start, end, g) in all(&inner, r"\bM2C_FIELD\(\s*([A-Za-z_]\w*)\s*,\s*([A-Za-z_]\w*(?:\s*\*+)?)\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)") {
        if !cursors.contains(&g[0]) {
            continue;
        }
        let mut address = known.get(&g[0])?.clone();
        *address.entry(String::new()).or_insert(0) += number(&g[2])?;
        accesses.push(Access { start, end, ty: g[1].replace(' ', ""), address, cursor: vec![g[0].clone()] });
    }
    if accesses.is_empty() {
        return None;
    }
    accesses.sort_by_key(|a| a.start);

    // A cursor is stepped only after its last use, so every access sees this turn's value.
    for a in &accesses {
        if a.cursor.iter().any(|v| steps.get(v).is_some_and(|x| x.2 < a.start)) {
            return None;
        }
    }

    // Every address: one symbol, at most one row, the counter times the stride, a constant.
    let mut at: Vec<(i64, String)> = vec![];
    let mut row: Option<Option<(String, i64)>> = None;
    for a in &accesses {
        let mut symbol = None;
        let mut here = None;
        for (k, v) in &a.address {
            if k.is_empty() || *k == index {
                continue;
            }
            if symbol_address(k).is_some() && *v == 1 && symbol.is_none() {
                symbol = Some(k.clone());
            } else if *v > 0 && *v % stride == 0 && *v > stride && here.is_none() {
                here = Some((k.clone(), *v / stride));
            } else {
                return None;
            }
        }
        if a.address.get(&index) != Some(&stride) || *row.get_or_insert_with(|| here.clone()) != here {
            return None;
        }
        let symbol = symbol?;
        at.push((symbol_address(&symbol)? + a.address.get("").copied().unwrap_or(0), symbol));
    }
    let row = row?;
    let before = s(&source[..part.opening]);
    if at.iter().any(|(_, symbol)| !by_address(&before, &body, symbol)) {
        return None;
    }
    let base = at.iter().map(|x| x.0).min()?;
    let base_name = at.iter().map(|x| x.1.clone()).find(|n| symbol_address(n) == Some(base)).unwrap_or_else(|| format!("D_{base:08X}"));
    let mut members: BTreeMap<i64, String> = BTreeMap::new();
    for (a, (address, _)) in accesses.iter().zip(&at) {
        members.entry(address - base).or_insert_with(|| a.ty.clone());
    }
    let (mut fields, mut size, mut align) = (vec![], 0, 1);
    for (offset, ty) in &members {
        let width = size_of(ty)?;
        if *offset < size || offset % width != 0 {
            return None;
        }
        if *offset > size {
            fields.push(format!("u8 pad{size:X}[{:#x}];", offset - size));
        }
        let spaced = if ty.ends_with('*') { format!("{} {}", ty.trim_end_matches('*'), "*".repeat(ty.matches('*').count())) } else { format!("{ty} ") };
        fields.push(format!("{spaced}m{offset:X};"));
        size = offset + width;
        align = align.max(width);
    }
    if size > stride || stride % align != 0 {
        return None;
    }
    if size < stride {
        fields.push(format!("u8 pad{size:X}[{:#x}];", stride - size));
    }

    let element = match &row {
        Some((row, _)) => format!("{base_name}[{row}][{index}]"),
        None => format!("{base_name}[{index}]"),
    };
    for (a, (address, _)) in accesses.iter().zip(&at).rev() {
        let offset = address - base;
        let member = &members[&offset];
        let text = if *member == a.ty { format!("{element}.m{offset:X}") } else { format!("*({} *)&{element}.m{offset:X}", a.ty) };
        // Spans of accesses and of dropped lines never overlap: a dropped line holds no access.
        for d in &mut drop_inner {
            let delta = cs(&text).len() as isize - (a.end - a.start) as isize;
            if d.0 >= a.end {
                *d = ((d.0 as isize + delta) as usize, (d.1 as isize + delta) as usize);
            }
        }
        let now = cs(&inner);
        inner = format!("{}{text}{}", s(&now[..a.start]), s(&now[a.end..]));
    }
    inner = cut(&inner, &drop_inner);
    head = cut(&head, &drop_head);

    // The bound of the new loop, and the counter's start.
    let limit = match &found.bound {
        Bound::Counter(c, bound) => {
            let init = all(&head, &format!(r"^[ \t]*{c}\s*=\s*0\s*;[ \t]*\r?\n?"));
            let [(a, b, _)] = init.as_slice() else { return None };
            head = cut(&head, &[(*a, *b)]);
            bound.clone()
        }
        Bound::End(p, end) => {
            // `known` holds the cursor as start + stride * i.
            let mut length = add(stop?, known.get(p)?.clone(), -1);
            length.remove(&index);
            let bytes = constant(&length)?;
            if bytes <= 0 || bytes % stride != 0 {
                return None;
            }
            let init = all(&head, &format!(r"^[ \t]*{end}\s*=(?!=)\s*[^;{{}}]+;[ \t]*\r?\n?"));
            head = cut(&head, &[(init.last()?.0, init.last()?.1)]);
            (bytes / stride).to_string()
        }
    };

    // Nothing may still name a cursor, temporary or end pointer; their declarations go.
    let mut gone: Vec<String> = cursors.iter().chain(&temps).cloned().collect();
    match &found.bound {
        Bound::End(_, end) => gone.push(end.clone()),
        Bound::Counter(..) => {
            let flags = all(&head, r"^[ \t]*[A-Za-z_]\w*\s+((?:var_v|flag)\w*)\s*;");
            for (_, _, g) in flags {
                if uses(&head, &g[0]) == 1 && uses(&inner, &g[0]) == 0 && uses(&tail, &g[0]) == 0 {
                    gone.push(g[0].clone());
                }
            }
        }
    }
    let mut tail = tail;
    for v in &gone {
        let declaration = format!(r"^[ \t]*[A-Za-z_]\w*[ \t]*\**[ \t]*{v}\s*;[ \t]*\r?\n");
        let lines: Vec<(usize, usize)> = all(&head, &declaration).iter().map(|x| (x.0, x.1)).collect();
        head = cut(&head, &lines);
        if uses(&head, v) + uses(&inner, v) + uses(&tail, v) > 0 {
            return None;
        }
    }
    // m2c's frame scaffold: a real loop sets its own frame.
    let scaffold = all(&head, r"^[ \t]*(?:u8|s8|s32|char)\s+(__(?:repair_frame|frame_pad)\w*)\s*(?:\[\s*\w+\s*\])?\s*;[ \t]*\r?\n");
    let unused: Vec<(usize, usize)> =
        scaffold.iter().filter(|x| uses(&head, &x.2[0]) == 1 && uses(&inner, &x.2[0]) + uses(&tail, &x.2[0]) == 0).map(|x| (x.0, x.1)).collect();
    head = cut(&head, &unused);
    if counter.is_none() {
        let declarations = all(&head, r"\A(?:[ \t]*\r?\n|[ \t]*[A-Za-z_]\w*[ \t\*]+[A-Za-z_]\w*(?:\[\w*\])?\s*;[ \t]*\r?\n)*");
        let after = declarations.first().map_or(0, |d| d.1);
        let now = cs(&head);
        head = format!("{}    s32 {index};\n{}", s(&now[..after]), s(&now[after..]));
    }
    tail = tail.trim_start_matches(['\n', '\r']).to_string();

    // The record and its array replace the symbols' declarations.
    let record = format!("Rec_{base_name}");
    let columns = row.as_ref().map(|r| format!("[{}]", r.1)).unwrap_or_default();
    let declaration = format!("typedef struct {{ {} }} {record};\nextern {record} {base_name}[]{columns};", fields.join(" "));
    let mut symbols: Vec<String> = at.iter().map(|x| x.1.clone()).collect();
    if let Bound::End(..) = found.bound {
        for d in all(&body, r"\b(D_[0-9A-Fa-f]{8})\b") {
            symbols.push(d.2[0].clone());
        }
    }
    symbols.sort();
    symbols.dedup();
    let before = s(&source[..part.opening]);
    let mut spans: Vec<(usize, usize, String)> = vec![];
    for symbol in &symbols {
        for (a, b, _) in all(&before, &format!(r"^extern[ \t]+[A-Za-z_]\w*[ \t\*]+{symbol}[ \t]*(?:\[[^\]\n]*\])*[ \t]*;")) {
            spans.push((a, b, String::new()));
        }
    }
    spans.sort();
    match spans.first_mut() {
        Some(first) => first.2 = declaration.clone(),
        None => {
            let definition = all(&before, &format!(r"^[^\n;{{}}]*\b{}\s*\(", s(name)));
            let at = definition.last()?.0;
            spans.push((at, at, format!("{declaration}\n")));
        }
    }

    let indent: String = chars[found.start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    let inner = inner.trim_start_matches(['\n', '\r']).trim_end();
    let after = if found.after.is_empty() { String::new() } else { format!("\n{indent}{}", found.after) };
    let condition = format!("{index} < {limit}");
    let mut loops = vec![format!("{indent}for ({index} = 0; {condition}; {index}++) {{\n{inner}\n{indent}}}{after}\n")];
    if found.bottom {
        loops.push(format!("{indent}{index} = 0;\n{indent}do {{\n{inner}\n{indent}    {index}++;\n{indent}}} while ({condition});{after}\n"));
    }
    // After a guarded loop m2c returns the counter where the target returns zero (it reused the register).
    let returned = all(&tail, &format!(r"\A[ \t]*return\s+{index}\s*;"));
    let mut bodies: Vec<(String, &str)> = loops.iter().map(|x| (x.clone(), tail.as_str())).collect();
    let zero = returned.first().map(|r| format!("{indent}return 0;{}", s(&cs(&tail)[r.1..])));
    if let (false, Some(zero)) = (found.bottom, &zero) {
        bodies.push((loops[0].clone(), zero.as_str()));
    }
    let mut out = vec![];
    for (text, tail) in bodies {
        let new_body = format!("{}\n{text}{tail}", head.trim_end());
        // A symbol still named would have lost its declaration.
        if symbols.iter().any(|x| *x != base_name && uses(&new_body, x) > 0) {
            return None;
        }
        let mut edits: Vec<Edit> = vec![(lo, hi, cs(&new_body))];
        edits.extend(spans.iter().map(|(a, b, t)| (*a, *b, cs(t))));
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_offset_record_rows.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|x| s(&x.1)).collect()
    }

    #[test]
    fn a_guarded_forever_loop_over_a_scaled_row() {
        let src = "extern M2C_UNK D_80010000;\nextern M2C_UNK D_80010004;\nextern s32 gCount;\n\ns32 f(s32 key, s32 row) {\n    u8 __repair_frame[8];\n    s32 n;\n    s32 var_v0;\n    s32 off;\n    int t;\n\n    t = row;\n    n = 0;\n    if (gCount > 0) {\n        t = t * 0x28;\n        off = t;\n        while (1) {\n            n += 1;\n            if ((key >= *(s32 *)((u8 *)&D_80010000 + off)) && (*(s32 *)((u8 *)&D_80010004 + off) >= key)) {\n                return 1;\n            }\n            var_v0 = n < gCount;\n            off += 8;\n            if (var_v0 == 0) {\n                goto out;\n            }\n        }\n    }\nout:\n    return 0;\n}\n";
        let src = src.replace("out:\n    return 0;", "out:\n    return n;");
        let out = children(&src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("return n;") && out[1].contains("    return 0;"), "{}", out[1]);
        let text = &out[0];
        assert!(text.contains("typedef struct { s32 m0; s32 m4; } Rec_D_80010000;\nextern Rec_D_80010000 D_80010000[][5];"), "{text}");
        assert!(text.contains("for (n = 0; n < gCount; n++) {"), "{text}");
        assert!(text.contains("key >= D_80010000[t][n].m0") && text.contains("D_80010000[t][n].m4 >= key"), "{text}");
        for gone in ["off", "var_v0", "D_80010004", "__repair_frame", "goto", "0x28", "while"] {
            assert!(!text.contains(gone), "{gone}: {text}");
        }
    }

    #[test]
    fn a_goto_loop_with_a_global_row_term() {
        let src = "void g(s32);\nextern char D_80020000[];\nextern char D_80020004[];\nextern s32 gRow;\n\nvoid f(void) {\n    s32 temp;\n    s32 off;\n    s32 n;\n\n    n = 0;\n    off = 0;\n    rows: {\n        temp = off + (gRow * 0xA0);\n        n += 1;\n        if (*(s32 *)((u8 *)D_80020000 + temp) != 0) {\n            g(*(s16 *)((u8 *)D_80020004 + temp));\n            *(s16 *)((u8 *)D_80020004 + (off + ((gRow + (gRow << 2)) << 5))) = -1;\n        }\n        off += 0x14;\n    }\nif (n < 8) goto rows;\n}\n";
        let out = children(src);
        assert_eq!(out.len(), 2);
        let text = &out[0];
        assert!(text.contains("typedef struct { s32 m0; s16 m4; u8 pad6[0xe]; } Rec_D_80020000;\nextern Rec_D_80020000 D_80020000[][8];"), "{text}");
        assert!(text.contains("D_80020000[gRow][n].m4 = -1;") && text.contains("g(D_80020000[gRow][n].m4);"), "{text}");
        assert!(!text.contains("goto") && !text.contains("temp") && !text.contains("off"), "{text}");
        assert!(out[1].contains("} while (n < 8);"), "{}", out[1]);
        for child in &out {
            assert_eq!(child.matches('{').count(), child.matches('}').count(), "{child}");
        }
    }

    #[test]
    fn two_cursors_and_an_end_pointer() {
        let src = "extern u8 D_80030002[];\n\nvoid f(s16 key) {\n    char *v;\n    char *a;\n    char *end;\n\n    v = (char *) D_80030002;\n    a = (char *) D_80030002 - 2;\n    end = (char *) D_80030002 + 0x60;\n    for (;;) {\n        if (*(s16 *)a == key) {\n            while (*(u8 *)v == 0) {\n            }\n            *(s16 *)a = -1;\n            *(u8 *)v = 0;\n            return;\n        }\n        v += 0xC;\n        a += 0xC;\n        if ((s32) v >= (s32) end) {\n            return;\n        }\n    }\n}\n";
        let out = children(src);
        assert_eq!(out.len(), 1);
        let text = &out[0];
        assert!(text.contains("typedef struct { s16 m0; u8 m2; u8 pad3[0x9]; } Rec_D_80030000;\nextern Rec_D_80030000 D_80030000[];"), "{text}");
        assert!(text.contains("s32 i;") && text.contains("for (i = 0; i < 8; i++) {"), "{text}");
        assert!(text.contains("while (D_80030000[i].m2 == 0)") && text.contains("D_80030000[i].m0 = -1;"), "{text}");
        assert!(!text.contains("end") && !text.contains("char") && !text.contains("D_80030002"), "{text}");
    }

    #[test]
    fn a_loop_an_arm_leaves_and_a_pointer_in_a_variable_are_left_alone() {
        // the hit falls out of the loop; only the other arm goes round again
        let found = "extern char D_80080000[];\ns32 f(s32 key) {\n    s32 n;\n    s32 at;\n    char *p;\n\n    n = 0;\n    at = -1;\n    p = D_80080000;\nloop_1:\n    if (*(s32 *)p == key) {\n        at = n;\n    } else {\n        n += 1;\n        p += 0x10;\n        if (n != 7) {\n            goto loop_1;\n        }\n    }\n    return at;\n}\n";
        assert!(children(found).is_empty(), "{:?}", children(found));
        let walk = |declaration: &str| format!("{declaration}\nvoid f(void) {{\n    s32 off;\n    s32 n;\n    n = 0;\n    off = 0;\n    do {{\n        g(*(s32 *)(D_80090000 + off));\n        off += 4;\n        n++;\n    }} while (n < 8);\n}}\n");
        assert!(!children(&walk("extern char D_80090000[];")).is_empty());
        assert!(children(&walk("extern s32 D_80090000;")).is_empty());
    }

    #[test]
    fn a_cursor_read_after_its_step_is_left_alone() {
        let src = "extern u8 D_80040000[];\nvoid f(void) {\n    char *p;\n    s32 n;\n    n = 0;\n    p = (char *) D_80040000;\n    do {\n        p += 4;\n        *(s32 *)p = 0;\n        n++;\n    } while (n < 8);\n}\n";
        assert!(children(src).is_empty());
    }

    #[test]
    fn offsets_of_two_steps_make_an_array_per_symbol() {
        let src = "extern char D_80050003[];\nextern char gPads[];\nextern s32 gCount;\n\nvoid f(void) {\n    s32 off;\n    s32 n;\n    s32 other;\n\n    n = 0;\n    if (gCount > 0) {\n        off = 0;\n        other = 0;\n        do {\n            if (*(D_80050003 + other) == 0) {\n                *(u16 *)(gPads + off) = 1;\n            } else {\n                g(gPads + off);\n            }\n            off += 6;\n            n += 1;\n            other += 4;\n        } while (n < gCount);\n    }\n}\n";
        let out = children(src);
        assert_eq!(out.len(), 2);
        let text = &out[0];
        assert!(text.contains("typedef struct { u8 m0; u8 pad1[0x3]; } Rec_D_80050003;\nextern Rec_D_80050003 D_80050003[];"), "{text}");
        assert!(text.contains("typedef struct { u16 m0; u8 pad2[0x4]; } Rec_gPads;"), "{text}");
        assert!(text.contains("for (n = 0; n < gCount; n++) {"), "{text}");
        assert!(text.contains("if (D_80050003[n].m0 == 0)") && text.contains("gPads[n].m0 = 1;") && text.contains("g((void *) &gPads[n]);"), "{text}");
        assert!(!text.contains("off") && !text.contains("other") && !text.contains("if (gCount > 0)") && !text.contains("+="), "{text}");
        assert_eq!(text.matches('{').count(), text.matches('}').count(), "{text}");
    }

    #[test]
    fn a_goto_loop_with_a_cursor_stepped_in_both_arms() {
        let src = "extern M2C_UNK D_80060004;\nextern M2C_UNK gSlots;\nextern s32 gCount;\n\nvoid f(void) {\n    M2C_UNK *p;\n    s32 off;\n    s32 n;\n\n    n = 0;\n    if (gCount > 0) {\n        p = &gSlots;\n        off = 0;\n        rows: {\n            if (g(n) != 0) {\n                M2C_FIELD(p, s32 *, 4) = 0;\n                p += 0x28;\n            } else {\n                h(*(&D_80060004 + off));\n                p += 0x28;\n            }\n            n += 1;\n            off += 0x28;\n        }\nif (n < gCount) goto rows;\n    }\n}\n";
        let out = children(src);
        assert_eq!(out.len(), 2);
        let text = &out[0];
        assert!(text.contains("u8 pad0[0x4]; s32 m4; u8 pad8[0x20]; } Rec_gSlots;"), "{text}");
        assert!(text.contains("gSlots[n].m4 = 0;") && text.contains("h(D_80060004[n].m0);"), "{text}");
        assert!(!text.contains("goto") && !text.contains("p +=") && !text.contains("off"), "{text}");
    }

    #[test]
    fn a_typed_scalar_address_sum_is_left_alone() {
        let src = "extern s32 D_80070000;\nvoid f(void) {\n    s32 off;\n    s32 n;\n    n = 0;\n    off = 0;\n    do {\n        g(*(&D_80070000 + off));\n        off += 4;\n        n++;\n    } while (n < 8);\n}\n";
        assert!(children(src).is_empty());
    }
}
