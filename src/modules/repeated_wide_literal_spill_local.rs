//! Rust-only repair: a wide integer literal (one that takes `lui` + `ori`) written at two or more sites, held in a
//! named local declared among the function's locals and set on the line before its first use.
//!
//! KMC GCC 2.7.2 (-O2 -g, an N64 display-list builder, 35 -> 30, then `entry_parameter_copy` 30 -> 0): `0x80008000`,
//! the w1 of two `gSPTexture` commands far apart, is CSE'd into one pseudo that reload spills across the calls between
//! them. Written as a literal, its pseudo is born at the first use, after every declared local, so its spill slot came
//! after another spilled local's (`sw $t4, 0x34($sp)` where the target has `0x2C`). Declared as a local, its pseudo is
//! numbered where the declaration stands, and the frame swaps back: the declaration's position among the locals is
//! what the target's slot order measures, so one child is made per position.
//!
//! Literals in `case` labels, declarations' initialisers and preprocessor lines are left alone; the set line goes in
//! front of the statement holding the first use only when that line starts a statement.
use super::integer_repair_support::view;
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "repeated_wide_literal_spill_local",
    families: &["repeated_wide_literal_spill_local"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "repeated_wide_literal_spill_local";
/// Literals tried per function and declaration positions tried per literal.
const LITERALS: usize = 3;
const POSITIONS: usize = 12;

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// A hex literal at `at` (with its suffix): its end and value.
fn literal(b: &[u8], at: usize) -> Option<(usize, u64)> {
    if at > 0 && (is_ident_char(b[at - 1]) || b[at - 1] == b'.') {
        return None;
    }
    if b.get(at) != Some(&b'0') || !matches!(b.get(at + 1), Some(b'x') | Some(b'X')) {
        return None;
    }
    let mut end = at + 2;
    while end < b.len() && b[end].is_ascii_hexdigit() {
        end += 1;
    }
    let digits = std::str::from_utf8(&b[at + 2..end]).ok()?;
    if digits.is_empty() || digits.len() > 8 {
        return None;
    }
    let value = u64::from_str_radix(digits, 16).ok()?;
    while end < b.len() && matches!(b[end], b'u' | b'U' | b'l' | b'L') {
        end += 1;
    }
    if end < b.len() && (is_ident_char(b[end]) || b[end] == b'.') {
        return None;
    }
    Some((end, value))
}

/// Needs `lui` and `ori` both: not an `addiu`/`ori` immediate and not a bare `lui`.
fn wide(value: u64) -> bool {
    value > 0xFFFF && value & 0xFFFF != 0 && !(0xFFFF_8000..=0xFFFF_FFFF).contains(&value)
}

fn line_start(b: &[u8], at: usize) -> usize {
    b[..at].iter().rposition(|&c| c == b'\n').map_or(0, |i| i + 1)
}

fn line_end(b: &[u8], at: usize) -> usize {
    b[at..].iter().position(|&c| c == b'\n').map_or(b.len(), |i| at + i)
}

/// A local declaration line: `TYPE [*]name;` (no initialiser, no call).
fn declaration(line: &str) -> bool {
    let t = line.trim();
    let Some(body) = t.strip_suffix(';') else { return false };
    if body.contains(['(', '=', '[', ',']) || body.starts_with("return") || body.starts_with("goto") {
        return false;
    }
    let words: Vec<&str> = body.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
    words.len() >= 2 && words.iter().all(|w| w.bytes().all(is_ident_char) && !w.as_bytes()[0].is_ascii_digit())
}

/// The line to set the local in front of: the one that starts the statement holding the first use, or, when that
/// statement's block closes before the last use, the statement that block belongs to. Nothing when a use could still be
/// reached without the set: a `case` or a label between them, or a line that starts no statement.
fn set_line(clean: &str, opening: usize, first: usize, last: usize) -> Option<usize> {
    let b = clean.as_bytes();
    let mut at = first;
    loop {
        let ls = line_start(b, at);
        if ls <= opening {
            return None;
        }
        let head = clean[ls..at.max(ls)].trim_start();
        if ["}", "else", "case", "default"].iter().any(|k| head.starts_with(k)) || clean[ls..].trim_start().starts_with("else") {
            return None;
        }
        if !matches!(clean[..ls].trim_end().as_bytes().last(), Some(b';') | Some(b'{') | Some(b'}')) {
            return None;
        }
        // `u32 x = 0x..;` in an inner block: a statement can't stand in front of a declaration
        let mut words = head.split('=').next().unwrap_or("").split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty());
        let declares = head.contains('=') && matches!((words.next(), words.next(), words.next()), (Some(k), Some(n), None) if k.bytes().chain(n.bytes()).all(is_ident_char));
        // the block around the line, and whether it is still open at the last use
        let mut depth = 0i64;
        let closed = b[ls..last].iter().any(|&c| {
            depth += (c == b'{') as i64 - (c == b'}') as i64;
            depth < 0
        });
        if !declares && !closed {
            return (!enters(clean, opening, ls, last)).then_some(ls);
        }
        let mut depth = 0i64;
        at = b[..ls].iter().rposition(|&c| {
            depth += (c == b'}') as i64 - (c == b'{') as i64;
            depth < 0
        })?;
        if at <= opening {
            return None;
        }
        // the brace may stand on a line of its own under its header
        if clean[line_start(b, at)..at].trim().is_empty() {
            at = clean[..at].trim_end().len().checked_sub(1)?;
            if b[at] != b')' && b[at] != b'o' {
                return None;
            }
        }
    }
}

