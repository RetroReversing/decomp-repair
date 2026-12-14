//! increment_into_call_argument: a counter's read-modify-write written as statements just before a call whose argument
//! reads the counter, folded into that argument as `(X)++` (or `++(X)`).
//!
//! An N64 game built with SN GCC 2.8.1 (`-G0 -mips3 -O2`) passes `(*p)++ * 7 + 15` to a call: the target loads `*p`
//! once, computes the argument from the old value and stores `old + 1` after the argument's stack store, in the call's
//! delay region. m2c writes the read-modify-write as two statements before the call (`t = *p; *p = t + 1;`) and the
//! argument as a reread of `*p`, so the store lands before the argument is computed and the add before the shift
//! (270 -> 0 with the post-increment inside the argument). No family moved a counter step into a call argument:
//! `call_arg_postinc_statement` and `deref_postinc_split` go the other way, and `call_arg_deref_postinc` only steps a
//! local pointer read through as `*p++`.
//!
//! Shapes read (one statement per line, the three adjacent):
//! - `T = X; X = T + 1; call(... X or T ...);` with `T` read nowhere else: children `(X)++` and `++(X)` in place of the
//!   argument's `X`, or `(X)++` in place of its `T`;
//! - `X = X + 1;` / `X += 1;` / `X++;` / `++X;` then the call reading `X`: children `++(X)` and `(X)++`.
//!
//! m2c reads the argument after the store, so its `X` is the new value, `++(X)`; the target above computed it from the
//! old one, which m2c had misplaced: both children are offered and the judge picks. The call must read the counter
//! exactly once, and nothing else on the call's line may name the temporary.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "increment_into_call_argument",
    families: &["increment_into_call_argument"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "increment_into_call_argument";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Spaces taken out: the counter is compared by its spelling, whatever the spacing.
fn squash(t: &str) -> String {
    t.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Byte offsets (char indices) of every occurrence of `needle` in `hay` that is not part of a longer identifier.
fn occurrences(hay: &[char], needle: &[char]) -> Vec<usize> {
    let mut out = vec![];
    if needle.is_empty() || hay.len() < needle.len() {
        return out;
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for i in 0..=hay.len() - needle.len() {
        if hay[i..i + needle.len()] != *needle {
            continue;
        }
        if word(needle[0]) && i > 0 && word(hay[i - 1]) {
            continue;
        }
        let end = i + needle.len();
        if word(needle[needle.len() - 1]) && end < hay.len() && word(hay[end]) {
            continue;
        }
        // `X` must not be the tail of a member access or a longer path (`q->X`, `a.X`), nor followed by one.
        let before = hay[..i].iter().rev().find(|c| !c.is_whitespace()).copied();
        if matches!(before, Some('.')) || (i >= 2 && hay[i - 2] == '-' && hay[i - 1] == '>') {
            continue;
        }
        let after: String = hay[end..].iter().filter(|c| !c.is_whitespace()).take(2).collect();
        if after.starts_with('.') || after.starts_with("->") || after.starts_with('[') || after.starts_with("++") || after.starts_with("--") {
            continue;
        }
        if after.starts_with('=') && !after.starts_with("==") {
            continue;
        }
        out.push(i);
    }
    out
}

/// The lvalue a plain step statement adds one to: `X = X + 1;`, `X += 1;`, `X++;`, `++X;`.
fn step(line: &str) -> Option<String> {
    let t = line.trim();
    let t = t.strip_suffix(';')?.trim();
    if let Some(x) = t.strip_suffix("++") {
        return Some(x.trim().to_string());
    }
    if let Some(x) = t.strip_prefix("++") {
        return Some(x.trim().to_string());
    }
    if let Some((x, one)) = t.split_once("+=") {
        return matches!(one.trim(), "1" | "0x1").then(|| x.trim().to_string());
    }
    let (x, rhs) = t.split_once('=')?;
    let (x, rhs) = (x.trim(), squash(rhs));
    let sx = squash(x);
    let operand = rhs.strip_suffix("+1").or_else(|| rhs.strip_prefix("1+"))?;
    // `X = T + 1` (a temporary, checked by the caller) or `X = X + 1`.
    (operand == sx || re(&format!(r"\A{IDENT}\Z")).search(&cs(operand), 0).is_some()).then(|| x.to_string())
}

/// `T = X;` with `T` an identifier.
fn copy(line: &str) -> Option<(String, String)> {
    let t = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = t.split_once('=')?;
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    if rhs.starts_with('=') || lhs.ends_with(['!', '<', '>', '+', '-', '*', '/', '&', '|', '^', '%']) {
        return None;
    }
    re(&format!(r"\A{IDENT}\Z")).search(&cs(lhs), 0)?;
    Some((lhs.to_string(), rhs.to_string()))
}

/// An lvalue simple enough to step in place: an identifier, `*p`, `p->f`, `a.f`, `M2C_FIELD(...)`, or `a[i]` of those.
fn lvalue(x: &str) -> bool {
    !x.is_empty()
        && !x.contains(['=', ';', '?', ',', '+', '<', '&', '|', '"', '{', '}'])
        && !x.replace("->", "").contains('>')
        && !x.contains("++")
        && !x.contains("--")
        && (re(&format!(r"\A\**\s*\(?\s*\**\s*{IDENT}")).search(&cs(x), 0).is_some() || x.starts_with("M2C_FIELD("))
}

/// The call on this line: `[v = ]f(...);`. Returns where its argument list opens and shuts (indices into `line`).
fn call(line: &[char]) -> Option<(usize, usize)> {
    let t = s(line);
    let m = re(&format!(r"\A\s*(?:{IDENT}\s*=\s*)?{IDENT}\s*\(")).search(&cs(&t), 0)?;
    let open = m[1].unwrap() - 1;
    let mut depth = 0i32;
    for (i, &c) in line.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    let rest: String = line[i + 1..].iter().collect();
                    return (rest.trim() == ";").then_some((open, i));
                }
            }
            _ => {}
        }
    }
    None
}

