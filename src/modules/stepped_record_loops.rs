//! Rust-only repair: every counted loop of m2c's stepped cursors and offsets written back as `for` loops that index
//! records by the counter, the whole function in one child.
//!
//! ```c
//! off = 0;                               for (i = 0; i < 8; i++) {
//! do {                                       D_800EAD98[i].m0 = 0;
//!     *(D_800EAD98 + off) = 0;      ->       D_800EAD98[i].m4 = f();
//!     *(s32 *)(D_800EAD9C + off) = f();  }
//!     i += 1; off += 0xC;
//! } while (i < 8);
//! ```
//!
//! GCC's loop pass (loop.c) strength-reduces `T[i].m` into the pointers and byte offsets the target steps, and m2c reads
//! them back as locals of its own. Those compile to other registers and another preheader, and fixing one loop or one
//! cursor at a time leaves the others wrong, so a chain of single rewrites stalls (cal-speed: 3185 -> 685). Here:
//! loops (`do {} while`, and a label with a trailing `if (..) goto`) with a counter stepped by one are processed
//! innermost first; a local stepped by a constant once per pass is `start + counter * step`; a cursor started from
//! another cursor, or a row pointer started from the outer loop's cursor inside it, resolves to the invariant base, so
//! a nested walk becomes `[i][j]`. Each access is then a member of a record whose size is the step, which GCC needs to
//! keep a scalar global's load out of the loop (a member store is in-struct, a raw `*(T *)` one is not). Children:
//! adjacent `D_` symbols at one stride declared as one record array, or casts of the address to one-member records;
//! and a typed pointer's step read in bytes (m2c's usual spelling) or in elements.
use super::csource::blank;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stepped_record_loops";
const NUM: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// (start, end, groups) of every match, in character positions.
fn all(text: &str, pattern: &str) -> Vec<(usize, usize, Vec<String>)> {
    let chars = cs(text);
    let pattern = re_m(pattern);
    finditer(&pattern, &chars, 0, chars.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(&chars, m, i))).collect()))
        .collect()
}

fn cut(text: &str, a: usize, b: usize) -> String {
    text.chars().skip(a).take(b.saturating_sub(a)).collect()
}

fn len(text: &str) -> usize {
    text.chars().count()
}

fn splice(text: &str, a: usize, b: usize, with: &str) -> String {
    format!("{}{with}{}", cut(text, 0, a), cut(text, b, len(text)))
}

fn word(name: &str) -> String {
    format!(r"(?<![\w.])(?<!->){name}\b")
}

fn mentions(text: &str, name: &str) -> usize {
    all(text, &word(name)).len()
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    let (sign, t) = t.strip_prefix('-').map_or((1, t), |r| (-1, r.trim()));
    let t = t.trim_end_matches(['u', 'U', 'l', 'L']);
    let n = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok());
    n.map(|n| sign * n)
}

fn hex(n: i64) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let a = n.unsigned_abs();
    if a < 10 { format!("{sign}{a}") } else { format!("{sign}0x{a:X}") }
}

fn size_of(ty: &str) -> i64 {
    if ty.contains('*') {
        return 4;
    }
    match ty.trim().trim_start_matches("volatile ") {
        "u8" | "s8" | "char" | "M2C_UNK8" | "void" => 1,
        "u16" | "s16" | "short" | "M2C_UNK16" => 2,
        "f64" | "s64" | "u64" => 8,
        _ => 4,
    }
}

#[derive(Clone)]
struct Access {
    /// A symbol, a parameter or a local; empty when the value is a plain number.
    base: String,
    offset: i64,
    /// (counter, bytes per pass), outermost last.
    terms: Vec<(String, i64)>,
    /// The type read or written; `None` when the address itself is used.
    ty: Option<String>,
}

struct Unit<'a> {
    /// The body between the braces, comments blanked.
    body: String,
    accesses: Vec<Access>,
    /// name -> type of the unit's `extern` declarations.
    externs: Vec<(String, String)>,
    head: &'a str,
}

struct Loop {
    start: usize,
    end: usize,
    inner: (usize, usize),
    condition: String,
    indent: String,
}

