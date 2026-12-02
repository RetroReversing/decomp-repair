//! Two rewrites from a header byte-swapper (SN64 GCC 2.8.1, a 400-instruction loader that swaps every word of a
//! header and three record tables in place, 3655 -> 1420 -> .. -> 665 -> 0):
//!
//! - `inplace_swap_batch_temps`: a run of in-place conversions `LV = F(LV);` (three or more, usually a macro body
//!   repeated in several loops) read one field, convert it and store it back, so each load waits for the store before
//!   it (the scheduler cannot move a load past a store through another pointer it cannot tell apart). Written as one
//!   block that converts every field into a temporary first and stores them all afterwards (`{ t0 = F(LV0); ..
//!   LV0 = t0; .. }`), with the temporaries declared once at function scope so every loop that expands the macro
//!   shares the same pseudos: the target's loads all come first, then the stores.
//! - `volatile_reread_direct_store`: `v = F(v); LV = v; .. v = *(volatile T *)(ADDR); .. use(v)`, a value stored to a
//!   field and re-read through a volatile cast to force the reload the target shows. Written as the direct store
//!   `LV = F(v);` with the later uses reading the field itself (`use(LV)`): the plain re-read gives the same load
//!   without the volatile access's ordering barrier, and drops the copy `v` would otherwise keep in a register.
//!   Hypothesis (not checked in the compiler source): the volatile read is a scheduling barrier for the loads around it.
use super::RustRepairMeta;

const BATCH: &str = "inplace_swap_batch_temps";
const REREAD: &str = "volatile_reread_direct_store";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "swap_temp_batch",
    families: &[BATCH, REREAD],
    needs: &["source", "name"],
    order: 172,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident_at(s: &str) -> Option<&str> {
    let mut it = s.char_indices();
    match it.next() {
        Some((_, c)) if is_ident_start(c) => {}
        _ => return None,
    }
    let end = s.char_indices().find(|(_, c)| !is_ident(*c)).map(|(i, _)| i).unwrap_or(s.len());
    Some(&s[..end])
}

/// Index of the `)` closing the `(` at `open` (byte offsets, ASCII source).
fn close_paren(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Every whole-word occurrence of `word` in `s` (byte offsets).
fn word_hits(s: &str, word: &str) -> Vec<usize> {
    let bytes = s.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = s[from..].find(word) {
        let at = from + i;
        let before = at == 0 || !is_ident(bytes[at - 1] as char);
        let after = at + word.len() >= s.len() || !is_ident(bytes[at + word.len()] as char);
        if before && after {
            out.push(at);
        }
        from = at + word.len();
    }
    out
}

fn has_word(s: &str, word: &str) -> bool {
    !word_hits(s, word).is_empty()
}

/// `LV = F(LV);` (with an optional macro continuation): `(indent, lv, f, continued)`.
fn inplace(line: &str) -> Option<(String, String, String, bool)> {
    let mut body = line.trim_end();
    let continued = body.ends_with('\\');
    if continued {
        body = body[..body.len() - 1].trim_end();
    }
    let indent: String = body.chars().take_while(|c| c.is_whitespace()).collect();
    let rest = body.trim_start();
    let rest = rest.strip_suffix(';')?.trim_end();
    let eq = rest.find('=')?;
    if rest[eq + 1..].starts_with('=') || eq == 0 {
        return None;
    }
    let left = rest[..eq].trim();
    let right = rest[eq + 1..].trim();
    if matches!(left.chars().last(), Some('+' | '-' | '*' | '/' | '|' | '&' | '^' | '<' | '>' | '!' | '%')) {
        return None;
    }
    // the lvalue is memory, not a plain local
    if ident_at(left).map(|w| w.len() == left.len()).unwrap_or(false) {
        return None;
    }
    let f = ident_at(right)?;
    let after = right[f.len()..].trim_start();
    if !after.starts_with('(') {
        return None;
    }
    let open = right.len() - after.len();
    let closing = close_paren(right, open)?;
    if closing != right.len() - 1 {
        return None;
    }
    let inner = right[open + 1..closing].trim();
    let squash = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    if squash(inner) != squash(left) {
        return None;
    }
    Some((indent, left.to_string(), f.to_string(), continued))
}

/// Temporaries named `{prefix}0..` that no word of the source uses yet.
fn temp_names(source: &str, count: usize) -> Vec<String> {
    for prefix in ["r", "t", "sw", "swap_t"] {
        let names: Vec<String> = (0..count).map(|i| format!("{prefix}{i}")).collect();
        if names.iter().all(|n| !has_word(source, n)) {
            return names;
        }
    }
    (0..count).map(|i| format!("swap_tmp_{i}")).collect()
}

const TYPE_WORDS: &[&str] = &[
    "u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "f32", "f64", "int", "char", "short", "long", "float",
    "double", "void", "unsigned", "signed", "const", "volatile", "struct", "union", "register", "static", "enum",
];

fn is_declaration(line: &str) -> bool {
    let t = line.trim_start();
    let Some(first) = ident_at(t) else { return false };
    let rest = t[first.len()..].trim_start();
    let typeish = TYPE_WORDS.contains(&first) || first.ends_with("_t") || first.chars().next().unwrap().is_ascii_uppercase();
    typeish && (rest.starts_with('*') || rest.chars().next().map(is_ident_start).unwrap_or(false)) && t.trim_end().ends_with(';')
}

/// The line index of the function's opening `{` and the index of the first line after its leading declarations.
fn function_top(lines: &[String], name: &str) -> Option<(usize, usize)> {
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with(' ') || line.starts_with('\t') || line.starts_with('#') {
            continue;
        }
        let Some(at) = word_hits(line, name).into_iter().next() else { continue };
        if !line[at + name.len()..].trim_start().starts_with('(') || line.trim_end().ends_with(';') {
            continue;
        }
        let open = (i..lines.len().min(i + 4)).find(|&j| lines[j].trim_end().ends_with('{'))?;
        let mut end = open + 1;
        while end < lines.len() && is_declaration(&lines[end]) {
            end += 1;
        }
        return Some((open, end));
    }
    None
}

