//! A table of records whose members are all one integer type, read as one flat array of that type: every
//! `tab[row][col].member` of a two-dimensional table, and every read through a byte pointer the search left beside it
//! (`p = (u8 *) &tab + 2; ... *(s16 *) (p + (row * 6 - 1) * (s32) sizeof(s16))`), becomes `((s16 *) tab)[row * 6 + k]`,
//! and the pointer goes.
//!
//! Why: SN GCC 2.7.2 (and the other GCC 2.x here) expands `tab[row][col].member` through `get_inner_reference`, so
//! every read folds into one absolute `lh %lo(tab+k)(row * 12)`. A flat subscript `t[row * 6 + k]` goes through
//! `pointer_int_sum`, which moves the constant onto the pointer: cse then keeps `&tab + 2` (the first member it
//! needed) in one saved register, later reads are `addu $v0, $s0, $v1; lh k($v0)` with the base first, each read
//! computes its own sum (combine splits it after cse, so nothing shares it), and the first read in the base's block
//! folds back into an absolute load, leaving one unused 8-byte slot in the frame (combine's `USE` of the dead sum).
//! A byte pointer set to `&tab + 2` gives the base register but not the order: cse knows its constant and puts the
//! offset first. A 1016-instruction level-select menu went 222 -> 22 with its three title reads written this way
//! (the last 22 were the frame); `record_array_flat_decl` covers one-dimensional tables read only as `tab[i].m`.
//! Every read of the table is rewritten at once, since a mix keeps the record expansion for the rest. Two children:
//! the cast subscript (the declaration kept) and the flat declaration `extern s16 tab[];`.

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "record_grid_flat_index",
    families: &["record_grid_flat_index"],
    needs: &["source", "name"],
    order: 157,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "record_grid_flat_index";
const WIDTH: &str = r"(?:[su](?:8|16|32)|(?:(?:unsigned|signed)\s+)?(?:char|short|int|long))";

/// `[(typedef name, member type, [member names])]` for structs whose members are all one integer type (two or more).
fn records(clean: &[char]) -> Vec<(String, String, Vec<String>)> {
    let st_rx = re(r"\btypedef\s+struct\s*(?:[A-Za-z_]\w*\s*)?\{([^{}]*)\}\s*([A-Za-z_]\w*)\s*;");
    let mem_rx = re(&format!(r"^\s*({WIDTH})\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*;"));
    let mut out = vec![];
    for m in finditer(&st_rx, clean, 0, clean.len()) {
        let body: String = group(clean, &m, 1).iter().collect();
        let name: String = group(clean, &m, 2).iter().collect();
        let (mut kinds, mut members): (Vec<String>, Vec<String>) = (vec![], vec![]);
        let mut ok = true;
        for stmt in body.split(';') {
            if stmt.trim().is_empty() {
                continue;
            }
            let line: Vec<char> = format!("{stmt};").chars().collect();
            let hits = finditer(&mem_rx, &line, 0, line.len());
            let Some(h) = hits.first() else {
                ok = false;
                break;
            };
            let kind = group(&line, h, 1).iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
            for item in group(&line, h, 2).iter().collect::<String>().split(',') {
                members.push(item.trim().to_string());
            }
        }
        if ok && kinds.len() == 1 && members.len() > 1 {
            out.push((name, kinds.pop().unwrap(), members));
        }
    }
    out
}

