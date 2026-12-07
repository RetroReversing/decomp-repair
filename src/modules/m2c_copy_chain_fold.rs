//! m2c's copy chain of one value, folded back into the one local it copies.
//!
//! m2c names every register a value passes through: a call's result `t` is copied into the result register's local
//! (`r = t;`), into the stack slot it is saved in across a call (`sp24 = t;`) and back (`r = sp24;`). A function that
//! kept one pointer in one variable reads as three locals, and under IDO each declared local costs a stack slot and
//! its own allocation, so the copies move registers and the frame. Found on an N64 IDO 7.1 object constructor
//! (a call that returns an object, a guarded init call and a vtable call, then `return`): folding `r` and `sp24`
//! into `t` took it 20 -> 5, and the vtable sum's operand order (`commute_factor`) to 0. No existing family made the
//! fold: the allocation families only reorder or split locals.
//!
//! A local `A` is an alias of a root local `X` when every assignment to `A` is a plain copy statement `A = Y;` whose
//! `Y` is `X` or another alias, `X` is assigned exactly once (not a copy), neither has its address taken, and both
//! are declared with the same type. Then every alias always holds `X`'s value, and the rewrite (copy statements and
//! the aliases' declarations deleted, every alias read as `X`) is the same program. One child folds every alias of a
//! root; with more than one alias, one child per alias as well.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_copy_chain_fold",
    families: &["m2c_copy_chain_fold"],
    needs: &["source", "name"],
    order: 150,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_copy_chain_fold";
const KEYWORDS: &[&str] = &[
    "return", "goto", "break", "continue", "case", "default", "if", "else", "while", "for", "do", "switch", "sizeof",
    "static", "extern", "typedef",
];

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(ident_char)
}

/// The byte range of `name`'s body, braces included: the first `name(...)` followed by `{`.
fn body_span(src: &str, name: &str) -> Option<(usize, usize)> {
    let bytes = src.as_bytes();
    let mut from = 0;
    while let Some(off) = src[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if at > 0 && ident_char(bytes[at - 1] as char) {
            continue;
        }
        let rest = &src[at + name.len()..];
        let trimmed = rest.trim_start();
        if !trimmed.starts_with('(') {
            continue;
        }
        let open_paren = src.len() - trimmed.len();
        let mut depth = 0i32;
        let mut close = None;
        for (i, c) in src[open_paren..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open_paren + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close = close?;
        let after = src[close + 1..].trim_start();
        if !after.starts_with('{') {
            continue;
        }
        let open = src.len() - after.len();
        let mut depth = 0i32;
        for (i, c) in src[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((open, open + i + 1));
                    }
                }
                _ => {}
            }
        }
        return None;
    }
    None
}

/// Every whole-word occurrence of `word` in `text` (byte offsets).
fn occurrences(text: &str, word: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(off) = text[from..].find(word) {
        let at = from + off;
        from = at + word.len();
        let before = at > 0 && ident_char(bytes[at - 1] as char);
        let after = at + word.len() < bytes.len() && ident_char(bytes[at + word.len()] as char);
        // A member name (`p->word`, `s.word`) is not the local.
        let member = text[..at].trim_end().ends_with("->") || text[..at].trim_end().ends_with('.');
        if !before && !after && !member {
            out.push(at);
        }
    }
    out
}

/// How an occurrence of a local is used: written (assigned, stepped), address taken, or read.
#[derive(PartialEq)]
enum Use {
    Write,
    Address,
    Read,
}

