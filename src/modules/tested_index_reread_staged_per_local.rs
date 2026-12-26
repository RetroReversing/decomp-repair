//! Rust-only repair: an index read in a test and again as the call's argument, staged in each local that is free.
//!
//! `if (nodes[p[i].node].dirty) { f(m, p[i].node, ..); }` reads the member twice; the target loads it once into a
//! temporary and copies it to the argument register (`lhu $t4, ..; ..; move $a1, $t4`). Staged in a local the function
//! already has, `k = p[i].node; if (nodes[k].dirty) { f(m, k, ..); }` gives that, but which local decides: on an N64
//! model drawing routine (SN GCC 2.8.1 -O2) the counter of a later loop gives 0 and every other free local 55 to 851,
//! the before 155. So there is one child for each integer local declared at the head of the function that is free at
//! the site: the site never names it, and wherever control goes afterwards it is assigned before it is read
//! (`rules::set_before_next_read`, the rule guard of that name).
//!
//! A rule cannot do this: `spare_local` lends a site the first free local only, and a rule's sites take their text
//! once, so a rule has no child per local.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::rules::{expand, set_before_next_read};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "tested_index_reread_staged_per_local",
    families: &["tested_index_reread_staged_per_local"],
    needs: &["source", "name", "asm"],
    order: 141,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "tested_index_reread_staged_per_local";
const MAX_CHILDREN: usize = 6;

/// The integer locals declared at the head of the body, without an initializer: `s32 i, j, k;`.
fn head_locals(clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let line = re(r"[ \t]*(?:s32|u32|int|unsigned int)[ \t]+([A-Za-z_]\w*(?:[ \t]*,[ \t]*[A-Za-z_]\w*)*)[ \t]*;[ \t]*");
    let mut at = opening + 1;
    while at < end {
        let stop = clean[at..end].iter().position(|&c| c == '\n').map_or(end, |i| at + i);
        let text = &clean[at..stop];
        if text.iter().all(|c| c.is_whitespace()) {
            at = stop + 1;
            continue;
        }
        match line.match_at(text, 0) {
            Some(m) if m[1] == Some(text.len()) => {
                let names: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
                out.extend(names.split(',').map(|n| cs(n.trim())));
            }
            // another declaration: a type word, then declarators
            _ if re(r"[ \t]*(?:(?:const|unsigned|signed|struct|volatile|static|register)[ \t]+)*[A-Za-z_]\w*[ \t*]+[A-Za-z_][^;{}()]*;[ \t]*$").match_at(text, 0).is_some() => {}
            _ => break,
        }
        at = stop + 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    // The target copies a loaded temporary to an argument register.
    let code = super::rules::asm_code(asm);
    if re_m(r"^(?:move \$a[0-3], \$[tv]\d|addu \$a[0-3], \$[tv]\d, \$zero)$").search(&code, 0).is_none() {
        return vec![];
    }
    let clean = &part.clean;
    let locals = head_locals(clean, part.opening, part.end);
    if locals.is_empty() {
        return vec![];
    }
    let site = re_m(&expand(
        r"^(?P<lead>[ \t]*)if \((?P<pre>[A-Za-z_](?:[\w.]|->)*\[)(?P<x>(?=\w+(?:->|\.|\[))[A-Za-z_](?:[\w.\[\]]|->)*)\](?P<post>(?:[\w.]|->)*)\) \{(?P<ws>\s*)(?P<call>@IDENT@\((?:[^;{}]*, )?)(?P=x)(?P<rest>[,)])",
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&site, clean, part.opening, part.end) {
        let (start, stop) = (m[0].unwrap(), m[1].unwrap());
        let group = |k: usize| -> String { clean[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect() };
        let (lead, pre, x, post, ws, call, rest) = (group(1), group(2), group(3), group(4), group(5), group(6), group(7));
        for local in &locals {
            let n: String = local.iter().collect();
            let word = re(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"));
            let address = re(&format!(r"(?&)\s*\(?\s*{n}(?!\w)"));
            if word.search(&clean[start..stop], 0).is_some()
                || address.search(&clean[part.opening..part.end], 0).is_some()
                || !set_before_next_read(clean, part.opening, part.end, (start, stop), local)
            {
                continue;
            }
            let text = format!("{lead}{n} = {x};\n{lead}if ({pre}{n}]{post}) {{{ws}{call}{n}{rest}");
            let edits: Vec<Edit> = vec![(start, stop, cs(&text))];
            out.push((cs(FAMILY), edit(source, &edits)));
            if out.len() >= MAX_CHILDREN {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tested_index_reread_staged_per_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "\
void g(Model *m, s32 a) {
    s32 i, j, k;
    s32 used;
    u16 *idx;

    used = a + 1;
    for (i = 0; i < m->count; i++) {
        if (m->nodes[m->parts[i].node].dirty) {
            draw(m, m->parts[i].node, a);
        }
    }
    for (k = 0; k < 4; k++) {
        for (j = 0; j < 3; j++) {
            touch(m, j, k);
        }
    }
    done(used);
}
";

    const ASM: &str = "lhu $t4, 0x4($v0)\nsll $v1, $t4, 3\nbeqz $v0, .L1\nmove $a1, $t4\njal draw\n";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("g"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn one_child_for_each_free_local() {
        let out = run(SOURCE, ASM);
        // `i` is the loop's own counter and `used` is read later: only `j` and `k` are free.
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("        j = m->parts[i].node;\n        if (m->nodes[j].dirty) {\n            draw(m, j, a);\n"), "{}", out[0]);
        assert!(out[1].contains("        k = m->parts[i].node;\n        if (m->nodes[k].dirty) {\n            draw(m, k, a);\n"), "{}", out[1]);
    }

    #[test]
    fn declines_without_the_copy_or_the_second_read() {
        assert!(run(SOURCE, "lhu $a1, 0x4($v0)\njal draw\n").is_empty());
        assert!(run(&SOURCE.replace("draw(m, m->parts[i].node, a);", "draw(m, i, a);"), ASM).is_empty());
        // No local is free: both counters are read after the loop before they are set.
        let busy = SOURCE.replace("    for (k = 0; k < 4; k++) {\n        for (j = 0; j < 3; j++) {", "    {\n        {").replace("    done(used);", "    done(used + j + k);");
        assert!(run(&busy, ASM).is_empty());
    }
}
