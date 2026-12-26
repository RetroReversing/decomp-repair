//! resolve_dead_test_shared_addresses: the never-true bit 16 test inside every handle resolve, in one child with the
//! addresses the function works out both before and after a resolve named once.
//!
//! ```text
//! o = f(&p->link);                              T *__at0 = &p->link; o = f(__at0);
//! ...                                    ->     ...
//! if (p->link) ...                              if (*__at0) ...
//!
//! h = *(u16 *)h; h += base;              ->     h = *(u16 *)h; if ((u16)h & 0x10000) h = 0; h += base;
//! ```
//!
//! Why (old GCC): the target's `ldrh r5, [r5]; adds r5, r5, r3` (load into the handle's own register) needs the test,
//! which keeps combine from merging load and sum. But the test puts a label inside the resolve's arm; cse then no longer
//! follows the branch around the arm, and every address used on both sides is worked out again. So the test alone is far
//! worse (20 -> 2560, 75 -> 1625) and the locals alone change nothing: a search that takes one improving step at a time
//! finds neither. Together they leave register rows, which the fence solver settles (75 -> 160 -> 0 with
//! thumb_tested_member_own_local; GBA, old_agbcc -mthumb-interwork -O2).
//!
//! No JSON rule can carry this: which address texts stand on both sides, and whether one place reaches them all, is read
//! from the whole function, and the tests go into its helpers in the same child.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, re};
use super::statement_spans::{block_around, closed, statement_start, uses, word};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "resolve_dead_test_shared_addresses";
const MAX_LOCALS: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 644,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

type Edit = (usize, usize, String);

fn edited(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| (e.0, e.1));
    let (mut out, mut seen) = (String::with_capacity(text.len() + 200), 0);
    for (a, z, new) in edits {
        if a < seen {
            continue;
        }
        out.push_str(&text[seen..a]);
        out.push_str(&new);
        seen = z;
    }
    out + &text[seen..]
}

/// The function's body and those of the `static` helpers it names: `(the brace, the end)`.
fn bodies(source: &[char], clean: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let b = clean.as_bytes();
    let open = |a: usize, z: usize| (a..z).find(|&i| b[i] == b'{').map(|o| (o, z));
    let mut out: Vec<(usize, usize)> = open(start, end).into_iter().collect();
    let mut at = 0;
    while at < out.len() {
        let (from, to) = out[at];
        at += 1;
        let calls = finditer(&re(r"\b[A-Za-z_]\w*(?=\s*\()"), &cs(&clean[from..to]), 0, to - from);
        for m in calls {
            let name = &clean[from + m[0].unwrap()..from + m[1].unwrap()];
            let Some((a, z)) = find(source, &cs(name)).filter(|&(a, _)| a < start) else { continue };
            let Some(body) = open(a, z) else { continue };
            let head = &clean[clean[..body.0].rfind([';', '}']).map_or(0, |p| p + 1)..body.0];
            if (head.contains("static") || head.contains("inline")) && !out.contains(&body) {
                out.push(body);
            }
        }
    }
    out
}

/// The tests: after a halfword load over its own pointer, and between the load and the sum of one written as one.
fn tests(clean: &str, (open, end): (usize, usize)) -> Vec<Edit> {
    let part = cs(&clean[open..end]);
    let at = |i: Option<usize>| open + i.unwrap_or(0);
    let mut out = vec![];
    // `h = *(u16 *)h; h += b;` and `h = (T *)(u32)*h; h = (T *)((u32)h + b);`
    let staged = re(r"\b(\w+)\s*=\s*(?:\([\w\s*]+\)\s*)*\*\s*(?:\(\s*(?:const\s+)?(?:volatile\s+)?v?u16\s*\*\s*\)\s*)?\(?\s*\1\s*\)?\s*;(?=\s*\1\s*(?:\+=|=[^;]*\b\1\b[^;]*\+))");
    for m in finditer(&staged, &part, 0, part.len()) {
        let name = &clean[at(m[2])..at(m[3])];
        out.push((at(m[1]), at(m[1]), format!(" if ((u16)(u32){name} & 0x10000) {name} = 0;")));
    }
    // `h = (T *)(*h + b);`
    let whole = re(r"\b(\w+)\s*=\s*((?:\(\s*[\w\s*]+\)\s*)?)\(\s*(?:\(u32\)\s*)?\*\s*((?:\(\s*(?:const\s+)?(?:volatile\s+)?v?u16\s*\*\s*\)\s*)?)\1\s*\+\s*([\w>.\-]+)\s*\)\s*;");
    for m in finditer(&whole, &part, 0, part.len()) {
        let text = |n: usize| clean[at(m[2 * n])..at(m[2 * n + 1])].trim();
        let (name, cast, read, base) = (text(1), text(2), text(3), text(4));
        out.push((at(m[0]), at(m[1]), format!("{{ {name} = {cast}(u32)*{read}{name}; if ((u16)(u32){name} & 0x10000) {name} = 0; {name} = {cast}((u32){name} + {base}); }}")));
    }
    out
}

