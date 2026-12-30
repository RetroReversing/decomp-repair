//! Four rewrites from a 2011-instruction N64 player update (SN GCC 2.8.1, `-G0 -mips3 -O2 ... -mfp32`), each a step
//! the permuter had no form of (2985 -> 1275 with the other hand steps between them):
//!
//! - `else_if_chain_label`: an `else if` chain (`if (t == 0) {..} else if (t == 1) {..} else if (t == 2) {..}`)
//!   rewritten as `else { chain: if (t == 1) {..} else if ..; } do { once = 0; } while (0); if (once) goto chain;`.
//!   The same cse boundary as `dead_backedge_label` (cse.c ends an extended block at a label that still has a jump to
//!   it; the first cse stops at the fence's loop note, the rerun folds the goto away and jump deletes the label), here
//!   at the head of the chain's second arm: the arms after it stop knowing a local the code before the chain zeroed,
//!   so each keeps its own `move $s0,$zero` in its `bnez` delay slot as the target does, while the compare constants
//!   the chain itself builds (`li $s1,1` for `t == 1`) are still reused for the arms' stores. Offered with the tested
//!   byte local widened to `s32` too: the label also forgets that it was zero-extended, which costs an `andi` the
//!   target lacks (2985 -> 2470 alone, 2325 with the widening).
//! - `latch_exit_fence`: a latch `if (G == 0) { G = 1; v = 1; }` in a one-shot `do { } while (0)`. reorg.c's
//!   `mostly_true_jump` predicts a branch to a label outside a loop (LABEL_OUTSIDE_LOOP_P, which loop.c sets for the
//!   fence's exit) as not taken, so `fill_eager_delay_slots` fills the `bnez` delay slot from the fall-through (the
//!   arm's own `li $v0,1`) instead of stealing the join's first instruction and branching past it (hypothesis from the
//!   reorg.c source, measured: 2055 -> 1965).
//! - `stack_reload_alias`: m2c's `sp1E = t; t = sp1E;` (a value stored to its stack home and read back) without the
//!   read-back, the later uses of `t` reading `sp1E`: `t` then no longer lives across the calls in a second stack slot
//!   (1510 -> 1275, the frame 8 bytes smaller like the target's).
//! - `shift16_short_local`: `v = x << 0x10;` used only as `v >> 0x10` and `v >> 0x11` (m2c's spelling of a short)
//!   written `v = (s16) x;` with `v` and `v >> 1`: the sign extension is then done once before a null test, in the
//!   test's delay slot as the target does (810 -> 610).
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const CHAIN: &str = "else_if_chain_label";
const FENCE: &str = "latch_exit_fence";
const RELOAD: &str = "stack_reload_alias";
const SHORT: &str = "shift16_short_local";
const MAX_CHAINS: usize = 8;
const MAX_LATCHES: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "latch_chain_repairs",
    families: &[CHAIN, FENCE, RELOAD, SHORT],
    needs: &["source", "name"],
    order: 175,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// The closing line of the last `{` on line `i`.