impl Unit<'_> {
    fn extern_type(&self, name: &str) -> Option<&str> {
        self.externs.iter().find(|(n, _)| n == name).map(|(_, t)| t.as_str())
    }

    /// A local's declared type, `T *` for a pointer.
    fn local_type(&self, name: &str) -> Option<String> {
        let found = all(&self.body, &format!(r"^[ \t]*((?:volatile\s+)?(?:struct\s+)?{IDENT})\s*(\**)\s*\b{name}\s*;"));
        found.iter().find(|m| m.2[0] != "return" && m.2[0] != "goto").map(|m| format!("{}{}", m.2[0], m.2[1]))
    }

    fn is_local(&self, name: &str) -> bool {
        self.local_type(name).is_some()
    }

    fn loops(&self) -> Vec<Loop> {
        let chars = cs(&self.body);
        let mut out = vec![];
        for (start, end, g) in all(&self.body, r"^([ \t]*)do\s*\{") {
            let Some(after) = close(&chars, end - 1, '{', '}') else { continue };
            let tail = all(&cut(&self.body, after, chars.len()), r"^\s*while\s*\(([^;{}]*)\)\s*;");
            let Some(tail) = tail.first().filter(|t| t.0 == 0) else { continue };
            if tail.2[0].trim() == "0" {
                continue;
            }
            out.push(Loop { start, end: after + tail.1, inner: (end, after - 1), condition: tail.2[0].clone(), indent: g[0].clone() });
        }
        let gotos = all(&self.body, &format!(r"(?:^|(?<=\}}))[ \t]*if\s*\(([^;{{}}]*)\)\s*(?:\{{\s*goto\s+({IDENT})\s*;\s*\}}|goto\s+({IDENT})\s*;)"));
        for (_, end, g) in gotos {
            let label = if g[1].is_empty() { g[2].clone() } else { g[1].clone() };
            if all(&self.body, &format!(r"\bgoto\s+{label}\b")).len() != 1 {
                continue;
            }
            let labels = all(&self.body, &format!(r"^([ \t]*){label}\s*:"));
            let Some((start, from, indent)) = labels.first().filter(|l| l.1 < end).map(|l| (l.0, l.1, l.2[0].clone())) else { continue };
            let at = all(&self.body, &format!(r"(?:^|(?<=\}}))[ \t]*if\s*\(([^;{{}}]*)\)\s*(?:\{{\s*)?goto\s+{label}\b"))[0].0;
            let mut inner = (from, at);
            let text = cut(&self.body, from, at);
            let lead = len(&text) - len(text.trim_start());
            if text.trim().starts_with('{') && close(&chars, from + lead, '{', '}') == Some(from + len(text.trim_end())) {
                inner = (from + lead + 1, from + len(text.trim_end()) - 1);
            }
            out.push(Loop { start, end, inner, condition: g[0].clone(), indent });
        }
        out
    }

    /// The value of `expr` as it stood at `at`: (base, offset). A local assigned once before and not stepped since is
    /// followed to what it was set to; anything else stays as the base it is.
    fn resolve(&self, expr: &str, at: usize, depth: usize) -> Option<(String, i64)> {
        let mut t = expr.trim();
        loop {
            let stripped = all(t, &format!(r"^\(\s*(?:{IDENT}\s*\*+|s32|u32)\s*\)\s*"));
            match stripped.first() {
                Some(m) => t = t.get(m.1..)?,
                None => break,
            }
        }
        if let Some(n) = number(t) {
            return Some((String::new(), n));
        }
        if let Some(m) = all(t, &format!(r"^\(?\s*(.+?)\s*\)?\s*([+-])\s*({NUM})$")).first() {
            let (base, offset) = self.resolve(&m.2[0], at, depth)?;
            let n = number(&m.2[2])?;
            return Some((base, if m.2[1] == "-" { offset - n } else { offset + n }));
        }
        let name = t.strip_prefix('&').unwrap_or(t).trim();
        if all(name, &format!(r"^{IDENT}$")).is_empty() {
            return None;
        }
        if t.starts_with('&') && self.is_local(name) {
            return Some((format!("&{name}"), 0));
        }
        if t.starts_with('&') || !self.is_local(name) || depth > 6 {
            return Some((name.to_string(), 0));
        }
        let before = cut(&self.body, 0, at);
        let sets = all(&before, &format!(r"(?:^|(?<=[;{{}}]))[ \t]*{name}\s*=(?!=)\s*([^;{{}}]+);"));
        let Some(last) = sets.last() else { return Some((name.to_string(), 0)) };
        let between = cut(&before, last.1, at);
        let written = !all(&between, &format!(r"(?<![\w.>]){name}\s*(?:\+=|-=|\+\+|--)")).is_empty();
        let enclosing = self.loops().into_iter().any(|l| {
            l.inner.0 <= at && at <= l.inner.1 && last.0 < l.inner.0
                && !all(&cut(&self.body, l.inner.0, l.inner.1), &format!(r"(?<![\w.>*]){name}\s*(?:\+=|-=|\+\+|--)|(?:^|(?<=[;{{}}]))[ \t]*{name}\s*=(?!=)")).is_empty()
        });
        if written || enclosing {
            return Some((name.to_string(), 0));
        }
        match self.resolve(&last.2[0], last.0, depth + 1) {
            Some(found) => Some(found),
            None => Some((name.to_string(), 0)),
        }
    }
}

