//! global_head_base_local: a list walked from a global head, whose loop passes the head's address minus a constant
//! (`(u8 *)&gList - 4`, the list record that holds the head at +4), written with the head's address in a local.
//!
//! m2c and a plain rewrite write the argument as `(u8 *)&gList - 4` inside the loop. GCC 2.7.2 folds that to the
//! constant `gList - 4` (another symbol to the linker: `lui/addiu %hi(D_..F0)`) and builds it apart from the head read,
//! so the loop gets two address builds. The game read the head through a pointer to it and took the record address from
//! that pointer once, before the loop: `lui a0, %hi(gList); addiu a0, a0, %lo(gList); lw s0, 0(a0); ...; addiu s1, a0,
//! -4`, the loop then reloading the head by its symbol. A KMC GCC 2.7.2 `-O2 -g` scene teardown with eight such lists
//! (8 lists x 3 rows, 2455 -> 1460 with one local per list, docs/learnings/function/scene-teardown-list-heads.md in
//! decompdecomp) needed it for every list; each list gets its own base local (one shared local is allocated to one
//! register for all eight lists, where the game's lists use the register each loop leaves free).
//!
//! The shape: `node = G; if (node ...) { ... (u8 *)&G - K ... }` becomes `head = &G; node = *head; if (node ...) {
//! base = (u8 *)head - K; ... base ... }`, with `T **head; u8 *base;` declared at the top. Only byte casts (`u8 *`,
//! `s8 *`, `char *`) are rewritten: an uncast `&G - K` steps by G's type and is another address.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_head_base_local",
    families: &["global_head_base_local"],
    needs: &["source", "name"],
    order: 176,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "global_head_base_local";
const LIMIT: usize = 8;

/// One list loop to rewrite: the head read `node = G;` (span), the `{` of the `if` block, the byte offsets of every
/// `(u8 *)&G - K` inside the block, and the declarations it needs.
struct Site {
    read: (usize, usize),
    indent: Text,
    node: Text,
    global: Text,
    node_type: Text,
    block_open: usize,
    offsets: Vec<(usize, usize)>,
    constant: Text,
}

/// The pointer type a local is declared with (`ChainNode *node;` -> `ChainNode *`), when it is one plain declaration.
fn pointer_type(clean: &[char], from: usize, to: usize, name: &[char]) -> Option<Text> {
    let n: String = escape(name).iter().collect();
    let decl = re(&format!(r"(?<=[;{{}}])\s*(?P<type>(?:(?:struct|union)\s+)?{IDENT})\s*(?P<stars>\*+)\s*{n}\s*;"));
    let found = finditer(&decl, clean, from, to);
    if found.len() != 1 {
        return None;
    }
    let m = &found[0];
    let mut t = group(clean, m, decl.names["type"]).to_vec();
    t.push(' ');
    t.extend_from_slice(group(clean, m, decl.names["stars"]));
    Some(t)
}

fn sites(part: &super::integer_repair_support::View) -> Vec<Site> {
    let clean = &part.clean;
    let read = re(&format!(r"(?<=[;{{}}])(?P<lead>\s*?)(?P<indent>[ \t]*)(?P<node>{IDENT})\s*=\s*(?P<global>{IDENT})\s*(?P<semi>;)\s*if\s*\("));
    let (gi, gn, gg) = (read.names["indent"], read.names["node"], read.names["global"]);
    let mut out = vec![];
    for m in finditer(&read, clean, part.opening + 1, part.end) {
        let node = group(clean, &m, gn).to_vec();
        let global = group(clean, &m, gg).to_vec();
        if node == global {
            continue;
        }
        let paren = m[0].unwrap() + group(clean, &m, 0).len() - 1;
        let Some(after) = close(clean, paren, '(', ')') else { continue };
        let condition: String = clean[paren + 1..after - 1].iter().collect();
        let nname: String = node.iter().collect();
        let plain = condition.split_whitespace().collect::<String>();
        if plain != nname && plain != format!("{nname}!=NULL") && plain != format!("{nname}!=0") {
            continue;
        }
        let mut open = after;
        while open < part.end && clean[open].is_whitespace() {
            open += 1;
        }
        if clean.get(open) != Some(&'{') {
            continue;
        }
        let Some(block_end) = close(clean, open, '{', '}') else { continue };
        let block: String = clean[open..block_end].iter().collect();
        if !(block.contains("do") || block.contains("while")) {
            continue;
        }
        let g: String = escape(&global).iter().collect();
        let use_re = re(&format!(r"\(\s*(?:u8|s8|char|unsigned\s+char|signed\s+char)\s*\*\s*\)\s*&\s*{g}\b\s*-\s*(?P<k>0[xX][0-9a-fA-F]+|[1-9]\d*)"));
        let uses = finditer(&use_re, clean, open, block_end);
        if uses.is_empty() {
            continue;
        }
        let constants: Vec<Text> = uses.iter().map(|u| group(clean, u, use_re.names["k"]).to_vec()).collect();
        if constants.iter().any(|c| *c != constants[0]) {
            continue;
        }
        // Every other mention of the global's address inside the block stays as it is; a write to the head pointer
        // itself (`&G` assigned elsewhere) is fine, the local only names the address.
        let Some(node_type) = pointer_type(clean, part.opening + 1, part.end, &node) else { continue };
        out.push(Site {
            read: (span(&m, gn).0, span(&m, read.names["semi"]).1),
            indent: group(clean, &m, gi).to_vec(),
            node,
            global,
            node_type,
            block_open: open,
            offsets: uses.iter().map(|u| (u[0].unwrap(), u[1].unwrap())).collect(),
            constant: constants[0].clone(),
        });
    }
    out
}

