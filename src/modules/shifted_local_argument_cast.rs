//! Rust-only repair: a word local that only holds the top half (or byte) of a shift, cast to that width where it is
//! passed to a call.
//!
//! `x = (u32)(...) >> 0x10;` leaves a value that already fits 16 bits, so `(u16) x` changes nothing the program does.
//! To the compiler the cast is a conversion of its own: the argument is expanded as a narrow value before the other
//! argument registers are loaded, and the copy into the argument register moves up past the next load.
//!
//! A GBA game (old_agbcc, `-mthumb-interwork -O2`): a 62-instruction clamp-and-store two reordered rows away (60) went
//! to 30 with the cast and to 0 with `narrow_widening` after it.
//!
//! A local qualifies when it is a 32-bit local and every assignment to it is an unsigned right shift by 16 (or 24),
//! or a literal that fits the width. Children: every call argument that is such a local cast at once, then each alone.
use super::integer_repair_support::{edit, split_args, view};
use super::pattern_repairs::{close, re, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shifted_local_argument_cast",
    families: &["shifted_local_argument_cast"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shifted_local_argument_cast";
const LIMIT: usize = 8;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The narrow type every assignment to `name` in `body` fits, if there is one.
fn width(body: &[char], name: &str) -> Option<&'static str> {
    let word = escape(&cs(name)).iter().collect::<String>();
    if re(&format!(r"(?<![\w.>]){word}\s*(?:[+\-*/%&|^]|<<|>>)=|(?:\+\+|--)\s*{word}\b|(?<![\w.>]){word}\s*(?:\+\+|--)|(?<!&)&\s*{word}\b")).search(body, 0).is_some() {
        return None;
    }
    let set = re(&format!(r"(?<![\w.>*]){word}\s*=(?!=)\s*(?P<v>[^;{{}}]+);"));
    let shifted = re(r"^\(\s*u(?:32|nsigned int|nsigned)\s*\)\s*(?:\(.*\)|[\w>.\-]+)\s*>>\s*(?P<k>0x10|16|0x18|24)$");
    let (mut shift, mut literals) = (None, vec![]);
    for m in set.find_all(body) {
        let value = s(&body[m[2].unwrap()..m[3].unwrap()]).trim().to_string();
        let text = cs(&value);
        if let Some(hit) = shifted.search(&text, 0) {
            let by = s(&text[hit[2].unwrap()..hit[3].unwrap()]);
            let kind = if matches!(by.as_str(), "0x10" | "16") { "u16" } else { "u8" };
            if shift.is_some_and(|k| k != kind) {
                return None;
            }
            shift = Some(kind);
        } else {
            let digits = value.strip_prefix("0x").map(|h| i64::from_str_radix(h, 16).ok()).unwrap_or_else(|| value.parse().ok());
            literals.push(digits?);
        }
    }
    let kind = shift?;
    let limit = if kind == "u16" { 0xFFFF } else { 0xFF };
    literals.iter().all(|&v| (0..=limit).contains(&v)).then_some(kind)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let body = &t[part.opening..part.end];
    let declared = re(r"(?<![\w.>])(?:s32|u32|int|unsigned int)\s+(?P<n>[A-Za-z_]\w*)\s*;");
    let locals: Vec<(String, &str)> = declared
        .find_all(body)
        .iter()
        .filter_map(|m| {
            let local = s(&body[m[2].unwrap()..m[3].unwrap()]);
            width(body, &local).map(|k| (local, k))
        })
        .collect();
    if locals.is_empty() {
        return vec![];
    }
    let call = re(r"(?<![\w.>])(?!if\b|while\b|for\b|switch\b|sizeof\b|return\b)[A-Za-z_]\w*\s*\(");
    let mut edits: Vec<Edit> = vec![];
    for m in call.find_all(body) {
        let open = part.opening + m[1].unwrap() - 1;
        let Some(end) = close(t, open, '(', ')') else { continue };
        let inner = &t[open + 1..end - 1];
        for (a, b) in split_args(inner) {
            let argument = s(&inner[a..b]);
            let Some((_, kind)) = locals.iter().find(|(n, _)| n == argument.trim()) else { continue };
            let at = open + 1 + a + argument.chars().take_while(|c| c.is_whitespace()).count();
            if !edits.iter().any(|e| e.0 == at) {
                edits.push((at, at, cs(&format!("({kind}) "))));
            }
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![(cs(FAMILY), edit(source, &edits))];
    if edits.len() > 1 {
        out.extend(edits.iter().take(LIMIT - 1).map(|e| (cs(FAMILY), edit(source, std::slice::from_ref(e)))));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shifted_local_argument_cast.variants" => {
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
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn casts_a_shifted_word_local_where_it_is_passed() {
        let src = "void f(s32 a) {\n    u32 v;\n\n    v = (u32) ((a << 0x10) + 0xFF880000) >> 0x10;\n    if ((s32) (v << 0x10) < 0) {\n        v = 0;\n    }\n    g(0x1B, v, 2);\n}\n";
        assert_eq!(run(src), [src.replace("g(0x1B, v, 2)", "g(0x1B, (u16) v, 2)")]);
        let two = src.replace("g(0x1B, v, 2);", "g(v);\n    h(1, v);");
        assert_eq!(run(&two).len(), 3);
    }

    #[test]
    fn leaves_wider_values_alone() {
        let signed = "void f(s32 a) {\n    s32 v;\n    v = (s32) a >> 0x10;\n    g(v);\n}\n";
        assert!(run(signed).is_empty());
        let other = "void f(s32 a) {\n    u32 v;\n    v = (u32) a >> 0x10;\n    v = a;\n    g(v);\n}\n";
        assert!(run(other).is_empty());
        let stepped = "void f(s32 a) {\n    u32 v;\n    v = (u32) a >> 0x10;\n    v += 1;\n    g(v);\n}\n";
        assert!(run(stepped).is_empty());
        let large = "void f(s32 a) {\n    u32 v;\n    v = (u32) a >> 0x18;\n    v = 0x100;\n    g(v);\n}\n";
        assert!(run(large).is_empty());
    }
}
