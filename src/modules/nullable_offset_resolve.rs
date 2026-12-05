//! Rust-only repair: a pointer that is rebased only when it is not null (`p = table; if (p != NULL) { p = *p + base; }`,
//! also with the sum staged in two casts, or in a second integer local m2c seeded with the base), written as a small
//! `static inline` helper called with the table and the base: `p = resolve_entry(table, base);`.
//!
//! The game had the helper. Its arguments are copied into pseudos in order (the table, then the base) before the
//! test, and the result is a pseudo of its own that is copied out at the join. m2c can only write the one variable
//! left after inlining, which loads the base inside the guarded arm or gives the join no copy, and moves the registers
//! of the test around.
//!
//! The loads move down to the call only past assignments of constants, locals and addresses to locals, never past a
//! call or a store. Where m2c seeded the result with the base (`v = base; if (p) { v = *p + v; }`) the child keeps the
//! pointer when it is null, which is what a target that branches over the whole sum does.
//!
//! Children: the helper as a conditional expression, and as an `if` that reassigns its parameter; for each site and,
//! with several sites, for all of them. An address m2c staged in a local beside the guard and read once is also written
//! at its read, and a table read through a work-RAM address also named (`ram_address_symbol_inline`), in the same child.
//!
//! Measured with a GBA game's `old_agbcc -mthumb-interwork -O2`: a family of small callers went from 100-605 to 20-270.

use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, ram_address_symbol_inline, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nullable_offset_resolve",
    families: &["nullable_offset_resolve"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "nullable_offset_resolve";
const LIMIT: usize = 12;
const ELEMENTS: &[&str] = &["u8", "s8", "u16", "s16", "u32", "s32", "char", "short", "int", "unsigned short", "unsigned char", "unsigned int"];

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn tight(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(word) && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// The offset of the bracket closing the one that opens `s`.
fn closing(s: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `s` without redundant outer parentheses.
fn unwrapped(s: &str) -> &str {
    let mut s = s.trim();
    while s.starts_with('(') && closing(s) == Some(s.len() - 1) {
        s = s[1..s.len() - 1].trim();
    }
    s
}

/// Whether `s` (the inside of a pair of parentheses) names a type.
fn type_name(s: &str) -> bool {
    let s = s.trim();
    let base = s.trim_end_matches(['*', ' ']);
    ELEMENTS.contains(&base) || base == "void" || (base.len() < s.len() && !base.is_empty() && base.split_whitespace().all(ident) && s.ends_with('*'))
}

/// `s` without its outer casts and parentheses.
fn uncast(s: &str) -> &str {
    let mut s = unwrapped(s);
    while s.starts_with('(') {
        let Some(close) = closing(s) else { break };
        if !type_name(&s[1..close]) {
            break;
        }
        s = unwrapped(&s[close + 1..]);
    }
    s
}

/// The two terms of the one top-level `+` in `s`.
fn terms(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut at = None;
    let b = s.as_bytes();
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' if depth == 0 => {
                if at.is_some() || b.get(i + 1) == Some(&b'+') {
                    return None;
                }
                at = Some(i);
            }
            _ => {}
        }
    }
    let at = at?;
    Some((s[..at].trim(), s[at + 1..].trim()))
}

/// `lhs = rhs` for a plain identifier `lhs`.
fn assignment(s: &str) -> Option<(&str, &str)> {
    let (l, r) = s.split_once('=')?;
    let l = l.trim();
    (ident(l) && !r.starts_with('=')).then(|| (l, r.trim()))
}

fn mentions(s: &str, name: &str) -> usize {
    s.split(|c: char| !word(c)).filter(|w| *w == name).count()
}

/// An expression a load may move as: no call other than the field macro, no assignment or step.
fn pure(s: &str) -> bool {
    if s.contains("++") || s.contains("--") || s.contains('=') {
        return false;
    }
    let chars: Vec<char> = s.chars().collect();
    let calls = re(r"\b([A-Za-z_]\w*)\s*\(");
    finditer(&calls, &chars, 0, chars.len()).iter().all(|m| text(group(&chars, m, 1)) == "M2C_FIELD")
}

