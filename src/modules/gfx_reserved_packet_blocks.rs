//! Rust-only repair: display-list packets whose pointers were all taken first become one block packet per command.
//!
//! A draft of a display-list builder often reserves a run of packets (`a = cursor++; b = cursor++; ...`, or
//! `a = cursor; cursor += 8;`) and stores their words later, in the order the scheduler left them, sometimes through
//! `(a + 1)->w0` (the next packet) or through a tail that several switch arms reach by `goto`. The source has one
//! block per command in cursor order, `{ Gfx *g = cursor++; g->w0 = ..; g->w1 = ..; }`, which SN and KMC GCC -O2
//! schedule into those same interleaved stores (requests on an N64 game: 1350 -> 60, 1185 -> 120).
//!
//! Within one straight run of statements every taken packet must get both words exactly once, or the run is left
//! alone. A statement that reads the cursor follows the packets; one that sets a name a packet reads goes before the
//! first packet that reads it; a local holding one literal is written as the literal. Where the takes' order
//! contradicts a `(a + 1)->wN` store, the stores give the order. At most four children: the blocks, the same with each
//! command byte's literal first in its word, then that with a float pool word as its literal and without an unread
//! float parameter.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "gfx_reserved_packet_blocks",
    families: &["gfx_reserved_packet_blocks"],
    needs: &["source", "name", "header", "asm", "words"],
    order: 55,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "gfx_reserved_packet_blocks";
type Text = Vec<char>;

/// The groups of `pattern` in `text`, when it matches the whole of it.
fn whole(pattern: &str, text: &str) -> Option<Vec<String>> {
    let chars = cs(text);
    let found = re(&format!(r"\A(?:{pattern})\Z")).search(&chars, 0)?;
    Some((0..found.len() / 2).map(|n| if found[2 * n].is_some() { group(&chars, &found, n).iter().collect() } else { String::new() }).collect())
}

fn mentions(text: &str, name: &str) -> bool {
    let escaped: String = escape(&cs(name)).iter().collect();
    re(&format!(r"(?<![\w.>]){escaped}\b")).search(&cs(text), 0).is_some()
}

/// The body cut at `;`, `{`, `}` and the colon of a label or case, outside brackets.
fn pieces(body: &str) -> Vec<String> {
    let (mut out, mut now, mut depth) = (vec![], String::new(), 0usize);
    let mut push = |now: &mut String, out: &mut Vec<String>| {
        let text = now.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            out.push(text);
        }
        now.clear();
    };
    for c in body.chars() {
        now.push(c);
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ';' | '{' | '}' if depth == 0 => push(&mut now, &mut out),
            ':' if depth == 0 && whole(r"\s*(?:case\b[^?]*|default|[A-Za-z_]\w*)\s*:", &now).is_some() => push(&mut now, &mut out),
            _ => {}
        }
    }
    push(&mut now, &mut out);
    out
}

fn is_brace(p: &str) -> bool {
    p.ends_with('{') || p.ends_with('}')
}

fn label_of(p: &str) -> Option<String> {
    let name = p.strip_suffix(':')?.trim();
    (name != "default" && whole(r"[A-Za-z_]\w*", name).is_some()).then(|| name.to_string())
}

fn control(p: &str) -> bool {
    whole(r"(?:if|for|while|switch|do|else|case|default|goto)\b.*", p).is_some()
}

/// `do { a; b; } while (0);` as `a; b;`.
fn unwrap_once(list: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut open: Vec<bool> = vec![];
    let mut skip = false;
    for (i, p) in list.iter().enumerate() {
        if skip {
            skip = false;
            continue;
        }
        if p == "do {" {
            let mut depth = 0;
            let close = list[i..].iter().position(|q| {
                depth += if q.ends_with('{') { 1 } else if q.ends_with('}') { -1 } else { 0 };
                depth == 0
            });
            let once = close.and_then(|at| list.get(i + at + 1)).is_some_and(|q| whole(r"while ?\( ?0 ?\) ?;", q).is_some());
            open.push(once);
            if !once {
                out.push(p.clone());
            }
            continue;
        }
        if p.ends_with('{') {
            open.push(false);
        } else if p == "}" && open.pop() == Some(true) {
            skip = true;
            continue;
        }
        out.push(p.clone());
    }
    out
}