fn join(lines: &[String], trailing: bool) -> Text {
    let mut out = lines.join("\n");
    if trailing {
        out.push('\n');
    }
    out.chars().collect()
}

fn batch_variants(source: &str, name: &str) -> Vec<(Text, Text)> {
    let lines: Vec<String> = source.lines().map(str::to_string).collect();
    let trailing = source.ends_with('\n');
    let Some((open, decl_end)) = function_top(&lines, name) else { return vec![] };
    // runs of three or more in-place conversions
    let mut runs: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while i < lines.len() {
        let mut j = i;
        while j < lines.len() && inplace(&lines[j]).is_some() {
            j += 1;
        }
        if j - i >= 3 {
            runs.push((i, j));
            i = j;
        } else {
            i += 1;
        }
    }
    if runs.is_empty() {
        return vec![];
    }
    // each run alone (one macro of several may be the in-place one the target kept), then all of them
    let mut choices: Vec<Vec<(usize, usize)>> = runs.iter().map(|r| vec![*r]).collect();
    if runs.len() > 1 {
        choices.push(runs.clone());
    }
    let mut output = vec![];
    for chosen in choices {
        for text in batch_children(&lines, &chosen, source, open, decl_end, trailing) {
            if !output.iter().any(|(_, t): &(Text, Text)| *t == text) {
                output.push((BATCH.chars().collect(), text));
            }
        }
    }
    output
}

fn batch_children(lines: &[String], runs: &[(usize, usize)], source: &str, open: usize, decl_end: usize, trailing: bool) -> Vec<Text> {
    let widest = runs.iter().map(|(a, b)| b - a).max().unwrap();
    let names = temp_names(source, widest);
    let mut rewritten = lines.to_vec();
    for &(start, end) in runs.iter().rev() {
        let parts: Vec<_> = (start..end).map(|k| inplace(&lines[k]).unwrap()).collect();
        let macro_body = parts.iter().any(|p| p.3);
        let last_continued = parts.last().unwrap().3;
        let indent = parts[0].0.clone();
        let cont = |s: String| if macro_body { format!("{s} \\") } else { s };
        let mut block = vec![];
        // a macro whose `#define` line ends the previous line opens the block there
        let opens_define = macro_body && start > 0 && lines[start - 1].trim_start().starts_with("#define")
            && lines[start - 1].trim_end().ends_with('\\');
        if !opens_define {
            block.push(cont(format!("{indent}{{")));
        }
        for (k, p) in parts.iter().enumerate() {
            block.push(cont(format!("{indent}{} = {}({});", names[k], p.2, p.1)));
        }
        for (k, p) in parts.iter().enumerate() {
            block.push(cont(format!("{indent}{} = {};", p.1, names[k])));
        }
        let closing = format!("{indent}}}");
        block.push(if last_continued { format!("{closing} \\") } else { closing });
        rewritten.splice(start..end, block);
        if opens_define {
            let define = rewritten[start - 1].trim_end().trim_end_matches('\\').trim_end().to_string();
            rewritten[start - 1] = format!("{define} {{ \\");
        }
    }
    // the runs are above the function (a macro) or inside it: the declaration goes in at the function's top either
    // way, after its declarations (the pseudo order the target's allocation shows) or first
    let declaration = format!("    u32 {};", names.join(", "));
    let shift = rewritten.len() - lines.len();
    let (open, decl_end) = if runs[0].0 < open { (open + shift, decl_end + shift) } else { (open, decl_end) };
    let mut output = vec![];
    for at in [decl_end, open + 1] {
        let mut child = rewritten.clone();
        child.insert(at, declaration.clone());
        output.push(join(&child, trailing));
    }
    output
}

