//! Rust-only repair: a run of `X = 0.0f;` stores as one chain, nested in the order the target stores them.
//!
//! GCC 2.7.2 keeps one float literal in a register for a chained store (`mtc1 $zero, $f20` once, then `swc1 $f20` to
//! each place) and stores a chain's innermost place first. Separate statements give `sw $zero` each, and of the 120
//! nest orders of a five-store chain only the one whose innermost-first order is the target's `swc1` order is exact
//! (an N64 menu-state function, KMC GCC 2.7.2 -O2: 2002 as statements, 90 as a chain in the written order, 0 in the
//! target's). So each store of the run is found among the target's stores of one float register (a `D_<address>`
//! symbol by its address, a local array by `K($sp)`, a pointer local by `K($reg)`, the one named global left over by
//! elimination) and the chain is written outermost-first in the reverse of that order:
//!
//! ```c
//! cam[0] = 0.0f; dir[0] = 0.0f; D_80153204[2] = 0.0f; table[2] = 0.0f; D_80153204[0] = 0.0f;
//! /* swc1 order: D_80153204, 0($v0), D_8015320C, D_801531DC, 0x68($sp) */
//! dir[0] = table[2] = D_80153204[2] = cam[0] = D_80153204[0] = 0.0f;
//! ```
//!
//! A rule cannot do this: the order is computed from the target (each lvalue paired with a store's address), and a
//! rule's sites neither reorder their captures nor compare a symbol's address with a subscript.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "literal_store_run_chain_target_order",
    families: &["literal_store_run_chain_target_order"],
    needs: &["source", "name", "asm"],
    order: 118,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "literal_store_run_chain_target_order";
const MIN_RUN: usize = 3;
const MAX_RUN: usize = 12;
const MAX_CHILDREN: usize = 4;

/// Where a C store goes, as far as the source says.
#[derive(Clone, Debug, PartialEq)]
enum Place {
    /// `D_80153204[2]`: the address.
    Address(u64),
    /// A named global and the byte offset in it.
    Named(String, i64),
    /// A local array and the byte offset in it.
    Frame(String, i64),
    /// Through a pointer local, at a byte offset.
    Pointer(String, i64),
}

/// Where a target store goes.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Symbol(String, i64),
    Frame(i64),
    Register(String, i64),
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim();
    let (negative, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest.trim()),
        None => (false, s),
    };
    let value = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) => s.parse().ok()?,
        None => return None,
    };
    Some(if negative { -value } else { value })
}

fn symbol_address(name: &str) -> Option<u64> {
    let hex = name.strip_prefix("D_")?;
    (hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| u64::from_str_radix(hex, 16).ok()).flatten()
}

/// A float literal: `0.0f`, `1.0f`, `-0.5f`.
fn float_literal(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let Some(s) = s.strip_suffix('f').or_else(|| s.strip_suffix('F')) else { return false };
    let Some((whole, fraction)) = s.split_once('.') else { return false };
    !whole.is_empty() && whole.chars().all(|c| c.is_ascii_digit()) && fraction.chars().all(|c| c.is_ascii_digit())
}

/// `name`, `name[2]`, `name[1][3]` or `*name`: the name, whether it is a dereference, and the subscripts.
fn lvalue(s: &str) -> Option<(String, bool, Vec<i64>)> {
    if let Some(rest) = s.strip_prefix('*') {
        return is_ident(rest).then(|| (rest.to_string(), true, vec![]));
    }
    let (name, mut rest) = match s.find('[') {
        Some(at) => (&s[..at], &s[at..]),
        None => (s, ""),
    };
    if !is_ident(name) {
        return None;
    }
    let mut subscripts = vec![];
    while !rest.is_empty() {
        let close = rest.find(']')?;
        subscripts.push(number(&rest[1..close]).filter(|k| *k >= 0)?);
        rest = &rest[close + 1..];
        if !rest.is_empty() && !rest.starts_with('[') {
            return None;
        }
    }
    (subscripts.len() <= 2).then(|| (name.to_string(), false, subscripts))
}

