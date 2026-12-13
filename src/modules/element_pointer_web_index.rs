//! element_pointer_web_index: a pointer local set to an element of a local array (`entry = &entries[i];`) in several
//! places, each set read as `entry->member` (or passed on) until the next one, written as the element itself
//! (`entries[i].member`) in every such stretch, the sets dropped once nothing else reads them.
//!
//! The case (SN64 GCC 2.8.1, `-O2 -mfp64`, an 821-instruction N64 image-table loader, 2876 -> 1690 and 580 -> 70): a
//! loop over a record table whose switch arms each start with `entry = &entries[i];` and read the record through
//! `entry`. The target computes the record's address into the register the shift wrote (`sll $s0, $s5, 4; addu $s0,
//! $s0, $s7`), ours into another (`sll $v0, ...; addu $s0, $s7, $v0`): one `entry` set in every arm is one pseudo used in
//! many blocks (global.c's), while `entries[i].member` makes cse build the address in each block (a pseudo local-alloc
//! ties to the shift). In the second loop the element read through the loop's index left the loop body larger at loop.c
//! time (each block's address sum, before strength reduction made them one induction pointer), which kept loop.c from
//! hoisting the switch's jump-table address (`threshold * savings * lifetime >= insn_count`): the last rows of the
//! function's dispatch. `element_pointer_direct_index` covers a pointer set once to a global array's element with no
//! call before its last use; this covers a pointer set in several places to a local array's element, calls and all
//! (a local not taken by address cannot change in a call). Observed on one function.
use super::c_scan::{close, enclosing_block, header_before};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, rstrip, slice, slice_from, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "element_pointer_web_index",
    families: &["element_pointer_web_index"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "element_pointer_web_index";
const LIMIT: usize = 6;
const TYPES: &str = r"(?:const\s+|volatile\s+|unsigned\s+|signed\s+|struct\s+|union\s+)*(?:[su](?:8|16|32|64)|f32|f64|int|char|short|long|float|double|void|[A-Z]\w*)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// Any write to `name` in `text`: an assignment (plain or compound) or an increment.
fn modifies_at(text: &[char], name: &[char]) -> Option<usize> {
    let n = esc(name);
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{n}\b|--\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"))
        .search(text, 0)
        .map(|m| m[0].unwrap())
}

/// `name` is a parameter or a local of the function and its address is never taken.
fn private_local(clean: &[char], params: &[char], lo: usize, hi: usize, name: &[char]) -> bool {
    let n = esc(name);
    let body = slice(clean, lo, hi);
    if re(&format!(r"(?&)\s*{n}\b(?!\s*[\[.(]|\s*->)")).search(body, 0).is_some() {
        return false;
    }
    if re(&format!(r"(?<![\w.>]){n}\b")).search(params, 0).is_some() {
        return true;
    }
    re(&format!(r"(?:\A|[;{{}}])\s*{TYPES}\b[\s*]+(?:[^;(){{}}=]*[,\s*])?{n}\s*(?:\[[^\]]*\]\s*)?[,;]")).search(body, 0).is_some()
}

/// One stretch in which the pointer holds `&array[index]`: the set's span and the end of the stretch.
#[derive(Clone, Debug)]
struct Web {
    pointer: Text,
    array: Text,
    index: Text,
    set: (usize, usize),
    end: usize,
    uses: Vec<Edit>,
}

/// The innermost loop blocks (`for`/`while`/`do`) around `at`, as (opening, closing) pairs.
fn loops_around(clean: &[char], at: usize, lo: usize) -> Option<Vec<(usize, usize)>> {
    let header = re(r"^\s*(?:for|while|do)\b");
    let mut out = vec![];
    let mut block = enclosing_block(clean, at as isize, lo as isize)?;
    while block >= 0 {
        if header.search(&header_before(clean, block)?, 0).is_some() {
            out.push((block as usize, close(clean, block, &['{'], &['}'])?.max(0) as usize));
        }
        block = enclosing_block(clean, block, lo as isize)?;
    }
    Some(out)
}

/// The end of the stretch that starts after a set at `after`: the next write to the pointer, the array or the index,
/// a `case` of a switch opened before the set, a label some `goto` outside the stretch reaches, or the end of the block.
fn stretch_end(clean: &[char], lo: usize, hi: usize, after: usize, names: &[Text]) -> Option<usize> {
    let block = enclosing_block(clean, after as isize, lo as isize)?;
    let mut end = if block >= 0 { close(clean, block, &['{'], &['}'])? as usize } else { hi };
    let region = slice(clean, after, end);
    for n in names {
        if let Some(at) = modifies_at(region, n) {
            end = end.min(after + at);
        }
    }
    // statement labels: `case`, `default` and goto labels, each where a statement can start
    let label = re(&format!(r"\b(case\b[^:;{{}}]*|default\s*|{IDENT}\s*):(?!:)"));
    for m in label.find_all(slice(clean, after, end)) {
        let at = after + m[0].unwrap();
        if at >= end {
            break;
        }
        let prior = rstrip(slice(clean, lo, at));
        if !prior.last().map_or(true, |c| ";{}:".contains(*c)) {
            continue;
        }
        let word: String = st(group(slice(clean, after, end), &m, 1)).trim().to_string();
        let is_case = word.starts_with("case") && (word.len() == 4 || !word.as_bytes()[4].is_ascii_alphanumeric() && word.as_bytes()[4] != b'_');
        if !is_case && word != "default" {
            let n = esc(&cs(&word));
            let gotos: Vec<usize> = re(&format!(r"\bgoto\s+{n}\s*;")).find_all(slice(clean, lo, hi)).iter().map(|g| lo + g[0].unwrap()).collect();
            if gotos.iter().all(|&g| g > after && g < at) {
                continue;
            }
            end = end.min(at);
            break;
        }
        // a case label stays inside the stretch only when its switch opened after the set
        let owner = enclosing_block(clean, at as isize, lo as isize)?;
        if owner >= 0 && owner as usize > after && re(r"^\s*switch\b").search(&header_before(clean, owner)?, 0).is_some() {
            continue;
        }
        end = end.min(at);
        break;
    }
    Some(end)
}

fn webs(clean: &[char], lo: usize, hi: usize, params: &[char]) -> Option<Vec<Web>> {
    let set = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*&\s*({IDENT})\s*\[\s*({IDENT}|\d+)\s*\]\s*;"));
    let body = slice(clean, lo, hi).to_vec();
    let mut out = vec![];
    for hit in set.find_all(&body) {
        let (pointer, array, index) = (group(&body, &hit, 1).to_vec(), group(&body, &hit, 2).to_vec(), group(&body, &hit, 3).to_vec());
        if pointer == array || pointer == index || array == index {
            continue;
        }
        let p = esc(&pointer);
        if re(&format!(r"\*\s*{p}\s*[;,]")).search(&body, 0).is_none() {
            continue;
        }
        if !private_local(clean, params, lo, hi, &array) {
            continue;
        }
        if !index.iter().all(|c| c.is_ascii_digit()) && !private_local(clean, params, lo, hi, &index) {
            continue;
        }
        let (start, after) = (lo + hit[0].unwrap(), lo + hit[1].unwrap());
        let names = vec![pointer.clone(), array.clone(), index.clone()];
        let end = stretch_end(clean, lo, hi, after, &names)?;
        let mut uses: Vec<Edit> = vec![];
        let element = format!("{}[{}]", st(&array), st(&index));
        for m in re(&format!(r"(?<![\w.>]){p}\b")).find_all(slice(clean, after, end)) {
            let u = after + m[0].unwrap();
            let rest = slice_from(clean, u + pointer.len());
            if let Some(a) = re(r"^\s*->\s*").search(rest, 0) {
                uses.push((u, u + pointer.len() + a[1].unwrap(), cs(&format!("{element}."))));
                continue;
            }
            let before = rstrip(slice(clean, lo, u));
            if before.last() == Some(&'*') {
                // `*p`; after a name, `)` or `]` the `*` would multiply, which a pointer cannot
                let star = lo + before.len() - 1;
                let prior = rstrip(slice(clean, lo, star));
                if !prior.last().map_or(false, |c| c.is_alphanumeric() || *c == '_' || *c == ')' || *c == ']') {
                    uses.push((star, u + pointer.len(), cs(&element)));
                    continue;
                }
            }
            let bare = before.last().map_or(false, |c| *c == '(' || *c == ',') && re(r"^\s*[,)]").search(rest, 0).is_some();
            uses.push((u, u + pointer.len(), cs(&if bare { format!("&{element}") } else { format!("(&{element})") })));
        }
        if uses.is_empty() {
            continue;
        }
        out.push(Web { pointer, array, index, set: (start, after), end, uses });
    }
    Some(out)
}

/// Whether a rewritten set can go: no read of the pointer left that its value could reach.
fn droppable(clean: &[char], lo: usize, hi: usize, web: &Web, left: &[usize]) -> Option<bool> {
    let p = esc(&web.pointer);
    let next = re(&format!(r"(?<![\w.>]){p}\b")).find_all(slice(clean, web.end, hi)).first().map(|m| web.end + m[0].unwrap());
    if let Some(n) = next {
        if left.contains(&n) && re(&format!(r"^{p}\s*=(?!=)")).search(slice_from(clean, n), 0).is_none() {
            return Some(false);
        }
    }
    for (open, shut) in loops_around(clean, web.set.0, lo)? {
        if left.iter().any(|&u| u > open && u < web.set.0 && u < shut) {
            return Some(false);
        }
    }
    Some(true)
}

fn line_span(source: &[char], start: usize, stop: usize) -> (usize, usize) {
    let first = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |q| q + 1);
    let last = source[stop..].iter().position(|&c| c == '\n').map_or(source.len(), |q| q + stop + 1);
    if slice(source, first, start).iter().all(|c| c.is_whitespace()) && slice(source, stop, last).iter().all(|c| c.is_whitespace()) {
        (first, last)
    } else {
        (start, stop)
    }
}