/// Each `goto` given the straight tail its label starts, up to the `break` or `return` that ends it.
fn copy_tails(list: &[String]) -> Option<Vec<String>> {
    let mut out = vec![];
    let mut used = vec![];
    for p in list {
        let Some(found) = whole(r"goto ([A-Za-z_]\w*) ?;", p) else {
            out.push(p.clone());
            continue;
        };
        let label = found[1].clone();
        let start = list.iter().position(|q| label_of(q).as_deref() == Some(label.as_str()))?;
        let mut ended = false;
        for q in &list[start + 1..] {
            if is_brace(q) && q.ends_with('}') || label_of(q).is_some() {
                continue;
            }
            if control(q) || is_brace(q) {
                return None;
            }
            out.push(q.clone());
            if whole(r"(?:break ?|return\b.*);", q).is_some() {
                ended = true;
                break;
            }
        }
        if !ended {
            return None;
        }
        used.push(label);
    }
    out.retain(|p| !label_of(p).is_some_and(|l| used.contains(&l)));
    Some(out)
}

/// A store of one packet word: the pointer, how many packets past it, which word, and the value.
fn store(p: &str) -> Option<(String, usize, usize, String)> {
    let p = p.strip_suffix(';')?.trim();
    if let Some(g) = whole(r"\( ?(\w+)(?: ?\+ ?(\d+))? ?\) ?-> ?(?:words\.)?w([01]) ?= ?([^=].*)", p)
        .or_else(|| whole(r"(\w+)(?:\[(\d+)\] ?\.|() ?->) ?(?:words\.)?w([01]) ?= ?([^=].*)", p).map(|mut g| {
            if g.len() > 5 {
                g.remove(3);
            }
            g
        }))
    {
        return Some((g[1].clone(), g[2].parse().unwrap_or(0), g[3].parse().ok()?, g[4].clone()));
    }
    let word = r"(?:s32|u32|int|unsigned int)";
    let g = whole(&format!(r"\* ?\( ?\( ?{word} ?\* ?\) ?\( ?\( ?\( ?char ?\* ?\) ?(\w+) ?\) ?\+ ?(0|4) ?\) ?\) ?= ?([^=].*)"), p)?;
    Some((g[1].clone(), 0, usize::from(g[2] == "4"), g[3].clone()))
}

/// How a run's packets are taken: `X = C++` (with its declared type), or a step of `C` by 8 bytes.
struct Cursor {
    name: String,
    bytes: bool,
}

struct Plan {
    /// Locals that hold exactly one literal wherever they are set.
    single: BTreeMap<String, String>,
    /// Pointers that are only ever copies of the cursor, stored through after the step that follows.
    aliases: Vec<String>,
}

const LITERAL: &str = r"(-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)";

fn plan(list: &[String]) -> Plan {
    let mut sets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in list {
        if let Some(g) = whole(r"(?:\w+ )?(\w+) ?= ?([^=].*?) ?;", p) {
            sets.entry(g[1].clone()).or_default().push(g[2].clone());
        }
    }
    let single = sets
        .iter()
        .filter(|(_, v)| v.iter().all(|x| x == &v[0]) && whole(LITERAL, &v[0]).is_some())
        .map(|(k, v)| (k.clone(), v[0].clone()))
        .collect();
    Plan { single, aliases: vec![] }
}

type Store = (String, usize, usize, String);

/// Each packet's two words, when the stores through `slot_of` give every one of them exactly once.
fn fill(taken: &[String], slot_of: &BTreeMap<String, usize>, stores: &[Store]) -> Option<Vec<[String; 2]>> {
    let mut words: Vec<[Option<String>; 2]> = vec![[None, None]; taken.len()];
    for (pointer, past, word, value) in stores {
        let cell = words.get_mut(slot_of.get(pointer)? + past)?;
        if cell[*word].replace(value.clone()).is_some() {
            return None;
        }
    }
    words.into_iter().map(|[a, b]| Some([a?, b?])).collect::<Option<Vec<_>>>().filter(|w| !w.is_empty())
}

