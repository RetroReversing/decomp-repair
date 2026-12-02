//! live_range_split_steering: a local's later live range given a variable of its own, with the earlier range's
//! assignments weighted by `do { } while (0)` fences and, optionally, a call argument carried through a register
//! sibling, offered as one child because the steps only pay off together.
//!
//! ```text
//! v = w;                               do { v = w; } while (0);
//! ...  v = 1;                          ...  do { do { v = 1; } while (0); } while (0);
//! t = E;                               u = E;
//! if (f(t) >= 4) ...                   t = u;
//! ...                          ->      if (f(u) >= 4) ...
//! u = p->x; ... u ...                  ...  u = p->x; ... u ...
//! a = 0; b = 0;                        a = 0; b = 0; v_late = 0;
//! ...  v = 0;                          ...
//! if (a == 1 || b == 1 || v == 1)      if (a == 1 || b == 1 || v_late == 1)
//! ```
//!
//! Every piece changes only register allocation (GCC 2.8.1 global.c orders pseudos by refs weighted by loop depth over
//! live length; a `do { } while (0)` counts as a loop for the weight, and one variable with two live ranges is one
//! pseudo with the union of both). The carrier `u` is a later local m2c named after the same register as `t`
//! (`temp_a0_3`/`temp_a0_7`): the argument is computed into it and copied, so cse keeps the copy and the argument
//! register as the target has them. A 2011-instruction N64 player update (SN GCC 2.8.1, `-G0 -mips3 -O2 ... -mfp32`)
//! went 45 -> 10 with all of them (its late `var_s3` flag split, the early range's two assignments at depths one and
//! two, and the `absS32` argument carried by `temp_a0_7`); each alone or any three were worse (45 to 160). The later
//! range must start with a constant assignment, lie in that statement's block, and no loop may enclose it; its
//! initialisation moves next to the zero stores of the variables it is tested with. Proposals; the byte judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "live_range_split_steering";
const LIMIT: usize = 48;
const MAX_EARLY: usize = 3;
const MAX_CARRIERS: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 184,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn mentions(s: &str, w: &str) -> bool {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w).any(|(k, _)| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
}

fn rename(s: &str, from: &str, to: &str) -> String {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = String::new();
    let mut last = 0;
    for (k, _) in s.match_indices(from) {
        if k < last {
            continue;
        }
        if (k == 0 || !wordc(b[k - 1])) && (k + from.len() >= b.len() || !wordc(b[k + from.len()])) {
            out.push_str(&s[last..k]);
            out.push_str(to);
            last = k + from.len();
        }
    }
    out.push_str(&s[last..]);
    out
}

/// The register an m2c name carries (`temp_a0_7`, `var_a0` -> `a0`).
fn register(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("temp_").or_else(|| name.strip_prefix("var_"))?;
    let reg = rest.split('_').next()?;
    (reg.len() == 2 && reg.chars().all(|c| c.is_ascii_alphanumeric())).then_some(reg)
}

/// Opening lines of the blocks enclosing line `i`, innermost first.
fn enclosing(clean: &[&str], i: usize) -> Vec<usize> {
    let mut opens = Vec::new();
    let mut depth = 0i32;
    for j in (0..i).rev() {
        for c in clean[j].chars().rev() {
            match c {
                '}' => depth += 1,
                '{' if depth == 0 => opens.push(j),
                '{' => depth -= 1,
                _ => {}
            }
        }
    }
    opens
}

/// The line closing the block that holds line `i`.
fn block_end(clean: &[&str], i: usize) -> usize {
    let mut depth = 0i32;
    for (k, l) in clean.iter().enumerate().skip(i + 1) {
        for c in l.chars() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth < 0 {
                        return k;
                    }
                }
                _ => {}
            }
        }
    }
    clean.len()
}

struct Split {
    var: String,
    decl: usize,             // `s32 v;`
    start: usize,            // `v = K;`
    moved_to: Option<usize>, // the peer line it follows instead
    early: Vec<usize>,       // the earlier range's assignment lines
}

struct Carrier {
    line: usize, // `t = E;`
    use_line: usize,
    t: String,
    via: String,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() || body.contains("_late") {
        return vec![];
    }
    let locals: Vec<(usize, String)> = clean
        .iter()
        .enumerate()
        .filter_map(|(k, l)| l.strip_prefix("    s32 ").and_then(|r| r.strip_suffix(';')).filter(|n| is_ident(n)).map(|n| (k, n.to_string())))
        .collect();
    let occurrences = |v: &str| -> Vec<usize> { (0..clean.len()).filter(|&k| mentions(clean[k], v)).collect() };

