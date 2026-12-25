//! write_only_vector_stores_grouped: a write-only stack vector's statements, back vector by vector.
//!
//! ```text
//! a = E1; b = E2; c = E3; d = E4;          a = E1; b = E2;
//! v[0] = a; v[0] = c;                      v[0] = a; v[1] = b;
//! v[1] = b;                         ->     g[0] += a; g[1] += b;
//! g[0] += a;                               c = E3; d = E4;
//! v[1] = d;                                v[0] = c; v[1] = d;
//! g[2] += c; g[1] += b; g[3] += d;         g[2] += c; g[3] += d;
//! ```
//!
//! A source that computes a vector into a stack local, adds it to memory and then reuses the local for the next vector
//! leaves a frame vector the code only stores into, each element once per vector. A draft written from the target
//! (m2c's `spN` slots with the stored values in temporaries) has every statement in the order the scheduler left them:
//! all temporaries, then the stores and the adds mixed. Which statement belongs to which vector is not in the text:
//! it follows from which temporary reaches an element as its first, second, ... store. This puts each vector's
//! temporaries, its stores (in element order) and the statements that read its temporaries (in the order of the
//! elements they read) together, and drops a `volatile` a search put on the local to keep its stores alive (a plain
//! array or record keeps them). One child. Case: a 53-instruction N64 leaf adding two 3-double cross products to a
//! global (SN GCC 2.8.1 -O2), 310 -> 0.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "write_only_vector_stores_grouped",
    families: &["write_only_vector_stores_grouped"],
    needs: &["source", "name", "header"],
    order: 122,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "write_only_vector_stores_grouped";

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_ident) && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// Byte positions of the whole word `word` in `text`, a member of that name left out.
fn hits(text: &str, word: &str) -> Vec<usize> {
    let mut out = vec![];
    for (i, _) in text.match_indices(word) {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
            continue;
        }
        let head = text[..i].trim_end();
        if head.ends_with('.') || head.ends_with("->") {
            continue;
        }
        out.push(i);
    }
    out
}

/// The braces of the body of `name`'s definition.
fn definition(src: &str, name: &str) -> Option<(usize, usize)> {
    for at in hits(src, name) {
        if !src[at + name.len()..].trim_start().starts_with('(') {
            continue;
        }
        let mut depth = 0i32;
        let mut close = None;
        for (i, c) in src[at..].char_indices() {
            depth += i32::from(c == '(') - i32::from(c == ')');
            if c == ')' && depth == 0 {
                close = Some(at + i);
                break;
            }
        }
        let close = close?;
        let after = src[close + 1..].trim_start();
        if !after.starts_with('{') {
            continue;
        }
        let brace = src.len() - after.len();
        let mut depth = 0i32;
        for (i, c) in src[brace..].char_indices() {
            depth += i32::from(c == '{') - i32::from(c == '}');
            if c == '}' && depth == 0 {
                return Some((brace, brace + i));
            }
        }
    }
    None
}

/// The statements of a block's inside, as byte ranges without the blanks before them. A statement with braces of its
/// own is one range (`do { } while (0);`, an `if` with its `else`). None when a brace or parenthesis is left open.
fn statements(inside: &str) -> Option<Vec<(usize, usize)>> {
    let bytes = inside.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        let (mut paren, mut brace) = (0i32, 0i32);
        loop {
            let c = *bytes.get(i)?;
            i += 1;
            match c {
                b'(' => paren += 1,
                b')' => paren -= 1,
                b'{' => brace += 1,
                b'}' => {
                    brace -= 1;
                    if brace == 0 && paren == 0 {
                        let rest = inside[i..].trim_start();
                        let word = |w: &str| rest.starts_with(w) && !rest[w.len()..].starts_with(is_ident);
                        if !(word("else") || (inside[start..].starts_with("do") && word("while"))) {
                            break;
                        }
                    }
                }
                b';' if paren == 0 && brace == 0 => break,
                _ => {}
            }
            if paren < 0 || brace < 0 {
                return None;
            }
        }
        out.push((start, i));
    }
    Some(out)
}