fn wrap(x: &str) -> String {
    if re(&format!(r"\A{IDENT}\Z")).search(&cs(x), 0).is_some() {
        x.to_string()
    } else {
        format!("({x})")
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    if hi <= lo {
        return vec![];
    }
    // Lines of the body: (start, end without the newline).
    let mut lines = vec![];
    let mut start = lo;
    for i in lo..hi {
        if part.clean[i] == '\n' {
            lines.push((start, i));
            start = i + 1;
        }
    }
    lines.push((start, hi));
    let body = &part.clean[lo..hi];
    let text = |(a, b): (usize, usize)| s(&part.clean[a..b]);
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |out: &mut Vec<(Text, Text)>, child: Text| {
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    };
    for k in 0..lines.len() {
        if out.len() >= LIMIT {
            break;
        }
        // The call line, and the statements right before it (blank lines skipped).
        let Some((open, shut)) = call(&part.clean[lines[k].0..lines[k].1]) else { continue };
        let (args_lo, args_hi) = (lines[k].0 + open + 1, lines[k].0 + shut);
        let prev: Vec<usize> = (0..k).rev().filter(|&j| !text(lines[j]).trim().is_empty()).take(2).collect();
        let Some(&j1) = prev.first() else { continue };
        let Some(x) = step(&text(lines[j1])) else { continue };
        if !lvalue(&x) {
            continue;
        }
        let xs = cs(&x);
        let args = &part.clean[args_lo..args_hi];
        let reads_x = occurrences(args, &xs);
        let removal = |j: usize| (lines[j].0, (lines[j].1 + 1).min(hi), Text::new());
        // `T = X; X = T + 1;`: the step's right-hand side names the temporary.
        if let Some(&j0) = prev.get(1) {
            if let Some((t, x0)) = copy(&text(lines[j0])) {
                let rhs = text(lines[j1]);
                let rhs = squash(rhs.split_once('=').map_or("", |(_, r)| r));
                if squash(&x0) == squash(&x) && (rhs == format!("{t}+1;") || rhs == format!("1+{t};")) {
                    let tt = cs(&t);
                    let reads_t = occurrences(args, &tt);
                    let uses = occurrences(body, &tt).len();
                    // Declaration of T, removed once nothing reads it.
                    let decl = lines.iter().copied().find(|&l| {
                        re(&format!(r"\A\s*(?:[A-Za-z_][\w]*\s+)+\**\s*{t}\s*;\s*\Z")).search(&part.clean[l.0..l.1], 0).is_some()
                    });
                    let mut base = vec![removal(j0), removal(j1)];
                    let declared = usize::from(decl.is_some());
                    if let Some(d) = decl {
                        base.push(removal(lines.iter().position(|&l| l == d).unwrap()));
                    }
                    // T read in the step, its declaration, and at most the one argument (`occurrences` skips the copy's store).
                    if reads_t.is_empty() && reads_x.len() == 1 && uses == 1 + declared {
                        for form in [format!("{}++", wrap(&x)), format!("++{}", wrap(&x))] {
                            let mut e = base.clone();
                            e.push((args_lo + reads_x[0], args_lo + reads_x[0] + xs.len(), cs(&form)));
                            push(&mut out, edit(source, &e));
                        }
                    } else if reads_t.len() == 1 && reads_x.is_empty() && uses == 2 + declared {
                        let mut e = base.clone();
                        e.push((args_lo + reads_t[0], args_lo + reads_t[0] + tt.len(), cs(&format!("{}++", wrap(&x)))));
                        push(&mut out, edit(source, &e));
                    }
                    continue;
                }
            }
        }
        let rhs = text(lines[j1]);
        let plain = rhs.split_once('=').map_or(true, |(l, r)| l.ends_with('+') || squash(r).starts_with(&squash(&x)) || squash(r).ends_with(&format!("+{};", squash(&x))));
        if plain && reads_x.len() == 1 {
            for form in [format!("++{}", wrap(&x)), format!("{}++", wrap(&x))] {
                let e = vec![removal(j1), (args_lo + reads_x[0], args_lo + reads_x[0] + xs.len(), cs(&form))];
                push(&mut out, edit(source, &e));
            }
        }
    }
    out
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "increment_into_call_argument.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void f(s32 *arg0) {
    s32 temp_v1;
    s32 temp_v1_2;

    temp_v1 = *arg0;
    if (temp_v1 < 0x22) {
        if (temp_v1 > 0) {
            g(&D, 0, 0xFD, 0, ((temp_v1 - 1) * 7) + 0x13, 3);
        }
        temp_v1_2 = *arg0;
        *arg0 = temp_v1_2 + 1;
        g(&D, 0, 1, 0, ((*arg0) * 7) + 0xF, 7);
    }
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, c)| s(&c)).collect()
    }

    #[test]
    fn folds_the_temporary_step_into_the_argument() {
        let found = children(DRAFT);
        assert_eq!(found.len(), 2, "{found:?}");
        let want = "    temp_v1 = *arg0;
    if (temp_v1 < 0x22) {
        if (temp_v1 > 0) {
            g(&D, 0, 0xFD, 0, ((temp_v1 - 1) * 7) + 0x13, 3);
        }
        g(&D, 0, 1, 0, (((*arg0)++) * 7) + 0xF, 7);
    }
}
";
        assert!(found[0].ends_with(want), "{}", found[0]);
        assert!(!found[0].contains("temp_v1_2"), "{}", found[0]);
        assert!(found[1].contains("((++(*arg0)) * 7) + 0xF"), "{}", found[1]);
    }

    #[test]
    fn folds_a_temporary_read_by_the_argument() {
        let src = "void f(s32 *p) {
    s32 t;

    t = p->n;
    p->n = t + 1;
    h(t * 3);
}
";
        let found = children(src);
        assert_eq!(found, vec!["void f(s32 *p) {\n\n    h((p->n)++ * 3);\n}\n".to_string()]);
    }

    #[test]
    fn folds_a_plain_step() {
        let src = "void f(void) {
    D_1 += 1;
    h(D_1, 2);
}
";
        let found = children(src);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("    h(++D_1, 2);\n") && !found[0].contains("+= 1"), "{}", found[0]);
        assert!(found[1].contains("    h(D_1++, 2);\n"), "{}", found[1]);
    }

    #[test]
    fn declines_other_shapes() {
        // The temporary is read again later.
        assert!(children("void f(s32 *p) {\n    s32 t;\n    t = *p;\n    *p = t + 1;\n    h(*p);\n    h(t);\n}\n").is_empty());
        // The call reads the counter twice.
        assert!(children("void f(void) {\n    D_1 += 1;\n    h(D_1, D_1);\n}\n").is_empty());
        // Not a step of one.
        assert!(children("void f(void) {\n    D_1 += 2;\n    h(D_1);\n}\n").is_empty());
        // A field of the counter is not the counter.
        assert!(children("void f(void) {\n    a += 1;\n    h(q->a, b.a);\n}\n").is_empty());
    }
}
