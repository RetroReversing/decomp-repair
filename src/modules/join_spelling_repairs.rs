//! Three spellings a 2011-instruction N64 player update (SN GCC 2.8.1, `-G0 -mips3 -O2 ... -mfp32`) needed by hand
//! after its larger steps, each worth a few rows the permuter had no rewrite for:
//!
//! - `label_assignment_sink`: `v = 0;` written just before a label that another path jumps to (`else { v = 0;
//!   join: ... }`), moved after the label. Both paths had `v = 0` already, but only below the label does cse know it,
//!   so the zero locals initialised there are copied from `v` (`move $s0,$s7`) as in the target (185 -> 165).
//! - `table_pointer_local`: m2c's byte-offset table read `*(s32 *)(((i) + ((i) * 3)) + SYM)` written as a pointer
//!   local set at the head of the enclosing block, `p = (s32 *)(void *)SYM;`, and `p[i]`: the table address is then
//!   built before the index, and the branch before the block fills its delay slot with the `lui` as the target does
//!   (105 -> 45).
//! - `compound_temp_inline`: `t = EXPR; F -= t;` (or `+=`) with `t` not read again before it is assigned, written
//!   `F -= EXPR;`: the shift result goes to the register the target uses (115 -> 105).
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const SINK: &str = "label_assignment_sink";
const TABLE: &str = "table_pointer_local";
const INLINE: &str = "compound_temp_inline";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "join_spelling_repairs",
    families: &[SINK, TABLE, INLINE],
    needs: &["source", "name"],
    order: 176,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn has_word(text: &str, w: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|x| x == w)
}

/// Where `w` stands as a word in `text`, in characters.
fn words(text: &str, w: &str) -> Vec<usize> {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let chars: Vec<char> = text.chars().collect();
    let want: Vec<char> = w.chars().collect();
    (0..(chars.len() + 1).saturating_sub(want.len()))
        .filter(|&i| {
            !want.is_empty()
                && chars[i..i + want.len()] == want[..]
                && (i == 0 || !ident(chars[i - 1]))
                && chars.get(i + want.len()).map_or(true, |&c| !ident(c))
        })
        .collect()
}

fn rebuild(source: &[char], opening: usize, end: usize, lines: &[String]) -> Vec<char> {
    let mut child: Vec<char> = source[..opening + 1].to_vec();
    child.extend(lines.join("\n").chars());
    child.extend(source[end - 1..].iter());
    child
}

/// Whether every `goto label;` arrives with `set` just done: looking back from each, the statement is met before
/// anything else writes its two names, another label or the end of a block.
fn every_jump_set(clean: &[&str], label: &str, set: &str, lhs: &str, rhs: &str, local: bool) -> bool {
    let jump = format!("goto {label};");
    let writes = |line: &str, name: &str| {
        words(line, name).into_iter().any(|at| {
            let after = line.chars().skip(at + name.chars().count()).collect::<String>();
            let after = after.trim_start();
            (after.starts_with('=') && !after.starts_with("=="))
                || ["+=", "-=", "*=", "/=", "&=", "|=", "^=", "%=", "<<=", ">>=", "++", "--"].iter().any(|o| after.starts_with(o))
        })
    };
    clean.iter().enumerate().filter(|(_, l)| l.contains(&jump)).all(|(at, _)| {
        for line in clean[..at].iter().rev() {
            let t = line.trim();
            if t == set {
                return true;
            }
            if !local || t.contains('}') || t.ends_with(':') || writes(t, lhs) || writes(t, rhs) {
                return false;
            }
        }
        false
    })
}

