//! Rust-only repair: two packed reads of one record (`x = ((p->hi << 8) | p->lo) + K;`, the same for `y`), written as a
//! `static inline` helper that stores both through out-parameters.
//!
//! m2c spreads the two values over scaffolding locals and frame words (`sp4 = (..) + K; t = (..); sp0 = t; t2 = t + K;
//! sp0 = t2;`). The games read a position through `static inline void get_pos(Obj *o, s32 *x, s32 *y)`: `*x` and `*y` are
//! frame words of the caller, `K` is added to both after both reads, and `o->pos` is loaded inside. Where the helper is
//! called twice around a call, `K` lives in a caller local that the helper also sets through a pointer, so the target
//! keeps it in a saved register; a literal in the helper is loaded again. Two GBA functions (old_agbcc -mthumb-interwork
//! -O2): 490 -> 0 (the shared constant), 1210 -> 1065 (the literal; then the handle resolve reaches 0).
//!
//! Same program: a run of plain assignments to locals is evaluated by substitution, and it is replaced only when every
//! local read after it holds one of the two values. A run with one packed read, of the offsets a pair of the function
//! has, calls the same helper with a second result nobody reads (the compiler drops those loads, as it did in the target).
//!
//! Why no JSON rule: the values are found by evaluating a run whose locals and order differ per draft, and what may be
//! dropped needs the reads after it.
//!
//! Children: the constant shared through a pointer and literal, each with the record's pointer loaded inside the helper
//! and by the caller.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, Edit};
use super::run_weight_scope::{block_statements, inner};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "packed_pair_out_helper",
    families: &["packed_pair_out_helper"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "packed_pair_out_helper";
const HELPER: &str = "repair_packed_pair";
/// The longest run of statements evaluated.
const RUN: usize = 16;
type Text = Vec<char>;

/// The value of a local after part of a run.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Name(String),
    Number(i64),
    /// `before` + the base + `after`: `M2C_FIELD(base, u16 *, 0xE)`, `((Rec *) base)->m`.
    Load(Box<Value>, String, String),
    Binary(&'static str, Box<Value>, Box<Value>),
    /// A call, kept as written: only the run's first statement may make one.
    Call(String),
}

struct Reader<'a> {
    text: &'a [char],
    at: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while self.text.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.space();
        let found = self.text[self.at.min(self.text.len())..].starts_with(&cs(token));
        self.at += if found { token.len() } else { 0 };
        found
    }

    /// `x`, or nothing when the text is not wholly a value this reader knows.
    fn whole(text: &[char]) -> Option<Value> {
        let mut reader = Reader { text, at: 0 };
        let value = reader.binary(0)?;
        reader.space();
        (reader.at == text.len()).then_some(value)
    }

    fn binary(&mut self, level: usize) -> Option<Value> {
        const LEVELS: [&[&str]; 3] = [&["|"], &["<<"], &["+", "-"]];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        loop {
            self.space();
            let rest = &self.text[self.at..];
            let Some(op) = LEVELS[level].iter().find(|op| rest.starts_with(&cs(op))) else { return Some(left) };
            // `||`, `|=`, `<<=`, `->`, `++`
            if rest.get(op.len()).is_some_and(|c| "|=>+-<".contains(*c)) {
                return None;
            }
            self.at += op.len();
            left = Value::Binary(op, Box::new(left), Box::new(self.binary(level + 1)?));
        }
    }

    fn unary(&mut self) -> Option<Value> {
        self.space();
        if self.eat("(") {
            // `((Rec *) base)->member`: the cast is part of how the member is read
            let start = self.at;
            if let Some(cast) = re(&format!(r"\s*\(\s*{IDENT}\s*\*\s*\)")).match_at(self.text, start) {
                let before: String = self.text[start - 1..cast[1].unwrap()].iter().collect();
                self.at = cast[1].unwrap();
                let base = self.unary()?;
                if !self.eat(")") {
                    return None;
                }
                return self.members(base, format!("{before} "), ")".into(), true);
            }
            let value = self.binary(0)?;
            return if self.eat(")") { self.members(value, String::new(), String::new(), false) } else { None };
        }
        let rest = &self.text[self.at..];
        if let Some(number) = re(r"(0[xX][0-9a-fA-F]+|\d+)[uUlL]*(?![\w.])").match_at(rest, 0) {
            let digits: String = rest[number[2].unwrap()..number[3].unwrap()].iter().collect();
            self.at += number[1].unwrap();
            let hex = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X"));
            return hex.map_or_else(|| digits.parse().ok(), |h| i64::from_str_radix(h, 16).ok()).map(Value::Number);
        }
        let name = re(IDENT).match_at(rest, 0)?;
        let name: String = rest[..name[1].unwrap()].iter().collect();
        self.at += name.len();
        if !self.eat("(") {
            return self.members(Value::Name(name), String::new(), String::new(), false);
        }
        if name == "M2C_FIELD" {
            let base = self.binary(0)?;
            let rest = &self.text[self.at..];
            let tail = re(r"\s*,\s*[\w ]+\**\s*,\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\)").match_at(rest, 0)?;
            let after: String = rest[..tail[1].unwrap()].iter().collect();
            self.at += tail[1].unwrap();
            return self.members(Value::Load(Box::new(base), "M2C_FIELD(".into(), after), String::new(), String::new(), false);
        }
        let mut depth = 1;
        let open = self.at - 1;
        while depth > 0 {
            depth += match self.text.get(self.at)? {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            self.at += 1;
        }
        let arguments: String = self.text[open..self.at].iter().collect();
        self.members(Value::Call(format!("{name}{arguments}")), String::new(), String::new(), false)
    }

    /// `value` with the `->member` after it, if there is one; `needed`: it must be there.
    fn members(&mut self, value: Value, before: String, after: String, needed: bool) -> Option<Value> {
        let rest = &self.text[self.at..];
        match re(&format!(r"\s*->\s*{IDENT}(?!\s*(?:->|\[|\.|\())")).match_at(rest, 0) {
            Some(m) => {
                let member: String = rest[..m[1].unwrap()].iter().filter(|c| !c.is_whitespace()).collect();
                self.at += m[1].unwrap();
                Some(Value::Load(Box::new(value), before, format!("{after}{member}")))
            }
            None => (!needed).then_some(value),
        }
    }
}