/// What a float declaration says of `name`: `Some((pointer, dimensions))` for `f32 *name`, `f32 name[3]`,
/// `f32 name[4][4]`, `f32 name[]` (a missing size is 0) or `f32 name`.
fn declared(text: &str, name: &str) -> Option<(bool, Vec<i64>)> {
    let mut found = None;
    for statement in text.split([';', '{', '}', '(', ')']) {
        let mut words = statement.trim();
        for storage in ["extern ", "static ", "const ", "register "] {
            words = words.strip_prefix(storage).unwrap_or(words).trim_start();
        }
        let Some(declarators) = words.strip_prefix("f32").or_else(|| words.strip_prefix("float")) else { continue };
        if !declarators.starts_with([' ', '\t', '*']) {
            continue;
        }
        for declarator in declarators.split(',') {
            let declarator = declarator.split('=').next().unwrap_or("").trim();
            let (pointer, rest) = match declarator.strip_prefix('*') {
                Some(rest) => (true, rest.trim()),
                None => (false, declarator),
            };
            let (ident, mut dims_text) = match rest.find('[') {
                Some(at) => (rest[..at].trim(), &rest[at..]),
                None => (rest, ""),
            };
            if ident != name {
                continue;
            }
            let mut dims = vec![];
            let mut good = true;
            while !dims_text.is_empty() {
                let Some(close) = dims_text.find(']') else {
                    good = false;
                    break;
                };
                let inner = dims_text[1..close].trim();
                match (inner.is_empty(), number(inner)) {
                    (true, _) => dims.push(0),
                    (false, Some(n)) if n > 0 => dims.push(n),
                    _ => good = false,
                }
                dims_text = dims_text[close + 1..].trim_start();
                if !dims_text.is_empty() && !dims_text.starts_with('[') {
                    good = false;
                }
                if !good {
                    break;
                }
            }
            if !good || (pointer && !dims.is_empty()) || dims.len() > 2 {
                return None;
            }
            if found.is_some() {
                return None; // declared twice (shadowed): not followed
            }
            found = Some((pointer, dims));
        }
    }
    found
}

/// The byte offset of `name[i][j]` in an array of those dimensions of 4-byte floats.
fn element_offset(dims: &[i64], subscripts: &[i64]) -> Option<i64> {
    match (dims.len(), subscripts.len()) {
        (0, 0) => Some(0),
        (1, 1) => Some(4 * subscripts[0]),
        (2, 2) if dims[1] > 0 && subscripts[1] < dims[1] => Some(4 * (subscripts[0] * dims[1] + subscripts[1])),
        _ => None,
    }
}

fn place(lv: &str, body: &str, signature: &str, head: &str) -> Option<Place> {
    let (name, deref, subscripts) = lvalue(lv)?;
    if let Some((pointer, dims)) = declared(body, &name).or_else(|| declared(signature, &name)) {
        return if pointer {
            match (deref, subscripts.len()) {
                (true, 0) => Some(Place::Pointer(name, 0)),
                (false, 1) => Some(Place::Pointer(name, 4 * subscripts[0])),
                _ => None,
            }
        } else if deref || dims.is_empty() {
            None // a scalar float local lives in a register: no store to find
        } else {
            Some(Place::Frame(name, element_offset(&dims, &subscripts)?))
        };
    }
    // Any other local of that name (another type) is not followed.
    if (has_word(body, &name) && declares_other(body, &name)) || has_word(signature, &name) {
        return None;
    }
    let (pointer, dims) = declared(head, &name)?;
    if pointer || deref {
        return None;
    }
    let offset = element_offset(&dims, &subscripts)?;
    Some(match symbol_address(&name) {
        Some(address) => Place::Address(address + offset as u64),
        None => Place::Named(name, offset),
    })
}

fn has_word(text: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(word) {
        let (start, end) = (from + at, from + at + word.len());
        let before = text[..start].chars().next_back();
        let after = text[end..].chars().next();
        let inner = |c: Option<char>| matches!(c, Some(c) if c.is_ascii_alphanumeric() || c == '_');
        if !inner(before) && !inner(after) {
            return true;
        }
        from = end;
    }
    false
}

/// `name` is declared in the body with some type (`s32 name;`, `Vec3 *name;`, `u8 name[4];`).
fn declares_other(body: &str, name: &str) -> bool {
    body.split([';', '{', '}']).any(|statement| {
        let statement = statement.trim();
        let Some(first) = statement.split_whitespace().next() else { return false };
        if !is_ident(first) || matches!(first, "return" | "goto" | "case" | "else" | "do") || statement.contains('=') && !statement.contains(' ') {
            return false;
        }
        let rest = statement[first.len()..].trim_start();
        if rest.is_empty() || rest.starts_with(['=', '[', '(', '-', '+', '.', '<', '>', '&', '|']) {
            return false;
        }
        rest.split(',').any(|d| {
            let d = d.split('=').next().unwrap_or("").trim().trim_start_matches('*').trim();
            d.split('[').next().unwrap_or("").trim() == name
        })
    })
}

