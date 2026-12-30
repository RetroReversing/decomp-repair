//! Rust-only repair: m2c's word-by-word struct copy in a strided loop where the source (or destination) pointer
//! advance is interleaved mid-copy, rewritten as a single struct assignment followed by the advance.
//!
//! When IDO 5.3 / 7.1 copies a small struct (e.g. a 12-byte `Vec3`) inside a loop, the scheduler interleaves the
//! source pointer increment (`addiu $a1, $a1, 0xC`) between the second word's load and store, so m2c emits:
//!
//! ```c
//! M2C_FIELD(var_v1, s32 *, -0xC) = (s32) M2C_FIELD(var_a1, s32 *, 0);
//! temp_t9 = M2C_FIELD(var_a1, s32 *, 4);
//! var_a1 += 0xC;
//! M2C_FIELD(var_v1, s32 *, -8) = temp_t9;
//! M2C_FIELD(var_v1, s32 *, -4) = (s32) M2C_FIELD(var_a1, s32 *, -4);
//! ```
//!
//! Existing `word_block_copy` and `word_temp_block_copy` require non-negative offsets and no interleaved pointer
//! advance, so they emit 0 variants on this shape. Collapsing the interleaved words into a single `__repair_wordsN`
//! struct assignment and placing the pointer advance after it lets IDO emit the native struct-copy sequence (on
//! Aero Fighters Assault `func_8028DE50` under `ido-5.3 -O2`: 55 -> 0 directly from the m2c draft; from the saved
//! best with redundant `((arg1 & 0xFFFF) & 0xFF)` also simplified: 55 -> 0).
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, re_m, slice, slice_from};
use super::wave5_l_util::Text;
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "interleaved_stride_word_block_copy",
    families: &["interleaved_stride_word_block_copy"],
    needs: &["source", "name"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "interleaved_stride_word_block_copy";
const IDENT: &str = r"[A-Za-z_]\w*";
const SNUM: &str = r"[+-]?(?:0[xX][0-9a-fA-F]+|\d+)";
const WORD: &str = r"(?:volatile\s+)?(?:s32|u32|int|f32|float|M2C_UNK|M2C_UNK32)";
const BYTEPTR: &str = r"(?:unsigned\s+char|signed\s+char|char|u8|s8)\s*\*";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn parse_signed_int(s: &str) -> Option<i128> {
    let s = s.trim();
    let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
        (true, r.trim())
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r.trim())
    } else {
        (false, s)
    };
    let val = if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        i128::from_str_radix(hex, 16).ok()?
    } else {
        rest.parse::<i128>().ok()?
    };
    Some(if neg { -val } else { val })
}

#[derive(Clone, Debug)]
struct Access {
    base: String,
    off: i128,
}

#[derive(Clone, Debug)]
enum StmtKind {
    DirectCopy { dst: Access, src: Access },
    TempLoad { temp: String, src: Access },
    TempStore { dst: Access, temp: String },
    PtrAdvance { ptr: String, delta: i128, raw: String },
}

#[derive(Clone, Debug)]
struct Stmt {
    start: usize,
    end: usize,
    indent: String,
    kind: StmtKind,
}