/// Whether `at` sits in an `if` arm whose `else` holds `to`.
fn other_arm(body: &str, at: usize, to: usize) -> bool {
    let chars = cs(body);
    let mut open: Vec<usize> = vec![];
    for (i, c) in chars.iter().enumerate().take(at) {
        match c {
            '{' => open.push(i),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    open.into_iter().rev().any(|brace| {
        let Some(after) = close(&chars, brace, '{', '}') else { return false };
        if after > to {
            return false;
        }
        let rest = cut(body, after, chars.len());
        let Some(other) = all(&rest, r"^\s*else\b[^{;]*\{").first().map(|m| (m.0, m.1)) else { return false };
        other.0 == 0 && close(&chars, after + other.1 - 1, '{', '}').is_some_and(|end| after < to && to < end)
    })
}

struct Step {
    name: String,
    by: i64,
    at: usize,
    end: usize,
}

/// The steps made once on every pass: at the loop body's own brace depth.
fn steps(inner: &str) -> Vec<Step> {
    let pattern = format!(
        r"(?:^|(?<=[;{{}}]))[ \t]*(?:\(\s*(?:s8|u8|char)\s*\*\s*\)\s*)?({IDENT})\s*(?:(\+\+|--)|([+-])=\s*({NUM})|=\s*\1\s*([+-])\s*({NUM}))\s*;"
    );
    let chars: Vec<char> = inner.chars().collect();
    let mut out = vec![];
    for (at, end, g) in all(inner, &pattern) {
        let depth = chars[..at].iter().fold(0i32, |d, c| d + i32::from(*c == '{') - i32::from(*c == '}'));
        if depth != 0 {
            continue;
        }
        let by = match (g[1].as_str(), g[2].as_str(), g[4].as_str()) {
            ("++", _, _) => Some(1),
            ("--", _, _) => Some(-1),
            (_, "+", _) => number(&g[3]),
            (_, "-", _) => number(&g[3]).map(|n| -n),
            (_, _, "+") => number(&g[5]),
            (_, _, "-") => number(&g[5]).map(|n| -n),
            _ => None,
        };
        if let Some(by) = by {
            out.push(Step { name: g[0].clone(), by, at, end });
        }
    }
    out
}

impl Unit<'_> {
    fn access(&mut self, base: &str, offset: i64, terms: Vec<(String, i64)>, ty: Option<String>) -> String {
        self.accesses.push(Access { base: base.to_string(), offset, terms, ty });
        format!("__SR{}__", self.accesses.len() - 1)
    }

    /// Rewrites every use of the cursor in `text` (a piece of the loop body) as an access off `base`.
    #[allow(clippy::too_many_arguments)]
    fn index(&mut self, text: &str, name: &str, base: &str, start: i64, counter: &str, stride: i64, kind: &str) -> Option<String> {
        let terms = || vec![(counter.to_string(), stride)];
        let element = kind.strip_suffix('*').map(str::trim);
        let ty = r"((?:volatile\s+)?(?:struct\s+)?[A-Za-z_]\w*(?:\s*\*+)*)";
        let v = format!(r"{name}\b");
        let mut out = text.to_string();
        let replace = |unit: &mut Unit, out: &mut String, pattern: String, make: &dyn Fn(&[String]) -> Option<(String, i64, Option<String>)>| {
            loop {
                let found = all(out, &pattern).into_iter().find_map(|m| make(&m.2).map(|r| (m.0, m.1, r)));
                let Some((a, b, (base, offset, ty))) = found else { break };
                let marker = unit.access(&base, offset, terms(), ty);
                *out = splice(out, a, b, &marker);
            }
        };
        // M2C_FIELD(v, T *, K)
        replace(self, &mut out, format!(r"M2C_FIELD\(\s*{v}\s*,\s*{ty}\s*\*\s*,\s*({NUM})\s*\)"), &|g| {
            Some((base.to_string(), start + number(&g[1])?, Some(g[0].clone())))
        });
        // *(T *)(v + K), *(T *)v
        replace(self, &mut out, format!(r"\*\s*\(\s*{ty}\s*\*\s*\)\s*(?:\(\s*{v}\s*(?:\+\s*({NUM})\s*)?\)|{v}(?!\s*[\[.(]|->))"), &|g| {
            let k = if g[1].is_empty() { 0 } else { number(&g[1])? };
            Some((base.to_string(), start + k, Some(g[0].clone())))
        });
        // *(T *)(SYM + K + v), *(SYM + v), SYM[v + K]: an offset cursor added to a named thing.
        if base.is_empty() {
            let known: Vec<(String, String)> = self.externs.clone();
            let sym = |name: &str| known.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone());
            replace(self, &mut out, format!(r"\*\s*(?:\(\s*{ty}\s*\*\s*\)\s*)?\(\s*&?({IDENT})\s*(?:\+\s*({NUM})\s*)?\+\s*{v}\s*(?:\+\s*({NUM})\s*)?\)"), &|g| {
                let element = sym(&g[1])?;
                let k = if g[2].is_empty() { 0 } else { number(&g[2])? } + if g[3].is_empty() { 0 } else { number(&g[3])? };
                let read = if g[0].is_empty() { element.clone() } else { g[0].clone() };
                let scale = if element.ends_with("[]") { size_of(element.trim_end_matches("[]")) } else { 1 };
                (scale == 1).then(|| (g[1].clone(), start + k, Some(read.trim_end_matches("[]").to_string())))
            });
            replace(self, &mut out, format!(r"(?<![\w.>&])({IDENT})\[\s*(?:({NUM})\s*\+\s*)?{v}\s*(?:\+\s*({NUM})\s*)?\]"), &|g| {
                let element = sym(&g[0])?;
                let element = element.strip_suffix("[]")?.to_string();
                let k = if g[1].is_empty() { 0 } else { number(&g[1])? } + if g[2].is_empty() { 0 } else { number(&g[2])? };
                (size_of(&element) == 1).then(|| (g[0].clone(), start + k, Some(element.clone())))
            });
        }
        if let Some(element) = element.filter(|e| *e != "void") {
            replace(self, &mut out, format!(r"(?<![\w)\]]\s)(?<![\w)\]])\*\s*{v}(?!\s*[\[.(]|->)"), &|_| Some((base.to_string(), start, Some(element.to_string()))));
            replace(self, &mut out, format!(r"(?<![\w.>]){v}\[\s*({NUM})\s*\]"), &|g| {
                Some((base.to_string(), start + number(&g[0])? * size_of(element), Some(element.to_string())))
            });
        }
        // The cursor is assigned or stepped somewhere else in the loop: it is not this shape.
        if !all(&out, &format!(r"(?<![\w.>]){v}\s*(?:\+=|-=|\+\+|--)|(?:^|(?<=[;{{}}]))[ \t]*{v}\s*=(?!=)|(?&)\s*{v}|(?<![\w.>]){v}\s*->")).is_empty() {
            return None;
        }
        replace(self, &mut out, format!(r"(?<![\w.])(?<!->){v}"), &|_| Some((base.to_string(), start, None)));
        Some(out)
    }

    /// Rewrites one loop as a `for`, its cursors indexed by its counter. `None` when it has no counter.
    fn rewrite(&mut self, l: &Loop, bytes: bool) -> Option<usize> {
        let inner = cut(&self.body, l.inner.0, l.inner.1);
        if !all(&inner, r"\b(?:break|continue)\b|^[ \t]*[A-Za-z_]\w*\s*:(?!:)").is_empty() {
            return None;
        }
        let all_steps = steps(&inner);
        let condition = all(&l.condition, &format!(r"^\s*(?:\(\s*[su]32\s*\)\s*)?({IDENT})\s*(<|<=|!=|>=|>)\s*(.+?)\s*$"));
        let (_, _, c) = condition.first()?;
        let (counter, op, bound) = (c[0].clone(), c[1].clone(), c[2].clone());
        let step = all_steps.iter().find(|s| s.name == counter && s.by.abs() == 1)?;
        let written = |name: &str, text: &str| all(text, &format!(r"(?<![\w.>*]){name}\s*(?:\+=|-=|\+\+|--)|(?:^|(?<=[;{{}}]))[ \t]*{name}\s*=(?!=)")).len();
        if written(&counter, &inner) != 1 {
            return None;
        }
        let before = cut(&self.body, 0, l.start);
        let init = all(&before, &format!(r"(?<![\w.>]){counter}\s*=(?!=)\s*({NUM})\s*;")).pop()?;
        let reaching = all(&before, &format!(r"(?<![\w.>*]){counter}\s*(?:\+=|-=|\+\+|--)|(?:^|(?<=[;{{}}]))[ \t]*{counter}\s*=(?!=)"))
            .iter()
            .any(|w| w.0 >= init.1 && !other_arm(&self.body, w.0, l.start));
        if reaching {
            return None;
        }
        let from = number(&init.2[0])?;
        let up = step.by;
        if (up > 0) != (op.starts_with('<') || op == "!=") {
            return None;
        }
        let (counter_at, counter_end) = (step.at, step.end);
        let mut cursors = vec![];
        for st in &all_steps {
            if st.name == counter || written(&st.name, &inner) != 1 || !self.is_local(&st.name) {
                continue;
            }
            let kind = self.local_type(&st.name)?;
            let Some((base, mut offset)) = self.resolve(&st.name, l.start, 0) else { continue };
            if base == st.name {
                continue;
            }
            // A parameter or local of an integer type that holds a number is an offset; a pointer's step may count elements.
            let stride = match kind.strip_suffix('*') {
                Some(element) if !bytes => st.by * size_of(element.trim()),
                _ => st.by,
            };
            // start + pass * stride, with pass = (counter - from) / up
            offset -= from * stride * up;
            cursors.push((st.name.clone(), kind, base, offset, stride * up, st.at, st.end));
        }
        // Accesses of an inner loop whose base this loop steps.
        for index in 0..self.accesses.len() {
            let base = self.accesses[index].base.clone();
            if let Some(c) = cursors.iter().find(|c| c.0 == base) {
                let access = &mut self.accesses[index];
                access.base = c.2.clone();
                access.offset += c.3;
                access.terms.push((counter.clone(), c.4));
            }
        }
        let mut text = inner.clone();
        // Drop the steps last to first; a use after its step sees one pass more.
        let mut marks: Vec<(usize, usize, usize)> = cursors.iter().enumerate().map(|(i, c)| (c.5, c.6, i)).collect();
        marks.push((counter_at, counter_end, usize::MAX));
        marks.sort();
        let order: Vec<String> = cursors.iter().map(|c| c.0.clone()).collect();
        let mut pieces = vec![];
        let mut at = 0;
        for (a, b, who) in &marks {
            pieces.push((cut(&inner, at, *a), Some(*who)));
            at = *b;
        }
        pieces.push((cut(&inner, at, len(&inner)), None));
        let stepped_after = |piece: usize, who: usize| marks.iter().position(|m| m.2 == who).is_some_and(|p| p < piece);
        text.clear();
        for (number_, (piece, _)) in pieces.into_iter().enumerate() {
            let mut piece = piece;
            for (i, c) in cursors.clone().into_iter().enumerate() {
                let (name, kind, base, offset, stride, _, _) = c;
                let offset = if stepped_after(number_, i) { offset + stride * up } else { offset };
                piece = self.index(&piece, &name, &base, offset, &counter, stride, &kind)?;
            }
            if stepped_after(number_, usize::MAX) {
                for (a, b, _) in all(&piece, &word(&counter)).into_iter().rev() {
                    piece = splice(&piece, a, b, &format!("({counter} {} 1)", if up > 0 { "+" } else { "-" }));
                }
            }
            text.push_str(&piece);
        }
        let step_word = if up > 0 { "++" } else { "--" };
        let body = text.lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n");
        let written_loop = format!(
            "{i}for ({counter} = {from}; {counter} {op} {bound}; {counter}{step_word}) {{\n{body}\n{i}}}",
            i = l.indent,
            from = hex(from),
        );
        self.body = splice(&self.body, l.start, l.end, &written_loop);
        // `counter = from;` before the loop is the `for`'s own now.
        if mentions(&cut(&before, init.1, l.start), &counter) == 0 {
            self.body = splice(&self.body, init.0, init.1, "");
        }
        Some(order.len())
    }

    /// Removes cursor locals nothing reads any more: their settings and declarations.
    fn prune(&mut self, names: &[String]) {
        loop {
            let mut changed = false;
            for name in names {
                let sets = all(&self.body, &format!(r"(?:^|(?<=[;{{}}]))[ \t]*{name}\s*=(?!=)\s*[^;{{}}()]*(?:\([^;{{}}]*\))?[^;{{}}]*;"));
                let declarations = all(&self.body, &format!(r"^[ \t]*(?:volatile\s+)?(?:struct\s+)?{IDENT}\s*\**\s*\b{name}\s*;[ \t]*\n?"));
                if declarations.is_empty() || mentions(&self.body, name) != sets.len() + declarations.len() {
                    continue;
                }
                let mut spans: Vec<(usize, usize)> = sets.iter().chain(&declarations).map(|m| (m.0, m.1)).collect();
                spans.sort();
                for (a, b) in spans.into_iter().rev() {
                    self.body = splice(&self.body, a, b, "");
                }
                changed = true;
            }
            if !changed {
                break;
            }
        }
    }
}

