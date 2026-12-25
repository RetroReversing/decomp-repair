//! Rust-only repair: m2c's counted search loop left as `L: if (i < N) { ... i += 1; goto L; ... } return r;`, where the
//! arms that stop the search jump to one shared tail (`w = i << 0x10; goto T;`, `T: if ((w >> 0x10) >= N) return -1;`)
//! that ends the function, written as `for (i = K;; i++) { if (i >= N) return r; ... continue; ... break; }` with the
//! tail after the loop. The `do { } while (0)` fences and `if (0) goto` rows m2c's scaffolding leaves are dropped, since
//! a `break` inside one would leave only the fence. Seen in an N64 game's free-slot search (SN GCC 2.8.1 -O2, m2c's
//! draft 2691, this child 0).
//!
//! Rule capability considered: the goto rules take one label and a fixed tail; this finds every back edge and every
//! jump to the shared tail at any depth and rewrites them together, which no site pattern can say.
use super::integer_repair_support::{edit, view};
use super::m2c_unrolled_remainder_reroll::{lex, parse_body, Ex, Kind, Stmt};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_goto_search_for",
    families: &["m2c_goto_search_for"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_goto_search_for";

fn slice(text: &[char], a: usize, b: usize) -> String {
    text[a..b].iter().collect()
}

/// The statement's text without blanks.
fn tight(text: &[char], s: &Stmt) -> String {
    slice(text, s.start, s.end).chars().filter(|c| !c.is_whitespace()).collect()
}

fn id(e: &Ex) -> Option<&str> {
    match e {
        Ex::Cast(_, a) => id(a),
        Ex::Id(v) => Some(v),
        _ => None,
    }
}

fn zero(e: &Ex) -> bool {
    super::m2c_unrolled_remainder_reroll::number(e) == Some(0)
}

fn children(s: &Stmt) -> Vec<&[Stmt]> {
    match &s.kind {
        Kind::If(_, a, b) => std::iter::once(a.as_slice()).chain(b.as_deref()).collect(),
        Kind::Block(a) | Kind::Do(a, _) | Kind::Other(a) => vec![a.as_slice()],
        _ => vec![],
    }
}

/// The first `do { } while (0);` or `if (0) goto x;`, as the span and what replaces it.
fn scaffold(text: &[char], list: &[Stmt]) -> Option<(usize, usize, String)> {
    for s in list {
        for inner in children(s) {
            if let Some(found) = scaffold(text, inner) {
                return Some(found);
            }
        }
        match &s.kind {
            Kind::Do(body, c) if zero(c) => {
                let t = slice(text, s.start, s.end);
                if !body.iter().any(leaves) {
                    let inside = &t[t.find('{')? + 1..t.rfind('}')?];
                    return Some((s.start, s.end, inside.trim().to_string()));
                }
            }
            Kind::If(c, then, None) if zero(c) && matches!(then.as_slice(), [Stmt { kind: Kind::Goto(_), .. }]) => {
                return Some((s.start, s.end, String::new()));
            }
            _ => {}
        }
    }
    None
}

/// The scaffolding's `__repair_x = 5;` holders read back as their literals.
fn inline_constants(source: Vec<char>, name: &[char]) -> Vec<char> {
    let Some(part) = view(&source, name) else {
        return source;
    };
    let toks = lex(&part.clean[part.opening..part.end]);
    let word = |i: usize| toks.get(i).map_or("", |t| t.text.as_str());
    let at = part.opening;
    let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
    for i in 0..toks.len() {
        let holder = word(i);
        if !holder.starts_with("__repair_") || word(i + 1) != "=" {
            continue;
        }
        let end = if word(i + 2) == "-" { i + 3 } else { i + 2 };
        if !word(end).starts_with(|c: char| c.is_ascii_digit()) || word(end + 1) != ";" {
            continue;
        }
        let uses: Vec<usize> = (0..toks.len()).filter(|&k| word(k) == holder).collect();
        if uses.iter().filter(|&&k| word(k + 1) == "=").count() != 1 {
            continue;
        }
        let value: String = (i + 2..=end).map(word).collect();
        for k in uses {
            if k == i {
                edits.push((at + toks[i].start, at + toks[end + 1].end, Vec::new()));
            } else if !matches!(word(k.wrapping_sub(1)), "int" | "s32" | "s16" | "&") {
                edits.push((at + toks[k].start, at + toks[k].end, cs(&value)));
            }
        }
    }
    edits.sort();
    edit(&source, &edits)
}

/// The loop body without `x = 5;` when `x` is only the result the tail sets again before returning it.
fn drop_dead_result(inner: &str, result: &str, tail: &str) -> Option<String> {
    let chars: Vec<char> = inner.chars().collect();
    let toks = lex(&chars);
    let uses: Vec<usize> = (0..toks.len()).filter(|&i| toks[i].text == result).collect();
    let tail_toks = lex(&tail.chars().collect::<Vec<_>>());
    let first = tail_toks.iter().position(|t| t.text == result)?;
    if uses.is_empty() || tail_toks.get(first + 1)?.text != "=" {
        return None;
    }
    let mut edits = Vec::new();
    for i in uses {
        let mut k = i + 1;
        if toks.get(k)?.text != "=" {
            return None;
        }
        while toks.get(k)?.text != ";" {
            let t = toks[k].text.as_str();
            if !(matches!(t, "=" | "(" | ")" | "-") || t.starts_with(|c: char| c.is_ascii_digit())) {
                return None;
            }
            k += 1;
        }
        edits.push((toks[i].start, toks[k].end, Vec::new()));
    }
    Some(edit(&chars, &edits).into_iter().collect())
}

/// Whether the statement holds a `break` or `continue` (which would change meaning outside its fence).
fn leaves(s: &Stmt) -> bool {
    match &s.kind {
        Kind::Other(a) if a.is_empty() => false,
        _ => children(s).iter().any(|l| l.iter().any(leaves)),
    }
}

struct Jumps<'a> {
    text: &'a [char],
    label: &'a str,
    counter: &'a str,
    tail: Vec<&'a str>,
    /// Labels of the tail that sit after the shift, so a jump there must set it itself.
    after_shift: Vec<&'a str>,
    shifted: Option<&'a str>,
    edits: Vec<(usize, usize, String)>,
    back: usize,
    out: usize,
}

