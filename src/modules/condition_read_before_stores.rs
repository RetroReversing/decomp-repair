//! condition_read_before_stores: a pointer an `if` condition reads and follows, named in a local ahead of the stores
//! the target loads it before.
//!
//! `*(s32 *)(p + 8) += x; if (*(s32 *)(*(char **)(g + 0x114) + 0x14) & 0x10)` reads `g + 0x114` after the store, and a
//! compiler that can't tell the two apart keeps it there. A source that read the pointer into a local first
//! (`q = *(char **)(g + 0x114);` above the stores) loads it early (KMC GCC 2.7.2: 240 -> 0).
//!
//! Moving a read above a store is only the same program where the two never meet, so the target has to show it: inside
//! one block of its listing the word at that offset is loaded, is then used as a base, and every store the statements
//! make (by its offset) comes after that load and none before it.
use super::integer_repair_support::view;
use super::pattern_repairs::{close_paren, finditer, group, re, slice, Edit};
use super::line_scan::apply;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "condition_read_before_stores";
const RUN: usize = 4;
const LIMIT: usize = 3;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "condition_read_before_stores",
    families: &["condition_read_before_stores"],
    needs: &["source", "name", "asm"],
    order: 176,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn number(text: &str) -> Option<u64> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The offset an address expression ends by adding (`(char *)g + 0x54` is 0x54, `p` is 0).
fn offset(address: &str) -> Option<u64> {
    match address.rsplit_once('+') {
        Some((_, last)) => number(last.trim().trim_end_matches(')').trim()),
        None => Some(0),
    }
}

/// The listing's blocks: instruction lines between labels and branches, each without its address comment.
fn blocks(asm: &[char]) -> Vec<Vec<String>> {
    let text: String = asm.iter().collect();
    let mut out: Vec<Vec<String>> = vec![vec![]];
    let mut slot = false;
    for line in text.lines() {
        let line = match line.rfind("*/") {
            Some(at) => line[at + 2..].trim(),
            None => line.trim(),
        };
        if line.is_empty() {
            continue;
        }
        if line.ends_with(':') || line.starts_with("glabel") {
            out.push(vec![]);
            continue;
        }
        out.last_mut().expect("one block").push(line.to_string());
        if slot {
            out.push(vec![]);
            slot = false;
        } else {
            let op = line.split_whitespace().next().unwrap_or("");
            slot = op.starts_with('j') || (op.starts_with('b') && op != "break");
        }
    }
    out
}

/// Whether the target loads the word at `loaded` and follows it, ahead of every store at the offsets in `stored`.
fn target_reads_first(asm: &[char], loaded: u64, stored: &[u64]) -> bool {
    let load = re(r"^lw\s+(\$\w+)\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\s*\(");
    let store = re(r"^s[wbh]\s+\$\w+\s*,\s*(0[xX][0-9a-fA-F]+|\d+)?\s*\(");
    let offset_of = |line: &str| -> Option<u64> {
        let line: Text = line.chars().collect();
        let found = store.match_at(&line, 0)?;
        match found[2] {
            Some(_) => number(&group(&line, &found, 1).iter().collect::<String>()),
            None => Some(0),
        }
    };
    blocks(asm).iter().any(|block| {
        block.iter().enumerate().any(|(at, line)| {
            let line: Text = line.chars().collect();
            let Some(found) = load.match_at(&line, 0) else { return false };
            if number(&group(&line, &found, 2).iter().collect::<String>()) != Some(loaded) {
                return false;
            }
            let base = format!("({})", group(&line, &found, 1).iter().collect::<String>());
            let after: Vec<u64> = block[at + 1..].iter().filter_map(|l| offset_of(l)).collect();
            let before: Vec<u64> = block[..at].iter().filter_map(|l| offset_of(l)).collect();
            block[at + 1..].iter().any(|l| l.contains(&base)) && stored.iter().all(|s| after.contains(s) && !before.contains(s))
        })
    })
}

