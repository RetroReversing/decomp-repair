//! A literal zero the source stores is a local set earlier in the original, so agbcc loads it where the target does.
//!
//! Two shapes from a GBA game (old_agbcc, `-mthumb-interwork -O2`, Thumb, which has no instruction scheduling: a
//! constant's `movs` sits where the source first sets it).
//!
//! `held_zero_store`: a guarded clear, `p = obj->m18; if (p->m8 != 0) { p->m8 = 0; p->m9 = 0; p->mB = 0; }`. The
//! target has `movs r2, #0` ahead of the pointer load; a literal is only loaded inside the block. A zero local set
//! before the load and stored by the run is exact (215 -> 0, a 72-instruction state handler).
//!
//! `held_zero_store_between_ors`: a flag byte ORed twice with a zero store between, `obj->m20 = 0; t = 4 | obj->flags;
//! obj->flags = t | 8;`. The target loads the zero before the first constant and stores it between the two `orrs`:
//! `z = 0; t = 4; t |= obj->flags; obj->m20 = z; t |= 8; obj->flags = t;` (70 -> 0, a 50-instruction handler; the
//! zero local without the split, and the split without the local, both stay short).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "held_zero_store";
const BETWEEN: &str = "held_zero_store_between_ors";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, BETWEEN],
    needs: &["source", "name"],
    order: 177,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    string(&escape(t))
}

/// A local name the source does not use yet.
fn fresh(source: &[char]) -> String {
    let text = string(source);
    let mut name = "held_zero".to_string();
    while text.contains(&name) {
        name.push('_');
    }
    name
}