/// The order of a record type's members, read from its `typedef struct { ... } ty;` in `text`.
fn member_order(text: &str, ty: &str) -> Option<Vec<String>> {
    for at in hits(text, ty) {
        let head = text[..at].trim_end();
        if !head.ends_with('}') || !text[at + ty.len()..].trim_start().starts_with(';') {
            continue;
        }
        let open = head.rfind('{')?;
        let inside = &head[open + 1..head.len() - 1];
        if inside.contains(['{', '(', ':']) {
            return None;
        }
        let mut out = vec![];
        for decl in inside.split(';') {
            let decl = decl.trim();
            if decl.is_empty() {
                continue;
            }
            let (_, names) = decl.split_once(char::is_whitespace)?;
            for n in names.split(',') {
                let n = n.trim().trim_start_matches('*');
                let n = n.split('[').next().unwrap_or(n).trim();
                if !is_name(n) {
                    return None;
                }
                out.push(n.to_string());
            }
        }
        return Some(out);
    }
    None
}

/// A local the body declares as an array or a record: (name, its declaration's range in the body, has `volatile`,
/// member order for a record).
struct Vector {
    name: String,
    line: (usize, usize),
    members: Option<Vec<String>>,
}

fn vectors(body: &str, types: &str) -> Vec<Vector> {
    let mut out = vec![];
    let mut at = 0;
    for line in body.split_inclusive('\n') {
        let range = (at, at + line.len());
        at += line.len();
        let Some(decl) = line.trim().strip_suffix(';') else { continue };
        if decl.contains(['=', '(', '*', ',']) {
            continue;
        }
        let words: Vec<&str> = decl.split_whitespace().collect();
        let words = if words.first() == Some(&"volatile") { &words[1..] } else { &words[..] };
        let [ty, name] = words else { continue };
        if !is_name(ty) {
            continue;
        }
        if let Some((n, dim)) = name.split_once('[') {
            if is_name(n) && dim.ends_with(']') {
                out.push(Vector { name: n.to_string(), line: range, members: None });
            }
        } else if is_name(name) {
            if let Some(m) = member_order(types, ty) {
                out.push(Vector { name: name.to_string(), line: range, members: Some(m) });
            }
        }
    }
    out
}

/// `text` as a C integer literal.
fn literal(text: &str) -> Option<usize> {
    let t = text.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => usize::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// `v[k] = t;` or `v.m = t;` with `t` one name: (element, t).
fn store(stmt: &str, v: &Vector) -> Option<(usize, String)> {
    let (to, value) = stmt.strip_suffix(';')?.split_once('=')?;
    let value = value.trim();
    if !is_name(value) {
        return None;
    }
    let rest = to.trim().strip_prefix(v.name.as_str())?.trim();
    let slot = match &v.members {
        None => literal(rest.strip_prefix('[')?.strip_suffix(']')?)?,
        Some(m) => {
            let member = rest.strip_prefix('.')?.trim();
            m.iter().position(|n| n == member)?
        }
    };
    Some((slot, value.to_string()))
}

/// `t = E;` and nothing more: E.
fn definition_of<'a>(stmt: &'a str, t: &str) -> Option<&'a str> {
    let (to, value) = stmt.strip_suffix(';')?.split_once('=')?;
    (to.trim() == t && !value.starts_with('=') && !value.contains(['{', '}'])).then_some(value)
}

/// A declaration without a value, `f64 t;`: words and nothing else.
fn declares(stmt: &str) -> bool {
    let words: Vec<&str> = stmt.trim_end_matches(';').split_whitespace().collect();
    words.len() >= 2 && words.iter().all(|w| is_name(w))
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Define,
    Store,
    Read,
}