fn fresh(clean: &[char], stem: &str, taken: &mut Vec<String>) -> String {
    let text: String = clean.iter().collect();
    let mut n = taken.len() + 1;
    loop {
        let candidate = format!("{stem}{n}");
        if !re(&format!(r"\b{candidate}\b")).search(&cs(&text), 0).is_some() && !taken.contains(&candidate) {
            taken.push(candidate.clone());
            return candidate;
        }
        n += 1;
    }
}

/// The source with the chosen sites rewritten, one head and one base local per site.
fn rewrite(source: &[char], part: &super::integer_repair_support::View, chosen: &[&Site]) -> Text {
    let mut taken: Vec<String> = vec![];
    let mut changes: Vec<(usize, usize, Text)> = vec![];
    let mut declarations = String::new();
    for site in chosen {
        let head = fresh(&part.clean, "list_head", &mut taken);
        let base = fresh(&part.clean, "list_base", &mut taken);
        let node_type: String = site.node_type.iter().collect();
        declarations.push_str(&format!("\n    {node_type}*{head};\n    u8 *{base};"));
        let indent: String = site.indent.iter().collect();
        let node: String = site.node.iter().collect();
        let global: String = site.global.iter().collect();
        changes.push((site.read.0, site.read.1, cs(&format!("{head} = &{global};\n{indent}{node} = *{head};"))));
        let constant: String = site.constant.iter().collect();
        changes.push((site.block_open + 1, site.block_open + 1, cs(&format!("\n{indent}    {base} = (u8 *){head} - {constant};"))));
        for &(s, e) in &site.offsets {
            changes.push((s, e, cs(&base)));
        }
    }
    changes.push((part.opening + 1, part.opening + 1, cs(&declarations)));
    edit(source, &changes)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let found = sites(&part);
    let mut out: Vec<(Text, Text)> = vec![];
    if found.len() > 1 {
        let all: Vec<&Site> = found.iter().collect();
        out.push((cs(FAMILY), rewrite(source, &part, &all)));
    }
    for site in found.iter().take(LIMIT) {
        let item = (cs(FAMILY), rewrite(source, &part, &[site]));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out.retain(|(_, t)| t != source);
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_head_base_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "\
typedef struct Node { struct Node *next; int pad; void *data; } Node;
extern Node *gListA;
extern Node *gListB;
void releaseHead(void *list, void *data);
void heapFree(void *p);
void f(void) {
    Node *node;

    node = gListA;
    if (node != NULL) {
        do {
            heapFree(node->data);
            releaseHead((u8 *)&gListA - 4, node->data);
            node = gListA;
        } while (node != NULL);
    }
    node = gListB;
    if (node != NULL) {
        do {
            releaseHead((u8 *)&gListB - 4, node->data);
            node = gListB;
        } while (node != NULL);
    }
}
";

    fn texts(v: &[(Text, Text)]) -> Vec<String> {
        v.iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn reads_each_head_through_a_local_and_takes_the_record_from_it() {
        let v = texts(&variants(&cs(SOURCE), &cs("f")));
        // both lists at once first, then each alone
        assert_eq!(v.len(), 3);
        let all = &v[0];
        assert!(all.contains("Node **list_head1;\n    u8 *list_base2;"), "{all}");
        assert!(all.contains("list_head1 = &gListA;\n    node = *list_head1;\n    if (node != NULL) {\n        list_base2 = (u8 *)list_head1 - 4;"), "{all}");
        assert!(all.contains("releaseHead(list_base2, node->data);"), "{all}");
        assert!(all.contains("list_head3 = &gListB;"), "{all}");
        assert!(all.contains("releaseHead(list_base4, node->data);"), "{all}");
        assert!(!all.contains("&gListA - 4") && !all.contains("&gListB - 4"));
        // the reload inside the loop keeps reading the symbol
        assert!(all.contains("node = gListA;\n        } while"));
        assert!(v[1].contains("&gListB - 4") && !v[1].contains("&gListA - 4"));
        assert!(v[2].contains("&gListA - 4") && !v[2].contains("&gListB - 4"));
    }

    #[test]
    fn leaves_an_uncast_offset_alone() {
        // `&gListA - 4` steps by four `Node *`: another address
        let src = SOURCE.replace("(u8 *)&gListA - 4", "&gListA - 4").replace("(u8 *)&gListB - 4", "&gListB - 4");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn needs_the_head_read_before_the_guard() {
        let src = SOURCE.replace("    node = gListA;\n    if", "    if").replace("    node = gListB;\n    if", "    if");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
