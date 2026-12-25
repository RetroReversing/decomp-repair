//! chained_const_field_store_sort: a contiguous run of single or chained constant stores to raw
//! byte-offset fields of one base pointer (`*((f32 *)(((char *)p) + 8)) = *((f32 *)(((char *)p) + 0xC)) = 0.0f;`
//! or `M2C_FIELD(p, f32 *, off) = 0.0f;`), unchained into individual statements and sorted in
//! ascending byte-offset order.
//!
//! Prior search steps (`float_zero_store_chain`, `same_line_store_reverse`, etc.) often leave
//! matrix or struct zero-init blocks with chained assignments out of offset order, which prevents
//! store-ordering passes from matching the run. Unchaining and sorting the 0.0f matrix stores by
//! ascending offset drops an N64 orthographic matrix builder (`func_8022A848`, IDO 7.1 `-O2`) from
//! score 35 to 5 in one step (and combined with `bitcast_float_param_retype` reaches 0).
use std::collections::HashSet;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "chained_const_field_store_sort";
const TABLES: &str = "parallel_table_store_sort";
const MIN_TABLE_STORES: usize = 4;
const LIMIT: usize = 8;
const MIN_STORES: usize = 3;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, TABLES],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(is_ident_char)
}

fn close_of(s: &str, open: usize) -> Option<usize> {
    let (o, c) = match s[open..].chars().next()? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, ch) in s[open..].char_indices() {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

fn words(s: &str, word: &str) -> Vec<usize> {
    let b = s.as_bytes();
    s.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| {
            (i == 0 || !is_ident_char(b[i - 1] as char))
                && b.get(i + word.len()).is_none_or(|c| !is_ident_char(*c as char))
        })
        .collect()
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if t.starts_with('(') && t.ends_with(')') && close_of(t, 0) == Some(t.len() - 1) {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

fn parse_int_literal(s: &str) -> Option<i64> {
    let t = s.trim();
    let (neg, rest) = match t.strip_prefix('-') {
        Some(r) => (true, r.trim()),
        None => (false, t),
    };
    let rest = rest.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    let val = if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()?
    } else if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
        rest.parse::<i64>().ok()?
    } else {
        return None;
    };
    Some(if neg { -val } else { val })
}

fn is_const_literal(s: &str) -> bool {
    let t = s.trim();
    let t = t.strip_prefix('-').unwrap_or(t).trim();
    if t.is_empty() {
        return false;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        let hex = hex.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
        return !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    let body = t.trim_end_matches(|c| matches!(c, 'f' | 'F' | 'u' | 'U' | 'l' | 'L'));
    let mut saw_digit = false;
    let mut saw_dot = false;
    for c in body.chars() {
        if c.is_ascii_digit() {
            saw_digit = true;
        } else if c == '.' && !saw_dot {
            saw_dot = true;
        } else {
            return false;
        }
    }
    saw_digit
}

/// Split a statement (without trailing `;`) at top-level plain `=` signs.
fn split_top_level_assigns(stmt: &str) -> Option<Vec<&str>> {
    let bytes = stmt.as_bytes();
    let mut parts = vec![];
    let mut depth = 0i32;
    let mut last = 0usize;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
                let next = bytes.get(i + 1).copied();
                if next == Some(b'=') {
                    return None;
                }
                if matches!(
                    prev,
                    Some(b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^')
                ) {
                    return None;
                }
                parts.push(stmt[last..i].trim());
                last = i + 1;
            }
            _ => {}
        }
    }
    parts.push(stmt[last..].trim());
    if parts.len() >= 2 && parts.iter().all(|p| !p.is_empty()) {
        Some(parts)
    } else {
        None
    }
}

