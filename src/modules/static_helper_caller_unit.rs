//! Rust-only repair: a `static` helper compiled in one unit with the functions that call it, the way its file had it.
//!
//! ```text
//! s32 next(Reader *r) { ... }        static s32 next(Reader *r);
//!                               ->   s32 first(Reader *r) { ... next(r) ... }     (the callers' own C, from `callees`)
//!                                    s32 second(Reader *r) { ... next(r) ... }
//!                                    static s32 next(Reader *r) { ... }
//! ```
//!
//! Case: a 19-instruction N64 variable-length integer reader (IDO 5.3 -O3, a static helper of the SDK's MIDI sequence file).
//! IDO's -O3 allocates registers across the functions of a file. Beside its two callers the helper's loop takes its
//! block temporaries from `$t6` again; alone, at any level, it goes on to `$t0`, `$t1`, and no spelling gives both that
//! and the byte in `$v0`: 15 at best after every rewrite, 0 with the same C static in the unit. An instrument loader's
//! helper (59 instructions, 430 -> 0) and a tempo setter with its float parameter in `$f12` need the same unit. The
//! compiler explanation is a hypothesis from these cases; what decides is the byte judge, at -O3. At -O2 the unit
//! compiles to the same code as the function alone, so a caller judges the child under the function's flags with -O3.
//!
//! A helper called from one place is inlined there and leaves no body, so nothing is offered for fewer than two calls.
//! The callers are never made up: they come from `callees`, the caller's text of related C (matched C, or the library's
//! own file), and the judge must find each of them at its own address too. Of that text only what the callers reach is
//! kept (their types, prototypes and the other static helpers they use); what `header` or the function's own file
//! already declares is left out, since IDO refuses a second typedef. When the text defines the helper itself, the unit
//! with that definition is a second child (`static_helper_caller_unit_own`).
//!
//! A module, not a JSON rule: which declarations to keep is a walk over everything the related C declares, and a rule
//! only sees the function's own body.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "static_helper_caller_unit",
    families: &["static_helper_caller_unit", "static_helper_caller_unit_own"],
    needs: &["source", "name", "header", "callees"],
    order: 30,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: true,
};

