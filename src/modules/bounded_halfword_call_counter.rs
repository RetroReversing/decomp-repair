//! Keep the signed halfword type of a bounded call-loop index on the local.
//! The call uses the index only after integer promotion in its scaled argument.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::jutil::named;
use super::pattern_repairs::{re, re_m};
use super::target_guarded_record_byte_offset::{assembly_lines, plain_alias};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "bounded_halfword_call_counter";
const LITERAL: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9][0-9]*)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm", "flags"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_has_halfword_bound(asm: &[char], bound: i128) -> bool {
    let ops = assembly_lines(asm);
    let shape = re_m(&format!(concat!(
        r"^sll (?P<r>\$\w+),(?P=r),(?:16|0x10)\n",
        r"sra (?P=r),(?P=r),(?:16|0x10)\n",
        r"slti (?P=r),(?P=r),(?P<bound>{num})\n",
        r"bnez (?P=r),[^\n]+$"
    ), num = LITERAL));
    shape.find_all(&ops).iter().any(|hit| {
        named(&shape, &ops, hit, "bound").and_then(integer) == Some(bound)
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    if flags.iter().any(|f| super::wave25a_util::bad_flag(f)
        || ["-U", "-mint64", "-std=c++", "-std=gnu++"].iter().any(|p| f.starts_with(&cs(p))))
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let context = blank(&[header, &['\n'], source].concat());
    if !plain_alias(&context, "s32", r"(?:signed\s+)?int")
        || !plain_alias(&context, "s16", r"(?:signed\s+)?short(?:\s+int)?")
        || re_m(r"^[ \t]*#\s*(?:include(?:_next)?|import)\b|\\[ \t]*\n|^[ \t]*#\s*(?:define|undef)\s+(?:s16|s32)\b|##|\b(?:asm|__asm__)\b")
            .search(&context, 0).is_some()
    {
        return vec![];
    }

    // Limit the body to a direct call with one scaled integer argument. All
    // other arguments are simple names, symbol addresses, or integer literals.
    let shape = re(&format!(concat!(
        r"\A\s*(?P<type>s32)\s+(?P<index>{id})\s*=\s*0\s*;",
        r"(?:\s*\*\s*{id}\s*=\s*-?{num}\s*;)?\s*do\s*\{{\s*",
        r"(?P<callee>{id})\s*\(\s*(?:(?:&?\s*{id}|-?{num})\s*,\s*)*",
        r"(?P<arg_cast>\(\s*s16\s*\)\s*)(?P=index)\s*\*\s*-?{num}\s*[+-]\s*{num}",
        r"(?:\s*,\s*(?:&?\s*{id}|-?{num}))*\s*\)\s*;\s*",
        r"(?P=index)\s*\+\+\s*;\s*\}}\s*while\s*\(\s*",
        r"(?P<test_cast>\(\s*s16\s*\)\s*)(?P=index)\s*<\s*(?P<bound>{num})\s*\)\s*;\s*\Z"
    ), id = IDENT, num = LITERAL));
    let Some(end) = super::pattern_repairs::close(&part.clean, part.opening, '{', '}') else { return vec![] };
    let body = &part.clean[part.opening + 1..end - 1];
    let Some(hit) = shape.match_at(body, 0) else { return vec![] };
    let Some(bound) = named(&shape, body, &hit, "bound").and_then(integer) else { return vec![] };
    if !(1..=32767).contains(&bound) || !target_has_halfword_bound(asm, bound) {
        return vec![];
    }
    let index: String = named(&shape, body, &hit, "index").unwrap().iter().collect();
    let callee: String = named(&shape, body, &hit, "callee").unwrap().iter().collect();
    let refs = re(&format!(r"\b{index}\b"));
    if refs.find_all(body).len() != 4
        || re_m(&format!(r"^[ \t]*#[^\n]*\b(?:{index}|{callee})\b"))
            .search(&context, 0).is_some()
    {
        return vec![];
    }

    // The call sees indices 0..bound-1, and the post-increment test sees
    // 1..bound. Both fit signed short, and multiplication still promotes to int.
    let base = part.opening + 1;
    let change = |key, replacement| {
        let (a, b) = super::jutil::named_span(&shape, &hit, key).unwrap();
        (base + a, base + b, cs(replacement))
    };
    vec![(cs(FAMILY), edit(source, &[
        change("type", "s16"),
        change("arg_cast", ""),
        change("test_cast", ""),
    ]))]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "bounded_halfword_call_counter.variants" {
        return None;
    }
    let flags: Vec<_> = args.get(4).map(|f| items(f).into_iter().map(text).collect()).unwrap_or_default();
    let out = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]), &flags);
    Some(list(&out, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef int s32; typedef signed short s16;";
    const ASM: &str = "sll $v0,$v0,16\nsra $v0,$v0,16\nslti $v0,$v0,0x22\nbnez $v0,loop\n";
    const SOURCE: &str = "void draw(s32 *out) {\n    s32 counter = 0;\n    *out = 0;\n    do {\n        item(&table, 3, (s16) counter * 7 + 15, 7);\n        counter++;\n    } while ((s16) counter < 34);\n}\n";

    fn run(source: &str, asm: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("draw"), &cs(header), &cs(asm), &[]).into_iter()
            .map(|(_, text)| text.into_iter().collect()).collect()
    }

    #[test]
    fn keeps_the_same_promoted_call_argument_and_loop_count() {
        assert_eq!(run(SOURCE, ASM, HEADER), [
            SOURCE.replace("s32 counter", "s16 counter").replace("(s16) ", "")
        ]);
    }

    #[test]
    fn checks_both_ends_of_the_signed_halfword_range() {
        for bound in ["1", "32767"] {
            assert_eq!(run(&SOURCE.replace("34", bound), &ASM.replace("0x22", bound), HEADER).len(), 1);
        }
        for bound in ["0", "32768"] {
            assert!(run(&SOURCE.replace("34", bound), &ASM.replace("0x22", bound), HEADER).is_empty());
        }
    }

    #[test]
    fn declines_escapes_other_uses_and_different_target_semantics() {
        for source in [
            SOURCE.replace("&table", "&counter"),
            SOURCE.replace("15, 7", "15, counter"),
            SOURCE.replace("counter++;", "counter += 2;"),
            SOURCE.replace("counter = 0", "counter = -1"),
            SOURCE.replace("(s16) counter * 7 + 15", "(s16) counter"),
            SOURCE.replace("(s16) counter < 34", "(s16) counter < 33"),
        ] {
            assert!(run(&source, ASM, HEADER).is_empty(), "{source}");
        }
        assert!(run(SOURCE, &ASM.replace("sra", "srl"), HEADER).is_empty());
        assert!(run(SOURCE, ASM, &HEADER.replace("signed short", "unsigned short")).is_empty());
    }
}
