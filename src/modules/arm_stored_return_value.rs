//! Rust-only repair: a `void` Thumb function whose target leaves the value it last stored in `r0` returns that value.
//!
//! The MIPS family `stored_return_value` reads `sw $v0, %lo(G)` last; on ARM the return register is `r0`, and m2c
//! drafts a function that ends `str r0, [r1]; bx lr` as `void f(void) { ...; *p = v; }`, since nothing reads `r0`
//! after the return in the function itself. agbcc then allocates the stored value wherever local-alloc puts it (the
//! address took `r0` in a 12-instruction random-number step of a GBA game, `old_agbcc -mthumb-interwork -O2`, called
//! from 51 places); the same body returning the value it stores ties the sum to `r0` and leaves the address in `r1`:
//! 30 -> 10 with `return temp;` after the store, then 0 with the multiply as the base-first shift-add
//! (`shift_add_base_first`).
//!
//! Offered only when the target's last store is from `r0`, nothing after it writes `r0` (no call, no `pop {r0}` of an
//! interworking epilogue, no branch), the function is `void`, has no `return`, and its body ends with a store
//! `LV = V;` (bare or in m2c's `do { } while (0);` fence). The stored value that is a local is returned by name, with
//! the local's type; any other value is returned through the assignment (`return LV = V;`).
use super::arm_moved_param_argument::{instruction, listed};
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_stored_return_value",
    families: &["arm_stored_return_value"],
    needs: &["source", "name", "asm"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_stored_return_value";
const CONDITIONS: [&str; 16] = ["eq", "ne", "cs", "cc", "hs", "lo", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le"];
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The instructions of the target, labels on their own line or before an instruction dropped.
fn instructions(asm: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in asm.lines() {
        let Some((mut op, mut rest)) = instruction(line) else { continue };
        while op.ends_with(':') {
            match instruction(&rest) {
                Some((o, r)) => (op, rest) = (o, r),
                None => break,
            }
        }
        if !op.ends_with(':') {
            out.push((op, rest));
        }
    }
    out
}

fn first_operand(rest: &str) -> &str {
    rest.split(',').next().unwrap_or("").trim()
}

fn is_branch(op: &str) -> bool {
    op == "b" || op == "bx" || (op.len() == 3 && op.starts_with('b') && CONDITIONS.contains(&&op[1..]))
}

/// The target's last store is from `r0` and nothing after it writes `r0` or leaves the straight path.
fn returns_stored_r0(asm: &str) -> bool {
    let code = instructions(asm);
    let Some(last) = code.iter().rposition(|(op, _)| op.starts_with("str")) else { return false };
    if first_operand(&code[last].1) != "r0" {
        return false;
    }
    for (op, rest) in &code[last + 1..] {
        let writes = match op.as_str() {
            "bl" | "blx" => true,
            "bx" => false,
            "pop" | "ldm" | "ldmia" => listed(rest).contains(&0),
            o if is_branch(o) => return false,
            o if o.starts_with("str") || o.starts_with("cmp") || o.starts_with("cmn") || o.starts_with("tst") || o == "push" => false,
            _ => first_operand(rest) == "r0",
        };
        if writes {
            return false;
        }
    }
    true
}

/// The declared type of local `word` in the body, when it is a plain (non-pointer) declaration.
fn local_type(body: &[char], word: &str) -> Option<String> {
    let decl = re(&format!(r"(?:^|[;{{}}])\s*((?:(?:unsigned|signed|const|volatile)\s+)*{IDENT})\s+{word}\s*[;=]"));
    let hit = decl.search(body, 0)?;
    let kind = s(group(body, &hit, 1));
    (!kind.contains("volatile")).then_some(kind)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let Some((start, _)) = find(source, name) else { return vec![] };
    let t = &part.clean;
    let head = re(&format!(r"^\s*(?:static\s+)?(void)\s+{}\s*\(", s(&escape(name))));
    let Some(found) = head.search(&t[start..part.opening], 0) else { return vec![] };
    let void_at = start + span(&found, 1).0;
    // `end` is past the closing brace and the newline after it.
    let Some(close) = (part.opening + 1..part.end).rev().find(|&i| t[i] == '}') else { return vec![] };
    let body = &t[part.opening + 1..close];
    if !finditer(&re(r"\breturn\b"), body, 0, body.len()).is_empty() || !returns_stored_r0(&s(asm)) {
        return vec![];
    }
    let store = r"(?P<lv>[^;{}=]*[^;{}=+\-*/%&|^<>!\s])\s*=(?!=)\s*(?P<val>[^;{}]+?)\s*;";
    let fenced = re(&format!(r"(?P<all>do\s*\{{\s*{store}\s*\}}\s*while\s*\(\s*0\s*\)\s*;)\s*$"));
    let bare = re(&format!(r"(?:^|[;{{}}])\s*(?P<all>{store})\s*$"));
    let Some(hit) = fenced.search(body, 0).or_else(|| bare.search(body, 0)) else { return vec![] };
    let g = |m: &str| -> usize {
        let names = if fenced.search(body, 0).is_some() { &fenced.names } else { &bare.names };
        names[m]
    };
    let at = |k: usize| -> (usize, usize) {
        let (a, b) = span(&hit, k);
        (part.opening + 1 + a, part.opening + 1 + b)
    };
    let (all_start, all_end) = at(g("all"));
    let lv = s(&source[at(g("lv")).0..at(g("lv")).1]).trim().to_string();
    let val = s(&source[at(g("val")).0..at(g("val")).1]).trim().to_string();
    if lv.contains('(') && !lv.starts_with('*') && !lv.contains("->") && !lv.contains('[') {
        return vec![];
    }
    let line = t[..all_start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent: String = t[line..all_start].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    let plain_value = re(&format!(r"^{IDENT}$")).search(&cs(&val), 0).is_some();
    let mut out: Vec<(Text, Text)> = vec![];
    if plain_value {
        if let Some(kind) = local_type(body, &val) {
            let insertion = format!("\n{indent}return {val};");
            out.push((cs(FAMILY), edit(source, &[(void_at, void_at + 4, cs(&kind)), (all_end, all_end, cs(&insertion))])));
        }
    }
    // The value through the assignment: its type is the store's (a cast's pointee or a declared global), else s32.
    let cast = re(r"^\*\s*\(\s*((?:(?:unsigned|signed|const)\s+)*[A-Za-z_]\w*)\s*\*\s*\)").search(&cs(&lv), 0);
    let kind = match (&cast, re(&format!(r"^{IDENT}$")).search(&cs(&lv), 0)) {
        (Some(c), _) => s(group(&cs(&lv), c, 1)),
        (None, Some(_)) => {
            let declared = re(&format!(r"\bextern\s+((?:(?:unsigned|signed)\s+)*{IDENT})\s+{lv}\s*;")).search(t, 0);
            declared.map_or("s32".to_string(), |d| s(group(t, &d, 1)))
        }
        _ => "s32".to_string(),
    };
    if kind.contains("volatile") || matches!(kind.as_str(), "f32" | "f64" | "float" | "double") {
        return out;
    }
    let text = format!("return {lv} = {val};");
    let child = (cs(FAMILY), edit(source, &[(void_at, void_at + 4, cs(&kind)), (all_start, all_end, cs(&text))]));
    if !out.contains(&child) {
        out.push(child);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_stored_return_value.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "\tthumb_func_start f\nf:\n\tldr r1, _0800000C @ =0x03000B34\n\tldr r0, [r1, #0x00]\n\tlsls r2, r0, #0x03\n\tadds r0, r0, r2\n\tldr r2, _08000010 @ =0x3FFFFFDD\n\tadds r0, r0, r2\n\tstr r0, [r1, #0x00]\n\tbx lr\n_0800000C: .4byte 0x03000B34\n_08000010: .4byte 0x3FFFFFDD\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn returns_the_fenced_local_it_stores_last() {
        let src = "void f(void) {\n    s32 temp;\n    temp = (*(s32 *)0x03000B34 * 9) + 0x3FFFFFDD;\n    do { *(s32 *)0x03000B34 = temp; } while (0);\n}\n";
        let out = run(src, ASM);
        assert_eq!(out[0], "s32 f(void) {\n    s32 temp;\n    temp = (*(s32 *)0x03000B34 * 9) + 0x3FFFFFDD;\n    do { *(s32 *)0x03000B34 = temp; } while (0);\n    return temp;\n}\n");
        assert_eq!(out[1], "s32 f(void) {\n    s32 temp;\n    temp = (*(s32 *)0x03000B34 * 9) + 0x3FFFFFDD;\n    return *(s32 *)0x03000B34 = temp;\n}\n");
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn returns_an_expression_through_the_assignment_with_the_global_type() {
        let src = "extern u32 gSeed;\nvoid f(void) {\n    gSeed = gSeed * 9 + 0x3FFFFFDD;\n}\n";
        assert_eq!(run(src, ASM), vec!["extern u32 gSeed;\nu32 f(void) {\n    return gSeed = gSeed * 9 + 0x3FFFFFDD;\n}\n"]);
    }

    #[test]
    fn leaves_a_target_that_overwrites_r0_or_stores_another_register() {
        let src = "void f(void) {\n    s32 temp;\n    temp = 1;\n    *(s32 *)0x03000B34 = temp;\n}\n";
        assert_eq!(run(src, ASM).len(), 2);
        assert!(run(src, &ASM.replace("str r0, [r1", "str r2, [r1")).is_empty());
        assert!(run(src, &ASM.replace("\tbx lr\n", "\tpop {r0}\n\tbx r0\n")).is_empty());
        assert!(run(src, &ASM.replace("\tbx lr\n", "\tbl g\n\tbx lr\n")).is_empty());
        assert!(run(src, "").is_empty());
    }

    #[test]
    fn leaves_a_function_that_returns_or_ends_with_something_else() {
        assert!(run("s32 f(void) {\n    *(s32 *)0x03000B34 = 1;\n    return 1;\n}\n", ASM).is_empty());
        assert!(run("void f(void) {\n    *(s32 *)0x03000B34 = 1;\n    g();\n}\n", ASM).is_empty());
        assert!(run("void f(void) {\n    x += 1;\n}\n", ASM).is_empty());
    }
}
