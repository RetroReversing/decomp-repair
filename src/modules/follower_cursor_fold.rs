//! A second cursor that only ever sits a fixed distance from another one, written back as that one plus the distance.
//! m2c writes loop.c's own derived pointer as a user variable (`q = p + 0x24;` stepped beside `p`), and a user cursor
//! is a second induction variable: GCC allocates it its own register and initialises it before the hoisted invariants,
//! so no spelling of the rest matches. Cases: a matrix converter (245 -> 0), a car pair walk (2396 -> 360), a display
//! list walker (225 -> 0), a record filler (2915 -> 80) and a guarded clear loop (155 -> 0).
//!
//! A rule cannot say it: every use of the follower takes the leader's name and the distance from the two set
//! statements, and the distance is added to each use's own offset.
//!
//! Two forms: the follower stepped with the leader (any loop, any use), and a follower never stepped whose offsets
//! carry the loop counter times the leader's step (`M2C_FIELD(q, T *, i * S + k)`), where the leader's step also moves
//! below the folded uses.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "follower_cursor_fold",
    families: &["follower_cursor_fold"],
    needs: &["source", "name"],
    order: 2001,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "follower_cursor_fold";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn trim(t: &str) -> &str {
    t.trim()
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest.trim()),
        None => (false, t),
    };
    let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse::<i64>().ok()?,
    };
    Some(if neg { -v } else { v })
}

fn literal(v: i64) -> String {
    let a = v.unsigned_abs();
    let digits = if a > 9 { format!("0x{a:X}") } else { a.to_string() };
    if v < 0 { format!("-{digits}") } else { digits }
}

fn plus(base: &str, v: i64) -> String {
    match v {
        0 => base.to_string(),
        v if v < 0 => format!("{base} - {}", literal(-v)),
        v => format!("{base} + {}", literal(v)),
    }
}

/// The declared type of a local or parameter whose arithmetic is in bytes: a byte pointer, `void *`, or a word integer
/// holding an address. `None` for anything that scales (a `s16 *`).
fn byte_type(clean: &str, name: &str) -> Option<String> {
    let n = regex_name(name);
    let decl = re_m(&format!(r"(?:^|[(,;{{])[ \t]*((?:unsigned\s+|signed\s+)?{IDENT})\b([ \t]*\*?)[ \t]*{n}[ \t]*(?=[;,)=])"));
    let text: Text = clean.chars().collect();
    let hit = decl.search(&text, 0)?;
    let word = st(group(&text, &hit, 1));
    let word = word.split_whitespace().collect::<Vec<_>>().join(" ");
    let pointer = st(group(&text, &hit, 2)).contains('*');
    let ok = if pointer {
        matches!(word.as_str(), "char" | "u8" | "s8" | "void" | "unsigned char" | "signed char")
    } else {
        matches!(word.as_str(), "u32" | "s32" | "int" | "uintptr_t" | "unsigned int")
    };
    ok.then(|| if pointer { format!("{word} *") } else { word })
}

fn regex_name(name: &str) -> String {
    st(&escape(&cs(name)))
}

/// A write of a name: where it starts, where its `;` ends, and `Some(value)` for `=`, `None` with a step otherwise.
struct Write {
    at: usize,
    end: usize,
    set: Option<String>,
    step: Option<i64>,
}

