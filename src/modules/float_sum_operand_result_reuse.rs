//! A float sum passed as a call argument, kept in a register of its own by writing a later value into the sum's dead
//! operand.
//!
//! KMC gcc 2.7.2 (`-O2 -g`), a 29-instruction N64 slot handler: `x = a + b;` and `y = p->f + 1.5707963f;` both passed to
//! one call. combine.c folds each single-use sum into its argument copy (`$a1`/`$a2`), so local-alloc never sees `x`,
//! and the load's pseudo takes the low float register the target gives the sum (5 register rows, 25). Three edits
//! that are each no better alone close it:
//! - the second value is written into `a` (dead after the sum): `a` is set between the sum and its use, so
//!   `use_crosses_set_p` stops combine folding `x` into the argument copy and `x` becomes a quantity of its own;
//! - the sum goes in a `do { } while (0);`, which weights `x`'s references so local-alloc colours it before the load;
//! - the load is staged into a local first (`t = p->f;`), so the first scheduler keeps it above the sum.
//! 25 -> 0. Each child is that whole combination for one dead operand (`a` or `b`); the judge keeps the right one.
//! Initialised declarations in the function's leading declaration block become plain declarations followed by
//! assignments in the same order, so the statements the rewrite moves stay legal C89.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_sum_operand_result_reuse",
    families: &["float_sum_operand_result_reuse"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_sum_operand_result_reuse";
const FLOAT_TYPES: [&str; 2] = ["f32", "float"];

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && chars.all(is_ident_char)
}

/// Whether `text` names `word` as a whole identifier.
fn mentions(text: &str, word: &str) -> bool {
    let t: Vec<char> = text.chars().collect();
    let w: Vec<char> = word.chars().collect();
    if w.is_empty() || t.len() < w.len() {
        return false;
    }
    (0..=t.len() - w.len()).any(|i| {
        t[i..i + w.len()] == w[..]
            && (i == 0 || !is_ident_char(t[i - 1]))
            && (i + w.len() == t.len() || !is_ident_char(t[i + w.len()]))
    })
}

