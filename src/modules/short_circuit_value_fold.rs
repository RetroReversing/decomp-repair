//! short_circuit_value_fold: m2c's `||` chain that stores each test in one result local, written as the boolean
//! expression it came from, and the local's register home given to a value of another arm.
//!
//! ```text
//! register u32 t1;                               register u32 t1;
//! register s32 v;                                register u32 t1_b;
//! ...                                            ...
//! case 1:                                        case 1:
//!     t1 = f(p);                                     t1 = f(p);
//!     return (g() == t1) & 0xFF;                     return (g() == t1) & 0xFF;
//! case 2:                                        case 2:
//!     t1 = f(p);                         ->          t1_b = f(p);
//!     x = g();                                       x = g();
//!     v = x >= T->max;                               return (((x >= T->max) || (x >= t1_b))
//!     if ((v != 0) || ((v = x >= t1, v != 0))) {             && (T->id == t2)) & 0xFF;
//!         v = T->id == t2;
//!     }
//!     return v & 0xFF;
//! ```
//!
//! m2c sees the value of `(A || B) && C` computed into one register (IDO evaluates a short-circuit value into a single
//! temporary: `sltu $s5; xori; bnez $s5` then `sltu $s5; xori; beqz $s5`, then `xor $s5; sltiu $s5`) and writes that
//! register as a local set by each test, with comma assignments inside the `||`. Under IDO `-O1` every declared
//! `register` local takes a saved register of its own, in declaration order, while the expression's temporary takes
//! one after them; so the extra local moves every later register home. Folding the chain back removes that local,
//! and the register home it held then belongs to a value m2c had merged with a value of another arm (a local assigned
//! again at the head of this arm): that value gets its own `register` local, declared where the result local was.
//! On an N64 IDO 5.3 `-O1` game-type check (115 instructions) the fold alone went 50 -> 290 and the split alone
//! 50 -> 254; the two together were byte-identical, so the combination is offered as one child, beside the fold alone.
//! Taken only when the result local is read nowhere but the chain, its body and one `return`, and each `||` term
//! after the first is `(v = B, v != 0)`. Proposals; the byte judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "short_circuit_value_fold";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 180,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn wordc(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn words(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    s.match_indices(w)
        .map(|(k, _)| k)
        .filter(|&k| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
        .collect()
}

fn rename(s: &str, w: &str, to: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for k in words(s, w) {
        out.push_str(&s[last..k]);
        out.push_str(to);
        last = k + w.len();
    }
    out.push_str(&s[last..]);
    out
}

/// `s` split at `sep` where no parenthesis or bracket is open.
fn split_top(s: &str, sep: &str) -> Vec<String> {
    let b = s.as_bytes();
    let (mut parts, mut depth, mut begin, mut i) = (vec![], 0i32, 0usize, 0usize);
    while i < b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ => {}
        }
        if depth == 0 && s[i..].starts_with(sep) {
            parts.push(s[begin..i].to_string());
            i += sep.len();
            begin = i;
            continue;
        }
        i += 1;
    }
    parts.push(s[begin..].to_string());
    parts
}