fn use_at(text: &str, at: usize, len: usize) -> Use {
    let before = text[..at].trim_end();
    let after = text[at + len..].trim_start();
    // `&p[i]` and `&p->f` take the address of what `p` points at, not of `p`.
    let postfix = after.starts_with('[') || after.starts_with("->") || after.starts_with('.');
    if before.ends_with('&') && !before.ends_with("&&") && !postfix {
        return Use::Address;
    }
    if before.ends_with("++") || before.ends_with("--") || after.starts_with("++") || after.starts_with("--") {
        return Use::Write;
    }
    let ops = ["=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];
    if ops.iter().any(|op| after.starts_with(op)) && !after.starts_with("==") {
        return Use::Write;
    }
    Use::Read
}

struct Decl {
    line: usize,
    ty: String,
}

/// A line declaring one local without an initializer: `T *name;`.
fn declaration(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let t = t.strip_suffix(';')?.trim_end();
    if t.contains(['=', '(', ')', ',', '[', '{', '}']) {
        return None;
    }
    let first = t.split_whitespace().next()?;
    if KEYWORDS.contains(&first) {
        return None;
    }
    let split = t.rfind(|c: char| !ident_char(c))?;
    let name = &t[split + 1..];
    let ty: String = t[..=split].split_whitespace().collect::<Vec<_>>().join(" ").replace(" *", "*");
    if !is_ident(name) || ty.is_empty() || !ty.chars().any(ident_char) {
        return None;
    }
    Some((name.to_string(), ty))
}

/// A plain copy statement `a = b;` between two identifiers.
fn copy_statement(line: &str) -> Option<(String, String)> {
    let t = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = t.split_once('=')?;
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    if rhs.starts_with('=') || !is_ident(lhs) || !is_ident(rhs) {
        return None;
    }
    Some((lhs.to_string(), rhs.to_string()))
}

fn fold(lines: &[&str], decls: &std::collections::BTreeMap<String, Decl>, root: &str, aliases: &[String]) -> String {
    let mut out = vec![];
    for (index, line) in lines.iter().enumerate() {
        if aliases.iter().any(|a| decls[a].line == index) {
            continue;
        }
        if let Some((lhs, rhs)) = copy_statement(line) {
            if aliases.contains(&lhs) && (rhs == root || aliases.contains(&rhs)) {
                continue;
            }
        }
        let mut text = line.to_string();
        for alias in aliases {
            let mut next = String::new();
            let mut last = 0;
            for at in occurrences(&text, alias) {
                next.push_str(&text[last..at]);
                next.push_str(root);
                last = at + alias.len();
            }
            next.push_str(&text[last..]);
            text = next;
        }
        out.push(text);
    }
    out.join("\n")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some((open, close)) = body_span(&src, &name) else { return vec![] };
    let body = &src[open..close];
    let lines: Vec<&str> = body.split('\n').collect();

    let mut decls = std::collections::BTreeMap::new();
    for (index, line) in lines.iter().enumerate() {
        if let Some((local, ty)) = declaration(line) {
            decls.entry(local).or_insert(Decl { line: index, ty });
        }
    }
    // Each local's writes: the line of each, and whether it is a copy from another local.
    let mut writes: std::collections::BTreeMap<String, Vec<(usize, Option<String>)>> = Default::default();
    let mut address: std::collections::BTreeSet<String> = Default::default();
    for (index, line) in lines.iter().enumerate() {
        let copy = copy_statement(line);
        for local in decls.keys() {
            for at in occurrences(line, local) {
                match use_at(line, at, local.len()) {
                    Use::Address => {
                        address.insert(local.clone());
                    }
                    Use::Write => {
                        let from = copy
                            .as_ref()
                            .filter(|(lhs, rhs)| lhs == local && decls.contains_key(rhs))
                            .map(|(_, rhs)| rhs.clone());
                        writes.entry(local.clone()).or_default().push((index, from));
                    }
                    Use::Read => {}
                }
            }
        }
    }

    let mut out = vec![];
    for (root, decl) in &decls {
        let root_writes = writes.get(root).map(Vec::as_slice).unwrap_or(&[]);
        if address.contains(root) || root_writes.len() != 1 || root_writes[0].1.is_some() {
            continue;
        }
        let defined = root_writes[0].0;
        let mut aliases: Vec<String> = vec![];
        loop {
            let before = aliases.len();
            for (local, other) in &decls {
                if local == root || aliases.contains(local) || address.contains(local) || other.ty != decl.ty {
                    continue;
                }
                let Some(ws) = writes.get(local) else { continue };
                let ok = ws.iter().all(|(line, from)| {
                    *line > defined
                        && from.as_ref().is_some_and(|f| f == root || aliases.contains(f))
                });
                if ok {
                    aliases.push(local.clone());
                }
            }
            if aliases.len() == before {
                break;
            }
        }
        if aliases.is_empty() {
            continue;
        }
        let mut sets = vec![aliases.clone()];
        if aliases.len() > 1 {
            // A single alias is foldable alone only when its copies read the root itself.
            for alias in &aliases {
                if writes[alias].iter().all(|(_, from)| from.as_deref() == Some(root.as_str())) {
                    sets.push(vec![alias.clone()]);
                }
            }
        }
        for set in sets {
            let next = format!("{}{}{}", &src[..open], fold(&lines, &decls, root, &set), &src[close..]);
            if next != src {
                out.push((cs(FAMILY), cs(&next)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_copy_chain_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "u8 *f(s32 arg0, s32 arg1) {
    u8 *sp24;
    u8 *temp_v0;
    u8 *var_a2;

    temp_v0 = g(arg0 + 0x6600, 0x12);
    var_a2 = temp_v0;
    if (temp_v0 != NULL) {
        sp24 = temp_v0;
        h(temp_v0, arg1);
        sp24->unk1B4 = 1;
        k(&sp24[sp24->unk78] + 0x50);
        var_a2 = sp24;
    }
    return var_a2;
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn folds_the_whole_chain_into_the_root() {
        let all = texts(DRAFT);
        let want = "u8 *f(s32 arg0, s32 arg1) {
    u8 *temp_v0;

    temp_v0 = g(arg0 + 0x6600, 0x12);
    if (temp_v0 != NULL) {
        h(temp_v0, arg1);
        temp_v0->unk1B4 = 1;
        k(&temp_v0[temp_v0->unk78] + 0x50);
    }
    return temp_v0;
}
";
        assert!(all.iter().any(|t| t == want), "{all:#?}");
    }

    #[test]
    fn leaves_a_local_with_its_own_value() {
        let src = DRAFT.replace("        var_a2 = sp24;\n", "        var_a2 = sp24;\n        var_a2 = var_a2 + 1;\n");
        let all = texts(&src);
        assert!(all.iter().all(|t| t.contains("var_a2")), "{all:#?}");
    }

    #[test]
    fn leaves_an_address_taken_alias() {
        let src = DRAFT.replace("        h(temp_v0, arg1);\n", "        h(&sp24, arg1);\n");
        let all = texts(&src);
        assert!(all.iter().all(|t| t.contains("sp24")), "{all:#?}");
    }
}
