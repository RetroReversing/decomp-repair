//! declaration_front: one declaration line of a function's leading declarations moved to the front of them.
//!
//! KMC GCC 2.7.2 -O1 (a 1311-instruction N64 car-collision pass, four loops over six cars): reload gives spilled
//! pseudos their stack slots in pseudo-number order, and a local's pseudo is numbered where it is declared. Four
//! floats the target spills at 0x14..0x2C sat at 0x1C..0x34 with a pointer declared above them taking 0x14; written
//! with `f32 rAx, rAz, rBx, rBz;` first, every slot was the target's (32 stack rows, 312 -> 280). No family moved a
//! declaration ahead of the others (`priority_tie_declaration_order` swaps two of one type for global.c's tie).
//!
//! On arm a run of two or more neighbouring declarations of one scalar type is moved to the front too, the longest runs
//! last. gcse numbers an expression's register by its hash, which counts up with the operand's pseudo and wraps, so two
//! products kept across a call (`i * 4`, `n * 4`) take each other's stack slots when the wrap falls between `i` and `n`:
//! moving a few declarations from behind them to the front (or from between them) moves the wrap, and the locals that
//! are spilled themselves keep their order. A GBA spawner (agbcc -O2) with only those four rows left: 4 -> 0 from each of
//! six orders tried, where one line moved, or two exchanged, reached it from four.
use super::csource::find;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "declaration_front";
const LIMIT: usize = 48;
const RUNS: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "arch"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const KEYWORDS: &[&str] = &["return", "goto", "break", "continue", "case", "default", "if", "else", "for", "while", "do", "switch", "typedef"];

/// A plain local declaration line: `T a;`, `T *a, b;` (no initialiser, no call, no array of unknown shape matters).
pub(crate) fn is_declaration(line: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('=') || t.contains('(') || t.contains('{') || t.contains('}') {
        return false;
    }
    let body = &t[..t.len() - 1];
    let mut words = body.split(|c: char| c.is_whitespace() || c == '*' || c == ',').filter(|w| !w.is_empty());
    let Some(first) = words.next() else { return false };
    if KEYWORDS.contains(&first) || !first.chars().next().map_or(false, |c| c.is_alphabetic() || c == '_') {
        return false;
    }
    words.next().is_some()
}

/// (index of first declaration line, index past the last) among the body's lines, plus the lines themselves.
pub(crate) fn declaration_block(body: &str) -> Option<(Vec<String>, usize, usize)> {
    declaration_block_of(body, is_declaration)
}

/// `declaration_block` with the caller's own answer to which lines are declarations.
pub(crate) fn declaration_block_of(body: &str, is_declaration: impl Fn(&str) -> bool) -> Option<(Vec<String>, usize, usize)> {
    let mut lines: Vec<String> = body.split_inclusive('\n').map(|s| s.to_string()).collect();
    let open = lines.iter().position(|l| l.contains('{'))?;
    let mut a = open + 1;
    while a < lines.len() && lines[a].trim().is_empty() {
        a += 1;
    }
    let mut b = a;
    while b < lines.len() {
        if is_declaration(&lines[b]) {
            b += 1;
            continue;
        }
        // A blank line between two declarations (a search deleted a local there) doesn't end them. It joins the line
        // above, so `lines` still concatenates to the body and offsets into it stay right.
        let Some(next) = lines[b..].iter().position(|l| !l.trim().is_empty()).map(|p| b + p) else { break };
        if b == a || next == b || !is_declaration(&lines[next]) {
            break;
        }
        let blank: String = lines.drain(b..next).collect();
        lines[b - 1].push_str(&blank);
    }
    if b == a {
        return None;
    }
    Some((lines, a, b))
}

/// The scalar integer type of a plain `T a, b;` line.
fn scalar_type(line: &str) -> Option<&str> {
    let (kind, names) = line.trim().strip_suffix(';')?.split_once(char::is_whitespace)?;
    let plain = names.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ',' || c.is_whitespace());
    (plain && matches!(kind, "s32" | "u32" | "int" | "s16" | "u16" | "s8" | "u8")).then_some(kind)
}

