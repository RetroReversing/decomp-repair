//! Rust-only repair: three neighbouring words of one record passed as three call arguments, written as the 12-byte
//! record passed by value.
//!
//! ```c
//! t5 = *(s32 *)((s8 *)b + 0xC);
//! t6 = *(s32 *)((s8 *)b + 0x10);
//! t4 = *(s32 *)((s8 *)b + 8);
//! f(*(s32 *)((s8 *)a + 8), *(s32 *)((s8 *)a + 0xC), *(s32 *)((s8 *)a + 0x10), t4, t5, t6);
//! ```
//!
//! becomes `f(*(struct { s32 w[3]; } *)((s8 *)a + 8), *(struct { s32 w[3]; } *)((s8 *)b + 8));` with `f` declared `()`.
//! The same words arrive in the same registers and stack slots, but GCC copies each record in one move, so a word that
//! goes in `$a3` is loaded after the words stored to the stack, where separate arguments load it first. Case: a
//! 15-instruction N64 function passing two positions (KMC GCC 2.7.2 -O2): 60 -> 0.
//!
//! A rule cannot say it: the three reads come in any order, inline or through temporaries, and have to be 4 apart.
//! Only for a call whose run reaches the stack arguments, in a target that writes `0x10($sp)`, with no other call or
//! store among the arguments, and a callee the file declares with word parameters only (an `f32` or a narrow one
//! would be passed differently once the prototype is `()`).
use super::integer_repair_support::{edit, integer, split_args, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "by_value_word_runs";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "by_value_word_runs",
    families: &["by_value_word_runs"],
    needs: &["source", "name", "asm"],
    order: 159,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `(base, offset)` of one word read, `*(s32 *)((s8 *)p + 8)` or `M2C_FIELD(p, s32 *, 8)`.
fn word_read(text: &str) -> Option<(String, i128)> {
    let number = r"(0[xX][0-9A-Fa-f]+|\d+)";
    let word = r"(?:s32|u32|int|M2C_UNK)";
    let chars = cs(text.trim());
    for pattern in [
        format!(r"\A\*\s*\(\s*{word}\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*(?:\(\s*)?({IDENT})(?:\s*\))?\s*(?:\+\s*{number}\s*)?\)\Z"),
        format!(r"\AM2C_FIELD\s*\(\s*({IDENT})\s*,\s*{word}\s*\*\s*,\s*{number}\s*\)\Z"),
    ] {
        if let Some(m) = re(&pattern).search(&chars, 0) {
            let base = st(group(&chars, &m, 1));
            let at = group(&chars, &m, 2);
            let offset = if at.is_empty() { 0 } else { integer(at)? };
            return Some((base, offset));
        }
    }
    None
}

/// An argument that writes nothing: no call, assignment or step, so reads may move to where it is evaluated.
fn steady(arg: &str) -> bool {
    let chars = cs(arg);
    let call = re(&format!(r"(?<!\w)(?!M2C_FIELD\b|sizeof\b){IDENT}\s*\(|\)\s*\(\s*\)|\+\+|--|(?<![=!<>])=(?!=)"));
    // `(s8 *)` and `((s8 *)p + 8)` are casts and groups, not calls.
    call.search(&chars, 0).is_none()
}

/// The callee's declaration in the file, when every parameter it names is one word: the text between its parentheses.
fn word_prototype(clean: &[char], callee: &str, before: usize) -> Option<(usize, usize)> {
    let name = st(&escape(&cs(callee)));
    let pattern = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?{IDENT}[ \t]*\**[ \t]*\b{name}[ \t]*\(([^;{{}}()]*)\)[ \t]*;"));
    let hit = finditer(&pattern, clean, 0, before).into_iter().next()?;
    let (a, b) = (hit[2]?, hit[3]?);
    let list = st(&clean[a..b]);
    let word = re(&format!(r"\A\s*(?:const\s+)?(?:(?:s32|u32|int|long|M2C_UNK)(?:\s+{IDENT})?|(?:{IDENT}\s+)*{IDENT}\s*\*[\s*]*(?:{IDENT})?)\s*\Z"));
    let ok = list.trim().is_empty()
        || list.trim() == "void"
        || list.split(',').all(|p| word.search(&cs(p), 0).is_some());
    ok.then_some((a, b))
}

/// `variants(source, name, asm)`: each call with such runs, every run of it written as a record.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if !st(asm).contains(", 0x10($sp)") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let call = re_m(&format!(r"^[ \t]*(?:{IDENT}[ \t]*=[ \t]*)?({IDENT})[ \t]*\(([^;{{}}]*)\)[ \t]*;"));
    let assign = re(&format!(r"\A[ \t]*({IDENT})[ \t]*=(?!=)([^;{{}}]*);[ \t]*\n?\Z"));
    let mut out = vec![];
    for hit in finditer(&call, clean, part.opening, part.end) {
        let callee = st(group(clean, &hit, 1));
        let (a0, a1) = (hit[4].unwrap(), hit[5].unwrap());
        let spans: Vec<(usize, usize)> = split_args(&clean[a0..a1]).iter().map(|&(x, y)| (a0 + x, a0 + y)).collect();
        if spans.len() < 5 {
            continue;
        }
        let args: Vec<String> = spans.iter().map(|&(x, y)| st(&clean[x..y]).trim().to_string()).collect();
        if !args.iter().all(|a| steady(a)) {
            continue;
        }
        // The unbroken run of assignments right above the call: (name, value, line).
        let mut staged: Vec<(String, String, (usize, usize))> = vec![];
        let mut end = hit[0].unwrap();
        while end > part.opening + 1 {
            let start = clean[..end - 1].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let line = &clean[start..end];
            let Some(m) = assign.search(line, 0) else { break };
            let (t, v) = (st(group(line, &m, 1)), st(group(line, &m, 2)));
            if !steady(&v) || staged.iter().any(|(n, ..)| *n == t) {
                break;
            }
            staged.push((t, v, (start, end)));
            end = start;
        }
        // A temporary counts only when the assignment and this argument are all the body says of it.
        let mentions = |t: &str| {
            let word = re(&format!(r"(?<![\w.>]){}(?!\w)", st(&escape(&cs(t)))));
            word.find_all(&clean[part.opening..part.end]).len()
        };
        let declaration = |t: &str| {
            let word = st(&escape(&cs(t)));
            re_m(&format!(r"^[ \t]*(?:s32|u32|int|M2C_UNK)[ \t]+{word}[ \t]*;[ \t]*\n"))
        };
        let mut reads: Vec<Option<(String, i128, Option<usize>)>> = vec![];
        for arg in &args {
            if let Some((base, offset)) = word_read(arg) {
                reads.push(Some((base, offset, None)));
                continue;
            }
            let found = staged.iter().position(|(t, ..)| t == arg).and_then(|k| {
                let declared = finditer(&declaration(arg), clean, part.opening, part.end).len();
                if declared != 1 || mentions(arg) != 3 {
                    return None;
                }
                word_read(&staged[k].1).map(|(base, offset)| (base, offset, Some(k)))
            });
            reads.push(found);
        }
        let mut runs: Vec<usize> = vec![];
        let mut i = 0;
        while i + 3 <= reads.len() {
            let run = match (&reads[i], &reads[i + 1], &reads[i + 2]) {
                (Some(a), Some(b), Some(c)) => a.0 == b.0 && a.0 == c.0 && b.1 == a.1 + 4 && c.1 == a.1 + 8,
                _ => false,
            };
            if run {
                runs.push(i);
                i += 3;
            } else {
                i += 1;
            }
        }
        // Words 4 and on are stack arguments; wholly in registers the two spellings load alike.
        if !runs.iter().any(|&i| i + 2 >= 4) {
            continue;
        }
        let Some((p0, p1)) = word_prototype(clean, &callee, part.opening) else { continue };
        // A temporary that is not part of a run keeps its assignment; the ones folded in must be all of the run above the call.
        let used: Vec<usize> = runs.iter().flat_map(|&i| (i..i + 3).filter_map(|j| reads[j].as_ref().and_then(|r| r.2))).collect();
        if (0..staged.len()).any(|k| !used.contains(&k) && used.iter().any(|&u| u > k)) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        for &i in &runs {
            let (base, offset, _) = reads[i].as_ref().unwrap();
            let at = if *offset == 0 { String::new() } else { format!(" + 0x{offset:X}") };
            let record = format!("*(struct {{ s32 w[3]; }} *)((s8 *){base}{at})");
            let lead = if i == 0 { "" } else { " " };
            edits.push((spans[i].0, spans[i + 2].1, cs(&format!("{lead}{record}"))));
        }
        for &k in &used {
            let (t, _, line) = &staged[k];
            edits.push((line.0, line.1, vec![]));
            for d in finditer(&declaration(t), clean, part.opening, part.end) {
                edits.push((d[0].unwrap(), d[1].unwrap(), vec![]));
            }
        }
        if p1 > p0 {
            edits.push((p0, p1, vec![]));
        }
        edits.sort_by_key(|e| e.0);
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "by_value_word_runs.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 g(s32, s32, s32, s32, s32, s32);

void f(void *a, void *b) {
    s32 t5;
    s32 t6;
    s32 t4;
    t5 = *(s32 *)((s8 *)b + 0x2C);
    t6 = *(s32 *)((s8 *)b + 0x30);
    t4 = *(s32 *)((s8 *)b + 0x28);
    g(*(s32 *)((s8 *)a + 8), M2C_FIELD(a, s32 *, 0xC), *(s32 *)((s8 *)a + 0x10), t4, t5, t6);
}
";
    const ASM: &str = "sw $v1, 0x10($sp)\n";

    fn texts(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn inline_and_staged_runs_become_records() {
        assert_eq!(
            texts(SRC, ASM),
            vec!["s32 g();

void f(void *a, void *b) {
    g(*(struct { s32 w[3]; } *)((s8 *)a + 0x8), *(struct { s32 w[3]; } *)((s8 *)b + 0x28));
}
"
            .to_string()]
        );
    }

    #[test]
    fn declines_without_the_evidence() {
        assert!(texts(SRC, "sw $v1, 0x14($a0)\n").is_empty());
        // A float parameter would be passed as a double to a `()` callee.
        assert!(texts(&SRC.replace("s32 g(s32,", "s32 g(f32,"), ASM).is_empty());
        // Not declared in the file.
        assert!(texts(&SRC.replace("s32 g(s32, s32, s32, s32, s32, s32);\n", ""), ASM).is_empty());
        // A call among the arguments could write the words.
        assert!(texts(&SRC.replace("M2C_FIELD(a, s32 *, 0xC)", "h(a)"), ASM).is_empty());
        // The temporary has another reader.
        assert!(texts(&SRC.replace("t4, t5, t6);\n", "t4, t5, t6);\n    k(t4);\n"), ASM).is_empty());
        // A gap in the offsets.
        let gap = SRC.replace("+ 0x2C)", "+ 0x34)").replace("+ 0x10)", "+ 0x14)");
        assert!(texts(&gap, ASM).is_empty());
    }
}
