//! Rust-only repair: stores m2c spread over a cursor and its copies at constant offsets, as one cursor stepped after
//! each store.
//!
//! ```text
//! M2C_FIELD(p, s8 *, 0) = a;                    q = p;
//! t = p + 1;                                    *q = a;
//! if (b < 0) v = '-'; else v = '+';             q += 1;
//! M2C_FIELD(p, s8 *, 1) = v;            ->      if (b < 0) v = '-'; else v = '+';
//! q = t + 1;                                    *q = v;
//! if (big) {                                    q += 1;
//!     do { *q = *d; q += 1; .. } while (..);    if (big) {
//!     return q;                                     do { *q = *d; q += 1; .. } while (..);
//! }                                                 return q;
//! M2C_FIELD(t, s8 *, 1) = '0';                  }
//! r = q + 1;                                    *q = '0';
//! return r;                                     q += 1;
//!                                               return q;
//! ```
//!
//! The target stores each element at offset 0 of one register and steps it (`sb v, (a0); addiu a0, a0, 1`). m2c names the
//! register anew after each step and writes a store against whichever copy it had, so the pieces read as offsets. Changing
//! the stores of one part of the function only makes the code worse (872 -> 931 and 1086 for the halves of a number
//! writer built with KMC GCC 2.7.2, 317 for both), so every store, step and copy changes in one child.
//!
//! Each copy's distance from the cursor is followed through the statement tree: arms are joined, loops run to a fixed
//! point. Every store has to land exactly on the cursor. `m2c_cursor_chain` does reads in one block; why no rule: the
//! distance of a store is a sum over a chain of copies along a path.
use std::collections::{BTreeMap, BTreeSet};