/// An address named once: the local's declaration, and the edits that set and use it.
struct Named {
    first: usize,
    uses: Vec<Edit>,
    set: Edit,
    declare: Option<Edit>,
}

fn addresses(clean: &str, (open, end): (usize, usize), taken: &mut usize) -> Vec<Named> {
    let b = clean.as_bytes();
    let part = cs(&clean[open..end]);
    let mut seen: Vec<String> = vec![];
    let mut out = vec![];
    let taking = re(r"(?<![\w)\]&])&\s*((?:\w+\s*->\s*)?[A-Za-z_]\w*)(?![\w\[(.]|\s*->)|\(u32\)\s*([A-Za-z_]\w*)(?![\w\[(.]|\s*->)");
    for m in finditer(&taking, &part, 0, part.len()) {
        let word_of = m[4].is_some();
        let (a, z) = if word_of { (m[4], m[5]) } else { (m[2], m[3]) };
        let what: String = clean[open + a.unwrap()..open + z.unwrap()].split_whitespace().collect();
        if seen.contains(&what) {
            continue;
        }
        seen.push(what.clone());
        let owner = what.split("->").next().unwrap_or("").to_string();
        let member = what.contains("->");
        // a plain global, not the function's own: its address is one the compiler loads
        let mut spots: Vec<(usize, usize, String)> = vec![];
        let place = format!("__at{taken}");
        if member {
            let field = &what[owner.len() + 2..];
            // the owner has to stay what it is
            if uses(b, &owner, open, end).iter().any(|&u| {
                let rest = clean[u + owner.len()..].trim_start();
                rest.starts_with('=') && !rest.starts_with("==") || rest.starts_with("++") || rest.starts_with("+=") || rest.starts_with("--") || rest.starts_with("-=")
            }) {
                continue;
            }
            for u in uses(b, &owner, open, end) {
                let rest = &clean[u + owner.len()..];
                let Some(tail) = rest.trim_start().strip_prefix("->").map(str::trim_start).filter(|t| t.starts_with(field) && !t.as_bytes().get(field.len()).is_some_and(|&c| word(c))) else { continue };
                let stop = clean.len() - tail.len() + field.len();
                spots.push((u, stop, String::new()));
            }
        } else {
            // a global: the address of one of the function's own names is no load, and a parameter's word is no address
            let head = clean[..open].rfind([';', '}']).map_or(0, |p| p + 1);
            let own = re(&format!(r"\b(?!return\b|else\b|goto\b)\w+[\s*]+(?:\w+\s*(?:=[^;]*)?,[\s*]*)*{what}\s*[;,=)\[]"));
            if own.search(&cs(&clean[head..end]), 0).is_some() {
                continue;
            }
            spots.extend(uses(b, &what, open, end).into_iter().map(|u| (u, u + what.len(), String::new())));
        }
        if spots.len() < 2 {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        for (u, stop, _) in &spots {
            let before = clean[..*u].trim_end();
            if word_of {
                // only the casts: the others may index the table
                if before.ends_with("(u32)") {
                    edits.push((before.len() - 5, *stop, place.clone()));
                }
            } else if before.ends_with('&') && !before.ends_with("&&") {
                edits.push((before.len() - 1, *stop, place.clone()));
            } else if !clean[*stop..].trim_start().starts_with(['[', '(']) {
                edits.push((*u, *stop, format!("(*{place})")));
            }
        }
        if edits.len() < 2 {
            continue;
        }
        // set before the first statement that uses it, in a block that holds the others
        let first = statement_start(b, edits[0].0);
        let Some((from, to)) = block_around(b, open, first) else { continue };
        let lead = clean[from..first].trim_end();
        if edits.last().unwrap().1 > to || lead.ends_with(')') || lead.ends_with("else") || lead.ends_with("do") || clean[..first].trim_end().ends_with(':') {
            continue;
        }
        // a `do`, `if` or loop head the first use stands in is the statement
        let kind = if word_of { "u32 ".to_string() } else { format!("__typeof__({what}) *") };
        let value = if word_of { format!("(u32){what}") } else { format!("&{what}") };
        let opening = clean[first..].split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
        let next = clean[first + opening.len()..].trim_start();
        let declares = !opening.is_empty() && !["return", "if", "do", "while", "for", "switch"].contains(&opening) && next.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '*');
        let (set, declare) = if declares {
            ((first, first, format!("{kind}{place} = {value}; ")), None)
        } else {
            ((first, first, format!("{place} = {value}; ")), Some((from, from, format!(" {kind}{place};"))))
        };
        *taken += 1;
        out.push(Named { first, uses: edits, set, declare });
        if out.len() == MAX_LOCALS {
            break;
        }
    }
    out.sort_by_key(|n| n.first);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    if !source.iter().all(char::is_ascii) {
        return vec![];
    }
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let bodies = bodies(source, &clean, start, end);
    if clean.contains("__at0") || bodies.iter().any(|&(a, z)| clean[a..z].contains('#')) {
        return vec![];
    }
    let mut dead: Vec<Edit> = bodies.iter().flat_map(|&b| tests(&clean, b)).collect();
    dead.sort_by_key(|e| e.0);
    dead.dedup();
    let resolves = !dead.is_empty() || bodies.iter().any(|&(a, z)| clean[a..z].contains("0x10000"));
    let mut taken = 0;
    let named: Vec<Named> = bodies.iter().flat_map(|&b| addresses(&clean, b, &mut taken)).collect();
    if !resolves || named.is_empty() {
        return vec![];
    }
    let with = |which: &[&Named], dead: &[Edit]| {
        let mut edits = dead.to_vec();
        for n in which {
            edits.extend(n.declare.clone());
            edits.push(n.set.clone());
            edits.extend(n.uses.iter().cloned());
        }
        (cs(FAMILY), cs(&edited(&text, edits)))
    };
    let all: Vec<&Named> = named.iter().collect();
    let mut out = vec![with(&all, &dead)];
    if named.len() > 1 {
        out.extend(named.iter().map(|n| with(&[n], &dead)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "resolve_dead_test_shared_addresses.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(c: &str) -> Vec<String> {
        variants(&cs(c), &cs("f")).into_iter().map(|(_, b)| b.iter().collect()).collect()
    }

    const BEFORE: &str = "static inline void *get(u16 **slot, u32 *bank) { u16 *h = *slot; u32 b = *bank; if (h) h = (u16 *)(*h + b); return h; }\ns32 f(Obj *p) {\n    Obj *o = get(&p->link, &gBank);\n    p->a = 1;\n    if (p->link) o->b = 2;\n    return 0;\n}\n";

    #[test]
    fn the_test_and_the_address_come_together() {
        let got = children(BEFORE);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("if (h) { h = (u16 *)(u32)*h; if ((u16)(u32)h & 0x10000) h = 0; h = (u16 *)((u32)h + b); } return h;"), "{}", got[0]);
        assert!(got[0].contains("    __typeof__(p->link) *__at0 = &p->link; Obj *o = get(__at0, &gBank);\n    p->a = 1;\n    if ((*__at0)) o->b = 2;"), "{}", got[0]);
    }

    #[test]
    fn statements_get_a_declaration_at_the_head_of_their_block() {
        let got = children("void f(u8 n) {\n    u32 e, b; u32 o;\n    e = (u32)n + (u32)b + (u32)n + (u32)b + (u32)gTable;\n    o = *(u32 *)e;\n    if (o) { o = *(u16 *)o; o += b; }\n    e = n * 2 + (u32)gTable;\n}\n");
        assert!(got[0].contains("{ u32 __at0;\n    u32 e, b; u32 o;\n    __at0 = (u32)gTable; e = (u32)n + (u32)b + (u32)n + (u32)b + __at0;"), "{}", got[0]);
        assert!(got[0].contains("o = *(u16 *)o; if ((u16)(u32)o & 0x10000) o = 0; o += b;"));
        assert!(got[0].contains("e = n * 2 + __at0;"));
    }

    #[test]
    fn nothing_shared_or_an_owner_that_moves_refuses() {
        assert!(children(&BEFORE.replace("if (p->link)", "if (p->other)")).is_empty());
        assert!(children(&BEFORE.replace("p->a = 1;", "p = p->next;")).is_empty());
        // no resolve in it at all
        assert!(children(&BEFORE.replace("*h + b", "h + b")).is_empty());
    }
}
