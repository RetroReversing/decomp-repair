//! body_as_inline_helper: the whole function as a `static inline` helper of the same parameters that the function calls.
//!
//! ```text
//! void f(R *r, f32 a, f32 b) { BODY }    ->    static inline void __body(R *r, f32 a, f32 b) { BODY }
//!                                              void f(R *r, f32 a, f32 b) { __body(r, a, b); }
//! ```
//!
//! For a function that differs in its prologue only: a parameter kept across calls is copied (`mtc1 $a2, $f22`) on the
//! other side of a constant set there. GCC 2.7.2's scheduler skips the parameter copies that open the first block, but
//! only up to the first note, and a parameter read once leaves one where combine merged its copy into the read. The
//! copies after it are scheduled like any statement and end up last. An inlined body has its copies after the notes.
//! The target tells: a constant (`mtc1 $zero, $fN`, `lui`) set in the first instructions after a parameter's copy, with
//! no branch or call in between. Case: KMC GCC 2.7.2 -O2, 172 instructions: 265 -> 0, thirty other spellings no better.
//!
//! The same for one block: the guarded block that ends a `void` function, as a helper of the outer locals it reads
//! (locals only it uses move with it).
//!
//! ```text
//! T x, y; if (G.on) { x = f(p); g(x, y); }    ->    static inline void __tail_block(P *p, T y) { T x; x = f(p); g(x, y); }
//!                                                   if (G.on) { __tail_block(p, y); }
//! ```
//!
//! An inlined body forms a global's address again where the statements in place keep it in a saved register. The target
//! tells: a `lui %hi(G)` written twice, `G` read by the guard and again in the block. Case: KMC GCC 2.7.2 -O2, 177
//! instructions, 700 -> 0. Why the copy forms the address again is not confirmed in the compiler's source.
use super::c_tree::{each_expr, read, E, S};
use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "body_as_inline_helper";
const HELPER: &str = "__inline_body";
const TAIL_HELPER: &str = "__tail_block";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 230,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// A parameter copied into a kept register, then a constant set, in the first block of the target.
fn copied_before_constant(asm: &str) -> bool {
    let mut copied = false;
    let mut seen = 0;
    for line in asm.lines() {
        // `/* offset address word */  op  operands`
        let code = line.rsplit("*/").next().unwrap_or("").trim();
        let mut parts = code.split_whitespace();
        let Some(op) = parts.next() else { continue };
        if op.ends_with(':') || op.starts_with('.') || op.starts_with("glabel") || op.starts_with('#') {
            continue;
        }
        let rest: String = parts.collect();
        let operands: Vec<&str> = rest.split(',').collect();
        seen += 1;
        if op.starts_with('b') || op.starts_with('j') || seen > 40 {
            return false;
        }
        let argument = |r: &str| matches!(r, "$a0" | "$a1" | "$a2" | "$a3" | "$4" | "$5" | "$6" | "$7");
        let kept = |r: &str| r.starts_with("$s") && r != "$sp" || r.starts_with("$fs") || r.starts_with("$f2") || r.starts_with("$f3");
        match (op, &operands[..]) {
            ("mtc1", [from, to]) if argument(from) && kept(to) => copied = true,
            ("move", [to, from]) if argument(from) && kept(to) => copied = true,
            ("addu" | "or" | "daddu", [to, from, "$zero"]) if argument(from) && kept(to) => copied = true,
            ("mtc1", [from, _]) if copied && !argument(from) => return true,
            ("lui" | "li", _) if copied => return true,
            _ => {}
        }
    }
    false
}

/// The globals whose address the target forms at least twice.
fn formed_twice(asm: &str) -> BTreeSet<String> {
    let (mut once, mut twice) = (BTreeSet::new(), BTreeSet::new());
    for line in asm.lines() {
        let code = line.rsplit("*/").next().unwrap_or("").trim();
        if !code.starts_with("lui") {
            continue;
        }
        let Some(symbol) = code.split_once("%hi(").and_then(|(_, rest)| rest.split_once(')')) else { continue };
        if !once.insert(symbol.0.to_string()) {
            twice.insert(symbol.0.to_string());
        }
    }
    twice
}

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Where the identifier `word` stands in `t[from..to]`, member names apart.
fn mentions(t: &[char], word: &str, from: usize, to: usize) -> Vec<usize> {
    let w: Text = word.chars().collect();
    (from..to.saturating_sub(w.len() - 1))
        .filter(|&i| t[i..i + w.len()] == w[..] && (i == 0 || !word_char(t[i - 1])) && t.get(i + w.len()).is_none_or(|&c| !word_char(c)))
        .filter(|&i| {
            let before: Text = t[..i].iter().rev().skip_while(|c| c.is_whitespace()).take(2).copied().collect();
            before.first() != Some(&'.') && before != ['>', '-']
        })
        .collect()
}