impl Jumps<'_> {
    fn walk(&mut self, list: &[Stmt], in_loop: bool) -> Option<()> {
        for (k, s) in list.iter().enumerate() {
            let previous = k.checked_sub(1).map(|p| &list[p]);
            match &s.kind {
                Kind::Goto(l) if l == self.label => {
                    let p = previous?;
                    let c = self.counter;
                    let step = tight(self.text, p);
                    if in_loop || ![format!("{c}+=1;"), format!("{c}={c}+1;"), format!("{c}++;")].contains(&step) {
                        return None;
                    }
                    self.edits.push((p.start, s.end, "continue;".to_string()));
                    self.back += 1;
                }
                Kind::Goto(l) if self.tail.contains(&l.as_str()) => {
                    if in_loop {
                        return None;
                    }
                    let mut from = s.start;
                    let set = self.shifted.map(|w| format!("{w}={}<<0x10;", self.counter));
                    match previous {
                        Some(p) if Some(tight(self.text, p)) == set => from = p.start,
                        _ if self.shifted.is_some() && self.after_shift.contains(&l.as_str()) => return None,
                        _ => {}
                    }
                    self.edits.push((from, s.end, "break;".to_string()));
                    self.out += 1;
                }
                Kind::Do(a, _) | Kind::Other(a) => self.walk(a, true)?,
                _ => {
                    for inner in children(s) {
                        self.walk(inner, in_loop)?;
                    }
                }
            }
        }
        Some(())
    }
}

