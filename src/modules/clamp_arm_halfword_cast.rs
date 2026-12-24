//! Rust-only repair: the kept arm of a clamp cast to a halfword when its value fits one, so the compiler keeps both arms.
//!
//! ```text
//! t = (map->y >> 5) - 1;                       t = (map->y >> 5) - 1;
//! if (t > 0) x0 = t; else x0 = 0;        ->    if (t > 0) x0 = (s16) t; else x0 = 0;
//! x1 = n + 1 < w->max ? n + 1 : w->max;  ->    x1 = n + 1 < w->max ? (s16) (n + 1) : w->max;
//! ```
//!
//! GCC 2.9 (agbcc, old_agbcc) turns `if (c) x = a; else x = b;` into `x = b; if (c) x = a;` when each arm is one
//! instruction (jump.c). The cast is two shifts at that point, so the arms stay, and combine drops the shifts later because
//! it knows the value fits. A target with both arms (`ble; adds r5, r0, #0; b; movs r5, #0`) came back only with the cast on
//! every kept arm: a GBA tile loop with four clamps, 5745 -> 0 (one cast missing: 425 to 1915).
//!
//! The cast changes nothing only when the value fits a signed halfword, so the arm's range is worked out here: narrow
//! members and locals by their declared type, a word local by the statements that set it just before, through `+ - * >> &`
//! with constants. An arm without such a range is left alone. A JSON rule was considered: a guard on the range needs these
//! statements evaluated, which no pattern over one site can do.
use super::aero_text::{match_close, skip_ws, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "clamp_arm_halfword_cast",
    families: &["clamp_arm_halfword_cast", "clamp_arm_halfword_cast_one"],
    needs: &["source", "name", "header"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

type Range = (i64, i64);
const HALFWORD: Range = (-0x8000, 0x7FFF);

/// Past this many statements back, a value is not followed further.
const STEPS: usize = 8;

fn type_range(ty: &str) -> Option<Range> {
    Some(match ty {
        "u8" | "unsigned char" => (0, 0xFF),
        "s8" | "signed char" => (-0x80, 0x7F),
        "u16" | "unsigned short" => (0, 0xFFFF),
        "s16" | "short" | "signed short" => HALFWORD,
        "u32" | "unsigned int" | "unsigned" => (0, 0xFFFF_FFFF),
        "s32" | "int" | "signed int" => (-0x8000_0000, 0x7FFF_FFFF),
        _ => return None,
    })
}

fn within(inner: Range, outer: Range) -> bool {
    outer.0 <= inner.0 && inner.1 <= outer.1
}

fn number(word: &str) -> Option<i64> {
    match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    }
}

/// What is known of the function's values: its text up to its end, and every text that declares a record.
struct Facts<'a> {
    clean: &'a [char],
    /// From the function's parameter list on.
    top: usize,
    records: Vec<Vec<char>>,
}