fn sinks(lines: &[&str], clean: &[&str], out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], opening: usize, end: usize) {
    let mut n = 0;
    for i in 0..clean.len().saturating_sub(1) {
        let t = clean[i].trim();
        let next = clean[i + 1].trim();
        let Some(label) = next.strip_suffix(':') else { continue };
        if !is_ident(label) || label == "default" {
            continue;
        }
        let Some((lhs, rhs)) = t.strip_suffix(';').and_then(|x| x.split_once(" = ")) else { continue };
        if !is_ident(lhs) || !(rhs.chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == '-') || is_ident(rhs)) {
            continue;
        }
        // a path that jumps to the label without the value would now get it; a global might be changed on the way, so
        // every jump must set it just before
        let local = clean.iter().any(|l| {
            let l = l.trim();
            l.ends_with(';') && !l.contains('=') && l.split_whitespace().count() >= 2 && !l.starts_with("return") && !words(l, lhs).is_empty()
        });
        if !every_jump_set(clean, label, t, lhs, rhs, local) {
            continue;
        }
        let indent: String = lines.get(i + 2).unwrap_or(&lines[i]).chars().take_while(|c| c.is_whitespace()).collect();
        let mut all: Vec<String> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            if k == i {
                continue;
            }
            all.push(line.to_string());
            if k == i + 1 {
                all.push(format!("{indent}{}", t));
            }
        }
        out.push((cs(SINK), rebuild(source, opening, end, &all)));
        n += 1;
        if n >= LIMIT {
            break;
        }
    }
}

/// `*(T *)(((E) + ((E) * 3)) + SYM)`: (start, end, T, E, SYM) in `line`.
fn table_reads(line: &str) -> Vec<(usize, usize, String, String, String)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = line[from..].find("*(") {
        let s = from + at;
        from = s + 2;
        let rest = &line[s + 2..];
        let Some(close) = rest.find(" *)(((") else { continue };
        let ty = &rest[..close];
        if !is_ident(ty) {
            continue;
        }
        let after = &rest[close + " *)(((".len()..];
        // E up to ") + (("
        let Some(mid) = after.find(") + ((") else { continue };
        let e = &after[..mid];
        let tail = &after[mid + ") + ((".len()..];
        let want = format!("{e}) * 3)) + ");
        let Some(tail2) = tail.strip_prefix(&want) else { continue };
        let sym: String = tail2.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if !is_ident(&sym) || !tail2[sym.len()..].starts_with(')') {
            continue;
        }
        let len = 2 + close + " *)(((".len() + mid + ") + ((".len() + want.len() + sym.len() + 1;
        found.push((s, s + len, ty.to_string(), e.to_string(), sym));
    }
    found
}

fn tables(lines: &[&str], clean: &[&str], out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], opening: usize, end: usize) {
    let mut n = 0;
    for (i, l) in clean.iter().enumerate() {
        if clean[i].len() != lines[i].len() {
            continue;
        }
        for (s, e, ty, idx, sym) in table_reads(l) {
            // the enclosing block's opening line
            let mut depth = 0;
            let mut open = None;
            'back: for j in (0..i).rev() {
                for c in clean[j].chars().rev() {
                    match c {
                        '}' => depth += 1,
                        '{' if depth == 0 => {
                            open = Some(j);
                            break 'back;
                        }
                        '{' => depth -= 1,
                        _ => {}
                    }
                }
            }
            let Some(open) = open else { continue };
            let name = format!("{}_ptr", sym.to_lowercase());
            if clean.iter().any(|x| has_word(x, &name)) {
                continue;
            }
            let indent: String = lines[open + 1].chars().take_while(|c| c.is_whitespace()).collect();
            let mut all: Vec<String> = Vec::new();
            for (k, line) in lines.iter().enumerate() {
                if k == 1 {
                    all.push(format!("    {ty} *{name};"));
                }
                if k == i {
                    all.push(format!("{}{name}[{idx}]{}", &line[..s], &line[e..]));
                    continue;
                }
                all.push(line.to_string());
                if k == open {
                    all.push(format!("{indent}{name} = ({ty} *)(void *){sym};"));
                }
            }
            out.push((cs(TABLE), rebuild(source, opening, end, &all)));
            n += 1;
            if n >= LIMIT {
                return;
            }
        }
    }
}

