//! Rust-only repair: two chained default/override pairs that m2c wrote with the shared value folded into each arm,
//! rewritten so each pair reads one local the arms share, the result landing back in the variable the chain started
//! from.
//!
//! m2c writes `y = (x - 7); if (c) { y = (x - 7) - 0xF; }  x = ((y & 0xFF) % 3U) + 7; if (c) { x = ((y & 0xFF) %
//! 3U) + 0xA; }`. Written that way the compiler folds `(x - 7) - 0xF` into one `addiu -0x16` and keeps the `% 3`
//! value in a register of its own. The target (SN 2.8.1, `-G0 -mips3 -O2`, a 34-instruction table lookup in a
//! bowling game) computes `x - 7` once, then `move`s it or subtracts 0xF from it in the branch's delay slot, and adds
//! 7 or 0xA to one remainder: the original source held each shared value in a local and wrote the result back into
//! the chain's first variable (`y = x - 7; x = y; if (c) x = y - 15; y = x % 3; x = y + 7; if (c) x = y + 10;`).
//!
//! Three more edits only paid off together with that one (each alone left the score at 370 or worse, together 0),
//! so the full child carries them all: both locals retyped `u8` when the chain masks with `& 0xFF` (the byte
//! arithmetic the masks stand for), the first shared value computed before the condition's load at the head of its
//! block, and a staged copy of that load (`T t; t = LOAD; c = t;`) collapsed into one assignment. Hypothesis, not
//! read from the compiler: the staged copy and the late subtraction gave the condition and the base registers
//! other than the target's. Partial children are offered too.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use crate::index;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "override_pair_shared_base",
    families: &["override_pair_shared_base"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uU]?";
const TYPE: &str = r"(?:[su](?:8|16|32)|(?:unsigned\s+)?int|(?:unsigned\s+)?short)";

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn squash(t: &str) -> String {
    t.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The expression without one pair of parentheses around all of it.
fn bare(t: &str) -> String {
    let t = t.trim();
    if t.starts_with('(') && t.ends_with(')') {
        let mut depth = 0i32;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i != t.len() - 1 {
                        return t.to_string();
                    }
                }
                _ => {}
            }
        }
        return t[1..t.len() - 1].trim().to_string();
    }
    t.to_string()
}

fn mentions(t: &str, name: &str) -> bool {
    re(&format!(r"\b{name}\b")).search(&cs(t), 0).is_some()
}

fn replace_word(t: &str, from: &str, to: &str) -> String {
    let chars = cs(t);
    let mut out = String::new();
    let mut last = 0;
    for m in finditer(&re(&format!(r"\b{from}\b")), &chars, 0, chars.len()) {
        let (a, b) = span(&m, 0);
        out.push_str(&text(&chars[last..a]));
        out.push_str(to);
        last = b;
    }
    out.push_str(&text(&chars[last..]));
    out
}

/// `(base, op, constant)` for `base + K` / `base - K` with `base` given.
fn offset_of(expr: &str, base: &str) -> Option<(char, String)> {
    let e = bare(expr);
    let m = re(&format!(r"^(.*?)\s*([+-])\s*({NUMBER})$")).match_at(&cs(&e), 0)?;
    let chars = cs(&e);
    if squash(&bare(&text(group(&chars, &m, 1)))) != squash(&bare(base)) {
        return None;
    }
    Some((group(&chars, &m, 2)[0], text(group(&chars, &m, 3))))
}

struct Pair {
    start: usize,
    end: usize,
    indent: String,
    var: String,
    default: String,
    cond: String,
    over: String,
}

fn pairs(clean: &[char], source: &[char], from: usize, to: usize) -> Vec<Pair> {
    let pattern = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*([^;{{}}]+);\s*if\s*\(([^;{{}}]+)\)\s*\{{\s*({IDENT})\s*=\s*([^;{{}}]+);\s*\}}"
    ));
    finditer(&pattern, clean, from, to)
        .into_iter()
        .filter(|m| group(clean, m, 2) == group(clean, m, 5))
        .filter(|m| !re(r"^\s*else\b").match_at(clean, span(m, 0).1).is_some())
        .map(|m| Pair {
            start: span(&m, 0).0,
            end: span(&m, 0).1,
            indent: text(group(clean, &m, 1)),
            var: text(group(clean, &m, 2)),
            default: text(&source[span(&m, 3).0..span(&m, 3).1]),
            cond: text(&source[span(&m, 4).0..span(&m, 4).1]),
            over: text(&source[span(&m, 6).0..span(&m, 6).1]),
        })
        .collect()
}

