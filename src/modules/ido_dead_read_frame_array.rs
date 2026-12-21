//! Rust-only repair: the locals only dead code reads, when IDO's frame is larger than the draft's and nothing touches
//! the extra room.
//!
//! ```text
//! void boot(void) {                 void boot(void) {
//!                                       u32 argbuf[20];
//!     init();                ->
//!                                       if (argbuf[0]) { }
//!     start(&thread);                   init();
//! }                                     start(&thread);
//!                                   }
//! ```
//!
//! Why (N64 `ido-7.1 -O2 -mips2 -G 0 -non_shared`, a game's 24-instruction boot function, 2 -> 0: every instruction
//! right, `addiu $sp, -0x70` against `-0x20`). IDO at -O2 gives the locals no room at all while none of them is in
//! memory, so an unused array (what `frame_gap_scaffold` and `stack_gap_padding` declare) changes nothing. One access
//! to an array element that is still there when the frame is laid out makes every declared local count, scalars in
//! registers included, and an empty test of the element (or its assignment to itself) leaves no instruction. A read
//! into an unused local, a store that is never read, `if (0)` and a test of a constant local are all gone too early:
//! each kept the small frame. That is how the SDK demos' boot function, whose argument parsing (`int i; char *ap;
//! u32 *argp; u32 argbuf[16];`) is compiled out, keeps its 0x50 bytes.
//!
//! The room is read from the target: IDO saves registers right above the outgoing arguments and puts locals above
//! them, so what is left between the highest `$sp` access and the frame's top is locals nobody reads. GCC saves
//! registers at the top of the frame, so there the room is 0 and nothing is offered.
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "ido_dead_read_frame_array";
const LARGEST: i64 = 0x400;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    let (sign, t) = t.strip_prefix('-').map_or((1, t), |r| (-1, r));
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok().map(|v| sign * v),
        None => t.parse::<i64>().ok().map(|v| sign * v),
    }
}

