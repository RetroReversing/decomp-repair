//! A run of word parameters that the decompiler read one by one and stored to consecutive offsets, written back as the
//! by-value record the callee assigned whole.
//!
//! ```text
//! void f(u8 *p, s32 a1, s32 a2, s32 a3, s32 a4, s32 a5) {     ->  void f(u8 *p, s32 a1, s32 a2, s32 a3, R2 rec4) {
//!     *(s32 *)((u8 *)p + 0x8) = a4;                                   *(R2 *)((u8 *)p + 0x8) = rec4;
//!     *(s32 *)((u8 *)p + 0xC) = a5;
//! ```
//!
//! Passed by value, a record's stack words are block-moved: `lw` of several consecutive words into consecutive
//! registers, then `sw` of them to consecutive offsets. Scalars are each loaded and stored on their own (and often held
//! in saved registers). The group sizes are read from those runs in the target's assembly. A constructor of an N64
//! bowling game (SN GCC 2.8.1): 3541 with scalars, 0 with the records.
use super::csource::find;
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "word_params_to_struct_by_value",
    families: &["word_params_to_struct_by_value"],
    needs: &["source", "name", "asm"],
    order: 121,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "word_params_to_struct_by_value";
/// Marks a store folded into the record's assignment.
const DROPPED: &str = "\0";

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn number(text: &str) -> Option<i64> {
    let t = text.trim();
    if t.is_empty() {
        return Some(0);
    }
    match t.strip_prefix("0x") {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// `$reg, off($base)` of a load or a store.
fn memory(args: &str) -> Option<(&str, i64, &str)> {
    let (register, rest) = args.split_once(',')?;
    let (offset, base) = rest.trim().strip_suffix(')')?.split_once('(')?;
    Some((register.trim(), number(offset)?, base.trim()))
}

/// (stack offset, destination offset, words) of every run of `lw`s off `$sp` stored in order to consecutive words.
fn runs(asm: &[char]) -> Vec<(i64, i64, usize)> {
    let code: Vec<(String, String)> = instructions(asm).into_iter().map(|(op, a)| (op, a.iter().collect())).collect();
    let mut out = vec![];
    let mut i = 0;
    while i < code.len() {
        let mut loads: Vec<(&str, i64)> = vec![];
        while let Some((op, args)) = code.get(i + loads.len()) {
            let Some((register, offset, "$sp")) = memory(args) else { break };
            if op != "lw" || loads.last().is_some_and(|&(_, last)| offset != last + 4) {
                break;
            }
            loads.push((register, offset));
        }
        let n = loads.len();
        if n < 2 {
            i += 1;
            continue;
        }
        let mut first: Option<(i64, &str)> = None;
        let stored = loads.iter().enumerate().all(|(k, &(register, _))| {
            let Some((op, args)) = code.get(i + n + k) else { return false };
            let Some((from, offset, base)) = memory(args) else { return false };
            let (start, held) = *first.get_or_insert((offset, base));
            op == "sw" && from == register && base == held && base != "$sp" && offset == start + 4 * k as i64
        });
        if let (true, Some((destination, _))) = (stored, first) {
            out.push((loads[0].1, destination, n));
        }
        i += n;
    }
    out
}

/// The whole-word occurrences of `word` in `text`.
fn hits(text: &str, word: &str) -> usize {
    text.match_indices(word)
        .filter(|(i, _)| !text[..*i].ends_with(is_ident) && !text[i + word.len()..].starts_with(is_ident))
        .count()
}

/// `*(s32 *)((u8 *)p + 0x8) = a4;` as (base, offset).
fn store(line: &str, value: &str) -> Option<(String, i64)> {
    let target = line.trim().strip_suffix(&format!(" = {value};"))?;
    let target = target.strip_prefix("*(s32 *)((u8 *)").or_else(|| target.strip_prefix("*(u32 *)((u8 *)"))?;
    let (base, offset) = target.strip_suffix(')')?.split_once(" + ")?;
    base.chars().all(is_ident).then_some((base.to_string(), number(offset)?))
}

fn rewrite(source: &[char], name: &[char], asm: &[char]) -> Option<String> {
    let (fs, fe) = find(source, name)?;
    let head: String = source[..fs].iter().collect();
    let function: String = source[fs..fe].iter().collect();
    let tail: String = source[fe..].iter().collect();
    let name: String = name.iter().collect();
    // another declaration of the function would keep the flat prototype
    if hits(&head, &name) + hits(&tail, &name) + hits(&function, &name) != 1 {
        return None;
    }
    let brace = function.find('{')?;
    let (signature, body) = function.split_at(brace);
    let open = signature.find('(')?;
    let close = signature.rfind(')')?;
    let params: Vec<&str> = signature[open + 1..close].split(',').map(str::trim).collect();
    let names: Vec<&str> = params.iter().map(|p| p.rsplit([' ', '*']).next().unwrap_or("")).collect();
    // a double or a record would move every later parameter's home
    if params.iter().any(|p| ["f64", "double", "s64", "u64", "struct", "..."].iter().any(|w| p.contains(w))) {
        return None;
    }

    let mut lines: Vec<String> = body.split('\n').map(str::to_string).collect();
    let mut kept: Vec<String> = params.iter().map(|p| p.to_string()).collect();
    let mut sizes: Vec<usize> = vec![];
    let mut removed: Vec<usize> = vec![];
    let mut found = runs(asm);
    found.sort_unstable();
    for (stack, destination, words) in found {
        let first = (stack / 4) as usize;
        if stack % 4 != 0 || first < 4 || first + words > params.len() {
            continue;
        }
        let members = &names[first..first + words];
        let word = |p: &&str| p.starts_with("s32 ") || p.starts_with("u32 ");
        if !params[first..first + words].iter().all(word) || members.iter().any(|m| hits(body, m) != 1) {
            continue;
        }
        let at: Vec<usize> = members
            .iter()
            .enumerate()
            .filter_map(|(k, m)| {
                lines.iter().position(|l| store(l, m).is_some_and(|(_, offset)| offset == destination + 4 * k as i64))
            })
            .collect();
        if at.len() != words || at.windows(2).any(|w| w[1] != w[0] + 1) {
            continue;
        }
        let bases: Vec<String> = at.iter().zip(members).filter_map(|(&l, m)| store(&lines[l], m).map(|s| s.0)).collect();
        if bases.iter().any(|b| *b != bases[0]) {
            continue;
        }
        let record = format!("rec{first}");
        if hits(&function, &record) != 0 {
            return None;
        }
        let indent: String = lines[at[0]].chars().take_while(|c| c.is_whitespace()).collect();
        lines[at[0]] = format!("{indent}*(Words{words} *)((u8 *){} + 0x{destination:X}) = {record};", bases[0]);
        for &l in &at[1..] {
            lines[l] = DROPPED.into();
        }
        kept[first] = format!("Words{words} {record}");
        removed.extend(first + 1..first + words);
        if !sizes.contains(&words) {
            sizes.push(words);
        }
    }
    if sizes.is_empty() {
        return None;
    }
    let kept: Vec<String> = kept.into_iter().enumerate().filter(|(i, _)| !removed.contains(i)).map(|(_, p)| p).collect();

    sizes.sort_unstable();
    let mut out = head;
    for words in sizes {
        let kind = format!("Words{words}");
        if hits(source.iter().collect::<String>().as_str(), &kind) != 0 {
            return None;
        }
        let members: Vec<String> = (0..words).map(|k| format!("w{k}")).collect();
        out.push_str(&format!("typedef struct {{ s32 {}; }} {kind};\n", members.join(", ")));
    }
    out.push_str(&signature[..open + 1]);
    out.push_str(&kept.join(", "));
    out.push_str(&signature[close..]);
    out.push_str(&lines.into_iter().filter(|l| l != DROPPED).collect::<Vec<_>>().join("\n"));
    out.push_str(&tail);
    Some(out)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    rewrite(source, name, asm).map(|t| (cs(FAMILY), cs(&t))).into_iter().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_params_to_struct_by_value.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void *p, s32 a1, s32 a2, s32 a3, s32 a4, s32 a5) {\n    *(s32 *)((u8 *)p + 0x0) = a1;\n    *(s32 *)((u8 *)p + 0x8) = a4;\n    *(s32 *)((u8 *)p + 0xC) = a5;\n}\n";
    const ASM: &str = "lw $a3, 0x10($sp)\nlw $t0, 0x14($sp)\nsw $a3, 0x8($v0)\nsw $t0, 0xC($v0)\njr $ra\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_block_move_of_stack_words_becomes_a_record() {
        assert_eq!(
            run(SRC, ASM),
            ["typedef struct { s32 w0, w1; } Words2;\nvoid f(void *p, s32 a1, s32 a2, s32 a3, Words2 rec4) {\n    *(s32 *)((u8 *)p + 0x0) = a1;\n    *(Words2 *)((u8 *)p + 0x8) = rec4;\n}\n"]
        );
    }

    #[test]
    fn leaves_scalars_and_reused_parameters_alone() {
        assert!(run(SRC, "lw $a3, 0x10($sp)\nsw $a3, 0x8($v0)\nlw $t0, 0x14($sp)\nsw $t0, 0xC($v0)\n").is_empty());
        assert!(run(&SRC.replace("= a1;", "= a5;"), ASM).is_empty());
    }
}