/// The packets' order read from the stores when the takes' order contradicts them: m2c can name the reserved pointers
/// out of turn. `(p + 1)->wN = ..` makes the packet after `p` the one missing word N whose other word is stored
/// nearest; the chains so linked then stand in the order of their earliest take.
fn relink(taken: &[String], stores: &[Store]) -> Option<BTreeMap<String, usize>> {
    let direct = |name: &str, word: usize| stores.iter().any(|s| s.0 == name && s.1 == 0 && s.2 == word);
    let mut next: BTreeMap<&str, &str> = BTreeMap::new();
    for (at, (pointer, past, word, _)) in stores.iter().enumerate() {
        if *past == 0 {
            continue;
        }
        if *past != 1 {
            return None;
        }
        if next.contains_key(pointer.as_str()) {
            continue;
        }
        let after = stores.iter().enumerate()
            .filter(|(_, s)| s.1 == 0 && s.2 != *word && &s.0 != pointer && !direct(&s.0, *word) && !next.values().any(|n| *n == s.0))
            .min_by_key(|(i, _)| (i.abs_diff(at), *i < at))?;
        next.insert(pointer.as_str(), after.1 .0.as_str());
    }
    let mut slot_of = BTreeMap::new();
    let mut count = 0;
    for name in taken {
        if next.values().any(|n| n == name) {
            continue;
        }
        let mut now = Some(name.as_str());
        while let Some(one) = now {
            if slot_of.insert(one.to_string(), count).is_some() {
                return None;
            }
            count += 1;
            now = next.get(one).copied();
        }
    }
    (count == taken.len()).then_some(slot_of)
}

/// A packet word written as the SDK's macros write it: the command byte's literal first, the fields after it.
fn command_first(value: &str) -> String {
    // a cast over the whole word changes nothing in a word store
    let value = whole(r"\((?:s32|u32)\) ?(\(.*\))", value).map_or_else(|| value.to_string(), |g| g[1].clone());
    let value = value.as_str();
    let parts = alternatives(value);
    let command = |p: &str| whole(r"0[xX][0-9a-fA-F]{8}[uUlL]*", p).is_some();
    if parts.len() < 2 || parts.iter().filter(|p| command(p)).count() != 1 {
        return value.to_string();
    }
    let (first, rest): (Vec<String>, Vec<String>) = parts.into_iter().partition(|p| command(p));
    first.into_iter().chain(rest.into_iter().map(|p| if p.starts_with('(') || !p.contains(' ') { p } else { format!("({p})") })).collect::<Vec<_>>().join(" | ")
}

/// The operands of a `|` chain, through the parentheses that only group it.
fn alternatives(value: &str) -> Vec<String> {
    let value = value.trim();
    let (mut depth, mut cuts, mut closes) = (0i32, vec![], vec![]);
    let chars: Vec<char> = value.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    closes.push(i);
                }
            }
            '|' if depth == 0 => cuts.push(i),
            '?' if depth == 0 => return vec![value.to_string()],
            _ => {}
        }
    }
    if cuts.is_empty() {
        let wrapped = chars.first() == Some(&'(') && closes.first() == Some(&(chars.len() - 1));
        let inner: String = if wrapped { chars[1..chars.len() - 1].iter().collect() } else { String::new() };
        let split = if wrapped { alternatives(&inner) } else { vec![] };
        return if split.len() > 1 { split } else { vec![value.to_string()] };
    }
    let mut start = 0;
    let mut out = vec![];
    for cut in cuts.into_iter().chain([chars.len()]) {
        out.extend(alternatives(&chars[start..cut].iter().collect::<String>()));
        start = cut + 1;
    }
    out
}