use super::goto_structure_repairs::{indent_of, Arena};
use super::integer_repair_support::{address_taken, edit, split_args, view, IDENT, NUMBER};
use super::pattern_repairs::{close, re, slice, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_copies_one_cursor",
    families: &["cursor_copies_one_cursor"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
/// How far each name is past the cursor, in bytes. `None`: not reached.
type State = Option<BTreeMap<String, i64>>;

const FAMILY: &str = "cursor_copies_one_cursor";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    match t.strip_prefix("0x").or(t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// The bytes an element of `ty *` takes; `void` and an address held in a word step by one.
fn element(ty: &str) -> Option<i64> {
    let t = ty.trim();
    let Some(of) = t.strip_suffix('*') else { return matches!(t, "s32" | "u32" | "int").then_some(1) };
    Some(match of.trim() {
        "s8" | "u8" | "char" | "unsigned char" | "signed char" | "void" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "f32" | "int" | "float" | "M2C_UNK" => 4,
        _ => return None,
    })
}

fn join(a: State, b: State) -> State {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => Some(a.into_iter().filter(|(k, v)| b.get(k) == Some(v)).collect()),
    }
}

struct Walk<'a> {
    source: &'a [char],
    clean: &'a [char],
    arena: &'a Arena,
    types: &'a BTreeMap<String, String>,
    members: &'a BTreeSet<String>,
    base: &'a str,
    /// the base keeps its value: a read of it stays
    base_fixed: bool,
    cursor: &'a str,
    size: i64,
    whole: &'a [char],
    edits: Vec<Edit>,
    stores: usize,
    moved: usize,
    writing: bool,
    exits: Vec<(State, State)>,
}

impl Walk<'_> {
    fn emit(&mut self, a: usize, b: usize, text: String) {
        if self.writing {
            self.edits.push((a, b, cs(&text)));
        }
    }

    fn drop(&mut self, a: usize, b: usize) {
        let front = self.source[..a].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
        let alone = self.source[front..a].iter().all(|c| c.is_whitespace()) && self.source.get(b) == Some(&'\n');
        if alone {
            self.emit(front, b + 1, String::new());
        } else {
            self.emit(a, b, String::new());
        }
    }

    /// The text from `a` to `b` with every copy read as the cursor.
    fn reads(&self, a: usize, b: usize, state: &BTreeMap<String, i64>) -> Option<String> {
        let text = slice(self.source, a, b);
        let clean = slice(self.clean, a, b);
        let mut edits: Vec<Edit> = vec![];
        for m in re(&format!(r"(?<![\w.>]){IDENT}")).find_all(clean) {
            let (x, y) = (m[0]?, m[1]?);
            let name = st(&clean[x..y]);
            if !self.members.contains(&name) || (name == self.base && self.base_fixed) {
                continue;
            }
            let far = *state.get(&name)?;
            if far % self.size != 0 {
                return None;
            }
            let new = match far / self.size {
                0 => self.cursor.to_string(),
                k if k > 0 => format!("({} + {k})", self.cursor),
                k => format!("({} - {})", self.cursor, -k),
            };
            if new != name {
                edits.push((x, y, cs(&new)));
            }
        }
        Some(st(&edit(text, &edits)))
    }

    fn expression(&mut self, a: usize, b: usize, state: &BTreeMap<String, i64>) -> Option<()> {
        let new = self.reads(a, b, state)?;
        if new != st(slice(self.source, a, b)) {
            self.emit(a, b, new);
        }
        Some(())
    }

    fn step_of(&self, name: &str) -> Option<i64> {
        element(self.types.get(name)?)
    }

    fn simple(&mut self, list: usize, idx: usize, state: BTreeMap<String, i64>) -> Option<State> {
        let s = self.arena.lists[list][idx];
        let (a, b) = (self.arena.sts[s].start, self.arena.sts[s].end);
        let text = slice(self.clean, a, b).to_vec();
        if re(&format!(r"(?!return\b)(?:{IDENT}\s+)*{IDENT}(?:\s*\*+\s*|\s+){IDENT}\s*(?:\[[^;]*)?;\Z")).match_at(&text, 0).is_some() {
            return Some(Some(state));
        }
        let mut state = state;
        if let Some(m) = re(&format!(r"({IDENT})\s*(\+=|-=|=(?!=)|\+\+|--)\s*([^;]*?)\s*;\Z")).match_at(&text, 0) {
            let name = st(&text[m[2]?..m[3]?]);
            if self.members.contains(&name) {
                let value = st(&text[m[6]?..m[7]?]);
                let far = match st(&text[m[4]?..m[5]?]).as_str() {
                    "=" => {
                        let (from, plus) = sum(&value)?;
                        state.get(&from)? + plus * self.step_of(&from)?
                    }
                    op => {
                        let k = if op.len() == 2 && op.ends_with('=') { number(&value)? } else { 1 };
                        state.get(&name)? + if op.starts_with('-') { -k } else { k } * self.step_of(&name)?
                    }
                };
                state.insert(name, far);
                self.drop(a, b);
                return Some(Some(state));
            }
        }
        let field = re(&format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*([^,()]*\*)\s*,\s*({NUMBER})\s*\)\s*=(?!=)\s*")).match_at(&text, 0);
        let field = field.and_then(|m| Some((st(&text[m[2]?..m[3]?]), element(&st(&text[m[4]?..m[5]?]))?, number(&st(&text[m[6]?..m[7]?]))?, m[1]?)));
        let plain = re(&format!(r"\*\s*({IDENT})\s*=(?!=)\s*")).match_at(&text, 0);
        let plain = plain.and_then(|m| {
            let n = st(&text[m[2]?..m[3]?]);
            Some((n.clone(), if self.types.get(&n)?.ends_with('*') { self.step_of(&n)? } else { return None }, 0, m[1]?))
        });
        if let Some((name, size, at, value)) = field.or(plain).filter(|f| self.members.contains(&f.0)) {
            if size != self.size || state.get(&name)? + at != 0 {
                return None;
            }
            let end = b - 1;
            let mut new = self.reads(a + value, end, &state)?;
            // a narrow temporary set just above for this store
            let held = new.trim().to_string();
            if idx > 0 && re(&format!(r"{IDENT}\Z")).match_at(&cs(&held), 0).is_some() {
                let p = self.arena.lists[list][idx - 1];
                let (x, y) = (self.arena.sts[p].start, self.arena.sts[p].end);
                let m = re(&format!(r"{held}\s*=(?!=)\s*(?:\(\s*[su]8\s*\)\s*)?([^;]*?)\s*;\Z")).match_at(slice(self.clean, x, y), 0);
                let uses = re(&format!(r"(?<![\w.>]){held}\b")).find_all(self.whole).len();
                if let (Some(m), 3, 1, "simple") = (m, uses, self.size, self.arena.sts[p].kind) {
                    let inner = self.reads(x + m[2]?, x + m[3]?, &state)?;
                    new = inner.strip_prefix('(').and_then(|t| t.strip_suffix(')')).filter(|t| !t.contains(['(', ')'])).map_or(inner.clone(), String::from);
                    if self.writing {
                        self.edits.retain(|e| e.1 <= x || e.0 >= y);
                    }
                    self.drop(x, y);
                }
            }
            self.moved += usize::from(at != 0);
            self.stores += 1;
            let pad = st(&indent_of(self.source, a));
            self.emit(a, b, format!("*{0} = {new};\n{pad}{0} += 1;", self.cursor));
            for v in state.values_mut() {
                *v -= self.size;
            }
            return Some(Some(state));
        }
        self.expression(a, b, &state)?;
        Some(if re(r"return\b").match_at(&text, 0).is_some() { None } else { Some(state) })
    }

    fn list(&mut self, list: usize, state: State) -> Option<State> {
        let mut state = state;
        for idx in 0..self.arena.lists[list].len() {
            let Some(now) = state.clone() else { return Some(None) };
            let s = self.arena.lists[list][idx];
            let x = &self.arena.sts[s];
            state = match x.kind {
                "simple" => self.simple(list, idx, now)?,
                "block" => {
                    let l = x.body.as_ref()?.list;
                    self.list(l, Some(now))?
                }
                "if" => {
                    let (a, b) = x.cond?;
                    let (then, other) = (x.then.as_ref()?.list, x.other.as_ref().map(|o| o.list));
                    self.expression(a, b, &now)?;
                    let yes = self.list(then, Some(now.clone()))?;
                    let no = match other {
                        Some(o) => self.list(o, Some(now))?,
                        None => Some(now),
                    };
                    join(yes, no)
                }
                "do" | "while" | "for" => self.looped(s, now)?,
                "jump" => {
                    let brk = re(r"break\b").match_at(&self.clean[x.start..x.end], 0).is_some();
                    let top = self.exits.last_mut()?;
                    let to = if brk { &mut top.0 } else { &mut top.1 };
                    *to = join(to.take(), Some(now));
                    None
                }
                _ => return None,
            };
        }
        Some(state)
    }

    fn looped(&mut self, s: usize, now: BTreeMap<String, i64>) -> Option<State> {
        let x = &self.arena.sts[s];
        let (kind, (a, b), body) = (x.kind, x.cond?, x.body.as_ref()?.list);
        if kind == "for" {
            let step = re(&format!(r"({IDENT})\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|({IDENT})\s*(?:\+\+|--)"));
            let head = slice(self.clean, a, b);
            if step.find_all(head).iter().any(|m| [(m[2], m[3]), (m[4], m[5])].iter().any(|p| matches!(p, (Some(p), Some(q)) if self.members.contains(&st(&head[*p..*q]))))) {
                return None;
            }
        }
        let (writing, stores, moved) = (self.writing, self.stores, self.moved);
        self.writing = false;
        let mut head = now;
        for round in 0..6 {
            let last = round > 0 && self.writing;
            self.exits.push((None, None));
            if kind != "do" {
                self.expression(a, b, &head)?;
            }
            let out = self.list(body, Some(head.clone()))?;
            let (breaks, continues) = self.exits.pop()?;
            let back = join(out, continues);
            if let (true, Some(at)) = ("do" == kind, &back) {
                self.expression(a, b, at)?;
            }
            let next = join(Some(head.clone()), back.clone())?;
            if last {
                return Some(join(if kind == "do" { back } else { Some(head) }, breaks));
            }
            if next == head {
                if !writing {
                    return Some(join(if kind == "do" { back } else { Some(head) }, breaks));
                }
                // stable: once more, writing
                self.writing = true;
                self.stores = stores;
                self.moved = moved;
            }
            head = next;
        }
        None
    }
}

