//! Rust-only repair: two block-scoped pointer locals initialised to global addresses (`Anim *anim = &gAnim;` in one
//! block, `Cam *cam = &gCam;` in a later one) written as one function-level pointer assigned at the head of each block.
//!
//! GCC 2.7.2's scheduler (`sched.c`, `init_alias_analysis`) gives a pseudo set exactly once with a `REG_EQUAL` note its
//! known value, and `canon_rtx` replaces the register by that value when comparing addresses. Two pointers each set
//! once to the address of a different global are therefore two different symbols to `memrefs_conflict_p`: a store
//! through one and a load through the other do not conflict, and the first scheduler is free to hoist the load above
//! the store. A pointer set twice has no known value, so the store and the load conflict and stay in source order.
//! In an SN GCC 2.7.2 `-O2` camera updater (518 instructions; an animation object updated in one block, the camera
//! object in the next, both kept in `$s0` by the target) the load of the player's x position sat above the store of
//! the camera's angle, which took it out of `$v0` and moved `$a1`/`$a2`: one pointer variable for both objects put it
//! back (105 -> 0, together with dropping the search's `(unsigned short)` index casts that had been holding the load
//! down: each alone was 105 and 220). That the two objects shared one variable in the original is a hypothesis
//! drawn from the shared `$s0` and identical layouts; the conflict rule is read from `sched.c`.
//!
//! Each pair `A` (earlier block) and `B` (a later block, not nested in `A`'s) gives one child: a function-level
//! `TA *a;` declaration, `a = INIT_A;` after `A`'s block declarations, `a = (TA *) INIT_B;` (no cast when the types
//! are equal) after `B`'s, and `B`'s uses written as `a` (or `((TB *) a)`). A second child also drops
//! `[(unsigned short) i]` / `[(unsigned char) i]` subscript casts on an int-width `i` (the shape `array_index_width`
//! writes), since that pair only paid off together. Neither name may be mentioned outside its own block or have its
//! address taken, the blocks' other declarations may not read them, and a function with a `goto` is left alone.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sibling_block_pointer_share",
    families: &["sibling_block_pointer_share"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sibling_block_pointer_share";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Start positions of `word` as a whole identifier in `t[from..to]`, skipping member names (`.word`, `->word`).
fn mentions(t: &[char], word: &[char], from: usize, to: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut i = from;
    while i + word.len() <= to.min(t.len()) {
        if t[i..i + word.len()] == *word
            && (i == 0 || !ident_char(t[i - 1]))
            && t.get(i + word.len()).is_none_or(|c| !ident_char(*c))
        {
            let mut b = i;
            while b > 0 && (t[b - 1] == ' ' || t[b - 1] == '\t') {
                b -= 1;
            }
            let member = b > 0 && (t[b - 1] == '.' || (b > 1 && t[b - 1] == '>' && t[b - 2] == '-'));
            if !member {
                out.push(i);
            }
            i += word.len();
            continue;
        }
        i += 1;
    }
    out
}

/// The `{` of the innermost block holding `at` (searching back from it), with its matching `}`.
fn enclosing(clean: &[char], at: usize, floor: usize) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let mut i = at;
    let open = loop {
        if i <= floor {
            return None;
        }
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => break i,
            '{' => depth -= 1,
            _ => {}
        }
    };
    let mut depth = 0i64;
    for (k, &c) in clean.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((open, k));
                }
            }
            _ => {}
        }
    }
    None
}