/// One straight run rewritten, `None` when it takes no packet or a packet is left short.
fn run_blocks(run: &[String], plan: &Plan, kind: &str, ordered: bool) -> Option<Vec<String>> {
    let step = |p: &str| whole(r"(\w+) ?\+= ?(?:8|0x8) ?;", p).map(|g| g[1].clone());
    let take = |p: &str| whole(r"(?:\w+ ?\* ?)?(\w+) ?= ?(\w+) ?\+\+ ?;", p);
    let pointers: Vec<String> = run.iter().filter_map(|p| store(p).map(|s| s.0)).collect();
    let mut cursor: Option<Cursor> = None;
    for p in run {
        let found = take(p).filter(|g| pointers.contains(&g[1])).map(|g| (g[2].clone(), false)).or_else(|| step(p).map(|c| (c, true)));
        let Some((name, bytes)) = found else { continue };
        match &cursor {
            Some(c) if c.name != name || c.bytes != bytes => return None,
            Some(_) => {}
            None => cursor = Some(Cursor { name, bytes }),
        }
    }
    let cursor = cursor?;
    let c = cursor.name.as_str();
    let mut slot_of: BTreeMap<String, usize> = BTreeMap::new();
    let mut taken: Vec<String> = vec![];
    let mut stores: Vec<Store> = vec![];
    let mut pending: Option<String> = None;
    let mut others: Vec<String> = vec![];
    let mut first: Option<usize> = None;
    let mut literals: BTreeMap<String, String> = plan.single.clone();
    for p in run {
        if let Some(g) = take(p).filter(|g| !cursor.bytes && g[2] == c && pointers.contains(&g[1])) {
            slot_of.insert(g[1].clone(), taken.len());
            taken.push(g[1].clone());
            first.get_or_insert(others.len());
            continue;
        }
        if cursor.bytes {
            if let Some(g) = whole(&format!(r"(\w+) ?= ?{c} ?;"), p).filter(|g| pointers.contains(&g[1])) {
                if !plan.aliases.contains(&g[1]) {
                    pending = Some(g[1].clone());
                }
                continue;
            }
            if step(p).as_deref() == Some(c) {
                let name = pending.take().or_else(|| plan.aliases.first().filter(|a| pointers.contains(a)).cloned())?;
                slot_of.insert(name.clone(), taken.len());
                taken.push(name);
                first.get_or_insert(others.len());
                continue;
            }
        }
        if let Some((pointer, past, word, value)) = store(p) {
            let value = literals.get(value.trim()).cloned().unwrap_or(value);
            stores.push((pointer, past, word, value));
            continue;
        }
        if let Some(g) = whole(&format!(r"(\w+) ?= ?{LITERAL} ?;"), p) {
            literals.insert(g[1].clone(), g[2].clone());
        }
        others.push(p.clone());
    }
    let words = fill(&taken, &slot_of, &stores).or_else(|| fill(&taken, &relink(&taken, &stores)?, &stores))?;
    let values: Vec<String> = words.iter().map(|w| format!("{} {}", w[0], w[1])).collect();
    let first = first.unwrap_or(0);
    let mut before: Vec<Vec<String>> = vec![vec![]; words.len()];
    let (mut head, mut tail) = (others[..first].to_vec(), vec![]);
    for p in &others[first..] {
        let set = whole(r"(?:\w+ )?(\w+) ?= ?[^=].*;", p).map(|g| g[1].clone());
        // a literal local the packets now spell out, and a declaration with no value, stay harmless where they are
        if mentions(p, c) || whole(r"(?:break ?|return\b.*);", p).is_some() {
            tail.push(p.clone());
        } else if let Some(at) = set.as_ref().and_then(|n| values.iter().position(|v| mentions(v, n))) {
            before[at].push(p.clone());
        } else if set.as_ref().is_some_and(|n| plan.single.contains_key(n)) {
            head.push(p.clone());
        } else {
            tail.push(p.clone());
        }
    }
    let mut out = head;
    for (i, w) in words.iter().enumerate() {
        out.append(&mut before[i]);
        let (a, b) = if ordered { (command_first(&w[0]), command_first(&w[1])) } else { (w[0].clone(), w[1].clone()) };
        let open = if cursor.bytes {
            format!("{{ {kind} *_g = ({kind} *) {c}; {c} += 8;")
        } else {
            format!("{{ {kind} *_g = {c}++;")
        };
        out.push(format!("{open} _g->w0 = {a}; _g->w1 = {b}; }}"));
    }
    out.append(&mut tail);
    Some(out)
}