fn address(name: &str) -> Option<i64> {
    let digits = name.strip_prefix("D_")?;
    if digits.len() != 8 {
        return None;
    }
    i64::from_str_radix(digits, 16).ok()
}

struct Record {
    symbol: String,
    stride: i64,
    start: i64,
    /// offset in the record -> (type, volatile)
    members: Vec<(i64, String, bool)>,
}

fn index_text(counter: &str, q: i64) -> String {
    match q {
        0 => counter.to_string(),
        q if q < 0 => format!("{counter} - {}", hex(-q)),
        q => format!("{counter} + {}", hex(q)),
    }
}

fn padded(members: &[(i64, String, bool)], size: i64) -> Option<String> {
    let mut at = 0;
    let mut out = String::new();
    for (offset, ty, volatile) in members {
        if *offset < at || offset % size_of(ty) != 0 {
            return None;
        }
        if *offset > at {
            out.push_str(&format!("    u8 pad{:X}[{}];\n", at, hex(offset - at)));
        }
        let volatile = if *volatile { "volatile " } else { "" };
        out.push_str(&format!("    {volatile}{ty} m{offset:X};\n"));
        at = offset + size_of(ty);
    }
    if at > size {
        return None;
    }
    if at < size {
        out.push_str(&format!("    u8 pad{:X}[{}];\n", at, hex(size - at)));
    }
    Some(out)
}

