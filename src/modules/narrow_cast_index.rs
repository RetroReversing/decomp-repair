//! Rust-only repairs: a mask that IDO reads differently from the narrowing cast it means.
//!
//! `mask_to_narrow_cast`: `(x) & 0xFFFF` written `(u16)x` (`& 0xFF`: `(u8)x`), a `(*__repair_homeN)` read in it
//! becoming the parameter it points to. Case: a 100-instruction IDO 7.1 N64 triangle test whose element address
//! `arg2 + ((*home3) & 0xFFFF) * 0x10` came out `addu $v0,$t7,$a2` where the target had `addu $v0,$a2,$t7`; every
//! staging, cast and operand order the permuter knew left that one swapped row. `(u16)arg3` matched (the home pointer
//! still has to exist: it is what stores `$a3`).
//!
//! `narrow_call_term_local`: a call argument holding `(X) & 0xFF`, where X calls a function, gets that byte in a
//! `u8` local declared just before the call; narrowing casts inside X (redundant under the mask when X is only sums
//! and differences) and `& 0xFF` masks on `u8` parameters (no-ops) go too. Case: a 100-instruction IDO 7.1 N64 draw
//! call `f(arg1 + ((6 - (u8)(g(&s) % 6)) & 0xFF) * 8, ...)` whose `addu` had its operands swapped; only
//! `u8 k = 6 - g(&s) % 6; f(arg1 + k * 8, ...);` put the `lbu` of `arg1` in the target's register.
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_cast_index",
    families: &["mask_to_narrow_cast", "narrow_call_term_local"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 12;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The mask at `at` (`&` index): its width (16 or 8) and the end index of the constant, if it is `& 0xFFFF`/`& 0xFF`.
fn mask_at(s: &[char], at: usize) -> Option<(u32, usize)> {
    if s.get(at + 1) == Some(&'&') || (at > 0 && s[at - 1] == '&') {
        return None;
    }
    let mut i = at + 1;
    while i < s.len() && s[i] == ' ' {
        i += 1;
    }
    let rest: String = s[i..s.len().min(i + 6)].iter().collect::<String>().to_ascii_lowercase();
    let (width, len) = if rest.starts_with("0xffff") { (16, 6) } else if rest.starts_with("0xff") { (8, 4) } else { return None };
    let mut end = i + len;
    if end < s.len() && (s[end] == 'u' || s[end] == 'U') {
        end += 1;
    }
    if end < s.len() && is_ident(s[end]) {
        return None;
    }
    Some((width, end))
}

/// Start of the operand that ends just before `at` (a parenthesised group or an identifier), skipping spaces.
fn left_operand(s: &[char], at: usize) -> Option<usize> {
    let mut e = at;
    while e > 0 && s[e - 1] == ' ' {
        e -= 1;
    }
    if e == 0 {
        return None;
    }
    let mut b;
    if s[e - 1] == ')' {
        let mut depth = 0i32;
        b = e;
        loop {
            if b == 0 {
                return None;
            }
            b -= 1;
            match s[b] {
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
        if b > 0 && is_ident(s[b - 1]) {
            return None; // a call's result: leave it
        }
    } else if is_ident(s[e - 1]) {
        b = e;
        while b > 0 && is_ident(s[b - 1]) {
            b -= 1;
        }
        if s[b].is_ascii_digit() || (b > 0 && matches!(s[b - 1], '.' | '>' | '*' | ')' | ']')) {
            return None;
        }
    } else {
        return None;
    }
    // A unary or cast operand would bind tighter than the mask: only binary contexts are safe.
    Some(b)
}

/// Start of the identifier `B` in `B + (...(` ending at `b`, when it is not already cast.
fn byte_base(s: &[char], b: usize) -> Option<usize> {
    let mut i = b;
    while i > 0 && (s[i - 1] == '(' || s[i - 1] == ' ') {
        i -= 1;
    }
    if i == 0 || s[i - 1] != '+' {
        return None;
    }
    i -= 1;
    while i > 0 && s[i - 1] == ' ' {
        i -= 1;
    }
    let e = i;
    while i > 0 && is_ident(s[i - 1]) {
        i -= 1;
    }
    if i == e || s[i].is_ascii_digit() {
        return None;
    }
    let mut k = i;
    while k > 0 && s[k - 1] == ' ' {
        k -= 1;
    }
    (k > 0 && matches!(s[k - 1], '=' | '(' | ',')).then_some(i)
}

/// `int *H = &P;` pairs of the source.
fn homes(src: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in src.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("int *") {
            if let Some((h, p)) = rest.split_once('=') {
                let (h, p) = (h.trim(), p.trim().trim_end_matches(';').trim());
                if let Some(p) = p.strip_prefix('&') {
                    if h.starts_with("__repair_home") && p.chars().all(is_ident) {
                        out.push((h.to_string(), p.to_string()));
                    }
                }
            }
        }
    }
    out
}

fn resolve_homes(x: &str, homes: &[(String, String)]) -> String {
    let mut x = x.to_string();
    for (h, p) in homes {
        x = x.replace(&format!("(*{h})"), p).replace(&format!("*{h}"), p);
    }
    x
}

fn narrow_type(width: u32) -> &'static str {
    if width == 16 { "u16" } else { "u8" }
}

pub fn mask_to_narrow_cast(source: &str) -> Vec<(String, String)> {
    let s: Vec<char> = source.chars().collect();
    let hs = homes(source);
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for at in 0..s.len() {
        if s[at] != '&' {
            continue;
        }
        let Some((width, end)) = mask_at(&s, at) else { continue };
        let Some(b) = left_operand(&s, at) else { continue };
        let operand: String = s[b..at].iter().collect::<String>().trim_end().to_string();
        let mut inner = resolve_homes(&operand, &hs);
        if inner.starts_with('(') && inner.ends_with(')') && inner[1..inner.len() - 1].chars().all(is_ident) {
            inner = inner[1..inner.len() - 1].to_string();
        }
        let wrapped = if inner.chars().all(is_ident) || inner.starts_with('(') { inner } else { format!("({inner})") };
        edits.push((b, end, format!("({}){}", narrow_type(width), wrapped)));
    }
    let apply = |chosen: &[&(usize, usize, String)]| -> String {
        let mut out = String::new();
        let mut last = 0;
        for (b, e, r) in chosen {
            out.extend(&s[last..*b]);
            out.push_str(r);
            last = *e;
        }
        out.extend(&s[last..]);
        out
    };
    let mut out = vec![];
    for e in edits.iter().take(LIMIT) {
        let child = apply(&[e]);
        // The same index added to an integer base: the target's `addu base,index` came only with a byte-pointer base.
        if let Some(at) = byte_base(&s, e.0) {
            let mut based: String = s[..at].iter().collect();
            based.push_str("(char *)");
            based.extend(child.chars().skip(at));
            out.push(("mask_to_narrow_cast".to_string(), based));
        }
        out.push(("mask_to_narrow_cast".to_string(), child));
    }
    if edits.len() > 1 {
        // Nested masks overlap: keep only the outermost ones for the all-at-once child.
        let mut chosen: Vec<&(usize, usize, String)> = vec![];
        for e in &edits {
            chosen.retain(|c: &&(usize, usize, String)| !(e.0 <= c.0 && c.1 <= e.1));
            if !chosen.iter().any(|c| c.0 <= e.0 && e.1 <= c.1) {
                chosen.push(e);
            }
        }
        chosen.sort_by_key(|c| c.0);
        out.push(("mask_to_narrow_cast".to_string(), apply(&chosen)));
    }
    out
}

/// Names of the function's `u8` parameters.
fn u8_params(source: &str) -> Vec<String> {
    let mut out = vec![];
    for line in source.lines() {
        if line.starts_with(' ') || line.starts_with('\t') || !line.contains('(') || line.trim_end().ends_with(';') {
            continue;
        }
        let Some(open) = line.find('(') else { continue };
        let Some(close) = line.rfind(')') else { continue };
        if close <= open {
            continue;
        }
        for p in line[open + 1..close].split(',') {
            let p = p.trim();
            for ty in ["u8 ", "unsigned char "] {
                if let Some(n) = p.strip_prefix(ty) {
                    if n.trim().chars().all(is_ident) {
                        out.push(n.trim().to_string());
                    }
                }
            }
        }
    }
    out
}

fn strip_param_masks(stmt: &str, params: &[String]) -> String {
    let mut x = stmt.to_string();
    loop {
        let before = x.clone();
        for p in params {
            for m in ["0xFFu", "0xFFU", "0xFF", "0xffu", "0xff"] {
                x = x.replace(&format!("({p} & {m})"), p);
            }
        }
        if x == before {
            return x;
        }
    }
}

/// X without `(unsigned char)`/`(u8)` casts, when X's top level only adds, subtracts and multiplies (where the low
/// byte does not depend on the casts).
fn strip_byte_casts(x: &str) -> Option<String> {
    let mut depth = 0;
    for c in x.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '/' | '%' | '>' | '<' | '?' | '=' | '!' if depth == 0 => return None,
            _ => {}
        }
    }
    let y = x.replace("(unsigned char) ", "").replace("(unsigned char)", "").replace("(u8) ", "").replace("(u8)", "");
    (y != x).then_some(y)
}

