//! Every m2c join run copied into each of its predecessors, down to the shared `return` label.
//!
//! m2c writes the code that several arms share once, behind labels (`block_24: t = p->w; v4 = v2 + t; block_25:
//! v2 = v4 << 24; block_26: return v2 >> 24;`), because the compiled function jumps there. Under GCC 2.7.2 (an SN64
//! 2.7.2 build, `-O1`) the original had each arm write its own `<< 24` and jump to the shared `>> 24`: the final
//! `jump_optimize` cross-jumps each arm's last insn with the identical insn before the return label, and a jump
//! redirected there goes to a label *made during that pass*, whose jumps are never compared with each other
//! (`jump_chain` only covers labels older than the pass). With m2c's joins the label already exists, so two arms
//! whose tails agree (two float arms ending `trunc; mfc1; sll`) are cross-jumped into one another and the function
//! loses their copy. Writing the runs out per predecessor keeps them apart.
//!
//! The copy alone was no better on the function that showed it (a glyph-width lookup, 113 instructions, score 10
//! before and after): the second float arm also had to keep its `trunc` result in an arm-private temporary instead of
//! a name shared with other arms (a shared one is global, conflicts with the `trunc` scratch's `$v0` and lands in
//! `$v1`). So the family offers the copy, then the copy with each of `arm_private_rename`'s renames on top (10 -> 0).
//!
//! Children: the copy, then the copy with each arm-private rename (`join_tail_arm_split_repairs::rename_variants`).
use super::join_tail_arm_split_repairs::rename_variants;
use super::{cs, RustRepairMeta};