struct Function {
    /// The comment-blanked source of the function, from its name's line to its closing brace.
    own: String,
    /// The comment-blanked source of the whole file.
    whole: String,
}

impl Function {
    /// The declared type of a parameter or local, spaces normalised (`u16 *`).
    fn declared(&self, name: &str) -> Option<String> {
        let chars: Vec<char> = self.own.chars().collect();
        let pattern = re(&format!(
            r"[;{{(,]\s*((?:(?:const|volatile|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*)((?:\s*\*)+\s*|\s+){name}\s*(?=[;,)=])"
        ));
        finditer(&pattern, &chars, 0, chars.len()).iter().find_map(|m| {
            let base = text(group(&chars, m, 1));
            (!matches!(base.as_str(), "return" | "goto" | "else")).then(|| kind(&base, &text(group(&chars, m, 2))))
        })
    }

    /// The declared type of a file-scope pointer.
    fn external(&self, name: &str) -> Option<String> {
        let chars: Vec<char> = self.whole.chars().collect();
        let pattern = re(&format!(r"\bextern\s+((?:(?:const|volatile|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*)((?:\s*\*)+\s*|\s+){name}\s*;"));
        finditer(&pattern, &chars, 0, chars.len()).first().map(|m| kind(&text(group(&chars, m, 1)), &text(group(&chars, m, 2))))
    }

    /// The element a pointer expression points at, when it is an integer.
    fn element(&self, expression: &str) -> Option<String> {
        let e = unwrapped(expression);
        let declared = if ident(e) {
            self.declared(e).or_else(|| self.external(e))
        } else {
            let rest = e.strip_prefix('*')?.trim_start();
            let close = closing(rest)?;
            let cast = tight(&rest[1..close]);
            ELEMENTS.iter().find(|t| cast == format!("{}**", tight(t))).map(|t| format!("{t} *"))
        }?;
        let base = declared.strip_suffix('*')?.trim();
        ELEMENTS.contains(&base).then(|| base.to_string())
    }
}

fn kind(base: &str, stars: &str) -> String {
    let base = base.split_whitespace().collect::<Vec<_>>().join(" ");
    let stars = tight(stars);
    if stars.is_empty() { base } else { format!("{base} {stars}") }
}

/// A statement before the guard: its span in the source (with its `;`), and the local it assigns.
struct Before {
    from: usize,
    to: usize,
    lhs: String,
    rhs: String,
}

struct Site {
    /// The span of the whole `if`.
    from: usize,
    to: usize,
    removed: Vec<(usize, usize)>,
    element: String,
    target: String,
    cast: String,
    pointer: String,
    base: String,
    /// Addresses staged in a local beside the guard and read once: the assignment, the read and the address.
    addresses: Vec<((usize, usize), usize, String, String)>,
}

/// The run of plain assignments to locals that ends where the guard starts, nearest first.
fn preceding(f: &Function, clean: &[char], opening: usize, mut at: usize) -> Vec<Before> {
    let mut out = vec![];
    while out.len() < 8 {
        let mut stop = at;
        while stop > opening + 1 && clean[stop - 1].is_whitespace() {
            stop -= 1;
        }
        if stop <= opening + 1 || clean[stop - 1] != ';' {
            break;
        }
        let mut from = stop - 1;
        while from > opening + 1 && !matches!(clean[from - 1], ';' | '{' | '}') {
            from -= 1;
        }
        while clean[from].is_whitespace() {
            from += 1;
        }
        let statement = text(&clean[from..stop - 1]);
        let Some((lhs, rhs)) = assignment(&statement) else { break };
        if f.declared(lhs).is_none() || !pure(rhs) {
            break;
        }
        out.push(Before { from, to: stop, lhs: lhs.to_string(), rhs: rhs.to_string() });
        at = from;
    }
    out
}

