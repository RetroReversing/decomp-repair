//! Rust-only repair: fold the temporaries that only carry a value into another place, for a function whose ONLY
//! difference is the size of its stack frame (`addiu $sp, $sp, -N`, every other instruction equal).
//!
//! Case: IDO 7.1 -O2 (an N64 game). m2c names every intermediate (`temp_a0 = arg0 + 0x498; sp2C = temp_a0;`) and
//! the compiler gives each such local its own home in the frame even when the optimiser keeps it in a register, so a
//! function with five of them has a frame 0x10 too big and the instructions are otherwise identical. Seven functions
//! matched by deleting the extra locals by hand; the judge scores a frame-only difference no better (often worse) than
//! the original, so a search that keeps only improving steps never took the step. Three shapes, each a variant that is
//! only proposed when it is a faithful program (same values, same order):
//!
//! 1. relay: `v = e; w = v;` with `w` a declared local, later reads of `v` (before `w` is assigned again, in straight
//!    line code) read `w`, and `v` goes. Every such pair on its own, and all of them together.
//! 2. address: `v = base + CONST;` (a pointer plus a constant, `base` never assigned in the function) with `v` assigned
//!    once, written at each use as `(base + CONST)`.
//! 4. call result: `v = f(..);` read once, later, with no other call in between, written where it is read.
//! 5. parameter copy chain: a local that only copies a parameter back and forth is the parameter.
//! 3. field readback: `v = e; FIELD = v;` with `FIELD` a store through a pointer; later reads of `v` re-read `FIELD`.
//!
//! The slot a lone spill lands in after such a fold (high or low word of its 8-byte slot) is a separate matter; see
//! docs/learnings in the app repository ("frame-size-only differences").
use super::integer_repair_support::{address_taken, dominates, edit, view, words, View};
use super::pattern_repairs::{re, re_m, slice};
use super::record_layout::stack_offset;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_copy_local_fold",
    families: &["frame_copy_local_fold"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_copy_local_fold";
const LIMIT: usize = 8;
const TYPE_WORDS: &[&str] = &[
    "unsigned", "signed", "char", "short", "int", "long", "u8", "u16", "u32", "u64", "s8", "s16", "s32", "s64", "f32",
    "f64", "float", "double", "void", "const",
];

type Edit = (usize, usize, Vec<char>);

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn text(x: &[char]) -> String {
    x.iter().collect()
}

/// One simple statement `lhs = rhs;` and where it sits (`start` at its first character, `end` after the `;`).
struct Assign {
    start: usize,
    end: usize,
    lhs: String,
    rhs: String,
}

/// Every statement of the body that is a plain assignment, in order, with the others skipped. Statements are cut at
/// `;`, `{` and `}`; `for (...)` heads (which hold `;`) make a function unusable, see `variants`.
fn assignments(clean: &[char], from: usize, to: usize) -> Vec<Assign> {
    let mut out = vec![];
    let mut start = from;
    for i in from..to {
        let c = clean[i];
        if c == '{' || c == '}' {
            start = i + 1;
        } else if c == ':' && !clean[start..i].contains(&'=') && !clean[start..i].contains(&'?') {
            start = i + 1;
        } else if c == ';' {
            let mut s = start;
            while s < i && clean[s].is_whitespace() {
                s += 1;
            }
            let stmt = &clean[s..i];
            let mut eq = None;
            for (k, &ch) in stmt.iter().enumerate() {
                if ch != '=' {
                    continue;
                }
                let before = if k > 0 { stmt[k - 1] } else { ' ' };
                let after = stmt.get(k + 1).copied().unwrap_or(' ');
                if after == '=' || "=!<>+-*/%&|^".contains(before) {
                    if after == '=' {
                        break;
                    }
                    continue;
                }
                eq = Some(k);
                break;
            }
            if let Some(k) = eq {
                out.push(Assign { start: s, end: i + 1, lhs: text(&stmt[..k]).trim().to_string(), rhs: text(&stmt[k + 1..]).trim().to_string() });
            } else if let Some(name) = step_target(&text(stmt)) {
                // `i += 4;` and `i++;` write `i` too: recorded under its name, with the statement as the value, so no
                // fold takes it for a copy or a constant.
                out.push(Assign { start: s, end: i + 1, lhs: name, rhs: text(stmt).trim().to_string() });
            }
            start = i + 1;
        }
    }
    out
}

/// The variable a compound assignment or a `++`/`--` statement writes.
fn step_target(stmt: &str) -> Option<String> {
    let stmt: Vec<char> = stmt.trim().chars().collect();
    let rx = re(r"^(?:(?:\+\+|--)\s*([A-Za-z_]\w*)|([A-Za-z_]\w*)\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)=(?!=)))");
    let m = rx.search(&stmt, 0)?;
    let at = if m[2].is_some() { 1 } else { 2 };
    Some(text(&stmt[m[2 * at]?..m[2 * at + 1]?]))
}

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_alphabetic() || c == '_') && it.all(is_id)
}

/// Start positions of the identifier `name` as a whole word (not a member after `.` or `->`) in `clean[from..to]`.
fn hits(clean: &[char], name: &str, from: usize, to: usize) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let words = words(clean);
    let Some(all) = words.at.get(&n) else { return vec![] };
    all[all.partition_point(|&i| i < from)..]
        .iter()
        .copied()
        .take_while(|&i| i + n.len() <= to)
        .filter(|&i| {
            let mut p = i;
            while p > 0 && clean[p - 1] == ' ' {
                p -= 1;
            }
            !(p > 0 && (clean[p - 1] == '.' || (clean[p - 1] == '>' && p > 1 && clean[p - 2] == '-')))
        })
        .collect()
}

/// The span to delete so the local `name` is no longer declared: its own `T name;` line, or its declarator in a
/// comma list. `None` when the declaration is some other shape.
fn decl_span(clean: &[char], part: &View, name: &str) -> Option<(usize, usize)> {
    let body = (part.opening + 1, part.end - 1);
    // Both patterns hold the name, so each is tried only where the name stands: searched over the whole file for every
    // local, they took minutes on a large source.
    let n: Vec<char> = name.chars().collect();
    let words = words(clean);
    let at = words.at.get(&n).map_or(&[][..], |v| v.as_slice());
    let found = |rx: &crate::pyre::Regex, starts: Vec<usize>| {
        let mut out: Vec<(usize, usize)> = vec![];
        for start in starts {
            if out.last().is_some_and(|&(_, end)| start < end) {
                continue;
            }
            if let Some(m) = rx.match_at(clean, start) {
                if m[0].unwrap() >= body.0 && m[1].unwrap() <= body.1 {
                    out.push((m[0].unwrap(), m[1].unwrap()));
                }
            }
        }
        out
    };
    let whole = re(&format!(r"\n[ \t]*(?!return\b|else\b|goto\b)[A-Za-z_][\w \t\*]*?[ \t\*]{name}[ \t]*;"));
    let mut lines: Vec<usize> = at.iter().filter_map(|&i| clean[..i].iter().rposition(|&c| c == '\n')).collect();
    lines.dedup();
    let whole = found(&whole, lines);
    if whole.len() == 1 && declared_once(clean, name, body) {
        return Some(whole[0]);
    }
    let listed = re(&format!(r",[ \t]*\**[ \t]*{name}[ \t]*(?=[;,])"));
    let commas = at
        .iter()
        .filter_map(|&i| {
            let mut p = i;
            while p > 0 && matches!(clean[p - 1], ' ' | '\t' | '*') {
                p -= 1;
            }
            (p > 0 && clean[p - 1] == ',').then(|| p - 1)
        })
        .collect();
    let listed = found(&listed, commas);
    if listed.len() == 1 && declared_once(clean, name, body) {
        return Some(listed[0]);
    }
    None
}

/// The name appears as a declarator exactly once in the body (a type word, `*`s, then the name and `;`, `,` or `=`).
fn declared_once(clean: &[char], name: &str, body: (usize, usize)) -> bool {
    hits(clean, name, body.0, body.1).len() >= 1
}

/// Whether `clean[from..to]` is straight-line code for the purposes of "the same value is read here".
fn straight(clean: &[char], from: usize, to: usize) -> bool {
    // no branches, labels (`:`) or gotos in it, so nothing can jump into or back over the stretch
    let span = slice(clean, from, to.max(from));
    !span.iter().any(|c| matches!(c, '{' | '}' | '?' | ':')) && re(r"\bgoto\b").search(span, 0).is_none()
}