/// A one-member record view of `address`, `stride` bytes long (a row of rows for two counters), subscripted.
fn view_of(address: &str, ty: &str, terms: &[(String, i64)]) -> Option<String> {
    let size = size_of(ty);
    let mut sorted: Vec<&(String, i64)> = terms.iter().collect();
    sorted.sort_by_key(|t| -t.1.abs());
    let [first, rest @ ..] = sorted.as_slice() else { return None };
    if first.1 <= 0 || first.1 < size {
        return None;
    }
    let pad = |bytes: i64| if bytes > 0 { format!(" u8 p[{}];", hex(bytes)) } else { String::new() };
    match rest {
        [] => Some(format!("((struct {{ {ty} v;{} }} *) ({address}))[{}].v", pad(first.1 - size), first.0)),
        [second] => {
            if second.1 < size || first.1 % second.1 != 0 {
                return None;
            }
            let count = hex(first.1 / second.1);
            Some(if second.1 == size {
                format!("((struct {{ {ty} v[{count}]; }} *) ({address}))[{}].v[{}]", first.0, second.0)
            } else {
                format!("((struct {{ struct {{ {ty} v;{} }} e[{count}]; }} *) ({address}))[{}].e[{}].v", pad(second.1 - size), first.0, second.0)
            })
        }
        _ => None,
    }
}

impl Unit<'_> {
    fn flat(&self, a: &Access) -> String {
        let mut address = if a.base.is_empty() {
            String::new()
        } else if self.extern_type(&a.base).is_some_and(|t| !t.ends_with("[]") && !t.contains('*')) {
            format!("(u8 *) &{}", a.base)
        } else if a.base.starts_with('&') {
            format!("(u8 *) {}", a.base)
        } else {
            format!("(u8 *) {}", a.base)
        };
        let mut add = |part: String| {
            if !address.is_empty() {
                address.push_str(" + ");
            }
            address.push_str(&part);
        };
        if a.offset != 0 || (a.base.is_empty() && a.terms.is_empty()) {
            add(hex(a.offset));
        }
        for (counter, stride) in &a.terms {
            add(format!("{counter} * {}", hex(*stride)));
        }
        address
    }

    fn cast_view(&self, a: &Access) -> Option<String> {
        let Some(ty) = &a.ty else {
            return Some(format!("({})", self.flat(a)));
        };
        if a.base.is_empty() {
            return None;
        }
        let plain = Access { terms: vec![], ..a.clone() };
        match view_of(&self.flat(&plain), ty, &a.terms) {
            Some(v) => Some(v),
            None => Some(format!("(*({ty} *) ({}))", self.flat(a))),
        }
    }

    /// The address a `D_` name spells; a symbol with a name of its own stands alone, far from every other.
    fn address(&self, name: &str) -> Option<i64> {
        address(name).or_else(|| self.externs.iter().position(|e| e.0 == name).map(|at| (1 << 40) + ((at as i64) << 24)))
    }

    /// Adjacent symbols walked at one stride: one record array each group.
    fn records(&self) -> Vec<Record> {
        let mut found: Vec<(i64, i64, &Access)> = self
            .accesses
            .iter()
            .filter(|a| a.ty.is_some() && a.terms.len() == 1 && a.terms[0].1 > 0 && self.extern_type(&a.base).is_some())
            .filter_map(|a| Some((a.terms[0].1, self.address(&a.base)?, a)))
            .collect();
        found.sort_by_key(|f| (f.0, f.1 + f.2.offset.rem_euclid(f.0)));
        let mut out: Vec<Record> = vec![];
        for (stride, at, a) in found {
            let ty = a.ty.clone().unwrap();
            let volatile = self.head.lines().any(|l| l.contains("volatile") && !all(l, &word(&a.base)).is_empty());
            let member = at + a.offset.rem_euclid(stride);
            match out.last_mut().filter(|r| r.stride == stride && member + size_of(&ty) <= r.start + stride) {
                Some(r) => {
                    let offset = member - r.start;
                    if !r.members.iter().any(|m| m.0 == offset) {
                        r.members.push((offset, ty, volatile));
                    }
                }
                None => {
                    if at > member {
                        continue;
                    }
                    out.push(Record { symbol: a.base.clone(), stride, start: at, members: vec![(member - at, ty, volatile)] });
                }
            }
        }
        for r in &mut out {
            r.members.sort_by_key(|m| m.0);
        }
        out
    }
}