/// The body with the statements of `v` grouped vector by vector, when they are not already.
fn grouped(body: &str, v: &Vector) -> Option<String> {
    let inside = &body[1..body.len() - 1];
    let ranges = statements(inside)?;
    let text = |r: &(usize, usize)| &inside[r.0..r.1];
    // The stores: every mention of the vector beside its declaration is one.
    let mut temps: Vec<(String, usize, usize)> = vec![]; // (name, vector number, element)
    let mut count: Vec<usize> = vec![];
    let mut stores = 0;
    for r in &ranges {
        if let Some((slot, t)) = store(text(r), v) {
            if slot >= 16 || temps.iter().any(|x| x.0 == t) {
                return None;
            }
            if count.len() <= slot {
                count.resize(slot + 1, 0);
            }
            temps.push((t, count[slot], slot));
            count[slot] += 1;
            stores += 1;
        }
    }
    if hits(body, &v.name).len() != stores + 1 || count.len() < 2 || count[0] == 0 || count.iter().any(|c| *c != count[0]) {
        return None;
    }
    // Every other statement that names a temporary: its one definition, or a reader of one vector's temporaries.
    let mut parts: Vec<Option<(usize, Part, usize)>> = vec![None; ranges.len()]; // (vector number, part, element)
    let mut defined = vec![false; temps.len()];
    for (i, r) in ranges.iter().enumerate() {
        let s = text(r);
        if let Some((slot, t)) = store(s, v) {
            let k = temps.iter().position(|x| x.0 == t)?;
            if !defined[k] {
                return None;
            }
            parts[i] = Some((temps[k].1, Part::Store, slot));
            continue;
        }
        let named: Vec<usize> = (0..temps.len()).filter(|k| !hits(s, &temps[*k].0).is_empty()).collect();
        let Some(&first) = named.first() else { continue };
        if declares(s) {
            continue;
        }
        if let Some(value) = definition_of(s, &temps[first].0).filter(|_| named.len() == 1) {
            if defined[first] || !hits(value, &temps[first].0).is_empty() {
                return None;
            }
            defined[first] = true;
            parts[i] = Some((temps[first].1, Part::Define, temps[first].2));
            continue;
        }
        // A reader: a plain statement, of temporaries that are all set and all one vector's, writing none of them.
        if s.contains(['{', '}']) || named.iter().any(|k| !defined[*k] || temps[*k].1 != temps[first].1) {
            return None;
        }
        for k in &named {
            for at in hits(s, &temps[*k].0) {
                let after = s[at + temps[*k].0.len()..].trim_start();
                let before = s[..at].trim_end();
                let writes = (after.starts_with('=') && !after.starts_with("=="))
                    || ["+=", "-=", "*=", "/=", "++", "--"].iter().any(|op| after.starts_with(op))
                    || before.ends_with("++")
                    || before.ends_with("--")
                    || before.ends_with('&') && !before.ends_with("&&");
                if writes {
                    return None;
                }
            }
        }
        let element = named.iter().map(|k| temps[*k].2).min()?;
        parts[i] = Some((temps[first].1, Part::Read, element));
    }
    if defined.iter().any(|d| !d) {
        return None;
    }
    // The run: from the first of these statements to the last, with no other statement between.
    let first = parts.iter().position(Option::is_some)?;
    let last = parts.iter().rposition(Option::is_some)?;
    let run: Vec<(usize, (usize, Part, usize))> = (first..=last).map(|i| parts[i].map(|p| (i, p))).collect::<Option<_>>()?;
    let region = &inside[ranges[first].0..ranges[last].1];
    if region.contains("/*") || region.contains("//") || region.contains(['"', '\'', '#']) {
        return None;
    }
    let mut order = run.clone();
    order.sort_by_key(|(_, (vector, part, element))| (*vector, *part as usize, *element));
    let same = order.iter().map(|x| x.0).eq(run.iter().map(|x| x.0));
    if same {
        return None;
    }
    let line_start = inside[..ranges[first].0].rfind('\n').map_or(0, |k| k + 1);
    let indent = &inside[line_start..ranges[first].0];
    let indent = if indent.trim().is_empty() { indent } else { "    " };
    let lines: Vec<&str> = order.iter().map(|(i, _)| text(&ranges[*i])).collect();
    let mut out = String::new();
    out.push_str(&body[..1 + ranges[first].0]);
    out.push_str(&lines.join(&format!("\n{indent}")));
    out.push_str(&body[1 + ranges[last].1..]);
    // A plain array or record keeps its stores: the `volatile` that kept a scalar's goes.
    let decl = &body[v.line.0..v.line.1];
    if v.line.1 <= 1 + ranges[first].0 && decl.trim_start().starts_with("volatile ") {
        out.replace_range(v.line.0..v.line.1, &decl.replacen("volatile ", "", 1));
    }
    Some(out)
}