fn parse_access(expr: &str) -> Option<Access> {
    let e = strip_outer_parens(expr.trim());
    // Form 1: M2C_FIELD(base, s32 *, off)
    let m2c_re = re(&format!(
        r"^M2C_FIELD\(\s*({IDENT})\s*,\s*{WORD}\s*\*\s*,\s*\(?\s*({SNUM})\s*\)?\s*\)$"
    ));
    let ec: Text = cs(e);
    if let Some(m) = m2c_re.match_at(&ec, 0) {
        if m[1] == Some(ec.len()) {
            return Some(Access {
                base: st(group(&ec, &m, 1)),
                off: parse_signed_int(&st(group(&ec, &m, 2)))?,
            });
        }
    }
    // Form 2: *((s32 *) (((char *) base) + (off)))  or  *(s32 *)((s8 *)base + off)  or  *(s32 *)((s8 *)base - off)
    let cast_off_re = re(&format!(
        r"^\*\s*\(?\s*\(\s*{WORD}\s*\*\s*\)\s*\(+\s*\(\s*{BYTEPTR}\s*\)\s*\(?\s*({IDENT})\s*\)?\s*\)?\s*([+-])\s*\(?\s*({SNUM})\s*\)?\s*\)+\s*\)?$"
    ));
    if let Some(m) = cast_off_re.match_at(&ec, 0) {
        if m[1] == Some(ec.len()) {
            let base = st(group(&ec, &m, 1));
            let op = st(group(&ec, &m, 2));
            let mut off = parse_signed_int(&st(group(&ec, &m, 3)))?;
            if op == "-" {
                off = -off;
            }
            return Some(Access { base, off });
        }
    }
    // Form 3: *(s32 *)base  or  *((s32 *)base)
    let cast_zero_re = re(&format!(
        r"^\*\s*\(?\s*\(\s*{WORD}\s*\*\s*\)\s*\(?\s*({IDENT})\s*\)?\s*\)?$"
    ));
    if let Some(m) = cast_zero_re.match_at(&ec, 0) {
        if m[1] == Some(ec.len()) {
            return Some(Access {
                base: st(group(&ec, &m, 1)),
                off: 0,
            });
        }
    }
    None
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        s = s.trim();
        if !(s.starts_with('(') && s.ends_with(')')) {
            return s;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (i, ch) in s.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < s.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = &s[1..s.len() - 1];
        } else {
            return s;
        }
    }
}

fn strip_word_cast(expr: &str) -> &str {
    let e = expr.trim();
    let cast_re = re(&format!(r"^\(\s*{WORD}\s*\)\s*(.+)$"));
    let ec = cs(e);
    if let Some(m) = cast_re.match_at(&ec, 0) {
        if m[1] == Some(ec.len()) {
            let off = m[2].unwrap();
            let byte_off: usize = ec[..off].iter().map(|c| c.len_utf8()).sum();
            return e[byte_off..].trim();
        }
    }
    e
}

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    match it.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    it.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn parse_stmt(line: &str, start: usize, end: usize) -> Option<Stmt> {
    let indent_len = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let indent = line[..indent_len].to_string();
    let trimmed = line[indent_len..].trim();
    let body = trimmed.strip_suffix(';')?.trim();

    // Check pointer advance: `p += N`
    let add_assign_re = re(&format!(r"^({IDENT})\s*\+=\s*\(?\s*({SNUM})\s*\)?$"));
    let bc = cs(body);
    if let Some(m) = add_assign_re.match_at(&bc, 0) {
        if m[1] == Some(bc.len()) {
            let ptr = st(group(&bc, &m, 1));
            let delta = parse_signed_int(&st(group(&bc, &m, 2)))?;
            if delta > 0 && delta % 4 == 0 {
                return Some(Stmt {
                    start,
                    end,
                    indent,
                    kind: StmtKind::PtrAdvance {
                        ptr,
                        delta,
                        raw: line.to_string(),
                    },
                });
            }
        }
    }

    // Check pointer advance: `p = ((unsigned char *) p) + N`
    let add_cast_re = re(&format!(
        r"^({IDENT})\s*=\s*\(?\s*\(\s*{BYTEPTR}\s*\)\s*\(?\s*({IDENT})\s*\)?\s*\)?\s*\+\s*\(?\s*({SNUM})\s*\)?$"
    ));
    if let Some(m) = add_cast_re.match_at(&bc, 0) {
        if m[1] == Some(bc.len()) {
            let lhs = st(group(&bc, &m, 1));
            let rhs = st(group(&bc, &m, 2));
            let delta = parse_signed_int(&st(group(&bc, &m, 3)))?;
            if lhs == rhs && delta > 0 && delta % 4 == 0 {
                return Some(Stmt {
                    start,
                    end,
                    indent,
                    kind: StmtKind::PtrAdvance {
                        ptr: lhs,
                        delta,
                        raw: line.to_string(),
                    },
                });
            }
        }
    }

    // Split on top-level `=` (not `==`, `!=`, `<=`, `>=`, `+=`, etc.)
    let eq_pos = find_top_level_eq(body)?;
    let lhs = body[..eq_pos].trim();
    let rhs = strip_word_cast(body[eq_pos + 1..].trim());

    if let Some(dst) = parse_access(lhs) {
        if let Some(src) = parse_access(rhs) {
            return Some(Stmt {
                start,
                end,
                indent,
                kind: StmtKind::DirectCopy { dst, src },
            });
        }
        let rhs_u = strip_outer_parens(rhs);
        if is_ident(rhs_u) {
            return Some(Stmt {
                start,
                end,
                indent,
                kind: StmtKind::TempStore {
                    dst,
                    temp: rhs_u.to_string(),
                },
            });
        }
    } else if is_ident(lhs) {
        if let Some(src) = parse_access(rhs) {
            return Some(Stmt {
                start,
                end,
                indent,
                kind: StmtKind::TempLoad {
                    temp: lhs.to_string(),
                    src,
                },
            });
        }
    }
    None
}