/// The `(` or `{` that the `)` or `}` at `close` ends.
fn opener(t: &[char], close: usize) -> Option<usize> {
    let (open, shut) = if t[close] == ')' { ('(', ')') } else { ('{', '}') };
    let mut depth = 0;
    (0..=close).rev().find(|&i| {
        depth += i32::from(t[i] == shut) - i32::from(t[i] == open);
        depth == 0
    })
}

fn back(t: &[char], mut at: usize) -> usize {
    while at > 0 && t[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

/// The top-level declarations of `t[from..to]` with one plain declarator: (name, type, from, past the `;`, initialized).
fn plain_declarations(t: &[char], from: usize, to: usize) -> Vec<(String, String, usize, usize, bool)> {
    let shape = re(r"\s*((?:(?:const|unsigned|signed|struct|volatile)\s+)*[A-Za-z_]\w*)\b\s*(\**)\s*\b([A-Za-z_]\w*)\s*(=[^;=][^;]*)?;$");
    let (mut out, mut start, mut depth) = (vec![], from, 0);
    for i in from..to {
        match t[i] {
            '{' | '(' => depth += 1,
            '}' | ')' => {
                depth -= 1;
                if depth == 0 && t[i] == '}' {
                    start = i + 1;
                }
            }
            ';' if depth == 0 => {
                if let Some(m) = shape.match_at(&t[..=i], start) {
                    let part = |k: usize| -> String { t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect() };
                    let (base, stars, name) = (part(1), part(2), part(3));
                    if !matches!(base.as_str(), "return" | "goto") {
                        out.push((name, format!("{base} {stars}"), m[2].unwrap(), i + 1, m[8].is_some()));
                    }
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

/// The guarded block that ends the function, as a helper.
fn tail_block(source: &[char], name: &str, header: &[char], asm: &str) -> Option<Text> {
    let twice = formed_twice(asm);
    if twice.is_empty() || source.windows(TAIL_HELPER.len()).any(|x| x.iter().copied().eq(TAIL_HELPER.chars())) {
        return None;
    }
    let (_, func) = read(source, header, name)?;
    if func.ret.base != "void" || func.ret.ptr != 0 {
        return None;
    }
    let part = view(source, &name.chars().collect::<Text>())?;
    let (t, opening) = (&part.clean, part.opening);
    let last = back(t, part.end) - 1;
    let close = back(t, last).checked_sub(1)?;
    if t[last] != '}' || t[close] != '}' {
        return None;
    }
    let open = opener(t, close)?;
    let paren = back(t, open).checked_sub(1).filter(|&p| t[p] == ')')?;
    let condition = opener(t, paren)?;
    let keyword = back(t, condition).checked_sub(2)?;
    // an `if` of the body's own level with no `else` before it
    let level = t[opening + 1..keyword].iter().fold(0, |d, &c| d + i32::from(c == '{') - i32::from(c == '}'));
    let before = back(t, keyword);
    if t[keyword..keyword + 2] != ['i', 'f'] || level != 0 || !matches!(t[before - 1], ';' | '}' | '{') {
        return None;
    }
    let (body, body_end) = (open + 1, close);
    if ["return", "goto"].iter().any(|w| !mentions(t, w, body, body_end).is_empty()) {
        return None;
    }
    let params: BTreeSet<&str> = func.params.iter().map(|p| p.name.as_str()).collect();
    let mut locals = BTreeSet::new();
    for s in &func.body {
        if let S::Decl(v) = s {
            locals.extend(v.iter().map(|v| v.name.as_str()));
        }
    }
    let declared = plain_declarations(t, opening + 1, keyword);
    // a type only the header names reads as a product to the parser
    locals.extend(declared.iter().map(|d| d.0.as_str()));
    let forms_again = twice.iter().any(|g| {
        !locals.contains(g.as_str()) && !params.contains(g.as_str()) && !mentions(t, g, condition, paren).is_empty() && !mentions(t, g, body, body_end).is_empty()
    });
    if !forms_again {
        return None;
    }
    let signature: String = source[func.start..opening].iter().collect();
    let listed = &signature[signature.find('(')? + 1..signature.rfind(')')?];
    // every outer name the block uses, in the order it first does
    let mut used: Vec<(usize, &str)> = locals.iter().chain(&params).filter_map(|n| Some((*mentions(t, n, body, body_end).first()?, *n))).collect();
    used.sort();
    let (mut taken, mut given, mut inside, mut gone) = (vec![], vec![], String::new(), vec![]);
    for (first, local) in used {
        if params.contains(local) {
            let spelled = listed.split(',').find(|p| mentions(&p.chars().collect::<Text>(), local, 0, p.chars().count()).len() == 1)?;
            taken.push(spelled.trim().to_string());
            given.push(local.to_string());
        } else {
            let (_, ty, from, to, initialized) = declared.iter().find(|d| d.0 == local)?;
            let elsewhere = *initialized || mentions(t, local, opening + 1, open).iter().any(|i| !(*from..*to).contains(i));
            // set before anything reads it, at the block's own level
            let set = matches!(t[back(t, first) - 1], '{' | ';' | '}') && t[first + local.len()..].iter().copied().find(|c| !c.is_whitespace()) == Some('=')
                && t[first + local.len()..].iter().copied().filter(|c| !c.is_whitespace()).nth(1) != Some('=')
                && t[body..first].iter().fold(0, |d, &c| d + i32::from(c == '{') - i32::from(c == '}')) == 0;
            if !elsewhere || set {
                inside.push_str(&format!("    {ty}{local};\n"));
                if !elsewhere {
                    gone.push((*from, *to));
                }
            } else {
                taken.push(format!("{ty}{local}"));
                given.push(local.to_string());
            }
        }
        // an address of the caller's own variable would become the copy's
        if mentions(t, local, body, body_end).iter().any(|&i| {
            let amp = back(t, i);
            amp > 1 && t[amp - 1] == '&' && t[amp - 2] != '&' && given.last().is_some_and(|g| g == local)
        }) {
            return None;
        }
    }
    let inner: String = source[body..body_end].iter().collect();
    let parameters = if taken.is_empty() { "void".to_string() } else { taken.join(", ") };
    let helper = format!("static inline void {TAIL_HELPER}({parameters}) {{\n{inside}{}\n}}\n\n", inner.trim_end().trim_start_matches('\n'));
    let mut out: Text = source[..func.start].to_vec();
    out.extend(helper.chars());
    let mut at = func.start;
    gone.sort();
    for (from, to) in gone {
        // the whole line, when the declaration has it to itself
        let line = source[..from].iter().rposition(|&c| c == '\n').map_or(from, |i| i + 1);
        let alone = source[line..from].iter().all(|c| c.is_whitespace()) && source.get(to) == Some(&'\n');
        out.extend_from_slice(&source[at..if alone { line } else { from }]);
        at = to + usize::from(alone);
    }
    out.extend_from_slice(&source[at..body]);
    out.extend(format!("\n        {TAIL_HELPER}({});\n    ", given.join(", ")).chars());
    out.extend_from_slice(&source[body_end..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &str) -> Vec<(Text, Text)> {
    let mut out = whole_body(source, name, header, asm);
    let text: String = name.iter().collect();
    out.extend(tail_block(source, &text, header, asm).map(|child| (cs(FAMILY), child)));
    out
}

fn whole_body(source: &[char], name: &[char], header: &[char], asm: &str) -> Vec<(Text, Text)> {
    if !copied_before_constant(asm) {
        return vec![];
    }
    let name: String = name.iter().collect();
    let has = |w: &str| source.windows(w.len()).any(|x| x.iter().copied().eq(w.chars()));
    let Some((_, func)) = read(source, header, &name) else { return vec![] };
    // read once, a parameter leaves the note that stops the scheduler
    let mut once = false;
    for p in func.params.iter().rev().skip(1) {
        let mut reads = 0;
        each_expr(&func.body, &mut |e| reads += usize::from(matches!(e, E::Id(n) if *n == p.name)));
        once |= reads == 1;
    }
    if !once || func.params.len() < 2 || func.storage.contains("static") || has(HELPER) {
        return vec![];
    }
    let text: String = source[func.start..func.end].iter().collect();
    let Some(open) = text.find('{') else { return vec![] };
    let signature = &text[..open];
    let Some(at) = signature.find(&name) else { return vec![] };
    // an old-style definition declares its parameters behind the list
    if !signature.trim_end().ends_with(')') {
        return vec![];
    }
    let helper = format!("{}{HELPER}{}", &signature[..at], &signature[at + name.len()..]);
    let names: Vec<&str> = func.params.iter().map(|p| p.name.as_str()).collect();
    let answer = if func.ret.base == "void" && func.ret.ptr == 0 { "" } else { "return " };
    let new = format!("static inline {}{}\n\n{}{{\n    {answer}{HELPER}({});\n}}", helper, &text[open..], signature, names.join(", "));
    let mut out = source.to_vec();
    out.splice(func.start..func.end, new.chars());
    vec![(cs(FAMILY), out)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "body_as_inline_helper.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let asm: String = text(a[3]).into_iter().collect();
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &asm);
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "addiu $sp, $sp, -0x40\nsdc1 $f22, 0x38($sp)\nmtc1 $a2, $f22\nmtc1 $zero, $f6\nsw $ra, 0x30($sp)\njal g\n";
    const SOURCE: &str = "s32 g(f32);\ns32 f(f32 *r, f32 a, f32 b) {\n    r[0] = a;\n    r[1] = 0.0f;\n    g(b);\n    return g(b * r[0]);\n}\n";

    #[test]
    fn the_body_goes_into_a_helper() {
        let out = variants(&cs(SOURCE), &cs("f"), &[], ASM);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("static inline s32 __inline_body(f32 *r, f32 a, f32 b) {\n    r[0] = a;"), "{text}");
        assert!(text.ends_with("}\n\ns32 f(f32 *r, f32 a, f32 b) {\n    return __inline_body(r, a, b);\n}\n"), "{text}");
        let out = variants(&cs(&SOURCE.replace("s32 f(", "void f(").replace("return g", "g")), &cs("f"), &[], ASM);
        let text: String = out[0].1.iter().collect();
        assert!(text.ends_with("{\n    __inline_body(r, a, b);\n}\n"), "{text}");
    }

    const TAIL_ASM: &str = "lui $v0, %hi(G)\nlw $v0, %lo(G)($v0)\njal g\nlui $v0, %hi(G)\nlw $v0, %lo(G)($v0)\n";
    const TAIL: &str = "extern R G;\nvoid f(s32 n) {\n    C *c = pick(n);\n    s32 x;\n    s32 k;\n    s32 y;\n    y = c->y;\n    k = 0;\n    if (G.on && k == y) {\n        x = g(c, y);\n        if (G.still) {\n            c->a = x;\n        }\n    }\n}\n";

    #[test]
    fn the_block_that_ends_the_function_goes_into_a_helper() {
        let made = |source: &str, asm: &str| -> Vec<String> { variants(&cs(source), &cs("f"), &[], asm).iter().map(|x| x.1.iter().collect()).collect() };
        let out = made(TAIL, TAIL_ASM);
        assert_eq!(out, [TAIL
            .replace("    s32 x;\n", "")
            .replace("void f(s32 n)", "static inline void __tail_block(C *c, s32 y) {\n    s32 x;\n        x = g(c, y);\n        if (G.still) {\n            c->a = x;\n        }\n}\n\nvoid f(s32 n)")
            .replace("k == y) {\n        x = g(c, y);\n        if (G.still) {\n            c->a = x;\n        }\n    }", "k == y) {\n        __tail_block(c, y);\n    }")]);
        // the address formed once, the word not read again, a return in the block, an address of a shared local
        assert!(made(TAIL, &TAIL_ASM.replace("jal g\nlui $v0, %hi(G)", "jal g")).is_empty());
        assert!(made(&TAIL.replace("if (G.still)", "if (x)"), TAIL_ASM).is_empty());
        assert!(made(&TAIL.replace("c->a = x;", "return;"), TAIL_ASM).is_empty());
        assert!(made(&TAIL.replace("c->a = x;", "h(&y);"), TAIL_ASM).is_empty());
    }

    #[test]
    fn only_with_a_copy_before_a_constant_and_a_parameter_read_once() {
        assert!(variants(&cs(SOURCE), &cs("f"), &[], &ASM.replace("mtc1 $a2, $f22\nmtc1 $zero, $f6", "mtc1 $zero, $f6\nmtc1 $a2, $f22")).is_empty());
        assert!(variants(&cs(&SOURCE.replace("r[0] = a;", "r[0] = a * a;")), &cs("f"), &[], ASM).is_empty());
    }
}