/// The body with every run that reserves packets written as block packets.
fn rewrite(body: &str, kind: &str, ordered: bool) -> Option<String> {
    let list = copy_tails(&unwrap_once(pieces(body)))?;
    let mut plan = plan(&list);
    // pointers set only as `p = cursor;`, on a byte cursor stepped past them once the arms have joined
    let mut copies: BTreeMap<String, bool> = BTreeMap::new();
    for p in &list {
        if let Some(g) = whole(r"(\w+) ?= ?([^=].*?) ?;", p) {
            let plain = whole(r"[A-Za-z_]\w*", &g[2]).is_some() && list.iter().any(|q| whole(&format!(r"{} ?\+= ?(?:8|0x8) ?;", g[2]), q).is_some());
            *copies.entry(g[1].clone()).or_insert(true) &= plain;
        }
    }
    // ... and never the pointer a step takes: what follows each copy, past literal locals, is not the step
    let takes = |name: &str| {
        list.iter().enumerate().any(|(i, p)| {
            whole(&format!(r"{name} ?= ?(\w+) ?;"), p).is_some_and(|g| {
                let next = list[i + 1..].iter().find(|q| whole(&format!(r"\w+ ?= ?{LITERAL} ?;"), q).is_none());
                next.is_some_and(|q| whole(&format!(r"{} ?\+= ?(?:8|0x8) ?;", g[1]), q).is_some())
            })
        })
    };
    plan.aliases = copies.iter().filter(|(n, &all)| all && !takes(n) && list.iter().any(|p| store(p).is_some_and(|s| &s.0 == *n))).map(|(n, _)| n.clone()).collect();
    if plan.aliases.len() > 1 {
        return None;
    }
    let mut out: Vec<String> = vec![];
    let mut run: Vec<String> = vec![];
    let mut changed = false;
    let mut flush = |run: &mut Vec<String>, out: &mut Vec<String>| {
        match run_blocks(run, &plan, kind, ordered) {
            Some(new) => {
                changed = true;
                out.extend(new);
            }
            None => out.append(run),
        }
        run.clear();
    };
    for p in &list {
        if is_brace(p) || p.ends_with(':') || control(p) {
            flush(&mut run, &mut out);
            out.push(p.clone());
        } else {
            run.push(p.clone());
        }
    }
    flush(&mut run, &mut out);
    // a store left through a pointer whose packet was rebuilt would read a name that is never set
    if changed {
        out.retain(|p| !plan.aliases.iter().any(|a| whole(&format!(r"{a} ?= ?\w+ ?;"), p).is_some()));
    }
    if changed {
        tidy(&mut out, ordered);
    }
    let taken = changed && out.iter().all(|p| store(p).is_none() || p.starts_with('{'));
    taken.then(|| out.join("\n    "))
}

/// A local of the function: declared, and mentioned only there and where `uses` allows.
fn only_local(list: &[String], name: &str, uses: impl Fn(&str) -> bool) -> bool {
    let declares = |p: &str| whole(&format!(r"(?:\w+ )+\*{{0,2}} ?{name} ?;"), p).is_some_and(|g| !g[0].starts_with("return"));
    list.iter().any(|p| declares(p)) && list.iter().all(|p| !mentions(p, name) || declares(p) || uses(p))
}

/// Drops the literal sets nothing reads any more; with `ordered`, writes a value read by the one packet after it into
/// that packet.
fn tidy(out: &mut Vec<String>, ordered: bool) {
    let set = |p: &str| whole(r"(\w+) ?= ?([^=].*?) ?;", p).map(|g| (g[1].clone(), g[2].clone()));
    let literal = |p: &str| set(p).filter(|(_, v)| whole(LITERAL, v).is_some());
    let dead: Vec<String> = out.iter().filter_map(|p| literal(p)).map(|(n, _)| n).filter(|n| only_local(out, n, |p| literal(p).is_some_and(|s| &s.0 == n))).collect();
    out.retain(|p| !literal(p).is_some_and(|s| dead.contains(&s.0)));
    let mut at = 0;
    while ordered && at + 1 < out.len() {
        let found = set(&out[at]).filter(|(name, _)| {
            let packet = &out[at + 1];
            let read = re(&format!(r"(?<![\w.>]){name}\b")).find_all(&cs(packet)).len();
            packet.contains("*_g") && read == 1 && only_local(out, name, |p| set(p).is_some_and(|s| &s.0 == name) || p == packet)
        });
        if let Some((name, value)) = found {
            let whole_word = format!("= {name};");
            out[at + 1] = if out[at + 1].contains(&whole_word) {
                out[at + 1].replace(&whole_word, &format!("= {value};"))
            } else {
                re(&format!(r"(?<![\w.>]){name}\b")).find_all(&cs(&out[at + 1])).first().map_or_else(|| out[at + 1].clone(), |m| {
                    let chars = cs(&out[at + 1]);
                    let (a, b) = (m[0].unwrap_or(0), m[1].unwrap_or(0));
                    format!("{}({value}){}", chars[..a].iter().collect::<String>(), chars[b..].iter().collect::<String>())
                })
            };
            out.remove(at);
        } else {
            at += 1;
        }
    }
}

