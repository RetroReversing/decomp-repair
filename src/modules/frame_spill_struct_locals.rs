//! Rust-only repair: a hand-built frame struct whose tail members are the compiler's spill slots, written as plain
//! locals, together with the loop-invariant shapes that make loop.c leave the same values for reload to spill.
//!
//! A search that wanted values at fixed stack offsets often wraps them in one local struct
//! (`struct { s32 p10[3]; ...; u8 padC[7], c7; u8 padG[6]; volatile u16 e6; s32 padJ; s32 fc; } locals;` with
//! `#define spC7 locals.c7`). Under `-mips3` GCC 2.7.2 spills a pseudo into an 8-byte (word_mode) slot and keeps a
//! byte, halfword or word at that slot's big-endian tail (`+7`, `+6`, `+4`), so members that end on an 8-byte
//! boundary behind `pad` arrays are spilled locals in the original. As struct members they are memory, which
//! changes everything around them: loop.c cannot treat them as invariants, combine sees a known-zero-extended
//! load and drops a mask the target keeps (`andi 0xffff` after `addiu`), and their reads use any register where
//! the target reloads them into the spill register (`lhu $t0, 0xe6($sp)`). Reload gives spilled pseudos their slots
//! in register-number order, which is declaration order, so the locals are declared in member order.
//!
//! The rewrite only pays off with the loop shapes that keep the same pseudos spilled (SN64 GCC 2.7.2 `-O1`, a
//! 511-instruction grid-visibility function, 585 -> 50, then a callee return type -> 0; each step alone was worse:
//! 4451, 990, 225). loop.c moves an invariant only when `threshold * savings * lifetime >= insn_count`, and
//! `threshold` drops by 3 for every register it has already moved (loop.c `move_movables`), so which invariants the
//! target hoists depends on how many were moved before them:
//! - a flag computed from a spilled local before the loop and read once inside it (`fc = (s16) gx < 13;` then
//!   `if ((fc != 0) && ...)`) is written at its use, so loop.c moves it out of both loops itself;
//! - the outer loop's values computed between the outer and inner `do {` from the outer counter are computed at the
//!   top of the inner loop, where loop.c moves them back out (and lowers `threshold` on the way);
//! - a comparison of such a value that m2c joined with `&` (`(t < 0x11U) & (j >= 0x18U)`) is staged in a local at
//!   the top of the inner loop (`c = t < 0x11U;` then `c && (j >= 0x18U)`): a user variable set before any branch
//!   has the lifetime that makes it worth moving, where the inline compare (lifetime 3) was not.
//! Hypotheses from loop.c's source and the dumps of that one function (`-dL`: "savings ... not desirable"), not a
//! controlled study. The children are offered cumulatively (volatile dropped; members as locals; flag inlined;
//! loop values reseated with each staged comparison, and all of them), since each step alone scored worse.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_spill_struct_locals",
    families: &["frame_spill_struct_locals"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_spill_struct_locals";

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The text with comments and string/char literals replaced by spaces (same length, ASCII only).
fn blank(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            let mut j = i + 2;
            while j + 1 < b.len() && !(b[j] == b'*' && b[j + 1] == b'/') {
                j += 1;
            }
            let stop = (j + 2).min(b.len());
            for k in i..stop {
                if out[k] != b'\n' {
                    out[k] = b' ';
                }
            }
            i = stop;
        } else if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                out[i] = b' ';
                i += 1;
            }
        } else if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            let mut j = i + 1;
            while j < b.len() && b[j] != q {
                if b[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            for k in i + 1..j.min(b.len()) {
                out[k] = b' ';
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Index of the brace that closes the one at `open`.
fn closing(clean: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Occurrences of `word` as a whole identifier in `clean[from..to]`.
fn words(clean: &[u8], word: &str, from: usize, to: usize) -> Vec<usize> {
    let w = word.as_bytes();
    let mut out = vec![];
    if w.is_empty() || to > clean.len() {
        return out;
    }
    let mut i = from;
    while i + w.len() <= to {
        if &clean[i..i + w.len()] == w
            && (i == 0 || !is_ident(clean[i - 1]))
            && (i + w.len() == clean.len() || !is_ident(clean[i + w.len()]))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

fn skip_ws(clean: &[u8], mut i: usize) -> usize {
    while i < clean.len() && clean[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// The body `{`..`}` of function `name`: (opening brace, closing brace).
fn function_body(clean: &[u8], name: &str) -> Option<(usize, usize)> {
    for at in words(clean, name, 0, clean.len()) {
        let mut i = skip_ws(clean, at + name.len());
        if clean.get(i) != Some(&b'(') {
            continue;
        }
        let mut depth = 0;
        while i < clean.len() {
            match clean[i] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                b';' | b'{' | b'}' => break,
                _ => {}
            }
            i += 1;
        }
        if clean.get(i) != Some(&b')') {
            continue;
        }
        let open = skip_ws(clean, i + 1);
        if clean.get(open) == Some(&b'{') {
            return Some((open, closing(clean, open)?));
        }
    }
    None
}

/// Whether `var` is assigned (`=`, `op=`, `++`, `--`) anywhere in `clean[from..to]`.
fn assigned(clean: &[u8], var: &str, from: usize, to: usize) -> bool {
    for at in words(clean, var, from, to) {
        let before = clean[..at].iter().rposition(|c| !c.is_ascii_whitespace());
        if let Some(p) = before {
            if p >= 1 && ((clean[p] == b'+' && clean[p - 1] == b'+') || (clean[p] == b'-' && clean[p - 1] == b'-')) {
                return true;
            }
        }
        let j = skip_ws(clean, at + var.len());
        let rest = &clean[j..to.max(j)];
        if rest.starts_with(b"++") || rest.starts_with(b"--") {
            return true;
        }
        if rest.first() == Some(&b'=') && rest.get(1) != Some(&b'=') {
            return true;
        }
        if rest.len() >= 2
            && rest[1] == b'='
            && matches!(rest[0], b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^')
        {
            return true;
        }
        if rest.len() >= 3 && rest[2] == b'=' && (rest.starts_with(b"<<") || rest.starts_with(b">>")) {
            return true;
        }
    }
    false
}

fn identifiers(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if is_ident(b[i]) && !b[i].is_ascii_digit() && (i == 0 || !is_ident(b[i - 1])) {
            let s = i;
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            out.push(text[s..i].to_string());
        } else {
            i += 1;
        }
    }
    out
}

fn scalar_size(ty: &str) -> Option<usize> {
    if ty.contains('*') {
        return Some(4);
    }
    let core: Vec<&str> =
        ty.split_whitespace().filter(|w| !matches!(*w, "volatile" | "const" | "register" | "signed")).collect();
    match core.join(" ").as_str() {
        "u8" | "s8" | "char" | "unsigned char" => Some(1),
        "u16" | "s16" | "short" | "unsigned short" => Some(2),
        "u32" | "s32" | "int" | "unsigned" | "unsigned int" | "f32" | "float" | "long" | "unsigned long" => Some(4),
        "u64" | "s64" | "f64" | "double" => Some(8),
        _ => None,
    }
}

struct Member {
    ty: String,
    name: String,
    count: Option<usize>,
    offset: usize,
    size: usize,
}

/// The members of a struct body, one entry per declarator, with offsets (natural alignment), grouped by statement.
fn members(body: &str) -> Option<Vec<Vec<Member>>> {
    let mut statements = vec![];
    let mut offset = 0usize;
    for stmt in body.split(';') {
        let stmt = stmt.trim();
        if stmt.is_empty() {
            continue;
        }
        if stmt.contains('{') || stmt.contains('(') || stmt.contains("struct") || stmt.contains("union") {
            return None;
        }
        let parts: Vec<&str> = stmt.split(',').map(str::trim).collect();
        let first = parts[0];
        let decl_start = first
            .char_indices()
            .filter(|&(i, c)| {
                (c.is_ascii_alphabetic() || c == '_')
                    && (i == 0 || !is_ident(first.as_bytes()[i - 1]))
                    && first[i..].trim_start_matches(|c: char| is_ident(c as u8)).trim_start().chars().next().map_or(true, |n| n == '[')
            })
            .map(|(i, _)| i)
            .last()?;
        let ty = first[..decl_start].trim().to_string();
        if ty.is_empty() {
            return None;
        }
        let size = scalar_size(&ty)?;
        let mut group = vec![];
        for (k, part) in parts.iter().enumerate() {
            let decl = if k == 0 { &first[decl_start..] } else { part };
            let (name, count) = match decl.find('[') {
                Some(b) => {
                    let n: usize = decl[b + 1..decl.find(']')?].trim().parse().ok()?;
                    (decl[..b].trim(), Some(n))
                }
                None => (decl.trim(), None),
            };
            if name.is_empty() || !name.bytes().all(is_ident) {
                return None;
            }
            offset = offset.div_ceil(size) * size;
            group.push(Member { ty: ty.clone(), name: name.to_string(), count, offset, size });
            offset += size * count.unwrap_or(1);
        }
        statements.push(group);
    }
    Some(statements)
}

fn without_volatile(ty: &str) -> String {
    ty.split_whitespace().filter(|w| *w != "volatile").collect::<Vec<_>>().join(" ")
}

/// Step 1 and 2: `(volatile dropped, members as locals)`, both on the whole source.
fn unwrap_struct(source: &str, name: &str) -> Option<(Option<String>, Option<(String, Vec<String>)>)> {
    let clean = blank(source);
    let (open, close) = function_body(&clean, name)?;
    let text = std::str::from_utf8(&clean).ok()?;
    let at = text[open..close].find("struct")? + open;
    let brace = skip_ws(&clean, at + "struct".len());
    if clean.get(brace) != Some(&b'{') {
        return None;
    }
    let shut = closing(&clean, brace)?;
    let after = skip_ws(&clean, shut + 1);
    let mut e = after;
    while e < clean.len() && is_ident(clean[e]) {
        e += 1;
    }
    let var = &source[after..e];
    let semi = skip_ws(&clean, e);
    if var.is_empty() || clean.get(semi) != Some(&b';') {
        return None;
    }
    let body = &source[brace + 1..shut];
    let groups = members(body)?;
    let first_volatile = body.contains("volatile");
    let dropped = first_volatile.then(|| {
        let mut out = source.to_string();
        out.replace_range(brace + 1..shut, &body.replace("volatile ", ""));
        out
    });
    // The tail run of statements whose members are pads or spill-slot tails.
    let spill = |m: &Member| m.count.is_none() && m.size < 8 && (m.offset + m.size) % 8 == 0;
    let pad = |m: &Member| m.name.starts_with("pad");
    let mut start = groups.len();
    while start > 0 && groups[start - 1].iter().all(|m| pad(m) || spill(m)) {
        start -= 1;
    }
    let moved: Vec<&Member> = groups[start..].iter().flatten().filter(|m| !pad(m) && spill(m)).collect();
    if moved.len() < 2 || start == 0 {
        return Some((dropped, None));
    }
    // Cut the tail statements out of the struct: find where statement `start` begins in the body text.
    let mut cut = 0usize;
    let mut seen = 0usize;
    for (i, c) in body.char_indices() {
        if seen == start {
            cut = i;
            break;
        }
        if c == ';' {
            // count only non-empty statements
            let prev = &body[..i];
            let last = prev.rfind(';').map_or(0, |p| p + 1);
            if !prev[last..].trim().is_empty() {
                seen += 1;
            }
        }
    }
    if seen != start {
        return Some((dropped, None));
    }
    let kept = body[..cut].replace("volatile ", "");
    let mut out = String::new();
    out.push_str(&source[..brace + 1]);
    out.push_str(kept.trim_end_matches([' ', '\t']));
    if !kept.trim_end_matches([' ', '\t']).ends_with('\n') {
        out.push('\n');
    }
    let indent: String = {
        let line = source[..brace].rfind('\n').map_or(0, |p| p + 1);
        source[line..].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
    };
    out.push_str(&indent);
    let decl_at = semi + 1;
    out.push_str(&source[shut..decl_at]);
    let mut rest = source[decl_at..close].to_string();
    let mut names = vec![];
    let mut decls = String::new();
    for m in &moved {
        let field = format!("{var}.{}", m.name);
        // `#define alias var.member` lines name the local.
        let mut local = m.name.clone();
        let mut search = 0;
        while let Some(p) = rest[search..].find("#define") {
            let p = search + p;
            let line_end = rest[p..].find('\n').map_or(rest.len(), |q| p + q);
            let line = &rest[p..line_end];
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() == 3 && parts[2] == field {
                local = parts[1].to_string();
                let from = rest[..p].rfind('\n').map_or(p, |q| q + 1);
                let to = (line_end + 1).min(rest.len());
                rest.replace_range(from..to, "");
                break;
            }
            search = line_end;
        }
        if rest.contains(&field) {
            rest = rest.replace(&field, &local);
        }
        decls.push_str(&format!("\n{indent}{} {local};", without_volatile(&m.ty)));
        names.push(local);
    }
    out.push_str(&decls);
    out.push_str(&rest);
    out.push_str(&source[close..]);
    Some((dropped, Some((out, names))))
}

/// Step 3: a local set once from an expression before a loop and read once inside it, written at its use.
fn inline_flags(source: &str, name: &str, locals: &[String]) -> Option<String> {
    let mut out = source.to_string();
    let mut changed = false;
    for local in locals {
        let clean = blank(&out);
        let (open, close) = function_body(&clean, name)?;
        let hits = words(&clean, local, open, close);
        let sets: Vec<usize> = hits
            .iter()
            .copied()
            .filter(|&h| {
                let j = skip_ws(&clean, h + local.len());
                clean.get(j) == Some(&b'=') && clean.get(j + 1) != Some(&b'=')
            })
            .collect();
        if sets.len() != 1 || hits.len() != 3 {
            continue;
        }
        let set = sets[0];
        let line_start = out[..set].rfind('\n').map_or(0, |p| p + 1);
        if !out[line_start..set].trim().is_empty() {
            continue;
        }
        let eq = skip_ws(&clean, set + local.len());
        let Some(semi) = clean[eq..].iter().position(|&c| c == b';').map(|p| eq + p) else { continue };
        let expr = out[eq + 1..semi].trim().to_string();
        if expr.contains('(') && expr.contains(")(") || expr.is_empty() {
            continue;
        }
        let Some(&use_at) = hits.iter().find(|&&h| h > semi) else { continue };
        // The use must be inside a loop that starts after the assignment.
        let text = std::str::from_utf8(&clean).ok()?;
        if !text[semi..use_at].contains("do {") && !text[semi..use_at].contains("do\n") {
            continue;
        }
        if identifiers(&expr).iter().any(|v| assigned(&clean, v, semi, close)) {
            continue;
        }
        let tail = &out[use_at + local.len()..];
        // Only a flag: a comparison read as `(flag != 0)`; a copy of another variable is left to the copy families.
        let compares = ["<", ">", "==", "!="].iter().any(|o| expr.contains(o));
        if !compares || !tail.starts_with(" != 0)") || !out[..use_at].ends_with('(') {
            continue;
        }
        let (old_len, new) = (local.len() + " != 0)".len() + 1, format!("({expr})"));
        let from = if old_len > local.len() { use_at - 1 } else { use_at };
        out.replace_range(from..from + old_len, &new);
        let line_end = out[semi..].find('\n').map_or(out.len(), |p| semi + p + 1);
        out.replace_range(line_start..line_end, "");
        changed = true;
    }
    changed.then_some(out)
}

/// Step 4: the outer loop's values computed between the outer and inner `do {` moved to the top of the inner loop,
/// with the given comparisons of them (by index among those found, `None`: all) staged in locals.
fn reseat_loop_values(source: &str, name: &str, stage: Option<usize>) -> Option<String> {
    let clean = blank(source);
    let (open, close) = function_body(&clean, name)?;
    let text = std::str::from_utf8(&clean).ok()?;
    let mut search = open;
    while let Some(p) = text[search..close].find("do {") {
        let outer = search + p;
        search = outer + 4;
        let outer_open = outer + 3;
        let outer_close = closing(&clean, outer_open)?;
        let Some(q) = text[outer_open + 1..outer_close].find("do {") else { continue };
        let inner = outer_open + 1 + q;
        let inner_open = inner + 3;
        let inner_close = closing(&clean, inner_open)?;
        // Statements between: plain `v = e;` or `T v = e;`, possibly after a lone `{`.
        let region = &text[outer_open + 1..inner];
        let mut moves: Vec<(usize, usize, String, String, Option<String>)> = vec![]; // (from, to, var, expr, decl type)
        let mut pos = outer_open + 1;
        for piece in region.split_inclusive([';', '{']) {
            let start = pos;
            pos += piece.len();
            let stmt = piece.trim();
            if !stmt.ends_with(';') {
                continue;
            }
            let body = &stmt[..stmt.len() - 1];
            let Some(eq) = body.find('=') else { continue };
            if body[eq + 1..].starts_with('=') || matches!(body.as_bytes().get(eq.wrapping_sub(1)), Some(b'!' | b'<' | b'>')) {
                continue;
            }
            let lhs: Vec<&str> = body[..eq].split_whitespace().collect();
            let (var, ty) = match lhs.len() {
                1 => (lhs[0].to_string(), None),
                2 if scalar_size(lhs[0]).is_some() => (lhs[1].to_string(), Some(lhs[0].to_string())),
                _ => continue,
            };
            if !var.bytes().all(is_ident) {
                continue;
            }
            let expr = body[eq + 1..].trim().to_string();
            if expr.contains('(') && identifiers(&expr).iter().any(|w| expr.contains(&format!("{w}("))) {
                continue;
            }
            let lead = piece.len() - piece.trim_start().len();
            let from = start + lead;
            let to = start + piece.trim_end().len();
            if assigned(&clean, &var, inner_open, inner_close)
                || identifiers(&expr).iter().any(|v| assigned(&clean, v, inner_open, inner_close))
                || words(&clean, &var, inner_open, inner_close).is_empty()
            {
                continue;
            }
            moves.push((from, to, var, expr, ty));
        }
        if moves.is_empty() {
            continue;
        }
        let moved_vars: Vec<String> = moves.iter().map(|m| m.2.clone()).collect();
        // Comparisons `(v OP K) & ` of a moved value in the inner loop.
        let ops = ["<=", ">=", "==", "!=", "<", ">"];
        let mut compares: Vec<(usize, usize, String)> = vec![]; // (from, to of "(v OP K) & ", compare text)
        for var in &moved_vars {
            for at in words(&clean, var, inner_open, inner_close) {
                if at == 0 || clean[at - 1] != b'(' {
                    continue;
                }
                let j = skip_ws(&clean, at + var.len());
                let Some(op) = ops.iter().find(|o| text[j..].starts_with(**o)) else { continue };
                let k = skip_ws(&clean, j + op.len());
                let mut e = k;
                while e < clean.len() && is_ident(clean[e]) {
                    e += 1;
                }
                if e == k || !clean[k].is_ascii_digit() || clean.get(e) != Some(&b')') {
                    continue;
                }
                let amp = skip_ws(&clean, e + 1);
                if clean.get(amp) != Some(&b'&') || clean.get(amp + 1) == Some(&b'&') {
                    continue;
                }
                let next = skip_ws(&clean, amp + 1);
                compares.push((at - 1, next, source[at..e].to_string()));
            }
        }
        compares.sort();
        let chosen: Vec<usize> = match stage {
            None => (0..compares.len()).collect(),
            Some(i) if i < compares.len() => vec![i],
            Some(_) => return None,
        };
        if stage.is_some() && chosen.is_empty() {
            return None;
        }
        // Names for the staged locals.
        let mut staged: Vec<(usize, String)> = vec![];
        let mut n = 1;
        for &i in &chosen {
            let mut nm = format!("c{n}");
            while !words(&clean, &nm, 0, clean.len()).is_empty() {
                n += 1;
                nm = format!("c{n}");
            }
            n += 1;
            staged.push((i, nm));
        }
        // Build: edits from the back.
        let mut edits: Vec<(usize, usize, String)> = vec![];
        let indent: String = {
            let line = source[..inner].rfind('\n').map_or(0, |p| p + 1);
            source[line..].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
        };
        let mut top = String::new();
        for (from, to, var, expr, ty) in &moves {
            match ty {
                Some(t) => edits.push((*from, *to, format!("{t} {var};"))),
                None => {
                    let line = source[..*from].rfind('\n').map_or(0, |p| p + 1);
                    let end = source[*to..].find('\n').map_or(*to, |p| *to + p + 1);
                    if source[line..*from].trim().is_empty() && source[*to..end].trim().is_empty() {
                        edits.push((line, end, String::new()));
                    } else {
                        edits.push((*from, *to, String::new()));
                    }
                }
            }
            top.push_str(&format!("\n{indent}{var} = {expr};"));
        }
        for (i, nm) in &staged {
            let (_, _, cmp) = &compares[*i];
            top.push_str(&format!("\n{indent}{nm} = {cmp};"));
        }
        edits.push((inner_open + 1, inner_open + 1, top));
        for (i, nm) in &staged {
            let (from, to, _) = &compares[*i];
            edits.push((*from, *to, format!("{nm} && ")));
        }
        if !staged.is_empty() {
            // Declare the staged locals first in the block that holds the inner loop.
            let mut depth = 0i32;
            let mut block = None;
            for i in (0..inner).rev() {
                match clean[i] {
                    b'}' => depth += 1,
                    b'{' => {
                        if depth == 0 {
                            block = Some(i);
                            break;
                        }
                        depth -= 1;
                    }
                    _ => {}
                }
            }
            let block = block?;
            let decls: String = staged.iter().map(|(_, nm)| format!("\n{indent}s32 {nm};")).collect();
            edits.push((block + 1, block + 1, decls));
        }
        edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut out = source.to_string();
        for (from, to, with) in edits {
            out.replace_range(from..to, &with);
        }
        return Some(out);
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    if !src.is_ascii() || src.len() > 200_000 {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |t: &str| {
        let c = cs(t);
        if c != source && !out.iter().any(|(_, x)| *x == c) {
            out.push((cs(FAMILY), c));
        }
    };
    let Some((dropped, unwrapped)) = unwrap_struct(&src, &name) else { return out };
    if let Some(d) = &dropped {
        push(d);
    }
    let Some((locals_src, locals)) = unwrapped else { return out };
    push(&locals_src);
    let inlined = inline_flags(&locals_src, &name, &locals).unwrap_or(locals_src);
    push(&inlined);
    if let Some(all) = reseat_loop_values(&inlined, &name, None) {
        let count = (0..8).take_while(|&i| reseat_loop_values(&inlined, &name, Some(i)).is_some()).count();
        for i in 0..count {
            if let Some(one) = reseat_loop_values(&inlined, &name, Some(i)) {
                push(&one);
            }
        }
        push(&all);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_spill_struct_locals.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "s32 probe();\nvoid build(s32, s32);\n\
void grid(void) {
    struct {
        volatile s32 p10[3]; s32 pad10;
        s32 p20[4];
        u8 padC[7], c7, padD[7], cf;
        u8 padG[6]; volatile u16 e6;
        s32 padJ; s32 fc;
    } locals;
#define sp10 locals.p10
#define spC7 locals.c7
#define spCF locals.cf
#define spE6 locals.e6
#define spFC locals.fc
    s32 i;
    s32 j;
    s32 t;
    spE6 = 40;
    i = 0;
    spFC = (s16) spE6 < 0xD;
    do {
        j = 0;
        t = i & 0xFFFF;
        {
        s32 x = t << 5;

        do {
        sp10[0] = x;
        spC7 = probe(x, 0, j);
        spCF = probe(x, 1, j);
        if ((spFC != 0) && ((t < 0x11U) & (j >= 0x18U))) {
            build(spC7, spCF);
        }
        j += 4;
        } while ((j & 0xFFFF) != 0x30);
        }
        i += 4;
    } while ((i & 0xFFFF) != 0x38);
}
";

    fn texts() -> Vec<String> {
        variants(&cs(BEFORE), &cs("grid")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn drops_volatile_from_members_first() {
        let t = texts();
        assert!(t[0].contains("s32 p10[3]; s32 pad10;") && !t[0].contains("volatile s32 p10"));
        assert!(t[0].contains("#define spC7 locals.c7"));
    }

    #[test]
    fn spill_tail_members_become_locals_in_member_order() {
        let t = texts();
        let l = &t[1];
        assert!(!l.contains("padC") && !l.contains("#define spC7") && !l.contains("#define spFC"));
        assert!(l.contains("#define sp10 locals.p10"));
        let order: Vec<usize> = ["u8 spC7;", "u8 spCF;", "u16 spE6;", "s32 spFC;"].iter().map(|d| l.find(d).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{l}");
        assert!(!l.contains("volatile"));
    }

    #[test]
    fn flag_is_written_at_its_one_use_in_the_loop() {
        let t = texts();
        let l = &t[2];
        assert!(!l.contains("spFC = "), "{l}");
        assert!(l.contains("if (((s16) spE6 < 0xD) && ((t < 0x11U) & (j >= 0x18U)))"), "{l}");
    }

    #[test]
    fn loop_values_move_into_the_inner_loop_with_the_compare_staged() {
        let t = texts();
        let last = t.last().unwrap();
        assert!(last.contains("s32 x;"), "{last}");
        let inner = last.rfind("do {\n").unwrap();
        let after = &last[inner..];
        assert!(after.contains("t = i & 0xFFFF;") && after.contains("x = t << 5;") && after.contains("c1 = t < 0x11U;"), "{last}");
        assert!(last.contains("(c1 && (j >= 0x18U))"), "{last}");
        assert!(last.contains("s32 c1;"));
        // The inner counter's reset stays in the outer loop.
        assert!(last[..inner].contains("j = 0;"));
    }

    #[test]
    fn leaves_a_struct_without_spill_tails_alone() {
        let src = cs("void f(void) {\n    struct { s32 a[4]; s32 b[4]; } locals;\n    locals.a[0] = 1;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