/// `M2C_FIELD(p + (j * 8), u8 *, 0x53A)` through a pointer read in the loop, `j` a counter: the member of the `j`th
/// element of an array inside what `p` points to (a typed read, where the address arithmetic compiles otherwise).
fn element_members(body: &str) -> String {
    let mut out = body.to_string();
    let mut counters: Vec<String> = all(body, &format!(r"\bfor\s*\(({IDENT}) =")).into_iter().map(|m| m.2[0].clone()).collect();
    counters.sort();
    counters.dedup();
    for counter in &counters {
        let pattern = format!(
            r"M2C_FIELD\(\s*\(\s*(__SR\d+__|{IDENT})\s*\+\s*\(\s*{counter}\s*\*\s*({NUM})\s*\)\s*\)\s*,\s*([A-Za-z_]\w*)\s*\*\s*,\s*({NUM})\s*\)"
        );
        for (a, b, g) in all(&out, &pattern).into_iter().rev() {
            let (Some(stride), Some(offset)) = (number(&g[1]), number(&g[3])) else { continue };
            let spare = stride - size_of(&g[2]);
            if spare < 0 || offset < 0 {
                continue;
            }
            let before = if offset > 0 { format!("u8 p[{}]; ", hex(offset)) } else { String::new() };
            let after = if spare > 0 { format!(" u8 q[{}];", hex(spare)) } else { String::new() };
            let text = format!("((struct {{ {before}struct {{ {} v;{after} }} e[1]; }} *) ({}))->e[{counter}].v", g[2], g[0]);
            out = splice(&out, a, b, &text);
        }
    }
    out
}

/// `i = 0; if (i < n) { for (i = 0; i < n; i++) .. }`: the guard is the `for`'s own first test.
fn unguarded(body: &str) -> String {
    let mut out = body.to_string();
    let pattern = format!(r"^[ \t]*({IDENT}) = 0;\s*if \(\1 < ([^(){{}};]+)\) \{{(?=\s*for \(\1 = 0; \1 < \2;)");
    while let Some((start, end, _)) = all(&out, &pattern).into_iter().next() {
        let chars = cs(&out);
        let Some(after) = close(&chars, end - 1, '{', '}') else { break };
        let block = cut(&out, end, after - 1);
        let Some(open) = block.chars().position(|c| c == '{') else { break };
        // the guarded block is the loop and nothing else
        if close(&cs(&block), open, '{', '}').is_none_or(|last| !cut(&block, last, len(&block)).trim().is_empty()) {
            break;
        }
        out = format!("{}{}{}", cut(&out, 0, start), block.trim_start_matches('\n').trim_end(), cut(&out, after, chars.len()));
    }
    out
}

/// Every outermost `for` that counts in its own local renamed to the first one's counter; `None` when there is no
/// second counter, or one is read outside its loop.
fn shared_counter(body: &str) -> Option<String> {
    let chars = cs(body);
    let mut loops: Vec<(String, usize, usize)> = vec![];
    for (start, end, g) in all(body, &format!(r"\bfor\s*\(({IDENT}) = [^)]*\)\s*\{{")) {
        let after = close(&chars, end - 1, '{', '}')?;
        if loops.iter().all(|l| start >= l.2) {
            loops.push((g[0].clone(), start, after));
        }
    }
    let first = loops.first()?.0.clone();
    let mut out = body.to_string();
    let mut others: Vec<String> = loops.iter().map(|l| l.0.clone()).filter(|n| *n != first).collect();
    others.dedup();
    let mut changed = false;
    for name in others {
        // Read outside its loops only as what the loop before left in it.
        let carried = all(body, &word(&name)).iter().all(|m| {
            if loops.iter().any(|l| l.0 == name && l.1 <= m.0 && m.0 < l.2) {
                return true;
            }
            let declared = all(&cut(body, m.1, m.1 + 1), "^;").len() == 1
                && !all(&cut(body, 0, m.0), &format!(r"(?:^|(?<=[;{{}}]))[ \t]*{IDENT}[ \t]+$")).is_empty();
            declared || loops.iter().filter(|l| l.1 < m.0).max_by_key(|l| l.1).is_some_and(|l| l.0 == name)
        });
        if !carried {
            continue;
        }
        for (a, b, _) in all(&out, &format!(r"^[ \t]*{IDENT}\s+{name}\s*;[ \t]*\n")).into_iter().rev() {
            out = splice(&out, a, b, "");
        }
        for (a, b, _) in all(&out, &word(&name)).into_iter().rev() {
            out = splice(&out, a, b, &first);
        }
        changed = true;
    }
    changed.then_some(out)
}