/// `p + 1 + 1` as (`p`, 2).
fn sum(value: &str) -> Option<(String, i64)> {
    let t = cs(value.trim());
    let m = re(&format!(r"(?:\(\s*[\w ]+\*\s*\)\s*)?\(?\s*({IDENT})((?:\s*[-+]\s*{NUMBER})*)\s*\)?\Z")).match_at(&t, 0)?;
    let mut total = 0;
    let rest = &t[m[4]?..m[5]?];
    for k in re(&format!(r"([-+])\s*({NUMBER})")).find_all(rest) {
        let n = number(&st(&rest[k[4]?..k[5]?]))?;
        total += if rest[k[2]?] == '-' { -n } else { n };
    }
    Some((st(&t[m[2]?..m[3]?]), total))
}

/// The target steps one register twice or more by an element and stores at offset 0 of it as often.
fn applies(asm: &[char]) -> bool {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for m in re(r"addiu\s+(\$\w+),\s*\1,\s*(?:0x)?[124]\b").find_all(asm) {
        *seen.entry(st(&asm[m[2].unwrap()..m[3].unwrap()])).or_default() += 1;
    }
    seen.iter().any(|(r, n)| *n >= 2 && re(&format!(r"\bs[bhw]\s+\$\w+,\s*(?:0x0|0)?\({}\)", st(&escape(&cs(r))))).find_all(asm).len() >= 2)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(&'static str, Text)> {
    if !applies(asm) {
        return vec![];
    }
    found(source, name).unwrap_or_default().into_iter().map(|t| (FAMILY, t)).collect()
}

fn found(source: &[char], name: &[char]) -> Option<Vec<Text>> {
    let part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}')?;
    let body = slice(&part.clean, part.opening, end);
    if re(r"\b(?:goto|asm|__asm__|switch)\b").search(body, 0).is_some() || re(r"\*\s*\w+\s*=(?!=)|M2C_FIELD\([^()]*\)\s*=(?!=)").search(body, 0).is_none() {
        return None;
    }
    let mut types: BTreeMap<String, String> = BTreeMap::new();
    let squeeze = |t: &[char]| st(t).split_whitespace().collect::<Vec<_>>().join(" ");
    for m in re(&format!(r"(?<=[;{{}}])\s*((?:unsigned\s+|signed\s+)?{IDENT}(?:\s*\*\s*|\s+))({IDENT})\s*;")).find_all(body) {
        let ty = squeeze(&body[m[2]?..m[3]?]);
        if ty != "return" {
            types.insert(st(&body[m[4]?..m[5]?]), ty);
        }
    }
    let locals: BTreeSet<String> = types.keys().cloned().collect();
    let mut parameters = vec![];
    let head = slice(&part.clean, 0, part.opening);
    let m = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*\Z", st(name))).search(head, 0)?;
    let list = &head[m[2]?..m[3]?];
    for (a, b) in split_args(list) {
        let one = cs(st(&list[a..b]).trim());
        if let Some(m) = re(&format!(r"([\w ]+?\s*\*?)\s*\b({IDENT})\Z")).match_at(&one, 0) {
            let n = st(&one[m[4]?..m[5]?]);
            types.insert(n.clone(), squeeze(&one[m[2]?..m[3]?]));
            parameters.push(n);
        }
    }
    types.retain(|n, t| element(t).is_some() && !address_taken(body, &cs(n)));
    let mut arena = Arena::empty();
    let top = arena.parse(&part.clean, part.opening + 1, end - 1).ok()?;
    let sets = |n: &str| -> Vec<(String, String)> {
        let set = re(&format!(r"(?<![\w.>*]){n}\s*(\+=|-=|=(?!=)|\+\+|--|[*/%&|^]=|<<=|>>=)\s*([^;]*?)\s*;"));
        set.find_all(body).iter().map(|m| (st(&body[m[2].unwrap()..m[3].unwrap()]), st(&body[m[4].unwrap()..m[5].unwrap()]))).collect()
    };
    let moves = |s: &(String, String), of: &BTreeSet<String>| match s.0.as_str() {
        "=" => sum(&s.1).is_some_and(|(n, _)| of.contains(&n)),
        "+=" | "-=" => number(&s.1).is_some(),
        "++" | "--" => true,
        _ => false,
    };
    let mut out: Vec<Text> = vec![];
    for base in parameters.iter().filter(|p| types.get(*p).is_some_and(|t| t.ends_with('*'))) {
        let mut members: BTreeSet<String> = BTreeSet::from([base.clone()]);
        loop {
            let more: Vec<String> = types.keys().filter(|n| locals.contains(*n) && !members.contains(*n)).filter(|n| {
                let all = sets(n);
                let mut with = members.clone();
                with.insert((*n).clone());
                all.iter().any(|s| s.0 == "=") && all.iter().all(|s| moves(s, &with)) && all.iter().any(|s| s.0 == "=" && moves(s, &members))
            }).cloned().collect();
            if more.is_empty() {
                break;
            }
            members.extend(more);
        }
        let own = sets(base);
        if members.len() < 2 || !own.iter().all(|s| moves(s, &members)) {
            continue;
        }
        // the copy the draft already steps in place first
        let mut cursors: Vec<&String> = members.iter().filter(|n| types[*n].ends_with('*') && !types[*n].starts_with("void")).collect();
        cursors.sort_by_key(|n| (!sets(n).iter().any(|s| s.0 != "="), **n != *base));
        for cursor in cursors.into_iter().take(3) {
            let mut walk = Walk {
                source, clean: &part.clean, arena: &arena, types: &types, members: &members, base, base_fixed: own.is_empty() && cursor != base,
                cursor, size: element(&types[cursor])?, whole: body, edits: vec![], stores: 0, moved: 0, writing: true, exits: vec![],
            };
            if walk.list(top, Some(BTreeMap::from([(base.clone(), 0)]))).is_none() || walk.stores < 2 || walk.moved == 0 {
                continue;
            }
            let mut edits = std::mem::take(&mut walk.edits);
            edits.sort_by_key(|e| (e.0, e.1));
            if edits.windows(2).any(|w| w[0].1 > w[1].0) {
                continue;
            }
            if cursor != base {
                let first = edits.first()?.0;
                let at = arena.lists[top].iter().map(|&s| &arena.sts[s]).find(|s| s.end > first)?.start;
                let pad = st(&indent_of(source, at));
                let text = format!("{cursor} = {base};\n{pad}");
                match edits.iter_mut().find(|e| e.0 <= at && at < e.1) {
                    Some(e) if e.2.is_empty() => e.2 = cs(&format!("{pad}{cursor} = {base};\n")),
                    Some(e) => e.2 = [cs(&text), e.2.clone()].concat(),
                    None => edits.insert(edits.iter().position(|e| e.0 > at).unwrap_or(edits.len()), (at, at, cs(&text))),
                }
            }
            let t = edit(source, &edits);
            if out.len() < LIMIT && !out.contains(&t) {
                out.push(t);
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_copies_one_cursor.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WRITER: &str = "u8 *f(void *arg0, s32 b, s8 a, u8 *d, u8 *e) {\n    s8 n;\n    s8 v;\n    u8 *q;\n    u8 *r;\n    void *t;\n\n    M2C_FIELD(arg0, s8 *, 0) = a;\n    t = arg0 + 1;\n    if (b < 0) {\n        v = 0x2D;\n    } else {\n        v = 0x2B;\n    }\n    M2C_FIELD(arg0, s8 *, 1) = v;\n    q = t + 1;\n    if (b >= 0xA) {\n        do {\n            *q = *d;\n            q += 1;\n            d += 1;\n        } while (d < e);\n        return q;\n    }\n    M2C_FIELD(t, s8 *, 1) = 0x30;\n    n = (s8) (b + 0x30);\n    M2C_FIELD(q, s8 *, 1) = n;\n    r = q + 1 + 1;\n    return r;\n}\n";

    const ASM: &str = "    sb $a2, 0x0($a0)\n    addiu $a0, $a0, 0x1\n    sb $v0, 0x0($a0)\n    jr $ra\n     addiu $a0, $a0, 0x1\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(ASM)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn every_store_is_at_the_cursor_and_steps_it() {
        let out = run(WRITER);
        assert!(!out.is_empty());
        let body = &out[0][out[0].find("\n\n").unwrap() + 2..];
        assert_eq!(
            body,
            "    q = arg0;\n    *q = a;\n    q += 1;\n    if (b < 0) {\n        v = 0x2D;\n    } else {\n        v = 0x2B;\n    }\n    *q = v;\n    q += 1;\n    if (b >= 0xA) {\n        do {\n            *q = *d;\n            q += 1;\n            d += 1;\n        } while (d < e);\n        return q;\n    }\n    *q = 0x30;\n    q += 1;\n    *q = b + 0x30;\n    q += 1;\n    return q;\n}\n"
        );
    }

    #[test]
    fn a_store_off_the_cursor_is_left_alone() {
        assert!(run(&WRITER.replace("M2C_FIELD(t, s8 *, 1) = 0x30;", "M2C_FIELD(t, s8 *, 2) = 0x30;")).is_empty());
        assert!(run(&WRITER.replace("            q += 1;\n", "")).is_empty());
        assert!(run(&WRITER.replace("s8 *, 1) = v;", "s16 *, 1) = v;")).is_empty());
        assert!(variants(&cs(WRITER), &cs("f"), &cs(&ASM.replace("sb $v0, 0x0", "sb $v0, 0x1"))).is_empty());
    }
}
