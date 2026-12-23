//! Rust-only repair: the rest of a loop's block after it works out a key (`u8 key = (o->x ^ o->y) >> 5; ...`), written as a
//! `static inline` helper that takes the key and the locals the rest reads.
//!
//! A bucket insert in a fill loop (`slot = free[used++]; e = &entries[slot]; ... e->next = map[key]; map[key] = slot;`)
//! was a helper of its own in the game. Inlined, its parameters are pseudos set before the run, so old_agbcc forms
//! `(g + 0x40C) + slot` where the run in place gives `(slot + g) + 0x40C`, and the key stays live to the map's access. In a
//! 56-instruction GBA function (old_agbcc -mthumb-interwork -O2) the helper alone left 870 where it was, because the
//! library's earlier steps had spelled the elements as pointers; with them back as subscripts (`*(g->free + n)` as
//! `g->free[n]`, `u8 *m = g->map + key` read as `*m` as `g->map[key]`) it gave 0. The subscripts without the helper: 1675.
//!
//! Same program: the run goes to the end of the block that declares the key, it writes none of the locals it takes and
//! takes no address of one, and it leaves only at its end.
//!
//! Why no JSON rule: the parameters are the outer locals the run reads, with their declared types.
//! `repeated_run_helper` wants the run written twice.
//!
//! Children, per key: the helper with the elements as subscripts, then the run as it stands.
use super::integer_repair_support::{edit, view, IDENT};
use super::member_array_decay_index::array_member;
use super::pattern_repairs::{close, finditer, group, re, splice, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_arm_keyed_helper",
    families: &["loop_arm_keyed_helper"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_arm_keyed_helper";
const HELPER: &str = "repair_keyed_run";
const SITES: usize = 3;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn word(name: &str) -> String {
    format!(r"(?<![\w.])(?<!->){}\b", s(&escape(&cs(name))))
}

/// Whether `name` itself is written or has its address taken (`&name->m` is an address inside what it points at).
fn written(t: &[char], name: &str) -> bool {
    let n = s(&escape(&cs(name)));
    re(&format!(
        r"(?<![\w.>*]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b(?!\s*(?:->|\[|\.))|(?<![\w.>]){n}\s*(?:\+\+|--)|(?<!&)&\s*\(*\s*{n}\b(?!\s*(?:->|\[|\.))"
    ))
    .search(t, 0)
    .is_some()
}

const TYPE: &str = r"(?:(?:struct|union|unsigned|signed|const)\s+)*[A-Za-z_]\w*(?:\s*\*+\s*|\s+)";

/// The names the function declares, with their types: its parameters and its locals (`None`: declared twice, or as
/// something a parameter can't be written like).
fn declared(clean: &[char], from: usize, opening: usize, end: usize) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = vec![];
    let pattern = re(&format!(r"(?<=[;{{}}(,])\s*({TYPE})({IDENT})\s*([;=,)\[])"));
    let head = clean[from..opening].iter().position(|&c| c == '(').map_or(opening, |i| from + i);
    // a declarator and the next one share the character between them
    let mut at = head;
    while let Some(m) = pattern.search(&clean[..end], at) {
        at = m[5].unwrap();
        let kind = s(group(clean, &m, 1)).split_whitespace().collect::<Vec<_>>().join(" ");
        let first = kind.split([' ', '*']).next().unwrap_or("");
        let closes = s(group(clean, &m, 3));
        let parameter = m[0].unwrap() < opening;
        if matches!(first, "return" | "goto" | "else" | "case" | "sizeof" | "do") || !parameter && matches!(closes.as_str(), ")") {
            continue;
        }
        let name = s(group(clean, &m, 2));
        let kind = (closes != "[" && (parameter || closes != ",")).then_some(kind);
        match out.iter_mut().find(|d| d.0 == name) {
            Some(known) => known.1 = None,
            None => out.push((name, kind)),
        }
    }
    out
}

/// The run with its elements written as subscripts.
fn subscripts(run: &[char], clean: &[char]) -> Text {
    let chain = format!(r"{IDENT}(?:\s*(?:->|\.)\s*{IDENT})*");
    let mut text = run.to_vec();
    // `{ T *m = P + k; .. *m .. }`
    let local = re(&format!(r"\{{\s*({TYPE})({IDENT})\s*=\s*({chain})\s*\+\s*({IDENT})\s*;"));
    for m in finditer(&local, run, 0, run.len()).iter().rev() {
        let Some(end) = close(&text, m[0].unwrap(), '{', '}') else { continue };
        let (name, base, index) = (s(group(run, m, 2)), s(group(run, m, 3)), s(group(run, m, 4)));
        let from = m[1].unwrap();
        let member = base.rsplit(['>', '.']).next().unwrap_or("").trim().to_string();
        let root: String = base.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if !s(group(run, m, 1)).contains('*') || member != base && !array_member(clean, &member) {
            continue;
        }
        if [&name, &root, &index].iter().any(|n| written(&text[from..end], n)) {
            continue;
        }
        let uses = finditer(&re(&word(&name)), &text, from, end);
        let reads = finditer(&re(&format!(r"(?<![\w)\]*])\s*(\*\s*{}\b)(?!\s*(?:\[|->|\.|\())", s(&escape(&cs(&name))))), &text, from, end);
        if uses.is_empty() || uses.len() != reads.len() {
            continue;
        }
        let mut edits: Vec<Edit> = reads.iter().map(|r| (r[2].unwrap(), r[3].unwrap(), cs(&format!("{base}[{index}]")))).collect();
        edits.push((m[2].unwrap(), from, vec![]));
        text = edit(&text, &edits);
    }
    // `*(P + e)`
    let sum = re(&format!(r"(?<![\w)\]*])(\s*)\*\s*\(\s*({chain})\s*\+\s*([^();,]+?)\s*\)(?!\s*(?:\[|->|\.|\())"));
    let edits: Vec<Edit> = finditer(&sum, &text, 0, text.len())
        .iter()
        // `(T *) + 1` never starts with a name, and `*(a + b)` where `a` is the number is the same element
        .map(|m| (m[3].unwrap(), m[1].unwrap(), cs(&format!("{}[{}]", s(group(&text, m, 2)), s(group(&text, m, 3))))))
        .collect();
    splice(text, &edits)
}

/// Whether a loop that can run twice holds `at`.
fn looped(clean: &[char], opening: usize, at: usize) -> bool {
    let once = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    finditer(&re(r"\b(?:for|while|do)\b"), clean, opening, at).iter().any(|m| {
        let mut brace = m[1].unwrap();
        while brace < at && clean[brace].is_whitespace() {
            brace += 1;
        }
        let head = clean[brace] == '(';
        if head {
            let Some(shut) = close(clean, brace, '(', ')') else { return false };
            brace = shut + clean[shut..].iter().take_while(|c| c.is_whitespace()).count();
        }
        clean.get(brace) == Some(&'{') && brace < at && close(clean, brace, '{', '}').is_some_and(|end| end > at && (head || once.match_at(clean, end).is_none()))
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((start, _)) = super::csource::find(source, name) else { return vec![] };
    let clean = &part.clean;
    if s(clean).contains(HELPER) {
        return vec![];
    }
    let names = declared(clean, start, part.opening, part.end);
    let key = re(&format!(r"(?<=[;{{}}])\s*(?:u8|s8|u16|s16|u32|s32|int)\s+({IDENT})\s*=(?!=)[^;{{}}]*;"));
    let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut sites = 0;
    let mut taken = 0;
    for m in finditer(&key, clean, part.opening, part.end) {
        let (from, key) = (m[1].unwrap(), s(group(clean, &m, 1)));
        // the first key of a block speaks for it
        if from < taken || sites == SITES || !looped(clean, part.opening, from) {
            continue;
        }
        let mut depth = 0i64;
        let Some(end) = (from..part.end).find(|&i| {
            depth += (clean[i] == '{') as i64 - (clean[i] == '}') as i64;
            depth < 0
        }) else { continue };
        let run = &clean[from..end];
        // three statements, one of them a store: a shorter tail is an expression, not a helper
        if run.iter().filter(|&&c| c == ';').count() < 3 || clean[from..end] != source[from..end] || !s(run).contains(&key) {
            continue;
        }
        if re(r"\b(?:return|break|continue|goto|case|default|static|asm|__asm__)\b").search(run, 0).is_some() {
            continue;
        }
        let read: Vec<&(String, Option<String>)> = names.iter().filter(|d| re(&word(&d.0)).search(run, 0).is_some()).collect();
        let inside = |n: &str| re(&format!(r"(?<=[;{{}}])\s*{TYPE}{}\s*[;=]", s(&escape(&cs(n))))).search(&clean[from - 1..end], 0).is_some();
        let outer: Vec<&(String, Option<String>)> = read.into_iter().filter(|d| !inside(&d.0)).collect();
        if outer.iter().any(|d| d.1.is_none() || written(run, &d.0)) || !outer.iter().any(|d| d.0 == key) {
            continue;
        }
        // the records first, then the key, then the counters
        let rank = |d: &(String, Option<String>)| if d.1.as_ref().unwrap().ends_with('*') { 0 } else { 1 + (d.0 != key) as i32 };
        let mut outer = outer;
        outer.sort_by_key(|d| rank(d));
        let parameters: Vec<String> = outer
            .iter()
            .map(|d| {
                let kind = d.1.as_ref().unwrap();
                format!("{kind}{}{}", if kind.ends_with('*') { "" } else { " " }, d.0)
            })
            .collect();
        let arguments: Vec<&str> = outer.iter().map(|d| d.0.as_str()).collect();
        let tail = run.iter().rposition(|c| !c.is_whitespace()).map_or(0, |i| i + 1);
        let lead = run.iter().take_while(|c| c.is_whitespace()).count();
        let mut write = |text: &[char]| {
            let helper = format!("static inline void {HELPER}({}) {{{}\n}}\n", parameters.join(", "), s(text));
            let call = format!("{HELPER}({});", arguments.join(", "));
            let child = edit(source, &[(line, line, cs(&helper)), (from + lead, from + tail, cs(&call))]);
            if !out.iter().any(|(_, t)| *t == child) {
                out.push((cs(FAMILY), child));
            }
        };
        write(&subscripts(&run[..tail], clean));
        write(&run[..tail]);
        sites += 1;
        taken = end;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_arm_keyed_helper.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect()
    }

    const HEAD: &str = "typedef struct { u8 next; } Entry;\ntypedef struct { Entry entries[4]; u8 free[4]; u8 map[8]; u8 *ext; u8 used; } Grid;\n";
    const BODY: &str = "void f(Grid *g, s32 *v) {\n    u32 i;\n    for (i = 0; i < 4; i++) {\n        if (v[i] != 0) {\n            u8 key = v[i] >> 5;\n            u8 slot = *(g->free + g->used++);\n            Entry *e = &g->entries[slot];\n            { u8 *m = g->map + key; e->next = *m; *m = slot; }\n            h(i);\n        }\n    }\n}\n";

    #[test]
    fn the_run_after_the_key_becomes_a_helper() {
        let out = run(&format!("{HEAD}{BODY}"));
        assert_eq!(out.len(), 2);
        let helper = "static inline void repair_keyed_run(Grid *g, u8 key, u32 i) {\n            u8 slot = g->free[g->used++];\n            Entry *e = &g->entries[slot];\n            {  e->next = g->map[key]; g->map[key] = slot; }\n            h(i);\n}\n";
        let body = "            u8 key = v[i] >> 5;\n            repair_keyed_run(g, key, i);\n        }\n";
        assert!(out[0].starts_with(&format!("{HEAD}{helper}void f")), "{}", out[0]);
        assert!(out[0].contains(body), "{}", out[0]);
        assert!(out[1].contains("u8 slot = *(g->free + g->used++);") && out[1].contains("e->next = *m; *m = slot;") && out[1].contains(body));
    }

    #[test]
    fn a_pointer_member_keeps_its_local() {
        let out = run(&format!("{HEAD}{}", BODY.replace("g->map + key", "g->ext + key")));
        assert!(out[0].contains("u8 *m = g->ext + key;"), "{}", out[0]);
    }

    #[test]
    fn a_run_that_writes_or_leaves_is_left() {
        for (from, to) in [
            ("h(i);", "i = 3;"),
            ("h(i);", "v++;"),
            ("h(i);", "h(&i);"),
            ("h(i);", "if (i) { break; }"),
            ("h(i);", "return;"),
            ("for (i = 0; i < 4; i++) {", "{"),
            ("    u32 i;\n", "    u32 i;\n    s32 arr[2];\n    arr[0] = 0;\n    { s32 i; }\n"),
        ] {
            let src = format!("{HEAD}{}", BODY.replace(from, to));
            assert!(run(&src).is_empty(), "{to}: {:?}", run(&src));
        }
    }
}