pub fn narrow_call_term_local(source: &str) -> Vec<(String, String)> {
    let params = u8_params(source);
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    let mut out = vec![];
    for (li, line) in lines.iter().enumerate() {
        let t = line.trim();
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let callee: String = t.chars().take_while(|c| is_ident(*c)).collect();
        if callee.is_empty() || !t[callee.len()..].starts_with('(') || !t.ends_with(");") || ["if", "while", "for", "switch", "return"].contains(&callee.as_str()) {
            continue;
        }
        let s: Vec<char> = t.chars().collect();
        for at in 0..s.len() {
            if s[at] != '&' {
                continue;
            }
            let Some((8, end)) = mask_at(&s, at) else { continue };
            let Some(b) = left_operand(&s, at) else { continue };
            if s[b] != '(' {
                continue;
            }
            let operand: String = s[b..at].iter().collect::<String>().trim_end().to_string();
            let group = operand[1..operand.len() - 1].trim().to_string();
            let has_call = group.char_indices().any(|(i, c)| c == '(' && i > 0 && is_ident(group[..i].chars().last().unwrap()));
            if !has_call {
                continue;
            }
            let name = "narrow_term";
            if source.contains(name) {
                continue;
            }
            let rest: String = s[..b].iter().chain(name.chars().collect::<Vec<_>>().iter()).chain(s[end..].iter()).collect();
            let mut forms = vec![(group.clone(), rest.clone())];
            if let Some(g) = strip_byte_casts(&group) {
                forms.push((g, rest.clone()));
            }
            let masked = strip_param_masks(&rest, &params);
            if masked != rest {
                for (g, _) in forms.clone() {
                    forms.push((g, masked.clone()));
                }
            }
            for (g, stmt) in forms {
                let block = format!("{indent}{{\n{indent}    u8 {name} = {g};\n{indent}    {stmt}\n{indent}}}\n");
                let child: String = lines[..li].concat() + &block + &lines[li + 1..].concat();
                out.push(("narrow_call_term_local".to_string(), child));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(String, Vec<char>)> {
    let src: String = source.iter().collect();
    mask_to_narrow_cast(&src)
        .into_iter()
        .chain(narrow_call_term_local(&src))
        .map(|(f, t)| (f, t.chars().collect()))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_cast_index.variants" => Some(list(&variants(&text(a[0]), &text(a.get(1).copied().unwrap_or(""))), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_halfword_mask_as_a_cast_of_the_homed_parameter() {
        let src = "s32 f(s32 arg2, s32 arg3) {\nint *__repair_home3 = &arg3;\n    void *p;\n    p = arg2 + (((*__repair_home3) & 0xFFFF) * 0x10);\n    return *(s16 *)p;\n}\n";
        let got = mask_to_narrow_cast(src);
        assert!(got.iter().any(|(_, t)| t.contains("p = (char *)arg2 + (((u16)arg3) * 0x10);") && t.contains("int *__repair_home3 = &arg3;")), "{got:?}");
    }

    #[test]
    fn leaves_call_results_and_logical_ands_alone() {
        let src = "s32 f(s32 a) {\n    return g(a) & 0xFF && a & 0xFFFFF;\n}\n";
        assert!(mask_to_narrow_cast(src).is_empty());
    }

    #[test]
    fn hoists_a_masked_call_term_into_a_byte_local() {
        let src = "void f(s32 arg0, u8 arg1, u8 arg2) {\n    s32 sp20;\n    h((((arg1 & 0xFFu) & 0xFFu) & 0xFFu) + (((6 - ((unsigned char) (g(&sp20) % 6))) & 0xFF) * 8), arg2 + 8, &sp20);\n}\n";
        let got = narrow_call_term_local(src);
        assert!(got.iter().any(|(_, t)| t.contains("u8 narrow_term = 6 - ((g(&sp20) % 6));") && t.contains("h(arg1 + ((narrow_term) * 8), arg2 + 8, &sp20);")), "{got:?}");
    }

    #[test]
    fn keeps_casts_under_a_division() {
        assert!(strip_byte_casts("6 / (u8)(x)").is_none());
    }
}