/// Every write of `name` in `clean[lo..hi]`; `None` when one is neither a plain `=` nor a literal step, or when the
/// name's address is taken.
fn writes(clean: &[char], name: &str, lo: usize, hi: usize) -> Option<Vec<Write>> {
    let n = regex_name(name);
    let region = slice(clean, lo, hi);
    let taken = re(&format!(r"(?<![\w&])&[ \t]*{n}\b"));
    if taken.search(region, 0).is_some() {
        return None;
    }
    let any = re(&format!(r"(?<![\w.>])(?:(\+\+|--)[ \t]*)?\b{n}\b[ \t]*(\+\+|--|<<=|>>=|[-+*/|&^%]?=(?!=))?"));
    let mut found = vec![];
    for m in finditer(&any, region, 0, region.len()) {
        let (pre, post) = (st(group(region, &m, 1)), st(group(region, &m, 2)));
        if pre.is_empty() && post.is_empty() {
            continue;
        }
        let at = lo + m[0].unwrap();
        // `*q = x` and `*(s32 *) q = x` write the cursor's target, not the cursor.
        if pre.is_empty() && (before_is_deref(clean, at) || after_cast(clean, at)) {
            continue;
        }
        let semi = (lo + m[1].unwrap()..hi).find(|&i| clean[i] == ';')?;
        let value = st(&clean[lo + m[1].unwrap()..semi]);
        let (set, step) = match (pre.as_str(), post.as_str()) {
            ("++", "") | ("", "++") => (None, Some(1)),
            ("", "=") => (Some(value.trim().to_string()), None),
            ("", "+=") => (None, Some(number(&value)?)),
            ("", "-=") => (None, Some(-number(&value)?)),
            _ => return None,
        };
        found.push(Write { at, end: semi + 1, set, step });
    }
    Some(found)
}

fn before_is_deref(clean: &[char], at: usize) -> bool {
    let mut i = at;
    while i > 0 && (clean[i - 1] == ' ' || clean[i - 1] == '\t') {
        i -= 1;
    }
    if i == 0 || clean[i - 1] != '*' {
        return false;
    }
    let mut j = i - 1;
    while j > 0 && (clean[j - 1] == ' ' || clean[j - 1] == '\t') {
        j -= 1;
    }
    // a `*` after a value is a product; after `;{}(=,)` it dereferences.
    j == 0 || matches!(clean[j - 1], ';' | '{' | '}' | '(' | '=' | ',' | ')' | '\n' | ':')
}

