//! Rust-only repair: a look-alike's C carried over to the arms of the open function it covers.
//!
//! The app appends look-alikes to `callees` (the matched C of the callees), each a line `//| look-alike NAME` and its
//! whole file with `//| ` before every line (a comment, so the families that read the callees' C never see it): functions
//! of the same game whose code is a run of this one's, or a near twin with a closer source. m2c's draft of an open function never says what its look-alike's C already does, and
//! its spelling (which local holds the handle, which helper is inlined) is what the last hundreds of points hang on.
//!
//! - The whole body: the look-alike's file goes above the function, itself as a `static inline`, and an arm (or the
//!   function's own body) becomes a call of it. A 94-instruction GBA function (old_agbcc -mthumb-interwork -O2) whose one
//!   arm was the whole of a matched 64-instruction one: 2980 -> 420, and then `thumb_two_bits_set_around_store` 0.
//! - Its arms: where both functions test the same condition, the arm is the look-alike's, with its file's types, helpers
//!   and declarations. A menu's cursor function from its sibling: 2620 -> 2190.
//!
//! Its types, statics and macros take new names where the open file already has those (`joined`: symbols both declare). An
//! arm brings the locals it uses along.
use super::csource::blank;
use super::inline_sites_shared_by_goto::{blanks, past, rename, statement, word_at};
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "lookalike_arms",
    families: &["lookalike_arm_inlined", "lookalike_arms_ported"],
    needs: &["source", "name", "header", "callees"],
    order: 40,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const INLINED: &str = "lookalike_arm_inlined";
const PORTED: &str = "lookalike_arms_ported";
const PREFIX: &str = "like_";
const MAX_DONORS: usize = 3;
/// Arms offered a call of one look-alike, the likeliest first.
const MAX_ARMS: usize = 3;
/// How alike an arm and a look-alike's whole body must be.
const SAME_BODY: f64 = 0.2;

fn text(slice: &[char]) -> String {
    slice.iter().collect()
}