fn uncomment(text: &str) -> String {
    let chars = cs(text);
    let mut out = String::new();
    let mut at = 0;
    for (a, b, _) in all(text, r"/\*(?:[^*]|\*(?!/))*\*/|//[^\n]*") {
        out.push_str(&s(&chars[at..a]));
        at = b;
    }
    out.push_str(&s(&chars[at..]));
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let clean = s(&blank(source));
    let head = cut(&clean, 0, part.opening);
    // The signature starts after the last `;` or `}` before the body.
    let signature = head.chars().collect::<Vec<_>>().iter().rposition(|c| *c == ';' || *c == '}').map_or(0, |p| p + 1);
    let head = cut(&head, 0, signature);
    let externs: Vec<(String, String)> = all(&head, &format!(r"^[ \t]*extern\s+(?:volatile\s+)?((?:struct\s+)?{IDENT})\s*(\**)\s*({IDENT})\s*(\[[^\];]*\])?\s*;"))
        .into_iter()
        .map(|m| (m.2[2].clone(), format!("{}{}{}", m.2[0], m.2[1], if m.2[3].is_empty() { "" } else { "[]" })))
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for bytes in [true, false] {
        let mut unit = Unit { body: uncomment(&s(&source[lo..hi])), accesses: vec![], externs: externs.clone(), head: &head };
        let mut cursors: Vec<String> = vec![];
        // Innermost first; a rewritten loop is a `for`, which is not looked at again.
        let mut refused: Vec<String> = vec![];
        for _ in 0..24 {
            let mut loops = unit.loops();
            loops.sort_by_key(|l| l.end - l.start);
            let Some(l) = loops.into_iter().find(|l| !refused.contains(&cut(&unit.body, l.start, l.end))) else { break };
            let kept = (unit.body.clone(), unit.accesses.clone());
            let stepped: Vec<String> = steps(&cut(&unit.body, l.inner.0, l.inner.1)).into_iter().map(|s| s.name).collect();
            let original = cut(&unit.body, l.start, l.end);
            match unit.rewrite(&l, bytes) {
                Some(_) => cursors.extend(stepped),
                None => {
                    (unit.body, unit.accesses) = kept;
                    refused.push(original);
                }
            }
        }
        if unit.accesses.iter().all(|a| a.terms.is_empty()) {
            continue;
        }
        cursors.sort();
        cursors.dedup();
        // Copies of cursors are cursors too.
        for (_, _, g) in all(&unit.body, &format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*({IDENT})\s*;")) {
            if unit.is_local(&g[0]) && (cursors.contains(&g[0]) || cursors.contains(&g[1])) {
                cursors.push(g[0].clone());
                cursors.push(g[1].clone());
            }
        }
        // A positive literal past the signed range is stored through an unsigned member.
        for i in 0..unit.accesses.len() {
            let signed = match unit.accesses[i].ty.as_deref() {
                Some("s8") => 0x7F,
                Some("s16") => 0x7FFF,
                _ => continue,
            };
            let stores = all(&unit.body, &format!(r"__SR{i}__\s*=\s*({NUM})\s*;"));
            if stores.first().and_then(|m| number(&m.2[0])).is_some_and(|n| n > signed) {
                unit.accesses[i].ty = unit.accesses[i].ty.as_ref().map(|t| t.replace('s', "u"));
            }
        }
        for record_extern in [true, false] {
            let records = if record_extern { unit.records() } else { vec![] };
            if record_extern && records.is_empty() {
                continue;
            }
            let mut written = vec![];
            let mut taken: Vec<String> = vec![];
            for a in &unit.accesses {
                let found = records.iter().find_map(|r| {
                    let at = unit.address(&a.base)?;
                    let [(counter, stride)] = a.terms.as_slice() else { return None };
                    let from = at + a.offset - r.start;
                    (at >= r.start && at < r.start + r.stride && *stride == r.stride && (a.ty.is_none() || r.members.iter().any(|m| m.0 == from.rem_euclid(*stride))))
                        .then(|| (r, counter.clone(), from.div_euclid(*stride), from.rem_euclid(*stride), at))
                });
                let text = match found {
                    Some((r, counter, q, offset, _)) => {
                        taken.push(a.base.clone());
                        let element = format!("{}[{}]", r.symbol, index_text(&counter, q));
                        let plain = matches!(r.members.as_slice(), [(0, ty, _)] if size_of(ty) == r.stride);
                        match &a.ty {
                            Some(ty) if plain && r.members[0].1 == *ty => element,
                            Some(ty) if plain => format!("(*({ty} *) &{element})"),
                            Some(ty) if r.members.iter().any(|m| m.0 == offset && m.1 == *ty) => format!("{element}.m{offset:X}"),
                            Some(ty) => format!("(*({ty} *) &{element}.m{offset:X})"),
                            None if offset == 0 => format!("((u8 *) &{element})"),
                            None => format!("((u8 *) &{element} + {})", hex(offset)),
                        }
                    }
                    _ => match unit.cast_view(a) {
                        Some(text) => text,
                        None => unit.flat(a),
                    },
                };
                written.push(text);
            }
            let mut body = unit.body.clone();
            let mut names = cursors.clone();
            names.sort();
            names.dedup();
            // Markers go back last first: an access made inside another one holds no marker of its own.
            let mut pruned = Unit { body: body.clone(), accesses: unit.accesses.clone(), externs: externs.clone(), head: &head };
            pruned.prune(&names);
            body = pruned.body;
            let mut before = s(&source[..part.opening + 1]);
            if record_extern {
                let mut declarations = String::new();
                let mut used = vec![];
                let mut unfit = false;
                for r in &records {
                    if !taken.iter().any(|t| unit.address(t).is_some_and(|at| at >= r.start && at < r.start + r.stride)) {
                        continue;
                    }
                    if let [(0, ty, volatile)] = r.members.as_slice() {
                        if size_of(ty) == r.stride {
                            let volatile = if *volatile { "volatile " } else { "" };
                            declarations.push_str(&format!("extern {volatile}{ty} {}[];\n", r.symbol));
                            used.push(r);
                            continue;
                        }
                    }
                    let Some(members) = padded(&r.members, r.stride) else {
                        unfit = true;
                        continue;
                    };
                    declarations.push_str(&format!("typedef struct {{\n{members}}} Rec_{s};\nextern Rec_{s} {s}[];\n", s = r.symbol));
                    used.push(r);
                }
                if unfit || used.is_empty() {
                    continue;
                }
                // Every extern a record covers goes; other uses of those names become addresses in the record.
                let mut header = s(&source[..signature]);
                for (symbol, ty) in &externs {
                    let Some(at) = unit.address(symbol) else { continue };
                    let Some(r) = used.iter().find(|r| at >= r.start && at < r.start + r.stride) else { continue };
                    for (a, b, _) in all(&header, &format!(r"^[ \t]*extern\b[^;\n]*\b{symbol}\b[^;\n]*;[ \t]*\n?")).into_iter().rev() {
                        header = splice(&header, a, b, "");
                    }
                    let inside = at - r.start;
                    for (a, b, _) in all(&body, &word(symbol)).into_iter().rev() {
                        let address_of = cut(&body, 0, a).trim_end().ends_with('&');
                        let place = if inside == 0 { format!("((u8 *) {})", r.symbol) } else { format!("((u8 *) {} + {})", r.symbol, hex(inside)) };
                        let element = ty.trim_end_matches("[]");
                        let text = if address_of {
                            place
                        } else if ty.ends_with("[]") {
                            format!("(({element} *) {place})")
                        } else {
                            format!("(*({element} *) {place})")
                        };
                        let a = if address_of { cut(&body, 0, a).trim_end().chars().count() - 1 } else { a };
                        body = splice(&body, a, b, &text);
                    }
                }
                let split = if before.chars().count() > signature { cut(&before, signature, len(&before)) } else { String::new() };
                before = format!("{header}\n{declarations}{split}");
            }
            body = element_members(&body);
            for (i, text) in written.iter().enumerate().rev() {
                body = body.replace(&format!("__SR{i}__"), text);
            }
            body = unguarded(&body);
            // The loops as written, and with the loops side by side counting in one name, as the source's `i` did.
            for body in [shared_counter(&body), Some(body)].into_iter().flatten() {
                let child = cs(&format!("{before}{body}{}", s(&source[hi..])));
                if !out.iter().any(|o| o.1 == child) {
                    out.push((cs(FAMILY), child));
                }
            }
        }
    }
    out
}

