//! ido_frame_words_fit: an IDO frame that is too large, made the target's by taking exactly the spare words' locals away.
//!
//! ```text
//! rows: addiu $sp, $sp, -0x40 | -0x50
//!
//! void **sp38;                                s32 *temp_t0;
//! s32 *temp_t0;                               void **temp_v1;
//! s32 temp_v0;                                s32 var_a3;
//! void **temp_v1;                      ->
//! s32 var_a3;                                 temp_v1 = arg0->m8;
//! temp_v1 = arg0->m8;                         var_a3 = g(temp_v1);
//! sp38 = temp_v1;                             if (var_a3 == 5) {
//! temp_v0 = g(temp_v1);
//! var_a3 = temp_v0;
//! if (temp_v0 == 5) {
//! ```
//!
//! Why (IDO 5.3 and 7.1 `-O2`; measured, the compiler's source was not read): every declared scalar reserves a home, in a
//! register or not, so each of m2c's copies (`spNN` for the compiler's own spill slot, `var_x = temp_x`, a second
//! temporary for a second value) makes the frame a word larger. The code is otherwise exact, so the score is a few stack
//! rows, and taking one local away of three needed leaves it there: the rows say how many words go, and only children
//! that lose that many are offered.
//!
//! Not a rule: it counts the words from the diff's two frame sizes and searches the sets of removals that add up to them,
//! each checked against every use of both locals.
//!
//! Where the target spills to words of its own frame, the locals that live across a call are declared there as well: the
//! first declared has the highest home, and the right number in the wrong order costs a row for every spill.
//!
//! What goes: a local nobody reads, a value read from the same place again wherever nothing was written since, a copy that always equals its source, a copy that carries on from its source, a value
//! read once in the next statement, a sum of values that never change, and the second of two locals of one type whose
//! uses are apart. Nothing whose address is taken, and no value past a loop that could bring the other one back.

use std::collections::HashSet;