/// The target's float stores, in order: `(position, register, place)`; `position` counts instructions.
fn target_stores(asm: &str) -> (Vec<(usize, String, Target)>, Vec<String>) {
    let mut codes: Vec<String> = vec![];
    for line in asm.lines() {
        let mut code = String::new();
        let mut rest = line;
        while let Some(open) = rest.find("/*") {
            code.push_str(&rest[..open]);
            code.push(' ');
            rest = match rest[open..].find("*/") {
                Some(close) => &rest[open + close + 2..],
                None => "",
            };
        }
        code.push_str(rest);
        let code = code.split_whitespace().collect::<Vec<_>>().join(" ");
        if code.is_empty() || code.starts_with('.') || code.starts_with("glabel") || code.starts_with("endlabel") || code.starts_with("nonmatching") {
            continue;
        }
        codes.push(code);
    }
    let mut stores = vec![];
    for (position, code) in codes.iter().enumerate() {
        let Some(operands) = code.strip_prefix("swc1 ") else { continue };
        let Some((register, address)) = operands.split_once(',') else { continue };
        let address = address.trim();
        let Some(open) = address.rfind('(') else { continue };
        let Some(base) = address[open + 1..].strip_suffix(')') else { continue };
        let displacement = address[..open].trim();
        let target = if let Some(inner) = displacement.strip_prefix("%lo(").and_then(|d| d.strip_suffix(')')) {
            let (symbol, offset) = match inner.split_once('+') {
                Some((symbol, offset)) => (symbol.trim(), number(offset)),
                None => (inner.trim(), Some(0)),
            };
            match offset {
                Some(offset) if is_ident(symbol) => Target::Symbol(symbol.to_string(), offset),
                _ => continue,
            }
        } else {
            let Some(offset) = number(displacement) else { continue };
            if base == "$sp" {
                Target::Frame(offset)
            } else {
                Target::Register(base.to_string(), offset)
            }
        };
        stores.push((position, register.trim().to_string(), target));
    }
    (stores, codes)
}

/// Nothing between two stores of the window jumps, is a label, or mentions the float register.
fn straight(codes: &[String], from: usize, to: usize, register: &str) -> bool {
    codes[from + 1..to].iter().all(|code| {
        let op = code.split_whitespace().next().unwrap_or("");
        !(code.ends_with(':') || op.starts_with('b') || op.starts_with('j') || has_register(code, register))
    })
}

fn has_register(code: &str, register: &str) -> bool {
    code.split([' ', ',', '(', ')']).any(|word| word == register)
}