/// Innermost `{}` block of `at`, as (open brace, past the close brace).
fn block(clean: &[char], at: usize) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let mut i = at;
    while i > 0 {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return close(clean, i, '{', '}').map(|e| (i, e)),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// `(root, constant)` of a set value: `(u8 *) p + 0x24` is `("p", 36)`.
fn split_offset(value: &str) -> (String, i64) {
    let mut t = trim(value);
    let cast = re(r"^\(\s*(?:unsigned\s+)?(?:char|u8|s8|void|u32|s32|int)\s*\*?\s*\)\s*");
    loop {
        let chars: Text = t.chars().collect();
        match cast.match_at(&chars, 0) {
            Some(m) => t = &t[chars[..m[1].unwrap()].iter().map(|c| c.len_utf8()).sum::<usize>()..],
            None => break,
        }
    }
    let tail: Text = t.chars().collect();
    let off = re(&format!(r"^(.*?[\w\)\]])[ \t]*([-+])[ \t]*({NUMBER})$"));
    if let Some(m) = off.match_at(&tail, 0) {
        if let Some(k) = number(&st(group(&tail, &m, 3))) {
            let sign = if st(group(&tail, &m, 2)) == "-" { -1 } else { 1 };
            let (root, inner) = split_offset(&st(group(&tail, &m, 1)));
            return (root, inner + sign * k);
        }
    }
    (t.to_string(), 0)
}

fn line_of(clean: &[char], at: usize, end: usize) -> (usize, usize) {
    let start = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let stop = clean[end..].iter().position(|&c| c == '\n').map_or(clean.len(), |i| end + i);
    if clean[start..at].iter().all(|c| c.is_whitespace()) && clean[end..stop].iter().all(|c| c.is_whitespace()) {
        return (start, (stop + 1).min(clean.len()));
    }
    (at, end)
}

/// The declaration of `q`, as an edit that takes it (and only it) out.
fn declaration(clean: &[char], q: &str, lo: usize, hi: usize) -> Option<(usize, usize)> {
    let n = regex_name(q);
    let decl = re_m(&format!(r"^[ \t]*(?:unsigned\s+|signed\s+)?{IDENT}\b[ \t]*\*?[ \t]*{n}[ \t]*;[ \t]*\n"));
    let region = slice(clean, lo, hi);
    decl.search(region, 0).map(|m| (lo + m[0].unwrap(), lo + m[1].unwrap()))
}

/// Past a `)` that closes a cast, so the replaced name needs no cast of its own.
fn after_cast(clean: &[char], at: usize) -> bool {
    let from = at.saturating_sub(40);
    let head: Text = clean[from..at].to_vec();
    re(r"\(\s*(?:unsigned\s+)?[A-Za-z_]\w*\s*\*+\s*\)\s*$").search(&head, 0).is_some()
}

/// What replaces the use of `q` at `at..at+len` when `q == p + c` there.
#[allow(clippy::too_many_arguments)]
fn replace_use(source: &[char], clean: &[char], at: usize, len: usize, p: &str, c: i64, same: bool, qtype: &str) -> Option<Edit> {
    let head_from = at.saturating_sub(32);
    let head: Text = clean[head_from..at].to_vec();
    let field = re(r"M2C_FIELD\s*\(\s*$");
    if let Some(m) = field.search(&head, 0) {
        let open = head_from + m[0].unwrap() + clean[head_from + m[0].unwrap()..].iter().position(|&ch| ch == '(')?;
        let stop = close(clean, open, '(', ')')?;
        let mut commas = vec![];
        let mut depth = 0;
        for i in open + 1..stop - 1 {
            match clean[i] {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                ',' if depth == 0 => commas.push(i),
                _ => {}
            }
        }
        if commas.len() == 2 {
            let off = st(&source[commas[1] + 1..stop - 1]);
            let off = off.trim();
            let new = match number(off) {
                Some(v) => literal(v + c),
                None => {
                    let (rest, k) = split_offset(off);
                    plus(&rest, k + c)
                }
            };
            let pointer_type = st(&source[commas[0] + 1..commas[1]]);
            return Some((at, stop - 1, cs(&format!("{p},{pointer_type}, {new}"))));
        }
    }
    let tail: Text = clean[at + len..(at + len + 48).min(clean.len())].to_vec();
    let previous = head.iter().rev().find(|ch| !ch.is_whitespace()).copied().unwrap_or(';');
    let index = re(&format!(r"^\s*\[\s*(-?\s*{NUMBER})\s*\]"));
    if same {
        if let Some(m) = index.match_at(&tail, 0) {
            let k = number(&st(group(&tail, &m, 1)).replace(' ', ""))?;
            return Some((at, at + len + m[1].unwrap(), cs(&format!("{p}[{}]", literal(k + c)))));
        }
    }
    if c >= 0 && same && previous == '*' && before_is_deref(clean, at) && re(r"^\s*(?:=(?!=)|;|\)|,|\?)").match_at(&tail, 0).is_some() {
        let star = clean[..at].iter().rposition(|&ch| ch == '*')?;
        return Some((star, at + len, cs(&format!("{p}[{}]", literal(c)))));
    }
    let shifted = re(&format!(r"^\s*([-+])\s*({NUMBER})(?=\s*[\);,])"));
    let (mut total, mut used) = (c, len);
    if !matches!(previous, '-' | '*' | '/' | '!' | '~' | '&') && !after_cast(clean, at) {
        if let Some(m) = shifted.match_at(&tail, 0) {
            let k = number(&st(group(&tail, &m, 2)))?;
            total += if st(group(&tail, &m, 1)) == "-" { -k } else { k };
            used = len + m[1].unwrap();
        }
    }
    let mut new = plus(p, total);
    let enclosed = previous == '(' && clean[(at + used).min(clean.len())..].iter().find(|ch| !ch.is_whitespace()) == Some(&')');
    if total != 0 && !enclosed {
        new = format!("({new})");
    }
    if !same && !after_cast(clean, at) && previous != '(' {
        new = format!("(({qtype}) {new})");
    } else if !same && !after_cast(clean, at) {
        new = format!("({qtype}) {new}");
    }
    Some((at, at + used, cs(&new)))
}

struct Follower<'a> {
    source: &'a [char],
    clean: &'a [char],
    body: (usize, usize),
}

