//! inline_helper_shared_locals: every call of a `static inline void` helper written out in place, its locals declared
//! once in the caller and shared by all the copies.
//!
//! Each inlined copy of a helper gets pseudos of its own, short-lived and ranked alike; a source that wrote the copies as
//! a macro over shared locals has one long pseudo per local, which GCC 2.x ranks differently. An overlay relocator
//! scored 295 with three calls of a resolver and 0 with the three written out over one set of locals (SN GCC 2.8.1).
//!
//! What keeps the meaning: the helper returns nothing and has no `return`, label, `static` or nested helper state; its
//! parameters are never assigned or addressed; each argument is a constant, a local of the caller, or the address of a
//! member or element reached through one, so it has the same value wherever the body reads it (the helper cannot write a
//! caller's local). Each call is a whole statement and each copy is braced.
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "inline_helper_shared_locals",
    families: &["inline_helper_shared_locals"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "inline_helper_shared_locals";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn hit(pattern: &str, text: &str) -> bool {
    re(pattern).search(&cs(text), 0).is_some()
}

fn word(name: &str) -> String {
    format!(r"(?<![\w.>]){}\b", st(&escape(&cs(name))))
}

/// `text` with every whole word of `names` replaced at once.
fn substitute(text: &str, names: &[(String, String)]) -> String {
    let chars = cs(text);
    let mut edits: Vec<Edit> = vec![];
    for (old, new) in names {
        for m in finditer(&re(&word(old)), &chars, 0, chars.len()) {
            let (a, b) = span(&m, 0);
            edits.push((a, b, cs(new)));
        }
    }
    st(&edit(&chars, &edits))
}

struct Helper {
    name: String,
    parameters: Vec<String>,
    /// (declaration without its initialiser, name)
    locals: Vec<(String, String)>,
    /// The body's statements after the declarations, initialisers first.
    body: Vec<String>,
}

fn helpers(clean: &[char], source: &[char]) -> Vec<Helper> {
    let definition = re(&format!(
        r"\bstatic\s+(?:__inline__|__inline|inline)\s+void\s+(?P<name>{IDENT})\s*\((?P<parameters>[^(){{}}]*)\)\s*\{{"
    ));
    let declaration = re(&format!(
        r"^(?P<type>(?:(?:struct|unsigned|signed)\s+)?(?!return\b|goto\b){IDENT}(?:\s+|\s*\*+\s*))(?P<name>{IDENT})\s*(?:=\s*(?P<value>[^,{{}};]+))?;$"
    ));
    let mut out = vec![];
    for found in finditer(&definition, clean, 0, clean.len()) {
        let open = found[1].unwrap() - 1;
        let Some(Some(pairs)) = brace_pairs(clean, open as isize, clean.len() as isize) else { continue };
        let Some(&(_, close)) = pairs.iter().find(|p| p.0 == open) else { continue };
        let mut parameters = vec![];
        let mut plain = true;
        for part in st(group(clean, &found, 2)).split(',') {
            match part.trim().rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next() {
                Some(p) if !p.is_empty() && p != "void" && !part.contains('[') => parameters.push(p.to_string()),
                _ => plain = false,
            }
        }
        let inner = st(&clean[open + 1..close]);
        if !plain || hit(r"\b(?:return|goto|static|asm|__asm__|case|default)\b|#|(?m)^\s*[A-Za-z_]\w*\s*:(?!:)", &inner) {
            continue;
        }
        let Some(spans) = statements(clean, open as isize + 1, close as isize) else { continue };
        let (mut locals, mut body, mut declaring) = (vec![], vec![], true);
        for &(a, b) in &spans {
            let text = st(&source[a..b]);
            if declaring {
                let chars = cs(&st(&clean[a..b]));
                if let Some(m) = declaration.search(&chars, 0) {
                    let kind = st(group(&chars, &m, 1)).trim_end().to_string();
                    let local = st(group(&chars, &m, 2));
                    let value = st(group(&chars, &m, 3));
                    if !value.is_empty() {
                        body.push(format!("{local} = {};", value.trim()));
                    }
                    locals.push((format!("{kind} "), local));
                    continue;
                }
                declaring = false;
            }
            body.push(text);
        }
        let all = body.join("\n");
        let touched = |p: &String| {
            let w = word(p);
            // `*slot = x` stores through the parameter and leaves it alone.
            hit(&format!(r"{w}\s*(?:\+\+|--)|(?:\+\+|--)\s*{w}|(?<!\*){w}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"), &all) || address_taken(&cs(&all), &cs(p))
        };
        if locals.is_empty() || parameters.iter().any(touched) {
            continue;
        }
        out.push(Helper { name: st(group(clean, &found, 1)), parameters, locals, body });
    }
    out
}

/// An argument whose value the helper cannot change.
fn fixed(argument: &str, locals: &str, taken: &[char]) -> bool {
    let a = argument.trim();
    if hit(r"^-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?$", a) {
        return true;
    }
    let pattern = cs(&format!(r"^(?:&\s*(?P<root>{IDENT})(?:\s*(?:->|\.)\s*{IDENT}|\[\d+\])+|(?P<value>{IDENT}))$"));
    let pattern = st(&pattern);
    let chars = cs(a);
    let Some(m) = re(&pattern).search(&chars, 0) else { return false };
    let (root, value) = (st(group(&chars, &m, 1)), st(group(&chars, &m, 2)));
    let name = if root.is_empty() { value } else { root };
    hit(&format!(r"(?:\b(?!return\b){IDENT}[\s*]+){}\s*(?=[;,=)\[])", st(&escape(&cs(&name)))), locals) // `&n->a` is an address inside what `n` points at, not of `n`.
        && !hit(&format!(r"(?<![&\w)\]])&\s*{}\b(?!\s*(?:->|\.|\[))", st(&escape(&cs(&name)))), &st(taken))
}

/// `variants(source, name)`: the locals in the block that holds every call, then at the top of the function.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let whole = st(&clean[..part.end]);
    let head_start = clean[..part.opening].iter().rposition(|&c| c == '}' || c == ';').map_or(0, |p| p + 1);
    let locals = st(&clean[head_start..part.end]);
    let Some(Some(pairs)) = brace_pairs(clean, part.opening as isize, part.end as isize) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    for helper in helpers(clean, source) {
        if helper.name == st(name) {
            continue;
        }
        let call = re(&format!(r"(?<![\w.>]){}\s*\((?P<arguments>(?:[^();]|\([^();]*\))*)\)\s*;", st(&escape(&cs(&helper.name)))));
        let calls = finditer(&call, clean, part.opening, part.end);
        let mentions = finditer(&re(&word(&helper.name)), clean, part.opening, part.end).len();
        if calls.len() < 2 || calls.len() != mentions {
            continue;
        }
        let mut names: Vec<(String, String)> = vec![];
        for (_, local) in &helper.locals {
            let mut fresh = local.clone();
            while hit(&word(&fresh), &whole) && hit(&word(&fresh), &st(part.body())) {
                fresh = format!("{}_{fresh}", helper.name);
            }
            names.push((local.clone(), fresh));
        }
        let mut edits: Vec<Edit> = vec![];
        let mut good = true;
        for found in &calls {
            let (from, to) = span(found, 0);
            let before = clean[..from].iter().rposition(|c| !c.is_whitespace()).map(|p| clean[p]);
            let arguments: Vec<String> = st(group(&source[..], found, 1)).split(',').map(|a| a.trim().to_string()).collect();
            if !matches!(before, Some('{' | '}' | ';' | ':')) || arguments.len() != helper.parameters.len() || !arguments.iter().all(|a| fixed(a, &locals, part.body())) {
                good = false;
                break;
            }
            let mut replace = names.clone();
            for (p, a) in helper.parameters.iter().zip(&arguments) {
                let bound = if hit(&format!("^{IDENT}$|^-?\\w+$"), a) { a.clone() } else { format!("({a})") };
                replace.push((p.clone(), bound));
            }
            let line = clean[..from].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent: String = source[line..from].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
            let mut text = String::from("{\n");
            for statement in &helper.body {
                let one = substitute(statement, &replace);
                text.push_str(&format!("{indent}    {one}\n"));
            }
            text.push_str(&format!("{indent}}}"));
            edits.push((from, to, cs(&text)));
        }
        if !good {
            continue;
        }
        // The smallest block holding every call, and the function's own.
        let first = span(&calls[0], 0).0;
        let last = span(&calls[calls.len() - 1], 0).0;
        let inner = pairs.iter().filter(|p| p.0 < first && last < p.1).map(|p| p.0).max().unwrap_or(part.opening);
        let mut places = vec![inner];
        if inner != part.opening {
            places.push(part.opening);
        }
        for open in places {
            let mut child = edits.clone();
            let next = (open + 1..clean.len()).find(|&i| !clean[i].is_whitespace()).unwrap_or(open + 1);
            let line = clean[..next].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent: String = source[line..next].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
            let declared: String = helper.locals.iter().zip(&names).map(|((kind, _), (_, fresh))| format!("\n{indent}{kind}{fresh};")).collect();
            child.push((open + 1, open + 1, cs(&declared)));
            out.push((cs(FAMILY), edit(source, &child)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inline_helper_shared_locals.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "static inline void fix(s32 *slot) {\n    u32 value = *slot;\n    if (value != 0) {\n        *slot = base(value);\n    }\n}\n\nvoid f(Node *n) {\n    if (n) {\n        fix(&n->a);\n        fix(&n->b);\n    }\n}\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn copies_over_one_set_of_locals() {
        let k = kids(SRC);
        assert_eq!(k.len(), 2, "{k:?}");
        let body = k[0].split("void f(").nth(1).unwrap();
        assert_eq!(body.matches("u32 value;").count(), 1, "{body}");
        assert!(body.contains("value = *(&n->a);") && body.contains("*(&n->b) = base(value);"), "{body}");
        assert!(!body.contains("fix("));
    }

    #[test]
    fn left_alone() {
        assert!(kids(&SRC.replace("fix(&n->b);", "fix(next(n));")).is_empty());
        assert!(kids(&SRC.replace("fix(&n->b);", "fix(g->p);")).is_empty());
        assert!(kids(&SRC.replace("*slot = base(value);", "slot++;")).is_empty());
        assert!(kids(&SRC.replace("*slot = base(value);", "return;")).is_empty());
        assert!(kids(&SRC.replace("        fix(&n->b);\n", "")).is_empty());
    }
}