type Text = Vec<char>;

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_record_loops.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|o| s(&o.1)).collect()
    }

    #[test]
    fn neighbouring_symbols_at_one_offset_are_one_record_array() {
        let out = run("extern char D_80000000[];\nextern char D_80000004[];\nvoid f(void) {\n    s32 i;\n    s32 off;\n\n    i = 0;\n    off = 0;\n    do {\n        *(D_80000000 + off) = 0;\n        *(s32 *)(D_80000004 + off) = g();\n        i += 1;\n        off += 0xC;\n    } while (i < 8);\n}\n");
        assert!(out[0].contains("for (i = 0; i < 8; i++) {\n        D_80000000[i].m0 = 0;\n        D_80000000[i].m4 = g();\n    }"), "{}", out[0]);
        assert!(out[0].contains("} Rec_D_80000000;") && !out[0].contains("off"), "{}", out[0]);
    }

    #[test]
    fn a_row_walk_off_the_outer_cursor_takes_both_counters() {
        let out = run("void f(void *arg0) {\n    s32 *p;\n    s32 i;\n    s32 j;\n    void *q;\n    void *r;\n\n    q = arg0;\n    i = 0;\n    r = q;\n    do {\n        j = 2;\n        p = q + 0xC0;\n        M2C_FIELD(r, s32 *, 0x3E4) = g;\nloop:\n        *p = 0;\n        j -= 1;\n        p -= 4;\n        if (j >= 0) {\n            goto loop;\n        }\n        q += 0xC;\n        i += 1;\n        r += 4;\n    } while (i < 4);\n}\n");
        let child = &out[0];
        assert!(child.contains("for (j = 2; j >= 0; j--) {"), "{child}");
        assert!(child.contains("((struct { s32 v[3]; } *) ((u8 *) arg0 + 0xB8))[i].v[j] = 0;"), "{child}");
        assert!(child.contains("((struct { s32 v; } *) ((u8 *) arg0 + 0x3E4))[i].v = g;") && !child.contains("goto"), "{child}");
    }

    #[test]
    fn a_count_down_and_a_plain_array_keep_their_symbols() {
        let out = run("extern s16 D_80000100;\nextern s16 D_80000200[];\nvoid f(void) {\n    s32 i;\n    char *p;\n    char *q;\n\n    i = 9;\n    p = &D_80000100;\n    do {\n        *(s16 *)p = 0;\n        i -= 1;\n        p -= 2;\n    } while (i >= 0);\n    i = 0;\n    q = D_80000200;\n    do {\n        g(*(s16 *)q);\n        q += 2;\n        i += 1;\n    } while (i < 4);\n}\n");
        assert!(out[0].contains("extern s16 D_80000100[];") && out[0].contains("D_80000100[i - 9] = 0;"), "{}", out[0]);
        assert!(out[0].contains("g(D_80000200[i]);") && !out[0].contains("char *q"), "{}", out[0]);
    }

    #[test]
    fn a_guarded_loop_loses_its_guard_and_reads_an_element_member() {
        let out = run("extern char D_80000000[];\nvoid f(void) {\n    s32 i;\n    s32 j;\n    s32 off;\n\n    i = 0;\n    if (i < n) {\n        off = 0;\n        do {\n            j = 0;\n            do {\n                g(M2C_FIELD((*(s32 *)(D_80000000 + off) + (j * 8)), u8 *, 0x10));\n                j += 1;\n            } while (j < 3);\n            i += 1;\n            off += 0x30;\n        } while (i < n);\n    }\n}\n");
        assert!(!out[0].contains("if (i < n)"), "{}", out[0]);
        assert!(out[0].contains("->e[j].v") && out[0].contains("struct { u8 p[0x10]; struct { u8 v; u8 q[7]; } e[1]; }"), "{}", out[0]);
    }

    #[test]
    fn a_loop_without_cursors_is_left_alone() {
        assert!(run("void f(void) {\n    s32 i;\n\n    i = 0;\n    do {\n        g(i);\n        i += 1;\n    } while (i < 4);\n}\n").is_empty());
    }
}