/// Whether control can get between `set` and `last` without passing `set`: a `case` of the switch both stand in, or a
/// `goto` from before the set (or from after the last use) to a label between them.
fn enters(clean: &str, opening: usize, set: usize, last: usize) -> bool {
    let mut depth = 0i64;
    for line in clean[set..last].split('\n') {
        let head = line.trim_start();
        if depth == 0 && (head.starts_with("case ") || head.starts_with("default:") || head.starts_with("default ")) {
            return true;
        }
        depth += line.bytes().map(|c| (c == b'{') as i64 - (c == b'}') as i64).sum::<i64>();
        let word = head.bytes().take_while(|&c| is_ident_char(c)).count();
        let after = head[word..].trim_start();
        if word > 0 && &head[..word] != "default" && after.starts_with(':') {
            let jump = format!("goto {};", &head[..word]);
            if clean[opening..set].contains(&jump) || clean[last..].contains(&jump) {
                return true;
            }
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if !source.iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let t: String = source.iter().collect();
    let clean: String = part.clean.iter().collect();
    if clean.len() != t.len() {
        return vec![];
    }
    let (b, cb) = (t.as_bytes(), clean.as_bytes());
    let (opening, end) = (part.opening, part.end.min(cb.len()));
    if opening >= end {
        return vec![];
    }
    // The declaration block: whole lines after the brace up to the first statement.
    let mut decls: Vec<usize> = vec![];
    let mut at = line_end(cb, opening) + 1;
    let mut after_decls = at;
    while at < end {
        let e = line_end(cb, at);
        let line = &clean[at..e];
        if line.trim().is_empty() {
            at = e + 1;
            continue;
        }
        if !declaration(line) {
            break;
        }
        decls.push(at);
        at = e + 1;
        after_decls = at;
    }
    if decls.is_empty() {
        return vec![];
    }
    let indent: String = clean[decls[0]..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    // Wide hex literals in statements, in source order, grouped by value.
    let mut groups: Vec<(u64, Vec<(usize, usize)>)> = vec![];
    let mut i = after_decls;
    while i < end {
        if let Some((stop, value)) = literal(cb, i) {
            let ls = line_start(cb, i);
            let before = clean[ls..i].trim_start();
            let skip = before.starts_with("case") || before.starts_with('#');
            if wide(value) && !skip {
                match groups.iter_mut().find(|g| g.0 == value) {
                    Some(g) => g.1.push((i, stop)),
                    None => groups.push((value, vec![(i, stop)])),
                }
            }
            i = stop;
        } else {
            i += 1;
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (value, sites) in groups.iter().filter(|g| g.1.len() >= 2).take(LITERALS) {
        let local = format!("lit_{value:X}");
        if t.contains(&local) {
            continue;
        }
        let (first, last) = (sites[0].0, sites[sites.len() - 1].0);
        let Some(ls) = set_line(&clean, opening, first, last) else { continue };
        let use_indent: String = clean[ls..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        // The body with every site replaced and the set line, built from the end back.
        let mut body = t.clone();
        for &(s, e) in sites.iter().rev() {
            body.replace_range(s..e, &local);
        }
        body.insert_str(ls, &format!("{use_indent}{local} = 0x{value:X};\n"));
        let mut positions: Vec<usize> = decls.clone();
        positions.push(after_decls);
        for &p in positions.iter().take(POSITIONS) {
            let mut child = body.clone();
            child.insert_str(p, &format!("{indent}u32 {local};\n"));
            let text: Vec<char> = child.chars().collect();
            if !out.iter().any(|(_, o)| *o == text) {
                out.push((FAMILY.chars().collect(), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_wide_literal_spill_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: &str = "typedef struct { u32 w0; u32 w1; } Gfx;
void pass(s32, Gfx **);
void build(Gfx *start, s32 id) {
    Gfx *gfx;
    s32 both;
    s32 n;

    gfx = start;
    gfx->w0 = 0xD7000000;
    gfx->w1 = 0x80008000;
    gfx++;
    pass(0, &gfx);
    both = id != -1;
    if (both) {
        pass(1, &gfx);
    }
    gfx->w1 = 0x80008000;
    gfx->w0 = 0xD9DFFFFF;
}
";

    fn run(src: &str) -> Vec<String> {
        let s: Vec<char> = src.chars().collect();
        variants(&s, &"build".chars().collect::<Vec<_>>()).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn declares_the_literal_at_each_local_position() {
        let kids = run(SEED);
        assert_eq!(kids.len(), 4, "{kids:#?}");
        let want = SEED
            .replace("    s32 both;\n", "    u32 lit_80008000;\n    s32 both;\n")
            .replace("    gfx->w0 = 0xD7000000;\n", "    gfx->w0 = 0xD7000000;\n    lit_80008000 = 0x80008000;\n")
            .replace("w1 = 0x80008000", "w1 = lit_80008000");
        assert!(kids.contains(&want), "{}", kids.join("\n----\n"));
        // 0xD7000000 and 0xD9DFFFFF are single-use: never hoisted.
        assert!(kids.iter().all(|k| k.contains("0xD7000000") && !k.contains("lit_D7")));
    }

    #[test]
    fn the_set_reaches_every_use() {
        // first used inside an `if`, and again after it: set before the `if` (a GBA draft read it unset)
        let src = "void build(s32 x) {\n    s32 a;\n\n    if (x) {\n        use(0x3003E30);\n    }\n    use(0x3003E30);\n}\n";
        let set = "    lit_3003E30 = 0x3003E30;\n    if (x) {\n        use(lit_3003E30);\n    }\n    use(lit_3003E30);\n";
        assert!(run(src).iter().all(|k| k.contains(set)) && !run(src).is_empty(), "{:#?}", run(src));
        let own_line = src.replace("(x) {", "(x)\n    {");
        assert!(run(&own_line)[0].contains("    lit_3003E30 = 0x3003E30;\n    if (x)\n    {\n"), "{:#?}", run(&own_line));
        // in the first arm only, an `else` arm, another case, or a label jumped to from before
        let arms = "void build(s32 x) {\n    s32 a;\n\n    if (x) {\n        use(0x3003E30);\n    } else {\n        use(0x3003E30);\n    }\n}\n";
        assert!(run(arms)[0].contains("    lit_3003E30 = 0x3003E30;\n    if (x) {\n"));
        assert!(run(&arms.replacen("use(0x3003E30)", "use(1)", 1).replace("    }\n}", "    }\n    use(0x3003E30);\n}")).is_empty());
        assert!(run("void build(s32 x) {\n    s32 a;\n\n    switch (x) {\n    case 1:\n        use(0x3003E30);\n        break;\n    case 2:\n        use(0x3003E30);\n        break;\n    }\n}\n").is_empty());
        assert!(run("void build(s32 x) {\n    s32 a;\n\n    if (x) goto done;\n    use(0x3003E30);\ndone:\n    use(0x3003E30);\n}\n").is_empty());
        // a declaration in the inner block keeps its place
        let inner = "void build(s32 x) {\n    s32 a;\n\n    if (x) {\n        u32 n = 0x3003E30;\n        use(n, 0x3003E30);\n    }\n}\n";
        assert!(run(inner)[0].contains("    lit_3003E30 = 0x3003E30;\n    if (x) {\n        u32 n = lit_3003E30;\n"), "{:#?}", run(inner));
    }

    #[test]
    fn leaves_single_use_narrow_and_case_literals() {
        assert!(run("void build(s32 x) {\n    s32 a;\n\n    a = 0x80008000;\n    a += 0x12340000;\n    a += 0x12340000;\n    a += 0x7FFF;\n    a += 0x7FFF;\n}\n").is_empty());
        assert!(run("void build(s32 x) {\n    s32 a;\n\n    switch (x) {\n    case 0x12345678:\n        a = 1;\n    }\n    a = 0x12345678;\n}\n").is_empty());
    }
}