pub fn variants(source: &[char], name: &[char], arch: &str) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let body: String = source[s..e].iter().collect();
    let Some((lines, a, b)) = declaration_block(&body) else { return vec![] };
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut moves: Vec<(usize, usize)> = (a + 1..b).take(LIMIT).map(|k| (k, k + 1)).collect();
    if arch == "arm" {
        let one_type = |from: usize, to: usize| scalar_type(&lines[from]).is_some_and(|t| lines[from..to].iter().all(|l| scalar_type(l) == Some(t)));
        let runs = (2..b - a).flat_map(|size| (a + 1..=b - size).map(move |k| (k, k + size)));
        moves.extend(runs.filter(|&(from, to)| one_type(from, to)).take(RUNS));
    }
    for (from, to) in moves {
        let mut ls = lines.clone();
        ls[a..to].rotate_left(from - a);
        let text: String = ls.concat();
        let mut t: Vec<char> = source[..s].to_vec();
        t.extend(text.chars());
        t.extend_from_slice(&source[e..]);
        if t != source {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "declaration_front.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &a.get(2).map_or(String::new(), |t| text(t).iter().collect()));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), "mips").into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn moves_each_later_declaration_to_the_front() {
        let src = "void f(void)\n{\n    Car *carA;\n    u16 i;\n    f32 rAx, rAz, rBx, rBz;\n\n    i = 0;\n}\n";
        let out = all(src);
        assert_eq!(out.len(), 2);
        assert!(out[1].contains("{\n    f32 rAx, rAz, rBx, rBz;\n    Car *carA;\n    u16 i;\n\n    i = 0;"));
    }

    #[test]
    fn reads_past_a_blank_line_between_declarations() {
        let body = "{\n    u8 *sp34;\n    u8 *sp24;\n      \n\n    u8 *sp2C;\n\n    sp34 = 0;\n}\n";
        let (lines, a, b) = declaration_block(body).unwrap();
        assert_eq!(b - a, 3);
        assert_eq!(lines.concat(), body);
        assert_eq!(lines[b], "\n");
    }

    #[test]
    fn ignores_initialised_and_single_declarations() {
        assert!(all("void f(void)\n{\n    s32 a = 1;\n    s32 b = 2;\n    g(a, b);\n}\n").is_empty());
        assert!(all("void f(void)\n{\n    s32 a;\n    a = 1;\n}\n").is_empty());
    }

    #[test]
    fn a_run_of_one_type_moves_together_on_arm() {
        let src = "void f(void)\n{\n    u16 i;\n    u16 px, py;\n    u16 w;\n    u16 n;\n\n    i = 0;\n}\n";
        let arm = |src: &str| -> Vec<String> { variants(&cs(src), &cs("f"), "arm").into_iter().map(|(_, t)| t.iter().collect()).collect() };
        let out = arm(src);
        assert_eq!(out[..3], all(src)[..]);
        assert_eq!(out.len(), 6);
        assert!(out[3].contains("{\n    u16 px, py;\n    u16 w;\n    u16 i;\n    u16 n;\n\n"), "{}", out[3]);
        assert!(out[5].contains("{\n    u16 px, py;\n    u16 w;\n    u16 n;\n    u16 i;\n\n"), "{}", out[5]);
        // another type, a pointer or an array ends the run
        for other in ["s16 w;", "u16 *w;", "u16 w[2];"] {
            assert_eq!(arm(&src.replace("u16 w;", other)).len(), 3, "{other}");
        }
    }

    #[test]
    fn the_runs_are_bounded() {
        let lines: String = (0..60).map(|k| format!("    u16 v{k};\n")).collect();
        assert_eq!(variants(&cs(&format!("void f(void)\n{{\n{lines}\n    v0 = 0;\n}}\n")), &cs("f"), "arm").len(), LIMIT + RUNS);
    }
}
