//! inline_parameter_order: two parameters of a `static inline` helper change places, in its signature and at every call.
//!
//! GCC 2.x sets an inlined helper's parameters up in the order they are declared, so the order decides which argument is
//! loaded first. A heap splitter's two copies of `initNode(n, start, extent)` scored 40; with `extent` declared before
//! `start` the target's order of loads came back (SN GCC 2.8.1).
//!
//! What keeps the meaning: the helper is `static inline` and defined in this file, every other mention of its name is a
//! call with one argument per parameter, and no argument calls anything, assigns or steps a value, so the order they are
//! evaluated in cannot matter. Each parameter keeps its type, so its argument is converted as before.
//!
//! What can change the code: two parameters are offered only when one call gives both of them something that has to be
//! loaded or computed (a member, an element, a dereference, a global, arithmetic). A constant or a local is in a register
//! already, and swapping it moves nothing: without this, one draft had 23 children. At most `LIMIT` are offered.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "inline_parameter_order",
    families: &["inline_parameter_order"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "inline_parameter_order";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The `)` of the `(` at `open`, and the spans of the comma separated items between them.
fn items(clean: &[char], open: usize) -> Option<(usize, Vec<(usize, usize)>)> {
    let (mut depth, mut begin, mut out) = (0i32, open + 1, vec![]);
    for at in open..clean.len() {
        match clean[at] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    out.push((begin, at));
                    return (clean[at] == ')').then_some((at, out));
                }
            }
            ',' if depth == 1 => {
                out.push((begin, at));
                begin = at + 1;
            }
            _ => {}
        }
    }
    None
}

fn trimmed(clean: &[char], (mut a, mut b): (usize, usize)) -> (usize, usize) {
    while a < b && clean[a].is_whitespace() {
        a += 1;
    }
    while b > a && clean[b - 1].is_whitespace() {
        b -= 1;
    }
    (a, b)
}

/// An argument that only reads: no call, assignment or increment (a cast is not a call).
fn reads_only(text: &str) -> bool {
    let hit = |p: &str| re(p).search(&cs(text), 0).is_some();
    let called = {
        let text = cs(text);
        finditer(&re(&format!(r"(?<![\w.>])({IDENT})\s*\(")), &text, 0, text.len()).iter()
            .any(|m| !matches!(st(group(&text, m, 1)).as_str(), "sizeof" | "M2C_FIELD" | "M2C_BITWISE"))
    };
    !called && !hit(r"\+\+|--|(?<![=<>!])=(?!=)|(?:<<|>>)=|\]\s*\(|[\w\]]\s*\)\s*\((?=\s*\))")
}

/// Whether an argument makes the compiler emit something of its own where the parameter is set up.
fn works(clean: &[char], text: &str) -> bool {
    let cast = re(r"^\(\s*(?:(?:const|volatile|unsigned|signed|struct)\s+)*[A-Za-z_]\w*[\s*]*\)\s*(?=[\w(&*-])");
    let mut rest = text.trim().to_string();
    loop {
        if let Some(m) = cast.match_at(&cs(&rest), 0) {
            rest = rest.chars().skip(m[1].unwrap()).collect();
        } else if rest.starts_with('(') && items(&cs(&rest), 0).is_some_and(|(close, parts)| close + 1 == rest.chars().count() && parts.len() == 1) {
            rest = rest[1..rest.len() - 1].trim().to_string();
        } else {
            break;
        }
    }
    // A constant, or the address of a named object: nothing to load.
    if re(r"^(?:-?\s*(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?)[uUlLfF]*|NULL|&\s*[A-Za-z_]\w*)$").search(&cs(&rest), 0).is_some() {
        return false;
    }
    if !re(&format!(r"^{IDENT}$")).search(&cs(&rest), 0).is_some() {
        return true;
    }
    // A name declared here as a local or parameter is in a register; any other is a global, read from memory.
    let declared = format!(
        r"(?:^|[;{{}}(,])\s*(?!return\b|else\b|goto\b|case\b|extern\b)(?:(?:const|volatile|struct|unsigned|signed|register)\s+)*[A-Za-z_]\w*(?:\s+|\s*\*+\s*)(?:[^;(){{}}=]*,\s*\**\s*)?{rest}\s*[;,=)\[]"
    );
    !re(&declared).search(clean, 0).is_some()
}

