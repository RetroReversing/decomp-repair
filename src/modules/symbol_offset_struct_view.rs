//! A scalar `extern` global read at several byte offsets through m2c's casts
//! (`*(u16 *)((s8 *)&D_8008CCB0 + 0x16)`, `*(s32 *)((s8 *)&D_8008CCB0 + 0x1C)`)
//! retyped as the record it is: `extern struct { u8 pad0[0x16]; u16 unk16; ... } D_8008CCB0;`
//! with each read written `D_8008CCB0.unk16`, and the other `&D_8008CCB0` uses as `(void *) &D_8008CCB0`.
//!
//! Why (SN64 GCC 2.8.1 `-O2`, a 121-instruction record copy, 180 -> 0 with the caller's live `$a1`
//! passed through): the target reads the guard field `0x1C` once for the test and again after two
//! halfword stores through the parameter; the cast form let cse reuse the guard's register across
//! those stores. Hypothesis (not confirmed in the compiler source): a member of a struct object
//! is a MEM_IN_STRUCT reference that a store through another pointer may alias, so it is reloaded,
//! while the cast of a scalar symbol's address is a fixed scalar address the stores cannot hit.
//! The struct view alone moved that function 180 -> 5; the remaining row was the call argument.
//!
//! `passthrough_slot_exchange`: m2c read `f(arg0, &D, ...)` where the target sets `$a0` to `&D` and
//! leaves `$a1` alone, so the caller's own second parameter is passed through: the call is
//! `f(&D, arg1, ...)`. For a call whose slot `i` holds the caller's parameter `i` (a register m2c saw
//! as unchanged), each other slot `j` is offered moved to `i`, with the caller's parameter `j` in slot
//! `j`. `symbol_offset_struct_view_passthrough` is both at once (each helps alone, 180 -> 5 and
//! 180 -> 175; together 0), so one child reaches the match from the saved best.

use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_offset_struct_view",
    families: &[
        "symbol_offset_struct_view",
        "passthrough_slot_exchange",
        "symbol_offset_struct_view_passthrough",
    ],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const SCALARS: &str = r"s32|u32|s16|u16|s8|u8|f32|int|unsigned\s+int|M2C_UNK";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn width(ty: &str) -> Option<usize> {
    match ty.split_whitespace().collect::<Vec<_>>().join(" ").as_str() {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" | "int" | "unsigned int" => Some(4),
        _ => None,
    }
}

