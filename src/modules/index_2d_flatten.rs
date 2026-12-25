//! index_2d_flatten.py: a header-less `extern T NAME[][N];` read as `NAME[row][col]`, offered as the flat `NAME[col + row * N]`
//! in both operand orders. Texts are `&[char]`, every index a code-point offset.
//!
//! A table declared with both sizes, `extern T NAME[R][N];` (or defined, `static T NAME[R][N] = {...};`), is taken
//! too (`sized`): the flat declaration `extern T NAME[];` where it is an `extern`, and the cast subscript
//! `((T *) NAME)[row * N + col]` with the declaration kept, which is all a definition allows. Columns that are all
//! constants (`NAME[i][0]`, `NAME[i][1]`, `NAME[i][2]`) are written the way such a table is by hand, `NAME[i * N]`,
//! `NAME[i * N + 1]`, as one child per spelling, every read at once (one read alone keeps the other expansion).
//!
//! Why: GCC 2.7.2 (SN, -O1 -mgas) expands `NAME[i][K]` to the address `(plus (symbol_ref NAME+K) (reg))`, which is
//! legitimate there, so each read is the assembler's `lui $at; addu $at; lh %lo(NAME+K)($at)` and no `la` exists for
//! loop.c to hoist. The flat subscript builds `la` + `addu` + `mem (reg)`: the `la`s become loop movables and take
//! saved registers, and since `move_movables` doubles its threshold per moved movable, which other invariants reach
//! the outer preheader changes with them. A 446-instruction vertex lighting loop reading a 3 x 3 `s16` table three
//! times per pass: 8112 -> 0, from the flat declaration and from the cast alike. A table of records whose members
//! share one type is `record_array_flat_decl` (the declaration) and `flat_member_subscript` (the cast), not this.
use super::csource::{blank, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::{cs, escape};

const FAMILY: &str = "index_2d_flatten";
const I: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

/// `_uses(clean, name, source, start)`: `(from, to, row, col)` of every `name[row][col]` after `start`, `None` when a use is another shape.
fn uses(clean: &[char], name: &[char], source: &[char], start: usize) -> Option<Vec<(usize, usize, Text, Text)>> {
    let mut found = vec![];
    let word = re(&format!(r"\b{}\b", escape(name).iter().collect::<String>()));
    let tail = slice(clean, start, clean.len());
    for hit in word.find_all(tail) {
        let at = start + hit[0].unwrap();
        let first = start + hit[1].unwrap();
        let row_end = if clean.get(first) == Some(&'[') { close(clean, first, '[', ']') } else { None };
        let col_end = match row_end {
            Some(r) if r != 0 && clean.get(r) == Some(&'[') => close(clean, r, '[', ']'),
            _ => None,
        };
        let (Some(r), Some(c)) = (row_end, col_end) else { return None };
        if c == 0 { return None; }
        found.push((at, c, strip(slice(source, first + 1, r - 1)).to_vec(), strip(slice(source, r + 1, c - 1)).to_vec()));
    }
    Some(found)
}

fn term(text: &[char]) -> Text {
    if re(&format!(r"^(?:{I}|\d+|0[xX][0-9A-Fa-f]+)\Z")).search(text, 0).is_some() { return text.to_vec(); }
    let mut o = vec!['('];
    o.extend_from_slice(text);
    o.push(')');
    o
}

fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

const NUM: &str = r"0[xX][0-9A-Fa-f]+|\d+";

fn is_zero(text: &[char]) -> bool {
    let t: String = text.iter().collect();
    let digits = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(&t);
    !digits.is_empty() && digits.chars().all(|c| c == '0')
}

/// The children of a table declared with both sizes, `NAME[R][N]`: see the module's head.
fn sized(source: &[char], clean: &[char], result: &mut Vec<(String, Text)>) {
    let decl_re = re_m(&format!(
        r"^[ \t]*((?:extern|static)\s+)?((?:(?:volatile|const|unsigned|signed|struct)\s+)*{I}[ \t]+\**)({I})\[(?:{NUM})\]\[({NUM})\][ \t]*(;|=)"));
    let number = re(&format!(r"^(?:{NUM})\Z"));
    let keyword = re(r"^(?:return|else|goto|case|do|sizeof|typedef)\s");
    for decl in finditer(&decl_re, clean, 0, clean.len()) {
        let kind = group(clean, &decl, 2);
        if keyword.search(kind, 0).is_some() { continue; }
        let table = group(clean, &decl, 3).to_vec();
        let width = group(clean, &decl, 4).to_vec();
        let Some(found) = uses(clean, &table, source, decl[1].unwrap()) else { continue };
        let probe = join(&[&table, &cs("[")]);
        let has = |t: &[char]| t.windows(probe.len()).any(|w| w == &probe[..]);
        if found.is_empty() || found.iter().any(|(_, _, r, c)| has(&join(&[r, c]))) { continue; }
        // A record's member of the same shape (`grid[3][3];` inside a struct) is read as `p->grid[i][j]`: not a table.
        let member = |at: usize| matches!(clean[..at].iter().rev().find(|c| !c.is_whitespace()), Some('.') | Some('>'));
        if found.iter().any(|(at, ..)| member(*at)) { continue; }
        let constant = found.iter().all(|(_, _, _, c)| number.search(c, 0).is_some());
        let external = group(clean, &decl, 1).starts_with(&cs("extern")) && group(clean, &decl, 5) == &cs(";")[..];
        let cast = join(&[&cs("(("), strip(kind), &cs(" *) "), &table, &cs(")")]);
        // Constant columns have one spelling worth a compile (`0 + i * N` is the same tree as `i * N`).
        let orders: &[bool] = if constant { &[false] } else { &[true, false] };
        for flat_decl in [true, false] {
            if flat_decl && !external { continue; }
            for &column_first in orders {
                let mut text = source.to_vec();
                for (at, to, row, col) in found.iter().rev() {
                    let scaled = join(&[&term(row), &cs(" * "), &width]);
                    let index = if constant && is_zero(col) { scaled }
                        else if column_first { join(&[col, &cs(" + "), &scaled]) }
                        else { join(&[&scaled, &cs(" + "), &term(col)]) };
                    let base: &[char] = if flat_decl { &table } else { &cast };
                    let piece = join(&[base, &cs("["), &index, &cs("]")]);
                    text = join(&[&text[..*at], &piece, &text[*to..]]);
                }
                if flat_decl {
                    let (_, ne) = span(&decl, 3);
                    text = join(&[&text[..ne], &cs("[];"), &text[decl[1].unwrap()..]]);
                }
                result.push((FAMILY.to_string(), text));
            }
        }
    }
}

/// `variants(source, name)` (`name` is unused by the Python too).
pub fn variants(source: &[char]) -> Vec<(String, Text)> {
    let clean = blank(source);
    let decl_re = re_m(&format!(
        r"^([ \t]*extern\s+(?:(?:volatile|const|unsigned|signed|struct)\s+)*{I}[ \t]+\**({I}))\[\]\[(0[xX][0-9A-Fa-f]+|\d+)\];"));
    let mut result = vec![];
    for decl in finditer(&decl_re, &clean, 0, clean.len()) {
        let table = group(&clean, &decl, 2).to_vec();
        let width = group(&clean, &decl, 3).to_vec();
        let Some(found) = uses(&clean, &table, source, decl[1].unwrap()) else { continue };
        let probe = join(&[&table, &cs("[")]);
        let has = |t: &[char]| t.windows(probe.len()).any(|w| w == &probe[..]);
        if found.is_empty() || found.iter().any(|(_, _, r, c)| has(&join(&[r, c]))) { continue; }
        for column_first in [true, false] {
            let mut text = source.to_vec();
            for (at, to, row, col) in found.iter().rev() {
                let scaled = join(&[&term(row), &cs(" * "), &width]);
                let index = if column_first { join(&[col, &cs(" + "), &scaled]) } else { join(&[&scaled, &cs(" + "), &term(col)]) };
                let piece = join(&[&table, &cs("["), &index, &cs("]")]);
                text = join(&[&text[..*at], &piece, &text[*to..]]);
            }
            let (ds, de) = span(&decl, 0);
            let (hs, _) = span(&decl, 1);
            let (ns, _) = span(&decl, 2);
            let flat = slice(source, hs, ns + table.len());
            text = join(&[&text[..ds], flat, &cs("[];"), &text[de..]]);
            result.push((FAMILY.to_string(), text));
        }
    }
    sized(source, &clean, &mut result);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "index_2d_flatten.variants" => Some(list(&variants(&text(a[0])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const LOOP: &str = "s32 f(s32 n) {\n    s32 i;\n    s32 sum = 0;\n    for (i = 0; i < n; i++) {\n        \
                        sum += tab[i][0];\n        sum += tab[i + 1][1];\n        sum += tab[i][0x2];\n    }\n    return sum;\n}\n";

    #[test]
    fn constant_columns_of_a_sized_table_become_the_flat_declaration_and_the_cast() {
        let out = run(&format!("extern s16 tab[3][3];\n{LOOP}"));
        assert_eq!(out.len(), 2);
        assert!(out[0].starts_with("extern s16 tab[];\n"));
        assert!(out[0].contains("sum += tab[i * 3];"));
        assert!(out[0].contains("sum += tab[(i + 1) * 3 + 1];"));
        assert!(out[0].contains("sum += tab[i * 3 + 0x2];"));
        assert!(out[1].starts_with("extern s16 tab[3][3];\n"));
        assert!(out[1].contains("sum += ((s16 *) tab)[i * 3];"));
        assert!(out[1].contains("sum += ((s16 *) tab)[(i + 1) * 3 + 1];"));
        assert!(out[1].contains("sum += ((s16 *) tab)[i * 3 + 0x2];"));
    }

    #[test]
    fn a_definition_keeps_its_declaration_and_gets_the_cast_only() {
        let out = run(&format!("static const u8 tab[2][3] = {{ {{ 1, 2, 3 }}, {{ 4, 5, 6 }} }};\n{LOOP}"));
        assert_eq!(out.len(), 1);
        assert!(out[0].starts_with("static const u8 tab[2][3] = {"));
        assert!(out[0].contains("sum += ((const u8 *) tab)[i * 3];"));
    }

    #[test]
    fn a_variable_column_gets_both_operand_orders() {
        let src = "extern s32 tab[4][7];\ns32 f(s32 i, s32 k) {\n    return tab[i][k - 1];\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 4);
        assert!(out[0].contains("extern s32 tab[];") && out[0].contains("return tab[k - 1 + i * 7];"));
        assert!(out[1].contains("extern s32 tab[];") && out[1].contains("return tab[i * 7 + (k - 1)];"));
        assert!(out[2].contains("extern s32 tab[4][7];") && out[2].contains("return ((s32 *) tab)[k - 1 + i * 7];"));
        assert!(out[3].contains("return ((s32 *) tab)[i * 7 + (k - 1)];"));
    }

    #[test]
    fn declines_a_table_used_another_way_and_c_without_one() {
        // A whole row has no flat spelling under a changed declaration, and the mix would keep the other expansion.
        let row = "extern s16 tab[3][3];\nvoid g(s16 *);\ns32 f(s32 i) {\n    g(tab[i]);\n    return tab[i][1];\n}\n";
        assert!(run(row).is_empty());
        let unused = "extern s16 tab[3][3];\ns32 f(s32 i) {\n    return i;\n}\n";
        assert!(run(unused).is_empty());
        let one = "extern s16 tab[9];\ns32 f(s32 i) {\n    return tab[i * 3 + 1];\n}\n";
        assert!(run(one).is_empty());
        let statement = "s32 f(s32 **a) {\n    return a[1][2];\n}\n";
        assert!(run(statement).is_empty());
        let member = "typedef struct {\n    s16 grid[3][3];\n} Board;\ns32 f(Board *b, s32 i) {\n    return b->grid[i][1];\n}\n";
        assert!(run(member).is_empty());
    }

    #[test]
    fn the_unsized_declaration_answers_as_before() {
        let src = "extern u16 table[][24];\nvoid f(void)\n{\n    v = table[0][3];\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("extern u16 table[];") && out[0].contains("v = table[3 + 0 * 24];"));
        assert!(out[1].contains("v = table[0 * 24 + 3];"));
    }
}