impl Follower<'_> {
    /// Uses of `q` outside `skip`, with their position.
    fn uses(&self, q: &str, skip: &[(usize, usize)]) -> Vec<usize> {
        let word = re(&format!(r"(?<![\w.>]){}\b", regex_name(q)));
        let region = slice(self.clean, self.body.0, self.body.1);
        finditer(&word, region, 0, region.len())
            .iter()
            .map(|m| self.body.0 + m[0].unwrap())
            .filter(|&at| !skip.iter().any(|&(a, b)| a <= at && at < b))
            .collect()
    }

    /// `q = p + c` at `q`'s set, or `None`: `q`'s value names `p`, or `p` was set from the same root just before.
    fn distance(&self, q_set: &Write, p: &str, p_writes: &[Write]) -> Option<i64> {
        let (root, k) = split_offset(q_set.set.as_deref()?);
        if root == p {
            return Some(k);
        }
        let set = p_writes.iter().filter(|w| w.set.is_some() && w.end <= q_set.at).next_back()?;
        let (p_root, p_k) = split_offset(set.set.as_deref()?);
        if p_root != root || !re(&format!(r"^&?\s*{IDENT}$")).match_at(&cs(&root), 0).is_some() {
            return None;
        }
        // `&D + 5` counts in D's size, so only a plain name is trusted as a byte root.
        if root.starts_with('&') {
            return None;
        }
        if !writes(self.clean, &root, set.end, q_set.at)?.is_empty() {
            return None;
        }
        let (a, b) = (block(self.clean, set.at)?, block(self.clean, q_set.at)?);
        let inside = a.0 <= b.0 && b.1 <= a.1;
        let between = slice(self.clean, set.end, q_set.at);
        (inside && re(r"\b(?:do|for|while|goto)\b").search(between, 0).is_none()).then_some(k - p_k)
    }

    fn fold(&self, q: &str, p: &str) -> Option<Vec<Edit>> {
        let (lo, hi) = self.body;
        let clean_text = st(self.clean);
        let (qtype, ptype) = (byte_type(&clean_text, q)?, byte_type(&clean_text, p)?);
        let q_writes = writes(self.clean, q, lo, hi)?;
        let p_writes = writes(self.clean, p, lo, hi)?;
        let sets: Vec<&Write> = q_writes.iter().filter(|w| w.set.is_some()).collect();
        let steps: Vec<&Write> = q_writes.iter().filter(|w| w.step.is_some()).collect();
        let [set] = sets.as_slice() else { return None };
        let c = self.distance(set, p, &p_writes)?;
        let p_steps: Vec<&Write> = p_writes.iter().filter(|w| w.step.is_some()).collect();
        let [p_step] = p_steps.as_slice() else { return None };
        if p_writes.iter().any(|w| w.set.is_some() && w.at >= set.at) || p_step.at < set.end {
            return None;
        }
        let scope = block(self.clean, set.at)?;
        let declared = declaration(self.clean, q, lo, hi)?;
        let amount = p_step.step?;
        let same = qtype == ptype;
        let mut skip = vec![declared, (set.at, set.end)];
        skip.extend(steps.iter().map(|w| (w.at, w.end)));
        let uses = self.uses(q, &skip);
        if uses.is_empty() || uses.iter().any(|&u| u < set.end || u >= scope.1) {
            return None;
        }
        let mut edits: Vec<Edit> = vec![(declared.0, declared.1, vec![])];
        let (a, b) = line_of(self.clean, set.at, set.end);
        edits.push((a, b, vec![]));
        match steps.as_slice() {
            [step] => {
                if step.step? != amount || step.at < set.end {
                    return None;
                }
                let ((x, _), (_, y)) = if step.at < p_step.at { ((step.at, step.end), (p_step.at, p_step.end)) } else { ((p_step.at, p_step.end), (step.at, step.end)) };
                if block(self.clean, step.at)? != block(self.clean, p_step.at)? {
                    return None;
                }
                let between = slice(self.clean, x, y);
                if between.iter().any(|&ch| ch == '{' || ch == '}' || ch == ':')
                    && re(r"[{}]|\b[A-Za-z_]\w*\s*:(?!:)").search(between, 0).is_some()
                {
                    return None;
                }
                if re(r"\b(?:goto|break|continue|return|if|for|while|do|switch)\b").search(between, 0).is_some() {
                    return None;
                }
                for &u in &uses {
                    // Between the two steps one cursor has moved and the other has not.
                    let lag = if u >= x && u < y { if step.at < p_step.at { amount } else { -amount } } else { 0 };
                    edits.push(replace_use(self.source, self.clean, u, q.chars().count(), p, c + lag, same, &qtype)?);
                }
                let (a, b) = line_of(self.clean, step.at, step.end);
                edits.push((a, b, vec![]));
            }
            [] => edits.extend(self.counted(q, p, c, amount, p_step, &uses)?),
            _ => return None,
        }
        Some(edits)
    }

    /// The unstepped follower: each use carries `counter * amount`, and the leader's step moves to the body's end.
    fn counted(&self, q: &str, p: &str, c: i64, amount: i64, p_step: &Write, uses: &[usize]) -> Option<Vec<Edit>> {
        let body = block(self.clean, p_step.at)?;
        let head_from = body.0.saturating_sub(120);
        let head: Text = self.clean[head_from..body.0].to_vec();
        let header = re(&format!(r"for\s*\(\s*({IDENT})\s*=\s*0\s*;[^;]*;\s*\1\s*(?:\+\+|\+=\s*1)\s*\)\s*$"));
        let header = header.search(&head, 0)?;
        let counter = st(group(&head, &header, 1));
        if !writes(self.clean, &counter, body.0, body.1)?.is_empty() {
            return None;
        }
        if re(r"\b(?:continue|goto)\b").search(slice(self.clean, body.0, body.1), 0).is_some() {
            return None;
        }
        let word = re(&format!(r"(?<![\w.>]){}\b", regex_name(p)));
        if word.search(slice(self.clean, p_step.end, body.1), 0).is_some() {
            return None;
        }
        let scaled = re(&format!(r"^\s*M2C_FIELD\s*\(\s*{}\s*,([^,]+),\s*{}\s*\*\s*({NUMBER})\s*(?:([-+])\s*({NUMBER}))?\s*\)", regex_name(q), regex_name(&counter)));
        let mut edits = vec![];
        for &u in uses {
            if u < body.0 || u >= body.1 {
                return None;
            }
            let from = self.clean[..u].iter().rposition(|&ch| ch == 'M')?;
            let tail = slice(self.clean, from, body.1);
            let m = scaled.match_at(tail, 0)?;
            if number(&st(group(tail, &m, 2)))? != amount {
                return None;
            }
            let mut k = 0;
            if m[6].is_some() {
                k = number(&st(group(tail, &m, 4)))?;
                if st(group(tail, &m, 3)) == "-" {
                    k = -k;
                }
            }
            let kind = st(&self.source[from + m[2].unwrap()..from + m[3].unwrap()]);
            edits.push((from, from + m[1].unwrap(), cs(&format!("M2C_FIELD({p},{kind}, {})", literal(k + c)))));
        }
        let (a, b) = line_of(self.clean, p_step.at, p_step.end);
        let last = self.clean[..body.1 - 1].iter().rposition(|ch| !ch.is_whitespace())?;
        if last + 1 > p_step.end {
            let step = st(&self.source[p_step.at..p_step.end]);
            let indent_from = self.clean[..last].iter().rposition(|&ch| ch == '\n').map_or(0, |i| i + 1);
            let indent: String = self.clean[indent_from..].iter().take_while(|ch| **ch == ' ' || **ch == '\t').collect();
            edits.push((a, b, vec![]));
            edits.push((last + 1, last + 1, cs(&format!("\n{indent}{step}"))));
        }
        Some(edits)
    }
}

