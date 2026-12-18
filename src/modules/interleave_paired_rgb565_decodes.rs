//! Reorder the channels of two independent RGB565 decodes.
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, macro_argument_mentions, view};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const NAME: &str = "interleave_paired_rgb565_decodes";
const SWAP: &str = "swap_independent_rgb565_decodes";
const ID: &str = r"[A-Za-z_][A-Za-z_0-9]*";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: NAME,
    families: &[NAME, SWAP],
    needs: &["source", "name", "header"],
    order: 139,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " & 0xF800) >> 8") || !contains(source, " & 0x7E0) >> 3") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    let header = super::csource::blank(header);
    let prefix = &clean[..part.opening];
    let context = [prefix, &['\n'], &header].concat();
    let arch = cs("mips");
    let signature = &prefix[prefix.iter().rposition(|&c| c == '(').unwrap_or(0)..];
    let qualified = re(concat!(
        r"\b(?:volatile|__volatile__?|static|extern)",
        r"(?:\s+(?:const|volatile|__volatile__?|register|static|extern))*\s+(?:s16|u16)\b",
    ));
    if body.contains(&'#')
        || contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || qualified.search(body, 0).is_some() || qualified.search(signature, 0).is_some()
        || re(r"\b(?:typedef|_Atomic|asm|__asm|__asm__|typeof|__typeof__)\b").search(body, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16|u32)\s*;").search(&context, 0).is_some()
        || [("u16", (16, false)), ("s16", (16, true)), ("u32", (32, false))].into_iter()
            .any(|(ty, bits)| scalar(&cs(ty), &context, Some(&arch), &[]) != Some(bits))
    {
        return vec![];
    }
    let defines = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\\r?\n)*");
    let definitions = defines.find_all(&context);
    let type_macro = re_m(r"^[ 	]*#[ 	]*(?:define|undef)[ 	]+(?:u16|s16|u32)\b");
    if type_macro.search(&context, 0).is_some() {
        return vec![];
    }
    let pairs = re_m(&format!(concat!(
        r"^(?=(?P<sequence>(?P<ar>[ \t]*(?P<ar_out>{id}) = (?:\((?:u16|s16)\) )?\(\(u32\) \((?P<a>{id}) & 0xF800\) >> 8\);\r?\n)",
        r"(?P<ag>[ \t]*(?P<ag_out>{id}) = \((?:u16|s16)\) \(\(u32\) \((?P=a) & 0x7E0\) >> 3\);\r?\n)",
        r"(?P<ab>[ \t]*(?P<ab_out>{id}) = \((?P=a) & 0x1F\) \* 8;\r?\n)",
        r"(?P<br>[ \t]*(?P<br_out>{id}) = (?:\((?:u16|s16)\) )?\(\(u32\) \((?P<b>{id}) & 0xF800\) >> 8\);\r?\n)",
        r"(?P<bg>[ \t]*(?P<bg_out>{id}) = \((?:u16|s16)\) \(\(u32\) \((?P=b) & 0x7E0\) >> 3\);\r?\n)",
        r"(?P<bb>[ \t]*(?P<bb_out>{id}) = \((?P=b) & 0x1F\) \* 8;\r?\n)))",
    ), id = ID));
    let mut children = Vec::new();
    let mut swapped = Vec::new();
    for hit in finditer(&pairs, clean, part.opening + 1, part.end) {
        let (start, end) = super::wave10_p_util::gspan(&hit, &pairs, "sequence").unwrap();
        if source[start..end] != clean[start..end]
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
        {
            continue;
        }
        let line = |key| {
            let (lo, hi) = super::wave10_p_util::gspan(&hit, &pairs, key).unwrap();
            &source[lo..hi]
        };
        let names = ["a", "b", "ar_out", "ag_out", "ab_out", "br_out", "bg_out", "bb_out"].map(line);
        if names.iter().enumerate().any(|(i, name)| names[..i].contains(name)) {
            continue;
        }
        let words: Vec<String> = names.iter().map(|name| name.iter().collect()).collect();
        let sensitive = re(&format!(r"\b(?:{})\b", words.join("|")));
        if definitions.iter().any(|def| sensitive.search(group(&context, def, 0), 0).is_some()) {
            continue;
        }
        if !names.iter().zip(&words).enumerate().all(|(i, (&name, word))| {
            let plain = re(&format!(r"\b(?:s16|u16)[ \t]+{word}[ \t]*;"));
            let local = finditer(&plain, clean, part.opening + 1, start).iter().any(|hit| {
                matches!(rstrip(&clean[..hit[0].unwrap()]).last(), Some(';' | '{' | '}'))
            });
            let parameter = re(&format!(r"[(,]\s*u16[ \t]+{word}[ \t]*[,)]"));
            (local || (i < 2 && parameter.search(signature, 0).is_some()))
                && declared(&part, name, start, &header).is_some_and(|(ty, stars)| {
                stars.is_empty() && (ty == cs("u16") || (i >= 2 && ty == cs("s16")))
            })
                && re(&format!(r"(?&)\s*(?:\(\s*)*{word}\b")).search(body, 0).is_none()
                && !macro_argument_mentions(&context, body, &re(&format!(r"\b{word}\b")))
        }) {
            continue;
        }
        // Each input and destination is independent. Interleaving the
        // pairs while keeping the two blue writes last changes scheduling.
        let replacement = ["br", "bg", "ar", "ag", "bb", "ab"].map(line).concat();
        children.push((cs(NAME), edit(source, &[(start, end, replacement)])));
        // The target can also compute all three channels from the second
        // captured word before it uses any channel from the first.
        let replacement = ["br", "bg", "bb", "ar", "ag", "ab"].map(line).concat();
        swapped.push((cs(SWAP), edit(source, &[(start, end, replacement)])));
        if children.len() == 8 {
            break;
        }
    }
    children.extend(swapped);
    children
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "interleave_paired_rgb565_decodes.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaves_distinct_plain_rgb565_decodes() {
        let head = "void process(u16 a, u16 b) {\nu16 ar;\ns16 ag;\nu16 ab;\ns16 br;\nu16 bg;\ns16 bb;\n";
        let lines = [
            "ar = ((u32) (a & 0xF800) >> 8);\n",
            "ag = (u16) ((u32) (a & 0x7E0) >> 3);\n",
            "ab = (a & 0x1F) * 8;\n",
            "br = (s16) ((u32) (b & 0xF800) >> 8);\n",
            "bg = (u16) ((u32) (b & 0x7E0) >> 3);\n",
            "bb = (b & 0x1F) * 8;\n",
        ];
        let src = format!("{}{}use(ar, bg);\n}}", head, lines.concat());
        let expected = format!("{}{}use(ar, bg);\n}}", head, [3, 4, 0, 1, 5, 2].map(|i| lines[i]).concat());
        let header = cs("typedef unsigned short u16; typedef short s16; typedef unsigned int u32;");
        let propose = |input: &str| variants(&cs(input), &cs("process"), &header);
        let swapped = format!("{}{}use(ar, bg);\n}}", head, [3, 4, 5, 0, 1, 2].map(|i| lines[i]).concat());
        assert_eq!(propose(&src), [(cs(NAME), cs(&expected)), (cs(SWAP), cs(&swapped))]);

        let repeated = format!("{}{}\n}}", head, format!("{}use(ar, bg);\n", lines.concat()).repeat(10));
        let families: Vec<_> = propose(&repeated).into_iter().map(|(family, _)| family).collect();
        assert_eq!(&families[..8], vec![cs(NAME); 8]);
        assert_eq!(&families[8..], vec![cs(SWAP); 8]);
        for input in [
            src.replace("u16 ab;", "volatile\nu16 ab;"),
            src.replace("u16 a,", "volatile const\nu16 a,"),
            src.replace("u16 ab;", "QUALIFIER\nu16 ab;"),
            src.replace("ab = (a", "a = (a"),
            src.replace("bb = (b", "ar = (b"),
            src.replace("use(ar, bg);", "use(&(ar), bg);"),
            src.replace("ar = ((u32)", "if (flag)\nar = ((u32)"),
        ] {
            assert!(propose(&input).is_empty(), "{input}");
        }
    }
}
