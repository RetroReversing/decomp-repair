//! Stage two signed remainders ahead of a three-byte aggregate copy.
//! The operands and results are ordinary scalar locals. Neither remainder
//! can trap, and the aggregate read and write retain their relative order.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::jutil::{named, named_span};
use super::pattern_repairs::{re, re_m};
use super::target_guarded_record_byte_offset::{assembly_lines, plain_alias};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "early_remainders_before_aggregate_copy";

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

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn word(ident: &str) -> crate::pyre::Regex {
    re(&format!(r"\b{ident}\b"))
}

fn target_copy_after_remainder_start(asm: &[char], global: &str) -> bool {
    let ops = assembly_lines(asm);
    let shape = re_m(&format!(concat!(
        r"(?i)^lui (?P<hundred>\$\w+),(?:0x51eb|\(0x51eb851f>>16\))\n",
        r"ori (?P=hundred),(?P=hundred),(?:0x851f|\(0x51eb851f&0xffff\))\n",
        r"lui (?P<ten>\$\w+),(?:0x6666|\(0x66666667>>16\))\n",
        r"ori (?P=ten),(?P=ten),(?:0x6667|\(0x66666667&0xffff\))\n",
        r"mult (?P<input>\$\w+),(?P=hundred)\n",
        r"lui (?P<hi>\$\w+),%hi\({global}\)\n",
        r"(?:[^\n]+\n){{0,3}}addiu (?P<base>\$\w+),(?P=hi),%lo\({global}\)\n",
        r"lb (?P<b0>\$\w+),(?:0x0|0)\((?P=base)\)\n",
        r"lb (?P<b1>\$\w+),(?:0x1|1)\((?P=base)\)\n",
        r"lb (?P<b2>\$\w+),(?:0x2|2)\((?P=base)\)\n",
        r"sb (?P=b0),[^\n]+\nsb (?P=b1),[^\n]+\nsb (?P=b2),[^\n]+\n",
        r"(?:[^\n]+\n){{0,6}}mult (?P=input),(?P=ten)(?:\n|\Z)"
    ), global = global));
    shape.search(&ops, 0).is_some()
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    if flags.iter().any(|f| super::wave25a_util::bad_flag(f)
        || ["-U", "-fno-schedule-insns", "-mint64"].iter().any(|p| f.starts_with(&cs(p))))
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let context = blank(&[header, &['\n'], source].concat());
    if !plain_alias(&context, "s32", r"(?:signed\s+)?int")
        || !plain_alias(&context, "s8", r"signed\s+char")
        || re_m(r"^[ \t]*#\s*(?:include(?:_next)?|import)\b|\\[ \t]*\n|##|\b(?:asm|__asm__|__COUNTER__|__LINE__)\b")
            .search(&context, 0).is_some()
    {
        return vec![];
    }

    let signature = re(&format!(
        r"\bvoid\s+{}\s*\(\s*char\s*\*\s*{IDENT}\s*,\s*s32\s+(?P<input>{IDENT})\s*\)\s*\{{",
        string(name)
    ));
    let pre = &part.clean[..part.opening + 1];
    let Some(sig) = signature.search(pre, 0) else { return vec![] };
    let input = string(named(&signature, pre, &sig, "input").unwrap());

    let front = re(&format!(concat!(
        r"\A\s*(?P<ty>{id})\s+(?P<local>{id})\s*;\s*",
        r"s32\s+(?P<high>{id})\s*(?:,|;\s*s32)\s*(?P<low>{id})\s*;[ \t]*\n",
        r"(?P<copy>[ \t]*(?P=local)\s*=\s*(?P<global>{id})\s*;[ \t]*\n)",
        r"(?P<mods>[ \t]*(?P=high)\s*=\s*{input}\s*%\s*100\s*;[ \t]*\n",
        r"[ \t]*(?P=low)\s*=\s*{input}\s*%\s*10\s*;[ \t]*\n)"
    ), id = IDENT, input = input));
    let body = part.body();
    let Some(hit) = front.match_at(body, 0) else { return vec![] };
    let get = |k| string(named(&front, body, &hit, k).unwrap());
    let (ty, local, high, low, global) = (get("ty"), get("local"), get("high"), get("low"), get("global"));
    let names = [input.as_str(), &ty, &local, &high, &low, &global];
    if names.iter().enumerate().any(|(i, n)| names[..i].contains(n))
        || re(&format!(r"\btypedef\s+struct\s*\{{\s*s8\s+{IDENT}\s*\[\s*3\s*\]\s*;\s*\}}\s*{ty}\s*;"))
            .find_all(&context).len() != 1
        || re_m(&format!(r"^[ \t]*extern\s+{ty}\s+{global}\s*;")).find_all(&context).len() != 1
        || word(&global).find_all(&context).len() != 2
        || re_m(r"^[ \t]*#[^\n]*").find_all(&context).iter().any(|m| {
            let line = &context[m[0].unwrap()..m[1].unwrap()];
            names.iter().any(|n| word(n).search(line, 0).is_some())
                || re(r"^\s*#\s*(?:define|undef)\s+(?:s8|s32)\b").search(line, 0).is_some()
        })
        || !target_copy_after_remainder_start(asm, &global)
    {
        return vec![];
    }
    let (copy_start, copy_end) = named_span(&front, &hit, "copy").unwrap();
    let (mod_start, mod_end) = named_span(&front, &hit, "mods").unwrap();
    let base = part.opening + 1;
    let replacement = [&source[base + mod_start..base + mod_end], &source[base + copy_start..base + copy_end]].concat();
    vec![(cs(FAMILY), edit(source, &[(base + copy_start, base + mod_end, replacement)]))]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "early_remainders_before_aggregate_copy.variants" {
        return None;
    }
    let flags: Vec<_> = args.get(4).map(|f| items(f).into_iter().map(text).collect()).unwrap_or_default();
    let out = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]), &flags);
    Some(list(&out, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed char s8; typedef signed int s32;";
    const SOURCE: &str = "typedef struct { s8 bytes[3]; } Record;
extern Record defaults;
void f(char *dst, s32 n) {
    Record local;
    s32 high, low;
    local = defaults;
    high = n % 100;
    low = n % 10;
    use(dst, &local, high, low);
}
";
    const ASM: &str = "lui $v0,0x51eb
ori $v0,$v0,0x851f
lui $a0,0x6666
ori $a0,$a0,0x6667
mult $a2,$v0
lui $v0,%hi(defaults)
sra $v1,$a2,31
addiu $t3,$v0,%lo(defaults)
lb $t0,0($t3)
lb $t1,1($t3)
lb $t2,2($t3)
sb $t0,16($sp)
sb $t1,17($sp)
sb $t2,18($sp)
mfhi $t0
mult $a2,$a0
";

    fn propose(source: &str, asm: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER), &cs(asm), &[])
    }

    #[test]
    fn moves_both_nontrapping_signed_remainders_and_keeps_the_original_copy() {
        let found = propose(SOURCE, ASM);
        assert_eq!(found.len(), 1);
        let child = string(&found[0].1);
        assert!(child.contains("high = n % 100;\n    low = n % 10;\n    local = defaults;"));
        assert!(child.contains("extern Record defaults;"));
        assert!(child.contains("use(dst, &local, high, low);"));
        assert_eq!((i32::MIN % 100, i32::MIN % 10), (-48, -8));
    }

    #[test]
    fn declines_a_different_object_type_an_effectful_operand_and_missing_target_order() {
        for seed in [
            SOURCE.replace("bytes[3]", "bytes[4]"),
            SOURCE.replace("extern Record defaults;", "extern volatile Record defaults;"),
            SOURCE.replace("n % 100", "read(n) % 100"),
            SOURCE.replace("n % 10;", "n % divisor;"),
            SOURCE.replace("    local = defaults;", "    touch(&high);\n    local = defaults;"),
        ] {
            assert!(propose(&seed, ASM).is_empty(), "{seed}");
        }
        assert!(propose(SOURCE, &ASM.replace("mult $a2,$v0\n", "")).is_empty());
        assert!(propose(SOURCE, &ASM.replace("lb $t2,2($t3)", "lbu $t2,2($t3)")).is_empty());
    }
}