fn rewrite(source: &[char], clean: &[char], lo: usize, hi: usize, all: &[Web], chosen: &[usize]) -> Option<Text> {
    let mut edits: Vec<Edit> = vec![];
    for &k in chosen {
        edits.extend(all[k].uses.iter().cloned());
    }
    let mut pointers: Vec<Text> = chosen.iter().map(|&k| all[k].pointer.clone()).collect();
    pointers.dedup();
    for pointer in &pointers {
        let p = esc(pointer);
        let rewritten: Vec<usize> = edits.iter().map(|e| e.0).collect();
        let sets: Vec<usize> = chosen.iter().filter(|&&k| &all[k].pointer == pointer).map(|&k| all[k].set.0).collect();
        // every occurrence of the pointer left after the rewrite (sets of this pointer we rewrote count as left too)
        let left: Vec<usize> = re(&format!(r"(?<![\w.>]){p}\b"))
            .find_all(slice(clean, lo, hi))
            .iter()
            .map(|m| lo + m[0].unwrap())
            .filter(|u| !rewritten.contains(u) && !edits.iter().any(|e| e.0 < *u && *u < e.1))
            .collect();
        let mut dropped = vec![];
        for &k in chosen {
            let web = &all[k];
            if &web.pointer != pointer {
                continue;
            }
            let others: Vec<usize> = left.iter().copied().filter(|u| !sets.contains(u)).collect();
            if droppable(clean, lo, hi, web, &others)? {
                let (a, b) = line_span(source, web.set.0, web.set.1);
                edits.push((a, b, vec![]));
                dropped.push(web.set.0);
            }
        }
        // the declaration goes when only it is left
        let rest: Vec<usize> = left.iter().copied().filter(|u| !dropped.contains(u)).collect();
        if rest.len() == 1 {
            let d = rest[0];
            let decl = re(&format!(r"(?:\A|[;{{}}])\s*{TYPES}[\s*]+\*\s*{p}\s*;")).search(slice(clean, lo, hi), 0);
            if let Some(m) = decl {
                let (s, e) = (lo + m[0].unwrap(), lo + m[1].unwrap());
                if s <= d && d < e {
                    let s = s + slice(clean, s, e).iter().position(|c| !";{} \t\n".contains(*c)).unwrap_or(0);
                    let (a, b) = line_span(source, s, e);
                    edits.push((a, b, vec![]));
                }
            }
        }
    }
    let text = edit(source, &edits);
    (text != source).then_some(text)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let open = clean[..part.opening].iter().rposition(|&c| c == '(').unwrap_or(0);
    let shut = clean[..part.opening].iter().rposition(|&c| c == ')').unwrap_or(open);
    let params = slice(clean, open, shut).to_vec();
    let Some(all) = webs(clean, lo, hi, &params) else { return vec![] };
    if all.is_empty() {
        return vec![];
    }
    let mut groups: Vec<Vec<usize>> = vec![(0..all.len()).collect()];
    let mut keys: Vec<(Text, Text, Text)> = vec![];
    for w in &all {
        let key = (w.pointer.clone(), w.array.clone(), w.index.clone());
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    if keys.len() > 1 {
        for key in &keys {
            groups.push((0..all.len()).filter(|&k| (all[k].pointer.clone(), all[k].array.clone(), all[k].index.clone()) == *key).collect());
        }
    }
    if all.len() > 1 {
        groups.extend((0..all.len()).map(|k| vec![k]));
    }
    let mut out: Vec<(String, Text)> = vec![];
    for chosen in groups {
        if let Some(text) = rewrite(source, clean, lo, hi, &all, &chosen) {
            if !out.iter().any(|(_, t)| *t == text) {
                out.push((FAMILY.to_string(), text));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_pointer_web_index.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const ARMS: &str = "void f(Rec *entries, s32 n) {\n    u32 i;\n    Rec *entry;\n\n    for (i = 0; i < n; i++) {\n        switch (g(i)) {\n        case 1:\n            entry = &entries[i];\n            entry->type = 1;\n            h(entry, 2);\n            entry->size = k();\n            break;\n        case 2:\n            entry = &entries[i];\n            entry->type = 2;\n            m((u8 *)entry);\n            break;\n        }\n    }\n}\n";

    #[test]
    fn every_arm_reads_the_element_and_the_pointer_goes() {
        let k = kids(ARMS);
        assert!(!k.is_empty());
        let all = &k[0];
        assert!(!all.contains("entry"), "{all}");
        assert!(all.contains("            entries[i].type = 1;\n            h(&entries[i], 2);\n            entries[i].size = k();\n"), "{all}");
        assert!(all.contains("            entries[i].type = 2;\n            m((u8 *)(&entries[i]));\n"), "{all}");
        // one arm alone keeps the other's set and the declaration
        assert!(k.iter().any(|c| c.contains("entries[i].type = 1;") && c.contains("entry->type = 2;") && c.contains("    Rec *entry;\n")), "{k:?}");
    }

    #[test]
    fn a_stretch_ends_where_the_index_changes() {
        let src = "void f(Rec *entries, s32 n) {\n    s32 i;\n    Rec *entry;\n\n    i = 0;\n    entry = &entries[i];\n    entry->a = 1;\n    i++;\n    entry->b = 2;\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("    entry = &entries[i];\n    entries[i].a = 1;\n    i++;\n    entry->b = 2;\n"), "{}", k[0]);
    }

    #[test]
    fn a_loop_reading_the_pointer_before_its_set_keeps_the_set() {
        let src = "void f(Rec *entries, s32 n) {\n    s32 i;\n    Rec *entry;\n\n    entry = entries;\n    for (i = 0; i < n; i++) {\n        g(entry->a);\n        entry = &entries[i];\n        entry->b = 2;\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("        g(entry->a);\n        entry = &entries[i];\n        entries[i].b = 2;\n"), "{}", k[0]);
    }

    #[test]
    fn an_inner_switch_and_its_label_stay_in_the_stretch() {
        let src = "void f(Rec *entries, s32 n) {\n    u32 i;\n    Rec *entry;\n\n    for (i = 0; i < n; i++) {\n        entry = &entries[i];\n        switch (entry->type) {\n        case 1:\n            entry->type = 0;\n            goto common;\n        case 2:\n            entry->type = 2;\n        common:\n            g(entry);\n            switch (k()) {\n            case 3: h(entry); break;\n            }\n            break;\n        }\n        entry->index = -1;\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(!k[0].contains("entry"), "{}", k[0]);
        assert!(k[0].contains("            case 3: h(&entries[i]); break;\n") && k[0].contains("        entries[i].index = -1;\n"), "{}", k[0]);
    }

    #[test]
    fn a_global_index_or_one_taken_by_address_is_left_alone() {
        assert!(kids("void f(Rec *entries) {\n    Rec *entry;\n\n    entry = &entries[gIndex];\n    entry->a = g();\n}\n").is_empty());
        assert!(kids("void f(Rec *entries) {\n    s32 i;\n    Rec *entry;\n\n    h(&i);\n    entry = &entries[i];\n    entry->a = g();\n}\n").is_empty());
    }

    #[test]
    fn a_case_label_of_the_outer_switch_ends_the_stretch() {
        let src = "void f(Rec *entries, s32 n) {\n    s32 i;\n    Rec *entry;\n\n    switch (n) {\n    case 1:\n        entry = &entries[i];\n        entry->a = 1;\n    case 2:\n        entry->b = 2;\n        break;\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("        entry = &entries[i];\n        entries[i].a = 1;\n    case 2:\n        entry->b = 2;\n"), "{}", k[0]);
    }
}