/// The end of the last declaration line that opens the block `clean[open..=close]` (the start of its first line when
/// it declares nothing); blank lines between declarations are part of the run, trailing ones are not.
fn declaration_run(clean: &[char], open: usize, close: usize) -> usize {
    let decl = re(&format!(
        r"[ \t]*(?:(?:const|unsigned|signed|struct|union|enum)\s+)*{IDENT}(?:\s+\**|\s*\*+\s*){IDENT}\s*(?:\[[^\]\n]*\])?\s*(?:=[^;\n]*)?;[ \t]*\n?"
    ));
    let keyword = re(r"[ \t]*(?:return|goto|else|case|do)\b");
    let mut at = clean[open + 1..close].iter().position(|&c| c == '\n').map_or(close, |p| open + 1 + p + 1);
    // Text after the `{` on its own line means the block does not open with declaration lines.
    if !slice(clean, open + 1, at).iter().all(|c| c.is_whitespace()) {
        return open + 1;
    }
    let mut last = at;
    while at < close {
        let line_end = clean[at..close].iter().position(|&c| c == '\n').map_or(close, |p| at + p + 1);
        let line = slice(clean, at, line_end);
        if line.iter().all(|c| c.is_whitespace()) {
            at = line_end;
            continue;
        }
        if keyword.match_at(line, 0).is_some() || decl.match_at(line, 0).is_none_or(|m| m[1] != Some(line.len())) {
            break;
        }
        at = line_end;
        last = at;
    }
    last
}

struct Pointer {
    line: (usize, usize),
    ty: Text,
    name: Text,
    init: Text,
    block: (usize, usize),
    run_end: usize,
    indent: Text,
}