/// `text` with every whole-word `from` replaced by `to`.
fn rename(text: &str, from: &str, to: &str) -> String {
    let t: Vec<char> = text.chars().collect();
    let f: Vec<char> = from.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < t.len() {
        if i + f.len() <= t.len()
            && t[i..i + f.len()] == f[..]
            && (i == 0 || !is_ident_char(t[i - 1]))
            && (i + f.len() == t.len() || !is_ident_char(t[i + f.len()]))
        {
            out.push_str(to);
            i += f.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// The function's body as (index of the line holding its `{`, index of the line holding its `}`), when the
/// definition's braces each end a line of their own.
fn body_lines(lines: &[String], name: &str) -> Option<(usize, usize)> {
    let open = lines.iter().position(|l| {
        let t = l.trim_end();
        t.ends_with('{') && t.contains('(') && mentions(t.split('(').next().unwrap_or(""), name)
    })?;
    let mut depth = 0i32;
    for (k, line) in lines.iter().enumerate().skip(open) {
        for c in line.chars() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((open, k));
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// A one-declarator declaration line: (indent, type, name, initialiser).
fn declaration(line: &str) -> Option<(String, String, String, Option<String>)> {
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    let (lhs, init) = match t.find('=') {
        Some(k) => (t[..k].trim(), Some(t[k + 1..].trim().to_string())),
        None => (t.trim(), None),
    };
    if lhs.contains([',', '[', '(']) || init.as_deref().is_some_and(|i| i.starts_with('=')) {
        return None;
    }
    let split = lhs.rfind(|c: char| c.is_whitespace() || c == '*')?;
    let (ty, name) = (lhs[..=split].trim(), lhs[split + 1..].trim());
    let words: Vec<&str> = ty.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
    if !is_ident(name) || words.is_empty() || !words.iter().all(|w| is_ident(w)) {
        return None;
    }
    if matches!(words[0], "return" | "goto" | "case" | "else" | "do" | "if" | "while" | "for" | "switch") {
        return None;
    }
    Some((indent, ty.to_string(), name.to_string(), init))
}

/// The body's lines with the leading declaration block's initialisers moved below it, in order.
fn split_initialisers(body: &[String]) -> Vec<String> {
    let mut decls = vec![];
    let mut inits = vec![];
    let mut k = 0;
    while k < body.len() {
        if body[k].trim().is_empty() {
            k += 1;
            continue;
        }
        match declaration(&body[k]) {
            Some((indent, ty, name, init)) => {
                let gap = if ty.ends_with('*') { "" } else { " " };
                decls.push(format!("{indent}{ty}{gap}{name};"));
                if let Some(init) = init {
                    inits.push(format!("{indent}{name} = {init};"));
                }
                k += 1;
            }
            None => break,
        }
    }
    let mut out = decls;
    out.extend(inits);
    out.extend(body[k..].iter().cloned());
    out
}

/// `x = a + b;` as (indent, x, a, b).
fn sum_statement(line: &str) -> Option<(String, String, String, String)> {
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let t = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = t.split_once('=')?;
    let (a, b) = rhs.split_once('+')?;
    let (lhs, a, b) = (lhs.trim(), a.trim(), b.trim());
    if rhs.starts_with('=') || !is_ident(lhs) || !is_ident(a) || !is_ident(b) || a == b || lhs == a || lhs == b {
        return None;
    }
    Some((indent, lhs.to_string(), a.to_string(), b.to_string()))
}

/// `y = E + K;` as (indent, y, E, K): `E` a memory read with no call, `K` a float literal or a name.
fn staged_statement(line: &str) -> Option<(String, String, String, String)> {
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let t = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = t.split_once('=')?;
    let lhs = lhs.trim();
    let k = rhs.rfind('+')?;
    let (e, lit) = (rhs[..k].trim(), rhs[k + 1..].trim());
    if rhs.starts_with('=') || !is_ident(lhs) || e.is_empty() || lit.is_empty() {
        return None;
    }
    let literal = lit.trim_end_matches(['f', 'F']);
    let is_float = !literal.is_empty() && literal.chars().all(|c| c.is_ascii_digit() || c == '.') && literal.contains('.');
    if !is_float && !is_ident(lit) {
        return None;
    }
    // A read through a pointer or a field, not a call or an assignment.
    let field = e.starts_with("M2C_FIELD(");
    let reads_memory = e.contains("->") || e.starts_with('*') || e.contains('[') || field;
    let calls = !field && e.contains('(');
    if !reads_memory || calls || e.contains('=') || e.contains("++") || e.contains("--") {
        return None;
    }
    Some((indent, lhs.to_string(), e.to_string(), lit.to_string()))
}

fn float_local(body: &[String], name: &str) -> bool {
    body.iter().any(|l| {
        matches!(declaration(l), Some((_, ty, n, None)) if n == name && FLOAT_TYPES.contains(&ty.as_str()))
    }) && !body.iter().any(|l| l.replace(' ', "").contains(&format!("&{name}")))
}

fn fresh(body: &[String], base: &str) -> String {
    let mut k = 0;
    loop {
        let name = if k == 0 { base.to_string() } else { format!("{base}{k}") };
        if !body.iter().any(|l| mentions(l, &name)) {
            return name;
        }
        k += 1;
    }
}

/// Whether a statement between the sum and the staged value is a plain local copy (it cannot change what `E` reads).
fn plain_copy(line: &str) -> bool {
    let t = line.trim();
    t.is_empty()
        || t.strip_suffix(';')
            .and_then(|t| t.split_once('='))
            .is_some_and(|(l, r)| is_ident(l.trim()) && !r.contains('(') && !r.starts_with('='))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let Some((open, close)) = body_lines(&lines, &name) else { return vec![] };
    if lines[open + 1..close].iter().any(|l| l.contains("volatile") || l.contains("goto") || l.contains("asm")) {
        return vec![];
    }
    let body = split_initialisers(&lines[open + 1..close]);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (i, line) in body.iter().enumerate() {
        let Some((ind1, x, a, b)) = sum_statement(line) else { continue };
        if ![&x, &a, &b].iter().all(|w| float_local(&body, w)) {
            continue;
        }
        for j in i + 1..body.len().min(i + 4) {
            let Some((_, y, e, lit)) = staged_statement(&body[j]) else {
                if !plain_copy(&body[j]) {
                    break;
                }
                continue;
            };
            if y == x || !float_local(&body, &y) || [&a, &b, &x, &y].iter().any(|w| mentions(&e, w)) {
                continue;
            }
            if body[i + 1..j].iter().any(|l| [&a, &b, &x, &y].iter().any(|w| mentions(l, w))) {
                continue;
            }
            for operand in [&a, &b] {
                // The operand is dead after the sum: nothing past it names it.
                if !float_local(&body, operand) || body[i + 1..].iter().any(|l| mentions(l, operand)) {
                    continue;
                }
                let stage = fresh(&body, "staged");
                let mut child: Vec<String> = vec![];
                for (k, l) in body.iter().enumerate() {
                    if k == i {
                        child.push(format!("{ind1}{stage} = {e};"));
                        child.push(format!("{ind1}do {{ {x} = {a} + {b}; }} while (0);"));
                    } else if k == j {
                        let ind2: String = l.chars().take_while(|c| c.is_whitespace()).collect();
                        child.push(format!("{ind2}{operand} = {stage} + {lit};"));
                    } else if k > j {
                        child.push(rename(l, &y, operand));
                    } else if matches!(declaration(l), Some((_, _, n, None)) if n == y) {
                        continue;
                    } else {
                        child.push(l.clone());
                    }
                }
                // The staged local is declared beside the sum's own declaration.
                let Some(at) = child.iter().position(|l| matches!(declaration(l), Some((_, _, n, None)) if n == x)) else {
                    continue;
                };
                let ty = declaration(&child[at]).map(|d| d.1).unwrap_or_else(|| "f32".to_string());
                let indent: String = child[at].chars().take_while(|c| c.is_whitespace()).collect();
                child.insert(at + 1, format!("{indent}{ty} {stage};"));
                let mut all: Vec<String> = lines[..=open].to_vec();
                all.extend(child);
                all.extend(lines[close..].iter().cloned());
                out.push((cs(FAMILY), all.join("\n").chars().collect()));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_sum_operand_result_reuse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        let s: Vec<char> = src.chars().collect();
        variants(&s, &cs(name)).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    const SLOT: &str = "void call(void *, f32, f32, s32);\nextern void *gP;\nextern s32 D;\n\
s32 f(void *arg0) {\n    f32 unset_f0;\n    f32 unset_f2;\n    f32 x = unset_f2 + unset_f0;\n    \
f32 y = M2C_FIELD(arg0, f32 *, 0x78) + 1.5707963f;\n    void *player = gP;\n    D = 0;\n    \
call(player, x, y, 1);\n    return 0;\n}\n";

    #[test]
    fn writes_the_second_value_into_each_dead_operand() {
        let out = run(SLOT, "f");
        assert_eq!(out.len(), 2, "{out:#?}");
        // The combination the slot handler matched with (KMC gcc 2.7.2 -O2 -g, 25 -> 0).
        let want = "s32 f(void *arg0) {\n    f32 unset_f0;\n    f32 unset_f2;\n    f32 x;\n    f32 staged;\n    \
void *player;\n    staged = M2C_FIELD(arg0, f32 *, 0x78);\n    do { x = unset_f2 + unset_f0; } while (0);\n    \
unset_f2 = staged + 1.5707963f;\n    player = gP;\n    D = 0;\n    call(player, x, unset_f2, 1);\n    return 0;\n}\n";
        assert!(out.iter().any(|c| c.ends_with(want)), "{out:#?}");
        assert!(out.iter().any(|c| c.contains("unset_f0 = staged + 1.5707963f;") && c.contains("call(player, x, unset_f0, 1);")));
    }

    #[test]
    fn keeps_an_operand_read_later() {
        let src = SLOT.replace("D = 0;", "D = (s32) unset_f0;");
        let out = run(&src, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("unset_f2 = staged"));
    }

    #[test]
    fn ignores_calls_and_integer_sums() {
        assert!(run(&SLOT.replace("M2C_FIELD(arg0, f32 *, 0x78)", "g(arg0)"), "f").is_empty());
        assert!(run(&SLOT.replace("f32 unset_f0;", "s32 unset_f0;"), "f").is_empty());
        assert!(run(SLOT, "g").is_empty());
    }
}