    let mut splits: Vec<Split> = Vec::new();
    for (decl, v) in &locals {
        let occ: Vec<usize> = occurrences(v).into_iter().filter(|k| k != decl).collect();
        for &z in &occ {
            let t = clean[z].trim();
            let Some(value) = t.strip_prefix(&format!("{v} = ")).and_then(|r| r.strip_suffix(';')) else { continue };
            if !value.chars().all(|c| c.is_ascii_hexdigit() || c == 'x') || lines[z] != clean[z] {
                continue;
            }
            let opens = enclosing(&clean, z);
            if opens.iter().any(|&o| {
                let ot = clean[o].trim();
                ot.starts_with("for (") || ot.starts_with("while (") || ot.starts_with("do ") || ot.starts_with("do{") || ot.contains("} while")
            }) {
                continue;
            }
            let end = block_end(&clean, z);
            let early: Vec<usize> = occ.iter().copied().filter(|&k| k < z).collect();
            let late: Vec<usize> = occ.iter().copied().filter(|&k| k > z).collect();
            // the earlier range ends before this block; the later one lies in it
            let open = opens.first().copied().unwrap_or(0);
            if early.is_empty() || late.is_empty() || late.iter().any(|&k| k >= end) || early.iter().any(|&k| k > open) {
                continue;
            }
            // a label in the later range is reached only from inside it (no other path brings the old value)
            let last = *late.last().unwrap();
            let outside_jump = (z + 1..=last).any(|k| {
                let Some(label) = clean[k].trim().strip_suffix(':').filter(|l| is_ident(l)) else { return false };
                let goto = format!("goto {label};");
                clean.iter().enumerate().any(|(m, l)| (m <= z || m > last) && l.contains(&goto))
            });
            if outside_jump {
                continue;
            }
            let assigns: Vec<usize> = early.iter().copied().filter(|&k| clean[k].trim().starts_with(&format!("{v} = ")) && lines[k] == clean[k]).collect();
            if assigns.is_empty() || assigns.len() > MAX_EARLY {
                continue;
            }
            // peers: variables tested with v later, zeroed in the run of statements above `v = K;`
            let peers: Vec<String> = late
                .iter()
                .filter(|&&k| clean[k].contains("||") || clean[k].contains("&&"))
                .flat_map(|&k| {
                    clean[k]
                        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .filter(|w| is_ident(w) && *w != v && locals.iter().any(|(_, n)| n == w))
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .collect();
            let mut moved_to = None;
            for k in (open + 1..z).rev() {
                let tk = clean[k].trim();
                if tk.contains('{') || tk.contains('}') || tk.ends_with(':') {
                    break;
                }
                if peers.iter().any(|p| tk == format!("{p} = 0;")) {
                    moved_to = Some(k);
                    break;
                }
            }
            splits.push(Split { var: v.clone(), decl: *decl, start: z, moved_to, early: assigns });
            break;
        }
    }
    if splits.is_empty() {
        return vec![];
    }
    // splits whose initialisation joins the zero stores of the variables tested with it first
    splits.sort_by_key(|s| s.moved_to.is_none());

    let mut carriers: Vec<Carrier> = Vec::new();
    for (k, l) in clean.iter().enumerate() {
        let Some((t, e)) = l.trim().strip_suffix(';').and_then(|s| s.split_once(" = ")) else { continue };
        if !is_ident(t) || !locals.iter().any(|(_, n)| n == t) || !e.contains(['+', '-', '*', '<', '>', '&', '|']) || lines[k] != *l {
            continue;
        }
        let Some(u) = (k + 1..clean.len()).find(|&m| !clean[m].trim().is_empty()) else { continue };
        let arg = format!("({t})");
        let call_arg = clean[u].match_indices(&arg).any(|(at, _)| at > 0 && clean[u].as_bytes()[at - 1].is_ascii_alphanumeric());
        if !call_arg || !occurrences(t).iter().any(|&m| m > u) {
            continue;
        }
        let Some(reg) = register(t) else { continue };
        let mut found = 0;
        let mut options: Vec<(usize, String)> = locals
            .iter()
            .filter(|(_, n)| n != t && register(n) == Some(reg) && n.starts_with("temp_") == t.starts_with("temp_"))
            .filter_map(|(decl, n)| {
                let occ: Vec<usize> = occurrences(n).into_iter().filter(|m| m != decl).collect();
                let first = *occ.first()?;
                (first > u && clean[first].trim().starts_with(&format!("{n} = "))).then(|| (first, n.clone()))
            })
            .collect();
        options.sort();
        for (_, via) in options {
            if found == MAX_CARRIERS {
                break;
            }
            carriers.push(Carrier { line: k, use_line: u, t: t.to_string(), via });
            found += 1;
        }
    }

    let mut output = Vec::new();
    for split in &splits {
        let late = format!("{}_late", split.var);
        let n = split.early.len();
        let mut depths: Vec<Vec<usize>> = (0..1usize << n).map(|bits| (0..n).map(|b| 1 + ((bits >> b) & 1)).collect()).collect();
        depths.sort_by_key(|d| d.iter().sum::<usize>());
        let carrier_options: Vec<Option<&Carrier>> = carriers.iter().map(Some).chain(std::iter::once(None)).collect();
        for carrier in &carrier_options {
            for depth in &depths {
                let mut out: Vec<String> = Vec::new();
                for (k, l) in lines.iter().enumerate() {
                    let indent: String = l.chars().take_while(|c| c.is_whitespace()).collect();
                    if let Some(at) = split.early.iter().position(|&e| e == k) {
                        let stmt = l.trim();
                        let mut s = stmt.to_string();
                        for _ in 0..depth[at] {
                            s = format!("do {{ {s} }} while (0);");
                        }
                        out.push(format!("{indent}{s}"));
                        continue;
                    }
                    if let Some(c) = carrier {
                        if k == c.line {
                            let e = l.trim().strip_suffix(';').and_then(|s| s.split_once(" = ")).map(|(_, e)| e).unwrap_or("");
                            out.push(format!("{indent}{} = {e};", c.via));
                            out.push(format!("{indent}{} = {};", c.t, c.via));
                            continue;
                        }
                        if k == c.use_line {
                            out.push(l.replacen(&format!("({})", c.t), &format!("({})", c.via), 1));
                            continue;
                        }
                    }
                    if k == split.start {
                        if split.moved_to.is_none() {
                            out.push(rename(l, &split.var, &late));
                        }
                        continue;
                    }
                    if k > split.start && mentions(clean[k], &split.var) {
                        out.push(rename(l, &split.var, &late));
                    } else {
                        out.push(l.to_string());
                    }
                    // declared beside the variable: declaration order is pseudo order, which breaks allocation ties
                    if k == split.decl {
                        out.push(format!("    s32 {late};"));
                    }
                    if Some(k) == split.moved_to {
                        out.push(format!("{indent}{late} = {}", clean[split.start].trim().split_once(" = ").map(|(_, r)| r).unwrap_or("0;")));
                    }
                }
                let mut child: Vec<char> = source[..part.opening + 1].to_vec();
                child.extend(out.join("\n").chars());
                child.extend(source[part.end - 1..].iter());
                output.push((cs(FAMILY), child));
                if output.len() >= LIMIT {
                    return output;
                }
            }
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "live_range_split_steering.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(S *p, s32 w) {\n    s32 v;\n    s32 a;\n    s32 temp_a0_3;\n    s32 temp_a0_7;\n    v = w;\n    if (g() != 0) {\n        v = 1;\n    }\n    temp_a0_3 = p->x * 3;\n    if ((absS32(temp_a0_3) >= 4) && (v == 0)) {\n        h(temp_a0_3);\n    }\n    temp_a0_7 = p->y;\n    p->y = temp_a0_7 + 1;\n    if (p->z != 0) {\n        a = 0;\n        k();\n        v = 0;\n        if (p->q) {\n            v = 1;\n        }\n        if ((a == 1) || (v == 1)) {\n            k();\n        }\n    }\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn splits_the_late_range_weights_the_early_one_and_carries_the_argument() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 8, "{}", t.join("\n--\n"));
        let want = "void f(S *p, s32 w) {\n    s32 v;\n    s32 v_late;\n    s32 a;\n    s32 temp_a0_3;\n    s32 temp_a0_7;\n    do { v = w; } while (0);\n    if (g() != 0) {\n        do { do { v = 1; } while (0); } while (0);\n    }\n    temp_a0_7 = p->x * 3;\n    temp_a0_3 = temp_a0_7;\n    if ((absS32(temp_a0_7) >= 4) && (v == 0)) {\n        h(temp_a0_3);\n    }\n    temp_a0_7 = p->y;\n    p->y = temp_a0_7 + 1;\n    if (p->z != 0) {\n        a = 0;\n        v_late = 0;\n        k();\n        if (p->q) {\n            v_late = 1;\n        }\n        if ((a == 1) || (v_late == 1)) {\n            k();\n        }\n    }\n}\n";
        assert!(t.iter().any(|x| x == want), "{}", t.join("\n--\n"));
        assert!(t.iter().any(|x| !x.contains("temp_a0_3 = temp_a0_7;")), "a child without the carrier");
    }

    #[test]
    fn declines_a_later_range_inside_a_loop() {
        let src = SOURCE.replace("    if (p->z != 0) {\n", "    while (p->z != 0) {\n");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn declines_a_later_range_reached_through_a_label_from_before() {
        let src = SOURCE.replace("        if (p->q) {\n", "    join:\n        if (p->q) {\n").replace("        h(temp_a0_3);\n", "        h(temp_a0_3);\n        goto join;\n");
        assert!(texts(&src).is_empty(), "{}", texts(&src).join("\n--\n"));
    }
}