/// `variants(source, name, header='', asm='', words=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], words: &[(Text, i128)]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(close) = part.clean[..part.end].iter().rposition(|&c| c == '}') else { return vec![] };
    let body: String = part.source[part.opening + 1..close].iter().collect();
    if body.contains('"') || !body.contains("w0") && !body.contains("char *") {
        return vec![];
    }
    let clean: String = blank(&cs(&body)).into_iter().collect();
    let text: String = source.iter().collect();
    // the draft's own packet type, when it has one with these two words
    let own = whole(r"(?s).*typedef struct(?: \w+)? ?\{\s*[su]32 w0\s*[;,]\s*(?:[su]32 )?w1\s*;\s*\}\s*(\w+)\s*;.*", &text).map(|g| g[1].clone());
    let kind = own.clone().unwrap_or_else(|| "RepairPacket".to_string());
    let mut children: Vec<Text> = vec![];
    for ordered in [false, true] {
        let Some(new) = rewrite(&clean, &kind, ordered) else { return vec![] };
        let mut child = edit(source, &[(part.opening + 1, close, cs(&format!("\n    {new}\n")))]);
        if own.is_none() {
            let line = child[..part.opening].iter().enumerate().rev().find(|(i, &c)| c == '\n' && child.get(i + 1).is_some_and(|c| !c.is_whitespace() && *c != '{')).map_or(0, |p| p.0 + 1);
            child.splice(line..line, cs("typedef struct { unsigned int w0; unsigned int w1; } RepairPacket;\n"));
        }
        if !children.contains(&child) {
            children.push(child);
        }
    }
    // the last block form, with its float pool word as a literal and without an unread float parameter
    let mut last = children[children.len() - 1].clone();
    if let Some((_, literal)) = super::float_literal_global::variants(&last, name, header, asm, words).pop() {
        children.push(literal.clone());
        last = literal;
    }
    if let Some(dropped) = without_unread_float(&last, name) {
        children.push(dropped);
    }
    children.into_iter().map(|t| (FAMILY.to_string(), t)).collect()
}