/// The guarded clears: `(statement before the `if`, the stored zeros)`.
fn guarded_runs(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let base = part.opening + 1;
    let body = part.body();
    let block = re_m(r"^([ \t]*)if[ \t]*\([^{}]*\)[ \t]*\{[ \t]*\n((?:[ \t]*[^ \t\n{}][^;{}\n]*;[ \t]*\n)+)[ \t]*\}");
    let store = re_m(r"^[ \t]*[^=;{}\n]*[^=;{}\n<>!+*/&|^ -][ \t]*=[ \t]*((?:\([su](?:8|16|32)\)[ \t]*)?0[Uu]?)[ \t]*;");
    let mut out = vec![];
    for found in block.find_all(body) {
        let (run_at, run_end) = span(&found, 2);
        let run = &body[run_at..run_end];
        let zeros: Vec<(usize, usize)> = store.find_all(run).iter().map(|m| span(m, 1)).collect();
        if zeros.len() < 2 {
            continue;
        }
        let local = fresh(source);
        let indent = string(group(body, &found, 1));
        // Before the one-line statement ahead of the `if` (the pointer load) when there is one, else before the `if`.
        let if_at = found[0].unwrap();
        let before = &body[..if_at];
        let previous = re(r"(?:^|\n)([ \t]*[^ \t\n{}][^;{}\n]*;[ \t]*\n)$").search(before, 0);
        let at = previous.map_or(if_at, |m| span(&m, 1).0);
        let mut edits: Vec<Edit> = vec![
            (base, base, cs(&format!("\n{indent}s32 {local};"))),
            (base + at, base + at, cs(&format!("{indent}{local} = 0;\n"))),
        ];
        for (a, b) in zeros {
            edits.push((base + run_at + a, base + run_at + b, cs(&local)));
        }
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

/// `Z = 0; t = K1 | F; F = t | K2;` written with the zero held and the first OR split.
fn between_ors(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let base = part.opening + 1;
    let body = part.body();
    let head = re_m(
        r"^([ \t]*)([^=;{}\n]*[^=;{}\n<>!+*/&|^ -])[ \t]*=[ \t]*0[ \t]*;[ \t]*\n[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*([^;{}\n]+);[ \t]*\n",
    );
    let comma = re(r"^\([ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*(\d+|0x[0-9A-Fa-f]+)[ \t]*,[ \t]*([A-Za-z_]\w*)[ \t]*\|=[ \t]*(.+)\)$");
    let constant_first = re(r"^(\d+|0x[0-9A-Fa-f]+)[ \t]*\|[ \t]*([^|]+)$");
    let constant_last = re(r"^([^|]+?)[ \t]*\|[ \t]*(\d+|0x[0-9A-Fa-f]+)$");
    let mut out = vec![];
    for found in head.find_all(body) {
        let indent = string(group(body, &found, 1));
        let zero_lvalue = string(group(body, &found, 2));
        let temp = group(body, &found, 3);
        let value = string(group(body, &found, 4)).trim().to_string();
        let value: Text = cs(&value);
        let (first, flags) = if let Some(m) = comma.match_at(&value, 0).filter(|m| group(&value, m, 1) == group(&value, m, 3)) {
            (string(group(&value, &m, 2)), string(group(&value, &m, 4)))
        } else if let Some(m) = constant_first.match_at(&value, 0) {
            (string(group(&value, &m, 1)), string(group(&value, &m, 2)))
        } else if let Some(m) = constant_last.match_at(&value, 0) {
            (string(group(&value, &m, 2)), string(group(&value, &m, 1)))
        } else {
            continue;
        };
        // The write back, alone or inside one-shot fences.
        let tail = re_m(&format!(
            r"^[ \t]*(?:do[ \t]*\{{[ \t]*)*{}[ \t]*=[ \t]*(?:\(u8\)[ \t]*)?\([ \t]*{}[ \t]*\|[ \t]*(\d+|0x[0-9A-Fa-f]+)[ \t]*\)[ \t]*;(?:[ \t]*\}}[ \t]*while[ \t]*\(0\)[ \t]*;)*[ \t]*$",
            esc(&cs(flags.trim())),
            esc(temp)
        ));
        let start = found[0].unwrap();
        let end = found[1].unwrap();
        let Some(write) = tail.match_at(body, end) else { continue };
        let second = string(group(body, &write, 1));
        let local = fresh(source);
        let (temp, flags) = (string(temp), flags.trim().to_string());
        let lines = format!(
            "{indent}{local} = 0;\n{indent}{temp} = {first};\n{indent}{temp} |= {flags};\n{indent}{zero_lvalue} = {local};\n{indent}{temp} |= {second};\n{indent}{flags} = {temp};"
        );
        let edits: Vec<Edit> = vec![
            (base, base, cs(&format!("\n{indent}s32 {local};"))),
            (base + start, base + write[1].unwrap(), cs(&lines)),
        ];
        out.push((cs(BETWEEN), edit(source, &edits)));
    }
    out
}

/// `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out = guarded_runs(source, name);
    out.extend(between_ors(source, name));
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "held_zero_store.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("g")).iter().map(|(f, c)| (string(f), string(c))).collect()
    }

    #[test]
    fn holds_the_zero_before_the_load_that_guards_a_clear() {
        let source = "void g(Obj *o) {\n    Part *p;\n\n    p = o->m18;\n    if (p->m8 != 0) {\n        p->m8 = 0U;\n        p->m9 = 0;\n        p->mC &= 0xF7;\n    }\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "held_zero_store");
        assert!(out[0].1.contains("{\n    s32 held_zero;\n"), "{}", out[0].1);
        assert!(out[0].1.contains("    held_zero = 0;\n    p = o->m18;\n"), "{}", out[0].1);
        assert!(out[0].1.contains("p->m8 = held_zero;\n        p->m9 = held_zero;\n        p->mC &= 0xF7;"), "{}", out[0].1);
    }

    #[test]
    fn splits_the_or_around_the_zero_store() {
        let source = "void g(Obj *o) {\n    int t;\n    s32 k;\n\n    o->m20 = 0;\n    t = (k = 4, k |= o->flags);\n    do { do { o->flags = (u8) (t | 8); } while (0); } while (0);\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "held_zero_store_between_ors");
        assert!(
            out[0].1.contains("    held_zero = 0;\n    t = 4;\n    t |= o->flags;\n    o->m20 = held_zero;\n    t |= 8;\n    o->flags = t;\n}"),
            "{}",
            out[0].1
        );
        let plain = texts(&source.replace("(k = 4, k |= o->flags)", "o->flags | 4"));
        assert!(plain[0].1.contains("    t = 4;\n    t |= o->flags;\n"), "{}", plain[0].1);
    }

    #[test]
    fn leaves_a_single_zero_store_and_other_values_alone() {
        assert!(texts("void g(Obj *o) {\n    if (o->a) {\n        o->b = 0;\n        o->c = 1;\n    }\n}\n").is_empty());
        assert!(texts("void g(Obj *o) {\n    int t;\n\n    o->m20 = 0;\n    t = o->flags | 4;\n    o->other = t | 8;\n}\n").is_empty());
    }
}