/// Pair every C store of the run with one store of the window: `order[i]` is the window position of run store `i`.
fn pair(places: &[Place], window: &[&Target]) -> Option<Vec<usize>> {
    let n = places.len();
    let mut order: Vec<Option<usize>> = vec![None; n];
    let mut taken = vec![false; n];
    let mut give = |i: usize, w: usize, order: &mut Vec<Option<usize>>, taken: &mut Vec<bool>| -> bool {
        if taken[w] || order[i].is_some() {
            return false;
        }
        taken[w] = true;
        order[i] = Some(w);
        true
    };
    // Addresses and same-named symbols say exactly which store.
    for (i, place) in places.iter().enumerate() {
        let found: Vec<usize> = match place {
            Place::Address(address) => (0..n)
                .filter(|w| matches!(window[*w], Target::Symbol(s, o) if symbol_address(s).map(|a| a as i64 + o) == Some(*address as i64)))
                .collect(),
            Place::Named(name, offset) => (0..n).filter(|w| matches!(window[*w], Target::Symbol(s, o) if s == name && o == offset)).collect(),
            _ => continue,
        };
        match (place, found.len()) {
            (_, 1) => {
                if !give(i, found[0], &mut order, &mut taken) {
                    return None;
                }
            }
            (Place::Named(..), 0) => {}
            _ => return None,
        }
    }
    // One named global left and one symbol store left: that one.
    let named: Vec<usize> = (0..n).filter(|i| order[*i].is_none() && matches!(places[*i], Place::Named(..))).collect();
    let symbols: Vec<usize> = (0..n).filter(|w| !taken[*w] && matches!(window[*w], Target::Symbol(..))).collect();
    match (named.len(), symbols.len()) {
        (0, 0) => {}
        (1, 1) => {
            give(named[0], symbols[0], &mut order, &mut taken);
        }
        _ => return None,
    }
    // One local array: its elements rise with the frame offsets. One pointer local: its offsets are the stores'.
    let frames: Vec<usize> = (0..n).filter(|i| matches!(places[*i], Place::Frame(..))).collect();
    let slots: Vec<usize> = (0..n).filter(|w| matches!(window[*w], Target::Frame(_))).collect();
    if frames.len() != slots.len() {
        return None;
    }
    if !frames.is_empty() {
        let name_of = |i: usize| match &places[i] {
            Place::Frame(name, offset) => (name.clone(), *offset),
            _ => unreachable!(),
        };
        let slot_of = |w: usize| match window[w] {
            Target::Frame(offset) => *offset,
            _ => unreachable!(),
        };
        if frames.iter().any(|i| name_of(*i).0 != name_of(frames[0]).0) {
            return None;
        }
        let base = slots.iter().map(|w| slot_of(*w)).min()? - frames.iter().map(|i| name_of(*i).1).min()?;
        for i in &frames {
            let wanted = base + name_of(*i).1;
            let w = *slots.iter().find(|w| slot_of(**w) == wanted)?;
            if !give(*i, w, &mut order, &mut taken) {
                return None;
            }
        }
    }
    let pointers: Vec<usize> = (0..n).filter(|i| matches!(places[*i], Place::Pointer(..))).collect();
    let through: Vec<usize> = (0..n).filter(|w| matches!(window[*w], Target::Register(..))).collect();
    if pointers.len() != through.len() {
        return None;
    }
    if !pointers.is_empty() {
        let pointer_of = |i: usize| match &places[i] {
            Place::Pointer(name, offset) => (name.clone(), *offset),
            _ => unreachable!(),
        };
        if pointers.iter().any(|i| pointer_of(*i).0 != pointer_of(pointers[0]).0) {
            return None;
        }
        let register = match window[through[0]] {
            Target::Register(register, _) => register.clone(),
            _ => unreachable!(),
        };
        for i in &pointers {
            let wanted = pointer_of(*i).1;
            let w = *through.iter().find(|w| matches!(window[**w], Target::Register(r, o) if *r == register && *o == wanted))?;
            if !give(*i, w, &mut order, &mut taken) {
                return None;
            }
        }
    }
    order.into_iter().collect()
}

/// The chains of `run` the target has: for each window of its stores of one float register that pairs with the run,
/// the lvalues from the last stored to the first (a chain stores its innermost place first).
fn chains(run: &[&str], places: &[Place], stores: &[(usize, String, Target)], codes: &[String]) -> Vec<String> {
    let n = run.len();
    let mut seen: HashSet<Vec<usize>> = HashSet::new();
    let mut out = vec![];
    for at in 0..(stores.len() + 1).saturating_sub(n) {
        let window = &stores[at..at + n];
        let register = &window[0].1;
        if window.iter().any(|s| s.1 != *register) || !window.windows(2).all(|w| straight(codes, w[0].0, w[1].0, register)) {
            continue;
        }
        let targets: Vec<&Target> = window.iter().map(|s| &s.2).collect();
        let Some(order) = pair(places, &targets) else { continue };
        if !seen.insert(order.clone()) {
            continue;
        }
        let mut by_position: Vec<(usize, &str)> = order.iter().copied().zip(run.iter().copied()).collect();
        by_position.sort_by(|a, b| b.0.cmp(&a.0));
        out.push(by_position.iter().map(|(_, lv)| *lv).collect::<Vec<_>>().join(" = "));
    }
    out
}

