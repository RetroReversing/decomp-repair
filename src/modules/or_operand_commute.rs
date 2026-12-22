//! Rust-only repair: the two operands of a stored value's outermost `|` exchanged, one store at a time and two stores at
//! once.
//!
//! IDO writes `or rd, rs, rt` with its operands in the order the source names them and hands out temporary registers in
//! rotation through the whole function, so an `|` written the other way round shows as a register row, and fixing it
//! renames every temporary after it. A 299-instruction N64 display-list function (IDO 5.3 `-O1 -mips1 -G 0`, one
//! function, the exact judge) had two such words after its frame was fixed (65): a `G_SETTILESIZE` word written
//! `lrt | (tile << 24 | lrs << 12)` where the target has `tile << 24 | lrs << 12 | lrt`, and an `0xF1` word written
//! `hi << 16 | lo` where the target has `lo | hi << 16`. Each exchange alone renamed the later temporaries and scored
//! worse (95, 120); both together were exact. `reassociate` regroups chains of three or more operands, one chain per
//! child and at most ten children per chain, and never exchanges a two-operand `|`, so nothing reached it.
//! - `or_operand_commute`: one store's value `a | b` written `b | a` (`b` keeps its own grouping, `a` is bracketed when
//!   it is itself a chain);
//! - `or_operand_commute_pair`: two stores' values exchanged together, for the pairs of the first twelve stores whose
//!   value is an `|`.
//! The values are the same: `|` is commutative and associative, and an operand with an increment, decrement or
//! assignment in it is left alone (docs/learnings/function/ido-display-list-register-byte-homes.md).
use super::csource::blank;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Edit = (usize, usize, String);
const FAMILY: &str = "or_operand_commute";
const PAIR: &str = "or_operand_commute_pair";
/// Stores considered for the pairs (the pairs grow with its square).
const MOST_PAIRED: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, PAIR],
    needs: &["source", "name"],
    order: 142,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// Depth-0 operator characters of `t`, member access (`->`) left out.
fn top_operators(t: &str) -> Vec<(usize, u8)> {
    let bytes = t.as_bytes();
    let mut out = vec![];
    let mut depth = 0i32;
    for (k, &c) in bytes.iter().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 && b"+-*/%&|^<>?:=!~,".contains(&c) => {
                let arrow = c == b'-' && bytes.get(k + 1) == Some(&b'>');
                let arrow_end = c == b'>' && k > 0 && bytes[k - 1] == b'-';
                if !arrow && !arrow_end {
                    out.push((k, c));
                }
            }
            _ => {}
        }
    }
    out
}

/// The span of `t` inside brackets that enclose all of it.
fn strip_parens(t: &str) -> (usize, usize) {
    let (mut a, mut b) = (0, t.len());
    loop {
        let lead = t[a..b].len() - t[a..b].trim_start().len();
        let trail = t[a..b].len() - t[a..b].trim_end().len();
        a += lead;
        b -= trail;
        let inner = &t[a..b];
        if !(inner.starts_with('(') && inner.ends_with(')')) {
            return (a, b);
        }
        let mut depth = 0i32;
        for (k, c) in inner.bytes().enumerate() {
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 && k + 1 < inner.len() {
                        return (a, b);
                    }
                }
                _ => {}
            }
        }
        a += 1;
        b -= 1;
    }
}

/// Is `|` the operator of lowest precedence at depth 0 of `t`, and where is the last one?
fn last_or(t: &str) -> Option<usize> {
    let ops = top_operators(t);
    let bytes = t.as_bytes();
    let mut last = None;
    for &(k, c) in &ops {
        let next = bytes.get(k + 1).copied();
        let prev = if k > 0 { Some(bytes[k - 1]) } else { None };
        match c {
            b'?' | b':' | b',' => return None,
            b'|' if next == Some(b'|') || prev == Some(b'|') => return None,
            b'&' if next == Some(b'&') || prev == Some(b'&') => return None,
            b'=' if next != Some(b'=') && !matches!(prev, Some(b'=' | b'!' | b'<' | b'>')) => return None,
            b'|' => last = Some(k),
            _ => {}
        }
    }
    last
}

fn side_effect(t: &str) -> bool {
    if t.contains("++") || t.contains("--") {
        return true;
    }
    let bytes = t.as_bytes();
    bytes.iter().enumerate().any(|(k, &c)| {
        c == b'='
            && bytes.get(k + 1) != Some(&b'=')
            && !(k > 0 && matches!(bytes[k - 1], b'=' | b'!' | b'<' | b'>'))
    })
}

/// One store whose value is an `|`: the span of the value and its operands exchanged.
fn commuted(value: &str) -> Option<String> {
    let (a, b) = strip_parens(value);
    let inner = &value[a..b];
    let k = last_or(inner)?;
    let left = inner[..k].trim();
    let right = inner[k + 1..].trim();
    if left.is_empty() || right.is_empty() || side_effect(left) || side_effect(right) {
        return None;
    }
    let left = if last_or(left).is_some() { format!("({left})") } else { left.to_string() };
    let (ra, rb) = strip_parens(right);
    let right = if (ra, rb) != (0, right.len()) && last_or(&right[ra..rb]).is_some() { &right[ra..rb] } else { right };
    Some(format!("{}{right} | {left}{}", &value[..a], &value[b..]))
}