/// The fold of one follower into one leader for every pair that has it, each as its own child, then all of them.
pub fn folds(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = (part.opening + 1, part.end.saturating_sub(1));
    let clean = &part.clean;
    let assigned = re(&format!(r"(?<![\w.>])({IDENT})[ \t]*=(?!=)\s*[^;]*(?:\+\s*{NUMBER})\s*;"));
    let region = slice(clean, body.0, body.1);
    let mut followers: Vec<String> = vec![];
    for m in finditer(&assigned, region, 0, region.len()) {
        let q = st(group(region, &m, 1));
        if !followers.contains(&q) {
            followers.push(q);
        }
    }
    let stepped = re(&format!(r"(?<![\w.>])({IDENT})[ \t]*(?:\+=\s*{NUMBER}|\+\+)\s*;"));
    let mut leaders: Vec<String> = vec![];
    for m in finditer(&stepped, region, 0, region.len()) {
        let p = st(group(region, &m, 1));
        if !leaders.contains(&p) {
            leaders.push(p);
        }
    }
    let follower = Follower { source, clean, body };
    let mut result = vec![];
    let mut done: Vec<(String, String)> = vec![];
    for q in followers.iter().take(8) {
        for p in leaders.iter().take(8) {
            // A leader that already follows `q` would be folded into itself.
            if p == q || done.iter().any(|(a, _)| a == q || a == p) {
                continue;
            }
            if let Some(edits) = follower.fold(q, p) {
                done.push((q.clone(), p.clone()));
                result.push(edit(source, &edits));
            }
        }
    }
    if result.len() > 1 {
        // Every follower at once: fold the first, then look again in what is left.
        let mut text = result[0].clone();
        for _ in 1..result.len() {
            match folds(&text, name).into_iter().next() {
                Some(next) => text = next,
                None => break,
            }
        }
        result.insert(0, text);
    }
    result
}