/// Bytes of one member type, `None` for a type this repair does not know.
fn width_size(kind: &str) -> Option<i64> {
    let k = kind.trim_start_matches("unsigned ").trim_start_matches("signed ");
    match k {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "int" | "long" => Some(4),
        _ => None,
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Index of the bracket matching the opening one at `open` (`[` or `(`), across nested brackets of both kinds.
fn close_of(t: &[char], open: usize) -> Option<usize> {
    let want = if t[open] == '[' { ']' } else { ')' };
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => {
                depth -= 1;
                if depth == 0 {
                    return (c == want).then_some(i);
                }
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while t.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    i
}

/// Positions of `word` as a whole identifier, not a member (`.word`, `->word`).
fn mentions(clean: &[char], word: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let mut i = 0;
    while i + word.len() <= clean.len() {
        if clean[i..i + word.len()] == word[..]
            && !(i > 0 && (is_word(clean[i - 1]) || clean[i - 1] == '.' || clean[i - 1] == '>'))
            && !clean.get(i + word.len()).is_some_and(|&c| is_word(c))
        {
            out.push(i);
            i += word.len();
        } else {
            i += 1;
        }
    }
    out
}

/// A byte count written `sizeof(T)`, `(s32) sizeof(T)` or as a literal; `None` when it is something else.
fn size_term(text: &str, kind: &str, size: i64) -> Option<i64> {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if let Ok(n) = t.parse::<i64>() {
        return Some(n);
    }
    let bare = t.strip_prefix("(s32)").or_else(|| t.strip_prefix("(int)")).unwrap_or(&t);
    let kind: String = kind.chars().filter(|c| !c.is_whitespace()).collect();
    (bare == format!("sizeof({kind})")).then_some(size)
}

/// The split of `text` at its last top-level binary `+` or `-`: `(head, sign, tail)`.
fn last_top_sum(text: &str) -> Option<(String, char, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut depth = 0i32;
    let mut found = None;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' | '-' if depth == 0 && i > 0 => {
                let prev = chars[..i].iter().rev().find(|c| !c.is_whitespace());
                if prev.is_some_and(|&p| is_word(p) || p == ')' || p == ']') {
                    found = Some(i);
                }
            }
            _ => {}
        }
    }
    let i = found?;
    Some((chars[..i].iter().collect::<String>().trim().to_string(), chars[i], chars[i + 1..].iter().collect::<String>().trim().to_string()))
}

/// `expr + add`, folding a literal term at the end of `expr` (`row * 6 - 1` and 1 give `row * 6`).
fn plus_const(expr: &str, add: i64) -> String {
    let expr = expr.trim();
    if add == 0 {
        return expr.to_string();
    }
    if let Some((head, sign, tail)) = last_top_sum(expr) {
        if let Ok(n) = tail.parse::<i64>() {
            let total = if sign == '+' { n + add } else { add - n };
            return match total {
                0 => head,
                t if t > 0 => format!("{head} + {t}"),
                t => format!("{head} - {}", -t),
            };
        }
    }
    if add > 0 { format!("{expr} + {add}") } else { format!("{expr} - {}", -add) }
}

/// `index * scale`, parenthesising an index that is not one word.
fn scaled(index: &str, scale: i64) -> String {
    let index = index.trim();
    if scale == 1 {
        return index.to_string();
    }
    if !index.is_empty() && index.chars().all(is_word) {
        format!("{index} * {scale}")
    } else {
        format!("({index}) * {scale}")
    }
}

/// The span of the statement `stmt_lo..=semicolon`, widened to its whole line when nothing else is on it, and to a
/// `do { ... } while (0);` that holds only this statement.
fn statement_removal(clean: &[char], lo: usize, semi: usize) -> (usize, usize) {
    let (mut lo, mut hi) = (lo, semi + 1);
    // A one-statement fence: `do {` before, `} while (0);` after.
    let mut b = lo;
    while b > 0 && clean[b - 1].is_whitespace() {
        b -= 1;
    }
    if b > 0 && clean[b - 1] == '{' {
        let mut d = b - 1;
        while d > 0 && clean[d - 1].is_whitespace() {
            d -= 1;
        }
        if d >= 2 && clean[d - 2..d] == ['d', 'o'] && !(d > 2 && is_word(clean[d - 3])) {
            let after = skip_ws(clean, hi);
            let tail: String = clean[after..(after + 32).min(clean.len())].iter().collect();
            let close = re(r"^\}\s*while\s*\(\s*0\s*\)\s*;");
            let t: Vec<char> = tail.chars().collect();
            if let Some(m) = finditer(&close, &t, 0, t.len()).first() {
                lo = d - 2;
                hi = after + m[1].unwrap();
            }
        }
    }
    let mut ls = lo;
    while ls > 0 && (clean[ls - 1] == ' ' || clean[ls - 1] == '\t') {
        ls -= 1;
    }
    let mut le = hi;
    while le < clean.len() && (clean[le] == ' ' || clean[le] == '\t') {
        le += 1;
    }
    if (ls == 0 || clean[ls - 1] == '\n') && clean.get(le) == Some(&'\n') {
        return (ls, le + 1);
    }
    (lo, hi)
}