/// `(target, base)` of a guarded body that rebases the value `condition` points at.
fn rebased(body: &str, condition: &str) -> Option<(String, String)> {
    let statements: Vec<&str> = body.split(';').map(str::trim).filter(|s| !s.is_empty()).collect();
    match statements.as_slice() {
        [one] => {
            let (target, value) = assignment(one)?;
            let (left, right) = terms(uncast(value))?;
            let read = |t: &str| uncast(t).strip_prefix('*').is_some_and(|p| tight(unwrapped(p)) == tight(condition));
            let base = if read(left) { right } else if read(right) { left } else { return None };
            Some((target.to_string(), uncast(base).to_string()))
        }
        [load, sum] => {
            let (target, value) = assignment(load)?;
            if target != condition || uncast(value).strip_prefix('*').is_none_or(|p| unwrapped(p) != target) {
                return None;
            }
            let (again, value) = assignment(sum)?;
            let (left, right) = terms(uncast(value))?;
            (again == target && uncast(left) == target).then(|| (target.to_string(), uncast(right).to_string()))
        }
        _ => None,
    }
}

fn site(f: &Function, clean: &[char], opening: usize, end: usize, from: usize) -> Option<Site> {
    let rest = text(&clean[from + 2..end]);
    let skipped = rest.len() - rest.trim_start().len();
    let head = &rest[skipped..];
    if !head.starts_with('(') {
        return None;
    }
    let close = closing(head)?;
    let after = head[close + 1..].trim_start();
    if !after.starts_with('{') {
        return None;
    }
    let brace = closing(after)?;
    if after[brace + 1..].trim_start().starts_with("else") {
        return None;
    }
    let consumed = rest.len() - after.len() + brace + 1;
    let to = from + 2 + rest[..consumed].chars().count();
    let mut condition = unwrapped(&head[1..close]);
    for tail in ["NULL", "0"] {
        if let Some(left) = condition.strip_suffix(tail).map(str::trim_end).and_then(|l| l.strip_suffix("!=")) {
            condition = unwrapped(left);
            break;
        }
    }
    if !pure(condition) {
        return None;
    }
    let (target, mut base) = rebased(&after[1..brace], condition)?;
    if !(ident(base.trim_start_matches('&'))) {
        return None;
    }
    let target_type = f.declared(&target)?;
    let element = f.element(condition)?;
    let chain = preceding(f, clean, opening, from);
    let body = text(&clean[opening..end]);
    let guard: String = text(&clean[from..to]);
    // The nearest assignment of a local in the run, if nothing between it and the guard changes what it read.
    let latest = |name: &str| -> Option<usize> {
        let i = chain.iter().position(|b| b.lhs == name)?;
        chain[..i].iter().all(|later| mentions(&chain[i].rhs, &later.lhs) == 0 && later.lhs != chain[i].lhs).then_some(i)
    };
    // Read nowhere but its declaration, that assignment and the guard.
    let spent = |name: &str, i: usize| -> bool {
        let inside = mentions(&guard, name) + mentions(&text(&clean[chain[i].from..chain[i].to]), name);
        let declarations = usize::from(f.declared(name).is_some());
        mentions(&body, name) <= inside + declarations
    };
    let mut removed = vec![];
    let mut seeded = false;
    // The base: the result itself, seeded with it; a local of its own; or a name that stays.
    if base == target {
        let i = latest(&target)?;
        base = uncast(&chain[i].rhs).to_string();
        if !ident(base.trim_start_matches('&')) || condition == target {
            return None;
        }
        removed.push(i);
        seeded = true;
    } else if let Some(i) = latest(&base) {
        let value = uncast(&chain[i].rhs).to_string();
        if ident(value.trim_start_matches('&')) && spent(&base, i) {
            removed.push(i);
            base = value;
        }
    }
    let mut pointer = condition.to_string();
    if ident(condition) {
        if condition == target {
            if let Some(i) = latest(&target) {
                let value = chain[i].rhs.clone();
                removed.push(i);
                pointer = value;
            }
        } else if !seeded {
            let i = latest(&target)?;
            if chain[i].rhs != condition {
                return None;
            }
            removed.push(i);
        }
        // A copy the guard tests: follow it to the load, when the copy is all it was for.
        let source = if condition == target { pointer.clone() } else { condition.to_string() };
        if ident(&source) {
            if let Some(i) = latest(&source) {
                let uses = mentions(&body, &source);
                let own: usize = removed.iter().map(|&k: &usize| mentions(&text(&clean[chain[k].from..chain[k].to]), &source)).sum::<usize>()
                    + mentions(&guard, &source)
                    + mentions(&text(&clean[chain[i].from..chain[i].to]), &source)
                    + usize::from(f.declared(&source).is_some());
                if uses <= own && !removed.contains(&i) {
                    removed.push(i);
                    pointer = chain[i].rhs.clone();
                }
            }
        }
    } else {
        // The guard reads the table itself; a local that also took it and is read nowhere else goes.
        for (i, b) in chain.iter().enumerate() {
            if tight(unwrapped(&b.rhs)) == tight(condition) && !removed.contains(&i) && spent(&b.lhs, i) {
                removed.push(i);
            }
        }
    }
    let pointer = unwrapped(&pointer).to_string();
    let typed = f.element(&pointer).is_some_and(|e| e == element);
    let pointer = if typed { pointer } else { format!("({element} *)({pointer})") };
    let result = format!("{element} *");
    let cast = if target_type == result || target_type == "void *" {
        String::new()
    } else {
        format!("({target_type})")
    };
    let mut addresses = vec![];
    for (i, b) in chain.iter().enumerate() {
        let address = b.rhs.strip_prefix('&').is_some_and(ident);
        let declarations = usize::from(f.declared(&b.lhs).is_some());
        if !address || removed.contains(&i) || b.lhs == target || mentions(&body, &b.lhs) != declarations + 2 {
            continue;
        }
        let reads = re(&format!(r"\b{}\b", b.lhs));
        if let Some(read) = finditer(&reads, clean, to, end).first() {
            addresses.push(((b.from, b.to), read[0].unwrap(), b.lhs.clone(), b.rhs.clone()));
        }
    }
    let removed = removed.into_iter().map(|i| (chain[i].from, chain[i].to)).collect();
    Some(Site { from, to, removed, element, target, cast, pointer, base, addresses })
}