fn number(s: &str) -> Option<usize> {
    let s = s.trim();
    s.strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .map_or_else(|| s.parse().ok(), |h| usize::from_str_radix(h, 16).ok())
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Rewrite one symbol; `None` when its uses don't fit a record view.
fn rewrite(source: &[char], decl: (usize, usize), sym: &str) -> Option<Vec<char>> {
    let read = re(&format!(
        r"\*\s*\(\s*({SCALARS})\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*&\s*{sym}\s*\+\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\)"
    ));
    let (_, dend) = decl;
    let mut fields: Vec<(usize, String)> = Vec::new();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for m in finditer(&read, source, dend, source.len()) {
        let ty = text(group(source, &m, 1));
        let ty = ty.split_whitespace().collect::<Vec<_>>().join(" ");
        let ty = if ty == "M2C_UNK" { "s32".to_string() } else { ty };
        width(&ty)?;
        let off = number(&text(group(source, &m, 2)))?;
        match fields.iter().find(|(o, _)| *o == off) {
            Some((_, t)) if *t != ty => return None,
            Some(_) => {}
            None => fields.push((off, ty)),
        }
        let (s, e) = span(&m, 0);
        edits.push((s, e, format!("{sym}.unk{off:X}")));
    }
    if fields.len() < 2 {
        return None;
    }
    fields.sort();
    let mut body = String::new();
    let mut at = 0usize;
    for (off, ty) in &fields {
        let w = width(ty)?;
        if *off < at || off % w != 0 {
            return None;
        }
        if *off > at {
            body.push_str(&format!("u8 pad{at:X}[0x{:X}]; ", off - at));
        }
        body.push_str(&format!("{ty} unk{off:X}; "));
        at = off + w;
    }
    // Every other use of the symbol must be its address, which becomes `(void *) &SYM`.
    let sc: Vec<char> = sym.chars().collect();
    let n = sc.len();
    let mut i = dend;
    while i + n <= source.len() {
        if source[i..i + n] == sc[..]
            && (i == 0 || !is_ident(source[i - 1]))
            && (i + n == source.len() || !is_ident(source[i + n]))
            && !edits.iter().any(|(s, e, _)| *s <= i && i < *e)
        {
            let mut p = i;
            while p > 0 && source[p - 1].is_whitespace() {
                p -= 1;
            }
            if p == 0 || source[p - 1] != '&' || (p >= 2 && source[p - 2] == '&') {
                return None;
            }
            edits.push((p - 1, i + n, format!("(void *) &{sym}")));
            i += n;
            continue;
        }
        i += 1;
    }
    edits.push((decl.0, decl.1, format!("extern struct {{ {body}}} {sym};")));
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = source.to_vec();
    for (s, e, r) in edits {
        out.splice(s..e, r.chars());
    }
    Some(out)
}

/// The parameter names of `name`'s definition, in order.
fn parameters(source: &[char], name: &str) -> Option<(Vec<String>, usize)> {
    let head = re(&format!(r"\b{name}\s*\(([^()]*)\)\s*\{{"));
    let m = finditer(&head, source, 0, source.len()).into_iter().next()?;
    let names = text(group(source, &m, 1))
        .split(',')
        .map(|p| {
            let p = p.trim();
            let tail: String = p.chars().rev().take_while(|c| is_ident(*c)).collect();
            tail.chars().rev().collect::<String>()
        })
        .collect::<Vec<_>>();
    Some((names, span(&m, 0).1))
}

/// Split a call's argument text at top-level commas, with each argument's span.
fn arguments(source: &[char], open: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let (mut depth, mut start, mut out) = (0i32, open + 1, Vec::new());
    let mut i = open + 1;
    while i < source.len() {
        match source[i] {
            '(' | '[' | '{' => depth += 1,
            ')' if depth == 0 => {
                out.push((start, i));
                return Some((out, i));
            }
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            ';' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn slot_exchanges(source: &[char], name: &str) -> Vec<Vec<char>> {
    let Some((params, body)) = parameters(source, name) else { return vec![] };
    let call = re(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*\(");
    let mut out = Vec::new();
    for m in finditer(&call, source, body, source.len()) {
        let callee = text(group(source, &m, 1));
        if ["if", "while", "for", "switch", "return", "sizeof"].contains(&callee.as_str()) {
            continue;
        }
        let open = span(&m, 0).1 - 1;
        let Some((args, _)) = arguments(source, open) else { continue };
        let words: Vec<String> = args.iter().map(|(a, b)| text(&source[*a..*b]).trim().to_string()).collect();
        for i in 0..words.len().min(params.len()) {
            if words[i] != params[i] {
                continue;
            }
            for j in 0..words.len().min(params.len()) {
                if j == i || params[j].is_empty() || params.contains(&words[j]) || words.contains(&params[j]) {
                    continue;
                }
                let mut edits = vec![(args[i], words[j].clone()), (args[j], params[j].clone())];
                edits.sort_by(|a, b| b.0 .0.cmp(&a.0 .0));
                let mut child = source.to_vec();
                for ((a, b), r) in edits {
                    let lead = if source[a].is_whitespace() { " " } else { "" };
                    let r = format!("{lead}{r}");
                    child.splice(a..b, r.chars());
                }
                out.push(child);
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let fname = text(name);
    let mut out = Vec::new();
    for child in slot_exchanges(source, &fname).into_iter().take(4) {
        out.push((cs("passthrough_slot_exchange"), child));
    }
    for (_, view) in views(source) {
        for child in slot_exchanges(&view, &fname).into_iter().take(4) {
            out.push((cs("symbol_offset_struct_view_passthrough"), child));
        }
        out.push((cs("symbol_offset_struct_view"), view));
    }
    out
}

fn views(source: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let decl = re(&format!(r"extern\s+(?:{SCALARS})\s+([A-Za-z_][A-Za-z0-9_]*)\s*;"));
    let mut out = Vec::new();
    for m in finditer(&decl, source, 0, source.len()) {
        let sym = text(group(source, &m, 1));
        if let Some(child) = rewrite(source, span(&m, 0), &sym) {
            if child != source {
                out.push((cs("symbol_offset_struct_view"), child));
            }
        }
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_offset_struct_view.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "\
extern s32 D_8008CCB0;
extern s32 *D_8008DBEC;
void f(void *arg0) {
    D_8008DBEC = &D_8008CCB0;
    g(&D_8008CCB0);
    if ((*(s32 *)((s8 *)&D_8008CCB0 + 0x1C)) != 0) {
        (*(u16 *)((s8 *)arg0 + 0x14)) = (u16) (*(u16 *)((s8 *)&D_8008CCB0 + 0x16));
        (*(s32 *)((s8 *)arg0 + 0x18)) = (s32) (*(s32 *)((s8 *)&D_8008CCB0 + 0x1C));
    }
}
";

    #[test]
    fn retypes_offset_reads_as_record() {
        let out: Vec<_> = variants(&cs(SRC), &cs("f"))
            .into_iter()
            .filter(|(f, _)| *f == cs("symbol_offset_struct_view"))
            .collect();
        assert_eq!(out.len(), 1);
        let t = text(&out[0].1);
        assert!(t.contains("extern struct { u8 pad0[0x16]; u16 unk16; u8 pad18[0x4]; s32 unk1C; } D_8008CCB0;"), "{t}");
        assert!(t.contains("if ((D_8008CCB0.unk1C) != 0)"), "{t}");
        assert!(t.contains("(u16) (D_8008CCB0.unk16)"), "{t}");
        assert!(t.contains("D_8008DBEC = (void *) &D_8008CCB0;"), "{t}");
        assert!(t.contains("g((void *) &D_8008CCB0);"), "{t}");
    }

    #[test]
    fn declines_value_use_single_offset_and_conflicts() {
        let value = SRC.replace("g(&D_8008CCB0);", "g(D_8008CCB0);");
        assert!(views(&cs(&value)).is_empty());
        let single = "extern s32 D_1;\nvoid f(void) { h(*(s32 *)((s8 *)&D_1 + 4)); }\n";
        assert!(views(&cs(single)).is_empty());
        let clash = "extern s32 D_1;\nvoid f(void) { h(*(s32 *)((s8 *)&D_1 + 4), *(u16 *)((s8 *)&D_1 + 6)); }\n";
        assert!(views(&cs(clash)).is_empty());
    }

    const CALL: &str = "\
extern s32 D_8008CCB0;
extern s32 D_80078100;
void f(void *arg0, s32 arg1, s32 arg2) {
    g(arg0, &D_8008CCB0, &D_80078100, 0);
    if ((*(s32 *)((s8 *)&D_8008CCB0 + 0x1C)) != 0) {
        *(u16 *)((s8 *)arg0 + 0x14) = *(u16 *)((s8 *)&D_8008CCB0 + 0x16);
    }
}
";

    #[test]
    fn passes_the_callers_parameter_through_its_slot() {
        let out = variants(&cs(CALL), &cs("f"));
        let fam = |n: &str| -> Vec<String> {
            out.iter().filter(|(f, _)| *f == cs(n)).map(|(_, t)| text(t)).collect()
        };
        let alone = fam("passthrough_slot_exchange");
        assert!(alone.iter().any(|t| t.contains("g(&D_8008CCB0, arg1, &D_80078100, 0);")), "{alone:?}");
        let both = fam("symbol_offset_struct_view_passthrough");
        assert!(both.iter().any(|t| t.contains("g((void *) &D_8008CCB0, arg1, &D_80078100, 0);")
            && t.contains("D_8008CCB0.unk1C")), "{both:?}");
        // A call already passing every parameter in its own slot is left alone.
        let fixed = "void f(s32 arg0, s32 arg1) { g(arg0, arg1); }\n";
        assert!(slot_exchanges(&cs(fixed), "f").is_empty());
    }
}