/// One child for each write-only vector of the function whose statements are out of order.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let head: String = header.iter().collect();
    let Some((brace, end)) = definition(&src, &fname) else { return vec![] };
    let body = &src[brace..=end];
    let types = format!("{head}\n{}", &src[..brace]);
    let mut out: Vec<(Text, Text)> = vec![];
    for v in vectors(body, &types) {
        if let Some(b) = grouped(body, &v) {
            out.push((cs(FAMILY), cs(&format!("{}{}{}", &src[..brace], b, &src[end + 1..]))));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "write_only_vector_stores_grouped.variants" => {
            let h = text(a.get(2).copied().unwrap_or(""));
            let v = variants(&text(a[0]), &text(a[1]), &h);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("spin"), &cs("")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SCRAMBLED: &str = "extern f64 g[];\n\nvoid spin(void) {\n    f64 *b;\n    volatile f64 v[2];\n    f64 a0;\n    f64 a1;\n    f64 c0;\n    f64 c1;\n\n    b = g; do { } while (0);\n    a0 = -(b[0] * b[1]);\n    a1 = b[0] * b[2];\n    c0 = -(b[0] * b[5]);\n    c1 = b[0] * b[4];\n    v[0] = a0;\n    v[0] = c0;\n    v[1] = a1;\n    b[2] = b[2] + a0;\n    v[1] = c1;\n    b[4] = b[4] + c0;\n    b[3] = b[3] + a1;\n    b[5] = b[5] + c1;\n}\n";

    #[test]
    fn two_vectors_through_one_local_are_grouped() {
        let t = texts(SCRAMBLED);
        assert_eq!(t.len(), 1, "{t:?}");
        let want = "    b = g; do { } while (0);\n    a0 = -(b[0] * b[1]);\n    a1 = b[0] * b[2];\n    v[0] = a0;\n    v[1] = a1;\n    b[2] = b[2] + a0;\n    b[3] = b[3] + a1;\n    c0 = -(b[0] * b[5]);\n    c1 = b[0] * b[4];\n    v[0] = c0;\n    v[1] = c1;\n    b[4] = b[4] + c0;\n    b[5] = b[5] + c1;\n}\n";
        assert!(t[0].ends_with(want), "{}", t[0]);
        assert!(t[0].contains("\n    f64 v[2];\n") && !t[0].contains("volatile"), "{}", t[0]);
        // The child is in order: nothing more to offer.
        assert!(texts(&t[0]).is_empty());
    }

    #[test]
    fn a_record_local_is_grouped_in_its_members_order() {
        let src = "typedef struct { f64 x, y; } Vec2;\nvoid spin(f64 *b) {\n    Vec2 v;\n    f64 a0;\n    f64 a1;\n\n    a1 = b[0] * b[2];\n    a0 = b[0] * b[1];\n    b[3] += a1;\n    v.y = a1;\n    v.x = a0;\n    b[2] += a0;\n}\n";
        let t = texts(src);
        assert_eq!(t.len(), 1, "{t:?}");
        assert!(t[0].ends_with("    a0 = b[0] * b[1];\n    a1 = b[0] * b[2];\n    v.x = a0;\n    v.y = a1;\n    b[2] += a0;\n    b[3] += a1;\n}\n"), "{}", t[0]);
    }

    #[test]
    fn declines_a_vector_that_is_read_or_a_run_it_cannot_sort() {
        // The vector is read.
        assert!(texts(&SCRAMBLED.replace("b[5] = b[5] + c1;", "b[5] = b[5] + v[1];")).is_empty());
        // A reader mixes two vectors' temporaries.
        assert!(texts(&SCRAMBLED.replace("b[5] = b[5] + c1;", "b[5] = b[5] + c1 + a1;")).is_empty());
        // A statement of neither stands in the run.
        assert!(texts(&SCRAMBLED.replace("    v[1] = c1;\n", "    v[1] = c1;\n    tick();\n")).is_empty());
        // An element stored once more than the other.
        assert!(texts(&SCRAMBLED.replace("    v[1] = c1;\n", "")).is_empty());
        // A temporary set twice.
        assert!(texts(&SCRAMBLED.replace("    c1 = b[0] * b[4];\n", "    c1 = b[0] * b[4];\n    c1 = 0.0;\n")).is_empty());
        // No such local at all.
        assert!(texts("void spin(void) {\n    s32 i;\n    i = 0;\n}\n").is_empty());
    }
}