fn own_close(clean: &[&str], i: usize) -> Option<usize> {
    let mut depth = 0;
    let mut opened = false;
    for (k, l) in clean.iter().enumerate().skip(i) {
        let from = if k == i { l.rfind('{').unwrap_or(0) } else { 0 };
        for c in l[from..].chars() {
            match c {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' => {
                    depth -= 1;
                    if opened && depth == 0 {
                        return Some(k);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty())
}

fn has_word(text: &str, w: &str) -> bool {
    words(text).any(|x| x == w)
}

fn indent_of(line: &str) -> String {
    line.chars().take_while(|c| c.is_whitespace()).collect()
}

fn rebuild(source: &[char], opening: usize, end: usize, lines: &[String]) -> Vec<char> {
    let mut child: Vec<char> = source[..opening + 1].to_vec();
    child.extend(lines.join("\n").chars());
    child.extend(source[end - 1..].iter());
    child
}

/// `name == K` (or `!= K`) of a plain identifier in an `if (...)` line: the identifier.
fn tested_local(head: &str) -> Option<String> {
    let inner = head.trim().strip_prefix("} else if (").or_else(|| head.trim().strip_prefix("if ("))?;
    let lhs: String = inner.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    let rest = inner[lhs.len()..].trim_start();
    if lhs.is_empty() || !(rest.starts_with("== ") || rest.starts_with("!= ")) {
        return None;
    }
    Some(lhs)
}

fn chains(lines: &[&str], clean: &[&str], out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], opening: usize, end: usize) {
    let mut sites: Vec<(usize, usize)> = Vec::new(); // (first `} else if` line, the chain's last closing line)
    let mut k = 0;
    while k < clean.len() {
        let t = clean[k].trim();
        if !(t.starts_with("} else if (") && t.ends_with('{')) {
            k += 1;
            continue;
        }
        // walk the chain: each link closes on a line that opens the next or ends it
        let mut at = k;
        let mut links = 0;
        let mut last = None;
        while let Some(close) = own_close(clean, at) {
            let c = clean[close].trim();
            if c.starts_with("} else if (") && c.ends_with('{') {
                links += 1;
                at = close;
                continue;
            }
            if c == "} else {" {
                at = close;
                continue;
            }
            if c == "}" {
                last = Some(close);
            }
            break;
        }
        if let Some(last) = last {
            if links >= 1 {
                sites.push((k, last));
            }
            k = last + 1;
        } else {
            k += 1;
        }
    }
    for (n, &(head, last)) in sites.iter().take(MAX_CHAINS).enumerate() {
        let label = format!("chain_{n}");
        let flag = format!("chain_once_{n}");
        let ind = indent_of(lines[head]);
        let render = |widen: Option<&str>| -> Vec<String> {
            let mut all: Vec<String> = Vec::new();
            for (k, line) in lines.iter().enumerate() {
                if k == 1 {
                    all.push(format!("    s32 {flag};"));
                }
                if let Some(v) = widen {
                    let t = line.trim();
                    if ["u8 ", "s8 ", "u16 ", "s16 "].iter().any(|ty| t == format!("{ty}{v};")) {
                        all.push(format!("{}s32 {v};", indent_of(line)));
                        continue;
                    }
                }
                if k == head {
                    let rest = line.trim_start().strip_prefix("} else ").unwrap_or(line.trim_start());
                    all.push(format!("{ind}}} else {{"));
                    all.push(format!("{label}:"));
                    all.push(format!("{ind}{rest}"));
                    continue;
                }
                all.push(line.to_string());
                if k == last {
                    all.push(format!("{ind}}}"));
                    all.push(format!("{ind}do {{ {flag} = 0; }} while (0);"));
                    all.push(format!("{ind}if ({flag}) goto {label};"));
                }
            }
            all
        };
        if let Some(v) = tested_local(lines[head]) {
            let narrow = clean.iter().any(|l| ["u8 ", "s8 ", "u16 ", "s16 "].iter().any(|ty| l.trim() == format!("{ty}{v};")));
            if narrow {
                out.push((cs(CHAIN), rebuild(source, opening, end, &render(Some(&v)))));
            }
        }
        out.push((cs(CHAIN), rebuild(source, opening, end, &render(None))));
    }
}

/// `if (G == 0) {` whose short body stores to `G` (a latch), with no `else`.
fn latches(lines: &[&str], clean: &[&str], out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], opening: usize, end: usize) {
    let mut found = 0;
    for (i, l) in clean.iter().enumerate() {
        let t = l.trim();
        let Some(inner) = t.strip_prefix("if (").and_then(|r| r.strip_suffix(" == 0) {")) else { continue };
        if inner.is_empty() || !inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let Some(close) = own_close(clean, i) else { continue };
        if clean[close].trim() != "}" || close - i > 5 || close == i {
            continue;
        }
        if clean.get(close + 1).map(|n| n.trim().starts_with("else")).unwrap_or(false) {
            continue;
        }
        let body = &clean[i + 1..close];
        if body.iter().any(|b| b.contains('(') || b.contains('{')) || !body.iter().any(|b| b.trim().starts_with(&format!("{inner} = "))) {
            continue;
        }
        if i > 0 && clean[i - 1].trim() == "do {" {
            continue;
        }
        let ind = indent_of(lines[i]);
        let mut all: Vec<String> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            if k == i {
                all.push(format!("{ind}do {{"));
            }
            all.push(line.to_string());
            if k == close {
                all.push(format!("{ind}}} while (0);"));
            }
        }
        out.push((cs(FENCE), rebuild(source, opening, end, &all)));
        found += 1;
        if found >= MAX_LATCHES {
            break;
        }
    }
}