impl Facts<'_> {
    /// The range of member `name`: every record that has a member of this name declares it with the same narrow type. A
    /// pointer, an array or a bit-field of that name, or no such record, gives none.
    fn member(&self, name: &str) -> Option<Range> {
        let mention = re(&format!(r"\b{name}\b"));
        let plain = re(r"([A-Za-z_][\w \t]*?)[ \t]+(?:\w+[ \t]*,[ \t]*)*\Z");
        let mut found: Option<Range> = None;
        for record in &self.records {
            for m in mention.find_all(record) {
                let start = record[..m[0]?].iter().rposition(|c| matches!(c, ';' | '{' | '}')).map_or(0, |k| k + 1);
                let after = record.get(skip_ws(record, m[1]?));
                let before = &record[start..m[0]?];
                let hit = plain.search(before, 0).filter(|h| h[0] == Some(skip_ws(before, 0)));
                let ty = hit.map(|h| text(before, h[2].unwrap(), h[3].unwrap()).split_whitespace().filter(|w| *w != "const").collect::<Vec<_>>().join(" "));
                let range = ty.and_then(|ty| type_range(&ty)).filter(|r| within(*r, (-0x8000, 0xFFFF)));
                if !matches!(after, Some(';' | ',')) || range.is_none() || found.is_some_and(|f| Some(f) != range) {
                    return None;
                }
                found = range;
            }
        }
        found
    }

    /// The type of the local or parameter `name`, declared once in the function and without a star.
    fn local(&self, name: &str) -> Option<Range> {
        let declared = re(&format!(r"(?<![\w.>])((?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]+(?:\w+(?:[ \t]*=[^,;(){{}}]*)?[ \t]*,[ \t]*)*{name}[ \t]*[;,=)]"));
        let code = &self.clean[self.top..];
        let types: Vec<String> = declared.find_all(code).iter().map(|m| text(code, m[2].unwrap(), m[3].unwrap())).filter(|t| t != "return" && t != "else" && t != "goto").collect();
        match &types[..] {
            [ty] => type_range(ty),
            _ => None,
        }
    }

    /// The range `name` has at `at`: a narrow type's own, else what the statements before it in the same block gave it.
    fn value(&self, name: &str, at: usize, steps: usize) -> Option<Range> {
        let ty = self.local(name)?;
        if within(ty, (-0x8000, 0xFFFF)) {
            return Some(ty);
        }
        if steps == 0 || re(&format!(r"(?&)\s*{name}\b")).search(&self.clean[self.top..], 0).is_some() {
            return None;
        }
        let write = re(&format!(r"(?<![\w.>]){name}\s*(\+\+|--|[-+]=|=(?!=)|[*/%&|^]=|<<=|>>=)|(?:\+\+|--)\s*{name}\b"));
        let from = self.clean[self.top..at].iter().rposition(|c| matches!(c, '{' | '}' | ':')).map_or(self.top, |k| self.top + k + 1);
        let last = finditer(&write, self.clean, from, at).pop()?;
        let start = last[0]?;
        // a statement of its own: not a condition's or a loop head's, not an `if`'s
        let opened = self.clean[from..start].iter().rposition(|c| *c == ';').map_or(from, |k| from + k + 1);
        let lead = text(self.clean, opened, start);
        if !lead.trim().is_empty() && !matches!(lead.trim(), "u32" | "s32" | "int" | "unsigned int") {
            return None;
        }
        let end = start + self.clean[start..at].iter().position(|c| *c == ';')?;
        let before = |facts: &Self| facts.value(name, start, steps - 1);
        let op = last[2].map(|a| text(self.clean, a, last[3].unwrap()));
        let right = || self.range((last[1].unwrap(), end), start, steps - 1);
        let got = match op.as_deref() {
            Some("=") => right()?,
            Some("++") => add(before(self)?, (1, 1)),
            Some("--") => add(before(self)?, (-1, -1)),
            Some("+=") => add(before(self)?, right()?),
            Some("-=") => subtract(before(self)?, right()?),
            _ => return None,
        };
        within(got, ty).then_some(got)
    }

    /// The range of the expression at `from..to` with the values the locals have at `point`, worked out as `int` arithmetic
    /// that never leaves a signed word.
    fn range(&self, (from, to): (usize, usize), point: usize, steps: usize) -> Option<Range> {
        let mut parser = Parser { facts: self, at: from, end: to, point, steps };
        let value = parser.masked()?;
        (parser.peek().is_none()).then_some(value)
    }
}

fn add(a: Range, b: Range) -> Range {
    (a.0.saturating_add(b.0), a.1.saturating_add(b.1))
}

fn subtract(a: Range, b: Range) -> Range {
    (a.0.saturating_sub(b.1), a.1.saturating_sub(b.0))
}

struct Parser<'a, 'b> {
    facts: &'b Facts<'a>,
    at: usize,
    end: usize,
    point: usize,
    steps: usize,
}

impl Parser<'_, '_> {
    fn peek(&mut self) -> Option<char> {
        self.at = skip_ws(self.facts.clean, self.at).min(self.end);
        (self.at < self.end).then(|| self.facts.clean[self.at])
    }