use super::integer_repair_support::{address_taken, edit, view, View};
use super::pattern_repairs::{finditer, group, re};
use super::wave6m_util::{decode_rows, Rows};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_frame_words_fit";
const LIMIT: usize = 16;
/// The states kept for each number of words taken away.
const KEPT: usize = 10;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows", "asm"],
    order: 63,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Span = (usize, usize);

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<usize> {
    match t.strip_prefix("0x") {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

/// The words the candidate's frame has too many, when its stack rows are a good part of what differs.
fn surplus(rows: &Rows) -> Option<usize> {
    let frame = re(r"^\s*addiu \$sp, \$sp, -(0x[0-9a-fA-F]+|\d+)\s*$");
    let at = |cell: &[char]| frame.search(cell, 0).and_then(|m| number(&string(group(cell, &m, 1))));
    let (target, own) = rows.iter().find_map(|(_, t, c)| Some((at(t)?, at(c)?)))?;
    let marked = rows.iter().filter(|r| r.0.iter().any(|c| !c.is_whitespace())).count();
    let stack = rows.iter().filter(|r| r.0.contains(&'s')).count();
    let spare = own.checked_sub(target)?;
    (spare > 0 && spare <= 0x40 && spare % 4 == 0 && (stack > 2 || stack * 4 >= marked)).then_some(spare / 4)
}

struct Local {
    ty: String,
    /// The bytes its home takes.
    size: usize,
    name: String,
    /// The declaration's line.
    line: Span,
}

/// The function's leading declarations of one number or pointer each, and where its statements start.
fn locals(body: &[char]) -> (Vec<Local>, usize) {
    let plain = re(r"\s*((?:(?:register|unsigned|signed|struct|const|static|volatile)\s+)*[A-Za-z_]\w*)([\s*]+)([A-Za-z_]\w*)\s*((?:\[[^\]]*\]\s*)*)(=[^;]*|,[^;]*)?;");
    let record = re(r"\s*(?:struct|union)\b[^{};()=]*\{");
    let (mut found, mut at): (Vec<Local>, usize) = (vec![], 0);
    loop {
        if let Some(m) = record.match_at(body, at) {
            let Some(end) = closing(body, m[1].unwrap() - 1).and_then(|e| body[e..].iter().position(|&c| c == ';').map(|k| e + k + 1)) else { break };
            at = end;
            continue;
        }
        let Some(m) = plain.match_at(body, at) else { break };
        let base = string(group(body, &m, 1));
        if ["return", "goto", "else", "break", "continue"].contains(&base.as_str()) {
            break;
        }
        let end = m[1].unwrap();
        let stars = group(body, &m, 2).iter().filter(|&&c| c == '*').count();
        let size = match base.as_str() {
            _ if stars > 0 => 4,
            "s32" | "u32" | "f32" | "int" | "float" | "long" | "unsigned int" | "M2C_UNK" | "M2C_UNK32" => 4,
            "s16" | "u16" | "short" | "M2C_UNK16" => 2,
            "s8" | "u8" | "char" | "M2C_UNK8" => 1,
            _ => 0,
        };
        if size > 0 && m[8] == m[9] && m[10].is_none() {
            let start = body[..m[2].unwrap()].iter().rposition(|&c| c == '\n').map_or(m[2].unwrap(), |k| k + 1);
            let line = end + body[end..].iter().take_while(|&&c| c == ' ' || c == '\t').count();
            let stop = if body.get(line) == Some(&'\n') { line + 1 } else { end };
            // several on one line lose only their own words
            let start = if body[start..m[2].unwrap()].iter().all(|c| c.is_whitespace()) { start } else { m[2].unwrap() };
            found.push(Local { ty: format!("{base} {}", "*".repeat(stars)), size, name: string(group(body, &m, 3)), line: (start, stop) });
        }
        at = end;
    }
    (found, at)
}

/// The bracket closing the one at `open`.
fn closing(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, c) in t.iter().enumerate().skip(open) {
        match c {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Read,
    /// `name = value;` standing alone: the statement and the value.
    Set(Span, Span),
    /// Any other write.
    Write,
}

#[derive(Clone, Debug)]
struct Use {
    at: usize,
    end: usize,
    kind: Kind,
}

/// The body as the moves read it.
struct Body<'a> {
    text: &'a [char],
    from: usize,
    loops: Vec<Span>,
}

impl<'a> Body<'a> {
    fn new(text: &'a [char], from: usize) -> Self {
        let mut loops = vec![];
        for m in finditer(&re(r"\b(for|while|do)\b"), text, from, text.len()) {
            let (at, end) = (m[0].unwrap(), m[1].unwrap());
            let open = end + text[end..].iter().take_while(|c| c.is_whitespace()).count();
            if text.get(open) == Some(&'(') {
                let Some(close) = closing(text, open) else { continue };
                let next = close + 1 + text[close + 1..].iter().take_while(|c| c.is_whitespace()).count();
                // (`while (0);` closes a `do`)
                let stop = match text.get(next) {
                    Some('{') => closing(text, next),
                    _ => text[next.min(text.len())..].iter().position(|&c| c == ';').map(|k| next + k),
                };
                loops.push((at, stop.unwrap_or(text.len())));
            } else if let Some(close) = (text.get(open) == Some(&'{')).then(|| closing(text, open)).flatten() {
                if re(r"\s*while\s*\(\s*0\s*\)").match_at(text, close + 1).is_none() {
                    let stop = text[close..].iter().position(|&c| c == ';').map_or(text.len(), |k| close + k);
                    loops.push((at, stop));
                }
            }
        }
        for m in finditer(&re(r"\bgoto\s+(\w+)\s*;"), text, from, text.len()) {
            let label = string(group(text, &m, 1));
            if let Some(l) = re(&format!(r"(?<=[;{{}}:\s]){label}\s*:")).search(&text[..m[0].unwrap()], from) {
                loops.push((l[0].unwrap(), m[1].unwrap()));
            }
        }
        Body { text, from, loops }
    }

    /// Every use of `name` after the declarations, in order.
    fn uses(&self, name: &str) -> Vec<Use> {
        let t = self.text;
        finditer(&re(&format!(r"(?<![\w.]){name}\b")), t, self.from, t.len())
            .iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(a, _)| a < 2 || t[a - 1] != '>' || t[a - 2] != '-')
            .map(|(at, end)| {
                let next = end + t[end..].iter().take_while(|c| c.is_whitespace()).count();
                let mut back = at;
                while back > 0 && t[back - 1].is_whitespace() {
                    back -= 1;
                }
                let stepped = re(r"\+\+|--|(?:[-+*/%&|^]|<<|>>)=").match_at(t, next).is_some() || back >= 2 && (t[back - 2..back] == ['+', '+'] || t[back - 2..back] == ['-', '-']);
                let set = t.get(next) == Some(&'=') && t.get(next + 1) != Some(&'=');
                let alone = back == 0 || back <= self.from || matches!(t[back - 1], ';' | '{' | '}');
                let kind = if stepped || set && !alone {
                    Kind::Write
                } else if set {
                    let stop = self.stop(next);
                    Kind::Set((at, stop + 1), (next + 1, stop))
                } else {
                    Kind::Read
                };
                Use { at, end, kind }
            })
            .collect()
    }

    /// The `;` that ends the statement at `at`.
    fn stop(&self, at: usize) -> usize {
        let mut depth = 0i32;
        for (k, c) in self.text.iter().enumerate().skip(at) {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ';' if depth <= 0 => return k,
                _ => {}
            }
        }
        self.text.len().saturating_sub(1)
    }

    fn after(&self, at: usize) -> usize {
        at + self.text[at..].iter().take_while(|c| c.is_whitespace()).count()
    }

    /// Where the block around `at` ends.
    fn block_end(&self, at: usize) -> usize {
        let mut depth = 0i32;
        for (k, c) in self.text.iter().enumerate().skip(at) {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth < 0 {
                        return k;
                    }
                }
                _ => {}
            }
        }
        self.text.len()
    }

    /// Where the block around `at` starts.
    fn block_start(&self, at: usize) -> usize {
        let mut depth = 0i32;
        for k in (0..at).rev() {
            match self.text[k] {
                '}' => depth += 1,
                '{' => {
                    depth -= 1;
                    if depth < 0 {
                        return k;
                    }
                }
                _ => {}
            }
        }
        0
    }

    /// Where memory may be written up to `to`: the ends of calls (their arguments are read before), and every
    /// assignment but a local's own statement.
    fn events(&self, local: &dyn Fn(&str) -> bool, to: usize) -> Vec<usize> {
        let t = self.text;
        let mut out = vec![];
        for m in finditer(&re(r"([A-Za-z_]\w*|\))\s*\("), t, self.from, to) {
            let word = string(group(t, &m, 1));
            if ["if", "while", "for", "switch", "return", "sizeof", "M2C_FIELD", "M2C_BITWISE"].contains(&word.as_str()) {
                continue;
            }
            // `(cast)(`: a call through a pointer reads the same, and is one more place to stop at
            out.push(closing(t, m[1].unwrap() - 1).unwrap_or(to));
        }
        for m in finditer(&re(r"\+\+|--|(?<![=!<>])=(?!=)"), t, self.from, to) {
            let at = m[0].unwrap();
            let end = self.stop(at);
            let line = t[self.from..at].iter().rposition(|c| ";{}".contains(*c)).map_or(self.from, |k| self.from + k + 1);
            if !local(string(&t[line..at]).trim()) {
                // (what it stores is read before)
                out.push(end.max(at));
            }
        }
        out
    }

    /// The statement's span with its line, when it has the line to itself.
    fn whole_line(&self, s: Span) -> Span {
        let start = self.text[..s.0].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
        let end = s.1 + self.text[s.1..].iter().take_while(|&&c| c == ' ' || c == '\t').count();
        if self.text[start..s.0].iter().all(|c| c.is_whitespace()) && self.text.get(end) == Some(&'\n') && start >= self.from.min(start) {
            (start, end + 1)
        } else {
            s
        }
    }
}

