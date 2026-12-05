//! Rust-only repair: four shapes that a 3990-instruction N64 track-validation function (KMC GCC 2.7.2
//! `-G0 -mips3 -mgp32 -mfp32 -O1`, a walk that copies the track's points into local arrays) needed, each a step no
//! library child reached (scores are that function's, from a clean `-O1` rewrite).
//!
//! - `freed_local_call_stage`: `a = b; f(.., a, .., E, ..);`, where the call passes `a` and an array read `E` and `b` is
//!   not read again before it is next assigned, written `a = b; b = E; f(.., a, .., b, ..);` (every site in one child,
//!   then each site). `b`'s extra set and use count in flow.c's reference counts (combine later folds them into the
//!   argument's `lbu`), so global.c ranks `b` above the locals it lost to and hands it the callee-saved register the
//!   target gives it; the call's other argument is also evaluated after the read, as in the target (6415 -> 3155).
//! - `member_array_split`: a local record's last member array `E m[N];` (`TrackCopy local;`) declared as a local array
//!   of its own right after the record, every `local.m` written `m` (the stack offset stays the same). A read of
//!   `m[i].f` is then an `ARRAY_REF` of a declaration: expand_expr forces the array's address (`$sp + 0x890`) into a
//!   pseudo of its own, loop.c hoists one copy for every read in the loop and `lb $a0, 2($v0)` reads off it, where a
//!   member array's address folds the member offset into the index (`addiu $v0, $v0, 0x880; lb $a0, 2($v0)`)
//!   (455 -> 160 with the stores in pointer form).
//! - `field_store_pointer_form`: stores `A[i].f = v;` to a record array written `(A + i)->f = v;` (one child per array,
//!   then per index). For a member array the pointer sum keeps the member offset in the store's displacement
//!   (`addu $a0, $a0, $s7; sb $v0, 0x880($a0)`) and for a global table the table's address stays a register that
//!   loop.c hoists, where `A[i].f` folds `A + offsetof(f)` into one relocation per field (635 -> 485, 455 -> 380).
//! - `narrow_sum_split`: `v = X + Y;` for an 8- or 16-bit local `v` written `v = X; v += Y;`: the narrow `X` is then
//!   extended straight into `v`'s register (`sra $a3, $v0, 24; ...; addu $a3, $a3, $v0`) and the allocator stops
//!   preferring the temporary's register for `v` (3155 -> 1965).
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "track_copy_repairs",
    families: &["freed_local_call_stage", "member_array_split", "field_store_pointer_form", "narrow_sum_split"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 12;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The index of the bracket closing the one at `open` (`(`, `{` or `[`), before `hi`.
fn close_of(clean: &[char], open: usize, hi: usize) -> Option<usize> {
    let (a, b) = match clean.get(open) {
        Some('(') => ('(', ')'),
        Some('{') => ('{', '}'),
        Some('[') => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().take(hi).skip(open) {
        if ch == a {
            depth += 1;
        } else if ch == b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip_ws(clean: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word_at(clean: &[char], i: usize, w: &str) -> bool {
    let wc: Vec<char> = w.chars().collect();
    i + wc.len() <= clean.len()
        && clean[i..i + wc.len()] == wc[..]
        && (i == 0 || !is_ident(clean[i - 1]))
        && clean.get(i + wc.len()).map_or(true, |&c| !is_ident(c))
}

/// The function body `(after its '{', its closing '}')`.
fn body(source: &[char], clean: &[char], name: &[char]) -> Option<(usize, usize)> {
    let (fstart, fend) = find(source, name)?;
    let m = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*\{{", s(name))).search(&clean[..fend.min(clean.len())], fstart)?;
    let open = m[1]? - 1;
    let close = close_of(clean, open, clean.len())?;
    Some((open + 1, close))
}

/// Whole-word positions of `name` in `clean[lo..hi]`, not member names (`.x`, `->x`).
fn mentions(clean: &[char], name: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let n = name.len();
    let mut out = vec![];
    let mut i = lo;
    while i + n <= hi {
        if clean[i..i + n] == name[..]
            && (i == 0 || (!is_ident(clean[i - 1]) && clean[i - 1] != '.' && !(clean[i - 1] == '>' && i >= 2 && clean[i - 2] == '-')))
            && clean.get(i + n).map_or(true, |&c| !is_ident(c))
        {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// The innermost `{ ... }` around `at` inside `lo..hi`: `(open, close)`.
fn enclosing_block(clean: &[char], at: usize, lo: usize, hi: usize) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let mut k = at;
    while k > lo {
        k -= 1;
        match clean[k] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some((k, close_of(clean, k, hi)?));
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// Whether `name` at `p` is written by a plain assignment (`name =`, not `==`).
fn assigned_at(clean: &[char], p: usize, len: usize, hi: usize) -> bool {
    let k = skip_ws(clean, p + len, hi);
    clean.get(k) == Some(&'=') && clean.get(k + 1) != Some(&'=')
}

/// The statement start before `at`: one past the previous `;`, `{` or `}`.
fn statement_start(clean: &[char], at: usize, lo: usize) -> usize {
    let mut k = at;
    while k > lo && !matches!(clean[k - 1], ';' | '{' | '}') {
        k -= 1;
    }
    skip_ws(clean, k, at)
}

/// The top-level comma-separated arguments of the call whose `(` is at `open`: `(start, end)` spans (trimmed).
fn arguments(clean: &[char], open: usize, close: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut start) = (0i64, open + 1);
    for k in open + 1..close {
        match clean[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push((start, k));
                start = k + 1;
            }
            _ => {}
        }
    }
    out.push((start, close));
    out.into_iter()
        .map(|(a, b)| {
            let a = skip_ws(clean, a, b);
            let mut b = b;
            while b > a && clean[b - 1].is_whitespace() {
                b -= 1;
            }
            (a, b)
        })
        .collect()
}

/// The loop statement (`for`/`while`/`do`) whose body block is `(open, close)`'s nearest loop ancestor: the end (one
/// past) of that loop's statement.
fn loop_end(clean: &[char], at: usize, lo: usize, hi: usize) -> Option<usize> {
    let mut pos = at;
    loop {
        let (open, close) = enclosing_block(clean, pos, lo, hi)?;
        // The header before the block: `for (...)`, `while (...)` or `do`.
        let mut k = open;
        while k > lo && clean[k - 1].is_whitespace() {
            k -= 1;
        }
        if k > lo && clean[k - 1] == ')' {
            let mut depth = 0i64;
            let mut j = k;
            while j > lo {
                j -= 1;
                match clean[j] {
                    ')' => depth += 1,
                    '(' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let mut w = j;
            while w > lo && clean[w - 1].is_whitespace() {
                w -= 1;
            }
            if w >= 3 && word_at(clean, w - 3, "for") || w >= 5 && word_at(clean, w - 5, "while") {
                return Some(close + 1);
            }
        } else if k >= 2 + lo && word_at(clean, k - 2, "do") {
            let semi = (close..hi).find(|&q| clean[q] == ';')?;
            return Some(semi + 1);
        }
        if open <= lo {
            return None;
        }
        pos = open;
    }
}

/// Whether `b` is next touched (after `from`, following a `break` out of its loop) by an assignment, or not at all.
fn dead_after(clean: &[char], b: &[char], from: usize, lo: usize, hi: usize) -> bool {
    let Some((_, close)) = enclosing_block(clean, from, lo, hi) else { return false };
    let rest: Vec<usize> = mentions(clean, b, from, close);
    if !rest.is_empty() {
        return assigned_at(clean, rest[0], b.len(), hi);
    }
    // Leaving the block: `break;` at its top level goes past the loop, otherwise control falls out of the block.
    let mut depth = 0i64;
    let mut broke = false;
    for k in from..close {
        match clean[k] {
            '{' | '(' => depth += 1,
            '}' | ')' => depth -= 1,
            _ if depth == 0 && word_at(clean, k, "break") => broke = true,
            _ if depth == 0 && word_at(clean, k, "return") => return true,
            _ => {}
        }
    }
    let after = if broke { match loop_end(clean, from, lo, hi) { Some(e) => e, None => return false } } else { return false };
    let later = mentions(clean, b, after, hi);
    later.first().map_or(true, |&p| assigned_at(clean, p, b.len(), hi))
}

/// `freed_local_call_stage`.
fn freed_local_call_stage(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let copy = re(r"\b([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;");
    let mut sites: Vec<Vec<Edit>> = vec![];
    let mut at = lo;
    while let Some(m) = copy.search(&clean[..hi], at) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        at = end;
        let (a0, a1, b0, b1) = (m[2].unwrap(), m[3].unwrap(), m[4].unwrap(), m[5].unwrap());
        if statement_start(clean, start, lo) != start {
            continue;
        }
        let a: Text = clean[a0..a1].to_vec();
        let b: Text = clean[b0..b1].to_vec();
        if a == b {
            continue;
        }
        // The next statement: a call `f(...);`.
        let c0 = skip_ws(clean, end, hi);
        let Some(hit) = re(r"^([A-Za-z_]\w*)\s*\(").search(&clean[c0..hi], 0) else { continue };
        let open = c0 + hit[1].unwrap() - 1;
        if ["if", "while", "for", "switch", "return", "sizeof"].iter().any(|k| word_at(clean, c0, k)) {
            continue;
        }
        let Some(close) = close_of(clean, open, hi) else { continue };
        if clean.get(skip_ws(clean, close + 1, hi)) != Some(&';') {
            continue;
        }
        let args = arguments(clean, open, close);
        if !args.iter().any(|&(x, y)| clean[x..y] == a[..]) {
            continue;
        }
        if !mentions(clean, &b, open, close).is_empty() {
            continue;
        }
        let Some(&(e0, e1)) = args.iter().find(|&&(x, y)| y > x && clean[x..y].contains(&'[') && !clean[x..y].contains(&'&')) else { continue };
        if !dead_after(clean, &b, close + 1, lo, hi) {
            continue;
        }
        let indent: Text = {
            let mut k = start;
            while k > 0 && clean[k - 1] != '\n' {
                k -= 1;
            }
            source[k..start].to_vec()
        };
        let mut staged: Text = vec!['\n'];
        staged.extend_from_slice(&indent);
        staged.extend_from_slice(&b);
        staged.extend(cs(" = "));
        staged.extend_from_slice(&source[e0..e1]);
        staged.push(';');
        sites.push(vec![(end, end, staged), (e0, e1, b.clone())]);
    }
    let mut out = vec![];
    if sites.len() > 1 {
        let all: Vec<Edit> = sites.iter().flatten().cloned().collect();
        out.push((cs("freed_local_call_stage"), edit(source, &all)));
    }
    for site in sites.iter().take(LIMIT) {
        out.push((cs("freed_local_call_stage"), edit(source, site)));
    }
    out
}

/// The `typedef struct { ... } NAME;` text spans in the whole source: `(members_open, members_close, name)`.
fn record_types(clean: &[char]) -> Vec<(usize, usize, Text)> {
    let head = re(r"\btypedef\s+struct\s*[A-Za-z_]?\w*\s*\{");
    let mut out = vec![];
    let mut at = 0;
    while let Some(m) = head.search(clean, at) {
        let open = m[1].unwrap() - 1;
        at = m[1].unwrap();
        let Some(close) = close_of(clean, open, clean.len()) else { continue };
        let Some(t) = re(r"^\s*([A-Za-z_]\w*)\s*;").search(&clean[close + 1..], 0) else { continue };
        out.push((open, close, clean[close + 1 + t[2].unwrap()..close + 1 + t[3].unwrap()].to_vec()));
    }
    out
}

/// `member_array_split` (and the same with every store in pointer form).
fn member_array_split(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for (open, close, tname) in record_types(clean) {
        // The last member: `ELEM NAME[N];`.
        let members = &clean[open + 1..close];
        let mut end = members.len();
        while end > 0 && members[end - 1].is_whitespace() {
            end -= 1;
        }
        if end == 0 || members[end - 1] != ';' {
            continue;
        }
        let mut start = end - 1;
        while start > 0 && members[start - 1] != ';' && members[start - 1] != '{' {
            start -= 1;
        }
        let last = &members[start..end];
        let Some(mm) = re(r"^\s*([A-Za-z_][\w\s\*]*?)\s+([A-Za-z_]\w*)\s*(\[[^\]]+\])\s*;").search(last, 0) else { continue };
        let elem: Text = last[mm[2].unwrap()..mm[3].unwrap()].to_vec();
        let member: Text = last[mm[4].unwrap()..mm[5].unwrap()].to_vec();
        let dims: Text = last[mm[6].unwrap()..mm[7].unwrap()].to_vec();
        if start == 0 || members[..start].iter().all(|c| c.is_whitespace()) {
            continue; // the only member
        }
        // A local `TNAME v;` in the body.
        let decl = re(&format!(r"\b{}\s+([A-Za-z_]\w*)\s*;", s(&tname)));
        let Some(d) = decl.search(&clean[..hi], lo) else { continue };
        let var: Text = clean[d[2].unwrap()..d[3].unwrap()].to_vec();
        let dend = d[1].unwrap();
        let mut path = var.clone();
        path.push('.');
        path.extend_from_slice(&member);
        // Every use is `var.member`; the new local's name must be free.
        let taken = |n: &[char]| mentions(clean, n, 0, clean.len()).into_iter().any(|p| p < open || p > close);
        let mut name = member.clone();
        if taken(&name) {
            name = var.clone();
            name.push('_');
            name.extend_from_slice(&member);
            if taken(&name) {
                continue;
            }
        }
        let uses: Vec<usize> = mentions(clean, &var, lo, hi)
            .into_iter()
            .filter(|&p| clean[p + var.len()..].starts_with(&path[var.len()..]) && clean.get(p + path.len()).map_or(true, |&c| !is_ident(c)))
            .collect();
        if uses.is_empty() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        // Drop the member from the record type (its trailing line).
        edits.push((open + 1 + start, open + 1 + end, vec![]));
        let indent: Text = {
            let mut k = d[0].unwrap();
            while k > 0 && clean[k - 1] != '\n' {
                k -= 1;
            }
            source[k..d[0].unwrap()].to_vec()
        };
        let mut new_decl: Text = vec!['\n'];
        new_decl.extend_from_slice(&indent);
        new_decl.extend_from_slice(&elem);
        new_decl.push(' ');
        new_decl.extend_from_slice(&name);
        new_decl.extend_from_slice(&dims);
        new_decl.push(';');
        edits.push((dend, dend, new_decl));
        for &p in &uses {
            edits.push((p, p + path.len(), name.clone()));
        }
        let split = edit(source, &edits);
        out.push((cs("member_array_split"), split.clone()));
        // The same with the new array's field stores in pointer form.
        let sclean = blank(&split);
        let stores = field_stores(&sclean, &name, 0, sclean.len());
        if !stores.is_empty() {
            out.push((cs("member_array_split"), edit(&split, &pointer_edits(&split, &stores))));
        }
    }
    out
}

/// Field stores `ARRAY[INDEX].FIELD =` (not `==`) to `array` (an identifier or a `v.m` path): `(start, index_open,
/// index_close, dot)`.
fn field_stores(clean: &[char], array: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut out = vec![];
    let mut i = lo;
    while i + array.len() < hi {
        let fits = clean[i..i + array.len()] == array[..]
            && (i == 0 || (!is_ident(clean[i - 1]) && clean[i - 1] != '.' && clean[i - 1] != '>'));
        if !fits {
            i += 1;
            continue;
        }
        let open = i + array.len();
        if clean.get(open) != Some(&'[') {
            i += 1;
            continue;
        }
        let Some(close) = close_of(clean, open, hi) else { break };
        let dot = skip_ws(clean, close + 1, hi);
        if clean.get(dot) == Some(&'.') {
            let f = skip_ws(clean, dot + 1, hi);
            let mut fe = f;
            while fe < hi && is_ident(clean[fe]) {
                fe += 1;
            }
            if fe > f && assigned_at(clean, f, fe - f, hi) {
                out.push((i, open, close, dot));
            }
        }
        i = close + 1;
    }
    out
}

fn pointer_edits(source: &[char], stores: &[(usize, usize, usize, usize)]) -> Vec<Edit> {
    let mut edits = vec![];
    for &(start, open, close, dot) in stores {
        let mut new: Text = vec!['('];
        new.extend_from_slice(&source[start..open]);
        new.extend(cs(" + "));
        new.extend_from_slice(&source[open + 1..close]);
        new.extend(cs(")->"));
        edits.push((start, dot + 1, new));
    }
    edits
}

/// `field_store_pointer_form`.
fn field_store_pointer_form(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let target = re(r"([A-Za-z_]\w*(?:\s*\.\s*[A-Za-z_]\w*)?)\s*\[[^\[\]]+\]\s*\.\s*[A-Za-z_]\w*\s*=[^=]");
    let mut arrays: Vec<Text> = vec![];
    let mut at = lo;
    while let Some(m) = target.search(&clean[..hi], at) {
        at = m[1].unwrap();
        let a0 = m[2].unwrap();
        if a0 > 0 && (is_ident(clean[a0 - 1]) || clean[a0 - 1] == '.' || clean[a0 - 1] == '>') {
            continue;
        }
        let a: Text = clean[a0..m[3].unwrap()].iter().copied().filter(|c| !c.is_whitespace()).collect();
        if !arrays.contains(&a) {
            arrays.push(a);
        }
    }
    let mut out = vec![];
    for a in arrays {
        let stores = field_stores(clean, &a, lo, hi);
        if stores.len() < 2 {
            continue;
        }
        out.push((cs("field_store_pointer_form"), edit(source, &pointer_edits(source, &stores))));
        // Per index expression.
        let mut keys: Vec<Text> = vec![];
        for &(_, open, close, _) in &stores {
            let k: Text = clean[open + 1..close].iter().copied().filter(|c| !c.is_whitespace()).collect();
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        if keys.len() > 1 {
            for k in keys.iter().take(LIMIT) {
                let some: Vec<_> = stores
                    .iter()
                    .copied()
                    .filter(|&(_, open, close, _)| clean[open + 1..close].iter().copied().filter(|c| !c.is_whitespace()).collect::<Text>() == *k)
                    .collect();
                out.push((cs("field_store_pointer_form"), edit(source, &pointer_edits(source, &some))));
            }
        }
        if out.len() >= 2 * LIMIT {
            break;
        }
    }
    out
}

/// The top-level `+` in `rhs` (not unary, not `++`): its index.
fn top_plus(rhs: &[char]) -> Option<usize> {
    let mut depth = 0i64;
    let mut found = None;
    for (i, &c) in rhs.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '?' | ',' | '<' | '>' | '&' | '|' | '=' | '!' if depth == 0 => return None,
            '-' if depth == 0 && i > 0 && rhs.get(i + 1) != Some(&'>') => return None,
            '+' if depth == 0 => {
                if rhs.get(i + 1) == Some(&'+') || (i > 0 && rhs[i - 1] == '+') {
                    return None;
                }
                let before = rhs[..i].iter().rev().find(|c| !c.is_whitespace());
                if before.is_none() {
                    return None;
                }
                if found.is_none() {
                    found = Some(i);
                }
            }
            _ => {}
        }
    }
    found
}

/// `narrow_sum_split`.
fn narrow_sum_split(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let decl = re(r"\b(?:u8|s8|u16|s16|unsigned\s+char|signed\s+char|char|short|unsigned\s+short)\s+([A-Za-z_]\w*)\s*;");
    let mut narrow: Vec<Text> = vec![];
    let mut at = lo;
    while let Some(m) = decl.search(&clean[..hi], at) {
        at = m[1].unwrap();
        narrow.push(clean[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    let mut sites: Vec<Vec<Edit>> = vec![];
    for v in &narrow {
        for p in mentions(clean, v, lo, hi) {
            if statement_start(clean, p, lo) != p || !assigned_at(clean, p, v.len(), hi) {
                continue;
            }
            let eq = skip_ws(clean, p + v.len(), hi);
            let Some(semi) = (eq..hi).find(|&k| clean[k] == ';') else { continue };
            let rhs = &clean[eq + 1..semi];
            if rhs.contains(&'(') && !rhs.contains(&'[') {
                continue;
            }
            let Some(plus) = top_plus(rhs) else { continue };
            let (x, y) = (&rhs[..plus], &rhs[plus + 1..]);
            if !mentions(x, v, 0, x.len()).is_empty() || !mentions(y, v, 0, y.len()).is_empty() {
                continue;
            }
            if !(x.contains(&'[') || x.contains(&'.')) || y.iter().all(|c| c.is_whitespace()) {
                continue;
            }
            let indent: Text = {
                let mut k = p;
                while k > 0 && clean[k - 1] != '\n' {
                    k -= 1;
                }
                source[k..p].to_vec()
            };
            let xs = &source[eq + 1..eq + 1 + plus];
            let ys = &source[eq + 2 + plus..semi];
            let trim = |t: &[char]| -> Text {
                let (mut a, mut b) = (0, t.len());
                while a < b && t[a].is_whitespace() {
                    a += 1;
                }
                while b > a && t[b - 1].is_whitespace() {
                    b -= 1;
                }
                t[a..b].to_vec()
            };
            let mut new: Text = v.clone();
            new.extend(cs(" = "));
            new.extend(trim(xs));
            new.push(';');
            new.push('\n');
            new.extend_from_slice(&indent);
            new.extend_from_slice(v);
            new.extend(cs(" += "));
            new.extend(trim(ys));
            new.push(';');
            sites.push(vec![(p, semi + 1, new)]);
        }
    }
    let mut out = vec![];
    for site in sites.iter().take(LIMIT) {
        out.push((cs("narrow_sum_split"), edit(source, site)));
    }
    if sites.len() > 1 {
        let all: Vec<Edit> = sites.iter().flatten().cloned().collect();
        out.push((cs("narrow_sum_split"), edit(source, &all)));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some((lo, hi)) = body(source, &clean, name) else { return vec![] };
    let mut out = freed_local_call_stage(source, &clean, lo, hi);
    out.extend(member_array_split(source, &clean, lo, hi));
    out.extend(field_store_pointer_form(source, &clean, lo, hi));
    out.extend(narrow_sum_split(source, &clean, lo, hi));
    out.retain(|(_, t)| t[..] != source[..]);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "track_copy_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, family: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| s(f) == family).map(|(_, t)| s(&t)).collect()
    }

    fn squash(t: &str) -> String {
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    const WALK: &str = "extern u8 L[]; extern TP T[];\nu8 f(void) {\n    u8 cur;\n    u8 next;\n    s8 x;\n    for (i = 0; i < 9; i++) {\n        next = L[x];\n        if (T[cur].a == 0) {\n            g(cur, next, &x);\n            n++;\n            cur = next;\n            g(cur, L[x + y * 24], &x);\n            n++;\n            break;\n        }\n        cur = next;\n    }\n    next = L[y];\n    return T[next].b;\n}\n";

    #[test]
    fn stages_a_call_argument_in_the_freed_local() {
        let out = run(WALK, "freed_local_call_stage");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = squash(&out[0]);
        assert!(t.contains("cur = next; next = L[x + y * 24]; g(cur, next, &x); n++; break;"), "{t}");
    }

    #[test]
    fn keeps_a_local_read_after_the_loop() {
        let src = WALK.replace("    next = L[y];\n", "");
        assert!(run(&src, "freed_local_call_stage").is_empty());
    }

    #[test]
    fn keeps_a_local_read_later_in_the_block() {
        let src = WALK.replace("            n++;\n            break;", "            n = next;\n            break;");
        assert!(run(&src, "freed_local_call_stage").is_empty());
    }

    const COPY: &str = "typedef struct { u8 a; s8 x; } TP;\ntypedef struct {\n    u8 cell[0x240];\n    TP recs[200];\n} TC;\nu8 f(void) {\n    TC local;\n    s8 x;\n    for (i = 0; i < 200; i++) {\n        local.recs[i].a = 4;\n        local.recs[i].x = -1;\n    }\n    (local.recs + n)->a = T[cur].a;\n    local.cell[local.recs[n].x] = n;\n    return local.cell[0];\n}\n";

    #[test]
    fn splits_the_last_member_array() {
        let out = run(COPY, "member_array_split");
        assert_eq!(out.len(), 2, "{out:?}");
        let t = squash(&out[0]);
        assert!(t.contains("typedef struct { u8 cell[0x240]; } TC;"), "{t}");
        assert!(t.contains("TC local; TP recs[200]; s8 x;"), "{t}");
        assert!(t.contains("(recs + n)->a = T[cur].a; local.cell[recs[n].x] = n;"), "{t}");
        assert!(t.contains("recs[i].a = 4;"), "{t}");
        let p = squash(&out[1]);
        assert!(p.contains("(recs + i)->a = 4; (recs + i)->x = -1;"), "{p}");
        assert!(p.contains("local.cell[recs[n].x] = n;"), "{p}");
    }

    #[test]
    fn writes_field_stores_in_pointer_form() {
        let src = "extern TP T[];\nvoid f(void) {\n    for (; i < 200; i++) {\n        T[i].a = 4;\n        T[i].b = 0;\n    }\n    T[j].a = T[i].a;\n    if (T[i].b == 0) { }\n}\n";
        let out = run(src, "field_store_pointer_form");
        assert!(!out.is_empty());
        let t = squash(&out[0]);
        assert!(t.contains("(T + i)->a = 4; (T + i)->b = 0;"), "{t}");
        assert!(t.contains("(T + j)->a = T[i].a;"), "{t}");
        assert!(t.contains("if (T[i].b == 0)"), "{t}");
        assert!(out.iter().any(|o| squash(o).contains("(T + i)->a = 4;") && squash(o).contains("T[j].a = T[i].a;")));
    }

    #[test]
    fn splits_a_narrow_sum() {
        let src = "void f(void) {\n    u16 cell;\n    s32 w;\n    cell = T[i].x + T[i].y * 24;\n    w = T[i].x + T[i].y;\n    L[cell] = i;\n}\n";
        let out = run(src, "narrow_sum_split");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = squash(&out[0]);
        assert!(t.contains("cell = T[i].x; cell += T[i].y * 24;"), "{t}");
        assert!(t.contains("w = T[i].x + T[i].y;"), "{t}");
    }

    #[test]
    fn keeps_a_sum_that_reads_the_local() {
        let src = "void f(void) {\n    u16 cell;\n    cell = T[cell].x + 1;\n}\n";
        assert!(run(src, "narrow_sum_split").is_empty());
    }
}