/// Start of the statement that ends at or contains `at`: after the previous `;`, `{` or `}`.
fn statement_start(clean: &[char], at: usize) -> usize {
    let mut i = at;
    while i > 0 && !matches!(clean[i - 1], ';' | '{' | '}') {
        i -= 1;
    }
    skip_ws(clean, i)
}

struct Table {
    kind: String,
    array: String,
    size: i64,
    members: Vec<String>,
    cols: Option<i64>,
    decl: (usize, usize),
}

/// Edits for one table: `(lo, hi, flat index)` per read and `(lo, hi)` per statement to drop; `None` when a mention
/// of the table or of a byte pointer to it has no flat spelling.
fn table_edits(source: &[char], clean: &[char], tab: &Table) -> Option<(Vec<(usize, usize, String)>, Vec<(usize, usize)>)> {
    let n = tab.members.len() as i64;
    let row = n * tab.cols.unwrap_or(1);
    let arr: Vec<char> = tab.array.chars().collect();
    let mut reads = vec![];
    let mut drops = vec![];
    // Byte pointers to the table: `p = (u8 *) &tab + K;`, every set of one pointer with the same K.
    let alias_rx = re(&format!(
        r"\b([A-Za-z_]\w*)\s*=\s*\(\s*(?:u8|s8|char|unsigned\s+char|signed\s+char)\s*\*\s*\)\s*&\s*{}\s*\+\s*([^;]*?)\s*;",
        tab.array
    ));
    let mut aliases: Vec<(String, i64)> = vec![];
    let mut alias_sets: Vec<(usize, usize)> = vec![];
    for m in finditer(&alias_rx, clean, 0, clean.len()) {
        let p: String = group(clean, &m, 1).iter().collect();
        let k: String = group(source, &m, 2).iter().collect();
        let k = size_term(&k, &tab.kind, tab.size)?;
        if k % tab.size != 0 {
            return None;
        }
        match aliases.iter().find(|(a, _)| *a == p) {
            Some((_, prev)) if *prev != k / tab.size => return None,
            Some(_) => {}
            None => aliases.push((p, k / tab.size)),
        }
        alias_sets.push((m[0].unwrap(), m[1].unwrap()));
    }
    let in_sets = |i: usize| alias_sets.iter().any(|&(lo, hi)| i >= lo && i < hi);
    for i in mentions(clean, &arr) {
        if (i >= tab.decl.0 && i < tab.decl.1) || in_sets(i) {
            continue;
        }
        // `tab[e1][e2].member` (two dimensions) or `tab[e1].member`.
        let j = skip_ws(clean, i + arr.len());
        if clean.get(j) != Some(&'[') {
            return None;
        }
        let stop = close_of(clean, j)?;
        let first: String = source[j + 1..stop].iter().collect::<String>().trim().to_string();
        let mut k = skip_ws(clean, stop + 1);
        let mut second = None;
        if tab.cols.is_some() {
            if clean.get(k) != Some(&'[') {
                return None;
            }
            let stop2 = close_of(clean, k)?;
            second = Some(source[k + 1..stop2].iter().collect::<String>().trim().to_string());
            k = skip_ws(clean, stop2 + 1);
        }
        if clean.get(k) != Some(&'.') {
            return None;
        }
        k = skip_ws(clean, k + 1);
        let m0 = k;
        while clean.get(k).is_some_and(|&c| is_word(c)) {
            k += 1;
        }
        let member: String = clean[m0..k].iter().collect();
        let pos = tab.members.iter().position(|m| *m == member)? as i64;
        let index = match second {
            Some(col) => match col.parse::<i64>() {
                Ok(c) => plus_const(&scaled(&first, row), c * n + pos),
                Err(_) => plus_const(&format!("{} + {}", scaled(&first, row), scaled(&col, n)), pos),
            },
            None => plus_const(&scaled(&first, row), pos),
        };
        reads.push((i, k, index));
    }
    for (p, base) in &aliases {
        let pc: Vec<char> = p.chars().collect();
        // The pointer's own declaration, `u8 *p;`, with nothing else in it.
        let decl_rx = re(&format!(r"(?:\bu8|\bs8|\bchar|\bunsigned\s+char|\bsigned\s+char)\s*\*\s*{p}\s*;"));
        let decls: Vec<(usize, usize)> = finditer(&decl_rx, clean, 0, clean.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        let in_decl = |i: usize| decls.iter().any(|&(lo, hi)| i >= lo && i < hi);
        for i in mentions(clean, &pc) {
            if in_sets(i) || in_decl(i) {
                continue;
            }
            // `*(T *)(p + (E) * size)` or `*(T *)(p + K)`.
            let mut a = i;
            while a > 0 && clean[a - 1].is_whitespace() {
                a -= 1;
            }
            if a == 0 || clean[a - 1] != '(' {
                return None;
            }
            let open = a - 1;
            let close = close_of(clean, open)?;
            let cast_rx = re(&format!(r"\*\s*\(\s*{}\s*\*\s*\)\s*$", tab.kind.replace(' ', r"\s+")));
            let before: Vec<char> = clean[open.saturating_sub(40)..open].to_vec();
            let hit = finditer(&cast_rx, &before, 0, before.len());
            let lo = open - (before.len() - hit.first()?[0].unwrap());
            let after = skip_ws(clean, i + pc.len());
            if clean.get(after) != Some(&'+') {
                return None;
            }
            let rest: String = source[after + 1..close].iter().collect::<String>().trim().to_string();
            let index = if let Ok(k) = rest.parse::<i64>() {
                if k % tab.size != 0 {
                    return None;
                }
                plus_const(&base.to_string(), k / tab.size)
            } else {
                let rc: Vec<char> = rest.chars().collect();
                if rc.first() != Some(&'(') {
                    return None;
                }
                let e_close = close_of(&rc, 0)?;
                let inner: String = rc[1..e_close].iter().collect();
                let tail: String = rc[e_close + 1..].iter().collect::<String>().trim().to_string();
                let unit = size_term(tail.strip_prefix('*')?, &tab.kind, tab.size)?;
                if unit != tab.size {
                    return None;
                }
                plus_const(&inner, *base)
            };
            reads.push((lo, close + 1, index));
        }
        for (lo, hi) in decls {
            drops.push(statement_removal(clean, lo, hi - 1));
        }
    }
    for &(lo, hi) in &alias_sets {
        let start = statement_start(clean, lo);
        drops.push(statement_removal(clean, start, hi - 1));
    }
    if reads.is_empty() {
        return None;
    }
    // One-dimensional tables with no byte pointer are `record_array_flat_decl`'s.
    if tab.cols.is_none() && aliases.is_empty() {
        return None;
    }
    Some((reads, drops))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let recs = records(clean);
    if recs.is_empty() {
        return vec![];
    }
    let ext = re(r"\bextern\s+([A-Za-z_]\w*)\s+([A-Za-z_]\w*)\s*\[\s*\d*\s*\](?:\s*\[\s*(\d+)\s*\])?\s*;");
    let mut out = vec![];
    for d in finditer(&ext, clean, 0, clean.len()) {
        let kind: String = group(clean, &d, 1).iter().collect();
        let Some((_, width, members)) = recs.iter().find(|(n, _, _)| *n == kind) else { continue };
        let Some(size) = width_size(width) else { continue };
        let cols = if d.get(6).copied().flatten().is_some() {
            match group(clean, &d, 3).iter().collect::<String>().parse::<i64>() {
                Ok(c) if c > 0 => Some(c),
                _ => continue,
            }
        } else {
            None
        };
        let tab = Table {
            kind: width.clone(),
            array: group(clean, &d, 2).iter().collect(),
            size,
            members: members.clone(),
            cols,
            decl: (d[0].unwrap(), d[1].unwrap()),
        };
        let Some((reads, drops)) = table_edits(source, clean, &tab) else { continue };
        for flat_decl in [false, true] {
            let mut edits: Vec<(usize, usize, String)> = reads
                .iter()
                .map(|(lo, hi, index)| {
                    let spelled = if flat_decl { format!("{}[{index}]", tab.array) } else { format!("(({} *) {})[{index}]", tab.kind, tab.array) };
                    (*lo, *hi, spelled)
                })
                .collect();
            edits.extend(drops.iter().map(|&(lo, hi)| (lo, hi, String::new())));
            if flat_decl {
                edits.push((tab.decl.0, tab.decl.1, format!("extern {} {}[];", tab.kind, tab.array)));
            }
            edits.sort_by_key(|e| e.0);
            if edits.windows(2).any(|w| w[0].1 > w[1].0) {
                continue;
            }
            let mut text: Vec<char> = source.to_vec();
            for (lo, hi, rep) in edits.iter().rev() {
                text.splice(*lo..*hi, rep.chars());
            }
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_grid_flat_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const GRID: &str = "typedef struct { s16 x, id; } Txt;\nextern Txt tab[8][3];\nextern u8 rows[];\nvoid g(s32, s32);\n";

    #[test]
    fn flattens_a_grid_and_drops_the_byte_pointer() {
        // The level-select title reads (222 -> 22): one read through the record, the rest through a byte pointer the
        // search had fenced in a `do { } while (0);`.
        let src = format!(
            "{GRID}void f(s32 shown, s32 x) {{\n    s32 r = rows[shown];\n    u8 *tbl;\n    s32 y;\n    \
             do {{ tbl = (u8 *)&tab + (s32)sizeof(s16); }} while (0);\n    y = tab[r][0].id;\n    \
             if (y != 0) {{\n        g(x + *(s16 *)(tbl + (r * 6 - 1) * (s32)sizeof(s16)), y);\n    }}\n    \
             y = *(s16 *)(tbl + (rows[shown] * 6 + 2) * (s32)sizeof(s16));\n    if (y != 0) {{\n        \
             tbl = (u8 *)&tab + (s32)sizeof(s16);\n        g(x + *(s16 *)(tbl + (rows[shown] * 6 + 1) * (s32)sizeof(s16)), y);\n    }}\n}}\n"
        );
        let out = run(&src);
        assert_eq!(out.len(), 2);
        let cast = &out[0];
        assert!(cast.contains("y = ((s16 *) tab)[r * 6 + 1];"), "{cast}");
        assert!(cast.contains("g(x + ((s16 *) tab)[r * 6], y);"), "{cast}");
        assert!(cast.contains("y = ((s16 *) tab)[rows[shown] * 6 + 3];"), "{cast}");
        assert!(cast.contains("g(x + ((s16 *) tab)[rows[shown] * 6 + 2], y);"), "{cast}");
        assert!(!cast.contains("tbl"), "{cast}");
        assert!(!cast.contains("while (0)"), "{cast}");
        assert!(cast.contains("extern Txt tab[8][3];"));
        let flat = &out[1];
        assert!(flat.contains("extern s16 tab[];"), "{flat}");
        assert!(flat.contains("y = tab[r * 6 + 1];"), "{flat}");
    }

    #[test]
    fn flattens_record_reads_of_a_grid() {
        let src = format!("{GRID}void f(s32 r, s32 c) {{\n    g(tab[r][2].x, tab[r + 1][c].id);\n}}\n");
        let out = run(&src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("g(((s16 *) tab)[r * 6 + 4], ((s16 *) tab)[(r + 1) * 6 + c * 2 + 1]);"), "{}", out[0]);
    }

    #[test]
    fn declines_a_whole_element_or_an_unknown_pointer_use() {
        let whole = format!("{GRID}void h(Txt *);\nvoid f(s32 r) {{\n    h(&tab[r][0]);\n}}\n");
        assert!(run(&whole).is_empty());
        let escaped = format!(
            "{GRID}void h(u8 *);\nvoid f(s32 r) {{\n    u8 *p;\n    p = (u8 *)&tab + 2;\n    h(p);\n    g(tab[r][0].x, 0);\n}}\n"
        );
        assert!(run(&escaped).is_empty());
    }

    #[test]
    fn leaves_plain_one_dimensional_tables_to_record_array_flat_decl() {
        let src = "typedef struct { s16 x, id; } Txt;\nextern Txt tab[];\nvoid g(s32);\nvoid f(s32 r) {\n    g(tab[r].id);\n}\n";
        assert!(run(src).is_empty());
    }
}