fn is_local(value: &str) -> bool {
    re(r"\A[A-Za-z_]\w*\Z").search(&cs(value), 0).is_some()
}

/// Whether the value calls something, and whether it writes anything.
fn effects(value: &str) -> (bool, bool) {
    let t = cs(value);
    let calls = finditer(&re(r"([A-Za-z_]\w*)\s*\("), &t, 0, t.len()).iter().any(|m| !["M2C_FIELD", "M2C_BITWISE", "sizeof"].contains(&string(group(&t, m, 1)).as_str()));
    // a call through a pointer: `)(` whose first bracket is no cast
    let casts = re(r"\(\s*(?:(?:unsigned|signed|struct|const)\s+)*(?:[su](?:8|16|32|64)|f32|f64|int|void|char|float|short|long|[A-Za-z_]\w*\s*\*)[\s*]*\)");
    let bare = edit(&t, &finditer(&casts, &t, 0, t.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), vec![' '])).collect::<Vec<_>>());
    let through = re(r"\)\s*\(").search(&bare, 0).is_some();
    let writes = re(r"\+\+|--|(?<![=!<>])=(?!=)|\bvolatile\b").search(&t, 0).is_some();
    (calls || through, writes)
}

/// Two types a local may have without another conversion or another step.
fn alike(a: &str, b: &str) -> bool {
    a == b || matches!((a, b), ("s32 ", "M2C_UNK ") | ("M2C_UNK ", "s32 "))
}

/// How likely the local goes that way (lowest first), its bytes, and the body without it.
type Move = (usize, usize, Text);