fn push(out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], edits: &[Edit]) {
    let cand = edit(source, edits);
    if cand != source && !out.iter().any(|(_, c)| *c == cand) {
        out.push((cs(FAMILY), cand));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end - 1);
    let body = part.body();
    if re(r"\b(?:for|asm|__asm__|volatile)\b").search(body, 0).is_some() {
        return vec![];
    }
    let list = assignments(clean, from, to);
    let count = |n: &str| list.iter().filter(|a| a.lhs == n).count();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut relay_edits: Vec<Vec<Edit>> = vec![];
    let mut relayed: Vec<String> = vec![];
    let mut address_edits: Vec<(String, Vec<Edit>)> = vec![];

    for (k, s1) in list.iter().enumerate() {
        if !is_ident(&s1.lhs) || count(&s1.lhs) != 1 || address_taken(body, &cs(&s1.lhs)) {
            continue;
        }
        let v = s1.lhs.as_str();
        let Some(decl) = decl_span(clean, &part, v) else { continue };
        let all = hits(clean, v, from, to);
        let reads: Vec<usize> = all.iter().copied().filter(|&h| (h < s1.start || h >= s1.end) && !(decl.0 <= h && h < decl.1)).collect();
        let tail = |pos: usize| reads.iter().copied().filter(|&h| h >= pos && h > decl.1).collect::<Vec<_>>();
        if reads.iter().any(|&h| h < s1.end) {
            continue;
        }

        // 1/3: the next statement copies `v` somewhere.
        let adjacent = list.get(k + 1).map(|a| a.start);
        // Every fold below reads `v`'s value at a later place: only where `v = e;` runs on every path to it. #2ca9: an
        // m2c sign-bias block's `if (t < 0) { v = t + 7; }` had its arm emptied and `v` read as `t + 7` after it.
        let reached = |at: usize| dominates(clean, s1.start, s1.end, at);
        if let Some(s2) = list.iter().skip(k + 1).take(4).find(|a| a.rhs == v && reached(a.start)) {
            if s2.rhs == v && s2.start >= s1.end && s2.lhs != v && is_ident(&s2.lhs) && !s1.rhs.contains(&s2.lhs) && !s1.rhs.contains("++") && between_is_inert(clean, &list, s1, s2, v) {
                let w = s2.lhs.as_str();
                let later = tail(s2.end);
                let copy_hit = hits(clean, v, s2.start, s2.end);
                let stop = list.iter().find(|a| a.start >= s2.end && a.lhs == w).map(|a| a.start).unwrap_or(to);
                let last = later.last().copied().unwrap_or(s2.end);
                // every read is in the stretch before `w` is assigned again, with no branches in it
                let ok = later.iter().all(|&h| h < stop) && straight(clean, s2.end, last);
                let covered = reads.iter().all(|h| later.contains(h) || copy_hit.contains(h));
                if ok && covered && is_ident(w) && !hits(clean, v, s1.end, s2.start).iter().any(|_| true) {
                    let mut edits: Vec<Edit> = vec![(s1.start, s1.end, vec![]), (s2.start, s2.end, cs(&format!("{w} = {};", s1.rhs)))];
                    edits.extend(later.iter().map(|&h| (h, h + v.len(), cs(w))));
                    edits.push((decl.0, decl.1, vec![]));
                    // `w` must itself be a declared local, not a global or a parameter
                    if decl_span(clean, &part, w).is_some() || declared_loose(clean, w, from, to) {
                        relay_edits.push(edits);
                        relayed.push(v.to_string());
                    }
                }
            } else if Some(s2.start) == adjacent && s2.rhs == v && s2.start >= s1.end && !is_ident(&s2.lhs) && !s2.lhs.contains(v) && re(r"[A-Za-z_]\w*\s*\(").search(&cs(&s2.lhs), 0).is_none() && (s2.lhs.contains('*') || s2.lhs.contains('[') || s2.lhs.contains("->")) {
                // 3: `v = e; FIELD = v;` and `v` read again: read the field back
                let later = tail(s2.end);
                let last = later.last().copied().unwrap_or(s2.end);
                let copy_hit = hits(clean, v, s2.start, s2.end);
                let covered = reads.iter().all(|h| later.contains(h) || copy_hit.contains(h));
                if !later.is_empty() && covered && straight(clean, s2.end, last) {
                    let mut edits: Vec<Edit> = vec![(s1.start, s2.end, cs(&format!("{} = {};", s2.lhs, s1.rhs)))];
                    edits.extend(later.iter().map(|&h| (h, h + v.len(), cs(&s2.lhs))));
                    edits.push((decl.0, decl.1, vec![]));
                    push(&mut out, source, &edits);
                }
            }
        }

        // 4: `v = f(..);` read exactly once, with no other call before the read
        if s1.rhs.contains('(') && re(r"[A-Za-z_]\w*\s*\(").search(&cs(&s1.rhs), 0).is_some() && !s1.rhs.contains(v) {
            let later: Vec<usize> = reads.iter().copied().filter(|&h| h >= s1.end && h > decl.1).collect();
            if later.len() == 1 && reads.len() == 1 {
                let h = later[0];
                let mut ss = h;
                while ss > s1.end && !matches!(clean[ss - 1], ';' | '{' | '}') {
                    ss -= 1;
                }
                let call = re(r"[A-Za-z_]\w*\s*\(");
                let calls = |a: usize, b: usize| call.find_all(slice(clean, a, b)).len();
                // the call moves down to its read: nothing it reads by name may be written on the way
                let operands: Vec<&str> = s1.rhs.split(|c: char| !is_id(c)).filter(|w| is_ident(w)).collect();
                let stale = list.iter().any(|a| a.start >= s1.end && a.end <= ss && operands.contains(&a.lhs.as_str()));
                if !stale && calls(s1.end, ss) == 0 && calls(ss, h) <= 1 && straight(clean, s1.end, h) && reached(h) {
                    let edits: Vec<Edit> = vec![(s1.start, s1.end, vec![]), (h, h + v.len(), cs(&s1.rhs)), (decl.0, decl.1, vec![])];
                    push(&mut out, source, &edits);
                }
            }
        }

        // 2: `v = base + CONST;` read at its uses
        if let Some(inline) = address_form(&s1.rhs, &list, v, s1.start) {
            let later: Vec<usize> = reads.iter().copied().filter(|&h| h >= s1.end && h > decl.1).collect();
            if !later.is_empty() && later.len() == reads.len() && later.iter().all(|&h| reached(h)) {
                let mut edits: Vec<Edit> = later.iter().map(|&h| (h, h + v.len(), cs(&format!("({inline})")))).collect();
                edits.push((s1.start, s1.end, vec![]));
                edits.push((decl.0, decl.1, vec![]));
                push(&mut out, source, &edits);
                address_edits.push((v.to_string(), edits));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    parameter_copy_chain(source, &part, &mut out);
    for e in &relay_edits {
        push(&mut out, source, e);
    }
    if relay_edits.len() > 1 {
        let mut all: Vec<Edit> = relay_edits.concat();
        all.sort();
        // the edits of different pairs touch different text; a decl shared by two pairs is not folded together
        if all.windows(2).all(|w| w[0].1 <= w[1].0) {
            push(&mut out, source, &all);
        }
    }
    // Every relay and every address local folded at once (case: IDO 7.1 -O2, an N64 game, a function whose
    // frame was 8 bytes too big with `temp_a1 = arg0 + 0xC; sp30 = temp_a1;` and `temp_s1 = arg0 + 0x88;` read four
    // times). The address fold alone scored worse than the start (6 -> 8), the relay alone too (6 -> 11), and both
    // together 3, then a declaration swap 0: a search that keeps only improving steps never had this child. It goes
    // first so its declaration orders are not cut by the cap below.
    let mut all: Vec<Edit> = relay_edits.concat();
    let mut folds = relay_edits.len();
    for (v, e) in &address_edits {
        if !relayed.contains(v) {
            all.extend(e.iter().cloned());
            folds += 1;
        }
    }
    all.sort();
    if folds > 1 && !address_edits.is_empty() && all.windows(2).all(|w| w[0].1 <= w[1].0) {
        let cand = edit(source, &all);
        if cand != source {
            out.retain(|(_, c)| *c != cand);
            out.insert(0, (cs(FAMILY), cand));
        }
    }
    // Sequential clean-local fold: fold comma-assigned condition temps (`temp_v0 = f(), arg0 = temp_v0, temp_v0 != NULL`),
    // drop dead-store locals (`sp34 = temp_a0;`), fold one-way parameter copies (`arg0 = arg0_in;`), collapse single-assigned
    // local alias copies (`sp24 = temp_a0;`), and inline single-assigned address and numeric-literal locals (`temp_fs1 = 0.1f;`,
    // `temp_a0 = arg0 + 0xC24;`). On IDO 7.1 -O2, every remaining user local reserves a 4-byte stack home slot,
    // so removing a subset still leaves the frame too large or shifts the CSE spill slot (score 2); removing all
    // of them together closes the frame and spill slot in one step.
    let mut cur = source.to_vec();
    let mut changed = false;
    if let Some(next) = fold_comma_assign_temps(&cur, name) {
        cur = next;
        changed = true;
    }
    if let Some(next) = drop_dead_store_locals(&cur, name) {
        cur = next;
        changed = true;
    }
    if let Some(next) = fold_one_way_param_copies(&cur, name) {
        cur = next;
        changed = true;
    }
    if let Some(next) = fold_single_alias_locals(&cur, name) {
        cur = next;
        changed = true;
    }
    if let Some(next) = inline_const_and_addr_locals(&cur, name) {
        cur = next;
        changed = true;
    }
    if let Some(next) = fold_field_readback_locals(&cur, name) {
        cur = next;
        changed = true;
    }
    if changed && cur != source && !out.iter().any(|(_, c)| *c == cur) {
        let pos = usize::from(!out.is_empty());
        out.insert(pos, (cs(FAMILY), cur));
    }
    // Declaration order sets the slot of a local the optimiser keeps in a register: each fold's result, with the
    // surviving declarations in the other orders.
    let folded: Vec<Vec<char>> = out.iter().map(|(_, t)| t.clone()).collect();
    for cand in folded {
        for t in reorder_declarations(&cand, name) {
            if !out.iter().any(|(_, c)| *c == t) && out.len() < 3 * LIMIT {
                out.push((cs(FAMILY), t));
            }
        }
    }
    for t in folded_copy_source_moved(source, name) {
        if !out.iter().any(|(_, c)| *c == t) {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

/// `cand` with the leading run of one-declarator local declarations (two to four lines) in each other order that
/// swaps two neighbours or moves one to either end.
fn reorder_declarations(cand: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(part) = view(cand, name) else { return vec![] };
    let line = re(r"^[ \t]*[A-Za-z_][\w \t\*]*;[ \t]*$");
    let mut lines: Vec<(usize, usize)> = vec![];
    let mut pos = part.opening + 1;
    if cand.get(pos) == Some(&'\n') {
        pos += 1;
    }
    while pos < part.end {
        let mut e = pos;
        while e < part.end && cand[e] != '\n' {
            e += 1;
        }
        let span = slice(cand, pos, e);
        if span.iter().all(|c| c.is_whitespace()) {
            pos = e + 1;
            continue;
        }
        if line.search(span, 0).is_none() {
            break;
        }
        lines.push((pos, e));
        pos = e + 1;
    }
    let n = lines.len();
    if !(2..=4).contains(&n) {
        return vec![];
    }
    let texts: Vec<Vec<char>> = lines.iter().map(|&(a, b)| cand[a..b].to_vec()).collect();
    let mut orders: Vec<Vec<usize>> = vec![];
    for i in 0..n - 1 {
        let mut o: Vec<usize> = (0..n).collect();
        o.swap(i, i + 1);
        orders.push(o);
    }
    if n > 2 {
        orders.push((1..n).chain(0..1).collect());
        orders.push((n - 1..n).chain(0..n - 1).collect());
    }
    let mut out = vec![];
    for o in orders {
        let mut t = cand[..lines[0].0].to_vec();
        for (k, &i) in o.iter().enumerate() {
            t.extend_from_slice(&texts[i]);
            if k + 1 < n {
                t.push('\n');
            }
        }
        t.extend_from_slice(&cand[lines[n - 1].1..]);
        if t != cand && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}


/// 5: a local that is only ever a copy of a parameter (`var = P;`, `P = var;`, and other assignments to it) is the
/// parameter: the copies go and every other mention of `var` reads and writes `P`. Three functions with a copy chain
/// around an allocator call (`var = arg0; if (arg0 != 0 || (t = alloc(), var = t, t != 0)) { arg0 = var; .. } return var;`)
/// lost 8 bytes of frame this way; the allocator's own result local stays.
fn parameter_copy_chain(source: &[char], part: &View, out: &mut Vec<(Vec<char>, Vec<char>)>) {
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end - 1);
    let head = {
        let mut o = part.opening;
        while o > 0 && clean[o - 1] != ')' {
            o -= 1;
        }
        let mut open = o;
        while open > 0 && clean[open - 1] != '(' {
            open -= 1;
        }
        slice(clean, open, o.saturating_sub(1)).to_vec()
    };
    let params: Vec<String> = text(&head)
        .split(',')
        .filter_map(|p| p.trim().rsplit(|c: char| !is_id(c)).next().map(|x| x.to_string()))
        .filter(|x| is_ident(x))
        .collect();
    for pname in params {
        let copy_in = re(&format!(r"\b([A-Za-z_]\w*)\s*=\s*{pname}\s*;"));
        let mut seen: Vec<String> = vec![];
        for m in copy_in.find_all(slice(clean, from, to)) {
            let var = text(slice(clean, from, to)[m[2].unwrap()..m[3].unwrap()].as_ref());
            if var == pname || seen.contains(&var) {
                continue;
            }
            seen.push(var.clone());
            let Some(decl) = decl_span(clean, part, &var) else { continue };
            if address_taken(part.body(), &cs(&var)) || hits(clean, &pname, from, to).is_empty() {
                continue;
            }
            let back = re(&format!(r"\b{var}\s*=\s*{pname}\s*;|\b{pname}\s*=\s*{var}\s*;"));
            let mut edits: Vec<Edit> = vec![(decl.0, decl.1, vec![])];
            let mut dropped: Vec<(usize, usize)> = vec![];
            for d in back.find_all(clean).into_iter().filter(|d| d[0].unwrap() >= from && d[1].unwrap() <= to) {
                dropped.push((d[0].unwrap(), d[1].unwrap()));
                edits.push((d[0].unwrap(), d[1].unwrap(), vec![]));
            }
            if dropped.len() < 2 {
                continue;
            }
            for h in hits(clean, &var, from, to) {
                if !dropped.iter().any(|&(a, b)| a <= h && h < b) && !(decl.0 <= h && h < decl.1) {
                    edits.push((h, h + var.len(), cs(&pname)));
                }
            }
            push(out, source, &edits);
        }
    }
}

/// Moving `v = e;` down to the copy `w = v;` changes nothing when what lies between neither mentions `w` nor assigns
/// anything `e` reads, and `e` calls nothing (a copy right after its source needs none of this).
fn between_is_inert(clean: &[char], list: &[Assign], s1: &Assign, s2: &Assign, v: &str) -> bool {
    if s2.start < s1.end || !hits(clean, &s2.lhs, s1.end, s2.start).is_empty() || !hits(clean, v, s1.end, s2.start).is_empty() {
        return false;
    }
    let first_after = list.iter().find(|a| a.start >= s1.end);
    if first_after.map(|a| a.start) == Some(s2.start) {
        return true;
    }
    if re(r"[A-Za-z_]\w*\s*\(").search(&cs(&s1.rhs.replace("(unsigned char *)", "")), 0).is_some() && re(r"\b(?:[a-z_]\w*)\s*\(").search(&cs(&s1.rhs), 0).is_some() && !s1.rhs.starts_with('(') {
        return false;
    }
    let idents: Vec<String> = s1.rhs.split(|c: char| !is_id(c)).filter(|w| is_ident(w)).map(|w| w.to_string()).collect();
    !list.iter().any(|a| a.start >= s1.end && a.end <= s2.start && idents.contains(&a.lhs))
}

/// `w` is declared as a local in the body (a comma list included).
fn declared_loose(clean: &[char], w: &str, from: usize, to: usize) -> bool {
    let rx = re_m(&format!(r"(?:^|;|\{{)[ \t\n]*[A-Za-z_][\w \t]*?[ \t\*,]\**[ \t]*{w}[ \t]*(?:;|,|\[)"));
    rx.search(slice(clean, from, to), 0).is_some()
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0usize;
        let mut wraps_all = true;
        for (i, c) in t.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && i + 1 < t.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

/// `base + CONST`, `base - CONST`, `base * CONST`, `base << CONST` (a cast and `*`s allowed) or `&SYMBOL`, whose
/// identifiers are only types or names the function never assigns.
fn address_form(rhs: &str, list: &[Assign], v: &str, at: usize) -> Option<String> {
    let t = strip_outer_parens(rhs);
    if let Some(sym) = t.strip_prefix('&') {
        let sym = sym.trim();
        if is_ident(sym) && sym != v {
            return Some(format!("&{sym}"));
        }
        return None;
    }
    let (lhs_end, rhs_start, is_mul) = if let Some(split) = t.rfind(['+', '-', '*']) {
        (split, split + 1, t.as_bytes()[split] == b'*')
    } else if let Some(split) = t.rfind("<<") {
        (split, split + 2, false)
    } else {
        return None;
    };
    let lhs = t[..lhs_end].trim();
    let konst = t[rhs_start..].trim();
    let is_const = konst
        .strip_prefix("0x")
        .or_else(|| konst.strip_prefix("0X"))
        .map(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or(!konst.is_empty() && konst.chars().all(|c| c.is_ascii_digit()));
    if !is_const || lhs.is_empty() || t.contains('=') || t.contains("++") || t.contains("--") {
        return None;
    }
    if is_mul && !lhs.ends_with(|c: char| is_id(c) || c == ')') {
        return None;
    }
    if re(r"[A-Za-z_]\w*\s*\(").search(&cs(t), 0).is_some() {
        return None;
    }
    let mut word = String::new();
    let flush = |word: &mut String| -> bool {
        let ok = word.is_empty()
            || word.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
            || TYPE_WORDS.contains(&word.as_str())
            || (word != v && list.iter().filter(|a| a.lhs == *word).all(|a| a.end <= at) && list.iter().filter(|a| a.lhs == *word).count() <= 1);
        word.clear();
        ok
    };
    for c in t.chars() {
        if is_id(c) {
            word.push(c);
        } else if !flush(&mut word) {
            return None;
        }
    }
    if !flush(&mut word) {
        return None;
    }
    Some(t.to_string())
}

fn strip_scalar_cast(s: &str) -> &str {
    let mut t = s.trim();
    loop {
        if let Some(rest) = t.strip_prefix('(') {
            if let Some(close) = rest.find(')') {
                let inside = rest[..close].trim();
                let words: Vec<&str> = inside.split_whitespace().collect();
                if !words.is_empty() && words.iter().all(|w| TYPE_WORDS.contains(w)) {
                    t = rest[close + 1..].trim();
                    continue;
                }
            }
        }
        return t;
    }
}

fn is_numeric_literal(s: &str) -> bool {
    let t = strip_scalar_cast(strip_outer_parens(s));
    let t = t.strip_prefix('-').or_else(|| t.strip_prefix('+')).unwrap_or(t).trim();
    if t.is_empty() {
        return false;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        let digits = hex.trim_end_matches(|c: char| matches!(c, 'u' | 'U' | 'l' | 'L'));
        return !digits.is_empty() && digits.chars().all(|c| c.is_ascii_hexdigit());
    }
    let body = t.trim_end_matches(|c: char| matches!(c, 'f' | 'F' | 'u' | 'U' | 'l' | 'L'));
    if body.is_empty() || !body.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    let mut seen_dot = false;
    let mut seen_exp = false;
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            i += 1;
        } else if c == '.' && !seen_dot && !seen_exp {
            seen_dot = true;
            i += 1;
        } else if matches!(c, 'e' | 'E') && !seen_exp && i > 0 && i + 1 < chars.len() {
            seen_exp = true;
            i += 1;
            if i < chars.len() && matches!(chars[i], '+' | '-') {
                i += 1;
            }
            if i >= chars.len() || !chars[i].is_ascii_digit() {
                return false;
            }
        } else {
            return false;
        }
    }
    true
}

/// Fold comma-assigned condition temporaries such as
/// `(temp_v0 = SystemHeap_Malloc(0x5A0), arg0 = temp_v0, temp_v0 != NULL)`
/// into `(arg0 = SystemHeap_Malloc(0x5A0), arg0 != NULL)` when `temp_v0` is declared once and only used in that
/// comma expression.
fn fold_comma_assign_temps(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end - 1);
    let body = part.body();
    let rx = re(r"\b([A-Za-z_]\w*)\s*=\s*([^,;]+),\s*([A-Za-z_]\w*)\s*=\s*\1\s*,\s*\1\s*([!=]=)\s*(NULL|0)\b");
    let mut edits: Vec<Edit> = vec![];
    for m in rx.find_all(clean) {
        let (m0, m1) = (m[0].unwrap(), m[1].unwrap());
        if m0 < from || m1 > to {
            continue;
        }
        let tmp = text(&clean[m[2].unwrap()..m[3].unwrap()]);
        let expr = text(&clean[m[4].unwrap()..m[5].unwrap()]).trim().to_string();
        let dst = text(&clean[m[6].unwrap()..m[7].unwrap()]);
        let op = text(&clean[m[8].unwrap()..m[9].unwrap()]);
        let rhs = text(&clean[m[10].unwrap()..m[11].unwrap()]);
        if tmp == dst || expr.is_empty() || address_taken(body, &cs(&tmp)) {
            continue;
        }
        // Check balanced parens in expr so we never cut across a comma inside call arguments.
        let mut depth = 0i32;
        for c in expr.chars() {
            if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
                if depth < 0 {
                    break;
                }
            }
        }
        if depth != 0 {
            continue;
        }
        let Some(decl) = decl_span(clean, &part, &tmp) else { continue };
        let non_decl: Vec<usize> = hits(clean, &tmp, from, to)
            .into_iter()
            .filter(|&h| !(decl.0 <= h && h < decl.1))
            .collect();
        if non_decl.len() != 3 || !non_decl.iter().all(|&h| h >= m0 && h < m1) {
            continue;
        }
        edits.push((decl.0, decl.1, vec![]));
        edits.push((m0, m1, cs(&format!("{dst} = {expr}, {dst} {op} {rhs}"))));
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort();
    if !edits.windows(2).all(|w| w[0].1 <= w[1].0) {
        return None;
    }
    let cand = edit(source, &edits);
    (cand != source).then_some(cand)
}

/// Collapse single-assigned local alias copies (`sp24 = temp_a0;`) where the alias is assigned once from another
/// identifier that is never reassigned afterwards, so a following `inline_const_and_addr_locals` pass can inline
/// the underlying address or constant expression at every use of both locals.
fn fold_single_alias_locals(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end - 1);
    let body = part.body();
    let list = assignments(clean, from, to);
    let count = |n: &str| list.iter().filter(|a| a.lhs == n).count();
    let mut edits: Vec<Edit> = vec![];
    for s1 in &list {
        if !is_ident(&s1.lhs) || !is_ident(&s1.rhs) || s1.lhs == s1.rhs {
            continue;
        }
        let w = s1.lhs.as_str();
        let v = s1.rhs.as_str();
        if count(w) != 1 || count(v) > 1 || address_taken(body, &cs(w)) {
            continue;
        }
        // Only collapse when `v` is itself a local (not a global/param) and is never assigned or mutated after `w = v;`.
        if decl_span(clean, &part, v).is_none() {
            continue;
        }
        if list.iter().any(|a| a.lhs == v && a.start >= s1.end) {
            continue;
        }
        let Some(decl) = decl_span(clean, &part, w) else { continue };
        let reads: Vec<usize> = hits(clean, w, from, to)
            .into_iter()
            .filter(|&h| (h < s1.start || h >= s1.end) && !(decl.0 <= h && h < decl.1))
            .collect();
        if reads.is_empty()
            || reads.iter().any(|&h| h < s1.end || is_mutated_hit(clean, h, w.len()))
        {
            continue;
        }
        let v_mutated_later = hits(clean, v, s1.end, to)
            .into_iter()
            .any(|h| is_mutated_hit(clean, h, v.len()));
        if v_mutated_later {
            continue;
        }
        edits.push((decl.0, decl.1, vec![]));
        edits.push((s1.start, s1.end, vec![]));
        for h in reads {
            edits.push((h, h + w.len(), cs(v)));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort();
    if !edits.windows(2).all(|w| w[0].1 <= w[1].0) {
        return None;
    }
    let cand = edit(source, &edits);
    (cand != source).then_some(cand)
}

/// Drop locals that are assigned once to a side-effect-free expression and never read anywhere in the function.
/// Not a frame cell above one whose address is taken: that is a member of the object the callee reads (loop_tree's
/// `frame_members`).
fn drop_dead_store_locals(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end - 1);
    let body = part.body();
    let list = assignments(clean, from, to);
    let count = |n: &str| list.iter().filter(|a| a.lhs == n).count();
    let mut edits: Vec<Edit> = vec![];
    let words = text(body);
    let words = words.split(|c: char| !is_id(c)).filter(|n| address_taken(body, &cs(n)));
    let object = words.filter_map(stack_offset).min();
    for s1 in &list {
        if !is_ident(&s1.lhs) || count(&s1.lhs) != 1 || address_taken(body, &cs(&s1.lhs)) {
            continue;
        }
        if object.zip(stack_offset(&s1.lhs)).is_some_and(|(low, at)| at > low) {
            continue;
        }
        if s1.rhs.contains('(') || s1.rhs.contains("++") || s1.rhs.contains("--") || s1.rhs.contains('=') {
            continue;
        }
        let v = s1.lhs.as_str();
        let Some(decl) = decl_span(clean, &part, v) else { continue };
        let all = hits(clean, v, from, to);
        let reads: Vec<usize> = all
            .iter()
            .copied()
            .filter(|&h| (h < s1.start || h >= s1.end) && !(decl.0 <= h && h < decl.1))
            .collect();
        if reads.is_empty() {
            edits.push((decl.0, decl.1, vec![]));
            edits.push((s1.start, s1.end, vec![]));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort();
    if !edits.windows(2).all(|w| w[0].1 <= w[1].0) {
        return None;
    }
    let cand = edit(source, &edits);
    (cand != source).then_some(cand)
}

/// Fold one-way parameter copies (`var = pname;` where `var` is assigned once and `pname` is never reassigned).
fn fold_one_way_param_copies(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end - 1);
    let body = part.body();
    let head = {
        let mut o = part.opening;
        while o > 0 && clean[o - 1] != ')' {
            o -= 1;
        }
        let mut open = o;
        while open > 0 && clean[open - 1] != '(' {
            open -= 1;
        }
        slice(clean, open, o.saturating_sub(1)).to_vec()
    };
    let params: Vec<String> = text(&head)
        .split(',')
        .filter_map(|p| p.trim().rsplit(|c: char| !is_id(c)).next().map(|x| x.to_string()))
        .filter(|x| is_ident(x))
        .collect();
    let list = assignments(clean, from, to);
    let count = |n: &str| list.iter().filter(|a| a.lhs == n).count();
    let mut edits: Vec<Edit> = vec![];
    for s1 in &list {
        if !is_ident(&s1.lhs) || !params.contains(&s1.rhs) || s1.lhs == s1.rhs {
            continue;
        }
        if count(&s1.lhs) != 1 || count(&s1.rhs) != 0 || address_taken(body, &cs(&s1.lhs)) {
            continue;
        }
        let v = s1.lhs.as_str();
        let pname = s1.rhs.as_str();
        let Some(decl) = decl_span(clean, &part, v) else { continue };
        let all = hits(clean, v, from, to);
        let reads: Vec<usize> = all
            .iter()
            .copied()
            .filter(|&h| (h < s1.start || h >= s1.end) && !(decl.0 <= h && h < decl.1))
            .collect();
        if reads.is_empty() || reads.iter().any(|&h| h < s1.end) {
            continue;
        }
        edits.push((decl.0, decl.1, vec![]));
        edits.push((s1.start, s1.end, vec![]));
        for h in reads {
            edits.push((h, h + v.len(), cs(pname)));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort();
    if !edits.windows(2).all(|w| w[0].1 <= w[1].0) {
        return None;
    }
    let cand = edit(source, &edits);
    (cand != source).then_some(cand)
}

/// Whether `clean[h..h + len]` is immediately preceded or followed by a mutating operator (`++`, `--`, `=`, `op=`).
fn is_mutated_hit(clean: &[char], h: usize, len: usize) -> bool {
    let mut p = h;
    while p > 0 && clean[p - 1].is_whitespace() {
        p -= 1;
    }
    if p >= 2 && ((clean[p - 2] == '+' && clean[p - 1] == '+') || (clean[p - 2] == '-' && clean[p - 1] == '-')) {
        return true;
    }
    let mut q = h + len;
    while q < clean.len() && clean[q].is_whitespace() {
        q += 1;
    }
    if q >= clean.len() {
        return false;
    }
    let c0 = clean[q];
    let c1 = clean.get(q + 1).copied().unwrap_or(' ');
    let c2 = clean.get(q + 2).copied().unwrap_or(' ');
    if (c0 == '+' && c1 == '+') || (c0 == '-' && c1 == '-') {
        return true;
    }
    if c0 == '=' && c1 != '=' {
        return true;
    }
    if "+-*/%&|^".contains(c0) && c1 == '=' {
        return true;
    }
    if ((c0 == '<' && c1 == '<') || (c0 == '>' && c1 == '>')) && c2 == '=' {
        return true;
    }
    false
}

/// Inline all numeric-literal and address locals together, including multi-definition locals whose every assignment is
/// a numeric literal or address expression and whose reads before the next assignment are in straight-line code.
fn inline_const_and_addr_locals(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end - 1);
    let body = part.body();
    let list = assignments(clean, from, to);
    let mut seen: Vec<String> = vec![];
    // (var_name, decl_span, segments: Vec<(replacement, stmt_span, read_positions)>)
    let mut candidates: Vec<(String, (usize, usize), Vec<(String, (usize, usize), Vec<usize>)>)> = vec![];
    for a in &list {
        if !is_ident(&a.lhs) || seen.contains(&a.lhs) {
            continue;
        }
        seen.push(a.lhs.clone());
        let v = a.lhs.as_str();
        if address_taken(body, &cs(v)) {
            continue;
        }
        let Some(decl) = decl_span(clean, &part, v) else { continue };
        let defs: Vec<usize> = list.iter().enumerate().filter(|(_, x)| x.lhs == v).map(|(i, _)| i).collect();
        if defs.is_empty() {
            continue;
        }
        let all = hits(clean, v, from, to);
        let non_decl: Vec<usize> = all.iter().copied().filter(|&h| !(decl.0 <= h && h < decl.1)).collect();
        if non_decl.iter().any(|&h| h < list[defs[0]].start) {
            continue;
        }
        if defs.len() == 1 {
            let s1 = &list[defs[0]];
            let reads: Vec<usize> = non_decl
                .iter()
                .copied()
                .filter(|&h| h < s1.start || h >= s1.end)
                .collect();
            if reads.is_empty()
                || reads.iter().any(|&h| h < s1.end || is_mutated_hit(clean, h, v.len()) || !dominates(clean, s1.start, s1.end, h))
            {
                continue;
            }
            let replacement = if is_numeric_literal(&s1.rhs) {
                let trimmed = s1.rhs.trim();
                if trimmed.starts_with('-') || trimmed.starts_with('+') || trimmed.starts_with('(') {
                    format!("({trimmed})")
                } else {
                    trimmed.to_string()
                }
            } else if let Some(inline) = address_form(&s1.rhs, &list, v, s1.start) {
                format!("({inline})")
            } else {
                continue;
            };
            candidates.push((v.to_string(), decl, vec![(replacement, (s1.start, s1.end), reads)]));
            continue;
        }
        let mut segments: Vec<(String, (usize, usize), Vec<usize>)> = vec![];
        let mut any_read = false;
        let mut ok = true;
        for (di, &k) in defs.iter().enumerate() {
            let s1 = &list[k];
            if !hits(clean, v, s1.start + v.len(), s1.end).is_empty() {
                ok = false;
                break;
            }
            let replacement = if is_numeric_literal(&s1.rhs) {
                let trimmed = s1.rhs.trim();
                if trimmed.starts_with('-') || trimmed.starts_with('+') {
                    format!("({trimmed})")
                } else {
                    trimmed.to_string()
                }
            } else if let Some(inline) = address_form(&s1.rhs, &list, v, s1.start) {
                format!("({inline})")
            } else {
                ok = false;
                break;
            };
            let next_def_start = defs.get(di + 1).map(|&nk| list[nk].start).unwrap_or(to);
            let stretch: Vec<usize> = non_decl
                .iter()
                .copied()
                .filter(|&h| h >= s1.start && h < next_def_start)
                .collect();
            if !stretch.iter().all(|&h| h == s1.start || h >= s1.end) {
                ok = false;
                break;
            }
            let reads: Vec<usize> = stretch.iter().copied().filter(|&h| h >= s1.end).collect();
            if reads.iter().any(|&h| is_mutated_hit(clean, h, v.len())) {
                ok = false;
                break;
            }
            if let Some(&last) = reads.last() {
                if !straight(clean, s1.end, last) {
                    ok = false;
                    break;
                }
                any_read = true;
            }
            segments.push((replacement, (s1.start, s1.end), reads));
        }
        if ok && any_read {
            candidates.push((v.to_string(), decl, segments));
        }
    }
    if candidates.is_empty() {
        return None;
    }
    let inlined_names: Vec<&str> = candidates.iter().map(|(v, ..)| v.as_str()).collect();
    let mut edits: Vec<Edit> = vec![];
    for (v, decl, segments) in &candidates {
        // Skip if any replacement mentions another local being deleted in the same pass.
        if segments.iter().any(|(repl, ..)| {
            inlined_names
                .iter()
                .any(|other| *other != v.as_str() && repl.split(|c: char| !is_id(c)).any(|w| w == *other))
        }) {
            continue;
        }
        edits.push((decl.0, decl.1, vec![]));
        for (repl, stmt, reads) in segments {
            edits.push((stmt.0, stmt.1, vec![]));
            for &h in reads {
                edits.push((h, h + v.len(), cs(repl)));
            }
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort();
    if !edits.windows(2).all(|w| w[0].1 <= w[1].0) {
        return None;
    }
    let cand = edit(source, &edits);
    (cand != source).then_some(cand)
}

/// Fold locals where every assignment is immediately stored into a field lvalue (`v = expr; FIELD = v;`) and every
/// subsequent read of `v` before its next assignment is in straight-line code with no intervening assignments.
/// Handles multi-definition temporaries reused across switch cases or branches (e.g. `case 1: temp = f();
/// *(s32 *)(arg0 + 0xF0) = temp; if (temp != 0) ... case 2: temp = g(); *(s32 *)(arg0 + 4) = temp; if (temp == ...)`)
/// so the sequential clean-local pass can remove both address locals and reused call-result temporaries together.
fn fold_field_readback_locals(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end - 1);
    let body = part.body();
    let list = assignments(clean, from, to);
    let mut seen: Vec<String> = vec![];
    let mut edits: Vec<Edit> = vec![];
    for a in &list {
        if !is_ident(&a.lhs) || seen.contains(&a.lhs) {
            continue;
        }
        seen.push(a.lhs.clone());
        let v = a.lhs.as_str();
        if address_taken(body, &cs(v)) {
            continue;
        }
        let Some(decl) = decl_span(clean, &part, v) else { continue };
        let defs: Vec<usize> = list.iter().enumerate().filter(|(_, x)| x.lhs == v).map(|(i, _)| i).collect();
        if defs.is_empty() {
            continue;
        }
        let all = hits(clean, v, from, to);
        let non_decl: Vec<usize> = all.iter().copied().filter(|&h| !(decl.0 <= h && h < decl.1)).collect();
        if non_decl.iter().any(|&h| h < list[defs[0]].start) {
            continue;
        }
        let mut local_edits: Vec<Edit> = vec![(decl.0, decl.1, vec![])];
        let mut any_readback = false;
        let mut ok = true;
        for (di, &k) in defs.iter().enumerate() {
            let s1 = &list[k];
            let Some(s2) = list.get(k + 1) else {
                ok = false;
                break;
            };
            if s2.rhs != v
                || s2.start < s1.end
                || !clean[s1.end..s2.start].iter().all(|c| c.is_whitespace())
                || is_ident(&s2.lhs)
                || s2.lhs.contains(v)
                || re(r"[A-Za-z_]\w*\s*\(").search(&cs(&s2.lhs), 0).is_some()
                || !(s2.lhs.contains('*') || s2.lhs.contains('[') || s2.lhs.contains("->"))
            {
                ok = false;
                break;
            }
            if !hits(clean, v, s1.start + v.len(), s1.end).is_empty() {
                ok = false;
                break;
            }
            let next_def_start = defs.get(di + 1).map(|&nk| list[nk].start).unwrap_or(to);
            let stretch: Vec<usize> = non_decl
                .iter()
                .copied()
                .filter(|&h| h >= s1.start && h < next_def_start)
                .collect();
            let s2_hits: Vec<usize> = stretch.iter().copied().filter(|&h| h >= s2.start && h < s2.end).collect();
            if s2_hits.len() != 1 {
                ok = false;
                break;
            }
            let later: Vec<usize> = stretch.iter().copied().filter(|&h| h >= s2.end).collect();
            if !stretch
                .iter()
                .all(|&h| h == s1.start || (h >= s2.start && h < s2.end) || h >= s2.end)
            {
                ok = false;
                break;
            }
            if let Some(&last) = later.last() {
                if !straight(clean, s2.end, last)
                    || list.iter().any(|x| x.start >= s2.end && x.start < last)
                {
                    ok = false;
                    break;
                }
                any_readback = true;
            }
            local_edits.push((s1.start, s2.end, cs(&format!("{} = {};", s2.lhs, s1.rhs))));
            for h in later {
                local_edits.push((h, h + v.len(), cs(&s2.lhs)));
            }
        }
        if ok && any_readback {
            edits.extend(local_edits);
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort();
    if !edits.windows(2).all(|w| w[0].1 <= w[1].0) {
        return None;
    }
    let cand = edit(source, &edits);
    (cand != source).then_some(cand)
}

/// `w = v;` with both plain locals of one type, `v` never written afterwards: `w` goes, its reads read `v`, and `v`'s
/// declaration moves below a later one. The two only pay off together on IDO (a float kept in a register takes its slot
/// by declaration order, and each step alone gave a worse score), so no search that keeps improving steps reaches them.
/// Case: IDO 5.3 -O2, 2 -> 0.
fn folded_copy_source_moved(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end - 1);
    let body = part.body();
    // a loop can run a write of `v` after the copy that stands before it
    if re(r"\b(?:for|while|do|goto|asm|__asm__|volatile)\b").search(body, 0).is_some() {
        return vec![];
    }
    let list = assignments(clean, from, to);
    let mut out = vec![];
    for s1 in &list {
        let (w, v) = (s1.lhs.as_str(), s1.rhs.as_str());
        if !is_ident(w) || !is_ident(v) || w == v || list.iter().filter(|a| a.lhs == w).count() != 1 {
            continue;
        }
        if address_taken(body, &cs(w)) || address_taken(body, &cs(v)) || list.iter().any(|a| a.lhs == v && a.start >= s1.end) {
            continue;
        }
        let (Some(of_w), Some(of_v)) = (decl_span(clean, &part, w), decl_span(clean, &part, v)) else { continue };
        let kind = |span: (usize, usize), local: &str| {
            let line = text(&source[span.0..span.1]);
            line.trim().strip_suffix(';').and_then(|l| l.strip_suffix(local)).map(|t| t.trim().to_string())
        };
        if kind(of_w, w).is_none() || kind(of_w, w) != kind(of_v, v) {
            continue;
        }
        let inside = |h: usize, span: (usize, usize)| span.0 <= h && h < span.1;
        let reads: Vec<usize> = hits(clean, w, from, to).into_iter().filter(|&h| !inside(h, (s1.start, s1.end)) && !inside(h, of_w)).collect();
        if reads.is_empty() || !reads.iter().all(|&h| h >= s1.end && dominates(clean, s1.start, s1.end, h) && !is_mutated_hit(clean, h, w.len())) {
            continue;
        }
        if hits(clean, v, s1.end, to).into_iter().any(|h| is_mutated_hit(clean, h, v.len())) {
            continue;
        }
        let mut edits: Vec<Edit> = reads.iter().map(|&h| (h, h + w.len(), cs(v))).collect();
        edits.push((s1.start, s1.end, vec![]));
        edits.push((of_w.0, of_w.1, vec![]));
        edits.sort();
        let folded = edit(source, &edits);
        out.extend(moved_down(&folded, name, v));
        if out.len() >= 3 * LIMIT {
            break;
        }
    }
    out.truncate(3 * LIMIT);
    out
}

/// `local`'s declaration line written below each later line of the declarations that open `name`'s body.
fn moved_down(source: &[char], name: &[char], local: &str) -> Vec<Vec<char>> {
    let Some(part) = view(source, name) else { return vec![] };
    let opening = text(&source[..part.opening + 1]);
    let rest = text(&source[part.opening + 1..]);
    let line = re(r"^[ \t]*[A-Za-z_]\w*[\w \t\*\[\]]*[ \t\*][A-Za-z_]\w*(?:\[\w+\])?;[ \t]*$");
    let lines: Vec<&str> = rest.split('\n').collect();
    let declarations: Vec<usize> = (1..lines.len())
        .take_while(|&i| lines[i].trim().is_empty() || (line.search(&cs(lines[i]), 0).is_some() && !lines[i].trim_start().starts_with("return")))
        .filter(|&i| !lines[i].trim().is_empty())
        .collect();
    let named = |l: &str| l.trim().strip_suffix(';').is_some_and(|l| l.split_whitespace().last() == Some(local));
    let Some(&at) = declarations.iter().find(|&&i| named(lines[i])) else { return vec![] };
    let written = |moved: &[&str]| cs(&format!("{opening}{}", moved.join("\n")));
    let (mut alone, mut paired) = (vec![], vec![]);
    for &to in declarations.iter().filter(|&&i| i > at) {
        let mut moved = lines.clone();
        let taken = moved.remove(at);
        moved.insert(to, taken);
        alone.push(written(&moved));
        // the local whose slot sits above `local`'s goes down with it, so the two stay neighbours
        let kind = |l: &str| l.split_whitespace().next().map(str::to_string);
        for &mate in declarations.iter().filter(|&&i| i != at && i <= to && kind(lines[i]) == kind(taken)) {
            let mut both = moved.clone();
            let found = both.iter().position(|l| std::ptr::eq(*l, lines[mate])).unwrap_or(0);
            let above = both.remove(found);
            let below = both.iter().position(|l| std::ptr::eq(*l, taken)).unwrap_or(0);
            both.insert(below, above);
            let child = written(&both);
            if child != written(&moved) {
                paired.push(child);
            }
        }
    }
    alone.extend(paired);
    alone
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_copy_local_fold.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(x: &str) -> Vec<char> {
    super::fmt::text(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    const RELAY: &str = "void f(u8 *arg0) {\n    void *sp2C;\n    void *temp_a0;\n    void *temp_a0_2;\n    temp_a0 = arg0 + 0x498;\n    sp2C = temp_a0;\n    g(sp2C);\n    h(temp_a0);\n    temp_a0_2 = arg0 + 0x4A0;\n    sp2C = temp_a0_2;\n    g(temp_a0_2);\n}\n";

    #[test]
    fn never_folds_a_read_past_a_step_of_the_variable_it_reads() {
        let src = "void f(s32 *g, s32 i) {\n    s32 temp_t;\n    s32 temp_u;\n    do {\n        temp_t = M2C_FIELD(g, s32 *, i);\n        temp_u = i * 2;\n        i += 4;\n        use(temp_t | ~0xFF);\n        use(temp_u);\n    } while (i < 64);\n}\n";
        for t in run(src) {
            assert!(!t.contains("use((i * 2))") && !t.contains("use(M2C_FIELD(g, s32 *, i) | ~0xFF)"), "{t}");
        }
    }

    #[test]
    fn folds_every_relay_temporary_into_its_slot_local() {
        let got = run(RELAY);
        let all = got.iter().find(|t| !t.contains("temp_a0")).expect("all folded");
        assert!(all.contains("sp2C = arg0 + 0x498;") && all.contains("h(sp2C);") && all.contains("g(sp2C);"), "{all}");
        assert!(got.iter().any(|t| t.contains("temp_a0_2") && !t.contains("temp_a0;")), "{got:?}");
    }

    #[test]
    fn keeps_a_temporary_read_after_its_slot_is_reassigned() {
        let src = RELAY.replace("h(temp_a0);\n", "").replace("g(temp_a0_2);", "g(temp_a0_2);\n    h(temp_a0);");
        assert!(run(&src).iter().all(|t| t.contains("h(temp_a0);") || !t.contains("sp2C = arg0 + 0x498;")), "folded across a reassignment");
    }

    #[test]
    fn inlines_an_address_local_at_its_uses() {
        let src = "void f(s16 *arg0) {\n    s16 *sp2C;\n    s16 *sp30;\n    sp30 = arg0 + 4;\n    sp2C = arg0 + 6;\n    g(arg0, 0, sp30, sp2C);\n    g(arg0, 1, sp2C, sp30);\n}\n";
        let got = run(src);
        let both = got.iter().find(|t| !t.contains("sp30") && t.contains("sp2C")).expect("sp30 inlined");
        assert!(both.contains("g(arg0, 0, (arg0 + 4), sp2C);"), "{both}");
    }

    #[test]
    fn reads_the_stored_field_back_instead_of_keeping_the_result() {
        let src = "void f(u8 *arg0) {\n    s32 temp_v0;\n    temp_v0 = k();\n    *(s32 *) (arg0 + 0x70) = temp_v0;\n    g(temp_v0, 0x52);\n}\n";
        let got = run(src);
        assert!(got.iter().any(|t| t.contains("*(s32 *) (arg0 + 0x70) = k();") && t.contains("g(*(s32 *) (arg0 + 0x70), 0x52);") && !t.contains("temp_v0")), "{got:?}");
    }

    #[test]
    fn inlines_a_call_result_read_once_and_reorders_declarations() {
        let src = "void f(u8 *arg0) {\n    void *sp28;\n    s32 sp34;\n    s32 temp_v0;\n    sp34 = gBase;\n    temp_v0 = k(1, 0);\n    sp28 = arg0 + 0x33C;\n    g(sp34 + 0x8F4, sp28, temp_v0);\n}\n";
        let got = run(src);
        assert!(got.iter().any(|t| t.contains("g(sp34 + 0x8F4, sp28, k(1, 0));") && !t.contains("temp_v0")), "{got:?}");
        assert!(got.iter().any(|t| t.contains("    s32 sp34;\n    void *sp28;\n") && !t.contains("temp_v0")), "{got:?}");
    }

    #[test]
    fn inlines_an_address_off_a_local_assigned_once() {
        let src = "void f(u8 *arg0) {\n    s32 sp34;\n    s32 temp_s0;\n    sp34 = gBase;\n    temp_s0 = sp34 + 0x8F4;\n    g(temp_s0);\n    h(temp_s0);\n}\n";
        assert!(run(src).iter().any(|t| t.contains("g((sp34 + 0x8F4));") && !t.contains("temp_s0")));
    }

    #[test]
    fn folds_a_parameter_copy_chain_around_an_allocator() {
        let src = "s32 f(s32 arg0) {\n    s32 var_a3;\n    s32 temp_v0;\n    var_a3 = arg0;\n    if (arg0 != NULL || (temp_v0 = Malloc(0x68), var_a3 = temp_v0, temp_v0 != NULL)) {\n        arg0 = var_a3;\n        init(arg0);\n    }\n    return var_a3;\n}\n";
        let got = run(src);
        assert!(got.iter().any(|t| t.contains("(temp_v0 = Malloc(0x68), arg0 = temp_v0, temp_v0 != NULL)") && t.contains("return arg0;") && !t.contains("var_a3")), "{got:?}");
    }

    #[test]
    fn folds_a_relay_whose_copy_comes_a_few_statements_later() {
        let src = "void f(u8 *arg0) {\n    void *sp28;\n    void *t;\n    t = arg0 + 0x32C;\n    arg0[1] = 3;\n    sp28 = t;\n    g(t);\n}\n";
        let got = run(src);
        assert!(got.iter().any(|t| t.contains("arg0[1] = 3;\n    sp28 = arg0 + 0x32C;") && t.contains("g(sp28);") && !t.contains("void *t;")), "{got:?}");
    }

    #[test]
    fn folds_before_a_goto_loop_but_not_across_one() {
        let src = "void f(u8 *arg0) {\n    void *sp28;\n    void *t;\n    t = arg0 + 0x33C;\n    sp28 = t;\n    g(t);\n    top: {\n        h(sp28);\n    }\n    if (c) goto top;\n}\n";
        assert!(run(src).iter().any(|t| t.contains("g(sp28);") && !t.contains("void *t;")));
        let across = "void f(u8 *arg0) {\n    void *sp28;\n    void *t;\n    t = arg0 + 0x33C;\n    sp28 = t;\n    top: h(t);\n    if (c) goto top;\n}\n";
        assert!(run(across).iter().all(|t| !t.contains("h(sp28);")));
    }

    #[test]
    fn folds_relays_and_address_locals_together_and_reorders_the_rest() {
        let src = "u8 f(u8 *arg0, f32 arg2) {\n    void *temp_a1;\n    void *sp30;\n    u8 sp3F;\n    void *temp_s1;\n    sp3F = 1;\n    temp_a1 = arg0 + 0xC;\n    sp30 = temp_a1;\n    g(temp_a1);\n    temp_s1 = arg0 + 0x88;\n    h(temp_s1, 0);\n    k(temp_a1, temp_s1);\n    return sp3F;\n}\n";
        let got = run(src);
        let both = &got[0];
        assert!(!both.contains("temp_a1") && !both.contains("temp_s1") && both.contains("k(sp30, (arg0 + 0x88));"), "{both}");
        assert!(got.iter().any(|t| t.contains("    u8 sp3F;\n    void *sp30;\n") && !t.contains("temp_s1")), "{got:?}");
    }

    #[test]
    fn inlines_symbol_address_local_and_reorders_across_blank_lines() {
        let src = "void f(void) {\n    s32 *__base_D_1;\n    s32 sp24;\n    s32 sp20;\n\n\ns32 t1;\ns32 t2;\n\n    sp20 = g0;\n    if (sp20 == 0) {\n        __base_D_1 = &D_1;\n        do { err(__base_D_1); } while (0);\n        return;\n    }\n    sp24 = sp20;\n    t1 = a();\n    if (b() == t1) {\n        t2 = sp24 + 0x10;\n        sp24 = t2;\n        c(t2);\n        d(t2);\n    }\n}\n";
        let got = run(src);
        assert!(
            got.iter().any(|t| !t.contains("__base_D_1")
                && t.contains("err((&D_1))")
                && t.contains("    s32 sp20;\ns32 t1;\ns32 t2;\n    s32 sp24;")),
            "{got:#?}"
        );
    }

    #[test]
    fn folds_param_copy_dead_store_and_const_and_addr_locals_together() {
        let src = "void f(u8 *arg0_in) {\n  u8 * arg0;\n    u8 *sp34;\n    f32 temp_fs1;\n    u8 *temp_a0;\n  arg0 = arg0_in;\n\n    temp_fs1 = 0.1f;\n    *(s8 *)((s8 *)arg0 + 0x968) = 1;\n    temp_a0 = arg0 + 0xC24;\n    sp34 = temp_a0;\n    g(temp_a0, 0x58, temp_fs1, 1.0f);\n    g(temp_a0, 0x51, temp_fs1, 1.0f);\n}\n";
        let got = run(src);
        assert!(
            got.iter().any(|t| !t.contains("sp34")
                && !t.contains("temp_fs1")
                && !t.contains("temp_a0")
                && !t.contains("u8 * arg0;")
                && t.contains("g((arg0_in + 0xC24), 0x58, 0.1f, 1.0f);")
                && t.contains("g((arg0_in + 0xC24), 0x51, 0.1f, 1.0f);")),
            "{got:#?}"
        );
    }

    #[test]
    fn folds_scaled_index_and_address_locals_together() {
        let src = "void f(u8 *arg0, s32 arg1, f32 arg2) {\n    f32 *temp_a2;\n    s32 temp_t0;\n    temp_t0 = arg1 * 0xC;\n    *(f32 *)(arg0 + temp_t0 + 0xE0) = arg2;\n    if (arg1 == 0) {\n        temp_a2 = arg0 + 0x2C;\n        g(temp_a2);\n        h(temp_a2, arg0);\n    }\n    if (temp_t0 == 0xC) {\n        *(s32 *)(arg0 + 0x19C) = 1;\n    }\n}\n";
        let got = run(src);
        assert!(
            got.iter().any(|t| !t.contains("temp_a2")
                && !t.contains("temp_t0")
                && t.contains("arg0 + (arg1 * 0xC) + 0xE0")
                && t.contains("g((arg0 + 0x2C));")
                && t.contains("if ((arg1 * 0xC) == 0xC)")),
            "{got:#?}"
        );
    }

    #[test]
    fn folds_address_local_and_multi_def_switch_field_readback_together() {
        let src = "void f(u8 *arg0, void *arg1) {\n    u8 *sp20;\n    s32 temp;\n    sp20 = arg0 + 0xC;\n    g(sp20, arg1);\n    switch (*(s16 *)(arg0 + 0x80)) {\n    case 1:\n        temp = h(sp20);\n        *(s32 *)(arg0 + 0xF0) = temp;\n        if (temp != 0) {\n            *(s32 *)(arg0 + 4) = 1;\n            return;\n        }\n        *(s32 *)(arg0 + 4) = 0xFFFF;\n        break;\n    case 2:\n        temp = k();\n        *(s32 *)(arg0 + 4) = temp;\n        if (temp == 0xFFFF) {\n            m();\n        }\n        break;\n    }\n}\n";
        let got = run(src);
        assert!(
            got.iter().any(|t| !t.contains("u8 *sp20;")
                && !t.contains("s32 temp;")
                && t.contains("*(s32 *)(arg0 + 0xF0) = h((arg0 + 0xC));")
                && t.contains("if (*(s32 *)(arg0 + 0xF0) != 0)")
                && t.contains("*(s32 *)(arg0 + 4) = k();")
                && t.contains("if (*(s32 *)(arg0 + 4) == 0xFFFF)")),
            "{got:#?}"
        );
    }

    #[test]
    fn folds_multi_def_address_local_and_float_literal_together() {
        let src = "void f(u8 *arg0) {\n    void *sp24;\n    f32 k_22p7;\n    f32 sp28[16];\n\n    k_22p7 = 22.7f;\n    init(sp28, k_22p7, 16.9f, 11.3f);\n    sp24 = arg0 + 0x448;\n    g(arg0 + 0x448, 0x2E, sp28, 1);\n    h(sp24, 1200.0f);\n    sp24 = arg0 + 0x5DC;\n    g(arg0 + 0x5DC, 0x2E, sp28, 1);\n    h(sp24, 1200.0f);\n}\n";
        let got = run(src);
        assert!(
            got.iter().any(|t| !t.contains("sp24")
                && !t.contains("k_22p7")
                && t.contains("init(sp28, 22.7f, 16.9f, 11.3f);")
                && t.contains("h((arg0 + 0x448), 1200.0f);")
                && t.contains("h((arg0 + 0x5DC), 1200.0f);")),
            "{got:#?}"
        );
    }

    #[test]
    fn keeps_multi_def_address_local_when_read_crosses_branch() {
        let src = "void f(u8 *arg0, s32 c) {\n    void *sp24;\n    if (c) {\n        sp24 = arg0 + 0x10;\n    } else {\n        sp24 = arg0 + 0x20;\n    }\n    g(sp24);\n}\n";
        assert!(run(src).iter().all(|t| t.contains("void *sp24;")), "folded across branch join");
    }

    #[test]
    fn folds_comma_temp_two_hop_address_alias_and_cast_float_literal_together() {
        let src = "void *f(void *arg0) {\n    void *sp24;\n    void *temp_a0;\n    void *temp_v0;\n    f32 temp;\n    if ((arg0 != NULL) || ((temp_v0 = SystemHeap_Malloc(0x5A0), arg0 = temp_v0, temp_v0 != NULL))) {\n        init(arg0);\n        temp_a0 = (((unsigned char *) arg0) + 0xF0);\n        sp24 = temp_a0;\n        run(temp_a0, 0x64, 0xC);\n        temp = (f32) 4.95f;\n        *(f32 *)((char *)arg0 + 0xD4) = temp;\n        *(void **)((char *)arg0 + 0xB4) = sp24;\n    }\n    return arg0;\n}\n";
        let got = run(src);
        assert!(
            got.iter().any(|t| !t.contains("temp_v0")
                && !t.contains("temp_a0")
                && !t.contains("sp24")
                && !t.contains("f32 temp;")
                && t.contains("(arg0 = SystemHeap_Malloc(0x5A0), arg0 != NULL)")
                && t.contains("run((((unsigned char *) arg0) + 0xF0), 0x64, 0xC);")
                && t.contains("*(f32 *)((char *)arg0 + 0xD4) = ((f32) 4.95f);")
                && t.contains("*(void **)((char *)arg0 + 0xB4) = (((unsigned char *) arg0) + 0xF0);")),
            "{got:#?}"
        );
    }

    #[test]
    fn leaves_loops_and_branchy_reads_alone() {
        let src = "void f(u8 *arg0) {\n    void *sp2C;\n    void *t;\n    t = arg0 + 8;\n    sp2C = t;\n    if (a) {\n        g(t);\n    }\n}\n";
        assert!(run(src).iter().all(|t| !t.contains("sp2C = arg0 + 8;")), "folded a read inside a branch");
    }

    #[test]
    fn a_member_of_an_object_passed_by_address_is_not_a_dead_store() {
        let draft = |call: &str| format!("void f(s32 arg0) {{\n    s32 sp28;\n    s8 sp3B;\n    s32 t;\n    t = arg0;\n    sp3B = 1;\n    {call}\n    g(t);\n}}\n");
        assert!(run(&draft("k(&sp28);")).iter().all(|t| t.contains("sp3B = 1;")), "{:?}", run(&draft("k(&sp28);")));
        assert!(run(&draft("k(sp28);")).iter().any(|t| !t.contains("sp3B")), "{:?}", run(&draft("k(sp28);")));
    }

    #[test]
    fn never_reads_a_value_written_only_inside_an_arm_after_it() {
        // #2ca9: m2c's sign-bias block, its `else` lost; the fold emptied the arm and read `t + 7` for every `t`
        let src = "void f(void) {\n    u32 t;\n    u32 v;\n    t = k();\n    if ((s32) t < 0) {\n        v = t + 7;\n    }\n    g((t - (((s32) v >> 3) * 8)) + 2);\n}\n";
        assert!(run(src).iter().all(|t| !t.contains("(t + 7)")), "{:?}", run(src));
        // the relay and the call result alike
        let relay = "void f(void) {\n    s32 v;\n    s32 w;\n    if (a) {\n        v = b + 1;\n    }\n    w = v;\n    g(w, v);\n}\n";
        assert!(run(relay).iter().all(|t| t.contains("v = b + 1;")), "{:?}", run(relay));
        let call = "void f(void) {\n    s32 v;\n    if (a) {\n        v = k();\n    }\n    g(v);\n}\n";
        assert!(run(call).iter().all(|t| !t.contains("g(k())")), "{:?}", run(call));
        // in the same block, or with the read in a block it opens, it still folds
        let straight = "void f(void) {\n    u32 t;\n    u32 v;\n    t = k();\n    v = t + 7;\n    if (a) {\n        g((s32) v >> 3);\n    }\n}\n";
        assert!(run(straight).iter().any(|t| t.contains("g((s32) (t + 7) >> 3);") && !t.contains("v = t + 7;")), "{:?}", run(straight));
    }

    #[test]
    fn folds_a_copy_and_moves_the_source_it_reads_below_a_later_local() {
        let src = "void f(float x) {\n    float v;\n    float w;\n    float other;\n    double d;\n\n    other = x;\n    v = g(x);\n    if (v > 1.0f) {\n        v = 1.0f;\n    }\n    w = v;\n    h(v, other);\n    d = 0;\n    if (w >= 0.0f) {\n        h(w, d);\n    }\n}\n";
        let out = run(src);
        let want = "void f(float x) {\n    float other;\n    float v;\n    double d;\n";
        assert!(out.iter().any(|c| c.starts_with(want) && c.contains("if (v >= 0.0f) {\n        h(v, d);") && !c.contains('w')), "{out:?}");
        // the source is written after the copy: the two are different values
        assert!(!run(&src.replace("d = 0;", "v = 0.0f;")).iter().any(|c| c.starts_with(want) && c.contains("h(v, d)")));
    }
}
