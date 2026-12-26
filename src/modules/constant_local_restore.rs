//! constant_local_restore.py: a local that only ever holds one literal, written as that literal wherever it is read.
//! The literal may also reach it as a copy: `count = 1; mark = count;`, where `count` holds the literal at the copy, is
//! `mark = 1;` for every read of `mark`. m2c writes that copy for a register move (`addu $s3, $s1, $zero`) that a
//! plain literal in a loop makes in GCC 2.7.2: loop.c hoists the literal to the preheader among the loop's other
//! constants, and reload takes it from the register already holding it (`const_int 1` in `.lreg`, `$s3 = $s1` in
//! `.greg`). The written copy is set before the loop, so the move comes too early. The case: a 66-instruction N64 list
//! check (SN GCC 2.7.2, `-G0 -mips3 -O2`) whose counter starts at 1, `kind == mark` 90, `kind == 1` exact.
//! A literal whose value does not fit an `i128` (Python's unbounded `int`) is handed back (`None`).
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{locals_for, view, View, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, rstrip, slice, slice_from, span, splice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "constant_local_restore";
const LIMIT: usize = 8;
const TYPE: &str = r"(?:(?:unsigned|signed)\s+(?:char|short|int|long)|unsigned|signed|[su](?:8|16|32)|char|short|int|long)";
const LITERAL: &str = r"-?\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

type Text = Vec<char>;

fn s(t: &str) -> Text {
    t.chars().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn range(kind: &str) -> (i128, i128) {
    match kind {
        "s8" | "signed char" => (-128, 127),
        "u8" | "unsigned char" => (0, 255),
        "char" => (0, 127),
        "s16" | "short" | "signed short" => (-32768, 32767),
        "u16" | "unsigned short" => (0, 65535),
        _ if unsigned_word(kind) => (0, 0xFFFF_FFFF),
        _ => (-0x8000_0000, 0x7FFF_FFFF),
    }
}

fn unsigned_word(kind: &str) -> bool {
    matches!(kind, "u32" | "unsigned" | "unsigned int" | "unsigned long")
}

/// `_spelling(kind, text)`: `Err(())` where Python's int is out of reach, `Ok(None)` when `kind` cannot hold it.
fn spelling(kind: &str, text: &[char]) -> Result<Option<Text>, ()> {
    let mut digits: Text = text.iter().copied().filter(|&c| !py_isspace(c)).collect();
    while matches!(digits.last(), Some('u' | 'U' | 'l' | 'L')) {
        digits.pop();
    }
    let lower: String = digits.iter().collect::<String>().to_lowercase();
    let value = if lower.contains('x') {
        py_int(&digits, 16).ok_or(())?
    } else {
        let stripped: Text = digits.iter().copied().skip_while(|&c| c == '-').collect();
        let stripped = if stripped.is_empty() { s("0") } else { stripped };
        let v = py_int(&stripped, 10).ok_or(())?;
        if digits[0] == '-' { -v } else { v }
    };
    let (low, high) = range(kind);
    if value < low || value > high {
        return Ok(None);
    }
    let mut out = digits;
    if unsigned_word(kind) {
        out.push('U');
    } else if value < 0 {
        out.insert(0, '(');
        out.push(')');
    }
    Ok(Some(out))
}

/// The literal the local `name` holds at `at`: its last write before `at`, in the same straight run of statements.
/// `None` when it may hold something else, its address is taken, or its type cannot hold the literal.
fn held(part: &View, name: &[char], at: usize) -> Result<Option<Text>, ()> {
    let Some(decl) = locals_for(part).into_iter().find(|d| d.name(part) == name) else { return Ok(None) };
    let clean = &part.clean;
    let word = re(&format!(r"(?<![\w.])(?<!->){}\b", esc(name)));
    let writes = re(r"\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)");
    let steps = re(r"(?:\+\+|--)\s*$");
    let last = finditer(&word, clean, decl.end, at).into_iter().rev().map(|m| span(&m, 0)).find(|&(a, b)| {
        writes.match_at(slice(clean, b, part.end), 0).is_some() || steps.search(slice(clean, part.opening, a), 0).is_some()
    });
    let Some((start, end)) = last else { return Ok(None) };
    let before = rstrip(slice(clean, part.opening, start));
    let depth = |t: &[char]| t.iter().map(|&c| (c == '(') as i64 - (c == ')') as i64).sum::<i64>();
    // After `;` or a brace, and not a part of a `for` header: `if (x) n = 1;` sets it on one path only.
    if !before.last().is_some_and(|c| ";{}".contains(*c)) || depth(slice(clean, part.opening, at)) != 0 || depth(before) != 0 {
        return Ok(None);
    }
    let after = slice(clean, end, at);
    let Some(store) = re(&format!(r"\s*=(?!=)\s*({LITERAL})\s*;")).match_at(after, 0) else { return Ok(None) };
    // Past a brace or a label the copy may be reached with another value.
    if after[store[1].unwrap()..].iter().any(|c| "{}:".contains(*c)) {
        return Ok(None);
    }
    let kind = st(decl.type_(part)).split_whitespace().collect::<Vec<_>>().join(" ");
    let literal = group(after, &store, 1).to_vec();
    Ok(spelling(&kind, &literal)?.map(|_| literal))
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

type Found = (Vec<(usize, usize)>, Vec<(usize, usize)>, Text);

/// `_locals(source, name)`.
/// Whether the `&` that ends `before` takes an address. After `)` it does when the group is a cast (`(s32 *) &x`), and masks
/// when the group is an operand: `(p->m0) & x`, `f(a) & x`, `(a + 1) & x`.
fn address_of(before: &[char]) -> bool {
    if re(r"[\w\]]\s*&$").search(before, 0).is_some() {
        return false;
    }
    let left = rstrip(&before[..before.len() - 1]);
    if left.last() != Some(&')') {
        return true;
    }
    let mut depth = 0;
    let Some(open) = (0..left.len()).rev().find(|&k| {
        depth += match left[k] {
            ')' => 1,
            '(' => -1,
            _ => 0,
        };
        depth == 0
    }) else {
        return true;
    };
    if re(r"\w\Z").search(rstrip(&left[..open]), 0).is_some() && re(r"\b(?:return|if|while|case|sizeof)\s*\Z").search(&left[..open], 0).is_none() {
        return false;
    }
    re(r"\s*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*[\s*]*\Z").match_at(&left[open + 1..left.len() - 1], 0).is_some()
}

fn locals(source: &[char], name: &[char]) -> Result<Vec<Found>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    let declaration = re_m(&format!(r"^[ \t]*(?:register\s+)?({TYPE})\s+({IDENT})\s*(?:=\s*({LITERAL})\s*)?;[ \t]*\n?"));
    let store_re = re(&format!(r"\s*=(?!=)\s*({LITERAL})\s*;[ \t]*\n?"));
    let copy_re = re(&format!(r"\s*=(?!=)\s*({IDENT})\s*;[ \t]*\n?"));
    let written_re = re(r"\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--|\[|\()");
    for found in declaration.find_all(clean) {
        let fstart = found[0].unwrap();
        if !(part.opening < fstart && fstart < part.end) {
            continue;
        }
        let local = group(clean, &found, 2);
        let mut value: Option<Text> = found[6].map(|a| clean[a..found[7].unwrap()].to_vec());
        let kind: String = group(clean, &found, 1).split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect::<String>()).collect::<Vec<_>>().join(" ");
        let word = re(&format!(r"(?<![\w.])(?<!->){}\b", esc(local)));
        let again = re(&format!(r"(?<![\w.]){TYPE}[\s*]+{}\b", esc(local)));
        if again.find_all(slice(clean, part.opening, part.end)).len() != 1 {
            continue;
        }
        let mut removals = vec![(fstart, found[1].unwrap())];
        let mut reads: Vec<(usize, usize)> = vec![];
        let mut assigned: Option<usize> = if value.is_some() { Some(fstart) } else { None };
        let mut broke = false;
        for hit in finditer(&word, clean, found[1].unwrap(), part.end) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            let before = rstrip(slice(clean, part.opening, hs));
            let after = slice(clean, he, part.end);
            let mut store = store_re.match_at(after, 0).map(|m| (group(after, &m, 1).to_vec(), m[1].unwrap()));
            if store.is_none() && value.is_none() {
                if let Some(m) = copy_re.match_at(after, 0) {
                    store = held(&part, group(after, &m, 1), hs)?.map(|v| (v, m[1].unwrap()));
                }
            }
            if let (Some((literal, stop)), true) = (&store, value.is_none()) {
                if before.last().map_or(false, |c| ";{}".contains(*c)) {
                    let line = (rfind_char(clean, '\n', hs) + 1) as usize;
                    if !strip(slice(clean, line, hs)).is_empty() {
                        broke = true;
                        break;
                    }
                    value = Some(literal.clone());
                    assigned = Some(hs);
                    removals.push((line, he + stop));
                    continue;
                }
            }
            let ends = |p: &str| {
                let p = cs(p);
                before.len() >= p.len() && before[before.len() - p.len()..] == p[..]
            };
            let written = written_re.match_at(after, 0).is_some()
                || ends("++")
                || ends("--")
                || (ends("&") && !ends("&&") && address_of(before));
            if written || value.is_none() {
                broke = true;
                break;
            }
            reads.push((hs, he));
        }
        if !broke {
            if let Some(v) = &value {
                if let Some(literal) = spelling(&kind, v)? {
                    if !reads.is_empty() && assigned.is_some() {
                        out.push((removals, reads, literal));
                    }
                }
            }
        }
    }
    Ok(out)
}