/// Drop `[(unsigned short) i]` and `[(unsigned char) i]` casts on an `i` declared int-width; the edits, if any.
fn index_cast_drops(source: &[char], clean: &[char], from: usize, to: usize) -> Vec<(usize, usize, Text)> {
    let cast = re(&format!(r"\[\s*\(\s*unsigned\s+(?:short|char)\s*\)\s*({IDENT})\s*\]"));
    let mut edits = vec![];
    for m in finditer(&cast, clean, from, to) {
        let name = slice(clean, m[2].unwrap(), m[3].unwrap()).to_vec();
        let esc: String = escape(&name).iter().collect();
        let declared = re(&format!(
            r"\b(?:s32|u32|int|long|unsigned\s+int|unsigned\s+long|unsigned)\s+(?:[^;(){{}}]*?[\s,])?{esc}\s*(?:[,;=])"
        ));
        let Some(d) = declared.search(clean, 0) else { continue };
        // A pointer or array declarator of that name is not an int-width index.
        let decl_text = slice(clean, d[0].unwrap(), d[1].unwrap());
        if re(&format!(r"\*\s*{esc}\b")).search(decl_text, 0).is_some() {
            continue;
        }
        let mut text = vec!['['];
        text.extend(slice(source, m[2].unwrap(), m[3].unwrap()));
        text.push(']');
        edits.push((m[0].unwrap(), m[1].unwrap(), text));
    }
    edits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (body_start, body_end) = (part.opening + 1, part.end.saturating_sub(1));
    let body = slice(clean, body_start, body_end);
    if re(r"\b(?:goto|setjmp|_setjmp|sigsetjmp|__builtin_setjmp)\b").search(body, 0).is_some() {
        return vec![];
    }
    let decl_re = re_m(&format!(
        r"^([ \t]*)((?:{IDENT}[ \t]+)*{IDENT})[ \t]*\*[ \t]*({IDENT})[ \t]*=[ \t]*((?:\(\s*{IDENT}\s*\*\s*\)\s*)?&\s*{IDENT})[ \t]*;[ \t]*\n"
    ));
    let bad_type = re(r"\b(?:static|extern|volatile|register)\b");
    let mut pointers: Vec<Pointer> = vec![];
    for m in finditer(&decl_re, clean, body_start, body_end) {
        let (line_start, line_end) = (m[0].unwrap(), m[1].unwrap());
        let ty = slice(source, m[4].unwrap(), m[5].unwrap()).to_vec();
        if bad_type.search(&ty, 0).is_some() {
            continue;
        }
        let Some(block) = enclosing(clean, line_start, part.opening) else { continue };
        if block.0 <= part.opening {
            continue; // a function-level pointer is not one of two blocks taking turns
        }
        let run_end = declaration_run(clean, block.0, block.1);
        if line_end > run_end {
            continue;
        }
        pointers.push(Pointer {
            line: (line_start, line_end),
            ty,
            name: slice(source, m[6].unwrap(), m[7].unwrap()).to_vec(),
            init: slice(source, m[8].unwrap(), m[9].unwrap()).to_vec(),
            block,
            run_end,
            indent: slice(source, m[2].unwrap(), m[3].unwrap()).to_vec(),
        });
    }
    // Where the function-level declaration goes: after the body's own declaration lines.
    let top_run = declaration_run(clean, part.opening, body_end);
    let top_indent: Text = {
        let line = slice(clean, part.opening + 1, body_end);
        let first = line.iter().position(|&c| c == '\n').map_or(0, |p| p + 1);
        line[first..].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect()
    };
    let top_indent = if top_indent.is_empty() { cs("    ") } else { top_indent };
    let mut ranked: Vec<(usize, usize, usize)> = vec![];
    for (i, a) in pointers.iter().enumerate() {
        for (j, b) in pointers.iter().enumerate() {
            if i == j || a.name == b.name || a.block.1 >= b.block.0 {
                continue;
            }
            ranked.push((b.block.0 - a.block.1, i, j));
        }
    }
    ranked.sort();
    let mut out: Vec<(Text, Text)> = vec![];
    for (_, i, j) in ranked {
        if out.len() >= 2 * LIMIT {
            break;
        }
        let (a, b) = (&pointers[i], &pointers[j]);
        // Each name is mentioned only in its own declaration and in its block's statements, never by address.
        let own = |p: &Pointer| -> bool {
            let line = slice(clean, p.line.0, p.line.1);
            let Some(declared) = mentions(line, &p.name, 0, line.len()).first().map(|k| p.line.0 + k) else { return false };
            // A unary `&` only: `a && p->x` and `m & p` are not the pointer's address.
            let addr = re(&format!(r"(?<![&\w)\]])&(?!&)\s*(?:\(\s*)*{}\b", escape(&p.name).iter().collect::<String>()));
            mentions(clean, &p.name, body_start, body_end).iter().all(|&k| k == declared || (k >= p.run_end && k < p.block.1))
                && addr.search(slice(clean, p.block.0, p.block.1), 0).is_none()
        };
        if !own(a) || !own(b) {
            continue;
        }
        let same = a.ty.iter().filter(|c| !c.is_whitespace()).eq(b.ty.iter().filter(|c| !c.is_whitespace()));
        let mut assign_b = a.name.clone();
        assign_b.extend(cs(" = "));
        if !same {
            assign_b.push('(');
            assign_b.extend(a.ty.iter());
            assign_b.extend(cs(" *)"));
        }
        assign_b.extend(b.init.iter());
        assign_b.push(';');
        let use_b: Text = if same {
            a.name.clone()
        } else {
            let mut t = cs("((");
            t.extend(b.ty.iter());
            t.extend(cs(" *)"));
            t.extend(a.name.iter());
            t.push(')');
            t
        };
        let mut decl = top_indent.clone();
        decl.extend(a.ty.iter());
        decl.extend(cs(" *"));
        decl.extend(a.name.iter());
        decl.extend(cs(";\n"));
        let line = |p: &Pointer, text: &[char]| -> Text {
            let mut t = p.indent.clone();
            t.extend(text);
            t.push('\n');
            t
        };
        let mut assign_a = a.name.clone();
        assign_a.extend(cs(" = "));
        assign_a.extend(a.init.iter());
        assign_a.push(';');
        let mut edits: Vec<(usize, usize, Text)> = vec![
            (top_run, top_run, decl),
            (a.line.0, a.line.1, vec![]),
            (a.run_end, a.run_end, line(a, &assign_a)),
            (b.line.0, b.line.1, vec![]),
            (b.run_end, b.run_end, line(b, &assign_b)),
        ];
        for k in mentions(clean, &b.name, b.run_end, b.block.1) {
            edits.push((k, k + b.name.len(), use_b.clone()));
        }
        // `top_run` and `a.line` meet when `A` is the first declaration after the body's own: keep the order valid.
        if top_run > a.line.0 {
            continue;
        }
        let merged = edit(source, &edits);
        if merged == source {
            continue;
        }
        out.push((cs(FAMILY), merged.clone()));
        let drops = index_cast_drops(source, clean, body_start, body_end);
        if !drops.is_empty() {
            let mut both = edits.clone();
            both.extend(drops);
            let combined = edit(source, &both);
            if combined != merged {
                out.push((cs(FAMILY), combined));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_block_pointer_share.variants" => {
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

    const TWO_BLOCKS: &str = "void f(void) {\n    s32 i;\n\n    {\n        Anim *anim = &gAnim;\n        s32 y;\n        anim->x = i;\n        if (i && anim->x) {\n            i = 0;\n        }\n    }\n    {\n        Cam *cam = &gCam;\n        cam->angle = 3;\n        T[(unsigned short)idx].x = cam->x;\n    }\n}\n";

    #[test]
    fn shares_one_pointer_between_sibling_blocks() {
        let got = run(TWO_BLOCKS);
        let want = "void f(void) {\n    s32 i;\n    Anim *anim;\n\n    {\n        s32 y;\n        anim = &gAnim;\n        anim->x = i;\n        if (i && anim->x) {\n            i = 0;\n        }\n    }\n    {\n        anim = (Anim *)&gCam;\n        ((Cam *)anim)->angle = 3;\n        T[(unsigned short)idx].x = ((Cam *)anim)->x;\n    }\n}\n";
        assert!(got.iter().any(|t| t == want), "{got:#?}");
    }

    #[test]
    fn also_drops_int_width_index_casts_in_a_second_child() {
        let src = format!("extern s32 idx, other;\n{TWO_BLOCKS}");
        let got = run(&src);
        assert_eq!(got.len(), 2, "{got:#?}");
        assert!(got[1].contains("T[idx].x = ((Cam *)anim)->x;"), "{}", got[1]);
        // A narrow index keeps its cast: dropping it would change the value.
        let narrow = format!("extern s16 idx;\n{TWO_BLOCKS}");
        assert_eq!(run(&narrow).len(), 1);
    }

    #[test]
    fn same_type_pointers_share_without_casts() {
        let src = "void f(void) {\n    {\n        Obj *p = &gA;\n        p->x = 1;\n    }\n    {\n        Obj *q = &gB;\n        q->x = 2;\n    }\n}\n";
        let got = run(src);
        let want = "void f(void) {\n    Obj *p;\n    {\n        p = &gA;\n        p->x = 1;\n    }\n    {\n        p = &gB;\n        p->x = 2;\n    }\n}\n";
        assert!(got.iter().any(|t| t == want), "{got:#?}");
    }

    #[test]
    fn leaves_nested_escaping_and_goto_cases_alone() {
        // Nested blocks do not take turns.
        assert!(run("void f(void) {\n    {\n        Obj *p = &gA;\n        {\n            Obj *q = &gB;\n            q->x = p->x;\n        }\n    }\n}\n").is_empty());
        // A name used after its block (another declaration of it) is left alone.
        assert!(run("void f(void) {\n    {\n        Obj *p = &gA;\n        p->x = 1;\n    }\n    {\n        Obj *q = &gB;\n        q->x = 2;\n    }\n    { s32 p; p = 3; }\n}\n").is_empty());
        // Address taken.
        assert!(run("void f(void) {\n    {\n        Obj *p = &gA;\n        g(&p);\n    }\n    {\n        Obj *q = &gB;\n        q->x = 2;\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    {\n        Obj *p = &gA;\n        p->x = 1;\n    }\nL:\n    {\n        Obj *q = &gB;\n        q->x = 2;\n        goto L;\n    }\n}\n").is_empty());
    }
}