/// `A = B;` directly followed by `B = A;`: drop the read-back, later reads of `B` (until `B` is assigned again) read `A`.
fn reloads(lines: &[&str], clean: &[&str], out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], opening: usize, end: usize) {
    let copy = |t: &str| -> Option<(String, String)> {
        let t = t.trim().strip_suffix(';')?;
        let (l, r) = t.split_once(" = ")?;
        let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit());
        if ok(l) && ok(r) && l != r {
            Some((l.to_string(), r.to_string()))
        } else {
            None
        }
    };
    for i in 0..clean.len().saturating_sub(1) {
        let (Some((a, b)), Some((b2, a2))) = (copy(clean[i]), copy(clean[i + 1])) else { continue };
        if a2 != a || b2 != b {
            continue;
        }
        let mut all: Vec<String> = Vec::new();
        let mut live = true;
        let mut changed = false;
        for (k, line) in lines.iter().enumerate() {
            if k == i + 1 {
                continue;
            }
            if k > i + 1 && live {
                let t = clean[k].trim();
                let assigns = t.starts_with(&format!("{b} = ")) || t.starts_with(&format!("{b} += ")) || t.starts_with(&format!("{b} -= "));
                if assigns {
                    live = false;
                } else if has_word(clean[k], &b) && clean[k].len() == line.len() {
                    let mut s = String::new();
                    let mut w = String::new();
                    for c in line.chars().chain(std::iter::once('\n')) {
                        if c.is_ascii_alphanumeric() || c == '_' {
                            w.push(c);
                            continue;
                        }
                        if w == b && !s.ends_with('.') && !s.ends_with("->") {
                            s.push_str(&a);
                        } else {
                            s.push_str(&w);
                        }
                        w.clear();
                        if c != '\n' {
                            s.push(c);
                        }
                    }
                    all.push(s);
                    changed = true;
                    continue;
                }
            }
            all.push(line.to_string());
        }
        let _ = changed;
        out.push((cs(RELOAD), rebuild(source, opening, end, &all)));
    }
}