/// The bodies with one local less.
fn moves(text: &[char], raw: &[char], arrays: &HashSet<String>) -> Vec<Move> {
    let (locals, from) = locals(text);
    let body = Body::new(text, from);
    let mut out: Vec<Move> = vec![];
    let known: Vec<(&Local, Vec<Use>)> = locals
        .iter()
        .filter(|l| !address_taken(&text[from..], &cs(&l.name)))
        // a block's own local of the same name is another one
        .filter(|l| finditer(&re(&format!(r"\b(?:[su](?:8|16|32|64)|f32|f64|int|void|char|float|M2C_UNK)\b[\s*]+{}\b", l.name)), text, 0, text.len()).len() <= 1)
        .map(|l| (l, body.uses(&l.name)))
        .collect();
    let say = |s: Span| string(&text[s.0..s.1]).trim().to_string();
    let find = |name: &str| known.iter().find(|k| k.0.name == name);
    let child = |gone: &Local, dropped: Vec<Span>, put: Vec<(Span, String)>| -> Text {
        let mut edits = vec![(gone.line.0, gone.line.1, vec![])];
        edits.extend(dropped.into_iter().map(|s| body.whole_line(s)).map(|s| (s.0, s.1, vec![])));
        edits.extend(put.into_iter().map(|(s, t)| (s.0, s.1, cs(&t))));
        edit(raw, &edits)
    };
    let sets = |uses: &[Use]| -> Vec<(usize, Span, Span)> {
        uses.iter().filter_map(|u| if let Kind::Set(s, v) = u.kind { Some((u.at, s, v)) } else { None }).collect()
    };
    let written = |uses: &[Use]| uses.iter().any(|u| u.kind == Kind::Write);
    let renamed = |uses: &[Use], out_of: &[Span], to: &str| -> Vec<(Span, String)> {
        uses.iter().filter(|u| !out_of.iter().any(|s| s.0 <= u.at && u.at < s.1)).map(|u| ((u.at, u.end), to.to_string())).collect()
    };
    for (x, uses) in &known {
        let own = sets(uses);
        let reads: Vec<&Use> = uses.iter().filter(|u| u.kind == Kind::Read).collect();
        if written(uses) {
            continue;
        }
        // nobody reads it
        if reads.is_empty() {
            if own.iter().all(|s| effects(&say(s.2)) == (false, false)) {
                out.push((0, x.size, child(x, own.iter().map(|s| s.1).collect(), vec![])));
            }
            continue;
        }
        let spans: Vec<Span> = own.iter().map(|s| s.1).collect();
        let sources: HashSet<String> = own.iter().map(|s| say(s.2)).collect();
        let single = sources.iter().next().filter(|s| sources.len() == 1 && is_local(s)).and_then(|s| find(s));
        if let Some((y, theirs)) = single.filter(|k| alike(&k.0.ty, &x.ty) || k.0.ty.contains('*') && x.ty.contains('*') && fielded(text, uses)) {
            let source = sets(theirs);
            // `x = y;` right after every value of y: always the same
            let always = !written(theirs) && !source.is_empty() && source.iter().all(|s| spans.iter().any(|c| c.0 == body.after(s.1 .1)));
            // or y's last value, copied once it stays
            let first = spans[0].0;
            let stays = theirs.iter().filter(|u| u.kind != Kind::Read).all(|u| u.at < first)
                && !theirs.iter().filter(|u| u.kind != Kind::Read).any(|u| reads.iter().any(|r| u.at < r.at && r.at < first));
            if always || stays {
                out.push((1, x.size, child(x, spans.clone(), renamed(uses, &spans, &y.name))));
            }
        }
        // `arg0 = arg0_in;`: the parameter itself, which nothing writes
        if let [source] = &sources.iter().collect::<Vec<_>>()[..] {
            let parameter = is_local(source) && find(source).is_none() && (**source == format!("{}_in", x.name) || re(r"\Aarg\w+\Z").search(&cs(source), 0).is_some() && fielded(text, uses));
            if parameter && !address_taken(&text[from..], &cs(source)) && body.uses(source).iter().all(|u| u.kind == Kind::Read) {
                out.push((1, x.size, child(x, spans.clone(), renamed(uses, &spans, source))));
            }
        }
        // the parameter or local it copies carries on under its name
        for &(at, copy, value) in &own {
            let Some((y, theirs)) = find(&say(value)).filter(|k| alike(&k.0.ty, &x.ty)) else { continue };
            let source = sets(theirs);
            let [set] = source[..] else { continue };
            if written(theirs) || set.0 > at || uses.iter().any(|u| set.0 < u.at && u.at < at) {
                continue;
            }
            let clear = theirs.iter().filter(|u| u.kind == Kind::Read && u.at > copy.1).all(|r| {
                !own.iter().any(|s| s.0 > at && s.0 < r.at)
                    && !body.loops.iter().any(|l| l.0 <= r.at && r.at <= l.1 && !(l.0 <= set.0 && at <= l.1) && own.iter().any(|s| s.0 != at && l.0 <= s.0 && s.0 <= l.1))
            });
            if clear && theirs.iter().all(|u| u.at >= set.0) {
                out.push((2, y.size, child(y, vec![copy], renamed(theirs, &[copy], &x.name))));
            }
        }
        if let [set] = own[..] {
            let value = say(set.2);
            let (calls, writes) = effects(&value);
            // the conversion the local made
            let doubled = cut(x, &value) || matches!(x.ty.as_str(), "f32 " | "float ") && re(r"\d\.\d*(?![\dfF])").search(&cs(&value), 0).is_some();
            let put = if doubled || x.ty.contains('*') && !fielded(text, uses) { format!("(({}) ({value}))", x.ty.trim()) } else { format!("({value})") };
            let next = body.after(set.1 .1);
            // read once, in the next statement
            if let ([read], false) = (&reads[..], writes) {
                let head = re(r"(for|while|do|else|case|default)\b|[{}]").match_at(text, next).is_some();
                let branch = re(r"if\s*\(").match_at(text, next);
                let stop = match &branch {
                    Some(m) => closing(text, m[1].unwrap() - 1).unwrap_or(0),
                    None => body.stop(next),
                };
                let rest = string(&text[next..stop.max(next)]);
                let quiet = !calls || !effects(&rest).0 && !rest.contains("&&") && !rest.contains("||") && !rest.contains('?');
                if !head && next <= read.at && read.at < stop && quiet && !rest.contains(':') {
                    out.push((3, x.size, child(x, vec![set.1], vec![((read.at, read.end), put.clone())])));
                }
            }
            // a sum of what never changes, written where it is read: no memory, only casts, sums, products and arrays
            let t = cs(&value);
            let casts = re(r"\(\s*(?:(?:unsigned|signed|struct)\s+)*[A-Za-z_]\w*\s*\*+\s*\)|\(\s*(?:[su](?:8|16|32)|int|f32)\s*\)");
            let bare = edit(&t, &finditer(&casts, &t, 0, t.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), vec![' '])).collect::<Vec<_>>());
            let steady = !calls && !writes && re(r"\A[\w\s+*().&-]*\Z").search(&bare, 0).is_some() && re(r"(?:\A|[(+*-])\s*\*|M2C_|&\s*(?!D_)|[\w)]\s*\.").search(&bare, 0).is_none_or(|m| bare[..m[1].unwrap()].last().is_some_and(|c| c.is_ascii_digit()));
            let words: Vec<String> = finditer(&re(r"(?<![\w.])[A-Za-z_]\w*"), &bare, 0, bare.len()).iter().map(|m| string(group(&bare, m, 0))).collect();
            let array = |w: &str| arrays.contains(w) || finditer(&re(&format!(r"\b{w}\b")), &bare, 0, bare.len()).iter().all(|m| bare[..m[0].unwrap()].iter().rev().find(|c| !c.is_whitespace()) == Some(&'&'));
            let fixed = |w: &String| array(w) || body.uses(w).iter().all(|u| u.kind == Kind::Read || u.at < set.0 && !body.loops.iter().any(|l| l.0 <= u.at && u.at <= l.1));
            let named = |w: &String| array(w) || find(w).is_some() || re(r"\Aarg\w+\Z").search(&cs(w), 0).is_some();
            if steady && !words.is_empty() && words.iter().all(|w| named(w) && fixed(w)) && reads.iter().all(|r| r.at > set.0) {
                out.push((3, x.size, child(x, vec![set.1], reads.iter().map(|r| ((r.at, r.end), put.clone())).collect())));
            }
        }
        // read again wherever it is used: every value is the same expression, and nothing is written since the last
        if let [value] = &sources.iter().cloned().collect::<Vec<_>>()[..] {
            let t = cs(value);
            let words: Vec<String> = finditer(&re(r"(?<![\w.])[A-Za-z_]\w*"), &t, 0, t.len()).iter().map(|m| string(group(&t, m, 0))).collect();
            let fixed = words.iter().filter_map(|w| find(w)).all(|(_, theirs)| theirs.iter().all(|u| u.kind == Kind::Read || u.at < own[0].0));
            let whole = |at: usize| (body.block_start(at), body.block_end(at));
            let last = reads.last().map_or(0, |r| r.at);
            let fresh = own[0].0 < reads[0].at && whole(own[0].0).1 > last && {
                let events = body.events(&|n| known.iter().any(|k| k.0.name == n), last);
                reads.iter().all(|r| {
                    let mended = |w: usize| own.iter().any(|s| s.0 > w && s.0 < r.at && whole(s.0).0 <= w);
                    events.iter().all(|&w| w >= r.at || w < own[0].0 || mended(w))
                        && !body.loops.iter().any(|l| l.0 <= r.at && r.at <= l.1 && l.0 > own[0].0 && events.iter().any(|&w| l.0 <= w && w <= l.1))
                })
            };
            if fresh && fixed && effects(value) == (false, false) && !words.contains(&x.name) && !words.is_empty() && (reads.len() > 1 || own.len() > 1) {
                out.push((4, x.size, child(x, spans.clone(), reads.iter().map(|r| ((r.at, r.end), if cut(x, value) { format!("(({}) ({value}))", x.ty.trim()) } else { format!("({value})") })).collect())));
            }
        }
        // another local of its type whose uses are over: the nearest one before
        let Some(first) = apart(&body, uses) else { continue };
        let mut before: Vec<(usize, &Local)> = known
            .iter()
            .filter(|(y, _)| y.name != x.name && y.ty == x.ty)
            .filter_map(|(y, theirs)| {
                let start = apart(&body, theirs)?;
                let last = theirs.last()?.at;
                let mixed = body.loops.iter().any(|l| {
                    let inside = |u: &Use| l.0 <= u.at && u.at <= l.1;
                    uses.iter().any(inside) && theirs.iter().any(inside) && !(l.0 <= first && l.0 <= start)
                });
                (last < first && !mixed).then_some((last, *y))
            })
            .collect();
        before.sort_by_key(|b| std::cmp::Reverse(b.0));
        for (k, (_, y)) in before.into_iter().take(2).enumerate() {
            out.push((4 + k, x.size, child(x, vec![], renamed(uses, &[], &y.name))));
        }
    }
    out.sort_by_key(|m| m.0);
    out
}