fn block_open(clean: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = at;
    while i > 0 {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn proposed(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_text = text(&clean[part.opening + 1..part.end - 1]);
    let found = pairs(clean, source, part.opening + 1, part.end - 1);
    let mut out = Vec::new();
    for w in found.windows(2) {
        let (one, two) = (&w[0], &w[1]);
        if clean[one.end..two.start].iter().any(|c| !c.is_whitespace()) {
            continue;
        }
        let (y, x) = (one.var.clone(), two.var.clone());
        if x == y || squash(&one.cond) != squash(&two.cond) {
            continue;
        }
        // First pair: y = E1; if (c) y = (E1) op K, with E1 reading x.
        let Some((op, k)) = offset_of(&one.over, &one.default) else {
            continue;
        };
        if !mentions(&one.default, &x) || mentions(&one.default, &y) || mentions(&one.cond, &x) || mentions(&one.cond, &y) {
            continue;
        }
        // Second pair: x = A + c1; if (c) x = A + c2, with A reading y (and not x).
        let m1 = re(&format!(r"^(.*?)\s*\+\s*({NUMBER})$")).match_at(&cs(&bare(&two.default)), 0);
        let Some(m1) = m1 else { continue };
        let d2 = cs(&bare(&two.default));
        let shared = bare(&text(group(&d2, &m1, 1)));
        let c1 = text(group(&d2, &m1, 2));
        let Some(('+', c2)) = offset_of(&two.over, &shared) else {
            continue;
        };
        if !mentions(&shared, &y) || mentions(&shared, &x) {
            continue;
        }
        if re(&format!(r"(?&)\s*\(?\s*(?:{x}|{y})\b")).search(&cs(&body_text), 0).is_some() {
            continue;
        }
        let ind = &one.indent;
        let first = format!("{ind}{y} = {};\n", bare(&one.default));
        let chain = |with_first: bool| {
            let mut s = String::new();
            if with_first {
                s.push_str(&first);
            }
            s.push_str(&format!(
                "{ind}{x} = {y};\n{ind}if ({c})\n{ind}{{\n{ind}  {x} = {y} {op} {k};\n{ind}}}\n{ind}{y} = {a};\n{ind}{x} = {y} + {c1};\n{ind}if ({c})\n{ind}{{\n{ind}  {x} = {y} + {c2};\n{ind}}}",
                c = one.cond.trim(),
                a = replace_word(&shared, &y, &x),
            ));
            s
        };
        let core = [&source[..one.start], &cs(&chain(true)), &source[two.end..]].concat();
        let mut children = vec![core.clone()];
        let masked = squash(&shared).contains(&format!("{y}&0xFF")) || squash(&shared).contains(&format!("{y}&255"));
        let retype = |t: &[char]| -> Option<Vec<char>> {
            let mut t = t.to_vec();
            for v in [&x, &y] {
                let decl = re_m(&format!(r"^([ \t]*){TYPE}(\s+{v}\s*;)"));
                let m = decl.search(&t, 0)?;
                let (a, b) = span(&m, 0);
                let repl = format!("{}u8{}", text(group(&t, &m, 1)), text(group(&t, &m, 2)));
                t = [&t[..a], &cs(&repl), &t[b..]].concat();
            }
            Some(t)
        };
        if masked {
            if let Some(t) = retype(&core) {
                children.push(t);
            }
        }
        // Head of the block: the first value before the statements that lead up to the pairs, after the
        // declarations, with a staged copy of a load collapsed.
        if let Some(open) = block_open(clean, one.start) {
            let lead = text(&source[open + 1..one.start]);
            if !mentions(&lead, &x) && !mentions(&lead, &y) {
                let mut lead = lead;
                let staged = re_m(&format!(
                    r"^([ \t]*){TYPE}\s+({IDENT})\s*;\s*\n(?:[ \t]*\n)*[ \t]*({IDENT})\s*=\s*([^;{{}}]+);\s*\n[ \t]*({IDENT})\s*=\s*({IDENT})\s*;"
                ));
                let lc = cs(&lead);
                if let Some(m) = staged.search(&lc, 0) {
                    let t = text(group(&lc, &m, 2));
                    let uses = re(&format!(r"\b{t}\b"));
                    if t == text(group(&lc, &m, 3))
                        && t == text(group(&lc, &m, 6))
                        && finditer(&uses, &cs(&body_text), 0, body_text.chars().count()).len() == 3
                    {
                        let (a, b) = span(&m, 0);
                        let repl = format!(
                            "{}{} = {};",
                            text(group(&lc, &m, 1)),
                            text(group(&lc, &m, 5)),
                            text(group(&lc, &m, 4))
                        );
                        lead = text(&[&lc[..a], &cs(&repl), &lc[b..]].concat());
                    }
                }
                // Insert after the leading declarations.
                let lines: Vec<&str> = lead.split_inclusive('\n').collect();
                let decl = re(&format!(r"^\s*{TYPE}\s+{IDENT}\s*;\s*$"));
                let mut at = 0;
                while at < lines.len() && (lines[at].trim().is_empty() || decl.match_at(&cs(lines[at]), 0).is_some()) {
                    at += 1;
                }
                let head = lines[..at].concat();
                let rest = lines[at..].concat();
                let hoisted = format!("{head}{first}{rest}");
                let full = [&source[..open + 1], &cs(&hoisted), &cs(&chain(false)), &source[two.end..]].concat();
                if masked {
                    if let Some(t) = retype(&full) {
                        children.push(t);
                    }
                }
                children.push(full);
            }
        }
        for c in children {
            if c != source && !out.iter().any(|(_, o): &(Vec<char>, Vec<char>)| *o == c) {
                out.push((cs(REPAIR_META.module), c));
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let key = format!("override_pair_shared_base.variants\0{}", text(name));
    index::cached(source, &key, || proposed(source, name))
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "override_pair_shared_base.variants" => {
            let result = variants(&text(args[0]), &text(args[1]));
            Some(list(&result, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = "void f(void *arg0, s32 arg1, f64 *arg2) {
  s32 temp_t1;
  s32 var_t0_2;
  s32 var_t0;
  var_t0 = (*(u8 *)((s8 *)arg0 + 0x19));
  if (var_t0 >= 7U)
  {
    s32 temp;
    temp = *(s32 *)((s8 *)arg0 + 0x24);
    temp_t1 = temp;
    var_t0_2 = (var_t0 - 7);
    if (temp_t1 != 0)
    {
      var_t0_2 = (var_t0 - 7) - 0xF;
    }
    var_t0 = (((var_t0_2 & 0xFF) % 3U)) + 7;
    if (temp_t1 != 0)
    {
      var_t0 = ((var_t0_2 & 0xFF) % 3U) + 0xA;
    }
  }
  *arg2 = *(f64 *)((arg1 * 0x10) + ((var_t0 & 0xFF) << 5));
}
";

    fn children(input: &str) -> Vec<String> {
        variants(&cs(input), &cs("f")).into_iter().map(|(_, c)| text(&c)).collect()
    }

    #[test]
    fn offers_the_combined_child() {
        let out = children(INPUT);
        let want = "  u8 var_t0_2;
  u8 var_t0;
  var_t0 = (*(u8 *)((s8 *)arg0 + 0x19));
  if (var_t0 >= 7U)
  {
    var_t0_2 = var_t0 - 7;
    temp_t1 = *(s32 *)((s8 *)arg0 + 0x24);
    var_t0 = var_t0_2;
    if (temp_t1 != 0)
    {
      var_t0 = var_t0_2 - 0xF;
    }
    var_t0_2 = ((var_t0 & 0xFF) % 3U);
    var_t0 = var_t0_2 + 7;
    if (temp_t1 != 0)
    {
      var_t0 = var_t0_2 + 0xA;
    }
  }";
        assert!(out.iter().any(|c| c.contains(want)), "{out:#?}");
        assert!(out.len() >= 3);
    }

    #[test]
    fn declines_unrelated_pairs() {
        let other = INPUT.replace("var_t0_2 = (var_t0 - 7) - 0xF;", "var_t0_2 = (var_t0 - 8) - 0xF;");
        assert!(children(&other).is_empty());
        let cond = INPUT.replacen("if (temp_t1 != 0)\n    {\n      var_t0 =", "if (arg1 != 0)\n    {\n      var_t0 =", 1);
        assert!(children(&cond).is_empty());
        let escaped = INPUT.replace("  *arg2 =", "  g(&var_t0);\n  *arg2 =");
        assert!(children(&escaped).is_empty());
    }
}