fn written(source: &[char], chosen: &[&Found]) -> Text {
    let mut edits: Vec<Edit> = vec![];
    for (removals, reads, literal) in chosen {
        edits.extend(removals.iter().map(|&(a, b)| (a, b, vec![])));
        edits.extend(reads.iter().map(|&(a, b)| (a, b, literal.clone())));
    }
    // `mark = count;` goes whole, and the read of `count` in it with it.
    let gone: Vec<(usize, usize)> = chosen.iter().flat_map(|(removals, _, _)| removals.iter().copied()).collect();
    edits.retain(|(a, b, text)| text.is_empty() || !gone.iter().any(|(s, e)| s <= a && b <= e));
    edits.sort();
    edits.reverse();
    splice(source.to_vec(), &edits)
}

/// `variants(source, name)`; `None` when a literal is beyond an `i128`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let found = locals(source, name).ok()?;
    if found.is_empty() {
        return Some(vec![]);
    }
    let mut choices: Vec<Vec<&Found>> = vec![];
    if found.len() > 1 {
        choices.push(found.iter().collect());
    }
    choices.extend(found.iter().map(|f| vec![f]));
    let mut result: Vec<Text> = vec![];
    for chosen in choices {
        let child = written(source, &chosen);
        if child != source && !result.contains(&child) {
            result.push(child);
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    Some(result.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_local_restore.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])),
            None => "ni".into(),
        }),
        n if n.starts_with("constant_local_restore.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(s32 arg0) {\n    s32 *p;\n    s32 n;\n    s32 mark;\n    s32 kind;\n\n    n = 1;\n    mark = n;\n    p = g(arg0);\n    while (p != 0) {\n        kind = p[1];\n        if (kind == mark) {\n            return n | 0x8000;\n        }\n        p = (s32 *)p[4];\n        n++;\n    }\n    return 0;\n}\n";

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().iter().map(|(_, t)| st(t)).collect()
    }

    fn exact() -> String {
        SRC.replace("    s32 mark;\n", "").replace("    mark = n;\n", "").replace("kind == mark", "kind == 1")
    }

    #[test]
    fn a_copy_of_a_local_holding_a_literal_is_the_literal() {
        assert_eq!(run(SRC), vec![exact()]);
        assert_eq!(run(&SRC.replace("mark = n;", "mark = 1;")), vec![exact()]);
        let apart = SRC.replace("    mark = n;\n    p = g(arg0);\n", "    p = g(arg0);\n    mark = n;\n");
        assert_eq!(run(&apart), vec![exact()]);
    }

    #[test]
    fn a_mask_after_a_group_reads_the_local() {
        let of = |e: &str| run(&format!("s32 f(Rec *p, s32 a) {{\n    u32 lit;\n\n    lit = 0xFFFFFF;\n    return {e};\n}}\n"));
        assert_eq!(of("(((Rec *) p)->m0) & lit").len(), 1);
        assert_eq!(of("g(a) & lit").len(), 1);
        assert_eq!(of("(a + 4) & lit").len(), 1);
        assert!(of("*(s32 *) &lit").is_empty());
        assert!(of("g(&lit)").is_empty());
        assert!(of("(s32) &lit").is_empty());
    }

    #[test]
    fn the_literal_fits_both_types_and_takes_the_copys_sign() {
        assert!(run(&SRC.replace("s32 mark;", "u32 mark;"))[0].contains("kind == 1U"));
        assert!(run(&SRC.replace("n = 1;", "n = -1;"))[0].contains("kind == (-1)"));
        assert!(run(&SRC.replace("n = 1;", "n = 0x1FF;").replace("s32 mark;", "u8 mark;")).is_empty());
        assert!(run(&SRC.replace("n = 1;", "n = 0x1FF;").replace("s32 n;", "u8 n;")).is_empty());
    }

    #[test]
    fn declines_a_source_that_may_hold_something_else() {
        for (old, new) in [
            ("    mark = n;\n", "    n++;\n    mark = n;\n"),
            ("    mark = n;\n", "    if (arg0) {\n        n = 2;\n    }\n    mark = n;\n"),
            ("    mark = n;\n", "again:\n    mark = n;\n"),
            ("    n = 1;\n", "    if (arg0)\n        n = 1;\n"),
            ("    n = 1;\n", "    n = arg0;\n"),
            ("    n = 1;\n", "    n = 1;\n    h(&n);\n"),
            ("        n++;\n", "        n++;\n        mark = n;\n"),
            ("        n++;\n", "        n++;\n        h(&mark);\n"),
            ("    mark = n;\n    p = g(arg0);\n", "    p = g(arg0);\n    for (;\n    mark = n; ) {\n    }\n"),
        ] {
            let source = SRC.replace(old, new);
            assert_ne!(source, SRC);
            assert!(run(&source).is_empty(), "{source}");
        }
    }

    #[test]
    fn both_locals_written_out_drop_the_copy_once() {
        let out = run(&SRC.replace("        n++;\n", ""));
        assert_eq!(out.len(), 3);
        let both = exact().replace("        n++;\n", "").replace("    s32 n;\n", "").replace("    n = 1;\n", "").replace("return n |", "return 1 |");
        assert_eq!(out[0], both);
        assert!(out[1].contains("mark = 1;") && out[2] == exact().replace("        n++;\n", ""));
    }
}