/// Whether evaluating `text` can change what a read sees: a call, a step or an assignment.
fn moves_something(text: &[char]) -> bool {
    re(r"[A-Za-z_]\w*\s*\(|\)\s*\(\s*\)|\+\+|--|(?<![=!<>])=(?!=)|(?:<<|>>)=").search(text, 0).is_some()
}

/// The stores through pointers written straight before the statement at `at`: each one's start and its offset.
fn stores_before(clean: &[char], opening: usize, at: usize) -> Vec<(usize, u64)> {
    let call = re(r"[A-Za-z_]\w*\s*\(");
    let target = re(r"^\s*\*\s*\(\s*(?:[A-Za-z_]\w*\s*)+\**\s*\*\s*\)\s*\(");
    let assign = re(r"^\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)");
    let mut out: Vec<(usize, u64)> = vec![];
    let mut end = at;
    while out.len() < RUN {
        while end > opening && clean[end - 1].is_whitespace() {
            end -= 1;
        }
        if end == 0 || clean[end - 1] != ';' {
            break;
        }
        let mut start = end - 1;
        while start > opening + 1 && !";{}:".contains(clean[start - 1]) {
            start -= 1;
        }
        let statement = &clean[start..end];
        let Some(head) = target.match_at(statement, 0) else { break };
        let open = head[1].expect("a whole match") - 1;
        let Some(close) = close_paren(statement, open) else { break };
        // `close_paren` answers the index past the `)`
        let address: String = statement[open + 1..close - 1].iter().collect();
        if assign.match_at(&statement[close..], 0).is_none() || call.search(&statement[close..], 0).is_some() {
            break;
        }
        // the read moves above all of this statement: no call, step or second assignment in its address or value
        let rest = &statement[close..];
        let value = &rest[assign.match_at(rest, 0).and_then(|m| m[1]).unwrap_or(0)..];
        if moves_something(&address.chars().collect::<Vec<_>>()) || moves_something(value) {
            break;
        }
        let Some(offset) = offset(&address) else { break };
        let skip = statement.iter().take_while(|c| c.is_whitespace()).count();
        out.push((start + skip, offset));
        end = start;
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let condition = re(r"\bif\s*\(");
    let followed = re(r"\*\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\*\s*\)\s*\(");
    let mut out: Vec<(Text, Text)> = vec![];
    for found in finditer(&condition, clean, part.opening, part.end) {
        let (at, open) = (found[0].expect("start"), found[1].expect("end") - 1);
        let Some(close) = close_paren(clean, open) else { continue };
        let before = slice(clean, part.opening + 1, at);
        // `else if` has no place of its own for a statement
        if re(r"\belse\s*\Z").search(before, 0).is_some() {
            continue;
        }
        let stores = stores_before(clean, part.opening, at);
        let Some(&(first, _)) = stores.last() else { continue };
        for read in finditer(&followed, clean, open, close) {
            let (start, paren) = (read[0].expect("start"), read[1].expect("end") - 1);
            let Some(stop) = close_paren(clean, paren) else { continue };
            let kind: String = group(clean, &read, 1).iter().collect();
            let address: String = clean[paren + 1..stop - 1].iter().collect();
            let Some(loaded) = offset(&address) else { continue };
            // what the condition does first, or only sometimes does the read, can't be passed
            let ahead = &clean[open + 1..start];
            if moves_something(ahead) || re(r"&&|\|\||\?|,").search(ahead, 0).is_some() || moves_something(&address.chars().collect::<Vec<_>>()) {
                continue;
            }
            let stored: Vec<u64> = stores.iter().map(|s| s.1).collect();
            if !target_reads_first(asm, loaded, &stored) {
                continue;
            }
            let mut number = 0;
            let local = loop {
                let local = format!("read_{number}");
                if re(&format!(r"\b{local}\b")).search(clean, 0).is_none() {
                    break local;
                }
                number += 1;
            };
            let line = clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent: String = clean[line..first].iter().take_while(|c| c.is_whitespace()).collect();
            let text: String = source[start..stop].iter().collect();
            let edits: Vec<Edit> = vec![
                (part.opening + 1, part.opening + 1, cs(&format!("\n    {kind} *{local};"))),
                (first, first, cs(&format!("{local} = {text};\n{indent}"))),
                (start, stop, cs(&local)),
            ];
            let child = apply(source, &edits);
            if out.len() < LIMIT && !out.iter().any(|(_, t)| *t == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "condition_read_before_stores.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void) {\n    s32 x;\n\n    g();\n    *(s32 *)((char *)D_a + 8) += x;\n    *(s32 *)((char *)D_a + 0x10) += x;\n    if (*(s32 *)(*(char **)((char *)D_b + 0x114) + 0x14) & 0x10) {\n        x = 0;\n    }\n}\n";
    const LISTING: &str = "glabel f\n/* 0 */ jal g\n/* 4 */  nop\n/* 8 */  lw $v0, 0x8($a2)\n/* C */  lw $a0, 0x114($a1)\n/* 10 */  sw $v0, 0x8($a2)\n/* 14 */  sw $v0, 0x10($a2)\n/* 18 */  lw $v0, 0x14($a0)\n/* 1C */  beqz $v0, .L1\n/* 20 */  nop\n";

    fn child(source: &str, listing: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(listing)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_read_the_target_makes_before_the_stores_is_named_above_them() {
        let got = child(SOURCE, LISTING);
        assert_eq!(got.len(), 1, "{got:#?}");
        assert!(got[0].contains("{\n    char *read_0;\n    s32 x;"), "{}", got[0]);
        assert!(got[0].contains("g();\n    read_0 = *(char **)((char *)D_b + 0x114);\n    *(s32 *)((char *)D_a + 8) += x;"), "{}", got[0]);
        assert!(got[0].contains("if (*(s32 *)(read_0 + 0x14) & 0x10)"), "{}", got[0]);
    }

    #[test]
    fn declines_without_the_targets_order() {
        // the load after one of the stores, after a label, or never used as a base
        let after = LISTING.replace("/* C */  lw $a0, 0x114($a1)\n/* 10 */  sw $v0, 0x8($a2)\n", "/* 10 */  sw $v0, 0x8($a2)\n/* C */  lw $a0, 0x114($a1)\n");
        assert!(child(SOURCE, &after).is_empty());
        let split = LISTING.replace("/* 10 */  sw", ".L2:\n/* 10 */  sw");
        assert!(child(SOURCE, &split).is_empty());
        assert!(child(SOURCE, &LISTING.replace("0x14($a0)", "0x14($a3)")).is_empty());
        // a statement above that calls is not a plain store
        let call = SOURCE.replace("0x10) += x;", "0x10) += h();");
        assert!(child(&call, LISTING).is_empty());
    }


    #[test]
    fn declines_a_read_that_would_pass_a_call_a_step_or_a_guard() {
        for (from, to) in [
            ("*(s32 *)((char *)D_a + 0x10) += x", "*(s32 *)(get() + 0x10) += x"),
            ("*(s32 *)((char *)D_a + 0x10) += x", "*(s32 *)((char *)D_a + 0x10) += x++"),
            ("*(s32 *)((char *)D_a + 0x10) += x", "*(s32 *)((char *)D_a + 0x10) += x = 2"),
            ("if (*(s32 *)", "if (h() && *(s32 *)"),
            ("if (*(s32 *)", "if (x != 0 && *(s32 *)"),
            ("if (*(s32 *)", "if (h() + *(s32 *)"),
            ("(char *)D_b + 0x114", "(char *)get() + 0x114"),
        ] {
            let source = SOURCE.replace(from, to);
            assert_ne!(source, SOURCE);
            assert!(child(&source, LISTING).is_empty(), "{to}");
        }
    }
}