/// The stores (`LHS = value;`) in the body whose value is an `|`, as edits that exchange its operands.
fn stores(src: &str, clean: &str, opening: usize, end: usize) -> Vec<Edit> {
    let bytes = clean.as_bytes();
    let mut out = vec![];
    let mut depth = 0i32;
    let mut start = opening + 1;
    for i in opening + 1..end {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'{' | b'}' if depth == 0 => start = i + 1,
            b';' if depth == 0 => {
                let statement = &clean[start..i];
                let sb = statement.as_bytes();
                let mut d = 0i32;
                let mut eq = None;
                for (k, &c) in sb.iter().enumerate() {
                    match c {
                        b'(' | b'[' => d += 1,
                        b')' | b']' => d -= 1,
                        b'=' if d == 0 => {
                            let prev = if k > 0 { sb[k - 1] } else { b' ' };
                            if sb.get(k + 1) != Some(&b'=') && !b"=!<>+-*/%&|^".contains(&prev) {
                                eq = Some(k);
                            }
                            break;
                        }
                        _ => {}
                    }
                }
                if let Some(k) = eq {
                    let value = &statement[k + 1..];
                    // A value holding a string or comment is left alone: its operators were read off the blanked text.
                    if &src[start + k + 1..i] == value {
                        if let Some(new) = commuted(value) {
                            out.push((start + k + 1, i, new));
                        }
                    }
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

fn apply(src: &str, edits: &[&Edit]) -> String {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| e.0);
    let mut out = src.to_string();
    for (a, b, text) in sorted.iter().rev() {
        out.replace_range(*a..*b, text);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !source.contains(&'|') || !source.iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    let Some(found) = view(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let (opening, end) = (found.opening, found.end);
    let edits = stores(&src, &clean, opening, end);
    let mut out: Vec<(Text, Text)> = vec![];
    for e in &edits {
        out.push((cs(FAMILY), cs(&apply(&src, &[e]))));
    }
    let paired = &edits[..edits.len().min(MOST_PAIRED)];
    for (i, a) in paired.iter().enumerate() {
        for b in &paired[i + 1..] {
            out.push((cs(PAIR), cs(&apply(&src, &[a, b]))));
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "or_operand_commute.variants" {
        return None;
    }
    let [source, name] = args else { return None };
    Some(list(&variants(&text(source), &text(name)), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s16 *st, u8 *p, u8 k) {
    *(s32 *)(p + 4) = (u32)(st[4] & 0xFFF) | ((u32)((k & 7) << 24) | (u32)((st[3] & 0xFFF) << 12));
    *(s32 *)(p + 12) = (u32)((st[23] & 0xFFFF) << 16)
          | (u32)(st[24] & 0xFFFF);
    if (k == 1) {
        *(s32 *)p = 0xE4000000 | (u32)(st[1] << 12) | (u32)st[2];
    }
    k = (k == 2) || (k == 3);
    *(s32 *)(p + 8) = k++ | 1;
}
";

    fn run(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"))
            .into_iter()
            .map(|(f, c)| (f.iter().collect(), c.iter().collect()))
            .collect()
    }

    #[test]
    fn exchanges_one_store_and_two_stores_together() {
        let out = run(SOURCE);
        let singles: Vec<&String> = out.iter().filter(|(f, _)| f == FAMILY).map(|(_, c)| c).collect();
        assert_eq!(singles.len(), 3, "the `||` and the increment are left alone");
        let tile = "*(s32 *)(p + 4) = (u32)((k & 7) << 24) | (u32)((st[3] & 0xFFF) << 12) | (u32)(st[4] & 0xFFF);";
        let half = "*(s32 *)(p + 12) = (u32)(st[24] & 0xFFFF) | (u32)((st[23] & 0xFFFF) << 16);";
        assert!(singles[0].contains(tile), "{}", singles[0]);
        assert!(singles[1].contains(half), "{}", singles[1]);
        assert!(singles[2].contains("*(s32 *)p = (u32)st[2] | (0xE4000000 | (u32)(st[1] << 12));"), "{}", singles[2]);
        let pairs: Vec<&String> = out.iter().filter(|(f, _)| f == PAIR).map(|(_, c)| c).collect();
        assert_eq!(pairs.len(), 3);
        assert!(pairs[0].contains(tile) && pairs[0].contains(half));
    }

    #[test]
    fn a_string_or_comment_elsewhere_hides_nothing_and_a_value_holding_one_is_left_alone() {
        let source = SOURCE.replace("    if (k == 1) {", "    g(\"x | y\"); /* a | b */\n    *(s32 *)(p + 20) = h(\"|\") | 1;\n    if (k == 1) {");
        let out = run(&source);
        assert_eq!(out.iter().filter(|(f, _)| f == FAMILY).count(), 3);
        assert!(out.iter().all(|(_, c)| c.contains("*(s32 *)(p + 20) = h(\"|\") | 1;") && c.contains("g(\"x | y\"); /* a | b */")));
    }

    #[test]
    fn nothing_without_an_or() {
        assert!(run("void f(u8 *p) {\n    *p = 1 + 2;\n}\n").is_empty());
    }
}