/// A statement's span widened to its whole line when it stands alone on it.
fn line(source: &[char], from: usize, to: usize) -> (usize, usize) {
    let mut a = from;
    while a > 0 && matches!(source[a - 1], ' ' | '\t') {
        a -= 1;
    }
    let mut b = to;
    while b < source.len() && matches!(source[b], ' ' | '\t') {
        b += 1;
    }
    if (a == 0 || source[a - 1] == '\n') && source.get(b) == Some(&'\n') {
        return (a, b + 1);
    }
    // It shares its line: what follows moves up to where it stood.
    let mut b = to;
    while b < source.len() && source[b].is_whitespace() {
        b += 1;
    }
    (from, b)
}

fn rewrite(source: &[char], start: usize, sites: &[&Site], conditional: bool, unstaged: bool) -> Vec<char> {
    let whole = text(source);
    let mut elements: Vec<&str> = sites.iter().map(|s| s.element.as_str()).collect();
    elements.sort();
    elements.dedup();
    let mut names = vec![];
    let mut helpers = String::new();
    for element in &elements {
        let mut helper = String::from("resolve_entry");
        let mut n = 1;
        while mentions(&whole, &helper) > 0 || names.iter().any(|(_, h)| *h == helper) {
            n += 1;
            helper = format!("resolve_entry{n}");
        }
        let body = if conditional {
            format!("    return entry ? ({element} *)(*entry + base) : entry;\n")
        } else {
            "    if (entry) entry = (ELEMENT *)(*entry + base);\n    return entry;\n".replace("ELEMENT", element)
        };
        helpers.push_str(&format!("static inline {element} *{helper}({element} *entry, u32 base) {{\n{body}}}\n\n"));
        names.push((*element, helper));
    }
    let mut edits: Vec<Edit> = vec![(start, start, cs(&helpers))];
    for s in sites {
        let helper = &names.iter().find(|(e, _)| *e == s.element).unwrap().1;
        edits.push((s.from, s.to, cs(&format!("{} = {}{helper}({}, {});", s.target, s.cast, s.pointer, s.base))));
        for &(a, b) in &s.removed {
            let (a, b) = line(source, a, b);
            edits.push((a, b, vec![]));
        }
        for ((a, b), read, local, address) in s.addresses.iter().filter(|_| unstaged) {
            let (a, b) = line(source, *a, *b);
            if edits.iter().all(|e| e.0 != a) {
                edits.push((a, b, vec![]));
                edits.push((*read, read + local.len(), cs(address)));
            }
        }
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, _)) = find(source, name) else {
        return vec![];
    };
    let mut start = start;
    while start > 0 && source[start - 1] != '\n' {
        start -= 1;
    }
    let clean = &part.clean;
    let function = Function { own: format!(";{}", text(&clean[start..part.end])), whole: text(clean) };
    let guards = re(r"\bif\b");
    let sites: Vec<Site> = finditer(&guards, clean, part.opening, part.end)
        .iter()
        .filter_map(|m| site(&function, clean, part.opening, part.end, m[0].unwrap()))
        .collect();
    let mut chosen: Vec<Vec<&Site>> = vec![];
    if sites.len() > 1 {
        // Statements two sites both consumed cannot be removed twice.
        let mut seen = vec![];
        chosen.push(
            sites
                .iter()
                .filter(|s| {
                    let fresh = s.removed.iter().all(|r| !seen.contains(r));
                    if fresh {
                        seen.extend(s.removed.iter().copied());
                    }
                    fresh
                })
                .collect(),
        );
    }
    chosen.extend(sites.iter().map(|s| vec![s]));
    let mut out: Vec<Vec<char>> = vec![];
    for set in &chosen {
        // The address written where it is read comes first: a local staged for it keeps its own register.
        for unstaged in [true, false] {
            if unstaged && set.iter().all(|s| s.addresses.is_empty()) {
                continue;
            }
            for conditional in [true, false] {
                let child = rewrite(source, start, set, conditional, unstaged);
                // A table read through a work-RAM address pays off only once it is named, so both come as one child.
                if let Some((_, named)) = ram_address_symbol_inline::variants(&child, name).into_iter().next() {
                    out.push(named);
                }
                out.push(child);
            }
        }
    }
    out.truncate(LIMIT);
    out.into_iter().map(|child| (cs(FAMILY), child)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nullable_offset_resolve.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    const HELPER: &str = "static inline u16 *resolve_entry(u16 *entry, u32 base) {\n    return entry ? (u16 *)(*entry + base) : entry;\n}\n\n";

    #[test]
    fn rebases_a_result_seeded_with_the_base() {
        let out = children("extern s32 D_BASE;\nvoid f(s32 a) {\n    u16 *p;\n    s32 v;\n\n    p = *(u16 **)0x03000010;\n    v = D_BASE;\n    if ((*(u16 **)0x03000010) != NULL) {\n        v = *(*(u16 **)0x03000010) + v;\n    }\n    g((u16 *)v);\n    h(a);\n}\n");
        assert_eq!(out.len(), 4);
        assert!(out[0].contains("v = (s32)resolve_entry(D_03000010, D_BASE);") && out[0].contains("extern u16 *D_03000010;"), "{}", out[0]);
        assert_eq!(
            out[1],
            format!("extern s32 D_BASE;\n{HELPER}void f(s32 a) {{\n    u16 *p;\n    s32 v;\n\n    v = (s32)resolve_entry(*(u16 **)0x03000010, D_BASE);\n    g((u16 *)v);\n    h(a);\n}}\n")
        );
        assert!(out[3].contains("    if (entry) entry = (u16 *)(*entry + base);\n    return entry;\n"));
    }

    #[test]
    fn follows_a_copy_past_an_address_stage() {
        let out = children("void f(void) {\n    u16 *q;\n    s32 *s;\n    u16 *t;\n\n    t = D_TABLE;\n    s = &D_OTHER;\n\n    q = t;\n    if (q != NULL) {\n        q = (void *)(*q); q = (void *)((char *)q + (s32)(D_BASE));\n    }\n    g(q, s);\n}\n");
        assert!(out[0].contains("    g(q, &D_OTHER);\n"), "{}", out[0]);
        assert_eq!(
            out[2],
            format!("{HELPER}void f(void) {{\n    u16 *q;\n    s32 *s;\n    u16 *t;\n\n    s = &D_OTHER;\n\n    q = resolve_entry((u16 *)(D_TABLE), D_BASE);\n    g(q, s);\n}}\n")
        );
    }

    #[test]
    fn keeps_a_base_read_twice_and_takes_every_site() {
        let out = children("extern u16 *D_TABLE;\nvoid f(Rec *r) {\n    s32 b;\n    u16 *p;\n    u16 *q;\n    p = D_TABLE;\n    b = D_BASE;\n    if (p != NULL) {\n        p = *p + b;\n    }\n    do { q = r->m80;\n    if (q != NULL) {\n        q = *q + b;\n    } } while (0);\n    g(p, q);\n}\n");
        assert_eq!(out.len(), 6);
        assert!(out[0].contains("    b = D_BASE;\n    p = resolve_entry(D_TABLE, b);\n    do { q = resolve_entry((u16 *)(r->m80), b); } while (0);\n"), "{}", out[0]);
    }

    #[test]
    fn writes_a_staged_address_at_its_read_and_names_the_table() {
        let out = children("void f(Rec *r) {\n    u16 *p;\n    s32 *cb;\n    u16 *t;\n    t = *(u16 **)0x03000010;\n    cb = &D_CALLBACK;\n    p = t;\n    if (p != NULL) {\n        p = *p + D_BASE;\n    }\n    g(r, p);\n    r->m20 = cb;\n}\n");
        assert_eq!(out.len(), 8);
        assert_eq!(
            out[0],
            format!("{HELPER}extern u16 *D_03000010;\n\nvoid f(Rec *r) {{\n    u16 *p;\n    s32 *cb;\n    u16 *t;\n    p = resolve_entry(D_03000010, D_BASE);\n    g(r, p);\n    r->m20 = &D_CALLBACK;\n}}\n")
        );
    }

    #[test]
    fn declines_other_guards() {
        // The load cannot move past a call.
        let out = children("void f(void) {\n    u16 *p;\n    p = D_TABLE;\n    g();\n    if (p != NULL) {\n        p = *p + D_BASE;\n    }\n    g(p);\n}\n");
        assert!(out[0].contains("    p = D_TABLE;\n    g();\n    p = resolve_entry(p, D_BASE);\n"), "{}", out[0]);
        // Another variable takes the sum and keeps its old value when the pointer is null.
        assert!(children("void f(u16 *p, s32 v) {\n    if (p) {\n        v = *p + D_BASE;\n    }\n    g(v);\n}\n").is_empty());
        // An else arm, or no read of the tested pointer.
        assert!(children("void f(u16 *p) {\n    if (p) {\n        p = *p + D_BASE;\n    } else {\n        g(0);\n    }\n}\n").is_empty());
        assert!(children("void f(u16 *p, u16 *q) {\n    if (p) {\n        p = *q + D_BASE;\n    }\n}\n").is_empty());
    }
}