/// The function without a float parameter that is not the first and that the body never names.
fn without_unread_float(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let head: String = source[..part.opening].iter().collect();
    let called: String = escape(name).iter().collect();
    let found = re(&format!(r"\b{called}\s*\(")).search(&cs(&head), 0)?;
    let start = found[0]?;
    let tail: String = head.chars().skip(start).collect();
    let body: String = part.body().iter().collect();
    let found = re(r",\s*(?:f32|float)\s+(\w+)(?=\s*[,)])").search(&cs(&tail), 0)?;
    let chars = cs(&tail);
    if mentions(&body, &group(&chars, &found, 1).iter().collect::<String>()) {
        return None;
    }
    let cut: Edit = (start + found[0]?, start + found[1]?, vec![]);
    Some(edit(source, &[cut]))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gfx_reserved_packet_blocks.variants" => {
            let opt = |i: usize| a.get(i).map_or(vec![], |h| if *h == "none" || *h == "u:" { vec![] } else { text(h) });
            let words: Vec<(Text, i128)> = match a.get(4) {
                Some(w) if *w != "none" => items(w).iter().map(|p| { let kv = items(p); (text(kv[0]), kv[1].parse().unwrap()) }).collect(),
                _ => vec![],
            };
            let v = variants(&text(a[0]), &text(a[1]), &opt(2), &opt(3), &words);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &[], &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn reserved_packets_become_blocks_in_cursor_order() {
        let v = child("typedef struct { s32 w0, w1; } Gfx;\nextern Gfx *cur;\nextern s32 base;\nvoid f(void) {\n    Gfx *c;\n    Gfx *a;\n    Gfx *b;\n    s32 *p;\n    c = cur;\n    a = c++;\n    b = c++;\n    (a)->w0 = 1;\n    (b)->w1 = *p; (a + 1)->w0 = 3; (a)->w1 = 2;\n    p = &base;\n    cur = c;\n}\n");
        assert_eq!(v.len(), 2);
        assert!(v[1].contains("_g->w1 = *(&base);") && !v[1].contains("p = &base;"), "{}", v[1]);
        let order = ["c = cur;", "Gfx *_g = c++; _g->w0 = 1; _g->w1 = 2;", "p = &base;", "Gfx *_g = c++; _g->w0 = 3; _g->w1 = *p;", "cur = c;"];
        let mut at = 0;
        for line in order {
            at += v[0][at..].find(line).unwrap_or_else(|| panic!("{line}:\n{}", v[0])) + line.len();
        }
    }

    #[test]
    fn a_goto_tail_is_copied_and_a_byte_cursor_is_stepped() {
        let v = child("extern void *cur;\nvoid *f(s32 n, f32 unused, void *gp) {\n    u32 tag;\n    void *a;\n    void *last;\n    switch (n) {\n    case 0:\n        a = gp; gp += 8;\n        *((s32 *) (((char *) a) + 0)) = 5;\n        goto join;\n    case 1:\n        a = gp; tag = 7; gp += 8;\n        *((s32 *) (((char *) a) + 0)) = 6;\n    join:\n        *((s32 *) (((char *) a) + 4)) = tag;\n        last = gp;\n        break;\n    default:\n        last = gp;\n        break;\n    }\n    gp += 8;\n    *((s32 *) (((char *) last) + 0)) = 9;\n    *((s32 *) (((char *) last) + 4)) = 0;\n    cur = gp;\n    return gp;\n}\n");
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(!v[0].contains("goto") && !v[0].contains("last = gp"), "{}", v[0]);
        for packet in ["_g->w0 = 5; _g->w1 = 7;", "_g->w0 = 6; _g->w1 = 7;", "_g->w0 = 9; _g->w1 = 0;"] {
            assert!(v[0].contains(packet), "{packet}:\n{}", v[0]);
        }
        assert!(v[0].contains("typedef struct { unsigned int w0; unsigned int w1; } RepairPacket;"));
        assert!(v[1].contains("s32 n, void *gp"), "{}", v[1]);
    }

    #[test]
    fn pointers_named_out_of_turn_follow_the_next_packet_stores() {
        let v = child("typedef struct { u32 w0; u32 w1; } Gfx;\nextern Gfx *cur;\nvoid f(void) {\n    Gfx *c;\n    Gfx *a;\n    Gfx *b;\n    c = cur;\n    b = c++;\n    a = c++;\n    a->w0 = 1; a->w1 = 2;\n    (a + 1)->w0 = 3;\n    b->w1 = (x << 12) | (y | 0xED000000);\n    cur = c;\n}\n");
        assert!(v[0].contains("_g->w0 = 1; _g->w1 = 2; }") && v[0].find("_g->w0 = 1;") < v[0].find("_g->w0 = 3;"), "{}", v[0]);
        assert!(v[1].contains("_g->w1 = 0xED000000 | (x << 12) | y;"), "{}", v[1]);
    }

    #[test]
    fn a_packet_short_of_a_word_is_left_alone() {
        assert!(child("extern Gfx *cur;\nvoid f(void) {\n    Gfx *c;\n    Gfx *a;\n    c = cur;\n    a = c++;\n    a->w0 = 1;\n    cur = c;\n}\n").is_empty());
        assert!(child("void f(void) {\n    g();\n}\n").is_empty());
    }
}