    fn eat(&mut self, token: &str) -> bool {
        self.peek();
        let wanted = cs(token);
        let found = self.facts.clean[self.at..self.end].starts_with(&wanted);
        if found {
            self.at += wanted.len();
        }
        found
    }

    /// Every step stays in a signed word, so no unsigned operand can have made it wrap.
    fn word(range: Range) -> Option<Range> {
        within(range, (-0x8000_0000, 0x7FFF_FFFF)).then_some(range)
    }

    fn masked(&mut self) -> Option<Range> {
        let mut left = self.shifted()?;
        while self.eat("&") {
            let right = self.shifted()?;
            if left.0 < 0 || right.0 < 0 {
                return None;
            }
            left = (0, left.1.min(right.1));
        }
        Some(left)
    }

    fn shifted(&mut self) -> Option<Range> {
        let mut left = self.sum()?;
        while self.eat(">>") {
            let (low, high) = self.sum()?;
            // (a negative value read as unsigned would come out large)
            if low != high || !(0..32).contains(&low) || left.0 < 0 {
                return None;
            }
            left = (left.0 >> low, left.1 >> low);
        }
        Some(left)
    }

    fn sum(&mut self) -> Option<Range> {
        let mut left = self.product()?;
        loop {
            left = if self.eat("+") {
                Self::word(add(left, self.product()?))?
            } else if self.eat("-") {
                Self::word(subtract(left, self.product()?))?
            } else {
                return Some(left);
            };
        }
    }

    fn product(&mut self) -> Option<Range> {
        let mut left = self.primary()?;
        while self.eat("*") {
            let right = self.primary()?;
            let ends = [left.0.checked_mul(right.0)?, left.0.checked_mul(right.1)?, left.1.checked_mul(right.0)?, left.1.checked_mul(right.1)?];
            left = Self::word((*ends.iter().min()?, *ends.iter().max()?))?;
        }
        Some(left)
    }

    fn primary(&mut self) -> Option<Range> {
        if self.eat("(") {
            let close = match_close(self.facts.clean, self.at - 1).filter(|c| *c < self.end)?;
            let inner = self.facts.range((self.at, close), self.point, self.steps);
            self.at = close + 1;
            // `(T) x`, `(p)->m` and `(f)(x)` are not values this reads
            let next = self.peek();
            return inner.filter(|_| next.is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '_' | '(' | '.' | '[')) && !self.facts.clean[self.at..self.end].starts_with(&['-', '>'])));
        }
        self.peek()?;
        let clean = self.facts.clean;
        let start = self.at;
        let m = re(r"[A-Za-z_]\w*|\d\w*").match_at(clean, start).filter(|m| m[1].unwrap() <= self.end)?;
        self.at = m[1]?;
        let word = text(clean, start, self.at);
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            let value = number(&word)?;
            return Some((value, value));
        }
        // `a->b[i].m`: the last member's own type
        let mut member = None;
        loop {
            if self.eat("->") || self.eat(".") {
                self.peek()?;
                let m = re(r"[A-Za-z_]\w*").match_at(clean, self.at)?;
                member = Some(text(clean, self.at, m[1]?));
                self.at = m[1]?;
            } else if self.eat("[") {
                self.at = match_close(clean, self.at - 1).filter(|c| *c < self.end)? + 1;
                member = Some(String::new());
            } else {
                break;
            }
        }
        if self.peek() == Some('(') || clean[self.at..self.end].starts_with(&['+', '+']) || clean[self.at..self.end].starts_with(&['-', '-']) {
            return None;
        }
        match member.as_deref() {
            Some("") => None,
            Some(member) => self.facts.member(member),
            None => self.facts.value(&word, self.point, self.steps),
        }
    }
}