/// `variants(source, name)`: one child per pair of parameters of each helper the function calls.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = st(part.body());
    let definition = re(&format!(r"\bstatic\s+(?:__inline__|__inline|inline)\b[^;{{}}()=#]*?(?<![\w.>])({IDENT})\s*\("));
    let mut out: Vec<(Text, Text)> = vec![];
    for found in finditer(&definition, clean, 0, clean.len()) {
        let helper = st(group(clean, &found, 1));
        let (from, to) = super::pattern_repairs::span(&found, 0);
        let open = to - 1;
        if helper == st(name) || !re(&format!(r"(?<![\w.>]){}\s*\(", st(&escape(&cs(&helper))))).search(&cs(&body), 0).is_some() {
            continue;
        }
        let Some((close, parameters)) = items(clean, open) else { continue };
        if !clean[close + 1..].iter().find(|c| !c.is_whitespace()).is_some_and(|&c| c == '{') || parameters.len() < 2 {
            continue;
        }
        let parameters: Vec<(usize, usize)> = parameters.into_iter().map(|p| trimmed(clean, p)).collect();
        if parameters.iter().any(|&(a, b)| st(&clean[a..b]).contains(['(', '[', '.'])) {
            continue;
        }
        // Every other mention is a whole call.
        let mention = re(&format!(r"(?<![\w.>]){}\b", st(&escape(&cs(&helper)))));
        let mut calls: Vec<Vec<(usize, usize)>> = vec![];
        let mut all = true;
        for m in finditer(&mention, clean, 0, clean.len()) {
            let (s, e) = super::pattern_repairs::span(&m, 0);
            if e <= open && s >= from {
                continue;
            }
            let at = (e..clean.len()).find(|&i| !clean[i].is_whitespace());
            let before = st(&clean[..s]);
            let before = before.trim_end();
            // A prototype or a second definition has a type before the name.
            let typed = before.ends_with('*') && re(r"(?:^|[;{}])\s*(?:\w+\s+)*\w+[\s*]*\*$").search(&cs(before), 0).is_some()
                || before.ends_with(|c: char| c.is_alphanumeric() || c == '_') && !before.ends_with("return") && !before.ends_with("else") && !before.ends_with("do");
            match at.filter(|&i| clean[i] == '(' && !typed).and_then(|i| items(clean, i)) {
                Some((_, args)) if args.len() == parameters.len() => {
                    let args: Vec<(usize, usize)> = args.into_iter().map(|p| trimmed(clean, p)).collect();
                    all &= args.iter().all(|&(a, b)| a < b && reads_only(&st(&clean[a..b])));
                    calls.push(args);
                }
                _ => all = false,
            }
        }
        if !all || calls.is_empty() {
            continue;
        }
        let count = parameters.len();
        // Neighbours first.
        for gap in 1..count {
            for first in 0..count - gap {
                let second = first + gap;
                if out.len() >= LIMIT {
                    return out;
                }
                let both = |args: &Vec<(usize, usize)>| [first, second].iter().all(|&k| works(clean, &st(&clean[args[k].0..args[k].1])));
                if !calls.iter().any(both) {
                    continue;
                }
                let mut edits: Vec<Edit> = vec![];
                for list in std::iter::once(&parameters).chain(calls.iter()) {
                    let ((a, b), (c, d)) = (list[first], list[second]);
                    edits.push((a, b, source[c..d].to_vec()));
                    edits.push((c, d, source[a..b].to_vec()));
                }
                let child = edit(source, &edits);
                if child != source {
                    out.push((cs(FAMILY), child));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inline_parameter_order.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "static inline void set(Node *n, u8 *start, s32 extent) {\n    n->extent = extent;\n    n->start = start;\n}\n\nvoid f(Node *a, Node *b, s32 x) {\n    set(a, a->data, a->size);\n    set(b, (u8 *)b, x - 4);\n}\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn signature_and_every_call() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("set(Node *n, s32 extent, u8 *start)") && k[0].contains("set(a, a->size, a->data);") && k[0].contains("set(b, x - 4, (u8 *)b);"), "{k:?}");
    }

    #[test]
    fn arguments_already_in_registers_are_left() {
        assert!(kids(&SRC.replace("a->size", "x")).is_empty());
        assert!(kids(&SRC.replace("a->size", "16")).is_empty());
        // A global is a load.
        assert_eq!(kids(&SRC.replace("a->size", "gSize")).len(), 1);
    }

    #[test]
    fn left_alone() {
        assert!(kids(&SRC.replace("x - 4", "next(x)")).is_empty());
        assert!(kids(&SRC.replace("x - 4", "x++")).is_empty());
        assert!(kids(&SRC.replace("static inline", "static")).is_empty());
        assert!(kids(&SRC.replace("    set(a, a->data, a->size);", "    g = set;\n    set(a, a->data, a->size);")).is_empty());
        assert!(kids(&format!("static inline void set(Node *n, u8 *start, s32 extent);\n{SRC}")).is_empty());
    }
}