/// `if (n > 0) { set-up; for (i = 0; i < n; i++) {..} }` without the `if`, which only repeats the loop's entry test.
/// A follower's loop often sits in one, and the fold alone leaves it (4966 -> 3640; with the guard gone 3440).
fn without_entry_guard(source: &[char]) -> Option<Text> {
    let clean = super::csource::blank(source);
    let guard = re(&format!(r"if\s*\(\s*({IDENT})\s*>\s*0\s*\)\s*\{{"));
    for m in finditer(&guard, &clean, 0, clean.len()) {
        let n = st(group(&clean, &m, 1));
        let (start, open) = (m[0]?, m[1]? - 1);
        let stop = close(&clean, open, '{', '}')?;
        if re(r"^\s*else\b").match_at(slice(&clean, stop, clean.len()), 0).is_some() {
            continue;
        }
        let inner = slice(&clean, open + 1, stop - 1);
        let header = re(&format!(r"^(?:\s*{IDENT}\s*=(?!=)[^;{{}}]*;)*\s*for\s*\(\s*({IDENT})\s*=\s*0\s*;\s*\1\s*<\s*{}\s*;[^)]*\)\s*\{{", regex_name(&n)));
        let Some(h) = header.match_at(inner, 0) else { continue };
        let body = open + 1 + h[1]? - 1;
        let body_end = close(&clean, body, '{', '}')?;
        let set_up = slice(&clean, open + 1, body);
        if !slice(&clean, body_end, stop - 1).iter().all(|c| c.is_whitespace())
            || re(&format!(r"(?<![\w.>]){}\s*=(?!=)", regex_name(&n))).search(set_up, 0).is_some()
        {
            continue;
        }
        let mut out = source[..start].to_vec();
        out.extend_from_slice(cs(st(&source[open + 1..stop - 1]).trim()).as_slice());
        out.extend_from_slice(&source[stop..]);
        return Some(out);
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut result: Vec<(Text, Text)> = vec![];
    for child in folds(source, name).into_iter().take(4) {
        // A walker that is only a copy of a parameter gives the parameter's register to the reduced pointer once the
        // copy goes too, and the fold alone scores the same as its parent (155 -> 155 -> 0).
        let dropped = super::parameter_copy_drop_repairs::variants(&child, name, &[]);
        if let Some((_, text)) = dropped.into_iter().next() {
            result.push((cs(FAMILY), text));
        }
        if let Some(text) = without_entry_guard(&child) {
            result.push((cs(FAMILY), text));
        }
        result.push((cs(FAMILY), child));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "follower_cursor_fold.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(source: &str) -> Vec<String> {
        folds(&cs(source), &cs("f")).iter().map(|t| st(t)).collect()
    }

    #[test]
    fn a_stepped_follower_of_the_walker_source_is_folded_in_a_for_ever_loop() {
        let out = made("void f(char *arg0) {\n    char *var_a0;\n    char *var_t1;\n    var_a0 = arg0;\n    var_t1 = arg0 + 4;\n    for (;;) {\n        if (*(u32 *)var_a0 == 0) {\n            return;\n        }\n        *(s32 *)var_t1 = 0;\n    skip:\n        var_t1 += 8;\n        var_a0 += 8;\n    }\n}\n");
        assert!(out[0].contains("*(s32 *)(var_a0 + 4) = 0;"), "{}", out[0]);
        assert!(!out[0].contains("var_t1"), "{}", out[0]);
    }

    #[test]
    fn field_offsets_and_subscripts_take_the_distance() {
        let out = made("void f(void *arg0) {\n    void *var_s2;\n    void *var_s3;\n    var_s3 = arg0 + 0x8B4;\n    var_s2 = arg0 + 0x10C4;\n    do {\n        use(M2C_FIELD(var_s2, f32 *, -8), M2C_FIELD(var_s2, s16 *, 0x2C), var_s3 + 0x814);\n        var_s3 += 0x8B4;\n        var_s2 += 0x8B4;\n    } while ((u32) var_s3 < 9);\n}\n");
        assert!(out[0].contains("M2C_FIELD(var_s3, f32 *, 0x808), M2C_FIELD(var_s3, s16 *, 0x83C)"), "{}", out[0]);
        let out = made("void f(void) {\n    u8 *p;\n    u8 *q;\n    p = (u8 *) D;\n    q = p + 5;\n    for (i = 0; i < 8; i++) {\n        q[-1] = 1;\n        q[1] = *q;\n        q += 7;\n        *p = c;\n        p += 7;\n    }\n}\n");
        assert!(out[0].contains("p[4] = 1;") && out[0].contains("p[6] = p[5];"), "{}", out[0]);
    }

    #[test]
    fn an_unstepped_follower_with_counter_offsets_sinks_the_leader_step() {
        let out = made("void f(void *arg0, s32 *arg1) {\n    char *var_a1;\n    void *var_a3;\n    var_a1 = arg1;\n    var_a3 = var_a1 + 0x24;\n    for (i = 0; i < 3; i++) {\n        *(s32 *) var_a1 = 1;\n        var_a1 += 8;\n        M2C_FIELD(var_a3, s32 *, i * 8 - 4) = 2;\n        M2C_FIELD(var_a3, s32 *, i * 8) = 3;\n    }\n}\n");
        assert!(out[0].contains("M2C_FIELD(var_a1, s32 *, 0x20) = 2;"), "{}", out[0]);
        assert!(out[0].contains("= 3;\n        var_a1 += 8;\n    }"), "{}", out[0]);
    }

    #[test]
    fn the_loop_entry_guard_goes_in_a_child_of_its_own() {
        let children = variants(&cs("void f(u8 *a, s32 n) {\n    u8 *p;\n    u8 *q;\n    if (n > 0) {\n        p = a;\n        q = p + 6;\n        for (k = 0; k < n; k++) {\n            *(u16 *)(q - 4) = 0;\n            p += 0x30;\n            q += 0x30;\n        }\n    }\n}\n"), &cs("f"));
        assert!(children.iter().any(|(_, t)| !st(t).contains("if (n > 0)") && st(t).contains("*(u16 *)(p + 2)")), "{:?}", children.iter().map(|(_, t)| st(t)).collect::<Vec<_>>());
    }

    #[test]
    fn cursors_that_can_drift_are_left_alone() {
        // different steps
        assert!(made("void f(u8 *a) {\n    u8 *p;\n    u8 *q;\n    p = a;\n    q = p + 4;\n    do {\n        *q = 0;\n        p += 8;\n        q += 4;\n    } while (p < e);\n}\n").is_empty());
        // one step is conditional
        assert!(made("void f(u8 *a) {\n    u8 *p;\n    u8 *q;\n    p = a;\n    q = p + 4;\n    do {\n        *q = 0;\n        p += 8;\n        if (x) {\n            q += 8;\n        }\n    } while (p < e);\n}\n").is_empty());
        // a scaled pointer
        assert!(made("void f(s16 *a) {\n    s16 *p;\n    s16 *q;\n    p = a;\n    q = p + 4;\n    do {\n        *q = 0;\n        p += 8;\n        q += 8;\n    } while (p < e);\n}\n").is_empty());
    }
}