/// Extract `(base_ident, byte_offset)` from a raw byte-offset deref lvalue:
/// - `*((T *) (((char *) base) + off))` / `*(T *)((u8 *)base + off)` / `*(T *)((s8 *)base + off)`
/// - `M2C_FIELD(base, T *, off)`
fn parse_offset_lvalue(lhs: &str) -> Option<(String, i64)> {
    let t = strip_outer_parens(lhs);
    if let Some(inner) = t.strip_prefix("M2C_FIELD") {
        let inner = inner.trim();
        if inner.starts_with('(') && inner.ends_with(')') && close_of(inner, 0) == Some(inner.len() - 1) {
            let args: Vec<&str> = inner[1..inner.len() - 1].split(',').map(str::trim).collect();
            if args.len() == 3 && is_ident(args[0]) {
                let off = parse_int_literal(args[2])?;
                return Some((args[0].to_string(), off));
            }
        }
        return None;
    }
    let after_star = t.strip_prefix('*')?.trim();
    let after_star = strip_outer_parens(after_star);
    // Expect `(T *) <addr>`
    if !after_star.starts_with('(') {
        return None;
    }
    let cast_close = close_of(after_star, 0)?;
    let cast_ty = after_star[1..cast_close].trim();
    if !cast_ty.ends_with('*') {
        return None;
    }
    let addr = strip_outer_parens(&after_star[cast_close + 1..]);
    // Split `<byte_ptr> + <off>` at top-level `+`
    let mut depth = 0i32;
    let mut plus_pos = None;
    for (i, ch) in addr.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' if depth == 0 => {
                if plus_pos.is_some() {
                    return None;
                }
                plus_pos = Some(i);
            }
            _ => {}
        }
    }
    let (base_expr, off) = match plus_pos {
        Some(p) => (strip_outer_parens(&addr[..p]), parse_int_literal(&addr[p + 1..])?),
        None => (addr, 0),
    };
    // Expect `(char *) base` / `(u8 *) base` / `(s8 *) base` / `(unsigned char *) base` / `(signed char *) base`
    if !base_expr.starts_with('(') {
        return None;
    }
    let bcast_close = close_of(base_expr, 0)?;
    let bcast_ty = base_expr[1..bcast_close]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let is_byte_ptr = matches!(
        bcast_ty.as_str(),
        "char *"
            | "char*"
            | "u8 *"
            | "u8*"
            | "s8 *"
            | "s8*"
            | "unsigned char *"
            | "unsigned char*"
            | "signed char *"
            | "signed char*"
    );
    if !is_byte_ptr {
        return None;
    }
    let base_name = strip_outer_parens(&base_expr[bcast_close + 1..]);
    if is_ident(base_name) {
        Some((base_name.to_string(), off))
    } else {
        None
    }
}

struct ParsedLine {
    start: usize,
    end: usize,
    indent: String,
    base: String,
    rhs: String,
    chained: bool,
    stores: Vec<(i64, String)>,
}

fn parse_store_line(line: &str, start: usize, end: usize) -> Option<ParsedLine> {
    let trimmed = line.trim();
    let stmt = trimmed.strip_suffix(';')?;
    let parts = split_top_level_assigns(stmt)?;
    let rhs = *parts.last()?;
    if !is_const_literal(rhs) {
        return None;
    }
    let lhs_parts = &parts[..parts.len() - 1];
    let mut base: Option<String> = None;
    let mut stores = Vec::with_capacity(lhs_parts.len());
    for &lhs in lhs_parts {
        let (b, off) = parse_offset_lvalue(lhs)?;
        if let Some(ref prev) = base {
            if prev != &b {
                return None;
            }
        } else {
            base = Some(b);
        }
        stores.push((off, lhs.to_string()));
    }
    let indent_len = line.len() - line.trim_start().len();
    Some(ParsedLine {
        start,
        end,
        indent: line[..indent_len].to_string(),
        base: base?,
        rhs: rhs.to_string(),
        chained: lhs_parts.len() >= 2,
        stores,
    })
}

/// `name[K] = constant;` of one of `tables` (the body's local arrays, in the order declared): (table, K).
fn parse_table_store(line: &str, tables: &[String]) -> Option<(usize, i64)> {
    let parts = split_top_level_assigns(line.trim().strip_suffix(';')?)?;
    if parts.len() != 2 || !is_const_literal(strip_outer_parens(parts[1])) {
        return None;
    }
    let (table, subscript) = parts[0].strip_suffix(']')?.split_once('[')?;
    let at = tables.iter().position(|t| t == table.trim())?;
    Some((at, parse_int_literal(subscript)?))
}