/// The local may hold less than the value: it is narrow, and the value isn't read from memory as its type.
fn cut(x: &Local, value: &str) -> bool {
    x.size < 4 && !(value.starts_with("M2C_FIELD(") && value.contains(&format!(", {} *,", x.ty.trim())) && value.matches("M2C_FIELD(").count() == 1 && closing(&cs(value), 9) == Some(value.chars().count() - 1))
}

/// Every use of the pointer is one m2c gives a type of its own, so what it points to doesn't matter.
fn fielded(text: &[char], uses: &[Use]) -> bool {
    uses.iter().all(|u| {
        let next = text[u.end..].iter().find(|c| !c.is_whitespace());
        let before = text[..u.at].iter().rev().find(|c| !c.is_whitespace());
        next.is_some_and(|c| ",);=".contains(*c)) && !before.is_some_and(|c| "*+-".contains(*c))
    })
}

/// Where the first value is set, when every other use follows it in its block.
fn apart(body: &Body, uses: &[Use]) -> Option<usize> {
    let first = uses.first()?;
    let Kind::Set(_, value) = first.kind else { return None };
    let end = body.block_end(first.at);
    (uses.last()?.at < end && !uses.iter().skip(1).any(|u| u.at < value.1)).then_some(first.at)
}

fn parts(source: &[char], name: &[char]) -> Option<(View, Span)> {
    let part = view(source, name)?;
    let base = part.opening + 1;
    let end = base + part.body().len();
    Some((part, (base, end)))
}