impl Value {
    /// The value with the run's locals written out.
    fn fill(&self, known: &BTreeMap<String, Value>) -> Value {
        match self {
            Value::Name(n) => known.get(n).unwrap_or(self).clone(),
            Value::Load(base, before, after) => Value::Load(Box::new(base.fill(known)), before.clone(), after.clone()),
            Value::Binary(op, a, b) => Value::Binary(op, Box::new(a.fill(known)), Box::new(b.fill(known))),
            _ => self.clone(),
        }
    }

    fn calls(&self) -> bool {
        match self {
            Value::Call(_) => true,
            Value::Load(base, ..) => base.calls(),
            Value::Binary(_, a, b) => a.calls() || b.calls(),
            _ => false,
        }
    }

    fn text(&self) -> String {
        match self {
            Value::Name(n) | Value::Call(n) => n.clone(),
            Value::Number(n) if *n > 9 => format!("{n:#X}").replace("0X", "0x"),
            Value::Number(n) => n.to_string(),
            Value::Load(base, before, after) => format!("{before}{}{after}", base.text()),
            Value::Binary(op, a, b) => format!("({} {op} {})", a.text(), b.text()),
        }
    }
}

/// `((HI << n) | LO) + K` with both loads from `base`.
#[derive(Clone, Debug, PartialEq)]
struct Packed {
    base: Value,
    /// The packed value without the constant, its base written `p`.
    read: String,
    /// `+ 0xFFFF8800`
    step: String,
}

fn packed(value: &Value) -> Option<Packed> {
    let Value::Binary(op @ ("+" | "-"), sum, k) = value else { return None };
    let Value::Number(k) = **k else { return None };
    let Value::Binary("|", high, low) = &**sum else { return None };
    let Value::Binary("<<", high, shift) = &**high else { return None };
    let (Value::Number(shift), Value::Load(one, b1, a1), Value::Load(two, b2, a2)) = (&**shift, &**high, &**low) else { return None };
    (one == two).then(|| Packed {
        base: (**one).clone(),
        read: format!("({b1}p{a1} << {shift}) | {b2}p{a2}"),
        step: format!("{op}= {}", Value::Number(k).text()),
    })
}