const FAMILY: &str = "static_helper_caller_unit";
const OWN: &str = "static_helper_caller_unit_own";
/// Callers in a unit: the judge accepts four bodies, the helper's among them.
const MAX_CALLERS: usize = 3;
const MAX_TEXT: usize = 400_000;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The identifiers of `clean` with where each starts.
fn words(clean: &[char]) -> Vec<(usize, String)> {
    let (mut out, mut i) = (vec![], 0);
    while i < clean.len() {
        if !word(clean[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < clean.len() && word(clean[i]) {
            i += 1;
        }
        if !clean[start].is_ascii_digit() {
            out.push((start, s(&clean[start..i])));
        }
    }
    out
}

fn next(clean: &[char], mut at: usize) -> char {
    while at < clean.len() && clean[at].is_whitespace() {
        at += 1;
    }
    clean.get(at).copied().unwrap_or(';')
}

fn previous(clean: &[char], at: usize) -> char {
    clean[..at].iter().rev().copied().find(|c| !c.is_whitespace()).unwrap_or(' ')
}

/// One file-scope declaration or definition.
#[derive(Clone)]
struct Item {
    text: Text,
    clean: Text,
    /// the function it defines
    defines: Option<String>,
    /// the names it gives the file: a function, an object, a typedef, a tag, an enumerator
    names: Vec<String>,
}

/// `text` without its directives and `#line` marks, comments and strings kept in step with `clean`.
fn without_directives(text: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut continued = false;
    for line in text.split_inclusive(|&c| c == '\n') {
        let directive = continued || line.iter().find(|c| !c.is_whitespace()) == Some(&'#');
        let end = line.iter().rposition(|&c| c != '\n' && c != '\r');
        continued = directive && end.is_some_and(|at| line[at] == '\\');
        if directive {
            out.push('\n');
        } else {
            out.extend(line);
        }
    }
    out
}

fn item(text: &[char], clean: &[char], body: Option<usize>) -> Item {
    let all = words(clean);
    let mut names = vec![];
    let depth_at = |at: usize| clean[..at].iter().fold(0i32, |d, c| d + (*c == '{') as i32 - (*c == '}') as i32);
    let paren_at = |at: usize| clean[..at].iter().fold(0i32, |d, c| d + (*c == '(') as i32 - (*c == ')') as i32);
    let mut defines = None;
    for (k, (at, name)) in all.iter().enumerate() {
        if body.is_some_and(|b| *at > b) {
            break;
        }
        let after = next(clean, at + name.len());
        let before = if k > 0 { all[k - 1].1.as_str() } else { "" };
        let tag = matches!(before, "struct" | "union" | "enum");
        if tag {
            if after == '{' {
                names.push(name.clone());
            }
            continue;
        }
        let depth = depth_at(*at);
        if depth == 0 {
            // A function pointer's name is inside the first parentheses, behind the star.
            let pointer = paren_at(*at) == 1 && previous(clean, *at) == '*' && after == ')' && {
                let open = clean[..*at].iter().rposition(|&c| c == '(').unwrap();
                clean[open + 1..*at].iter().all(|c| c.is_whitespace() || *c == '*')
            };
            if pointer || (paren_at(*at) == 0 && matches!(after, '(' | '[' | ';' | ',' | '=')) {
                names.push(name.clone());
                if body.is_some() && after == '(' && defines.is_none() {
                    defines = Some(name.clone());
                }
            }
        } else if matches!(after, ',' | '=' | '}') {
            // an enumerator: the brace it sits in was opened by `enum` or `enum TAG`
            let open = clean[..*at].iter().rposition(|&c| c == '{').unwrap();
            let lead = words(&clean[..open]);
            let n = lead.len();
            let opened = |i: usize| n > i && lead[n - 1 - i].1 == "enum" && next(clean, lead[n - 1].0 + lead[n - 1].1.len()) == '{';
            if matches!(previous(clean, *at), '{' | ',') && (opened(0) || opened(1)) {
                names.push(name.clone());
            }
        }
    }
    Item { text: text.to_vec(), clean: clean.to_vec(), defines, names }
}

/// The file-scope items of `text` (no directives in it), in order.
fn items(text: &[char]) -> Vec<Item> {
    let clean = blank(text);
    let (mut out, mut start, mut depth) = (vec![], 0, 0i32);
    let mut body = None;
    for i in 0..clean.len() {
        match clean[i] {
            '{' => {
                if depth == 0 && previous(&clean[start..], i - start) == ')' {
                    body = Some(i - start);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return vec![];
                }
                if depth == 0 && body.is_some() {
                    out.push(item(&text[start..=i], &clean[start..=i], body.take()));
                    start = i + 1;
                }
            }
            ';' if depth == 0 => {
                if clean[start..i].iter().any(|c| !c.is_whitespace()) {
                    out.push(item(&text[start..=i], &clean[start..=i], None));
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

/// How often `clean` calls `name`.
fn calls(clean: &[char], name: &str) -> usize {
    words(clean).iter().filter(|(at, w)| w == name && next(clean, at + w.len()) == '(').count()
}

/// `static` in front of a definition's head, `extern` taken off.
fn made_static(definition: &[char]) -> Text {
    let clean = blank(definition);
    let found = words(&clean);
    let Some((at, first)) = found.first() else { return definition.to_vec() };
    if found.iter().take(3).any(|(_, w)| w == "static") {
        return definition.to_vec();
    }
    let mut out = definition[..*at].to_vec();
    out.extend("static ".chars());
    let from = if first == "extern" { at + first.len() + 1 } else { *at };
    out.extend(&definition[from.min(definition.len())..]);
    out
}

/// The declaration of a definition that starts at its first word: `static s32 f(T *p);`. `None` for an old-style head.
fn prototype(definition: &[char]) -> Option<Text> {
    let clean = blank(definition);
    let start = words(&clean).first()?.0;
    let brace = clean.iter().position(|&c| c == '{')?;
    if previous(&clean, brace) != ')' {
        return None;
    }
    let mut head: Text = clean[start..brace].to_vec();
    while head.last().is_some_and(|c| c.is_whitespace()) {
        head.pop();
    }
    head.push(';');
    Some(head)
}

fn trimmed(text: &[char]) -> &[char] {
    let from = text.iter().position(|c| !c.is_whitespace()).unwrap_or(text.len());
    let to = text.iter().rposition(|c| !c.is_whitespace()).map_or(from, |at| at + 1);
    &text[from..to]
}

/// `text` without `item`-level prototypes of `name`: a plain one before the static definition is an error.
fn without_prototype(text: &[char], name: &str) -> Text {
    let clean = blank(text);
    let (mut out, mut start, mut depth) = (vec![], 0, 0i32);
    for i in 0..clean.len() {
        match clean[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            '\n' if depth == 0 && words(&clean[start..i]).is_empty() => {
                out.extend(&text[start..=i]);
                start = i + 1;
            }
            '\n' if depth == 0 && clean[start..i].iter().find(|c| !c.is_whitespace()) == Some(&'#') => {
                out.extend(&text[start..=i]);
                start = i + 1;
            }
            ';' if depth == 0 => {
                let one = item(&text[start..=i], &clean[start..=i], None);
                let typedef = words(&one.clean).first().is_some_and(|(_, w)| w == "typedef");
                if typedef || one.names != [name.to_string()] {
                    out.extend(&text[start..=i]);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    out.extend(&text[start..]);
    out
}

/// The unit: the source's own declarations, what the callers reach, the helper's prototype, the callers, the helper.
fn unit(preamble: &[char], helper: &[char], related: &[Item], callers: &[usize], name: &str, declared: &BTreeSet<String>, own: bool) -> Option<Text> {
    let helper = made_static(trimmed(helper));
    let proto = prototype(&helper)?;
    let mut kept: BTreeSet<usize> = callers.iter().copied().collect();
    let mut wanted: Vec<String> = callers.iter().flat_map(|&k| words(&related[k].clean)).map(|(_, w)| w).collect();
    if own {
        wanted.extend(words(&blank(&helper)).into_iter().map(|(_, w)| w));
    }
    let mut seen = BTreeSet::new();
    while let Some(one) = wanted.pop() {
        if one == name || declared.contains(&one) || !seen.insert(one.clone()) {
            continue;
        }
        for (k, item) in related.iter().enumerate() {
            // An exported function the callers call is declared, never defined: its body is another match.
            let public = item.defines.is_some() && !words(&item.clean).iter().take(3).any(|(_, w)| w == "static");
            if item.names.contains(&one) && !public && !item.names.iter().any(|n| n == name) && kept.insert(k) {
                wanted.extend(words(&item.clean).into_iter().map(|(_, w)| w));
            }
        }
    }
    let mut out: Text = trimmed(preamble).to_vec();
    if !out.is_empty() {
        out.push('\n');
    }
    for &k in kept.iter().filter(|&&k| related[k].defines.is_none()) {
        out.extend(trimmed(&related[k].text));
        out.push('\n');
    }
    out.extend(proto);
    out.push('\n');
    for &k in kept.iter().filter(|&&k| related[k].defines.is_some()) {
        out.push('\n');
        out.extend(trimmed(&related[k].text));
        out.push('\n');
    }
    out.push('\n');
    out.extend(helper);
    out.push('\n');
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char], callees: &[char]) -> Vec<(String, Text)> {
    if callees.len() > MAX_TEXT {
        return vec![];
    }
    let entry = s(name);
    let Some((start, end)) = find(source, name) else { return vec![] };
    let related = items(&without_directives(callees));
    let callers: Vec<usize> = (0..related.len())
        .filter(|&k| related[k].defines.as_ref().is_some_and(|d| *d != entry) && calls(&related[k].clean, &entry) > 0)
        .collect();
    let sites: usize = callers.iter().map(|&k| calls(&related[k].clean, &entry)).sum();
    if callers.is_empty() || callers.len() > MAX_CALLERS || sites < 2 {
        return vec![];
    }
    let preamble = without_prototype(&source[..start], &entry);
    let here = items(&without_directives(&preamble));
    let after = items(&without_directives(&source[end..]));
    // A source that already is a unit, or whose own functions a caller would define twice, is left alone.
    if here.iter().chain(&after).any(|i| i.defines.is_some()) {
        return vec![];
    }
    let in_header: BTreeSet<String> = items(&without_directives(header)).into_iter().flat_map(|i| i.names).collect();
    let mut declared = in_header.clone();
    declared.extend(here.iter().flat_map(|i| i.names.clone()));
    let mut out = vec![];
    if let Some(text) = unit(&preamble, &source[start..end], &related, &callers, &entry, &declared, false) {
        out.push((FAMILY.to_string(), text));
    }
    if let Some(own) = related.iter().find(|i| i.defines.as_deref() == Some(entry.as_str())) {
        // The file's own types, not the draft's: only what the header declares is left out.
        if let Some(text) = unit(&[], &own.text, &related, &callers, &entry, &in_header, true) {
            out.push((OWN.to_string(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fmt_s, text, tuple};
    match name {
        "static_helper_caller_unit.variants" => {
            let given = |k: usize| a.get(k).map(|c| text(c)).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &given(2), &given(3));
            Some(list(&v, |(f, t)| tuple(&[fmt_s(&cs(f)), fmt_s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned char u8;\ntypedef int s32;\n";
    const DRAFT: &str = "s32 next(void *arg0);\ns32 G;\n\ns32 next(void *arg0) {\n    return ++*(s32 *) arg0;\n}\n";
    /// A file as the preprocessor leaves it: types nobody uses, a repeated typedef, another static helper, an exported one.
    const FILE: &str = "# 1 \"a.c\"\ntypedef unsigned char u8;\ntypedef struct { s32 unused; } Unused;\ntypedef struct R_s {\n    s32 at; /* ; } */\n} R;\n\
        enum Kind { NONE, SOME = 3 };\nvoid other(R *r);\nstatic s32 next(R *r);\nstatic u8 byte(R *r);\ntypedef void (*Hook)(R *r);\n\
        s32 first(R *r) {\n    if (byte(r)) return SOME;\n    return next(r);\n}\n\
        s32 second(R *r) {\n    Hook h = other;\n    h(r);\n    return next(r) + 1;\n}\n\
        s32 third(R *r) {\n    return r->at;\n}\nvoid other(R *r) { r->at = 0; }\n\
        static u8 byte(R *r) {\n    return r->at;\n}\nstatic s32 next(R *r) {\n    return ++r->at;\n}\n";

    fn children(source: &str, file: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("next"), &cs(HEADER), &cs(file)).into_iter().map(|(f, t)| (f, s(&t))).collect()
    }

    #[test]
    fn builds_the_unit_of_the_helper_and_its_callers() {
        let out = children(DRAFT, FILE);
        assert_eq!(out.iter().map(|(f, _)| f.as_str()).collect::<Vec<_>>(), [FAMILY, OWN]);
        let expected = "s32 G;\ntypedef struct R_s {\n    s32 at; /* ; } */\n} R;\nenum Kind { NONE, SOME = 3 };\nvoid other(R *r);\n\
            static u8 byte(R *r);\ntypedef void (*Hook)(R *r);\nstatic s32 next(void *arg0);\n\n\
            s32 first(R *r) {\n    if (byte(r)) return SOME;\n    return next(r);\n}\n\n\
            s32 second(R *r) {\n    Hook h = other;\n    h(r);\n    return next(r) + 1;\n}\n\n\
            static u8 byte(R *r) {\n    return r->at;\n}\n\nstatic s32 next(void *arg0) {\n    return ++*(s32 *) arg0;\n}\n";
        assert_eq!(out[0].1, expected);
        // the file's own helper: its own type for the parameter, none of the draft's declarations
        assert!(!out[1].1.contains("s32 G;"));
        assert!(out[1].1.contains("static s32 next(R *r);\n") && out[1].1.ends_with("static s32 next(R *r) {\n    return ++r->at;\n}\n"));
    }

    #[test]
    fn a_type_the_draft_declares_is_not_declared_again() {
        let draft = format!("typedef struct {{ s32 at; }} R;\n{DRAFT}");
        let unit = &children(&draft, FILE)[0].1;
        assert_eq!(unit.matches("} R;").count(), 1);
        assert!(!unit.contains("R_s"));
    }

    #[test]
    fn needs_two_calls_from_a_few_callers() {
        assert!(children(DRAFT, "").is_empty());
        // callees' C, what every other lane passes: nothing in it calls the function
        assert!(children(DRAFT, "s32 helper(s32 a) {\n    return a;\n}\n").is_empty());
        // one call is inlined and leaves no body
        assert!(children(DRAFT, "s32 only(void *r) {\n    return next(r);\n}\n").is_empty());
        let one = "s32 only(void *r) {\n    return next(r) + next(r);\n}\n";
        assert_eq!(children(DRAFT, one).len(), 1);
        let many: String = (0..4).map(|k| format!("s32 f{k}(void *r) {{\n    return next(r);\n}}\n")).collect();
        assert!(children(DRAFT, &many).is_empty());
    }

    #[test]
    fn a_unit_is_not_wrapped_again() {
        let unit = children(DRAFT, FILE).remove(0).1;
        assert!(children(&unit, FILE).is_empty());
    }
}