/// The names of the arrays `body` declares on lines of their own, in order.
fn local_tables(body: &str) -> Vec<String> {
    body.lines()
        .filter_map(|line| {
            let (head, rest) = line.trim().strip_suffix("];")?.split_once('[')?;
            let (kind, name) = head.trim_end().rsplit_once([' ', '*'])?;
            let kind = kind.trim();
            (is_ident(name) && !kind.is_empty() && !kind.starts_with("return") && !rest.contains(['[', '=']) && !kind.contains(['=', '(']))
                .then(|| name.to_string())
        })
        .collect()
}

/// Runs of constant stores into several local tables, which m2c keeps in the scheduler's order (grouped by the
/// register holding each constant) while the source filled them element by element: each run sorted by subscript
/// and then by the tables' declaration order, and (a second child) table by table. uopt numbers the constants'
/// registers by first use, so the order of the statements decides every register of the block (one N64 function,
/// 36 stores into three f32[12] tables under IDO 7.1 `-O2`: with float_argument_bits after it, 1928 to 0).
fn table_variants(src: &str, open: usize, end: usize) -> Vec<(String, Vec<char>)> {
    let body = &src[open..=end];
    let tables = local_tables(body);
    if tables.len() < 2 {
        return vec![];
    }
    let mut out = vec![];
    for by_element in [true, false] {
        let mut child = String::new();
        let mut run: Vec<((usize, i64), &str)> = vec![];
        let mut changed = false;
        let mut flush = |run: &mut Vec<((usize, i64), &str)>, child: &mut String| {
            let mut keys: Vec<(usize, i64)> = run.iter().map(|r| r.0).collect();
            keys.sort_unstable();
            keys.dedup();
            // a repeated element keeps its order: moving its two stores apart could change which one stays
            let sortable = run.len() >= MIN_TABLE_STORES && keys.len() == run.len() && keys.first().map(|k| k.0) != keys.last().map(|k| k.0);
            if sortable {
                let mut sorted = run.clone();
                sorted.sort_by_key(|&((table, at), _)| if by_element { (at, table as i64) } else { (table as i64, at) });
                changed |= sorted.iter().map(|r| r.0).ne(run.iter().map(|r| r.0));
                sorted.iter().for_each(|r| child.push_str(r.1));
            } else {
                run.iter().for_each(|r| child.push_str(r.1));
            }
            run.clear();
        };
        for line in body.split_inclusive('\n') {
            match parse_table_store(line, &tables) {
                Some(key) if line.ends_with('\n') => run.push((key, line)),
                _ => {
                    flush(&mut run, &mut child);
                    child.push_str(line);
                }
            }
        }
        flush(&mut run, &mut child);
        if changed {
            let whole: Vec<char> = format!("{}{child}{}", &src[..open], &src[end + 1..]).chars().collect();
            if out.iter().all(|(_, c)| *c != whole) {
                out.push((TABLES.to_string(), whole));
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some((_paren, _close, open)) = words(&src, &fname).into_iter().find_map(|at| {
        let after = src[at + fname.len()..].trim_start();
        let paren = src.len() - after.len();
        if !after.starts_with('(') {
            return None;
        }
        let close = close_of(&src, paren)?;
        let rest = src[close + 1..].trim_start();
        rest.starts_with('{').then(|| (paren, close, src.len() - rest.len()))
    }) else {
        return vec![];
    };
    let Some(end) = close_of(&src, open) else { return vec![] };
    let tables = table_variants(&src, open, end);

    // Collect line spans inside the function body.
    let mut line_spans = vec![];
    let mut pos = open;
    for raw in src[open..=end].split_inclusive('\n') {
        let len = raw.len();
        let content = raw.trim_end_matches(['\r', '\n']);
        line_spans.push((pos, pos + content.len(), content));
        pos += len;
    }

    let mut out = vec![];
    let mut i = 0usize;
    while i < line_spans.len() {
        let (ls, le, content) = line_spans[i];
        let Some(first) = parse_store_line(content, ls, le) else {
            i += 1;
            continue;
        };
        let mut run = vec![first];
        let mut j = i + 1;
        while j < line_spans.len() {
            let (ns, ne, nc) = line_spans[j];
            if let Some(next) = parse_store_line(nc, ns, ne) {
                if next.base == run[0].base && next.rhs == run[0].rhs {
                    run.push(next);
                    j += 1;
                    continue;
                }
            }
            break;
        }
        i = j;

        let total_stores: usize = run.iter().map(|r| r.stores.len()).sum();
        if total_stores < MIN_STORES {
            continue;
        }
        let any_chained = run.iter().any(|r| r.chained);
        let mut all_stores: Vec<(i64, String)> =
            run.iter().flat_map(|r| r.stores.iter().cloned()).collect();
        let unique: HashSet<i64> = all_stores.iter().map(|(o, _)| *o).collect();
        if unique.len() != all_stores.len() {
            continue;
        }
        let already_sorted = all_stores.windows(2).all(|w| w[0].0 < w[1].0);
        if !any_chained && already_sorted {
            continue;
        }
        all_stores.sort_by_key(|(o, _)| *o);

        let indent = &run[0].indent;
        let rhs = &run[0].rhs;
        let replacement = all_stores
            .iter()
            .map(|(_, lhs)| format!("{indent}{lhs} = {rhs};"))
            .collect::<Vec<_>>()
            .join("\n");

        let run_start = run.first().unwrap().start;
        let run_end = run.last().unwrap().end;
        let mut child = src.clone();
        child.replace_range(run_start..run_end, &replacement);
        if child != src {
            out.push((FAMILY.to_string(), cs(&child)));
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    out.extend(tables);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chained_const_field_store_sort.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn unchains_and_sorts_raw_offset_zero_stores() {
        let src = "\
void f(void *arg0) {
  *((f32 *) (((char *) arg0) + 4)) = 0.0f;
  *((f32 *) (((char *) arg0) + 8)) = *((f32 *) (((char *) arg0) + 0xC)) = *((f32 *) (((char *) arg0) + 0x18)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x2C)) = *((f32 *) (((char *) arg0) + 0x1C)) = *((f32 *) (((char *) arg0) + 0x20)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x24)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x10)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x38)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x3C)) = 1.0f;
}
";
        let res = run(src);
        assert_eq!(res.len(), 1, "{res:?}");
        let expected = "\
void f(void *arg0) {
  *((f32 *) (((char *) arg0) + 4)) = 0.0f;
  *((f32 *) (((char *) arg0) + 8)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0xC)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x10)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x18)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x1C)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x20)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x24)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x2C)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x38)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0x3C)) = 1.0f;
}
";
        assert_eq!(res[0], expected);
    }

    #[test]
    fn skips_already_sorted_unchained_or_duplicate_offsets() {
        let sorted = "\
void f(void *p) {
  *(f32 *)((u8 *)p + 4) = 0.0f;
  *(f32 *)((u8 *)p + 8) = 0.0f;
  *(f32 *)((u8 *)p + 0xC) = 0.0f;
}
";
        assert!(run(sorted).is_empty());

        let dup = "\
void f(void *p) {
  *(f32 *)((u8 *)p + 8) = *(f32 *)((u8 *)p + 8) = *(f32 *)((u8 *)p + 4) = 0.0f;
}
";
        assert!(run(dup).is_empty());
    }

    #[test]
    fn sorts_stores_into_parallel_tables_by_element_and_by_table() {
        let src = "void f(void *p) {\n    f32 a[2];\n    f32 b[2];\n    b[0] = 1.0f;\n    a[1] = (-2.0f);\n    a[0] = 3.0f;\n    b[1] = 4.0f;\n    g(p, a, b);\n}\n";
        let res = run(src);
        assert!(res[0].contains("    a[0] = 3.0f;\n    b[0] = 1.0f;\n    a[1] = (-2.0f);\n    b[1] = 4.0f;\n"), "{res:?}");
        assert!(res[1].contains("    a[0] = 3.0f;\n    a[1] = (-2.0f);\n    b[0] = 1.0f;\n    b[1] = 4.0f;\n"), "{res:?}");
        assert!(run(&res[0]).iter().all(|c| *c != res[0]));
    }
}
