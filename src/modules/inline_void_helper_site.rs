//! inline_void_helper_site: one call of a `static inline void` helper written out as the helper's statements, its
//! parameters replaced by the call's arguments.
//!
//! GCC 2.7.2 computes an inlined call's arguments before the body, so a memory read passed as an argument happens before
//! the helper's first store; the source that the target came from had it where the parameter is used. Writing the
//! argument there moves the read past the helper's earlier stores, so it is offered for a read at an offset from a symbol only
//! when nothing but stores to other named globals comes before it, the target makes each of them after that read and
//! its words put each outside the four bytes read, or
//! for an argument that no
//! store can change (a literal, or a local whose address is never taken). Case: KMC GCC 2.7.2 `-O2`, 40 -> 0.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 82,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "inline_void_helper_site";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn found(pattern: &str, text: &str) -> bool {
    re(pattern).search(&cs(text), 0).is_some()
}

/// The `n`th group of every match of `pattern` in `text`.
fn all(pattern: &str, text: &str, n: usize) -> Vec<String> {
    let t = cs(text);
    re_m(pattern).find_all(&t).iter().map(|m| st(group(&t, m, n))).collect()
}

/// The pieces of `text` between its top-level `at` characters.
fn split(text: &str, at: char) -> Vec<String> {
    let (mut parts, mut depth, mut part) = (vec![], 0i32, String::new());
    for c in text.chars() {
        depth += (c == '(' || c == '[' || c == '{') as i32 - (c == ')' || c == ']' || c == '}') as i32;
        if c == at && depth == 0 {
            parts.push(std::mem::take(&mut part));
        } else {
            part.push(c);
        }
    }
    parts.push(part);
    parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// The address `line`'s `%lo(symbol)` operand names, from the listing's own words: the low half is in that line's
/// word, the high half in the nearest `lui %hi(symbol)` before it. `None` without the words.
fn address(code: &[&str], at: usize, symbol: &str) -> Option<i64> {
    let immediate = |line: &str| {
        let word = all(r"/\*\s*[0-9A-Fa-f]+\s+[0-9A-Fa-f]{8}\s+([0-9A-Fa-f]{8})\s*\*/", line, 1).pop()?;
        u32::from_str_radix(&word, 16).ok().map(|w| (w & 0xFFFF) as i64)
    };
    let high = format!(r"\blui\s+\$\w+,\s*%hi\({}\)", symbol.replace('+', r"\+"));
    let upper = (0..at).rev().find(|&j| found(&high, code[j]))?;
    let low = immediate(code[at])?;
    Some((immediate(code[upper])? << 16) + low - if low >= 0x8000 { 0x10000 } else { 0 })
}

/// Whether the target loads a word from a symbol, then writes each of `globals`, then stores that word at offset `at`,
/// and none of those writes (their width is the store's own) touches the four bytes read. Two names can be one address
/// (a split symbol inside a record), so the addresses come from the listing's words. `globals` are the names the C
/// uses, which the listing has too (the app writes them there, repair_asm).
fn read_and_global_stores_are_apart(asm: &str, at: u64, globals: &[String]) -> bool {
    let raw: Vec<&str> = asm.lines().collect();
    let code: Vec<&str> = raw.iter().map(|l| l.rsplit_once("*/").map_or(*l, |(_, code)| code).trim()).collect();
    code.iter().enumerate().any(|(i, line)| {
        let Some(stored) = all(r"^sw\s+(\$\w+),\s*(?:0x[0-9A-Fa-f]+|\d+)\(\$\w+\)$", line, 1).pop() else { return false };
        if all(r",\s*(0x[0-9A-Fa-f]+|\d+)\(", line, 1).pop().and_then(|n| number(&n)) != Some(at) {
            return false;
        }
        let load = format!(r"^lw\s+\{stored},\s*%lo\(");
        let Some(j) = (i.saturating_sub(8)..i).rev().find(|&j| found(&load, code[j])) else { return false };
        let Some(read) = all(r"%lo\(([^)]*)\)", code[j], 1).pop() else { return false };
        let Some(read) = address(&raw, j, &read) else { return false };
        globals.iter().all(|global| {
            (j + 1..i).any(|k| {
                let store = format!(r"^s([bhw])\s+\$\w+,\s*%lo\({}\)", global);
                let Some(width) = all(&store, code[k], 1).pop() else { return false };
                let width = match width.as_str() { "b" => 1, "h" => 2, _ => 4 };
                address(&raw, k, global).is_some_and(|write| write + width <= read || read + 4 <= write)
            })
        })
    })
}

fn number(n: &str) -> Option<u64> {
    match n.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => n.parse().ok(),
    }
}