/// The children of the function body `text` (from its opening brace).
fn rewrite(text: &[char], body: &[Stmt]) -> Vec<Vec<(usize, usize, String)>> {
    convert(text, body).unwrap_or_default()
}

fn convert(text: &[char], body: &[Stmt]) -> Option<Vec<Vec<(usize, usize, String)>>> {
    let at = body.iter().position(|s| matches!(s.kind, Kind::Label(_)))?;
    let Kind::Label(label) = &body[at].kind else {
        return None;
    };
    let [head, guard, last] = &body[at..] else {
        return None;
    };
    let Kind::If(Ex::Bin(less, counter, bound), then, None) = &guard.kind else {
        return None;
    };
    let (counter, bound) = (id(counter)?, bound.as_ref());
    if less != "<" {
        return None;
    }
    let number = super::m2c_unrolled_remainder_reroll::number;
    let bound_text = match (number(bound), id(bound)) {
        (Some(_), _) => {
            let t = slice(text, guard.start, then.first()?.start);
            let open = t.find('<')? + 1;
            t[open..t.rfind(')')?].trim().to_string()
        }
        (None, Some(v)) => v.to_string(),
        _ => return None,
    };
    let same_bound = |e: &Ex| (number(bound).is_some() && number(e) == number(bound)) || (id(bound).is_some() && id(e) == id(bound));
    let returned = |s: &Stmt| -> Option<String> {
        let t = slice(text, s.start, s.end);
        Some(t.strip_prefix("return")?.strip_suffix(';')?.trim().to_string()).filter(|r| !r.is_empty())
    };
    let fallback = returned(last)?;
    // The shared exit: `if (i >= N) return e;`, the counter perhaps read back from a shifted copy.
    let (exit_at, shifted, early) = then.iter().enumerate().find_map(|(k, s)| {
        let Kind::If(Ex::Bin(ge, seen, b), leave, None) = &s.kind else {
            return None;
        };
        if ge != ">=" || !same_bound(b) || leave.len() != 1 {
            return None;
        }
        let shifted = match seen.as_ref() {
            Ex::Bin(sr, w, n) if sr == ">>" && number(n) == Some(16) => Some(id(w)?),
            e if id(e) == Some(counter) => None,
            _ => return None,
        };
        Some((k, shifted, returned(&leave[0])?))
    })?;
    let set = shifted.map(|w| format!("{w}={counter}<<0x10;"));
    let mut tail_start = exit_at;
    let mut tail = Vec::new();
    let mut after_shift = Vec::new();
    let mut seen_set = false;
    while tail_start > 0 {
        let s = &then[tail_start - 1];
        match &s.kind {
            Kind::Label(l) => {
                tail.push(l.as_str());
                if !seen_set {
                    after_shift.push(l.as_str());
                }
            }
            _ if Some(tight(text, s)) == set => seen_set = true,
            _ => break,
        }
        tail_start -= 1;
    }
    let after = &then[exit_at + 1..];
    let end = after.last()?;
    returned(end)?;
    let tail_text = slice(text, after[0].start, end.end);
    if shifted.is_some_and(|w| super::m2c_unrolled_remainder_reroll::lex(&tail_text.chars().collect::<Vec<_>>()).iter().any(|t| t.text == w)) {
        return None;
    }
    let mut jumps = Jumps { text, label, counter, tail, after_shift, shifted, edits: Vec::new(), back: 0, out: 0 };
    jumps.walk(&then[..tail_start], false)?;
    if jumps.back == 0 || tail_start == 0 {
        return None;
    }
    let from = then[0].start;
    let to = then[tail_start - 1].end;
    let mut inside: Vec<(usize, usize, Vec<char>)> =
        jumps.edits.iter().map(|(a, b, t)| (a - from, b - from, cs(t))).collect();
    inside.sort();
    let inner: String = edit(&text[from..to], &inside).into_iter().collect();
    let mut inner = inner.trim_end().to_string();
    let ends = matches!(&then[tail_start - 1].kind, Kind::Goto(_));
    if !ends {
        inner.push_str("\n        break;");
    }
    // The counter's starting value, set ahead of the label.
    let init = body[..at].iter().rev().find(|s| tight(text, s).starts_with(&format!("{counter}=")));
    let start_text = init.map(|s| slice(text, s.start, s.end).trim_end_matches(';').to_string()).unwrap_or_default();
    let dropped = drop_dead_result(&inner, &fallback, &tail_text);
    let live = dropped.is_none();
    let inner = dropped.unwrap_or(inner);
    let mut out = Vec::new();
    let mut exits = vec![early.clone()];
    if live && fallback != early {
        exits.push(fallback);
    }
    for top in &exits {
        let loop_text = format!(
            "for ({start_text};; {counter}++) {{\n        if ({counter} >= {bound_text}) {{\n            return {top};\n        }}\n        {inner}\n    }}\n    if ({counter} < {bound_text}) {{\n        {tail_text}\n    }}\n    return {early};"
        );
        let mut edits = vec![(head.start, last.end, loop_text)];
        if let Some(s) = init {
            edits.push((s.start, s.end, String::new()));
        }
        out.push(edits);
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut current = source.to_vec();
    // Fences and dead rows first: a `break` must reach the loop.
    for _ in 0..32 {
        let Some(part) = view(&current, name) else {
            return vec![];
        };
        let Some((body, _)) = parse_body(&part.clean, part.opening, part.end) else {
            return vec![];
        };
        let text: Vec<char> = part.clean[part.opening..part.end].to_vec();
        let Some((a, b, t)) = scaffold(&text, &body) else {
            break;
        };
        current = edit(&current, &[(part.opening + a, part.opening + b, cs(&t))]);
    }
    let current = inline_constants(current, name);
    let Some(part) = view(&current, name) else {
        return vec![];
    };
    let Some((body, _)) = parse_body(&part.clean, part.opening, part.end) else {
        return vec![];
    };
    let text: Vec<char> = part.clean[part.opening..part.end].to_vec();
    rewrite(&text, &body)
        .into_iter()
        .map(|list| {
            let mut edits: Vec<(usize, usize, Vec<char>)> =
                list.into_iter().map(|(a, b, t)| (part.opening + a, part.opening + b, cs(&t))).collect();
            edits.sort();
            (cs(FAMILY), edit(&current, &edits))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_goto_search_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = "s16 f(u8 *p) {
    s16 i;
    s32 w;
    s16 r;

    i = 1;
    __repair_constant = -1;
loop_1:
    if (i < 9) {
        r = (-1);
        do { do { s = p + i; } while (0);
        if (*s != 0) {
            *s = __repair_constant;
            if (g(*s) != 0) {
                i += 1;
                goto loop_1;
            }
            w = i << 0x10;
            goto block_16;
        } } while (0);
block_15:
        w = i << 0x10;
block_16:
        if ((w >> 0x10) >= 9) {
            return -1;
        }
        r = h(i);
        return r;
    }
    return r;
}
";

    #[test]
    fn a_goto_search_becomes_a_for_with_break() {
        let out = variants(&cs(SEARCH), &cs("f"));
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("*s = -1;") && !text.contains("r = (-1)"), "{text}");
        let child: String = out[0].1.iter().collect();
        assert!(child.contains("for (i = 1;; i++) {"), "{child}");
        assert!(child.contains("continue;") && child.contains("break;") && child.contains("if (i < 9) {"), "{child}");
        assert!(!child.contains("goto") && !child.contains("while (0)") && !child.contains("w = i"), "{child}");
    }

    #[test]
    fn nothing_without_the_shape() {
        assert!(variants(&cs("void f(s32 n) {\nl:\n    if (n < 3) {\n        n += 1;\n        goto l;\n    }\n    return;\n}\n"), &cs("f")).is_empty());
    }
}