/// `expr` calls nothing and names none of `arrays`: a store of it can change places with a store to their elements.
fn pure_of(expr: &str, arrays: &HashSet<String>) -> bool {
    let chars: Vec<char> = expr.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_alphabetic() || chars[i] == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let mut next = i;
            while next < chars.len() && chars[next] == ' ' {
                next += 1;
            }
            let cast = matches!(word.as_str(), "f32" | "float" | "s32" | "u32" | "int" | "s16" | "u16" | "s8" | "u8" | "f64" | "double");
            if arrays.contains(&word) || (next < chars.len() && chars[next] == '(' && !cast) {
                return false;
            }
        } else {
            if matches!(chars[i], '=' | '{' | '}' | ';') || (chars[i] == '+' && chars.get(i + 1) == Some(&'+')) || (chars[i] == '-' && chars.get(i + 1) == Some(&'-')) {
                return false;
            }
            i += 1;
        }
    }
    true
}

/// A straight run of stores to the elements of local float arrays, the equal literals among them scattered
/// (`m[0][1] = 0.0f; m[1][1] = k; m[1][0] = 0.0f; ...`): each array's stores of one literal gathered into the chain
/// the target has, after the run's last store to that array (and, as a second child, where the last of them stood).
#[allow(clippy::too_many_arguments)]
fn gathered(
    source: &[char],
    lines: &[(usize, usize, String)],
    body: &str,
    signature: &str,
    head: &str,
    stores: &[(usize, String, Target)],
    codes: &[String],
    out: &mut Vec<(Text, Text)>,
) {
    // One element store per line: (array, lvalue, value, indent).
    let element: Vec<Option<(String, String, String, String)>> = lines
        .iter()
        .map(|(_, _, line)| {
            let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let statement = line.trim().strip_suffix(';')?;
            let (lv, value) = statement.split_once(" = ")?;
            let (name, deref, subscripts) = lvalue(lv.trim())?;
            if deref || subscripts.is_empty() || !matches!(place(lv.trim(), body, signature, head), Some(Place::Frame(..))) {
                return None;
            }
            Some((name, lv.trim().to_string(), value.trim().to_string(), indent))
        })
        .collect();
    let mut first = 0;
    while first < lines.len() {
        if element[first].is_none() {
            first += 1;
            continue;
        }
        let mut last = first;
        while last + 1 < lines.len() && element[last + 1].is_some() {
            last += 1;
        }
        let run: Vec<(usize, &(String, String, String, String))> = (first..=last).map(|i| (i, element[i].as_ref().unwrap())).collect();
        first = last + 1;
        let arrays: HashSet<String> = run.iter().map(|(_, e)| e.0.clone()).collect();
        let lvalues: HashSet<&str> = run.iter().map(|(_, e)| e.1.as_str()).collect();
        if run.len() < MIN_RUN + 1 || lvalues.len() != run.len() || !run.iter().all(|(_, e)| float_literal(&e.2) || pure_of(&e.2, &arrays)) {
            continue;
        }
        // (lines to drop, the chain's line, after the array's last store, after the last member)
        let mut found: Vec<(Vec<usize>, String, usize, usize)> = vec![];
        let mut keys: Vec<(String, String)> = vec![];
        for (_, e) in &run {
            let key = (e.0.clone(), e.2.clone());
            if float_literal(&e.2) && !keys.contains(&key) {
                keys.push(key);
            }
        }
        for (array, literal) in keys {
            let members: Vec<usize> = run.iter().filter(|(_, e)| e.0 == array && e.2 == literal).map(|(i, _)| *i).collect();
            let n = members.len();
            if !(MIN_RUN..=MAX_RUN).contains(&n) || members[n - 1] - members[0] == n - 1 {
                continue; // too few, or already side by side: the plain run
            }
            let names: Vec<&str> = members.iter().map(|i| element[*i].as_ref().unwrap().1.as_str()).collect();
            let Some(places) = names.iter().map(|lv| place(lv, body, signature, head)).collect::<Option<Vec<Place>>>() else { continue };
            let Some(chain) = chains(&names, &places, stores, codes).into_iter().next() else { continue };
            let indent = &element[members[0]].as_ref().unwrap().3;
            let end = run.iter().filter(|(_, e)| e.0 == array).map(|(i, _)| *i).max().unwrap();
            found.push((members.clone(), format!("{indent}{chain} = {literal};\n"), end, members[n - 1]));
        }
        if found.is_empty() {
            continue;
        }
        for at_end in [true, false] {
            let mut edits: Vec<Edit> = vec![];
            for (members, chain, end, last_member) in &found {
                let after = if at_end { *end } else { *last_member };
                for i in members {
                    if *i != after {
                        edits.push((lines[*i].0, lines[*i].1, vec![]));
                    }
                }
                if members.contains(&after) {
                    edits.push((lines[after].0, lines[after].1, cs(chain)));
                } else {
                    edits.push((lines[after].1, lines[after].1, cs(chain)));
                }
            }
            let child = edit(source, &edits);
            if !out.iter().any(|(_, t)| *t == child) {
                out.push((cs(FAMILY), child));
            }
            if out.len() >= MAX_CHILDREN {
                return;
            }
        }
    }
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let asm: String = asm.iter().collect();
    let (stores, codes) = target_stores(&asm);
    if stores.len() < MIN_RUN {
        return vec![];
    }
    let clean = &part.clean;
    let head: String = clean[..part.opening].iter().collect();
    let body: String = clean[part.opening..part.end].iter().collect();
    // The parameter list: from the last `(` of the definition's line(s) to the body.
    let signature = match head.rfind(';').map(|at| at + 1).or(Some(0)) {
        Some(from) => head[from..].to_string(),
        None => String::new(),
    };
    let head = &head[..head.len() - signature.len()];

    // The body's lines with their spans in the source.
    let mut lines: Vec<(usize, usize, String)> = vec![];
    let mut start = part.opening;
    for at in part.opening..part.end {
        if clean[at] == '\n' {
            lines.push((start, at + 1, clean[start..at].iter().collect()));
            start = at + 1;
        }
    }
    // One store per line: (lvalue, literal, indent).
    let stores_c: Vec<Option<(String, String, String)>> = lines
        .iter()
        .map(|(_, _, line)| {
            let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let statement = line.trim().strip_suffix(';')?;
            let (lv, value) = statement.split_once(" = ")?;
            (float_literal(value.trim()) && lvalue(lv.trim()).is_some()).then(|| (lv.trim().to_string(), value.trim().to_string(), indent))
        })
        .collect();

    let mut out: Vec<(Text, Text)> = vec![];
    let mut first = 0;
    while first < lines.len() {
        let Some((_, literal, indent)) = &stores_c[first] else {
            first += 1;
            continue;
        };
        let mut last = first;
        while last + 1 < lines.len() && matches!(&stores_c[last + 1], Some((_, l, _)) if l == literal) {
            last += 1;
        }
        let run: Vec<&str> = (first..=last).map(|i| stores_c[i].as_ref().unwrap().0.as_str()).collect();
        let next = last + 1;
        let n = run.len();
        let distinct = run.iter().collect::<HashSet<_>>().len() == n;
        if (MIN_RUN..=MAX_RUN).contains(&n) && distinct {
            let places: Option<Vec<Place>> = run.iter().map(|lv| place(lv, &body, &signature, head)).collect();
            if let Some(places) = places {
                for chain in chains(&run, &places, &stores, &codes) {
                    let edits: Vec<Edit> = vec![(lines[first].0, lines[last].1, cs(&format!("{indent}{chain} = {literal};\n")))];
                    out.push((cs(FAMILY), edit(source, &edits)));
                    if out.len() >= MAX_CHILDREN {
                        return out;
                    }
                }
            }
        }
        first = next;
    }
    gathered(source, &lines, &body, &signature, head, &stores, &codes, &mut out);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "literal_store_run_chain_target_order.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "\
extern f32 table[];
extern f32 D_80153204[];
void build(f32 *, f32 *);
void g(void) {
    f32 dir[3];
    f32 *cam;

    cam = table;
    cam[0] = 0.0f;
    dir[0] = 0.0f;
    D_80153204[2] = 0.0f;
    table[2] = 0.0f;
    D_80153204[0] = 0.0f;
    D_80153204[1] = 115.0f;
    build(cam, dir);
}
";

    const ASM: &str = "\
    /* 0 0 0 */  mtc1       $zero, $fs0
    /* 0 0 0 */  addiu      $a1, $sp, 0x68
    /* 0 0 0 */  lui        $at, %hi(D_80153204)
    /* 0 0 0 */  swc1       $fs0, %lo(D_80153204)($at)
    /* 0 0 0 */  swc1       $fs0, 0x0($v0)
    /* 0 0 0 */  lui        $at, %hi(D_8015320C)
    /* 0 0 0 */  swc1       $fs0, %lo(D_8015320C)($at)
    /* 0 0 0 */  lui        $at, %hi(D_801531DC)
    /* 0 0 0 */  swc1       $fs0, %lo(D_801531DC)($at)
    /* 0 0 0 */  swc1       $fs0, 0x68($sp)
    /* 0 0 0 */  lui        $at, %hi(D_80153208)
    /* 0 0 0 */  swc1       $fv0, %lo(D_80153208)($at)
";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("g"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn run_chained_in_the_target_store_order() {
        let out = run(SOURCE, ASM);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    cam = table;\n    dir[0] = table[2] = D_80153204[2] = cam[0] = D_80153204[0] = 0.0f;\n    D_80153204[1] = 115.0f;\n"), "{}", out[0]);
    }

    #[test]
    fn local_array_elements_follow_their_frame_offsets() {
        let source = "void g(void) {\n    f32 m[4][4];\n\n    m[0][1] = 0.0f;\n    m[1][0] = 0.0f;\n    m[2][3] = 0.0f;\n    use(m);\n}\n";
        let asm = "mtc1 $zero, $f20\nswc1 $f20, 0x4c($sp)\nswc1 $f20, 0x24($sp)\nswc1 $f20, 0x30($sp)\n";
        let out = run(source, asm);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    m[1][0] = m[0][1] = m[2][3] = 0.0f;\n"), "{}", out[0]);
    }

    #[test]
    fn declines_without_the_stores_or_a_way_to_tell_them_apart() {
        // No run of that register's stores in the target.
        assert!(run(SOURCE, "mtc1 $zero, $fs0\nswc1 $fs0, 0x0($v0)\nswc1 $fs0, 0x68($sp)\n").is_empty());
        // A branch between the stores: not one chain.
        assert!(run(SOURCE, &ASM.replace("lui        $at, %hi(D_8015320C)", "beqz       $v1, .L1")).is_empty());
        // Two named globals: which store is whose cannot be told.
        let two = SOURCE.replace("extern f32 table[];", "extern f32 table[];\nextern f32 other[];").replace("D_80153204[2] = 0.0f;", "other[2] = 0.0f;");
        assert!(run(&two, ASM).is_empty());
        // An address the target never stores to.
        assert!(run(&SOURCE.replace("D_80153204[2] = 0.0f;", "D_80153204[3] = 0.0f;"), ASM).is_empty());
        // Two stores only, and stores of differing literals.
        let short = SOURCE.replace("    dir[0] = 0.0f;\n    D_80153204[2] = 0.0f;\n    table[2] = 0.0f;\n", "");
        assert!(run(&short, ASM).is_empty());
        // A scalar float local is no store.
        let scalar = SOURCE.replace("    f32 dir[3];", "    f32 dir[3];\n    f32 z;").replace("table[2] = 0.0f;", "z = 0.0f;");
        assert!(run(&scalar, ASM).is_empty());
    }

    #[test]
    fn scattered_zero_stores_of_a_local_matrix_gathered() {
        let source = "\
void g(f32 *p) {
    f32 m[4][4];

    m[0][0] = p[0];
    m[0][1] = 0.0f;
    m[1][0] = 0.0f;
    m[1][1] = 2.0f;
    m[2][3] = 0.0f;
    m[3][3] = 1.0f;
    use(m);
}
";
        let asm = "mtc1 $zero, $f20\nswc1 $f0, 0x20($sp)\nswc1 $f20, 0x4c($sp)\nswc1 $f20, 0x24($sp)\nswc1 $f20, 0x30($sp)\n";
        let out = run(source, asm);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("    m[0][0] = p[0];\n    m[1][1] = 2.0f;\n    m[3][3] = 1.0f;\n    m[1][0] = m[0][1] = m[2][3] = 0.0f;\n    use(m);\n"), "{}", out[0]);
        assert!(out[1].contains("    m[0][0] = p[0];\n    m[1][1] = 2.0f;\n    m[1][0] = m[0][1] = m[2][3] = 0.0f;\n    m[3][3] = 1.0f;\n"), "{}", out[1]);
        // A store between them that reads the matrix or calls: they stay where they are.
        assert!(run(&source.replace("m[1][1] = 2.0f;", "m[1][1] = m[0][1];"), asm).is_empty());
        assert!(run(&source.replace("m[1][1] = 2.0f;", "m[1][1] = h(p);"), asm).is_empty());
    }
}