/// Whether writing `arg` for a parameter of type `kind` keeps the value the call passed: anything but a named local, or a
/// local declared with that type (a narrower integer also reads the same as an `s32`).
fn converts_nothing(arg: &str, kind: &str, caller: &str) -> bool {
    if !found(&format!(r"^{IDENT}$"), arg) {
        return true;
    }
    let plain = |t: &str| {
        let t: String = t.split_whitespace().filter(|w| !matches!(*w, "const" | "register" | "volatile")).collect();
        if t == "int" { "s32".to_string() } else { t }
    };
    let declared = format!(r"(?<![\w.>])((?:(?:const|volatile|unsigned|signed|struct|register)[ \t]+)*(?!return\b|else\b)[A-Za-z_]\w*(?:[ \t]*\*+[ \t]*|[ \t]+)){arg}[ \t]*[;=,)]");
    all(&declared, caller, 1).first().is_some_and(|local| {
        let (local, kind) = (plain(local), plain(kind));
        local == kind || kind == "s32" && ["s8", "u8", "s16", "u16"].contains(&local.as_str())
    })
}
/// The argument is the same wherever it is evaluated: a small literal, or a local of the caller nobody points at.
fn fixed(arg: &str, caller: &str) -> bool {
    if found(r"^(?:0x[0-7]?[0-9A-Fa-f]|[0-9]{1,2}|1[01][0-9]|12[0-7])$", arg) {
        return true;
    }
    found(&format!(r"^{IDENT}$"), arg)
        && found(&format!(r"(?<![\w.>])(?!return\b|else\b)[A-Za-z_]\w*[ \t*]+{arg}[ \t]*[;=,)]"), caller)
        && !found(&format!(r"(?<![\w)\]&])(?&)[ \t]*{arg}\b"), caller)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let listing = st(asm);
    let caller = st(&part.clean[part.opening..part.end]);
    let head_of_caller = st(&part.clean[..part.opening]);
    let caller_line = head_of_caller.rfind('\n').map_or(0, |i| i + 1);
    let caller = format!("{}{}", &head_of_caller[caller_line..], caller);
    let helper = re_m(&format!(r"^[ \t]*(?:inline[ \t]+static|static[ \t]+inline)[ \t]+void[ \t]+({IDENT})\s*\(([^()]*)\)\s*\{{"));
    let top = &part.clean[..part.opening];
    let mut out: Vec<(Text, Text)> = vec![];
    for h in helper.find_all(top) {
        let hname = st(group(top, &h, 1));
        let open = h[1].unwrap() - 1;
        let Some(stop) = close(&part.clean, open, '{', '}') else { continue };
        let body = st(&part.clean[open + 1..stop - 1]);
        // (strings are blanked in the clean text: a body with one is left alone)
        if body != st(&source[open + 1..stop - 1])
            || found(r"\b(?:return|goto|case|default|static|for|while|do|switch|if|else)\b|[{}#]", &body)
            || found(r"(?m)^[ \t]*[A-Za-z_]\w*(?:[ \t]*\*+[ \t]*|[ \t]+)[A-Za-z_]\w*[ \t]*(?:=|;|\[)", &body)
        {
            continue;
        }
        let params: Vec<(String, String)> = split(&st(group(top, &h, 2)), ',')
            .iter()
            .filter(|p| p.as_str() != "void")
            .filter_map(|p| {
                let param = all(&format!(r"({IDENT})$"), p, 1).pop()?;
                Some((p[..p.len() - param.len()].trim().to_string(), param))
            })
            .collect();
        if params.iter().any(|(_, p)| found(&format!(r"(?<![\w.>]){p}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--|(?<![\w)\]&])(?&))\s*{p}\b"), &body)) {
            continue;
        }
        // a local of the caller would capture a global the body names
        let names = all(r"(?<![\w.>])([A-Za-z_]\w*)", &body, 1);
        if names.iter().any(|n| !params.iter().any(|(_, p)| p == n) && found(&format!(r"(?<![\w.>])(?!return\b|else\b)[A-Za-z_]\w*[ \t*]+{n}[ \t]*[;=,\[]"), &caller)) {
            continue;
        }
        let statements = split(&body, ';');
        let call = re_m(&format!(r"^([ \t]*){hname}[ \t]*\("));
        for c in call.find_all(&part.clean[..part.end]) {
            let at = c[0].unwrap();
            if at < part.opening || out.len() >= LIMIT {
                continue;
            }
            let paren = c[1].unwrap() - 1;
            let Some(after) = close(&part.clean, paren, '(', ')') else { continue };
            let mut semi = after;
            while semi < part.end && part.clean[semi].is_whitespace() {
                semi += 1;
            }
            if part.clean.get(semi) != Some(&';') || part.clean[paren..after] != source[paren..after] {
                continue;
            }
            let args = split(&st(&source[paren + 1..after - 1]), ',');
            if args.len() != params.len() {
                continue;
            }
            let safe = params.iter().zip(&args).all(|((kind, param), arg)| {
                // a local of another type was converted by the call, and would not be written out
                if !converts_nothing(arg, kind, &caller) {
                    return false;
                }
                if fixed(arg, &caller) {
                    return true;
                }
                // a read at a constant offset from a symbol, of a parameter that keeps every bit, used once
                let read = all(r"^M2C_FIELD\(\s*&\s*([A-Za-z_]\w*)\s*,\s*[\w ]+\*+\s*,\s*(?:0x[0-9A-Fa-f]+|\d+)\s*\)$", arg, 1);
                let Some(symbol) = read.first() else { return false };
                let word = found(r"^(?:s32|u32|int|f32|.*\*)$", kind);
                let uses: Vec<usize> = statements.iter().enumerate().filter(|(_, s)| found(&format!(r"(?<![\w.>]){param}\b"), s)).map(|(i, _)| i).collect();
                let [user] = uses[..] else { return false };
                if !word || all(&format!(r"(?<![\w.>])({param})\b"), &statements[user], 1).len() != 1 {
                    return false;
                }
                // only stores of fixed values to other named globals run before the read now, and the target shows it apart
                let mut globals = vec![];
                let apart = statements[..user].iter().all(|s| {
                    let store = all(r"^([A-Za-z_]\w*)\s*=\s*(\w+)$", s, 1).pop();
                    let value = all(r"^([A-Za-z_]\w*)\s*=\s*(\w+)$", s, 2).pop();
                    let ok = store.as_ref().is_some_and(|g| g != symbol) && value.is_some_and(|v| fixed(&v, &caller) || params.iter().any(|(_, p)| *p == v));
                    globals.extend(store);
                    ok
                });
                let at = all(&format!(r"^M2C_FIELD\([^;]*,\s*(0x[0-9A-Fa-f]+|\d+)\)\s*=\s*{param}$"), &statements[user], 1).pop().and_then(|n| number(&n));
                apart && !found(r"\b(?!M2C_FIELD\b)[A-Za-z_]\w*\s*\(", &statements[user]) && at.is_some_and(|at| read_and_global_stores_are_apart(&listing, at, &globals))
            });
            if !safe {
                continue;
            }
            let lead = st(group(&part.clean, &c, 1));
            let mut text = String::from("{\n");
            for statement in &statements {
                // every parameter at once, so an argument is never read as another parameter's name
                let t = cs(statement);
                let mut written = String::new();
                let mut last = 0;
                for m in re(r"(?<![\w.>])[A-Za-z_]\w*").find_all(&t) {
                    let (from, to) = (m[0].unwrap(), m[1].unwrap());
                    let word = st(&t[from..to]);
                    if let Some(k) = params.iter().position(|(_, p)| *p == word) {
                        written.push_str(&st(&t[last..from]));
                        written.push_str(&args[k]);
                        last = to;
                    }
                }
                written.push_str(&st(&t[last..]));
                text.push_str(&format!("{lead}    {written};\n"));
            }
            text.push_str(&format!("{lead}}}"));
            let edits: Vec<Edit> = vec![(at + c[3].map_or(0, |e| e - at), semi + 1, cs(&format!("{text}")))];
            let child = edit(source, &edits);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inline_void_helper_site.variants" => Some(list(&variants(&text(a.first()?), &text(a.get(1)?), &text(a.get(2)?)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listing whose read is at 0x802385F4 and whose write of `gId` is at `write`.
    fn listing(write: u32) -> String {
        let (high, low) = ((write + 0x8000) >> 16, write & 0xFFFF);
        format!("/* 0 80235B84 3C048024 */ lui $a0, %hi(D_2)\n/* 4 80235B88 8C8485F4 */ lw $a0, %lo(D_2)($a0)\n\
/* 8 80235B8C 3C01{high:04X} */ lui $at, %hi(gId)\n/* C 80235B90 A422{low:04X} */ sh $v0, %lo(gId)($at)\n/* 10 80235B94 AC64000C */ sw $a0, 0xC($v1)\n")
    }
    const HEAD: &str = "static inline void set(s16 id, s32 script) {\n    gId = id;\n    M2C_FIELD(gScript, s32 *, 0xC) = script;\n    step();\n}\n\n";

    fn kids(body: &str, asm: &str) -> Vec<String> {
        variants(&cs(&format!("{HEAD}{body}")), &cs("f"), &cs(asm)).iter().map(|(_, t)| st(t)).collect()
    }

    #[test]
    fn the_read_moves_to_its_use_only_where_the_target_reads_after_the_store() {
        let body = "void f(void) {\n    set(0x1A, M2C_FIELD(&gTable, s32 *, 0x68));\n}\n";
        let asm = &listing(0x801921C4);
        let k = kids(body, asm);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].ends_with("void f(void) {\n    {\n        gId = 0x1A;\n        M2C_FIELD(gScript, s32 *, 0xC) = M2C_FIELD(&gTable, s32 *, 0x68);\n        step();\n    }\n}\n"), "{}", k[0]);
        // the write is inside the word read, or ends where it starts, or nothing gives an address
        assert!(kids(body, &listing(0x802385F4)).is_empty());
        assert!(kids(body, &listing(0x802385F6)).is_empty());
        assert_eq!(kids(body, &listing(0x802385F2)).len(), 1);
        assert!(kids(body, "lw $a0, %lo(D_2)($a0)\nsh $v0, %lo(gId)($at)\nsw $a0, 0xC($v1)\n").is_empty());
        // an argument that runs something stays with the call
        assert!(kids("void f(void) {\n    set(0x1A, next());\n}\n", asm).is_empty());
    }

    #[test]
    fn literals_and_locals_need_no_listing_evidence() {
        let k = kids("void f(void) {\n    s32 v;\n\n    v = 1;\n    set(2, v);\n}\n", "");
        assert_eq!(k.len(), 1, "{k:?}");
        // the call converted an `s32` to the `s16` parameter
        assert!(kids("void f(void) {\n    s32 v;\n\n    v = 1;\n    set(v, 2);\n}\n", "").is_empty());
        assert!(kids("void f(void) {\n    s32 v;\n\n    keep(&v);\n    set(2, v);\n}\n", "").is_empty());
    }
}
