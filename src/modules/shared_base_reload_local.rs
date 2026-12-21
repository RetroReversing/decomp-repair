//! Rust-only repair: a pointer field that several statements each load again as the base of an address
//! (`c->items[i].r = 0x64; c->items[i].g = 0xFF;`, or m2c's `M2C_FIELD(((i * 0x34) + M2C_FIELD(c, s32 *, 8)), ...)`)
//! read into one function-scope local before each of those statements instead:
//!
//! ```text
//! if (i == c->sel) {                              if (i == c->sel) {
//!     c->items[i].r = 0x64;                           base = c->items; base[i].r = 0x64;
//! } else {                                 ->     } else {
//!     p = &c->items[i];                               base = c->items; p = &base[i];
//! ```
//!
//! The loads stay where they were, so the instructions do not change; only their registers can. Written in place, each
//! load is a pseudo of one basic block, and GCC's `local-alloc.c` ties it to the sum it dies in: load and sum share a
//! register, and their joined reference count is allocated before a value read through the sum (`$v0` for the sum, `$v1`
//! for the flags). One local set in several blocks is a global pseudo, so local-alloc has nothing to tie: the sum's own
//! count is lower than the flags', the flags take `$v0` and the sum `$v1`, and `global.c` then gives the loads `$v0`.
//!
//! Case: a 48-instruction N64 menu-colour loop (SN GCC 2.7.2 build 0004, `-G0 -mips3 -O2`), 25 -> 0. Its only rows were
//! the five registers above, and the dumps show the shared local as the one global pseudo and the sum block-local. Two
//! sites alone stay at 20, so every child does all the sites of an expression at once.
//!
//! Children, for each expression loaded at two or more sites in two or more blocks: every site through the local; and
//! the same with a pointer local that names one such sum (`p = &base[i];`) written out where it is read.
use std::collections::BTreeMap;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shared_base_reload_local",
    families: &["shared_base_reload_local"],
    needs: &["source", "name", "header"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shared_base_reload_local";
const LIMIT: usize = 6;

/// One simple statement `clean[start..end]` (`end` past its `;`), the `{` it sits in, and whether it is the unbraced
/// body of an `if`, `else` or loop.
#[derive(Clone, Copy)]
struct Statement {
    start: usize,
    end: usize,
    block: usize,
    bare: bool,
}

struct Site {
    statement: Statement,
    /// The load's spans in the statement.
    loads: Vec<(usize, usize)>,
}

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_space(clean: &[char], mut at: usize, end: usize) -> usize {
    while at < end && clean[at].is_whitespace() {
        at += 1;
    }
    at
}

fn word(clean: &[char], at: usize, end: usize) -> String {
    clean[at..end].iter().take_while(|c| is_word(**c)).collect()
}

/// Every simple statement of `clean[lo..hi]`, in text order. `None` when the text is not plain statements.
fn statements(clean: &[char], opening: usize, hi: usize) -> Option<Vec<Statement>> {
    let mut out = vec![];
    let mut blocks = vec![opening];
    let mut at = opening + 1;
    let mut bare = false;
    loop {
        at = skip_space(clean, at, hi);
        if at >= hi {
            return Some(out);
        }
        match clean[at] {
            '{' => {
                blocks.push(at);
                bare = false;
                at += 1;
                continue;
            }
            '}' => {
                blocks.pop();
                if blocks.is_empty() {
                    return None;
                }
                bare = false;
                at += 1;
                continue;
            }
            _ => {}
        }
        let head = word(clean, at, hi);
        match head.as_str() {
            "if" | "while" | "for" | "switch" => {
                let open = skip_space(clean, at + head.len(), hi);
                if clean.get(open) != Some(&'(') {
                    return None;
                }
                at = close_paren(clean, open)?;
                bare = true;
                continue;
            }
            "else" | "do" => {
                at += head.len();
                bare = true;
                continue;
            }
            "case" | "default" => {
                at = (at..hi).find(|&i| clean[i] == ':')? + 1;
                bare = false;
                continue;
            }
            _ => {}
        }
        if !head.is_empty() {
            let colon = skip_space(clean, at + head.len(), hi);
            if clean.get(colon) == Some(&':') {
                at = colon + 1;
                bare = false;
                continue;
            }
        }
        let mut depth = 0usize;
        let mut end = at;
        loop {
            match clean.get(end) {
                None | Some('{') | Some('}') => return None,
                Some('(') | Some('[') => depth += 1,
                Some(')') | Some(']') => depth = depth.checked_sub(1)?,
                Some(';') if depth == 0 => break,
                _ => {}
            }
            end += 1;
            if end >= hi {
                return None;
            }
        }
        out.push(Statement { start: at, end: end + 1, block: *blocks.last()?, bare });
        bare = false;
        at = end + 1;
    }
}

/// The one pointer type `member` is declared with in `texts` (`T *member;`), as `T *`; `None` when it is not declared,
/// or declared with different types.
fn member_type(texts: &[&[char]], member: &str) -> Option<String> {
    let declared = re(&format!(r"[;{{,]\s*((?:(?:struct|union|unsigned|signed)\s+)?{IDENT})\s*(\*+)\s*{member}\s*;"));
    let mut found: Option<String> = None;
    for one in texts {
        for hit in finditer(&declared, one, 0, one.len()) {
            let kind = text(group(one, &hit, 1)).split_whitespace().collect::<Vec<_>>().join(" ");
            let kind = format!("{kind} {}", text(group(one, &hit, 2)));
            if found.as_ref().is_some_and(|before| *before != kind) {
                return None;
            }
            found = Some(kind);
        }
    }
    found
}

/// Every field load through a plain name in `clean[lo..hi]`: its span and the loaded value's type.
fn loads(clean: &[char], lo: usize, hi: usize, texts: &[&[char]]) -> Vec<(usize, usize, String)> {
    let number = r"(?:0[xX][0-9a-fA-F]+|\d+)";
    let kind = format!(r"((?:(?:struct|union|unsigned|signed)\s+)?{IDENT}(?:\s*\*)*?)\s*\*");
    let mut out: Vec<(usize, usize, String)> = vec![];
    let macro_read = re(&format!(r"\bM2C_FIELD\(\s*{IDENT}\s*,\s*{kind}\s*,\s*{number}\s*\)"));
    let byte = r"\(\s*(?:s8|u8|char)\s*\*\s*\)";
    let cast_read = re(&format!(
        r"\*\s*\(\s*{kind}\s*\)\s*\(\s*{byte}\s*(?:{IDENT}|\(\s*{IDENT}\s*\))\s*\+\s*{number}\s*\)"
    ));
    for shape in [&macro_read, &cast_read] {
        for hit in finditer(shape, clean, lo, hi) {
            let (a, b) = span(&hit, 0);
            let kind = text(group(clean, &hit, 1)).split_whitespace().collect::<Vec<_>>().join(" ");
            // A narrow load is a value, not an address.
            if kind.ends_with('*') || matches!(kind.as_str(), "s32" | "u32" | "int" | "unsigned int" | "M2C_UNK" | "M2C_UNK32") {
                out.push((a, b, kind));
            }
        }
    }
    let member_read = re(&format!(r"\b{IDENT}\s*->\s*({IDENT})\b"));
    for hit in finditer(&member_read, clean, lo, hi) {
        let (a, b) = span(&hit, 0);
        let before = clean[lo..a].iter().rev().find(|c| !c.is_whitespace());
        if matches!(before, Some('.') | Some('>')) {
            continue;
        }
        if let Some(kind) = member_type(texts, &text(group(clean, &hit, 1))) {
            out.push((a, b, kind));
        }
    }
    out.sort();
    out
}

/// Whether the value at `clean[a..b]` is the base of an address in its statement: indexed, or a term of a sum that is
/// (once its parentheses are passed).
fn is_base(clean: &[char], statement: Statement, a: usize, b: usize) -> bool {
    let (mut a, mut b) = (a, b);
    loop {
        let before = (statement.start..a).rev().find(|&i| !clean[i].is_whitespace());
        let after = (b..statement.end).find(|&i| !clean[i].is_whitespace());
        let left = before.map(|i| clean[i]);
        let right = after.map(|i| clean[i]);
        if right == Some('[') || right == Some('+') || left == Some('+') {
            // `x++` and `x += y` are not sums.
            let next = after.and_then(|i| clean.get(i + 1));
            return right != Some('+') || !matches!(next, Some('+') | Some('='));
        }
        if left != Some('(') || right != Some(')') {
            return false;
        }
        a = before.unwrap();
        b = after.unwrap() + 1;
    }
}

/// Whether reading a field ahead of this statement is the same program: nothing in it runs before the load that could
/// store to memory, and the load is not conditional.
fn plain(clean: &[char], statement: Statement) -> bool {
    let body = text(&clean[statement.start..statement.end]);
    let assigns = re(r"(?<![=!<>])=(?!=)");
    if finditer(&assigns, clean, statement.start, statement.end).len() != 1
        || ["&&", "||", "?", "++", "--"].iter().any(|word| body.contains(word))
        || matches!(word(clean, statement.start, statement.end).as_str(), "return" | "goto")
    {
        return false;
    }
    // A declaration's initializer: no statement may come before it.
    if re(&format!(r"^{IDENT}(?:\s+{IDENT})*(?:\s+|\s*\*[\s*]*){IDENT}\s*(?:=|\[)")).search(&cs(&body), 0).is_some() {
        return false;
    }
    let call = re(&format!(r"({IDENT})\s*\("));
    finditer(&call, clean, statement.start, statement.end)
        .iter()
        .all(|hit| matches!(text(group(clean, hit, 1)).as_str(), "M2C_FIELD" | "sizeof"))
}

fn squeezed(chars: &[char]) -> String {
    chars.iter().filter(|c| !c.is_whitespace()).collect()
}

fn mentions(clean: &[char], lo: usize, hi: usize, name: &str) -> Vec<(usize, usize)> {
    finditer(&re(&format!(r"(?<![\w.])(?<!->){name}\b")), clean, lo, hi).iter().map(|hit| span(hit, 0)).collect()
}

fn site_edits(source: &[char], site: &Site, local: &str, expression: &str) -> Vec<Edit> {
    let Statement { start, end, bare, .. } = site.statement;
    let brace = if bare { "{ " } else { "" };
    let mut out: Vec<Edit> = vec![(start, start, cs(&format!("{brace}{local} = {expression}; ")))];
    out.extend(site.loads.iter().map(|&(a, b)| (a, b, cs(local))));
    if bare {
        out.push((end, end, cs(" }")));
    }
    debug_assert!(end <= source.len());
    out
}

/// The edits that write out a pointer local a site sets (`p = <sum>;`), when that is its only assignment and every read
/// of it comes before the shared local, or anything the sum reads, is set again.
fn written_out(clean: &[char], source: &[char], sites: &[Site], at: usize, end: usize, opening: usize, local: &str, expression: &str)
    -> Option<Vec<Edit>> {
    let Statement { start, end: stop, bare, .. } = sites[at].statement;
    if bare {
        return None;
    }
    let shape = re(&format!(r"^({IDENT})\s*=(?!=)\s*"));
    let hit = shape.search(&clean[start..stop], 0)?;
    let pointer = text(group(&clean[start..stop], &hit, 1));
    let value = start + hit[1]?;
    let all = mentions(clean, opening, end, &pointer);
    let assigned = re(&format!(r"(?<![\w.])(?<!->)(?:{pointer}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|{pointer}\s*(?:\+\+|--)|(?:\+\+|--|(?&))\s*{pointer}\b)"));
    if finditer(&assigned, clean, opening, end).len() != 1 {
        return None;
    }
    let next = sites.get(at + 1).map_or(end, |site| site.statement.start);
    let reads: Vec<(usize, usize)> = all.iter().copied().filter(|&(a, _)| a >= stop).collect();
    // One mention is its declaration, one its assignment; the rest must follow the sum in this stretch.
    if reads.is_empty() || reads.len() + 2 != all.len() || reads.iter().any(|&(_, b)| b > next) {
        return None;
    }
    let last = reads.last()?.1;
    for name in finditer(&re(IDENT), clean, value, stop) {
        let name = text(group(clean, &name, 0));
        let set = re(&format!(r"(?<![\w.])(?<!->)(?:{name}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|{name}\s*(?:\+\+|--)|(?:\+\+|--)\s*{name}\b)"));
        if !finditer(&set, clean, stop, last).is_empty() {
            return None;
        }
    }
    let mut sum = String::new();
    let mut from = value;
    for &(a, b) in &sites[at].loads {
        sum.push_str(&text(&source[from..a]));
        sum.push_str(local);
        from = b;
    }
    sum.push_str(text(&source[from..stop - 1]).trim_end());
    let mut out: Vec<Edit> = vec![(start, stop, cs(&format!("{local} = {expression};")))];
    out.extend(reads.iter().map(|&(a, b)| (a, b, cs(&format!("({sum})")))));
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    // `part.end` takes the line end after the closing brace with it.
    let Some(end) = close(clean, part.opening, '{', '}').map(|past| past - 1) else {
        return vec![];
    };
    let Some(list) = statements(clean, part.opening, end) else {
        return vec![];
    };
    let texts = [&clean[..], header];
    let mut groups: BTreeMap<(String, String), Vec<Site>> = BTreeMap::new();
    for statement in list {
        if !plain(clean, statement) {
            continue;
        }
        let mut here: BTreeMap<(String, String), Vec<(usize, usize)>> = BTreeMap::new();
        for (a, b, kind) in loads(clean, statement.start, statement.end, &texts) {
            if is_base(clean, statement, a, b) {
                here.entry((squeezed(&clean[a..b]), kind)).or_default().push((a, b));
            }
        }
        for (key, loads) in here {
            groups.entry(key).or_default().push(Site { statement, loads });
        }
    }
    let mut local = "shared_base".to_string();
    while !finditer(&re(&format!(r"\b{local}\b")), clean, 0, clean.len()).is_empty() {
        local.push('_');
    }
    // A backward jump could reach a read of the pointer with another base in the shared local.
    let jumps = !finditer(&re(r"\bgoto\b"), clean, part.opening, end).is_empty();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for ((_, kind), sites) in &groups {
        if sites.iter().all(|site| site.statement.block == sites[0].statement.block && !site.statement.bare) {
            continue;
        }
        let (a, b) = sites[0].loads[0];
        let expression = text(&source[a..b]);
        let space = if kind.ends_with('*') { "" } else { " " };
        let declaration: Edit = (part.opening + 1, part.opening + 1, cs(&format!("\n    {kind}{space}{local};")));
        let each: Vec<Vec<Edit>> = sites.iter().map(|site| site_edits(source, site, &local, &expression)).collect();
        let mut children = vec![each.clone()];
        if !jumps {
            for at in 0..sites.len() {
                if let Some(edits) = written_out(clean, source, sites, at, end, part.opening, &local, &expression) {
                    let mut child = each.clone();
                    child[at] = edits;
                    children.push(child);
                }
            }
        }
        for child in children {
            if out.len() == LIMIT {
                return out;
            }
            let mut edits = vec![declaration.clone()];
            edits.extend(child.into_iter().flatten());
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_base_reload_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(header)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn m2c_field_bases_share_one_local() {
        let out = run(
            "void f(void *arg0) {
    s32 i;
    void *p;
    if (i == M2C_FIELD(arg0, s16 *, 6)) {
        M2C_FIELD(((i * 0x34) + M2C_FIELD(arg0, s32 *, 8)), s8 *, 0x20) = 0x64;
    } else {
        p = (i * 0x34) + M2C_FIELD(arg0, s32 *, 8);
        M2C_FIELD(p, s8 *, 0x20) = 0;
        if (M2C_FIELD(p, u16 *, 0) & 1) {
            M2C_FIELD(((i * 0x34) + M2C_FIELD(arg0, s32 *, 8)), s8 *, 0x21) = 0x5A;
        }
    }
}
",
            "",
        );
        assert_eq!(out.len(), 2);
        let load = "shared_base = M2C_FIELD(arg0, s32 *, 8);";
        for child in &out {
            assert!(child.contains("{\n    s32 shared_base;\n    s32 i;"), "{child}");
            assert_eq!(child.matches(load).count(), 3, "{child}");
            assert_eq!(child.matches("M2C_FIELD(arg0, s32 *, 8)").count(), 3, "{child}");
            assert!(child.contains(&format!("{load} M2C_FIELD(((i * 0x34) + shared_base), s8 *, 0x20) = 0x64;")), "{child}");
        }
        assert!(out[0].contains(&format!("{load} p = (i * 0x34) + shared_base;")), "{}", out[0]);
        assert!(out[1].contains("M2C_FIELD(((i * 0x34) + shared_base), u16 *, 0) & 1"), "{}", out[1]);
        assert!(!out[1].contains("p = "), "{}", out[1]);
    }

    const RECORDS: &str = "typedef struct { u16 flags; u8 r; } It;\ntypedef struct { s16 n; It *it; } Ctx;\n";

    #[test]
    fn member_bases_take_the_declared_type_and_unbraced_arms_get_braces() {
        let body = "void f(Ctx *c, s32 i) {\n    if (i)\n        c->it[i].r = 1;\n    else\n        c->it[i].r = 2;\n    c->it[i].flags = 0;\n}\n";
        let want = "    It *shared_base;\n    if (i)\n        { shared_base = c->it; shared_base[i].r = 1; }\n    else\n        \
                    { shared_base = c->it; shared_base[i].r = 2; }\n    shared_base = c->it; shared_base[i].flags = 0;\n";
        for out in [run(&format!("{RECORDS}{body}"), ""), run(body, RECORDS)] {
            assert_eq!(out.len(), 1);
            assert!(out[0].contains(want), "{}", out[0]);
        }
    }

    #[test]
    fn leaves_what_it_cannot_move() {
        let f = |body: &str| run(&format!("{RECORDS}void f(Ctx *c, s32 i) {{ {body} }}\n"), "");
        // One block only: the shared local would stay a block-local value.
        assert!(f("c->it[i].r = 1; c->it[i].r = 2;").is_empty());
        // The call may store to the field first.
        assert!(f("if (i) { c->it[i].r = g(); } else { c->it[i].r = g(); }").is_empty());
        // The load is conditional.
        assert!(f("if (i) { i = i && c->it[i].r; } else { i = i ? c->it[i].r : 0; }").is_empty());
        // Not the base of an address.
        assert!(f("if (i) { i = c->it; } else { i = c->it; }").is_empty());
        // Unknown member type.
        assert!(f("if (i) { c->other[i].r = 1; } else { c->other[i].r = 2; }").is_empty());
        // Initializers stay with their declarations.
        assert!(f("if (i) { u8 *p = c->it + i; } else { It * p = c->it + i; }").is_empty());
    }

    #[test]
    fn a_pointer_read_after_the_next_load_is_not_written_out() {
        let out = run(
            &format!("{RECORDS}void f(Ctx *c, s32 i) {{ It *p; if (i) {{ p = &c->it[i]; c->it[i].r = 1; p->r = 2; }} else {{ c->it[i].r = 2; }} }}\n"),
            "",
        );
        assert_eq!(out.len(), 1);
    }
}