/// `v = x << 0x10;` whose every later use is `v >> 0x1N`: `v = (s16) x;` and `v >> (N)` (`v` for 0x10).
fn shorts(lines: &[&str], clean: &[&str], out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], opening: usize, end: usize) {
    for (i, l) in clean.iter().enumerate() {
        let t = l.trim();
        let Some(rest) = t.strip_suffix(" << 0x10;") else { continue };
        let Some((v, x)) = rest.split_once(" = ") else { continue };
        if v.is_empty() || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || x.contains(';') {
            continue;
        }
        // every later use of v (until it is assigned again) is `v >> 0x1N`
        let mut uses = Vec::new();
        let mut ok = true;
        for (k, line) in clean.iter().enumerate().skip(i + 1) {
            if line.trim().starts_with(&format!("{v} = ")) {
                break;
            }
            if !has_word(line, v) {
                continue;
            }
            let mut j = 0;
            let bytes: Vec<char> = line.chars().collect();
            let vc: Vec<char> = v.chars().collect();
            while j + vc.len() <= bytes.len() {
                let boundary_l = j == 0 || !(bytes[j - 1].is_ascii_alphanumeric() || bytes[j - 1] == '_');
                let boundary_r = j + vc.len() == bytes.len() || !(bytes[j + vc.len()].is_ascii_alphanumeric() || bytes[j + vc.len()] == '_');
                if bytes[j..j + vc.len()] == vc[..] && boundary_l && boundary_r {
                    let after: String = bytes[j + vc.len()..].iter().collect();
                    let Some(sh) = after.strip_prefix(" >> 0x1") else {
                        ok = false;
                        break;
                    };
                    let d = sh.chars().next().unwrap_or('x');
                    if !d.is_ascii_digit() || sh.chars().nth(1).map(|c| c.is_ascii_alphanumeric()).unwrap_or(false) {
                        ok = false;
                        break;
                    }
                    uses.push(k);
                    j += vc.len();
                } else {
                    j += 1;
                }
            }
            if !ok {
                break;
            }
        }
        if !ok || uses.is_empty() {
            continue;
        }
        // another value of `v` reads through the same shifts: only its declaration may name it besides these
        let declared = |line: &str| {
            let line = line.trim();
            line.ends_with(&format!(" {v};")) && !line.starts_with("return ") && line.split_whitespace().count() == 2
        };
        if clean.iter().enumerate().any(|(k, line)| k != i && !uses.contains(&k) && has_word(line, v) && !declared(line)) {
            continue;
        }
        let mut all: Vec<String> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            if k == i {
                all.push(format!("{}{v} = (s16) {x};", indent_of(line)));
                continue;
            }
            if uses.contains(&k) {
                let mut s = line.to_string();
                for d in 0..10 {
                    let from = format!("{v} >> 0x1{d}");
                    let to = if d == 0 { v.to_string() } else { format!("{v} >> {d}") };
                    s = s.replace(&from, &to);
                }
                all.push(s);
                continue;
            }
            all.push(line.to_string());
        }
        out.push((cs(SHORT), rebuild(source, opening, end, &all)));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() || lines.len() < 3 {
        return vec![];
    }
    let mut out = Vec::new();
    if !body.contains("chain_") {
        chains(&lines, &clean, &mut out, source, part.opening, part.end);
    }
    latches(&lines, &clean, &mut out, source, part.opening, part.end);
    reloads(&lines, &clean, &mut out, source, part.opening, part.end);
    shorts(&lines, &clean, &mut out, source, part.opening, part.end);
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "latch_chain_repairs.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str, family: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| f.iter().collect::<String>() == family).map(|(_, c)| c.iter().collect()).collect()
    }

    const CHAIN_SRC: &str = "void f(void) {\n    u8 t;\n    s32 v;\n    t = P->k;\n    v = 0;\n    if (t == 0) {\n        if (a() != 0) {\n            v = 1;\n        }\n    } else if (t == 1) {\n        if (b() != 0) {\n            v = 0;\n            if (G == 0) {\n                G = 1;\n                v = 1;\n            }\n        }\n    } else if (t == 2) {\n        v = 0;\n    }\n    if (v == 1) {\n        h();\n    }\n}\n";

    #[test]
    fn labels_the_second_arm_of_an_else_if_chain_and_widens_its_byte_local() {
        let t = texts(CHAIN_SRC, CHAIN);
        assert_eq!(t.len(), 2, "{}", t.join("\n--\n"));
        assert!(t[0].contains("    s32 chain_once_0;\n    s32 t;\n"), "{}", t[0]);
        assert!(t[0].contains("    } else {\nchain_0:\n    if (t == 1) {\n"), "{}", t[0]);
        assert!(t[0].contains("        v = 0;\n    }\n    }\n    do { chain_once_0 = 0; } while (0);\n    if (chain_once_0) goto chain_0;\n    if (v == 1) {"), "{}", t[0]);
        assert!(t[1].contains("    u8 t;\n"), "{}", t[1]);
    }

    #[test]
    fn fences_a_latch() {
        let t = texts(CHAIN_SRC, FENCE);
        assert_eq!(t.len(), 1, "{}", t.join("\n--\n"));
        assert!(t[0].contains("            do {\n            if (G == 0) {\n                G = 1;\n                v = 1;\n            }\n            } while (0);\n"), "{}", t[0]);
    }

    #[test]
    fn drops_a_stack_read_back() {
        let src = "void f(void) {\n    s16 sp1E;\n    s16 t;\n    t = g();\n    sp1E = t;\n    t = sp1E;\n    h(t);\n    k((u16) t << 0x10);\n}\n";
        let t = texts(src, RELOAD);
        assert_eq!(t.len(), 1);
        assert!(t[0].contains("    sp1E = t;\n    h(sp1E);\n    k((u16) sp1E << 0x10);\n"), "{}", t[0]);
    }

    #[test]
    fn writes_a_shifted_pair_as_a_short() {
        let src = "void f(s32 x) {\n    s32 v;\n    v = x << 0x10;\n    G += (v >> 0x11);\n    if ((v >> 0x10) < 0) {\n        h();\n    }\n}\n";
        let t = texts(src, SHORT);
        assert_eq!(t.len(), 1);
        assert!(t[0].contains("    v = (s16) x;\n    G += (v >> 1);\n    if ((v) < 0) {"), "{}", t[0]);
        let other = src.replace("h();", "h(v);");
        assert!(texts(&other, SHORT).is_empty());
    }

    #[test]
    fn a_local_with_another_value_is_not_made_a_short() {
        let src = "s32 f(s32 x, s32 n) {\n    s32 v;\n    v = n << 0x10;\n    if (x != 0) {\n        v = x << 0x10;\n    }\n    return v >> 0x10;\n}\n";
        assert!(texts(src, SHORT).is_empty());
    }
}