/// `v = *(volatile T *)(..);`: `(indent, v)`.
fn volatile_reload(line: &str) -> Option<String> {
    let t = line.trim();
    let v = ident_at(t)?;
    let rest = t[v.len()..].trim_start().strip_prefix('=')?.trim_start();
    let rest = rest.strip_prefix('*')?.trim_start().strip_prefix('(')?.trim_start();
    if !rest.starts_with("volatile") || !t.ends_with(';') {
        return None;
    }
    Some(v.to_string())
}

/// `LV = v;` with `LV` memory: `LV`.
fn store_of(line: &str, v: &str) -> Option<String> {
    let t = line.trim().strip_suffix(';')?.trim_end();
    let eq = t.find('=')?;
    if t[eq + 1..].starts_with('=') {
        return None;
    }
    let (left, right) = (t[..eq].trim(), t[eq + 1..].trim());
    if right != v || left.is_empty() || ident_at(left).map(|w| w.len() == left.len()).unwrap_or(false) {
        return None;
    }
    if matches!(left.chars().last(), Some('+' | '-' | '*' | '/' | '|' | '&' | '^' | '<' | '>' | '!' | '%')) {
        return None;
    }
    Some(left.to_string())
}

/// `v = E;`: `E`.
fn set_of(line: &str, v: &str) -> Option<String> {
    let t = line.trim().strip_suffix(';')?.trim_end();
    let rest = t.strip_prefix(v)?.trim_start().strip_prefix('=')?;
    if rest.starts_with('=') {
        return None;
    }
    Some(rest.trim().to_string())
}