fn squeezed(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

fn says(t: &str, word: &str) -> bool {
    re(&format!(r"(?<!\w){word}(?!\w)")).search(&cs(t), 0).is_some()
}

/// The look-alikes' (name, file) in the callees' text.
fn donors(callees: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for line in callees.lines() {
        if let Some(name) = line.strip_prefix("//| look-alike ") {
            out.push((name.trim().to_string(), String::new()));
        } else if let (Some(code), Some(last)) = (line.strip_prefix("//|"), out.last_mut()) {
            last.1.push_str(code.strip_prefix(' ').unwrap_or(code));
            last.1.push('\n');
        }
    }
    out.truncate(MAX_DONORS);
    out
}

/// Every `if (TEST) ARM` of a body: the test squeezed, and the arm's span (without its braces).
fn arms(clean: &[char], from: usize, to: usize) -> Vec<(String, usize, usize)> {
    let mut out = vec![];
    for m in finditer(&re(r"(?<!\w)(?:if\s*\(|else\s*\{)"), clean, from, to) {
        let last = m[1].unwrap() - 1;
        let (test, at) = if clean[last] == '{' {
            (String::new(), last)
        } else {
            let Some(close) = past(clean, last) else { continue };
            (squeezed(&clean[last..close]), blanks(clean, close))
        };
        if clean.get(at) != Some(&'{') {
            continue;
        }
        if let Some(end) = past(clean, at).filter(|e| *e <= to) {
            out.push((test, at + 1, end - 1));
        }
    }
    out
}

/// The top-level pieces of a file's text: each declaration or definition with its span.
fn pieces(clean: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut at = blanks(clean, 0);
    while at < clean.len() {
        if clean[at] == '#' {
            let mut end = at;
            while end < clean.len() && !(clean[end] == '\n' && clean[end - 1] != '\\') {
                end += 1;
            }
            out.push((at, end));
            at = blanks(clean, end);
            continue;
        }
        let mut i = at;
        let mut body = false;
        let end = loop {
            match clean.get(i) {
                None => break clean.len(),
                Some('(' | '[') => match past(clean, i) {
                    Some(e) => {
                        i = e;
                        body = clean.get(blanks(clean, e)) == Some(&'{');
                    }
                    None => break clean.len(),
                },
                Some('{') => match past(clean, i) {
                    Some(e) if body => break e,
                    Some(e) => i = e,
                    None => break clean.len(),
                },
                Some(';') => break i + 1,
                _ => i += 1,
            }
        };
        out.push((at, end));
        at = blanks(clean, end);
    }
    out
}

/// The names a piece gives the file: a typedef's, a struct tag, a static function, a macro. `None`: an extern or prototype.
enum Gives {
    Own(Vec<String>),
    Symbol(String),
}

fn gives(piece: &[char]) -> Gives {
    let first = |pattern: &str| re(pattern).search(piece, 0).map(|m| text(&piece[m[2].unwrap()..m[3].unwrap()]));
    if piece.first() == Some(&'#') {
        return Gives::Own(first(r"\A#\s*define\s+(\w+)").into_iter().collect());
    }
    let mut own = vec![];
    if let Some(tag) = first(r"\A(?:typedef\s+)?(?:const\s+)?(?:struct|union|enum)\s+(\w+)\s*\{") {
        own.push(tag);
    }
    if word_at(piece, 0, "typedef") {
        own.extend(first(r"\(\s*\*\s*(\w+)\s*\)\s*\([^;{}]*\)\s*;\s*\Z").or_else(|| first(r"(\w+)\s*(?:\[[^\]]*\]\s*|\([^;{}]*\)\s*)*;\s*\Z")));
        own.dedup();
        return Gives::Own(own);
    }
    if piece.last() == Some(&'}') {
        return Gives::Own(first(r"(\w+)\s*\([^;{}]*\)\s*\{").into_iter().collect());
    }
    if !own.is_empty() {
        return Gives::Own(own);
    }
    match first(r"\(\s*\*\s*(\w+)\s*(?:\[[^\]]*\]\s*)*\)\s*\(").or_else(|| first(r"(\w+)\s*(?:\[[^\]]*\]\s*|\([^;{}]*\)\s*)*;\s*\Z")) {
        Some(name) => Gives::Symbol(name),
        None => Gives::Own(vec![]),
    }
}

/// A look-alike's file made to stand above the function: `declarations`, and its own function's parts.
struct Donor {
    declarations: String,
    returns: String,
    parameters: Vec<String>,
    signature: String,
    body: String,
    /// Symbols the look-alike declares, with the declaration.
    symbols: Vec<(String, String)>,
}

fn read(name: &str, file: &str, mine: &str) -> Option<Donor> {
    let source = cs(file);
    let clean = blank(&source);
    let parts = pieces(&clean);
    let of = |p: &(usize, usize)| &clean[p.0..p.1];
    let own = parts.iter().position(|p| clean[p.1 - 1] == '}' && matches!(gives(of(p)), Gives::Own(n) if n.first().is_some_and(|n| n == name)))?;
    let mine_clean = blank(&cs(mine));
    let mine_pieces: Vec<String> = pieces(&mine_clean).iter().map(|p| squeezed(&mine_clean[p.0..p.1])).collect();
    let (mut declarations, mut symbols, mut names) = (String::new(), vec![], vec![]);
    for (k, part) in parts.iter().enumerate() {
        let piece = of(part);
        // (the m2c macros and plain typedefs both files have, word for word)
        if k == own || (piece[0] != '#' && mine_pieces.contains(&squeezed(piece)) && matches!(gives(piece), Gives::Own(_))) {
            continue;
        }
        let written = text(&source[part.0..part.1]);
        match gives(piece) {
            Gives::Symbol(symbol) => symbols.push((symbol, written)),
            Gives::Own(given) => {
                names.extend(given.into_iter().filter(|n| says(mine, n)));
                declarations.push_str(&written);
                declarations.push('\n');
            }
        }
    }
    let (from, to) = parts[own];
    let open = (from..to).find(|&i| clean[i] == '(')?;
    let close = past(&clean, open)?;
    let brace = blanks(&clean, close);
    let mut start = open;
    while start > from && (clean[start - 1].is_alphanumeric() || clean[start - 1] == '_') {
        start -= 1;
    }
    let inside = text(&clean[open + 1..close - 1]);
    let parameters = if matches!(inside.trim(), "" | "void") { vec![] } else { inside.split(',').map(|p| p.trim().to_string()).collect() };
    names.sort();
    names.dedup();
    let new = |t: &str| {
        let mut t = t.to_string();
        for n in &names {
            // (macros' and members' names too: a tag may stand behind `struct`)
            t = rename(&t, n, &format!("{PREFIX}{n}"));
        }
        t
    };
    let returns = text(&clean[from..start]).replace("static ", "").replace("inline ", "").replace("extern ", "");
    Some(Donor {
        declarations: new(&declarations),
        returns: new(returns.trim()),
        parameters: parameters.iter().map(|p| new(p)).collect(),
        signature: new(&text(&source[open..close])),
        body: new(&text(&source[brace + 1..to - 1])),
        symbols: symbols.into_iter().map(|(n, d)| (n, new(&d))).collect(),
    })
}

/// What a use of `symbol` reads as when the file keeps its own declaration and the look-alike's is `theirs`.
fn cast(symbol: &str, theirs: &str) -> Option<String> {
    let t = cs(theirs);
    let m = re(&format!(r"\A\s*(?:extern\s+)?([^;(){{}}=]*?)\s*\b{symbol}\s*(\[[^\]]*\])?\s*;\s*\Z")).search(&t, 0)?;
    let kind = text(&t[m[2]?..m[3]?]);
    Some(if m.get(4).copied().flatten().is_some() { format!("(({kind} *){symbol})") } else { format!("(*({kind} *)&{symbol})") })
}

/// The file with the look-alike's part (`above`) over the function; `left`: what stays of the function's own code. A symbol both files declare, differently, takes the
/// look-alike's declaration where that needs none of its types and stays indexed the same way (`volatile` is the usual
/// difference, and it is worth more than the arm); otherwise the file's own stays and the look-alike's uses are cast.
fn joined(before: &str, rest: &str, left: &str, donor: &Donor, above: &str, taken: &str, header: &str) -> String {
    let clean = blank(&cs(before));
    let mut kept: Vec<(usize, usize, String)> = vec![];
    let (mut declared, mut above, mut late) = (String::new(), above.to_string(), String::new());
    for (symbol, declaration) in &donor.symbols {
        if !says(taken, symbol) || says(header, symbol) {
            continue;
        }
        let typed = says(declaration, &format!(r"{PREFIX}\w+")) || pieces(&blank(&cs(&donor.declarations))).iter().any(|p| {
            let own = blank(&cs(&donor.declarations));
            matches!(gives(&own[p.0..p.1]), Gives::Own(n) if n.iter().any(|n| says(declaration, n)))
        });
        let own = pieces(&clean).into_iter().find(|p| matches!(gives(&clean[p.0..p.1]), Gives::Symbol(n) if n == *symbol));
        let Some((from, to)) = own else {
            if typed { &mut late } else { &mut declared }.push_str(&format!("{declaration}\n"));
            continue;
        };
        if squeezed(&clean[from..to]) == squeezed(&blank(&cs(declaration))) {
            continue;
        }
        let elsewhere = says(&format!("{}{}", text(&clean[..from]), text(&clean[to..])), symbol) || says(left, symbol);
        let shape = |d: &str| (d.contains('['), d.contains('('));
        if !elsewhere && typed {
            kept.push((from, to, String::new()));
            late.push_str(&format!("{declaration}\n"));
        } else if !typed && (!elsewhere || shape(declaration) == shape(&text(&clean[from..to]))) {
            kept.push((from, to, declaration.clone()));
        } else if let Some(by) = cast(symbol, declaration) {
            above = rename(&above, symbol, &by);
        }
    }
    let mut file = cs(before);
    kept.sort();
    for (from, to, by) in kept.into_iter().rev() {
        file.splice(from..to, cs(&by));
    }
    // (its own types come first in `above`; a declaration that needs them goes behind them)
    let at = above.find("static ").filter(|_| !late.is_empty()).unwrap_or(0);
    let (types, functions) = above.split_at(at);
    format!("{}\n{declared}{types}{late}{functions}\n{rest}", text(&file).trim_end())
}

/// How much of the look-alike's literals, symbols and calls an arm says, of all that either says.
fn likeness(arm: &str, donor: &str) -> f64 {
    let words = |t: &str| -> std::collections::BTreeSet<String> {
        let t = blank(&cs(t));
        finditer(&re(r"(?<![\w.])(?:0[xX][0-9a-fA-F]+|\d+|[A-Za-z_]\w*[0-9A-Z]\w*|[A-Za-z_]\w*(?=\s*\())\b"), &t, 0, t.len())
            .iter()
            .map(|m| text(&t[m[0].unwrap()..m[1].unwrap()]))
            .map(|w| match w.strip_prefix("0x") { Some(h) => i64::from_str_radix(h, 16).map_or(w.clone(), |v| v.to_string()), None => w })
            .map(|w| w.strip_prefix(PREFIX).map_or(w.clone(), String::from))
            .filter(|w| !matches!(w.as_str(), "0" | "1" | "M2C_FIELD" | "NULL" | "if" | "while" | "for" | "return" | "switch" | "u8" | "s8" | "u16" | "s16" | "u32" | "s32"))
            .collect()
    };
    let (a, b) = (words(arm), words(donor));
    let both = a.intersection(&b).count();
    if both < 2 { 0.0 } else { both as f64 / (a.len() + b.len() - both) as f64 }
}

/// The names an arm goes through as pointers, the most used first: `x->m`, `((T *) x)->m`, `*(T *)(x + 4)`.
fn bases(arm: &str, known: &str) -> Vec<String> {
    let t = blank(&cs(arm));
    let mut counts: Vec<(String, usize)> = vec![];
    for m in finditer(&re(r"\*\s*\)\s*\(?\s*([A-Za-z_]\w*)|(?<![\w>.])([A-Za-z_]\w*)\s*->|M2C_FIELD\(\s*([A-Za-z_]\w*)|=\s*([A-Za-z_]\w*)\s*\+\s*0x"), &t, 0, t.len()) {
        let Some(k) = (1..=4).find(|k| m.get(2 * k).copied().flatten().is_some()) else { continue };
        let name = text(group(&t, &m, k));
        if !says(known, &name) {
            continue;
        }
        match counts.iter_mut().find(|c| c.0 == name) {
            Some(c) => c.1 += 1,
            None => counts.push((name, 1)),
        }
    }
    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
    counts.into_iter().map(|c| c.0).collect()
}

/// Which of the arms two functions share to take: all of them first, then every fewer (the two often differ in one,
/// and an arm written through a helper shows too little to tell which); past three arms, each one left out.
fn choices(arms: usize) -> Vec<Vec<usize>> {
    if arms > 3 {
        let mut out = vec![(0..arms).collect::<Vec<_>>()];
        out.extend((0..arms.min(6)).map(|k| (0..arms).filter(|i| *i != k).collect()));
        return out;
    }
    let mut out: Vec<Vec<usize>> = (1..1usize << arms).map(|bits| (0..arms).filter(|k| bits >> k & 1 == 1).collect()).collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.len()));
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char], callees: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let found = donors(&text(callees));
    if found.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = blank(&part.clean);
    let whole = text(source);
    if says(&whole, &format!(r"{PREFIX}\w+")) {
        return vec![];
    }
    let header = text(header);
    let Some(&(start, _)) = pieces(&clean).iter().find(|p| (p.0..p.1).contains(&part.opening)) else {
        return vec![];
    };
    // (`end` is behind the closing brace or on it, by the view's own count)
    let Some(end) = past(&clean, part.opening).map(|e| e - 1) else { return vec![] };
    let (before, signature, after) = (text(&source[..start]), text(&source[start..=part.opening]), text(&source[end..]));
    let opening = part.opening + 1;
    let body = text(&source[opening..end]);
    let own_arms = arms(&clean, opening, end);
    let parameters: Vec<String> = {
        let open = signature.find('(').unwrap_or(0);
        let t = cs(&signature[open..]);
        finditer(&re(r"(\w+)\s*(?:,|\)\s*\{)"), &t, 0, t.len()).iter().map(|m| text(group(&t, m, 1))).filter(|p| p != "void").collect()
    };
    let mut out = vec![];
    for (donor_name, file) in &found {
        if *donor_name == text(name) {
            continue;
        }
        let Some(donor) = read(donor_name, file, &format!("{whole}\n{header}")) else { continue };
        // its arms, under the same tests
        let theirs = cs(&donor.body);
        let their_clean = blank(&theirs);
        // what its own body declares: an arm brings the plain locals it uses along; one that reads a parameter or an
        // initialised local can't stand alone
        let mut outer: Vec<String> = donor.parameters.iter().filter_map(|p| p.rsplit(|c: char| !c.is_alphanumeric() && c != '_').next().map(String::from)).collect();
        let mut locals: Vec<(String, Vec<String>)> = vec![];
        let mut at = blanks(&their_clean, 0);
        while let Some(stop) = statement(&their_clean, at) {
            let one = text(&their_clean[at..stop]);
            if re(r"\A(?!return\b|goto\b)(?:\w+\s+)+\**\s*\w+\s*[=;,\[]").search(&cs(&one), 0).is_none() {
                break;
            }
            let names: Vec<String> = one
                .split(',')
                .filter_map(|d| {
                    let d = cs(d.split(['=', '[', ';']).next().unwrap_or(""));
                    re(r"(\w+)\s*\Z").search(&d, 0).map(|m| text(group(&d, &m, 1)))
                })
                .collect();
            if one.contains('=') { outer.extend(names) } else { locals.push((one, names)) }
            at = blanks(&their_clean, stop);
        }
        let donor_arms = arms(&their_clean, 0, their_clean.len());
        let (mut shared, mut shift): (Vec<(usize, usize, String)>, usize) = (vec![], 0);
        for (test, from, to) in &own_arms {
            if test.is_empty() || *from < shift || own_arms.iter().filter(|a| a.0 == *test).count() != 1 {
                continue;
            }
            let same: Vec<_> = donor_arms.iter().filter(|a| a.0 == *test).collect();
            let [(_, theirs_from, theirs_to)] = same[..] else { continue };
            let arm = text(&theirs[*theirs_from..*theirs_to]);
            if !outer.iter().any(|n| says(&arm, n)) && squeezed(&source[*from..*to]) != squeezed(&cs(&arm)) {
                shared.push((*from, *to, arm));
                shift = *to;
            }
        }
        for taken in choices(shared.len()) {
            let mut taken: Vec<(usize, usize, String)> = taken.into_iter().map(|k| shared[k].clone()).collect();
            let mut brought = String::new();
            for (one, names) in &locals {
                if !names.iter().any(|n| taken.iter().any(|t| says(&t.2, n))) {
                    continue;
                }
                let mut one = one.clone();
                for n in names.iter().filter(|n| says(&format!("{signature}{body}"), n)) {
                    let new = format!("{PREFIX}{n}");
                    one = rename(&one, n, &new);
                    for t in &mut taken {
                        t.2 = rename(&t.2, n, &new);
                    }
                }
                brought.push_str(&format!("\n    {one}"));
            }
            let (mut new_body, mut left, mut at) = (brought, String::new(), opening);
            for (from, to, arm) in &taken {
                new_body.push_str(&text(&source[at..*from]));
                left.push_str(&text(&source[at..*from]));
                new_body.push_str(arm);
                at = *to;
            }
            new_body.push_str(&text(&source[at..end]));
            left.push_str(&text(&source[at..end]));
            let used = taken.iter().fold(donor.declarations.clone(), |all, t| all + "\n" + &t.2);
            out.push((cs(PORTED), cs(&joined(&before, &format!("{signature}{new_body}{after}"), &left, &donor, &donor.declarations, &used, &header))));
        }
        // its whole body, called from the arm that says the same
        let mut ranked: Vec<(f64, usize, usize)> = own_arms.iter().map(|(_, a, b)| (likeness(&text(&clean[*a..*b]), &format!("{}{}", donor.declarations, donor.body)), *a, *b)).collect();
        ranked.push((likeness(&text(&clean[opening..end]), &donor.body), opening, end));
        ranked.retain(|r| r.0 >= SAME_BODY);
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let function = format!("{PREFIX}{}", donor_name.trim_start_matches(PREFIX));
        for &(_, from, to) in ranked.iter().take(MAX_ARMS) {
            let arm = text(&clean[from..to]);
            let mut pointers = bases(&arm, &format!("{signature}{}", text(&clean[opening..from])));
            pointers.extend(parameters.iter().filter(|p| !pointers.contains(p)).cloned().collect::<Vec<_>>());
            if pointers.len() < donor.parameters.len() || (donor.parameters.is_empty() && !bases(&arm, &signature).is_empty()) {
                continue;
            }
            let arguments: Vec<String> = donor
                .parameters
                .iter()
                .zip(&pointers)
                .map(|(p, a)| {
                    let kind = p.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_').trim();
                    if kind.is_empty() { a.clone() } else { format!("({kind}) {a}") }
                })
                .collect();
            let call = format!("{function}({});", arguments.join(", "));
            let last = re(r"\breturn\b[^;{}]*;\s*\Z").search(&cs(&arm), 0).map(|m| text(&cs(&arm)[m[0].unwrap()..]).trim().to_string());
            let written = match last {
                Some(ret) if ret != "return;" && donor.returns != "void" => format!(" return {call} "),
                Some(ret) => format!(" {call} {ret} "),
                None => format!(" {call} "),
            };
            let new_body = format!("{}{written}{}", text(&source[opening..from]), text(&source[to..end]));
            let above = format!("{}static inline {} {function}{} {{{}}}\n", donor.declarations, donor.returns, donor.signature, donor.body);
            let used = format!("{}{}", donor.declarations, donor.body);
            let child = joined(&before, &format!("{signature}{new_body}{after}"), &format!("{}{}", text(&source[opening..from]), text(&source[to..end])), &donor, &above, &used, &header);
            out.push((cs(INLINED), cs(&child)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lookalike_arms.variants" => {
            let t = |k: usize| super::fmt::text(a[k]);
            Some(list(&variants(&t(0), &t(1), &t(2), &t(3)), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, donor: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), &[], &cs(&format!("s32 other(void) {{ return 1; }}\n//| look-alike g\n//| {}", donor.replace('\n', "\n//| "))))
            .into_iter()
            .map(|(f, t)| (text(&f), text(&t)))
            .collect()
    }

    #[test]
    fn an_arm_that_is_a_matched_function_calls_it() {
        let donor = "typedef struct { u8 a : 1; } Rec;\nextern void (*TABLE1)(void);\nvoid done2(Rec *);\nvoid g(Rec *o) {\n    o->a = 1;\n    done2(o);\n    TABLE1 = 0x300;\n}\n";
        let source = "typedef struct { u8 m; } Rec;\nextern s32 TABLE1;\ns32 done2();\nvoid f(Rec *arg0, s32 n) {\n    if (n & 2) {\n        arg0->m |= 1;\n        done2(arg0);\n        TABLE1 = 0x300;\n        return;\n    }\n    if (n & 4) {\n        arg0->m = 0;\n    }\n}\n";
        let out = run(source, donor);
        assert_eq!(out[0].0, INLINED);
        assert_eq!(out[0].1.split_whitespace().collect::<Vec<_>>().join(" "), "typedef struct { u8 m; } Rec; extern void (*TABLE1)(void); typedef struct { u8 a : 1; } like_Rec; void done2(like_Rec *); static inline void like_g(like_Rec *o) { o->a = 1; done2(o); TABLE1 = 0x300; } void f(Rec *arg0, s32 n) { if (n & 2) { like_g((like_Rec *) arg0); return; } if (n & 4) { arg0->m = 0; } }");
    }

    #[test]
    fn arms_under_the_same_test_are_the_look_alikes() {
        let donor = "extern volatile u8 CUR;\nextern u16 KEYS;\nstatic inline void move(u8 n) { CUR = n; }\ns32 g(s32 z) {\n    if (KEYS & 1) {\n        u8 c = CUR;\n        move(c + 1);\n    } else if (KEYS & 2) {\n        move(z);\n    } else if (KEYS & 4) {\n        move(9);\n    }\n    return 0;\n}\n";
        let source = "extern u8 CUR;\nextern u16 KEYS;\nstatic inline void move(s32 *p, u8 n) { *p = n; }\ns32 f(s32 *p) {\n    if (KEYS & 1) {\n        move(p, CUR + 1);\n    } else if (KEYS & 2) {\n        move(p, 3);\n    } else if (KEYS & 8) {\n        move(p, CUR);\n    }\n    return 0;\n}\n";
        let ported: Vec<String> = run(source, donor).into_iter().filter(|c| c.0 == PORTED).map(|c| c.1).collect();
        assert_eq!(ported.len(), 1);
        for want in ["extern volatile u8 CUR;", "static inline void like_move(u8 n) { CUR = n; }", "u8 c = CUR;\n        like_move(c + 1);", "move(p, 3);", "move(p, CUR);"] {
            assert!(ported[0].contains(want), "{want}\n{}", ported[0]);
        }
        assert_eq!(ported[0].matches(" CUR;").count(), 2);
        assert!(!ported[0].contains("like_move(z)"));
    }

    #[test]
    fn an_arm_brings_its_functions_locals() {
        let donor = "extern u16 KEYS;\nextern s32 CUR1;\ns32 g(s32 z) {\n    s32 n, m; u8 *q;\n    if (KEYS & 2) {\n        n = CUR1;\n        CUR1 = n + 5;\n    }\n    if (KEYS & 4) {\n        CUR1 = z;\n    }\n    return 0;\n}\n";
        let source = "extern u16 KEYS;\nextern s32 CUR1;\nvoid f(void) {\n    s32 n;\n    if (KEYS & 2) {\n        CUR1 += 5;\n    }\n    if (KEYS & 4) {\n        CUR1 = 0;\n    }\n}\n";
        let ported: Vec<String> = run(source, donor).into_iter().filter(|c| c.0 == PORTED).map(|c| c.1).collect();
        assert_eq!(ported.len(), 1);
        for want in ["s32 like_n, m;", "like_n = CUR1;\n        CUR1 = like_n + 5;", "CUR1 = 0;"] {
            assert!(ported[0].contains(want), "{want}\n{}", ported[0]);
        }
        assert!(!ported[0].contains("u8 *q"));
    }

    #[test]
    fn every_choice_of_up_to_three_arms() {
        assert_eq!(choices(0).len(), 0);
        assert_eq!(choices(2), vec![vec![0, 1], vec![0], vec![1]]);
        assert_eq!(choices(3).len(), 7);
        assert_eq!(choices(20).len(), 7);
    }

    #[test]
    fn nothing_without_a_look_alike() {
        assert!(variants(&cs("void f(void) { if (a) { b(); } }"), &cs("f"), &[], &cs("void b(void) { }")).is_empty());
    }
}