/// The bodies of the records `text` defines.
fn records(text: &[char]) -> Vec<Vec<char>> {
    re(r"\b(?:struct|union)\s*(?:[A-Za-z_]\w*)?\s*\{")
        .find_all(text)
        .iter()
        .filter_map(|m| {
            let open = m[1]? - 1;
            Some(text[open + 1..=super::update_chain_block_local::matching(text, open)?].to_vec())
        })
        .collect()
}

fn squeezed(t: &[char]) -> String {
    let mut out: String = t.iter().filter(|c| !c.is_whitespace()).collect();
    while out.starts_with('(') && match_close(&cs(&out), 0) == Some(out.chars().count() - 1) {
        out = out[1..out.len() - 1].to_string();
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let top = re(&format!(r"\b{}\s*\(", name.iter().collect::<String>())).find_all(&clean[..part.opening]).last().map_or(part.opening, |m| m[0].unwrap());
    let mut declared = records(clean);
    declared.extend(records(&super::csource::blank(header)));
    let facts = Facts { clean: &clean[..part.end], top, records: declared };
    // (the condition, its two arms, where the statement starts)
    let mut clamps: Vec<((usize, usize), [(usize, usize); 2], usize)> = vec![];
    let store = re(r"\s*\{?\s*(?<![\w.>])([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}?]+);\s*\}?\s*(else\b)?");
    for m in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else { continue };
        let Some(a) = store.match_at(clean, close + 1).filter(|a| a[6].is_some()) else { continue };
        let Some(b) = store.match_at(clean, a[1].unwrap()).filter(|b| b[6].is_none()) else { continue };
        if clean[a[2].unwrap()..a[3].unwrap()] == clean[b[2].unwrap()..b[3].unwrap()] && facts.local(&text(clean, a[2].unwrap(), a[3].unwrap())).is_some() {
            clamps.push(((open + 1, close), [(a[4].unwrap(), a[5].unwrap()), (b[4].unwrap(), b[5].unwrap())], m[0].unwrap()));
        }
    }
    for m in finditer(&re(r"(?<![\w.>*])([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}?]+)\?([^;{}?]+);"), clean, part.opening + 1, part.end) {
        let (from, to) = (m[6].unwrap(), m[7].unwrap());
        let arms = split_top(clean, from, to, ":");
        let whole = split_top(clean, m[4].unwrap(), m[5].unwrap(), ",").len() == 1;
        if let ([a, b], true, true) = (&arms[..], whole, facts.local(&text(clean, m[2].unwrap(), m[3].unwrap())).is_some()) {
            clamps.push(((m[4].unwrap(), m[5].unwrap()), [*a, *b], m[0].unwrap()));
        }
    }
    let compared = re(r"(?<![<>=-])[<>]=?(?![<>=])");
    let ty = if [clean.to_vec(), super::csource::blank(header)].iter().any(|t| re(r"\bs16\b").search(t, 0).is_some()) { "s16" } else { "short" };
    let mut edits = vec![];
    clamps.sort_by_key(|c| c.2);
    for ((from, to), arms, start) in clamps {
        // the condition compares an arm: `t > 0`, `n + 1 < w->max`
        let condition: Vec<char> = cs(&squeezed(&clean[from..to]));
        let found = compared.find_all(&condition);
        // (a condition that writes would give the arms other values)
        let writes = re(r"\+\+|--(?!>)|(?<![<>])=").search(&condition, 0).is_some();
        let ([m], false) = (&found[..], writes) else { continue };
        let sides = [squeezed(&condition[..m[0].unwrap()]), squeezed(&condition[m[1].unwrap()..])];
        for (a, b) in arms {
            let (a, b) = trim_span(clean, a, b);
            let arm = squeezed(&clean[a..b]);
            let member = re(r"\A[\w.\[\]]*(?:->[\w.\[\]]*)*\Z").search(&cs(&arm), 0).is_some() && !super::aero_text::is_ident(&arm);
            if number(&arm).is_some() || member || !sides.contains(&arm) {
                continue;
            }
            if facts.range((a, b), start, STEPS).is_some_and(|range| within(range, HALFWORD)) {
                let written = text(&part.source, a, b);
                let bare = super::aero_text::is_ident(&written) || (written.starts_with('(') && match_close(&cs(&written), 0) == Some(written.chars().count() - 1));
                edits.push((a, b, cs(&if bare { format!("({ty}) {written}") } else { format!("({ty}) ({written})") })));
            }
        }
    }
    let mut out = vec![];
    if !edits.is_empty() {
        out.push((cs("clamp_arm_halfword_cast"), edit(source, &edits)));
    }
    if edits.len() > 1 {
        out.extend(edits.iter().take(6).map(|one| (cs("clamp_arm_halfword_cast_one"), edit(source, std::slice::from_ref(one)))));
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let ("clamp_arm_halfword_cast.variants", [source, name, header]) = (method, args) else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TYPES: &str = "typedef struct { u8 width; u8 height; u16 y; u16 x; s32 far; u32 flag : 3; } Layer;\n#define LAYER map->layers[cam->layer]\n";

    fn all(body: &str) -> Option<String> {
        let source = format!("{TYPES}s32 f(Cam *cam, Map *map, s32 n) {{\n    u32 x0, x1;\n    s32 t;\n    s32 u;\n{body}\n}}\n");
        variants(&cs(&source), &cs("f"), &cs("typedef short s16;")).into_iter().next().map(|(_, child)| child.iter().collect())
    }

    #[test]
    fn the_kept_arms_of_clamps_are_cast_in_one_child() {
        let child = all("    t = (LAYER->y >> 5) - 1;\n    if (t > 0) x0 = t; else x0 = 0;\n    u = LAYER->y + 0xF0;\n    x1 = (u >> 5) + 1 < LAYER->width ? ((u >> 5) + 1) : LAYER->width;\n    u = (LAYER->x >> 5);\n    u--;\n    x0 = u > 0 ? u : 0;").unwrap();
        for line in ["if (t > 0) x0 = (s16) t; else x0 = 0;", "? (s16) ((u >> 5) + 1) : LAYER->width;", "x0 = u > 0 ? (s16) u : 0;"] {
            assert!(child.contains(line), "{child}");
        }
        assert!(all("    t = LAYER->y >> 1;\n    x0 = 0 >= t ? 0 : t + 0;").is_none());
        assert!(all("    t = LAYER->y >> 1;\n    x0 = 0 >= t ? 0 : t;").unwrap().contains(": (s16) t;"));
    }

    #[test]
    fn an_arm_whose_value_may_not_fit_is_left_alone() {
        for body in [
            "    t = LAYER->y;\n    x0 = t > 0 ? t : 0;",                                    // 0xFFFF
            "    t = LAYER->far >> 5;\n    x0 = t > 0 ? t : 0;",                                 // a word member
            "    t = LAYER->flag;\n    x0 = t > 0 ? t : 0;",                                     // a bit-field
            "    t = n;\n    x0 = t > 0 ? t : 0;",                                              // a word parameter
            "    t = g(LAYER->y);\n    x0 = t > 0 ? t : 0;",                                    // a call
            "    t = 4;\n    if (n) t = n;\n    x0 = t > 0 ? t : 0;",                           // set on one path
            "    t = 4;\n    if (n) {\n        t = n;\n    }\n    x0 = t > 0 ? t : 0;",         // set in a block
            "    t = 4;\nagain:\n    x0 = t > 0 ? t : 0;\n    t = n;\n    goto again;",         // reached from elsewhere
            "    t = 4;\n    g(&t);\n    x0 = t > 0 ? t : 0;",                                 // its address taken
            "    t = LAYER->y - 0x9000;\n    x0 = t > 0 ? t : 0;",                             // below a halfword
            "    t = LAYER->y >> 5;\n    x0 = n > 0 ? t : 0;",                                 // not a clamp of t
            "    t = 4;\n    x0 = (t = n) > 0 ? t : 0;",                                       // the condition writes
        ] {
            assert!(all(body).is_none(), "{body}");
        }
    }
}