/// Trimmed, with parentheses that wrap the whole text peeled.
fn unwrap(s: &str) -> String {
    let mut t = s.trim().to_string();
    loop {
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let b = t.as_bytes();
        let mut depth = 0i32;
        let mut whole = true;
        for (k, &c) in b.iter().enumerate() {
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 && k + 1 != b.len() {
                        whole = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if !whole {
            return t;
        }
        t = t[1..t.len() - 1].trim().to_string();
    }
}

/// `v != 0` or `v`: the test of the result local.
fn tests_local(term: &str, v: &str) -> bool {
    let t = unwrap(term);
    t == v || t == format!("{v} != 0")
}

/// The local's declaration: `[register ]TYPE name;` on a line of its own.
fn declaration(line: &str, name: &str) -> bool {
    let t = line.trim();
    t.ends_with(&format!(" {name};")) && !t.contains('=') && !t.contains('(') && !t.contains(',')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let next = |k: usize| (k + 1..clean.len()).find(|&m| !clean[m].trim().is_empty());
    let prev = |k: usize| (0..k).rev().find(|&m| !clean[m].trim().is_empty());
    let same = |k: usize| lines[k].trim() == clean[k].trim();
    let mut output = Vec::new();
    for h in 0..clean.len() {
        let Some(cond) = clean[h].trim().strip_prefix("if (").and_then(|x| x.strip_suffix(") {")) else { continue };
        let terms = split_top(cond, "||");
        if terms.len() < 2 {
            continue;
        }
        let first = unwrap(&terms[0]);
        let v = first.strip_suffix(" != 0").unwrap_or(&first).to_string();
        if !is_ident(&v) {
            continue;
        }
        // each later term: `(v = B, v != 0)`
        let mut ors: Vec<String> = Vec::new();
        let mut ok = true;
        for term in &terms[1..] {
            let pieces = split_top(&unwrap(term), ",");
            let [set, test] = &pieces[..] else {
                ok = false;
                break;
            };
            let set = unwrap(set);
            let Some(b) = set.strip_prefix(&format!("{v} = ")) else {
                ok = false;
                break;
            };
            if !words(b, &v).is_empty() || !tests_local(test, &v) {
                ok = false;
                break;
            }
            ors.push(b.trim().to_string());
        }
        if !ok {
            continue;
        }
        // `v = A;` before, `v = C;` the whole body, `return ... v ...;` after
        let (Some(a), Some(c)) = (prev(h), next(h)) else { continue };
        let Some(close) = next(c) else { continue };
        let Some(r) = next(close) else { continue };
        if clean[close].trim() != "}" || !(same(a) && same(h) && same(c) && same(r)) {
            continue;
        }
        let assigned = |k: usize| {
            clean[k]
                .trim()
                .strip_prefix(&format!("{v} = "))
                .and_then(|x| x.strip_suffix(';'))
                .filter(|x| words(x, &v).is_empty())
                .map(|x| x.trim().to_string())
        };
        let (Some(head), Some(tail)) = (assigned(a), assigned(c)) else { continue };
        let ret = clean[r].trim();
        if !ret.starts_with("return ") || words(ret, &v).len() != 1 {
            continue;
        }
        // v is read nowhere else, and declared on a line of its own
        let mut decl = None;
        for (k, l) in clean.iter().enumerate() {
            if words(l, &v).is_empty() || [a, h, c, r].contains(&k) {
                continue;
            }
            if declaration(l, &v) && decl.is_none() {
                decl = Some(k);
            } else {
                ok = false;
            }
        }
        let Some(d) = decl.filter(|_| ok) else { continue };
        let parts: Vec<String> = std::iter::once(head).chain(ors).map(|t| format!("({t})")).collect();
        let fold = |rn: &dyn Fn(&str) -> String| format!("(({}) && ({}))", rn(&parts.join(" || ")), rn(&tail));
        let emit = |swap: Option<(&str, &str, usize, String)>| {
            let rn = |s: &str| match swap {
                Some((w, to, _, _)) => rename(s, w, to),
                None => s.to_string(),
            };
            let mut out: Vec<String> = Vec::new();
            for (k, l) in lines.iter().enumerate() {
                if k == d {
                    if let Some((_, _, _, ref new_decl)) = swap {
                        out.push(new_decl.clone());
                    }
                } else if k == a || k == h || k == c || k == close {
                    continue;
                } else if k == r {
                    let at = words(l, &v)[0];
                    out.push(format!("{}{}{}", &l[..at], fold(&rn), &l[at + v.len()..]));
                } else if matches!(swap, Some((_, _, start, _)) if k > start && k < a) {
                    out.push(rn(l));
                } else {
                    out.push(l.to_string());
                }
            }
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(out.join("\n").chars());
            child.extend(source[part.end - 1..].iter());
            child
        };
        output.push((cs(FAMILY), emit(None)));
        // the arm the chain ends: back to its `case`/`default:` label or the opening of its block
        let Some(start) = (0..a).rev().find(|&k| {
            let t = clean[k].trim();
            t.starts_with("case ") || t == "default:" || t.ends_with('{')
        }) else {
            continue;
        };
        let indent: String = lines[d].chars().take_while(|ch| ch.is_whitespace()).collect();
        let mut seen: Vec<String> = Vec::new();
        for k in start + 1..a {
            let Some((w, rhs)) = clean[k].trim().strip_suffix(';').and_then(|x| x.split_once(" = ")) else { continue };
            let w = w.trim();
            if !is_ident(w) || w == v || seen.iter().any(|s| s == w) {
                continue;
            }
            seen.push(w.to_string());
            // w's first appearance in the arm is this assignment, and it is not read in its own value
            if (start + 1..k).any(|m| !words(clean[m], w).is_empty()) || !words(rhs, w).is_empty() || !same(k) {
                continue;
            }
            // w has another web outside the arm, and a declaration of its own
            let decls: Vec<usize> = (0..clean.len()).filter(|&m| declaration(clean[m], w)).collect();
            let [dw] = decls[..] else { continue };
            let outside = (0..clean.len()).any(|m| (m <= start || m > r) && m != dw && !words(clean[m], w).is_empty());
            if !outside {
                continue;
            }
            let mut fresh = format!("{w}_b");
            while clean.iter().any(|l| !words(l, &fresh).is_empty()) {
                fresh.push('b');
            }
            let new_decl = format!("{indent}{}", rename(lines[dw].trim(), w, &fresh));
            output.push((cs(FAMILY), emit(Some((w, &fresh, start, new_decl)))));
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "short_circuit_value_fold.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 f(void *p, u8 k) {
    register u8 t0;
    register u32 t1;
    register s32 t2;
    register s32 v;
    register u32 t3;

    t0 = h(p, k);
    switch (((R *) p)->kind) {
    case 1:
        t1 = g1(p);
        return (g3(T[k] + 0x10) == t1) & 0xFF;
    case 2:
        t2 = g2(p);
        t1 = g1(p);
        t3 = g3(T[k] + 0x10);
        v = t3 >= M2C_FIELD(T[k], u32 *, 0x28);
        if ((v != 0) || ((v = t3 >= t1, v != 0))) {
            v = M2C_FIELD(T[k], s32 *, 0xC) == t2;
        }
        return v & 0xFF;
    default:
        return 0;
    }
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn folds_the_chain_and_splits_the_arm_web() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 2, "{}", t.join("\n--\n"));
        let folded = "((t3 >= M2C_FIELD(T[k], u32 *, 0x28)) || (t3 >= t1)) && (M2C_FIELD(T[k], s32 *, 0xC) == t2))";
        let fold_only = SOURCE
            .replace("    register s32 v;\n", "")
            .replace(
                "        v = t3 >= M2C_FIELD(T[k], u32 *, 0x28);\n        if ((v != 0) || ((v = t3 >= t1, v != 0))) {\n            v = M2C_FIELD(T[k], s32 *, 0xC) == t2;\n        }\n        return v & 0xFF;\n",
                &format!("        return ({folded} & 0xFF;\n"),
            );
        assert_eq!(t[0], fold_only);
        // the combination: t1's web in this arm takes the result local's register home
        let split = SOURCE
            .replace("    register s32 v;\n", "    register u32 t1_b;\n")
            .replace("        t1 = g1(p);\n        t3", "        t1_b = g1(p);\n        t3")
            .replace(
                "        v = t3 >= M2C_FIELD(T[k], u32 *, 0x28);\n        if ((v != 0) || ((v = t3 >= t1, v != 0))) {\n            v = M2C_FIELD(T[k], s32 *, 0xC) == t2;\n        }\n        return v & 0xFF;\n",
                &format!("        return ({} & 0xFF;\n", folded.replace("t3 >= t1)", "t3 >= t1_b)")),
            );
        assert!(t.contains(&split), "{}", t.join("\n--\n"));
    }

    #[test]
    fn declines_a_local_read_elsewhere_or_another_term_shape() {
        assert!(texts(&SOURCE.replace("    default:\n        return 0;", "    default:\n        return v;")).is_empty());
        assert!(texts(&SOURCE.replace("((v = t3 >= t1, v != 0))", "(t3 >= t1)")).is_empty());
    }
}