fn depth_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn inlines(lines: &[&str], clean: &[&str], out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], opening: usize, end: usize) {
    let mut n = 0;
    for (i, l) in clean.iter().enumerate() {
        if clean[i].len() != lines[i].len() {
            continue;
        }
        // statements on this line: `t = EXPR;` then `F op= t;` (same line or the next)
        let text = l.trim();
        let (first, second, two_lines) = match text.find("; ") {
            Some(p) if text.ends_with(';') && text[p + 2..].ends_with(';') && !text[p + 2..].contains("; ") => (&text[..p + 1], &text[p + 2..], false),
            _ => match clean.get(i + 1) {
                Some(nx) if text.ends_with(';') && nx.trim().ends_with(';') => (text, nx.trim(), true),
                _ => continue,
            },
        };
        let Some((t, expr)) = first.strip_suffix(';').and_then(|x| x.split_once(" = ")) else { continue };
        if !is_ident(t) || expr.contains('=') && !expr.contains("==") {
            continue;
        }
        let Some((dest, op)) = [" -= ", " += "].iter().find_map(|op| second.strip_suffix(&format!("{op}{t};")).map(|d| (d, *op))) else { continue };
        if has_word(dest, t) {
            continue;
        }
        // `t` must not be read again before it is assigned
        let after = if two_lines { i + 2 } else { i + 1 };
        let mut read = false;
        for x in clean.iter().skip(after) {
            let xt = x.trim();
            if xt.starts_with(&format!("{t} = ")) && depth_of(x) <= depth_of(clean[i]) {
                break;
            }
            if has_word(x, t) {
                read = true;
                break;
            }
        }
        if read {
            continue;
        }
        let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
        let mut all: Vec<String> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            if k == i {
                all.push(format!("{indent}{dest}{op}{expr};"));
                continue;
            }
            if two_lines && k == i + 1 {
                continue;
            }
            all.push(line.to_string());
        }
        out.push((cs(INLINE), rebuild(source, opening, end, &all)));
        n += 1;
        if n >= LIMIT {
            break;
        }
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
    sinks(&lines, &clean, &mut out, source, part.opening, part.end);
    tables(&lines, &clean, &mut out, source, part.opening, part.end);
    inlines(&lines, &clean, &mut out, source, part.opening, part.end);
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_spelling_repairs.variants" if args.len() == 2 => {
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

    #[test]
    fn sinks_a_zero_below_its_label() {
        let src = "void f(s32 a) {\n    s32 k;\n    if (a) {\n        k = 0;\n        if (g()) goto join;\n    } else {\n        k = 0;\njoin:\n        h(k);\n    }\n}\n";
        let t = texts(src, SINK);
        assert_eq!(t.len(), 1, "{}", t.join("\n--\n"));
        assert!(t[0].contains("    } else {\njoin:\n        k = 0;\n        h(k);\n"), "{}", t[0]);
    }

    #[test]
    fn keeps_a_zero_above_a_label_a_jump_reaches_without_it() {
        let src = "void f(s32 a) {\n    s32 k;\n    k = 0;\nloop:\n    if (g()) {\n        k += 1;\n        goto loop;\n    }\n    h(k);\n}\n";
        assert!(texts(src, SINK).is_empty());
    }

    #[test]
    fn reads_a_byte_offset_table_through_a_pointer_local() {
        let src = "void f(u8 i, s32 a) {\n    s32 t;\n    if (a != 0) {\n        t = (a * *(s32 *)(((i & 0xFF) + ((i & 0xFF) * 3)) + D_8007FBA4)) >> 5;\n        g(t);\n    }\n}\n";
        let t = texts(src, TABLE);
        assert_eq!(t.len(), 1, "{}", t.join("\n--\n"));
        assert!(t[0].starts_with("void f(u8 i, s32 a) {\n    s32 *d_8007fba4_ptr;\n"), "{}", t[0]);
        assert!(t[0].contains("    if (a != 0) {\n        d_8007fba4_ptr = (s32 *)(void *)D_8007FBA4;\n        t = (a * d_8007fba4_ptr[i & 0xFF]) >> 5;\n"), "{}", t[0]);
    }

    #[test]
    fn inlines_a_temp_into_its_compound_assignment() {
        let src = "void f(void) {\n    s32 t;\n    t = (A * B) >> 0xC; P->y -= t;\n    t = 3;\n    g(t);\n}\n";
        let t = texts(src, INLINE);
        assert_eq!(t.len(), 1, "{}", t.join("\n--\n"));
        assert!(t[0].contains("    P->y -= (A * B) >> 0xC;\n    t = 3;\n"), "{}", t[0]);
        let read = src.replace("    t = 3;\n", "");
        assert!(texts(&read, INLINE).is_empty());
    }
}