pub const FAMILY: &str = "join_run_predecessor_copy";
pub const LIMIT: usize = 6;
/// Statements in one label's run; a longer run is not a join m2c made for a short shared tail.
const RUN_MAX: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "join_run_predecessor_copy",
    families: &["join_run_predecessor_copy"],
    needs: &["source", "name"],
    order: 420,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const KEYWORDS: &[&str] = &["if", "else", "for", "while", "do", "switch", "return", "goto", "break", "continue", "case", "default"];

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The text with comments, strings and character literals blanked (same length), so scanning never reads into them.
fn blank(src: &[char]) -> Vec<char> {
    let mut out = src.to_vec();
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        if c == '/' && src.get(i + 1) == Some(&'*') {
            let mut j = i + 2;
            while j + 1 < src.len() && !(src[j] == '*' && src[j + 1] == '/') {
                j += 1;
            }
            let stop = (j + 2).min(src.len());
            for k in i..stop {
                if out[k] != '\n' {
                    out[k] = ' ';
                }
            }
            i = stop;
        } else if c == '/' && src.get(i + 1) == Some(&'/') {
            while i < src.len() && src[i] != '\n' {
                out[i] = ' ';
                i += 1;
            }
        } else if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < src.len() && src[j] != c {
                if src[j] == '\\' {
                    j += 1;
                }
                j += 1;
            }
            for k in i + 1..j.min(src.len()) {
                out[k] = ' ';
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn skip_ws(t: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The identifier starting at `i`, if any.
fn word_at(t: &[char], i: usize, hi: usize) -> Option<(String, usize)> {
    if i >= hi || !(t[i].is_ascii_alphabetic() || t[i] == '_') || (i > 0 && ident_char(t[i - 1])) {
        return None;
    }
    let mut j = i;
    while j < hi && ident_char(t[j]) {
        j += 1;
    }
    Some((t[i..j].iter().collect(), j))
}

/// `name:` (not `::`, not a keyword) at `i`: the label and the position after its colon.
fn label_at(t: &[char], i: usize, hi: usize) -> Option<(String, usize)> {
    let (w, j) = word_at(t, i, hi)?;
    if KEYWORDS.contains(&w.as_str()) {
        return None;
    }
    let k = skip_ws(t, j, hi);
    if k < hi && t[k] == ':' && t.get(k + 1) != Some(&':') {
        return Some((w, k + 1));
    }
    None
}

/// The matching close of the bracket opening at `i`.
fn close(t: &[char], i: usize, hi: usize) -> Option<usize> {
    let (open, shut) = (t[i], if t[i] == '(' { ')' } else { '}' });
    let mut depth = 0i32;
    for (k, &c) in t.iter().enumerate().take(hi).skip(i) {
        if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The matching open of the `}` at `i`.
fn open_of(t: &[char], i: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = i + 1;
    while k > lo {
        k -= 1;
        match t[k] {
            '}' => depth += 1,
            '{' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// The function's body as `(open brace, close brace)`.
fn body(clean: &[char], name: &[char]) -> Option<(usize, usize)> {
    let n = name.len();
    if n == 0 {
        return None;
    }
    let mut i = 0;
    while i + n <= clean.len() {
        if clean[i..i + n] == *name && (i == 0 || !ident_char(clean[i - 1])) && clean.get(i + n).is_some_and(|c| !ident_char(*c)) {
            let p = skip_ws(clean, i + n, clean.len());
            if p < clean.len() && clean[p] == '(' {
                if let Some(q) = close(clean, p, clean.len()) {
                    let b = skip_ws(clean, q + 1, clean.len());
                    if b < clean.len() && clean[b] == '{' {
                        return close(clean, b, clean.len()).map(|e| (b, e));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// The text before an `{` back to the previous statement boundary: the block's header.
fn header(clean: &[char], open: usize, lo: usize) -> String {
    let mut k = open;
    while k > lo && !matches!(clean[k - 1], ';' | '{' | '}' | ':') {
        k -= 1;
    }
    clean[k..open].iter().collect::<String>().trim().to_string()
}

/// After a closing `}` at `i`: skip any `else` arms that follow, so the position is where the `if` chain ends.
fn past_else(clean: &[char], mut i: usize, hi: usize) -> Option<usize> {
    loop {
        let k = skip_ws(clean, i, hi);
        match word_at(clean, k, hi) {
            Some((w, j)) if w == "else" => {
                let mut m = skip_ws(clean, j, hi);
                if let Some((w2, j2)) = word_at(clean, m, hi) {
                    if w2 != "if" {
                        return None;
                    }
                    let p = skip_ws(clean, j2, hi);
                    if p >= hi || clean[p] != '(' {
                        return None;
                    }
                    m = skip_ws(clean, close(clean, p, hi)? + 1, hi);
                }
                if m >= hi || clean[m] != '{' {
                    return None;
                }
                i = close(clean, m, hi)? + 1;
            }
            _ => return Some(k),
        }
    }
}

/// One simple statement at `i` (an expression or declaration ending in `;`, no braces, no control): its end.
fn simple(clean: &[char], i: usize, hi: usize) -> Option<usize> {
    if let Some((w, _)) = word_at(clean, i, hi) {
        if KEYWORDS.contains(&w.as_str()) {
            return None;
        }
    }
    let mut depth = 0i32;
    for (k, &c) in clean.iter().enumerate().take(hi).skip(i) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' => return None,
            ';' if depth == 0 => return if k > i { Some(k + 1) } else { None },
            _ => {}
        }
    }
    None
}

/// The statements a jump to `start` (just past a label's colon) runs before reaching `ret:`, read through other
/// labels and out of `if`/`else` arms; `None` when the way there leaves a loop or switch, or meets control flow.
fn run(clean: &[char], src: &[char], start: usize, lo: usize, hi: usize, ret: &str) -> Option<Vec<String>> {
    let mut out = vec![];
    let mut i = start;
    loop {
        i = skip_ws(clean, i, hi);
        if i >= hi {
            return None;
        }
        if let Some((l, after)) = label_at(clean, i, hi) {
            if l == ret {
                return if out.is_empty() { None } else { Some(out) };
            }
            i = after;
            continue;
        }
        if clean[i] == '}' {
            let open = open_of(clean, i, lo)?;
            let h = header(clean, open, lo);
            if !(h.is_empty() || h == "else" || h.starts_with("if") || h.starts_with("else if")) {
                return None;
            }
            i = past_else(clean, i + 1, hi)?;
            continue;
        }
        let e = simple(clean, i, hi)?;
        out.push(src[i..e].iter().collect::<String>());
        if out.len() > RUN_MAX {
            return None;
        }
        i = e;
    }
}

/// The indentation of the line holding `i`.
fn indent(src: &[char], i: usize) -> String {
    let mut k = i;
    while k > 0 && src[k - 1] != '\n' {
        k -= 1;
    }
    src[k..].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

/// The `return` label: the last label of the body, followed by nothing but `return ...;`.
fn return_label(clean: &[char], lo: usize, hi: usize) -> Option<String> {
    let mut k = hi;
    while k > lo && clean[k - 1].is_whitespace() {
        k -= 1;
    }
    if k == lo || clean[k - 1] != ';' {
        return None;
    }
    let mut s = k - 1;
    while s > lo && !matches!(clean[s - 1], ';' | '{' | '}' | ':') {
        s -= 1;
    }
    let stmt: String = clean[s..k].iter().collect();
    if !stmt.trim_start().starts_with("return") || s == lo || clean[s - 1] != ':' {
        return None;
    }
    let mut e = s - 1;
    while e > lo && clean[e - 1].is_whitespace() {
        e -= 1;
    }
    let mut b = e;
    while b > lo && ident_char(clean[b - 1]) {
        b -= 1;
    }
    let (l, _) = label_at(clean, b, hi)?;
    Some(l)
}

/// Every `goto L;` in `[lo, hi)`: (start, end, label).
fn gotos(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, String)> {
    let mut out = vec![];
    let mut i = lo;
    while i < hi {
        if let Some((w, j)) = word_at(clean, i, hi) {
            if w == "goto" {
                let k = skip_ws(clean, j, hi);
                if let Some((l, m)) = word_at(clean, k, hi) {
                    let e = skip_ws(clean, m, hi);
                    if e < hi && clean[e] == ';' {
                        out.push((i, e + 1, l));
                        i = e + 1;
                        continue;
                    }
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

/// Step 1: each `goto L;` (L not the return label) becomes L's run and `goto R;`; labels left unreferenced go.
fn copy_runs(src: &[char], name: &[char]) -> Option<(Vec<char>, String)> {
    let clean = blank(src);
    let (lo, hi) = body(&clean, name)?;
    let ret = return_label(&clean, lo + 1, hi)?;
    let jumps = gotos(&clean, lo, hi);
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut labels: Vec<String> = vec![];
    for (s, e, l) in &jumps {
        if *l == ret {
            continue;
        }
        // The label's own position: the first `l:` in the body.
        let mut at = None;
        let mut i = lo + 1;
        while i < hi {
            if let Some((w, after)) = label_at(&clean, i, hi) {
                if w == *l {
                    at = Some((i, after));
                    break;
                }
            }
            i += 1;
        }
        let (_, after) = at?;
        let stmts = run(&clean, src, after, lo + 1, hi, &ret)?;
        let pad = indent(src, *s);
        let mut text = String::new();
        for (n, st) in stmts.iter().enumerate() {
            if n > 0 {
                text.push('\n');
                text.push_str(&pad);
            }
            text.push_str(st.trim());
        }
        text.push('\n');
        text.push_str(&pad);
        text.push_str(&format!("goto {ret};"));
        let mut p = *s;
        while p > lo && clean[p - 1].is_whitespace() {
            p -= 1;
        }
        if !matches!(clean[p - 1], ';' | '{' | '}' | ':') {
            text = format!("{{ {text} }}");
        }
        edits.push((*s, *e, text));
        if !labels.contains(l) {
            labels.push(l.clone());
        }
    }
    if edits.is_empty() {
        return None;
    }
    // Every goto to these labels was replaced, so the labels themselves go.
    for l in &labels {
        let mut i = lo + 1;
        while i < hi {
            if let Some((w, after)) = label_at(&clean, i, hi) {
                if w == *l {
                    let mut e = after;
                    while e < hi && (clean[e] == ' ' || clean[e] == '\t') {
                        e += 1;
                    }
                    if e < hi && clean[e] == '\n' {
                        e += 1;
                        // Drop the label's whole line when nothing else is on it.
                        let mut b = i;
                        while b > 0 && (src[b - 1] == ' ' || src[b - 1] == '\t') {
                            b -= 1;
                        }
                        if b == 0 || src[b - 1] == '\n' {
                            edits.push((b, e, String::new()));
                            break;
                        }
                    }
                    edits.push((i, after, String::new()));
                    break;
                }
            }
            i += 1;
        }
    }
    edits.sort_by_key(|(s, _, _)| *s);
    for w in edits.windows(2) {
        if w[0].1 > w[1].0 {
            return None;
        }
    }
    let mut out: Vec<char> = vec![];
    let mut last = 0;
    for (s, e, t) in &edits {
        out.extend_from_slice(&src[last..*s]);
        out.extend(t.chars());
        last = *e;
    }
    out.extend_from_slice(&src[last..]);
    Some((out, ret))
}

/// Step 2: the statements left between the last `if`/`else` chain and the return label go into each arm that falls
/// out of it (an arm ending in a jump never reaches them). The chain needs a final `else`, or its fall-through path
/// would lose them.
fn push_into_arms(src: &[char], name: &[char], ret: &str) -> Option<Vec<char>> {
    let clean = blank(src);
    let (lo, hi) = body(&clean, name)?;
    let mut r = None;
    let mut i = lo + 1;
    while i < hi {
        if let Some((w, _)) = label_at(&clean, i, hi) {
            if w == ret {
                r = Some(i);
            }
        }
        i += 1;
    }
    let r = r?;
    // Walk back over simple statements to the chain's last `}`.
    let mut stmts: Vec<(usize, usize)> = vec![];
    let mut k = r;
    loop {
        while k > lo && clean[k - 1].is_whitespace() {
            k -= 1;
        }
        if k <= lo + 1 {
            return None;
        }
        if clean[k - 1] == '}' {
            break;
        }
        if clean[k - 1] != ';' {
            return None;
        }
        let mut s = k - 1;
        while s > lo && !matches!(clean[s - 1], ';' | '{' | '}' | ':') {
            s -= 1;
        }
        let s = skip_ws(&clean, s, k);
        simple(&clean, s, k)?;
        stmts.push((s, k));
        k = s;
    }
    if stmts.is_empty() {
        return None;
    }
    stmts.reverse();
    let tail_lo = stmts[0].0;
    let tail_hi = stmts[stmts.len() - 1].1;
    // The chain's arms, last first.
    let mut arms: Vec<(usize, usize)> = vec![];
    let mut close_at = k - 1;
    loop {
        let open = open_of(&clean, close_at, lo + 1)?;
        arms.push((open, close_at));
        let h = header(&clean, open, lo + 1);
        if h == "else" || h.starts_with("else if") {
            // The previous arm's `}` sits right before `else`.
            let mut e = open;
            while e > lo && clean[e - 1] != '}' {
                e -= 1;
            }
            close_at = e - 1;
            continue;
        }
        if h.starts_with("if") && arms.len() > 1 {
            let first_header = header(&clean, arms[0].0, lo + 1);
            if first_header != "else" {
                return None;
            }
            break;
        }
        return None;
    }
    let tail: Vec<String> = stmts.iter().map(|(s, e)| src[*s..*e].iter().collect::<String>()).collect();
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut any = false;
    for (open, shut) in &arms {
        // The arm's last statement: an arm ending in a jump or in nested braces is left alone.
        let mut e = *shut;
        while e > *open + 1 && clean[e - 1].is_whitespace() {
            e -= 1;
        }
        if clean[e - 1] != ';' {
            if e - 1 == *open {
                // An empty arm still falls out.
            } else {
                return None;
            }
        }
        let mut s = e - 1;
        while s > *open + 1 && !matches!(clean[s - 1], ';' | '{' | '}' | ':') {
            s -= 1;
        }
        let last: String = clean[s..e].iter().collect::<String>().trim().to_string();
        if ["goto", "return", "break", "continue"].iter().any(|w| last.starts_with(w)) {
            continue;
        }
        let pad = indent(src, skip_ws(&clean, s, e));
        let mut text = String::new();
        for st in &tail {
            text.push('\n');
            text.push_str(&pad);
            text.push_str(st.trim());
        }
        edits.push((e, e, text));
        any = true;
    }
    if !any {
        return None;
    }
    // Remove the tail statements (and their now-empty lines).
    let mut b = tail_lo;
    while b > 0 && (src[b - 1] == ' ' || src[b - 1] == '\t') {
        b -= 1;
    }
    let mut e = tail_hi;
    while e < src.len() && (src[e] == ' ' || src[e] == '\t') {
        e += 1;
    }
    if e < src.len() && src[e] == '\n' && (b == 0 || src[b - 1] == '\n') {
        e += 1;
    }
    edits.push((b, e, String::new()));
    edits.sort_by_key(|(s, _, _)| *s);
    let mut out: Vec<char> = vec![];
    let mut last = 0;
    for (s, e, t) in &edits {
        if *s < last {
            return None;
        }
        out.extend_from_slice(&src[last..*s]);
        out.extend(t.chars());
        last = *e;
    }
    out.extend_from_slice(&src[last..]);
    Some(out)
}

/// The copy, then the copy with each of `arm_private_rename`'s renames on top.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((copied, ret)) = copy_runs(source, name) else { return vec![] };
    let full = push_into_arms(&copied, name, &ret).unwrap_or(copied);
    if full.as_slice() == source {
        return vec![];
    }
    let mut out = vec![(cs(FAMILY), full.clone())];
    if let Ok(renamed) = rename_variants(&full, name) {
        for (_, text) in renamed {
            if out.len() >= LIMIT {
                break;
            }
            if !out.iter().any(|(_, t)| *t == text) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_run_predecessor_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 width(s32 font, u8 *p, u8 *tbl)
{
  s32 a;
  s32 b;
  s32 t;
  if (font == 0)
  {
    if (p[1] == 0xFF)
    {
      do
      {
        a = ((s32) ((f64) p[2] / 1.5)) << 0x18;
      }
      while (0);
    }
    else
    {
      t = ((s32) ((f64) (tbl[p[1]] + p[2]) / 2.5));
      a = t << 0x18;
    }
    goto block_26;
  }
  t = font;
  if (t == 1)
  {
    if (p[1] == 0xFF)
    {
      b = p[2] + 8;
      goto block_25;
    }
    else
    {
      a = tbl[p[1]];
      goto block_24;
    }
  }
  if (p[1] == 0xFF)
  {
    b = p[2] + 4;
  }
  else
  {
    a = tbl[p[3]];
    block_24:
    t = p[2];
    b = a + t;
  }
  block_25:
  a = b << 0x18;
  block_26:
  return a >> 0x18;
}
";

    fn text(v: &[char]) -> String {
        v.iter().collect()
    }

    #[test]
    fn copies_every_join_run_into_its_predecessors() {
        let out = variants(&cs(SRC), &cs("width"));
        assert!(!out.is_empty());
        let t = text(&out[0].1);
        assert!(!t.contains("block_24") && !t.contains("block_25"), "{t}");
        // The `+ 8` arm runs block_25's shift itself and jumps to the return label.
        assert!(t.contains("b = p[2] + 8;\n      a = b << 0x18;\n      goto block_26;"), "{t}");
        // The table arm runs block_24's and block_25's statements.
        assert!(t.contains("a = tbl[p[1]];\n      t = p[2];\n      b = a + t;\n      a = b << 0x18;\n      goto block_26;"), "{t}");
        // The final if/else: each arm gets the shared shift, which no longer sits before the return label.
        assert!(t.contains("b = p[2] + 4;\n    a = b << 0x18;\n  }"), "{t}");
        assert!(t.contains("b = a + t;\n    a = b << 0x18;\n  }\n  block_26:"), "{t}");
        assert_eq!(t.matches("a = b << 0x18;").count(), 4, "{t}");
    }

    #[test]
    fn offers_the_copy_with_an_arm_private_float_result() {
        let out = variants(&cs(SRC), &cs("width"));
        // The float arm's shared `t` becomes its own name in one child.
        assert!(out.iter().skip(1).any(|(_, v)| {
            let t = text(v);
            t.contains("block_26") && !t.contains("block_25") && !t.contains("\n      t = ((s32) ((f64) (tbl")
        }), "{:?}", out.iter().map(|(_, v)| text(v)).collect::<Vec<_>>());
    }

    #[test]
    fn leaves_functions_without_joins_alone() {
        let src = cs("s32 f(s32 a)\n{\n  if (a) {\n    return 1;\n  }\n  return 0;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }

    #[test]
    fn refuses_a_run_that_leaves_a_loop() {
        let src = cs("s32 f(s32 a)\n{\n  s32 v;\n  if (a) goto L;\n  while (a) {\n    a--;\n    L:\n    v = a;\n  }\n  v = 2;\n  R:\n  return v;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