/// Bytes between the highest `$sp` access and the top of the target's frame; 0 when there is no such room, when a
/// stack object's address is taken (a local is in memory already) or when the highest access is not a saved register.
fn unread_room(asm: &str) -> i64 {
    let mut frame = 0;
    let mut top = 0; // end of the highest access inside the frame
    let mut saved = false;
    for line in asm.lines() {
        // drop splat's `/* offset address word */` prefix
        let code = line.rsplit("*/").next().unwrap_or("").trim();
        let Some((op, rest)) = code.split_once(char::is_whitespace) else { continue };
        let args: Vec<&str> = rest.split(',').map(str::trim).collect();
        if matches!(op, "addiu" | "daddiu") && args.len() == 3 && args[1] == "$sp" {
            let Some(by) = number(args[2]) else { return 0 };
            if args[0] != "$sp" {
                return 0;
            }
            if by < 0 && frame == 0 {
                frame = -by;
            }
            continue;
        }
        if args[1..].contains(&"$sp") {
            return 0; // `addu $t0, $sp, $t1`, `move $a0, $sp`: an indexed or whole stack object
        }
        let Some(at) = args.last().and_then(|a| a.strip_suffix("($sp)")) else { continue };
        let Some(offset) = number(if at.is_empty() { "0" } else { at }) else { return 0 };
        if offset >= frame {
            continue; // an argument the caller passed
        }
        let end = offset + if matches!(op, "sd" | "ld" | "sdc1" | "ldc1") { 8 } else { 4 };
        if end > top {
            top = end;
            let r = args[0];
            saved = matches!(r, "$ra" | "$fp" | "$s8" | "$gp")
                || r.strip_prefix("$s").is_some_and(|n| matches!(n.parse::<u8>(), Ok(0..=7)))
                || r.strip_prefix("$f").is_some_and(|n| matches!(n.parse::<u8>(), Ok(20..=31)));
        }
    }
    if saved { frame - (top + 7) / 8 * 8 } else { 0 }
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let asm: String = asm.iter().collect();
    let room = unread_room(&asm);
    if !(8..=LARGEST).contains(&room) {
        return vec![];
    }
    let clean = &part.clean;
    // `end` is past the newline that follows the closing brace; the body ends at the brace.
    let Some(body_end) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let ends = declaration_ends(&part);
    let after = ends.last().copied().unwrap_or(part.opening + 1);
    // A declaration this does not parse (`s32 a, b;`) would come after the read, which C89 refuses.
    if re(r"\s*(?!return\b|goto\b)[A-Za-z_]\w*[ \t]+\**[ \t]*[A-Za-z_]\w*[ \t]*[,;=\[]").match_at(clean, after).is_some() {
        return vec![];
    }
    let decls = &clean[part.opening + 1..after];
    let code: String = clean[after..body_end].iter().collect();
    let names_in_code = |n: &str| re(&format!(r"\b{n}\b")).search(&cs(&code), 0).is_some();

    // Local arrays: one that is declared and never named only needs the read; one in use is in memory already.
    let mut unused: Vec<String> = vec![];
    for m in finditer(&re(r"\b(?:u8|s8|u16|s16|u32|s32|f32|int|long|char|short|float)[ \t]+(\w+)\[\w+\][ \t]*;"), decls, 0, decls.len()) {
        let array: String = group(decls, &m, 1).iter().collect();
        if names_in_code(&array) {
            return vec![];
        }
        unused.push(array);
    }

    let mut declared: Vec<Edit> = vec![];
    let array = if let Some(first) = unused.first() {
        first.clone()
    } else {
        // Every other local counts too once one is in memory, so the array has only the rest of the room.
        let mut words = room / 4;
        for m in finditer(&re(r"([^;]*);"), decls, 0, decls.len()) {
            let one: String = group(decls, &m, 1).iter().collect();
            if one.contains('[') || one.contains("struct") || one.contains("union") {
                return vec![]; // an aggregate whose size is not known here
            }
            let wide = ["f64", "double", "s64", "u64", "long long"].iter().any(|t| one.contains(t)) && !one.contains('*');
            words -= if wide { 2 } else { 1 };
        }
        if words < 1 || names_in_code("argbuf") {
            return vec![];
        }
        declared.push((after, after, cs(&format!("\n    u32 argbuf[{words}];"))));
        "argbuf".to_string()
    };

    let test = format!("\n    if ({array}[0]) {{ }}");
    let itself = format!("\n    {array}[0] = {array}[0];");
    let mut places = vec![(after, &test), (after, &itself)];
    // The test ends a block, so where it stands can move a delay slot: the end of the body is the other place.
    let last = clean[..body_end].iter().rposition(|c| !c.is_whitespace()).map_or(after, |p| p + 1);
    if last > after && re(r"\breturn\b[^;]*;\s*\Z").search(&clean[after..body_end], 0).is_none() {
        places.insert(1, (last, &test));
    }
    places
        .into_iter()
        .map(|(at, read)| {
            let mut edits = declared.clone();
            if at == after && !edits.is_empty() {
                edits[0].2.extend(read.chars());
            } else {
                edits.push((at, at, cs(read)));
            }
            (cs(FAMILY), edit(source, &edits))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_dead_read_frame_array.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "addiu $sp, $sp, -0x70\nsw $ra, 0x1C($sp)\njal init\nnop\nsw $t8, 0x14($sp)\njal start\n\
                       lw $ra, 0x1C($sp)\naddiu $sp, $sp, 0x70\njr $ra\nnop\n";
    const PLAIN: &str = "void boot(void) {\n    init();\n    start(5);\n}\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("boot"), &cs(asm)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn an_array_as_big_as_the_room_and_a_test_that_leaves_no_code() {
        assert_eq!(
            run(PLAIN, ASM),
            [
                "void boot(void) {\n    u32 argbuf[20];\n    if (argbuf[0]) { }\n    init();\n    start(5);\n}\n",
                "void boot(void) {\n    u32 argbuf[20];\n    init();\n    start(5);\n    if (argbuf[0]) { }\n}\n",
                "void boot(void) {\n    u32 argbuf[20];\n    argbuf[0] = argbuf[0];\n    init();\n    start(5);\n}\n",
            ]
        );
    }

    #[test]
    fn declared_scalars_take_their_share() {
        let src = PLAIN.replace("{\n    init", "{\n    s32 top;\n    f64 d;\n\n    init");
        let got = run(&src, ASM);
        assert!(got[0].contains("f64 d;\n    u32 argbuf[17];\n    if (argbuf[0]) { }\n\n    init"), "{}", got[0]);
    }

    #[test]
    fn an_array_declared_and_never_read_is_the_one_tested() {
        let src = PLAIN.replace("{\n    init", "{\n    char *ap;\n    s32 pad[19];\n    init");
        let got = run(&src, ASM);
        assert!(got[0].contains("s32 pad[19];\n    if (pad[0]) { }\n    init"), "{}", got[0]);
        assert!(!got[0].contains("argbuf"));
    }

    #[test]
    fn no_room_or_a_local_in_memory_offers_nothing() {
        // the frame IDO makes for the calls alone
        assert!(run(PLAIN, &ASM.replace("0x70", "0x20")).is_empty());
        // GCC: the saved register at the top of the frame
        assert!(run(PLAIN, &ASM.replace("0x1C($sp)", "0x68($sp)")).is_empty());
        // a stack object is used
        assert!(run(PLAIN, &ASM.replace("nop\nsw", "addiu $a0, $sp, 0x24\nsw")).is_empty());
        assert!(run(PLAIN, &ASM.replace("nop\nsw", "sw $t0, 0x30($sp)\nsw")).is_empty());
        assert!(run(&PLAIN.replace("{\n    init", "{\n    s32 a[4];\n    a[0] = 1;\n    init"), ASM).is_empty());
        assert!(run(PLAIN, "").is_empty());
    }

    #[test]
    fn declarations_it_cannot_size_or_place_after_decline() {
        assert!(run(&PLAIN.replace("{\n    init", "{\n    s32 a, b;\n    init"), ASM).is_empty());
        assert!(run(&PLAIN.replace("{\n    init", "{\n    struct T t;\n    init"), ASM).is_empty());
    }

    #[test]
    fn nothing_is_put_after_a_return() {
        let got = run("s32 boot(void) {\n    init();\n    return 1;\n}\n", ASM);
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|c| c.ends_with("return 1;\n}\n")));
    }
}