/// A run of assignments: `known` is what each local it writes holds after it.
struct Run {
    from: usize,
    to: usize,
    known: BTreeMap<String, Value>,
}

/// The simple statements in a statement, one-shot loops opened: none when it is anything else.
fn simple(clean: &[char], (from, to, compound): (usize, usize, bool), out: &mut Vec<(usize, usize)>) -> bool {
    if !compound {
        out.push((from, to));
        return true;
    }
    let text = &clean[from..to];
    let Some(open) = re(r"do\s*\{").match_at(text, 0) else { return false };
    let Some(shut) = re(r"\}\s*while\s*\(\s*0\s*\)\s*;?\s*\Z").search(text, 0) else { return false };
    let inside = block_statements(clean, from + open[1].unwrap(), from + shut[0].unwrap());
    !inside.is_empty() && inside.into_iter().all(|one| simple(clean, one, out))
}

fn word(name: &str) -> String {
    format!(r"(?<![\w.])(?<!->){}\b", escape(&cs(name)).iter().collect::<String>())
}

/// Where `name` is mentioned in `clean[from..to]`.
fn mentions(clean: &[char], name: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    finditer(&re(&word(name)), clean, from, to).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

/// Whether the mention `at` writes the local or takes its address.
fn writes(clean: &[char], at: (usize, usize)) -> bool {
    re(r"\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)").match_at(clean, at.1).is_some()
        || re(r"(?:(?&)|\+\+|--)\s*\(*\s*\Z").search(&clean[at.0.saturating_sub(8)..at.0], 0).is_some()
}

/// The runs of a block that begin at statement `first`, one per length.
fn runs(clean: &[char], list: &[(usize, usize, bool)], first: usize, locals: &[String]) -> Vec<Run> {
    let assign = re(&format!(r"({IDENT})\s*([-+|]|<<)?=(?!=)\s*(.*?)\s*;\s*\Z"));
    let mut known: BTreeMap<String, Value> = BTreeMap::new();
    let mut out = vec![];
    for (n, &one) in list[first..].iter().take(RUN).enumerate() {
        let mut parts = vec![];
        if !simple(clean, one, &mut parts) {
            break;
        }
        for (k, &(from, to)) in parts.iter().enumerate() {
            let text = &clean[from..to];
            let Some(m) = assign.match_at(text, 0) else { return out };
            let get = |g: usize| -> String { text[m[2 * g].unwrap()..m[2 * g + 1].unwrap()].iter().collect() };
            let name = get(1);
            let Some(mut value) = Reader::whole(&text[m[6].unwrap()..m[7].unwrap()]) else { return out };
            if !locals.contains(&name) || value.calls() && (n, k) != (0, 0) {
                return out;
            }
            if m[4].is_some() {
                let op = ["+", "-", "|", "<<"].into_iter().find(|op| *op == get(2)).unwrap();
                value = Value::Binary(op, Box::new(Value::Name(name.clone())), Box::new(value));
            }
            let value = value.fill(&known);
            known.insert(name, value);
        }
        out.push(Run { from: list[first].0, to: one.1, known: known.clone() });
    }
    out
}

/// One call of the helper: the statements it replaces and the locals it writes.
#[derive(Clone)]
struct Call {
    from: usize,
    to: usize,
    base: Value,
    x: String,
    y: String,
    renames: Vec<Edit>,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((start, _)) = super::csource::find(source, name) else { return vec![] };
    let clean = &part.clean;
    let has = |p: &str| re(p).search(&clean[part.opening..part.end], 0).is_some();
    if re(&format!(r"\b{HELPER}\b")).search(clean, 0).is_some() || !has(r"<<") || has(r"\b(?:goto|asm|__asm__|volatile|static)\b") {
        return vec![];
    }
    // the locals declared once on lines of their own: only those can be dropped or passed by address
    let line = re(&format!(r"(?<=[;{{}}])[ \t]*\n[ \t]*((?:{IDENT}[ \t]+)?{IDENT})\b[ \t]*(\**)[ \t]*\b({IDENT})[ \t]*(?=;)"));
    let mut declared: Vec<(String, String, (usize, usize))> = vec![];
    let mut at = part.opening;
    while let Some(m) = line.search(&clean[..part.end], at) {
        at = m[1].unwrap();
        let get = |g: usize| -> String { clean[m[2 * g].unwrap()..m[2 * g + 1].unwrap()].iter().collect() };
        if !matches!(get(1).split_whitespace().next(), Some("return" | "goto" | "else" | "case")) {
            let break_ = clean[..m[2].unwrap()].iter().rposition(|&c| c == '\n').unwrap();
            declared.push((get(3), format!("{}{}", get(1), get(2)), (break_, at + 1)));
        }
    }
    let twice: Vec<String> = declared.iter().filter(|d| declared.iter().filter(|o| o.0 == d.0).count() > 1).map(|d| d.0.clone()).collect();
    declared.retain(|d| !twice.contains(&d.0));
    let locals: Vec<String> = declared.iter().map(|d| d.0.clone()).collect();
    let words: Vec<&String> = declared.iter().filter(|d| matches!(d.1.as_str(), "s32" | "int")).map(|d| &d.0).collect();

    let looped = |at: usize| {
        finditer(&re(r"\b(?:for|while)\s*\("), clean, part.opening, at).iter().any(|m| {
            // a loop's block holds `at` when its braces are still open there
            let mut depth = 0i64;
            let mut opened = false;
            for &c in &clean[m[1].unwrap()..at] {
                depth += (c == '{') as i64 - (c == '}') as i64;
                opened |= c == '{';
                if opened && depth <= 0 || !opened && c == ';' {
                    return false;
                }
            }
            opened
        }) || finditer(&re(r"\bdo\s*\{"), clean, part.opening, at).iter().any(|m| {
            let end = super::pattern_repairs::close(clean, m[1].unwrap() - 1, '{', '}').unwrap_or(part.end);
            end > at && re(r"\s*while\s*\(\s*0\s*\)").match_at(clean, end).is_none()
        })
    };
    let blocks: Vec<Vec<(usize, usize, bool)>> = inner(clean, part.opening + 1, part.end - 1).into_iter().map(|(a, b)| block_statements(clean, a, b)).collect();

    // The pairs first: they say what the two reads and the constant are.
    let mut calls: Vec<Call> = vec![];
    let mut shape: Option<(Packed, Packed)> = None;
    for list in &blocks {
        let mut first = 0;
        while first < list.len() {
            let mut taken = None;
            if !looped(list[first].0) {
                for run in runs(clean, list, first, &locals) {
                    let Some((call, one, two)) = pair(clean, &run, &words, part.end) else { continue };
                    if shape.as_ref().is_some_and(|(a, b)| a.read != one.read || b.read != two.read || a.step != one.step) {
                        continue;
                    }
                    shape = Some((one, two));
                    taken = Some(call);
                    break;
                }
            }
            match taken {
                Some(call) => {
                    first = list.iter().position(|s| s.0 >= call.to).unwrap_or(list.len());
                    calls.push(call);
                }
                None => first += 1,
            }
        }
    }
    let Some((one, two)) = shape else { return vec![] };
    // Then the runs with one of the two reads, whose other value nothing reads.
    let pairs = calls.clone();
    let mut fresh = false;
    for list in &blocks {
        for first in 0..list.len() {
            if looped(list[first].0) || calls.iter().any(|c| list[first].0 < c.to && c.from < list[first].1) {
                continue;
            }
            let found = runs(clean, list, first, &locals).into_iter().find_map(|run| single(clean, &run, list, &one, &two, &pairs));
            if let Some(call) = found.filter(|call| !calls.iter().any(|c| call.from < c.to && c.from < call.to)) {
                fresh = true;
                calls.push(call);
            }
        }
    }
    calls.sort_by_key(|c| c.from);

    let top = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let mut out: Vec<(Text, Text)> = vec![];
    for shared in [true, false] {
        for inside in [true, false] {
            let loads: Vec<Option<(&Value, String)>> = calls
                .iter()
                .map(|c| match &c.base {
                    Value::Load(object, before, after) if inside => Some((&**object, format!("{before}o{after}"))),
                    _ => None,
                })
                .collect();
            let load = loads[0].as_ref().map(|l| l.1.clone());
            if inside && (load.is_none() || loads.iter().any(|l| l.as_ref().map(|l| &l.1) != load.as_ref())) {
                continue;
            }
            let (object, prologue) = match &load {
                Some(load) => ("o", format!("    void *p = {load};\n")),
                None => ("p", String::new()),
            };
            let (parameter, set, add) = if shared {
                let (op, k) = one.step.split_once(' ').unwrap();
                (", s32 *k", format!("    *k = {k};\n"), format!("{op} *k"))
            } else {
                ("", String::new(), one.step.clone())
            };
            let helper = format!(
                "static inline void {HELPER}(void *{object}, s32 *x, s32 *y{parameter}) {{\n{prologue}    *x = {};\n    *y = {};\n{set}    *x {add};\n    *y {add};\n}}\n\n",
                one.read, two.read
            );
            let mut edits: Vec<Edit> = vec![(top, top, cs(&helper))];
            for (call, load) in calls.iter().zip(&loads) {
                let base = load.as_ref().map_or(&call.base, |l| l.0).text();
                let k = if shared { ", &pair_k" } else { "" };
                edits.push((call.from, call.to, cs(&format!("{HELPER}({base}, &{}, &{}{k});", call.x, call.y))));
                edits.extend(call.renames.iter().cloned());
            }
            // the locals only the runs named
            let kept = |n: &str| {
                calls.iter().any(|c| c.x == n || c.y == n || re(&word(n)).search(&cs(&c.base.text()), 0).is_some())
                    || mentions(clean, n, part.opening, part.end).iter().any(|&(a, b)| {
                        !declared.iter().any(|d| d.2 .0 <= a && b <= d.2 .1) && !calls.iter().any(|c| c.from <= a && b <= c.to || c.renames.iter().any(|r| r.0 == a))
                    })
            };
            let mut last = part.opening + 1;
            for (n, _, span) in &declared {
                last = last.max(span.1);
                if !kept(n) && calls.iter().any(|c| !mentions(clean, n, c.from, c.to).is_empty()) {
                    edits.push((span.0, span.1, vec![]));
                }
            }
            let mut extra = String::new();
            if fresh {
                extra.push_str("\n    s32 pair_x;\n    s32 pair_y;");
            }
            if shared {
                extra.push_str("\n    s32 pair_k;");
            }
            // after the function's own declarations, but never past the first statement
            let head = declared.iter().map(|d| d.2 .1).filter(|&e| e <= calls[0].from).max().filter(|&e| block_of(clean, part.opening, e)).unwrap_or(part.opening + 1);
            if !extra.is_empty() {
                edits.push((head, head, cs(&extra)));
            }
            let child = edit(source, &edits);
            if !out.iter().any(|(_, t)| *t == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

/// Whether `at` is directly in the function's own block.
fn block_of(clean: &[char], opening: usize, at: usize) -> bool {
    !clean[opening + 1..at].contains(&'{')
}

/// The run as a call with two results: every local read after it holds one of two packed values of one record.
fn pair(clean: &[char], run: &Run, words: &[&String], end: usize) -> Option<(Call, Packed, Packed)> {
    let live: Vec<(&String, &Value)> = run.known.iter().filter(|(n, _)| !mentions(clean, n, run.to, end).is_empty()).collect();
    let mut sorts: Vec<Packed> = vec![];
    for (_, value) in &live {
        let value = packed(value)?;
        if !sorts.contains(&value) {
            sorts.push(value);
        }
    }
    let [one, two] = sorts.as_slice() else { return None };
    if one.base != two.base || one.step != two.step || one.read == two.read {
        return None;
    }
    // the record's earlier word is the first result
    let place = |p: &Packed| -> i64 {
        re(r"(?:,\s*|->[A-Za-z_]*?)(?:0[xX])?([0-9A-Fa-f]+)\)*\s*<<").search(&cs(&p.read), 0).and_then(|m| {
            let digits: String = cs(&p.read)[m[2].unwrap()..m[3].unwrap()].iter().collect();
            i64::from_str_radix(&digits, 16).ok()
        }).unwrap_or(0)
    };
    let (one, two) = if place(one) <= place(two) { (one.clone(), two.clone()) } else { (two.clone(), one.clone()) };
    let mut renames: Vec<Edit> = vec![];
    let mut results = vec![];
    for wanted in [&one, &two] {
        let names: Vec<&String> = live.iter().filter(|(_, v)| packed(v).as_ref() == Some(wanted)).map(|(n, _)| *n).collect();
        // the one whose address the function already takes is the frame word
        let addressed = |n: &&String| re(&format!(r"(?&)\s*{}\b", n)).search(&clean[run.to..end], 0).is_some();
        let result = *names.iter().find(|n| addressed(n)).unwrap_or(&names[0]);
        if !words.contains(&result) {
            return None;
        }
        for other in names.iter().filter(|n| **n != result) {
            let reads = mentions(clean, other, run.to, end);
            let last = reads.last()?.1;
            if reads.iter().any(|&m| writes(clean, m)) || mentions(clean, result, run.to, last).iter().any(|&m| writes(clean, m)) {
                return None;
            }
            renames.extend(reads.into_iter().map(|(a, b)| (a, b, cs(result))));
        }
        results.push(result.clone());
    }
    let (y, x) = (results.pop()?, results.pop()?);
    Some((Call { from: run.from, to: run.to, base: one.base.clone(), x, y, renames }, one, two))
}

/// The run as a call whose other result nothing reads: one live local, read only until a statement of its block sets it.
fn single(clean: &[char], run: &Run, list: &[(usize, usize, bool)], one: &Packed, two: &Packed, pairs: &[Call]) -> Option<Call> {
    let end = list.last()?.1;
    // the next call that sets a local as a whole ends what the run's value reaches
    let reach = |n: &str| pairs.iter().filter(|c| c.from >= run.to && c.from < end && (c.x == n || c.y == n)).map(|c| c.from).min();
    let live: Vec<(&String, &Value)> = run.known.iter().filter(|(n, _)| !mentions(clean, n, run.to, reach(n).unwrap_or(clean.len())).is_empty()).collect();
    let [(name, value)] = live.as_slice() else { return None };
    let value = packed(value)?;
    let first = value.read == one.read;
    if value.step != one.step || !first && value.read != two.read {
        return None;
    }
    let reads = mentions(clean, name, run.to, reach(name)?);
    if reads.iter().any(|&m| writes(clean, m)) {
        return None;
    }
    let result = if first { "pair_x" } else { "pair_y" };
    Some(Call {
        from: run.from,
        to: run.to,
        base: value.base,
        x: "pair_x".into(),
        y: "pair_y".into(),
        renames: reads.into_iter().map(|(a, b)| (a, b, cs(result))).collect(),
    })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packed_pair_out_helper.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const ONE: &str = "void f(void) {\n    s32 sp0;\n    s32 sp4;\n    s32 t;\n    void *o;\n    void *p;\n\n    o = get();\n    if (o != NULL) {\n        p = M2C_FIELD(o, M2C_UNK **, 0x18);\n        sp0 = (M2C_FIELD(p, u16 *, 0xE) << 8); t = sp0 | M2C_FIELD(p, u8 *, 0xD);\n        sp4 = ((M2C_FIELD(p, u16 *, 0x12) << 8) | M2C_FIELD(p, u8 *, 0x11)) + 0xFFFF8800;\n        sp0 = t;\n        t += 0xFFFF8800;\n        clip(&t, &sp4);\n        draw(t, sp4);\n    }\n}\n";
    const TWO: &str = "void f(void) {\n    s32 sp0;\n    s32 sp4;\n    s32 a;\n    s32 b;\n    s32 low;\n    void *q;\n    void *p;\n    void *r;\n\n    q = own();\n    p = M2C_FIELD(q, M2C_UNK **, 0x18);\n    sp4 = ((M2C_FIELD(p, u16 *, 0xE) << 8) | M2C_FIELD(p, u8 *, 0xD)) + 0xFFFF8800;\n    low = sp4 - M2C_FIELD(q, s32 *, 0x2C);\n    r = M2C_FIELD(get(), M2C_UNK **, 0x18);\n    a = (M2C_FIELD(r, u16 *, 0xE) << 8) | M2C_FIELD(r, u8 *, 0xD);\n    sp0 = a;\n    sp4 = ((M2C_FIELD(r, u16 *, 0x12) << 8) | M2C_FIELD(r, u8 *, 0x11)) + 0xFFFF8800;\n    do { do { b = a + 0xFFFF8800; } while (0); } while (0);\n    sp0 = b;\n    if (b < low) {\n        sp0 = low;\n    }\n    clip(&sp0, &sp4);\n    draw(sp0, sp4);\n}\n";

    #[test]
    fn a_pair_becomes_one_call() {
        let out = all(ONE);
        assert_eq!(out.len(), 4, "{out:#?}");
        assert!(out[2].starts_with("static inline void repair_packed_pair(void *o, s32 *x, s32 *y) {\n    void *p = M2C_FIELD(o, M2C_UNK **, 0x18);\n    *x = (M2C_FIELD(p, u16 *, 0xE) << 8) | M2C_FIELD(p, u8 *, 0xD);\n    *y = (M2C_FIELD(p, u16 *, 0x12) << 8) | M2C_FIELD(p, u8 *, 0x11);\n    *x += 0xFFFF8800;\n    *y += 0xFFFF8800;\n}\n"), "{}", out[2]);
        assert!(out[2].contains("    if (o != NULL) {\n        repair_packed_pair(o, &t, &sp4);\n        clip(&t, &sp4);\n"), "{}", out[2]);
        assert!(!out[2].contains("s32 sp0;") && !out[2].contains("void *p;"), "{}", out[2]);
        assert!(out[3].contains("repair_packed_pair(M2C_FIELD(o, M2C_UNK **, 0x18), &t, &sp4);"), "{}", out[3]);
    }

    #[test]
    fn a_lone_read_calls_the_same_helper_and_the_constant_is_shared() {
        let out = all(TWO);
        assert_eq!(out.len(), 4, "{out:#?}");
        assert!(out[0].contains("    *k = 0xFFFF8800;\n    *x += *k;\n    *y += *k;\n}\n"), "{}", out[0]);
        assert!(out[0].contains("    q = own();\n    repair_packed_pair(q, &pair_x, &pair_y, &pair_k);\n    low = pair_x - M2C_FIELD(q, s32 *, 0x2C);\n    repair_packed_pair(get(), &sp0, &sp4, &pair_k);\n    if (sp0 < low) {\n"), "{}", out[0]);
        assert!(out[0].contains("    s32 pair_x;\n    s32 pair_y;\n    s32 pair_k;\n"), "{}", out[0]);
    }

    #[test]
    fn a_value_read_later_that_is_neither_result_stops_it() {
        assert!(all(&ONE.replace("draw(t, sp4);", "draw(sp0, sp4);")).is_empty());
        // another record's word, or another constant
        assert!(all(&ONE.replace("M2C_FIELD(p, u8 *, 0x11)", "M2C_FIELD(o, u8 *, 0x11)")).is_empty());
        assert!(all(&ONE.replace("t += 0xFFFF8800;", "t += 0xFFFF8000;")).is_empty());
        // the first result written before the copy is read
        assert!(all(&TWO.replace("    if (b < low)", "    sp0 = low;\n    if (b < low)")).is_empty());
    }

    #[test]
    fn a_call_or_a_store_inside_the_run_stops_it() {
        assert!(all(&ONE.replace("        sp0 = t;\n", "        touch(p);\n        sp0 = t;\n")).is_empty());
        assert!(all(&ONE.replace("        sp0 = t;\n", "        M2C_FIELD(p, u16 *, 0x12) = 0;\n        sp0 = t;\n")).is_empty());
    }

    #[test]
    fn a_run_in_a_loop_stays() {
        assert!(all(&ONE.replace("if (o != NULL) {", "while (o != NULL) {")).is_empty());
    }
}