fn reread_variants(source: &str) -> Vec<(Text, Text)> {
    let lines: Vec<String> = source.lines().map(str::to_string).collect();
    let trailing = source.ends_with('\n');
    let mut output = vec![];
    for (at, line) in lines.iter().enumerate() {
        let Some(v) = volatile_reload(line) else { continue };
        // the store of `v` above it, and the set of `v` just before that store
        let Some(store) = (0..at).rev().find(|&k| store_of(&lines[k], &v).is_some()) else { continue };
        let field = store_of(&lines[store], &v).unwrap();
        if (store + 1..at).any(|k| set_of(&lines[k], &v).is_some()) {
            continue;
        }
        let set = (0..store).rev().find(|&k| !lines[k].trim().is_empty()).filter(|&k| set_of(&lines[k], &v).is_some());
        // later uses read the field until `v` is set again or the function ends
        let mut uses_end = at + 1;
        while uses_end < lines.len() && set_of(&lines[uses_end], &v).is_none() && !lines[uses_end].starts_with('}') {
            uses_end += 1;
        }
        let mut replaced = lines.clone();
        let mut used = false;
        for k in at + 1..uses_end {
            let mut text = replaced[k].clone();
            for hit in word_hits(&text, &v).into_iter().rev() {
                text.replace_range(hit..hit + v.len(), &field);
                used = true;
            }
            replaced[k] = text;
        }
        if !used {
            continue;
        }
        let mut merged = replaced.clone();
        merged.remove(at);
        if let Some(s) = set {
            let indent: String = lines[store].chars().take_while(|c| c.is_whitespace()).collect();
            let value = set_of(&lines[s], &v).unwrap();
            merged[store] = format!("{indent}{field} = {value};");
            merged.remove(s);
            output.push((REREAD.chars().collect(), join(&merged, trailing)));
        }
        let mut plain = replaced;
        plain.remove(at);
        output.push((REREAD.chars().collect(), join(&plain, trailing)));
    }
    output
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let source: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut output = batch_variants(&source, &name);
    output.extend(reread_variants(&source));
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "swap_temp_batch.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<(String, String)> {
        let chars: Vec<char> = source.chars().collect();
        let name: Vec<char> = "f".chars().collect();
        variants(&chars, &name).into_iter().map(|(a, b)| (a.iter().collect(), b.iter().collect())).collect()
    }

    const MACRO: &str = "#define ROW(p) \\\n    I(p,-8) = SWAP_S(I(p,-8)); \\\n    W(p,-4) = SWAP_U(W(p,-4)); \\\n    I(p,0) = SWAP_S(I(p,0));\n\nvoid f(u8 *h) {\n    u32 n, i;\n    u8 *p;\n    for (i = 0; i < n; i++) {\n        ROW((p + 8))\n        p += 0x58;\n    }\n}\n";

    #[test]
    fn batch_macro_body() {
        let out = run(MACRO);
        let batch: Vec<_> = out.iter().filter(|(f, _)| f == BATCH).collect();
        assert_eq!(batch.len(), 2);
        let child = &batch[0].1;
        assert!(child.contains("#define ROW(p) { \\\n    r0 = SWAP_S(I(p,-8)); \\\n    r1 = SWAP_U(W(p,-4)); \\\n    r2 = SWAP_S(I(p,0)); \\\n    I(p,-8) = r0; \\\n    W(p,-4) = r1; \\\n    I(p,0) = r2; \\\n    }\n"), "{child}");
        assert!(child.contains("    u8 *p;\n    u32 r0, r1, r2;\n    for"), "{child}");
        assert!(batch[1].1.contains("void f(u8 *h) {\n    u32 r0, r1, r2;\n    u32 n, i;"));
    }

    #[test]
    fn batch_each_macro_alone_then_all() {
        let two = MACRO.replace("\n\nvoid", "\n#define ROW2(p) \\\n    I(p,0) = SWAP_S(I(p,0)); \\\n    I(p,4) = SWAP_S(I(p,4)); \\\n    I(p,8) = SWAP_S(I(p,8));\n\nvoid");
        let batch: Vec<_> = run(&two).into_iter().filter(|(f, _)| f == BATCH).collect();
        assert_eq!(batch.len(), 6);
        assert!(batch[0].1.contains("#define ROW(p) { \\") && batch[0].1.contains("#define ROW2(p) \\\n    I(p,0) = SWAP_S(I(p,0));"));
        assert!(batch[2].1.contains("#define ROW(p) \\\n") && batch[2].1.contains("#define ROW2(p) { \\"));
        assert!(batch[4].1.contains("#define ROW(p) { \\") && batch[4].1.contains("#define ROW2(p) { \\"));
    }

    #[test]
    fn batch_needs_three_in_place_stores() {
        let source = "void f(u8 *h) {\n    u32 a;\n    W(h,0) = SWAP(W(h,0));\n    W(h,4) = SWAP(W(h,8));\n    W(h,8) = SWAP(W(h,8));\n}\n";
        assert!(run(source).iter().all(|(f, _)| f != BATCH));
    }

    #[test]
    fn reread_becomes_direct_store() {
        let source = "void f(u8 *h) {\n    u32 w4 = W(h,4);\n    u8 *a;\n    w4 = SWAP_U(w4);\n    W(h,4) = w4;\n    n0 = 1;\n    w4 = *(volatile u32 *)(h + 4);\n    a = h + (w4 << 5);\n}\n";
        let out = run(source);
        let reread: Vec<_> = out.iter().filter(|(f, _)| f == REREAD).map(|(_, t)| t.clone()).collect();
        assert_eq!(reread.len(), 2);
        assert_eq!(reread[0], "void f(u8 *h) {\n    u32 w4 = W(h,4);\n    u8 *a;\n    W(h,4) = SWAP_U(w4);\n    n0 = 1;\n    a = h + (W(h,4) << 5);\n}\n");
        assert!(reread[1].contains("    w4 = SWAP_U(w4);\n    W(h,4) = w4;\n    n0 = 1;\n    a = h + (W(h,4) << 5);"));
    }

    #[test]
    fn reread_needs_a_later_use() {
        let source = "void f(u8 *h) {\n    u32 w4;\n    W(h,4) = w4;\n    w4 = *(volatile u32 *)(h + 4);\n}\n";
        assert!(run(source).is_empty());
    }
}