fn find_top_level_eq(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^')
                    && next != b'='
                {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn format_ptr_expr(base: &str, off: i128, record: &str) -> String {
    if off == 0 {
        format!("*(({record} *) {base})")
    } else if off > 0 {
        format!("*(({record} *) (((s8 *) {base}) + 0x{off:X}))")
    } else {
        let abs = -off;
        format!("*(({record} *) (((s8 *) {base}) - 0x{abs:X}))")
    }
}

fn temp_used_outside(clean: &[char], opening: usize, end: usize, temp: &str, rstart: usize, rstop: usize) -> bool {
    let t = st(&escape(&cs(temp)));
    let decl = re(&format!(r"^\s*(?:register\s+)?(?:volatile\s+)?{WORD}\b[^=;()]*;\s*$"));
    for m in re(&format!(r"\b{t}\b")).find_all(slice(clean, opening, end)) {
        let at = opening + m[0].unwrap();
        if rstart <= at && at < rstop {
            continue;
        }
        let ls = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let le = clean[at..].iter().position(|&c| c == '\n').map_or(clean.len(), |p| at + p);
        if decl.match_at(slice(clean, ls, le), 0).is_none() {
            return true;
        }
    }
    false
}

fn remove_unused_temp_decl(text: &[char], opening: usize, temp: &str) -> Text {
    let t = st(&escape(&cs(temp)));
    let decl_re = re_m(&format!(r"^[ \t]*(?:register\s+)?(?:volatile\s+)?{WORD}\s+{t}\s*;[ \t]*\n"));
    let body_end = close(text, opening, '{', '}').unwrap_or(text.len());
    if let Some(m) = decl_re.search(&text[..body_end.min(text.len())], opening) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        let mut out = text[..s].to_vec();
        out.extend_from_slice(&text[e..]);
        return out;
    }
    text.to_vec()
}

fn simplify_redundant_u8_mask(text: &[char], opening: usize) -> Option<Text> {
    let body_end = close(text, opening, '{', '}').unwrap_or(text.len());
    let mask_re = re(&format!(r"\(\(\s*({IDENT})\s*&\s*0[xX][fF]{{4}}\s*\)\s*&\s*0[xX][fF]{{2}}\s*\)"));
    let slice_end = body_end.min(text.len());
    let m = mask_re.search(&text[..slice_end], opening)?;
    let var = st(group(text, &m, 1));
    let mut out = text[..m[0].unwrap()].to_vec();
    out.extend(cs(&format!("({var} & 0xFF)")));
    out.extend_from_slice(&text[m[1].unwrap()..]);
    Some(out)
}

struct CopyMatch {
    start: usize,
    end: usize,
    indent: String,
    n: usize,
    dst: String,
    dbase: i128,
    src: String,
    sbase: i128,
    advances: Vec<String>,
    temps: Vec<String>,
}

fn find_interleaved_copies(clean: &[char], source: &[char], opening: usize, end: usize) -> Vec<CopyMatch> {
    // Parse lines inside the function body
    let mut lines: Vec<(usize, usize, String)> = vec![];
    let mut pos = opening + 1;
    let body_end = end.min(clean.len());
    while pos < body_end {
        let nl = clean[pos..body_end].iter().position(|&c| c == '\n').map_or(body_end, |p| pos + p + 1);
        let raw: String = source[pos..nl].iter().collect();
        lines.push((pos, nl, raw));
        pos = nl;
    }

    let parsed: Vec<Option<Stmt>> = lines.iter().map(|(s, e, raw)| parse_stmt(raw, *s, *e)).collect();
    let mut out = vec![];
    let mut i = 0;

    while i < parsed.len() {
        let Some(first) = &parsed[i] else {
            i += 1;
            continue;
        };
        if matches!(first.kind, StmtKind::PtrAdvance { .. }) {
            i += 1;
            continue;
        }
        let indent = &first.indent;
        // Collect a maximal contiguous block of parseable statements at the same indentation
        let mut j = i;
        while j < parsed.len() {
            match &parsed[j] {
                Some(st) if st.indent == *indent => j += 1,
                _ => break,
            }
        }
        let block = &parsed[i..j];

        // Try to match an interleaved word-block copy starting at offset 0 of `block`
        let mut dst_base: Option<String> = None;
        let mut src_base: Option<String> = None;
        let mut dst_shift: i128 = 0;
        let mut src_shift: i128 = 0;
        let mut pending: Vec<(String, i128)> = vec![]; // (temp, effective_src_off)
        let mut pairs: Vec<(i128, i128)> = vec![]; // (effective_dst_off, effective_src_off)
        let mut advances: Vec<(usize, String)> = vec![];
        let mut temps: Vec<String> = vec![];
        let mut last_copy_idx = None;

        for (k, opt_st) in block.iter().enumerate() {
            let st = opt_st.as_ref().unwrap();
            match &st.kind {
                StmtKind::DirectCopy { dst, src } => {
                    if let Some(db) = &dst_base {
                        if *db != dst.base {
                            break;
                        }
                    } else {
                        dst_base = Some(dst.base.clone());
                    }
                    if let Some(sb) = &src_base {
                        if *sb != src.base {
                            break;
                        }
                    } else {
                        src_base = Some(src.base.clone());
                    }
                    pairs.push((dst.off + dst_shift, src.off + src_shift));
                    last_copy_idx = Some(k);
                }
                StmtKind::TempLoad { temp, src } => {
                    if let Some(sb) = &src_base {
                        if *sb != src.base {
                            break;
                        }
                    } else {
                        src_base = Some(src.base.clone());
                    }
                    pending.push((temp.clone(), src.off + src_shift));
                    temps.push(temp.clone());
                }
                StmtKind::TempStore { dst, temp } => {
                    let Some(pidx) = pending.iter().position(|(t, _)| t == temp) else {
                        break;
                    };
                    let (_, eff_s) = pending.remove(pidx);
                    if let Some(db) = &dst_base {
                        if *db != dst.base {
                            break;
                        }
                    } else {
                        dst_base = Some(dst.base.clone());
                    }
                    pairs.push((dst.off + dst_shift, eff_s));
                    last_copy_idx = Some(k);
                }
                StmtKind::PtrAdvance { ptr, delta, raw } => {
                    let matches_src = src_base.as_deref() == Some(ptr.as_str());
                    let matches_dst = dst_base.as_deref() == Some(ptr.as_str());
                    if matches_src {
                        src_shift += *delta;
                        advances.push((k, raw.clone()));
                    } else if matches_dst {
                        dst_shift += *delta;
                        advances.push((k, raw.clone()));
                    } else {
                        break;
                    }
                }
            }
        }

        if let (Some(k_end), Some(dst), Some(src)) = (last_copy_idx, dst_base, src_base) {
            // Only what the replaced statements held: a step after the last copy stays where it is.
            let advances: Vec<String> = advances.into_iter().filter(|(k, _)| *k < k_end).map(|(_, raw)| raw).collect();
            if dst != src
                && pending.is_empty()
                && pairs.len() >= 2
                && pairs.len() <= 8
                && (!advances.is_empty() || pairs[0].0 < 0 || pairs[0].1 < 0)
            {
                let d0 = pairs[0].0;
                let s0 = pairs[0].1;
                let contiguous = pairs
                    .iter()
                    .enumerate()
                    .all(|(idx, &(doff, soff))| doff == d0 + 4 * idx as i128 && soff == s0 + 4 * idx as i128);
                let rstart = block[0].as_ref().unwrap().start;
                let rend = block[k_end].as_ref().unwrap().end;
                let temps_ok = temps
                    .iter()
                    .all(|t| !temp_used_outside(clean, opening, end, t, rstart, rend));
                if contiguous && temps_ok {
                    out.push(CopyMatch {
                        start: rstart,
                        end: rend,
                        indent: indent.clone(),
                        n: pairs.len(),
                        dst,
                        dbase: d0,
                        src,
                        sbase: s0,
                        advances,
                        temps,
                    });
                    i += k_end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| p + sp.0) else {
        return vec![];
    };
    let Some(end) = close(&clean, opening, '{', '}') else {
        return vec![];
    };
    let matches = find_interleaved_copies(&clean, source, opening, end);
    if matches.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Text, Text)> = vec![];
    let fn_line_start = source[..sp.0.min(source.len())]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |p| p + 1);

    for cm in matches.iter().take(LIMIT) {
        let record = format!("__repair_words{}", cm.n);
        let typedef = format!("typedef struct {{ s32 w[{}]; }} {record};\n", cm.n);
        let dst_expr = format_ptr_expr(&cm.dst, cm.dbase, &record);
        let src_expr = format_ptr_expr(&cm.src, cm.sbase, &record);

        let mut replacement = format!("{}{dst_expr} = {src_expr};\n", cm.indent);
        for adv in &cm.advances {
            replacement.push_str(adv);
        }

        let mut text = source[..cm.start].to_vec();
        text.extend(cs(&replacement));
        text.extend_from_slice(slice_from(source, cm.end));

        for t in &cm.temps {
            text = remove_unused_temp_decl(&text, opening, t);
        }

        let td = cs(&typedef);
        let has_td = text.windows(td.len()).any(|w| w == &td[..]);
        let full = if has_td {
            text
        } else {
            let mut f = text[..fn_line_start].to_vec();
            f.extend_from_slice(&td);
            f.extend_from_slice(&text[fn_line_start..]);
            f
        };

        if full != source && !out.iter().any(|(_, t)| *t == full) {
            out.push((cs(FAMILY), full.clone()));
        }
        // Combined child: if the function also has a redundant `((x & 0xFFFF) & 0xFF)` mask (as saved
        // bests from earlier permuter passes often retain), simplify it alongside the struct copy so
        // IDO 5.3 doesn't shift all temp registers by one.
        if let Some(new_sp) = find(&full, name) {
            if let Some(op) = full[new_sp.0..new_sp.1.min(full.len())]
                .iter()
                .position(|&c| c == '{')
                .map(|p| new_sp.0 + p)
            {
                if let Some(simplified) = simplify_redundant_u8_mask(&full, op) {
                    if simplified != full && !out.iter().any(|(_, t)| *t == simplified) {
                        out.push((cs(FAMILY), simplified));
                    }
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "interleaved_stride_word_block_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M2C_DRAFT: &str = "\
void func_8028DE50(u8 *arg0, u8 arg1, void *arg2) {
    s32 temp_t9;
    s32 var_v0;
    u8 *var_a1;
    u8 *var_v1;

    M2C_FIELD(arg0, u8 *, 0x1B5) = arg1;
    var_v0 = 0;
    if ((arg1 & 0xFF) > 0) {
        var_v1 = arg0 + 0x138;
        var_a1 = arg2;
        do {
            var_v0 += 1;
            var_v1 += 0xC;
            M2C_FIELD(var_v1, s32 *, -0xC) = (s32) M2C_FIELD(var_a1, s32 *, 0);
            temp_t9 = M2C_FIELD(var_a1, s32 *, 4);
            var_a1 += 0xC;
            M2C_FIELD(var_v1, s32 *, -8) = temp_t9;
            M2C_FIELD(var_v1, s32 *, -4) = (s32) M2C_FIELD(var_a1, s32 *, -4);
        } while (var_v0 < (s32) M2C_FIELD(arg0, u8 *, 0x1B5));
    }
}
";

    const SAVED_BEST: &str = "\
void func_8028DE50(void *arg0, u8 arg1, void *arg2)
{
  s32 temp_t9;
  s32 var_v0;
  void *var_a1;
  void *var_v1;
  *((u8 *) (((char *) arg0) + 0x1B5)) = arg1;
  var_v0 = 0;
  if (((arg1 & 0xFFFF) & 0xFF) > 0)
  {
    var_v1 = ((unsigned char *) arg0) + 0x138;
    var_a1 = arg2;
    do
    {
      var_v0 += 1;
      var_v1 = ((unsigned char *) var_v1) + 0xC;
      *((s32 *) (((char *) var_v1) + (-0xC))) = (s32) (*((s32 *) (((char *) var_a1) + 0)));
      temp_t9 = *((s32 *) (((char *) var_a1) + 4));
      var_a1 = ((unsigned char *) var_a1) + 0xC;
      *((s32 *) (((char *) var_v1) + (-8))) = temp_t9;
      *((s32 *) (((char *) var_v1) + (-4))) = (s32) (*((s32 *) (((char *) var_a1) + (-4))));
    }
    while (var_v0 < ((s32) (*((u8 *) (((char *) arg0) + 0x1B5)))));
  }
}
";

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn collapses_m2c_draft_interleaved_3word_copy() {
        let out = run(M2C_DRAFT, "func_8028DE50");
        assert_eq!(out.len(), 1, "{out:?}");
        let s = &out[0];
        assert!(s.contains("typedef struct { s32 w[3]; } __repair_words3;\n"), "{s}");
        assert!(
            s.contains("            *((__repair_words3 *) (((s8 *) var_v1) - 0xC)) = *((__repair_words3 *) var_a1);\n            var_a1 += 0xC;\n"),
            "{s}"
        );
        assert!(!s.contains("temp_t9"), "{s}");
    }

    #[test]
    fn collapses_saved_best_and_simplifies_redundant_mask() {
        let out = run(SAVED_BEST, "func_8028DE50");
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("*((__repair_words3 *) (((s8 *) var_v1) - 0xC)) = *((__repair_words3 *) var_a1);"));
        assert!(out[0].contains("var_a1 = ((unsigned char *) var_a1) + 0xC;"));
        assert!(!out[0].contains("temp_t9"));
        assert!(out[1].contains("if ((arg1 & 0xFF) > 0)"), "{}", out[1]);
    }

    #[test]
    fn a_step_after_the_last_copy_is_not_written_twice() {
        let src = "void f(s32 *d, s32 *s) {\n    M2C_FIELD(d, s32 *, -8) = (s32) M2C_FIELD(s, s32 *, 0);\n    M2C_FIELD(d, s32 *, -4) = (s32) M2C_FIELD(s, s32 *, 4);\n    s += 8;\n    d += 8;\n    g(d, s);\n}\n";
        let out = run(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!((out[0].matches("s += 8;").count(), out[0].matches("d += 8;").count()), (1, 1), "{}", out[0]);
    }

    #[test]
    fn skips_non_contiguous_or_escaped_temp() {
        let bad = M2C_DRAFT.replace("M2C_FIELD(var_v1, s32 *, -4)", "M2C_FIELD(var_v1, s32 *, 0)");
        assert!(run(&bad, "func_8028DE50").is_empty());

        let escaped = M2C_DRAFT.replace(
            "} while (var_v0 < (s32) M2C_FIELD(arg0, u8 *, 0x1B5));",
            "} while (var_v0 < temp_t9);",
        );
        assert!(run(&escaped, "func_8028DE50").is_empty());
    }
}
