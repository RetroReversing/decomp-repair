//! A value a statement uses without naming it, held in a local first: a stored constant, a byte loaded for a comparison, the first
//! operand of an `|`, the pointer a member is reached through. Either a local that is free there takes it, or a new one.
//!
//! Without a name such a value is a pseudo of one block, and local-alloc gives those r0 to r3 before global.c places
//! anything. In a local that another block also sets it is a global value, allocated after them and in conflict with all the local
//! ever held. Where only registers differ, that is often all the source did: two word locals for a run of stores (`k = 1;
//! D = k; v = 4 | o->m0; k = 0; o->m20 = k;`), a compared byte read into the other arm's variable.
//!
//! The value moves only to just before its own statement, and only when nothing there could change it: no call or assignment
//! stands before it, and it is evaluated on every way through the statement. A local takes it when its own value is no longer
//! wanted, and when what is read back is the same number: a type whose sign or size could differ is left out.
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::never_true_arm::owners;
use super::pattern_repairs::{close, close_paren, finditer, re, slice, Edit};
use super::scoped_locals::{read, Locals};
use super::{cs, escape, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "staged_value_local";
/// Children one pass offers; `moves` lists every one, for a search that has the time.
const LIMIT: usize = 48;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "staged_value_local",
    families: &["staged_value_local"],
    needs: &["source", "name", "header"],
    order: 181,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// A value of a statement: its span, its type when the declarations say it, whether it is a literal.
#[derive(Clone, Debug, PartialEq)]
struct Value {
    span: (usize, usize),
    kind: Option<String>,
    literal: Option<i128>,
    /// Only a local of that very type reads it back the same: it is a word whose sign decides something here.
    exact: bool,
}

/// The statement a value stands in, and the operator on each side of the value (`=` for the start of the right side).
struct Place {
    span: (usize, usize),
    /// The body of an `if` without braces: it can be rewritten, but nothing goes before it.
    bare: bool,
    /// Where the expression the values come from starts and ends.
    within: (usize, usize),
    store: bool,
}

fn skip(t: &[char], mut at: usize, end: usize) -> usize {
    while at < end && py_isspace(t[at]) {
        at += 1;
    }
    at
}

/// The operand that starts at `at`: casts and `*` before it, a name, literal or bracket, then `[..]`, `->x`, `.x`.
fn operand(clean: &[char], from: usize, end: usize) -> Option<(usize, bool)> {
    let mut at = skip(clean, from, end);
    let mut loads = false;
    let cast = re(&format!(r"\(\s*(?:(?:const|volatile|struct|union|unsigned|signed)\s+)*{IDENT}(?:\s+(?:char|short|int))?\s*\**\s*\)\s*(?=[*(&]|\w)"));
    loop {
        if at >= end {
            return None;
        }
        if clean[at] == '*' {
            loads = true;
            at = skip(clean, at + 1, end);
        } else if let Some(m) = cast.match_at(slice(clean, 0, end), at) {
            at = m[1].unwrap();
        } else {
            break;
        }
    }
    if clean[at] == '(' {
        let past = close_paren(clean, at)?;
        // a load in brackets of its own is that load
        loads |= operand(clean, at + 1, past - 1).is_some_and(|(e, inner)| inner && skip(clean, e, past - 1) == past - 1);
        at = past;
    } else if clean[at].is_alphanumeric() || clean[at] == '_' {
        while at < end && (clean[at].is_alphanumeric() || clean[at] == '_') {
            at += 1;
        }
    } else {
        return None;
    }
    loop {
        let next = skip(clean, at, end);
        if next < end && clean[next] == '[' {
            at = close(clean, next, '[', ']')?;
            loads = true;
        } else if next + 1 < end && (clean[next] == '.' || clean[next..next + 2] == ['-', '>']) {
            loads |= clean[next] == '-';
            at = skip(clean, next + if clean[next] == '.' { 1 } else { 2 }, end);
            while at < end && (clean[at].is_alphanumeric() || clean[at] == '_') {
                at += 1;
            }
        } else if next < end && clean[next] == '(' {
            return None;
        } else {
            return Some((at, loads));
        }
    }
}

/// The type a loaded value has: what a cast before the last `*` says, the element of a pointer or array local, or the one type the
/// file and header declare for the member.
fn type_of(l: &Locals, text: &[char], at: usize, declarations: &[char]) -> Option<String> {
    let mut squeezed: Text = text.iter().copied().filter(|c| !py_isspace(*c)).collect();
    while squeezed.first() == Some(&'(') && close_paren(&squeezed, 0) == Some(squeezed.len()) {
        squeezed = squeezed[1..squeezed.len() - 1].to_vec();
    }
    if let Some(m) = re(&format!(r"\*\((?:volatile)?({IDENT})(\**)\*\)")).match_at(&squeezed, 0) {
        let stars: String = squeezed[m[4].unwrap()..m[5].unwrap()].iter().collect();
        return Some(format!("{}{stars}", squeezed[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>()));
    }
    if let Some(m) = re(&format!(r"\(({IDENT})\)(?=[\w(*&])")).match_at(&squeezed, 0) {
        return Some(squeezed[m[2].unwrap()..m[3].unwrap()].iter().collect());
    }
    let member = re(&format!(r"(?:->|\.)({IDENT})\Z")).search(&squeezed, 0);
    let name: Text = match &member {
        Some(m) => squeezed[m[2].unwrap()..m[3].unwrap()].to_vec(),
        None => {
            let m = re(&format!(r"(?:\*({IDENT})|({IDENT})\[[^\[\]]*\])\Z")).match_at(&squeezed, 0)?;
            let (s, e) = m[2].zip(m[3]).or(m[4].zip(m[5]))?;
            let var = l.known(&squeezed[s..e], at).map(|k| &l.vars[k]);
            if let Some(v) = var {
                return (v.stars > 0).then(|| format!("{}{}", v.base, "*".repeat(v.stars - 1)));
            }
            return None;
        }
    };
    let word: String = escape(&name).iter().collect();
    let mut found: Vec<String> = re(&format!(r"(?<=[;{{])\s*((?:(?:const|volatile|struct|union|unsigned|signed)\s+)*{IDENT})\s*(\**)\s*{word}\s*;"))
        .find_all(declarations)
        .iter()
        .map(|m| {
            let base: String = declarations[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>().split_whitespace().filter(|w| *w != "const" && *w != "volatile").collect::<Vec<_>>().join(" ");
            format!("{base}{}", declarations[m[4].unwrap()..m[5].unwrap()].iter().collect::<String>())
        })
        .collect();
    found.sort();
    found.dedup();
    (found.len() == 1).then(|| found.remove(0))
}

fn narrow(kind: &str) -> bool {
    matches!(kind, "u8" | "s8" | "u16" | "s16" | "unsigned char" | "signed char" | "short" | "unsigned short" | "char")
}

/// The statements a value can be staged before: assignments and `if`s that stand in a block of their own.
fn places(l: &Locals) -> Vec<Place> {
    let clean = &l.part.clean;
    let mut out = vec![];
    for step in &l.steps {
        let (from, to) = step.span;
        let stands = |at: usize| (0..at).rev().find(|&k| !py_isspace(clean[k])).is_some_and(|k| matches!(clean[k], ';' | '{' | '}'));
        let head = (0..from).rev().find(|&k| !py_isspace(clean[k])).unwrap_or(0);
        if clean[head] == '(' {
            // the condition of an `if`: `if` stands just before the bracket
            let word = (0..head).rev().find(|&k| !py_isspace(clean[k])).unwrap_or(0);
            if word >= 2 && clean[word - 1..=word] == ['i', 'f'] && !(clean[word - 2].is_alphanumeric() || clean[word - 2] == '_') && stands(word - 1) {
                out.push(Place { span: (word - 1, to), within: (from, to), store: false, bare: false });
            }
            continue;
        }
        let bare = clean[head] == ')';
        if to <= from || clean[to - 1] != ';' || !(stands(from) || bare) || re(r"(?:return|goto|break|continue|do|else)\b").match_at(clean, from).is_some() {
            continue;
        }
        if l.vars.iter().any(|v| !v.param && v.statement.0 == from) {
            continue;
        }
        // the first `=` outside brackets
        let (mut depth, mut sign) = (0i32, None);
        for k in from..to {
            depth += matches!(clean[k], '(' | '[') as i32 - matches!(clean[k], ')' | ']') as i32;
            if depth == 0 && clean[k] == '=' && clean[k + 1] != '=' {
                sign = Some(k);
                break;
            }
        }
        let Some(sign) = sign else { continue };
        if "+-*/%&|^<>!".contains(clean[sign - 1]) {
            continue;
        }
        out.push(Place { span: (from, to), within: (sign + 1, to - 1), store: true, bare });
    }
    out
}

/// The values of the first operand positions of `clean[within]`, those evaluated whatever the rest says.
fn values(l: &Locals, p: &Place, declarations: &[char]) -> Vec<Value> {
    let clean = &l.part.clean;
    let (from, to) = p.within;
    let stop = re(r"&&|\|\||\?|\b(?!M2C_FIELD\b)\w+\s*\(|\+\+|--").search(slice(clean, 0, to), from).map_or(to, |m| m[0].unwrap() + 1);
    let sure = if stop == to { to } else { stop };
    let mut out = vec![];
    let mut at = from;
    while at < sure {
        let start = skip(clean, at, sure);
        let before = (0..start).rev().find(|&k| !py_isspace(clean[k])).unwrap_or(0);
        let opens = matches!(clean[before], '=' | '(' | '|' | '&' | '^' | '<' | '>' | '+' | '-' | ',') || start == from;
        if !opens || start >= sure {
            at = start.max(at) + 1;
            continue;
        }
        let Some((end, loads)) = operand(clean, start, to) else {
            at = start + 1;
            continue;
        };
        if end <= sure && end > start {
            let text = &clean[start..end];
            let literal = re(&format!(r"-?{NUMBER}\Z")).match_at(text, 0).and_then(|_| integer(text));
            let after = skip(clean, end, to);
            // a `+` or an index may scale a pointer; `a & b` under a comparison is fine
            let added = clean[before] == '+' || clean[before] == '-' || matches!(clean.get(after), Some('+' | '-'));
            let kind = if loads { type_of(l, text, start, declarations) } else { None };
            let whole = start == skip(clean, from, to) && after >= to;
            let compared = !p.store || matches!(clean[before], '<' | '>') || matches!(clean.get(after), Some('<' | '>'));
            let sound = kind.as_deref().is_some_and(narrow) || whole && p.store || !added && !compared;
            let word = kind.as_deref().is_some_and(|k| matches!(k, "s32" | "u32" | "int"));
            // a pointer another member is read through, or passed on: any word holds it, cast back
            let pointer = !added && kind.as_deref().is_some_and(|k| k.ends_with('*'));
            if literal.is_some() || loads && (sound || word || pointer) {
                out.push(Value { span: (start, end), kind, literal, exact: !sound && !pointer && literal.is_none() });
            }
        }
        at = start + 1;
    }
    // the pointer inside a longer chain, `o->s` of `o->s->m`
    for m in super::pattern_repairs::finditer(&re(&format!(r"(?<![\w.>])({IDENT}(?:(?:->|\.){IDENT})*->{IDENT})(?=->{IDENT})")), clean, from, sure) {
        let span = (m[2].unwrap(), m[3].unwrap());
        if let Some(kind) = type_of(l, &clean[span.0..span.1], span.0, declarations).filter(|k| k.ends_with('*')) {
            out.push(Value { span, kind: Some(kind), literal: None, exact: false });
        }
    }
    out
}

/// `x = (T *) (*x + base);` in two statements, `x = (T *) (u32) *x; x = (T *) ((u32) x + base);`: a value read into the local it is
/// then added in, for the function and the `static` helpers it calls. The sum is a number, so the first operand must be one.
fn split_sums(source: &[char], owner: &[char], out: &mut Vec<(usize, Text)>) {
    let Some(l) = read(source, owner) else { return };
    let clean = &l.part.clean;
    for p in places(&l).iter().filter(|p| p.store) {
        let (from, to) = (skip(clean, p.within.0, p.within.1), p.within.1);
        let Some(m) = re(&format!(r"({IDENT})\s*=(?!=)")).match_at(clean, p.span.0) else { continue };
        let me = &clean[m[2].unwrap()..m[3].unwrap()];
        let Some(v) = l.known(me, p.span.0).map(|k| &l.vars[k]) else { continue };
        if v.pinned || v.bytes() != Some(4) {
            continue;
        }
        // the brackets around the sum, behind the cast to the local's type
        let cast = re(r"\(\s*[\w\s]+\**\s*\)\s*(?=\()").match_at(slice(clean, 0, to), from).map_or(from, |m| m[1].unwrap());
        let (mut a, mut z) = (cast, to);
        if clean[a] == '(' && close_paren(clean, a).is_some_and(|e| skip(clean, e, to) == to) {
            z = close_paren(clean, a).unwrap() - 1;
            a = skip(clean, a + 1, z);
        } else if cast != from {
            continue;
        }
        let Some((one, loads)) = operand(clean, a, z) else { continue };
        let sign = skip(clean, one, z);
        if sign + 1 >= z || !matches!(clean[sign], '+' | '-' | '|' | '&' | '^') || matches!(clean[sign + 1], '+' | '-' | '|' | '&' | '=') {
            continue;
        }
        let Some((two, _)) = operand(clean, sign + 1, z) else { continue };
        let first: Text = clean[a..one].to_vec();
        let second = &clean[skip(clean, sign + 1, z)..two];
        let number = type_of(&l, &first, p.span.0, clean).is_some_and(|t| !t.contains('*') && (narrow(&t) || matches!(t.as_str(), "u32" | "s32" | "int")));
        let named = re(&format!(r"\b{}\b", escape(me).iter().collect::<String>())).search(second, 0).is_some();
        if skip(clean, two, z) != z || !loads || !number || named {
            continue;
        }
        // a pointer second operand would scale the sum
        let word = l.known(second, p.span.0).is_some_and(|k| l.vars[k].stars == 0) || integer(second).is_some();
        if !word {
            continue;
        }
        let (me, a, b): (String, String, String) = (me.iter().collect(), first.iter().collect(), second.iter().collect());
        let (cast, back) = if v.stars > 0 { (format!("({}) ", v.spelled()), format!("(u32) {me}")) } else { (String::new(), me.clone()) };
        let through = if v.stars > 0 { "(u32) " } else { "" };
        let text = format!("{me} = {cast}{through}{a}; {me} = {cast}({back} {} {b});", clean[sign]);
        // the whole statement of an `if` is a block then
        let head = (0..p.span.0).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
        out.push((0, edit(source, &[(p.span.0, p.span.1, cs(&if head == ')' { format!("{{ {text} }}") } else { text }))])));
    }
}

/// `x = G;` with the address in `x` first, `x = (u32) &G; x = *(volatile u32 *) x;`: address and value then share one register. The
/// volatile read keeps cse from writing the global's own address back into the load; a plain one is offered too.
fn address_first(source: &[char], l: &Locals, out: &mut Vec<(usize, Text)>) {
    let clean = &l.part.clean;
    let whole = re(&format!(r"({IDENT})\s*=\s*(\(\s*[\w\s]+\**\s*\)\s*)?({IDENT})\s*;"));
    for s in &l.steps {
        let Some(m) = whole.match_at(clean, s.span.0) else { continue };
        let part = |k: usize| m[k].zip(m[k + 1]).map(|(a, b)| clean[a..b].iter().collect::<String>()).unwrap_or_default();
        let (me, cast, global) = (part(2), part(4), part(6));
        let Some(v) = l.known(&cs(&me), s.span.0).map(|k| &l.vars[k]) else { continue };
        if v.pinned || v.bytes() != Some(4) || l.known(&cs(&global), s.span.0).is_some() || m[1].unwrap() != s.span.1 {
            continue;
        }
        let head = (0..s.span.0).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
        for volatile in ["volatile ", ""] {
            let text = format!("{me} = ({}) &{global}; {me} = {cast}*({volatile}__typeof__({global}) *) {me};", v.spelled());
            out.push((3, edit(source, &[(s.span.0, s.span.1, cs(&if matches!(head, ';' | '{' | '}') { text } else { format!("{{ {text} }}") }))])));
        }
    }
}

/// `x = (u8) (4 | o->m | 8); ...; o->m = x;` with its last constant added where the value is stored: `w = 4 | o->m; ...; h = 8; w |= h;
/// o->m = w;`. Written in one expression the two constants are folded into one, so a target that has both needs a statement between.
fn late_constant(source: &[char], l: &Locals, out: &mut Vec<(usize, Text)>) {
    let clean = &l.part.clean;
    let whole = re(&format!(r"({IDENT})\s*=\s*(?:\(\s*\w+\s*\)\s*)?(\(?)"));
    for s in &l.steps {
        let Some(m) = whole.match_at(clean, s.span.0) else { continue };
        let Some(k) = l.known(&clean[m[2].unwrap()..m[3].unwrap()], s.span.0) else { continue };
        let v = &l.vars[k];
        let to = if clean[s.span.1 - 1] == ';' { s.span.1 - 1 } else { continue };
        let (mut a, mut z) = (m[1].unwrap(), to);
        if m[4] != m[5] {
            let Some(e) = close_paren(clean, a - 1) else { continue };
            if skip(clean, e, to) == to {
                z = e - 1;
            } else {
                a -= 1;
            }
        }
        let Some(tail) = re(&format!(r"\s*([|&^])\s*({NUMBER})\s*\Z")).search(slice(clean, 0, z), a) else { continue };
        let (sign, number) = (clean[tail[2].unwrap()], &clean[tail[4].unwrap()..tail[5].unwrap()]);
        let first: String = l.part.source[a..tail[0].unwrap()].iter().collect();
        // another operator of the same kind in front, or the split says nothing new; and nothing looser
        if v.pinned || v.stars > 0 || !first.contains(sign) || first.contains("&&") || first.contains("||") || first.contains('?') || clean[tail[2].unwrap() - 1] == sign {
            continue;
        }
        let uses: Vec<(usize, usize)> = l.of(k).filter(|u| u.0 > s.span.1).collect();
        let writes = l.steps.iter().filter(|o| o.writes.contains(&k)).count();
        let [at] = uses[..] else { continue };
        let Some(end) = l.step_at(at.0).map(|n| &l.steps[n]) else { continue };
        let store = (0..at.0).rev().find(|&k| !py_isspace(clean[k])).unwrap_or(0);
        if writes != 1 || clean[store] != '=' || skip(clean, at.1, end.span.1) != end.span.1 - 1 || !matches!((0..end.span.0).rev().find(|&k| !py_isspace(clean[k])).map(|k| clean[k]), Some(';' | '{' | '}')) {
            continue;
        }
        let name = |n: usize| (n..).map(|k| format!("held_{k}")).find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none()).unwrap();
        let w = name(1);
        let h = name(w[5..].parse::<usize>().unwrap() + 1);
        let cut = if v.bytes() == Some(4) { String::new() } else { format!("({}) ", v.spelled()) };
        let number: String = number.iter().collect();
        for held in [true, false] {
            let step = if held { format!("{h} = {number}; {w} {sign}= {h}; ") } else { format!("{w} {sign}= {number}; ") };
            let declare = if held { format!("\n    s32 {w};\n    s32 {h};") } else { format!("\n    s32 {w};") };
            out.push((1, edit(source, &[
                (l.part.opening + 1, l.part.opening + 1, cs(&declare)),
                (s.span.0, s.span.1, cs(&format!("{w} = {first};"))),
                (end.span.0, end.span.0, cs(&step)),
                (at.0, at.1, cs(&format!("{cut}{w}"))),
            ])));
        }
    }
}

/// `g(a, x + 1)` as `g(a, v = x + 1)`: an argument set in a word that is free there, on its way into the call. The word then holds
/// one more value, which keeps it out of local-alloc for the values the block gives it.
fn set_arguments(source: &[char], l: &Locals, declarations: &[char], out: &mut Vec<(usize, Text)>) {
    let clean = &l.part.clean;
    for m in super::pattern_repairs::finditer(&re(&format!(r"\b(?!(?:if|while|for|switch|return|sizeof)\b){IDENT}\s*\(")), clean, l.part.opening, l.part.end) {
        let open = m[1].unwrap() - 1;
        let (Some(end), Some(step)) = (close_paren(clean, open), l.step_at(open)) else { continue };
        let s = &l.steps[step];
        // a narrow parameter cuts its argument: done before the word is set, the call has nothing left to cut
        let callee: String = clean[m[0].unwrap()..open].iter().collect();
        let narrow_at: Vec<Option<String>> = re(&format!(r"\b{}\s*\(([^()]*)\)\s*[;{{]", callee.trim()))
            .search(declarations, 0)
            .map(|d| declarations[d[2].unwrap()..d[3].unwrap()].iter().collect::<String>())
            .map(|d| d.split(',').map(|p| p.split_whitespace().next().filter(|w| narrow(w) && !p.contains('*')).map(str::to_string)).collect())
            .unwrap_or_default();
        let (mut from, mut depth, mut count) = (open + 1, 0i32, 0);
        for k in open + 1..end {
            depth += matches!(clean[k], '(' | '[') as i32 - matches!(clean[k], ')' | ']') as i32;
            if !(k == end - 1 || clean[k] == ',' && depth == 0) {
                continue;
            }
            let (a, z) = (skip(clean, from, k), k);
            from = k + 1;
            count += 1;
            let text = &clean[a..z];
            // an address the program names or writes as a number, in a free pointer or word
            let address = re(&format!(r"(\([\w\s]+\*+\s*\)\s*)*(?:&\s*({IDENT})|(?<=\))\s*{NUMBER})\s*\Z")).match_at(slice(clean, 0, z), a).filter(|m| m[4].is_none() || l.known(&clean[m[4].unwrap()..m[5].unwrap()], a).is_none());
            if address.is_some() {
                let given: String = l.part.source[a..z].iter().collect::<String>().trim().to_string();
                for (k, v) in l.vars.iter().enumerate() {
                    if !v.pinned && v.bytes() == Some(4) && l.known(&v.name, open) == Some(k) && !s.reads.contains(&k) && !s.writes.contains(&k) && !s.live_out.contains(&k) {
                        out.push((3, edit(source, &[(a, z, cs(&format!("(void *) ({} = ({}) {given})", v.name.iter().collect::<String>(), v.spelled())))])));
                    }
                }
                continue;
            }
            // something computed, and a number: arithmetic on what is loaded or cast
            if text.is_empty() || re(r"[-+*|&^]|<<|>>").search(text, 1.min(text.len())).is_none() || re(r"(?<![=!<>])=(?!=)|\+\+|--|\*\s*\)|\{").search(text, 0).is_some() {
                continue;
            }
            for (k, v) in l.vars.iter().enumerate() {
                let free = !v.pinned && v.stars == 0 && v.bytes() == Some(4) && l.known(&v.name, open) == Some(k) && !s.reads.contains(&k) && !s.writes.contains(&k) && !s.live_out.contains(&k);
                if free {
                    let me: String = v.name.iter().collect();
                    out.push((2, edit(source, &[(a, a, cs(&format!("{me} = ")))])));
                    if let Some(Some(cut)) = narrow_at.get(count - 1) {
                        out.push((2, edit(source, &[(a, a, cs(&format!("{me} = ({cut}) ("))), (z, z, cs(")"))])));
                    }
                }
            }
        }
    }
}

/// Every way to hold one value, the locals that are there before a new one.
pub fn moves(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some(l) = read(source, name) else { return vec![] };
    let clean = &l.part.clean;
    let declarations: Text = [super::csource::blank(header), clean.clone()].concat();
    let text = |span: (usize, usize)| -> String { l.part.source[span.0..span.1].iter().collect() };
    let fresh = (1..).map(|k| format!("held_{k}")).find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none()).unwrap();
    let mut out: Vec<(usize, Text)> = vec![];
    for p in places(&l).into_iter().filter(|p| !p.bare) {
        let Some(step) = l.step_at(p.within.0) else { continue };
        let s = &l.steps[step];
        // the locals whose value is not wanted here or after
        let free: Vec<usize> = (0..l.vars.len())
            .filter(|&k| {
                let v = &l.vars[k];
                !v.pinned && v.bytes().is_some() && l.known(&v.name, p.span.0) == Some(k) && !s.reads.contains(&k) && !s.writes.contains(&k) && !s.live_out.contains(&k)
            })
            .collect();
        for value in values(&l, &p, &declarations) {
            let e = text(value.span);
            let small = value.kind.as_deref().is_some_and(narrow);
            for &k in &free {
                let v = &l.vars[k];
                if value.exact && Some(v.spelled()) != value.kind {
                    continue;
                }
                let me: String = v.name.iter().collect();
                let leads = value.kind.as_deref().filter(|k| k.ends_with('*'));
                let (cast, back) = match (v.stars > 0, v.bytes()) {
                    (_, Some(4)) if leads.is_some_and(|k| k.replace(' ', "") != v.spelled().replace(' ', "")) => (format!("({}) ", v.spelled()), format!("(({}) {me})", leads.unwrap())),
                    (true, _) if leads.is_some() => (String::new(), me.clone()),
                    (true, _) => (format!("({}) ", v.spelled()), format!("((u32) {me})")),
                    (false, Some(4)) => (String::new(), me.clone()),
                    (false, Some(size)) => {
                        let top = 1i128 << (8 * size - !v.unsigned() as usize);
                        let holds = value.literal.is_some_and(|n| (0..top).contains(&n)) || value.kind.as_deref().is_some_and(|t| t == v.base || size == 2 && matches!(t, "u8"));
                        if !holds {
                            continue;
                        }
                        (String::new(), me.clone())
                    }
                    _ => continue,
                };
                let rank = if value.literal.is_some() { 2 } else { 0 } + (v.stars > 0) as usize * 3;
                let edits: Vec<Edit> = vec![(p.span.0, p.span.0, cs(&format!("{me} = {cast}{e}; "))), (value.span.0, value.span.1, cs(&back))];
                out.push((rank, edit(source, &edits)));
            }
            let kind = match (&value.kind, value.literal) {
                (Some(t), _) => t.clone(),
                (None, Some(_)) => "s32".to_string(),
                _ => continue,
            };
            let mut kinds = vec![kind.clone()];
            if small || value.literal.is_some_and(|n| (0..256).contains(&n)) {
                kinds.push(if small { "s32".into() } else { "u8".into() });
            }
            for t in kinds {
                let edits: Vec<Edit> = vec![
                    (l.part.opening + 1, l.part.opening + 1, cs(&format!("\n    {t} {fresh};"))),
                    (p.span.0, p.span.0, cs(&format!("{fresh} = {e}; "))),
                    (value.span.0, value.span.1, cs(&fresh)),
                ];
                out.push((4, edit(source, &edits)));
            }
        }
        // the pointer a store goes through, `o->s->m = V;`: `v = (u32) o->s; ((S *) v)->m = V;`, V's own reads of it too
        let target = slice(clean, 0, p.within.0 - p.store as usize);
        let reach = re(&format!(r"({IDENT}(?:(?:->|\.){IDENT})*->{IDENT})->{IDENT}\s*\Z"));
        if let Some(m) = Some(p.span.0).filter(|_| p.store).and_then(|at| reach.match_at(target, at)) {
            let base = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
            let calls = re(r"\w\s*\(").search(slice(clean, 0, p.within.1), p.within.0).is_some();
            if let Some(kind) = type_of(&l, &base, p.span.0, &declarations).filter(|k| k.ends_with('*') && !calls) {
                let word: String = escape(&base).iter().collect();
                let all: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){word}(?=\s*->)")).find_all(&clean[p.span.0..p.span.1]).iter().map(|m| (p.span.0 + m[0].unwrap(), p.span.0 + m[1].unwrap())).collect();
                let mut homes: Vec<(usize, String, String, bool)> = free
                    .iter()
                    .filter_map(|&k| {
                        let (v, me) = (&l.vars[k], l.vars[k].name.iter().collect::<String>());
                        match (v.stars, v.bytes()) {
                            (0, Some(4)) => Some((1, format!("{me} = ({}) ", v.spelled()), format!("(({kind}) {me})"), false)),
                            (s, _) if s > 0 && v.spelled().replace(' ', "") == kind.replace(' ', "") => Some((1, format!("{me} = "), me, false)),
                            _ => None,
                        }
                    })
                    .collect();
                homes.push((4, format!("{fresh} = "), fresh.clone(), true));
                for (rank, set, back, new) in homes {
                    for n in if all.len() > 1 { vec![1, all.len()] } else { vec![1] } {
                        let mut edits: Vec<Edit> = vec![(p.span.0, p.span.0, cs(&format!("{set}{}; ", text((m[2].unwrap(), m[3].unwrap())))))];
                        edits.extend(all.iter().take(n).map(|&(a, z)| (a, z, cs(&back))));
                        if new {
                            edits.push((l.part.opening + 1, l.part.opening + 1, cs(&format!("\n    {kind} {fresh};"))));
                        }
                        out.push((rank, edit(source, &edits)));
                    }
                }
            }
        }
        // `M = A op B;` built up in a word: `v = A; v op= B; M = v;`, either operand first
        if p.store && s.writes.is_empty() {
            let (from, to) = (skip(clean, p.within.0, p.within.1), p.within.1);
            let Some((one, _)) = operand(clean, from, to) else { continue };
            let sign = skip(clean, one, to);
            if sign + 1 >= to || !matches!(clean[sign], '|' | '&' | '^') || clean[sign + 1] == clean[sign] {
                continue;
            }
            let Some((two, _)) = operand(clean, sign + 1, to) else { continue };
            if skip(clean, two, to) != to {
                continue;
            }
            let (a, b, target) = (text((from, one)), text((skip(clean, sign + 1, to), two)), text((p.span.0, p.within.0)));
            let mut names: Vec<(usize, String, bool)> = free.iter().filter(|&&k| l.vars[k].stars == 0 && l.vars[k].bytes() == Some(4)).map(|&k| (1, l.vars[k].name.iter().collect(), false)).collect();
            names.push((3, fresh.clone(), true));
            for (rank, v, new) in names {
                for (first, second) in [(&a, &b), (&b, &a)] {
                    let mut edits: Vec<Edit> = vec![(p.span.0, p.span.1, cs(&format!("{v} = {first}; {v} {}= {second}; {target} {v};", clean[sign])))];
                    if new {
                        edits.push((l.part.opening + 1, l.part.opening + 1, cs(&format!("\n    s32 {v};"))));
                    }
                    out.push((rank, edit(source, &edits)));
                }
            }
        }
    }
    set_arguments(source, &l, &declarations, &mut out);
    late_constant(source, &l, &mut out);
    address_first(source, &l, &mut out);
    for owner in owners(source, name) {
        split_sums(source, &owner, &mut out);
    }
    out.sort_by_key(|o| o.0);
    let mut seen = std::collections::HashSet::new();
    out.into_iter().map(|o| o.1).filter(|t| seen.insert(t.clone())).collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    moves(source, name, header).into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let header = || a.get(2).map(|h| text(h)).unwrap_or_default();
    match name {
        "staged_value_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &header()), |(f, t)| tuple(&[s(f), s(t)]))),
        "staged_value_local.moves" => Some(list(&moves(&text(a[0]), &text(a[1]), &header()), |t| s(t))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        moves(&cs(source), &cs("f"), &[]).into_iter().map(|t| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_compared_byte_goes_into_the_local_that_is_free_there() {
        let out = all("void f(u8 *p, s32 n) {\n    s32 top;\n    if (p[0]) {\n        top = p[1];\n        g(top);\n    } else {\n        if (n <= (s32) p[2] && p[3]) h(n);\n    }\n}\n");
        assert!(out.iter().any(|t| t.contains("top = (s32) p[2]; if (n <= top && p[3]) h(n);") || t.contains("top = p[2]; if (n <= (s32) top && p[3]) h(n);")), "{out:#?}");
        assert!(!out.iter().any(|t| t.contains("= p[3]; if")), "the second half may never be read");
    }

    #[test]
    fn a_local_still_wanted_is_left_alone() {
        let out = all("void f(u8 *p) {\n    s32 a;\n    a = p[1];\n    p[2] = 1;\n    g(a);\n}\n");
        assert!(!out.iter().any(|t| t.contains("a = 1;")) && out.iter().any(|t| t.contains("s32 held_1;") && t.contains("held_1 = 1; p[2] = held_1;")), "{out:#?}");
    }

    #[test]
    fn an_or_is_built_up_in_a_free_word() {
        let out = all("typedef struct { u8 pad; u8 m; } T;\nvoid f(T *o) {\n    u32 v;\n    v = g();\n    h(v);\n    o->m = 0x20 | o->m;\n}\n");
        assert!(out.iter().any(|t| t.contains("v = 0x20; v |= o->m; o->m = v;")) && out.iter().any(|t| t.contains("v = o->m; v |= 0x20; o->m = v;")), "{out:#?}");
    }

    #[test]
    fn a_sum_read_through_its_own_local_comes_in_two_steps_in_helpers_too() {
        let out = all("static inline u16 *lift(u16 *e, u32 b) {\n    if (e) e = (u16 *)(*e + b);\n    return e;\n}\nvoid f(T *o, u32 b, u16 *n) {\n    u32 w;\n    w = *n + b;\n    h(lift(o->e, w));\n}\n");
        assert!(out.iter().any(|t| t.contains("if (e) { e = (u16 *) (u32) *e; e = (u16 *) ((u32) e + b); }")) && out.iter().any(|t| t.contains("w = *n; w = (w + b);")), "{out:#?}");
        let own = all("void f(u16 *e, u32 b) {\n    b = *e + b;\n    g(b);\n}\n");
        assert!(!own.iter().any(|t| t.contains("b = *e; b = ")), "the second operand is the local itself");
    }

    #[test]
    fn an_argument_is_set_in_a_free_word_inside_the_call() {
        let cut = all("void g(T *o, u16 y);\nvoid f(T *o, u32 n) {\n    u32 v;\n    g(o, o->y + (s8) n);\n    v = o->z;\n    h(v, n);\n}\n");
        assert!(cut.iter().any(|t| t.contains("g(o, v = (u16) (o->y + (s8) n));")), "{cut:#?}");
        let out = all("void f(T *o, u32 n) {\n    u32 v;\n    g(o, o->y + (s8) n);\n    v = o->z;\n    h(v, n);\n}\n");
        assert!(out.iter().any(|t| t.contains("g(o, v = o->y + (s8) n);")) && !out.iter().any(|t| t.contains("n = o->y")), "{out:#?}");
    }

    #[test]
    fn the_pointer_a_store_goes_through_is_held_in_a_free_word() {
        let out = all("typedef struct S { u8 m; u8 n; } S;\ntypedef struct { S *s; } T;\nvoid f(T *o) {\n    u32 v;\n    v = g();\n    h(v);\n    o->s->m = 0x20 | o->s->n;\n}\n");
        assert!(out.iter().any(|t| t.contains("v = (u32) o->s; ((S*) v)->m = 0x20 | ((S*) v)->n;")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("S* held_1;") && t.contains("held_1 = o->s; held_1->m = 0x20 | o->s->n;")), "{out:#?}");
    }

    #[test]
    fn a_chains_last_constant_is_added_at_the_store() {
        let out = all("typedef struct { u8 m; s32 n; } T;\nvoid f(T *o) {\n    u8 x;\n    x = (u8) (4 | o->m | 8);\n    o->n = 0;\n    o->m = x;\n}\n");
        assert!(out.iter().any(|t| t.contains("held_1 = 4 | o->m;\n    o->n = 0;\n    held_2 = 8; held_1 |= held_2; o->m = (u8) held_1;")), "{out:#?}");
    }

    #[test]
    fn a_pointer_in_a_chain_is_held_in_any_word() {
        let out = all("typedef struct { void *s; } R;\nvoid f(void *o) {\n    u32 v;\n    if (8 & M2C_FIELD((((R *) o)->s), u8 *, 0xC)) {\n        v = g();\n        h(v);\n    }\n}\n");
        assert!(out.iter().any(|t| t.contains("v = (u32) (((R *) o)->s); if (8 & M2C_FIELD(((void*) v), u8 *, 0xC))")), "{out:#?}");
        let out = all("typedef struct S { u8 m; } S;\ntypedef struct { S *s; } T;\nvoid f(T *o) {\n    u32 v;\n    if (8 & o->s->m) {\n        v = g();\n        h(v);\n    }\n}\n");
        assert!(out.iter().any(|t| t.contains("v = (u32) o->s; if (8 & ((S*) v)->m)")), "{out:#?}");
    }

    #[test]
    fn an_address_argument_is_set_in_a_free_pointer() {
        let out = all("void f(T *o) {\n    u32 *v;\n    T *q = g((u16 **)0x3000, &bank);\n    v = o->z;\n    h(v, q, &o);\n}\n");
        assert!(out.iter().any(|t| t.contains("g((u16 **)0x3000, (void *) (v = (u32 *) &bank));")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("g((void *) (v = (u32 *) (u16 **)0x3000), &bank);")), "{out:#?}");
        assert!(!out.iter().any(|t| t.contains(") &o)")), "{out:#?}");
    }

    #[test]
    fn a_load_behind_a_cast_has_the_casts_type() {
        let out = all("void f(u16 *e, u32 b) {\n    if (e) e = (u16 *)((u32)*e + b);\n    g(e);\n}\n");
        assert!(out.iter().any(|t| t.contains("if (e) { e = (u16 *) (u32) (u32)*e; e = (u16 *) ((u32) e + b); }")), "{out:#?}");
    }

    #[test]
    fn a_globals_address_comes_first_in_the_word_that_gets_its_value() {
        let out = all("extern u32 G;\nvoid f(T *o) {\n    u32 v;\n    T *p;\n    if (o) v = G;\n    p = (T *) H;\n    p = o;\n    g(v, p);\n}\n");
        assert!(out.iter().any(|t| t.contains("if (o) { v = (u32) &G; v = *(volatile __typeof__(G) *) v; }")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("p = (T *) &H; p = (T *) *(__typeof__(H) *) p;")), "{out:#?}");
        assert!(!out.iter().any(|t| t.contains("&o;")), "{out:#?}");
    }

    #[test]
    fn a_word_whose_sign_is_unknown_is_not_compared_through_another_type() {
        let out = all("typedef struct { u32 m; } T;\nvoid f(T *o, u32 n) {\n    s32 v;\n    v = g();\n    h(v);\n    if (n < o->m) h(1);\n}\n");
        assert!(!out.iter().any(|t| t.contains("v = o->m;")), "{out:#?}");
    }
}