/// The frame's size and the words of it the target loads or stores.
fn homes(asm: &[char]) -> Option<(usize, Vec<usize>)> {
    let top = re(r"\baddiu\s+\$sp,\s*\$sp,\s*-(\w+)").search(asm, 0).and_then(|m| number(&string(group(asm, &m, 1)).to_lowercase()))?;
    let access = re(r"\b(?:sw|swc1|lw|lwc1)\s+\$(?!ra|s\d|fp|f2\d|f30)\w+,\s*(\w+)\(\$sp\)");
    let mut at: Vec<usize> = finditer(&access, asm, 0, asm.len()).iter().filter_map(|m| number(&string(group(asm, m, 1)).to_lowercase())).filter(|&a| a < top && a % 4 == 0).collect();
    at.sort_unstable();
    at.dedup();
    Some((top, at))
}

/// The child with the locals that live across a call declared where the target's frame has its spills.
fn arranged(source: &[char], name: &[char], asm: &[char]) -> Vec<Text> {
    let (Some((part, (base, _))), Some((top, spills))) = (parts(source, name), homes(asm)) else { return vec![] };
    let text = part.body();
    let (locals, from) = locals(text);
    // a record, an array or a narrow local among them has a home this doesn't place
    if text[..from].iter().filter(|&&c| c == ';').count() != locals.len() || locals.windows(2).any(|w| w[0].line.1 > w[1].line.0) {
        return vec![];
    }
    let slots: Vec<usize> = (0..locals.len()).filter(|k| top.checked_sub(4 * (k + 1)).is_some_and(|a| spills.contains(&a))).collect();
    if slots.is_empty() || slots.len() > 3 {
        return vec![];
    }
    let body = Body::new(text, from);
    let calls: Vec<Span> = finditer(&re(r"([A-Za-z_]\w*)\s*\("), text, from, text.len())
        .iter()
        .filter(|m| !["if", "while", "for", "switch", "return", "sizeof", "M2C_FIELD", "M2C_BITWISE"].contains(&string(group(text, m, 1)).as_str()))
        .filter_map(|m| Some((m[0]?, closing(text, m[1]? - 1)?)))
        .collect();
    let lives: Vec<usize> = (0..locals.len())
        .filter(|&k| {
            let uses = body.uses(&locals[k].name);
            uses.iter().any(|u| matches!(u.kind, Kind::Set(s, _) if calls.iter().any(|c| c.0 >= s.1 && uses.iter().any(|r| r.kind == Kind::Read && r.at > c.1))))
        })
        .collect();
    let mut orders: Vec<Vec<usize>> = vec![vec![]];
    for _ in &slots {
        orders = orders.iter().flat_map(|o| lives.iter().filter(|l| !o.contains(l)).map(|l| [o.clone(), vec![*l]].concat()).collect::<Vec<_>>()).collect();
    }
    orders
        .into_iter()
        .take(6)
        .map(|chosen| {
            let mut rest = (0..locals.len()).filter(|k| !chosen.contains(k));
            let order: Vec<usize> = (0..locals.len()).filter_map(|k| slots.iter().position(|s| *s == k).map(|p| chosen[p]).or_else(|| rest.next())).collect();
            let edits: Vec<_> = locals.iter().zip(&order).map(|(l, &k)| (base + l.line.0, base + l.line.1, source[base + locals[k].line.0..base + locals[k].line.1].to_vec())).collect();
            edit(source, &edits)
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char], rows: &Rows, asm: &[char]) -> Vec<(Text, Text)> {
    let Some(spare) = surplus(rows) else { return vec![] };
    // the symbols whose names are addresses
    let arrays: HashSet<String> = finditer(&re(r"\bextern\b[^;=(){}]*?\b([A-Za-z_]\w*)\s*\["), source, 0, source.len()).iter().map(|m| string(group(source, m, 1))).collect();
    let mut level: Vec<(usize, usize, Text)> = vec![(0, 0, source.to_vec())];
    let mut found: Vec<(usize, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let spare = spare * 4;
    while !level.is_empty() {
        let mut next: Vec<(usize, usize, Text)> = vec![];
        for (cost, taken, state) in &level {
            let Some((part, (base, end))) = parts(state, name) else { continue };
            for (rank, size, body) in moves(part.body(), &state[base..end], &arrays) {
                let child = [&state[..base], &body[..], &state[end..]].concat();
                if taken + size <= spare + 4 && seen.insert(child.clone()) {
                    next.push((cost + rank, taken + size, child));
                }
            }
        }
        next.sort_by_key(|n| n.0);
        // the frame is a multiple of eight: a word less or more may give the same one, the exact number first
        let fits = next.iter().filter(|n| n.1 + 4 >= spare).take(LIMIT);
        found.extend(fits.map(|(cost, taken, t)| (usize::from(taken.abs_diff(spare) > 1) * 100 + cost, t.clone())));
        next.truncate(KEPT);
        level = next;
    }
    found.sort_by_key(|f| f.0);
    let mut lists: Vec<Vec<Text>> = [0, 1].iter().map(|k| found.iter().filter(|f| f.0 / 100 == *k).map(|f| f.1.clone()).collect()).collect();
    lists[0].truncate(LIMIT * 5 / 8);
    let left = LIMIT - lists[0].len();
    lists[1].truncate(left);
    let fits = lists.concat();
    // the likeliest few with their spills in place too, right after them
    let mut out: Vec<Text> = vec![];
    for (k, t) in fits.iter().enumerate() {
        let placed = if k < 4 { arranged(t, name, asm) } else { vec![] };
        for c in std::iter::once(t.clone()).chain(placed) {
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "ido_frame_words_fit.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &decode_rows(a[2]), &text(a.get(3).copied().unwrap_or("")));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, target: &str, own: &str) -> Vec<String> {
        let rows = vec![(cs("s"), cs(&format!("addiu $sp, $sp, -{target}")), cs(&format!("addiu $sp, $sp, -{own}")))];
        variants(&cs(src), &cs("f"), &rows, &[]).iter().map(|(_, t)| string(t)).collect()
    }

    const COPIES: &str = "void f(void *arg0) {\n    void **sp38;\n    s32 temp_v0;\n    s32 var_a3;\n    void **temp_v1;\n\n    temp_v1 = h(arg0);\n    sp38 = temp_v1;\n    temp_v0 = g(temp_v1);\n    var_a3 = temp_v0;\n    if (temp_v0 == 5) {\n        sp38 = temp_v1;\n        var_a3 = k(sp38);\n    }\n    e(var_a3, temp_v1);\n}\n";

    #[test]
    fn copies_go_as_many_as_the_frame_has_too_many() {
        let out = run(COPIES, "0x20", "0x28");
        let both = "void f(void *arg0) {\n    s32 var_a3;\n    void **temp_v1;\n\n    temp_v1 = h(arg0);\n    var_a3 = g(temp_v1);\n    if (var_a3 == 5) {\n        var_a3 = k(temp_v1);\n    }\n    e(var_a3, temp_v1);\n}\n";
        assert_eq!(out[0], both);
        assert!(run(COPIES, "0x28", "0x28").is_empty() && run(COPIES, "0x28", "0x20").is_empty());
    }

    #[test]
    fn spilled_locals_are_declared_where_the_target_spills() {
        let rows = vec![(cs("s"), cs("addiu $sp, $sp, -0x20"), cs("addiu $sp, $sp, -0x28"))];
        let asm = "addiu $sp, $sp, -0x20\nsw $ra, 0x14($sp)\nsw $v1, 0x1C($sp)\n";
        let out: Vec<String> = variants(&cs(COPIES), &cs("f"), &rows, &cs(asm)).iter().map(|(_, t)| string(t)).collect();
        assert!(out.iter().any(|t| t.contains("{\n    void **temp_v1;\n    s32 var_a3;\n\n")), "{out:?}");
    }

    #[test]
    fn a_value_read_again_needs_no_local() {
        let src = "void f(void *arg0) {\n    s32 a;\n\n    a = M2C_FIELD(arg0, s32 *, 0);\n    if (a & 1) {\n        g(arg0);\n        a = M2C_FIELD(arg0, s32 *, 0);\n    }\n    if (a & 2) {\n        h(arg0);\n    }\n}\n";
        assert!(run(src, "0x20", "0x24")[0].contains("if ((M2C_FIELD(arg0, s32 *, 0)) & 2) {"));
        let flat = src.replace("        g(arg0);\n        a = M2C_FIELD(arg0, s32 *, 0);\n", "        g(arg0);\n");
        assert!(run(&flat, "0x20", "0x24").is_empty());
    }

    #[test]
    fn a_value_past_a_loop_keeps_its_local() {
        // b is set after a's last use in the text, but the loop brings a back
        let src = "void f(s32 arg0) {\n    s32 a;\n    s32 b;\n\n    a = g(arg0);\n    while (h()) {\n        k(a);\n        b = g(2);\n        k(b);\n        k(b);\n    }\n}\n";
        assert!(run(src, "0x20", "0x24").iter().all(|t| t.contains("s32 b;") && t.contains("s32 a;")));
        let apart = "void f(s32 arg0) {\n    s32 a;\n    s32 b;\n\n    a = g(arg0);\n    k(a);\n    k(a);\n    b = g(2);\n    k(b);\n    k(b);\n}\n";
        assert!(run(apart, "0x20", "0x24")[0].contains("a = g(2);\n    k(a);\n    k(a);"));
        // the address of one is taken
        assert!(run(&apart.replace("k(a);\n    b", "k(&a);\n    b"), "0x20", "0x24").is_empty());
    }

    #[test]
    fn a_call_moves_only_past_quiet_code() {
        let src = "void f(s32 arg0) {\n    s32 a;\n\n    a = g(arg0);\n    k(h(), a);\n}\n";
        assert!(run(src, "0x20", "0x24").is_empty());
        let quiet = src.replace("k(h(), a)", "D_10 = a + 1");
        assert!(run(&quiet, "0x20", "0x24")[0].contains("    D_10 = (g(arg0)) + 1;\n"));
    }
}
