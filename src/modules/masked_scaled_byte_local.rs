//! Keep a single byte-masked scaled index in a byte local. The explicit masks
//! remain so the compiler can keep the scaled and decoded uses distinct.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "masked_scaled_byte_local";
const BYTE_MASK: &str = r"(?:0[xX]0*[fF][fF]|255)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_shifts(asm: &[char]) -> Vec<u32> {
    let mut listing = String::new();
    for (op, args) in super::target_call_arity_repairs::instructions(asm) {
        listing.push_str(&op);
        listing.push(' ');
        listing.extend(args);
        listing.push('\n');
    }
    let text = cs(&listing);
    let witness = re_m(&format!(
        r"^andi (?P<byte>\$\w+),\s*\$\w+,\s*{BYTE_MASK}\n(?:[^\n]*\n){{0,12}}sll (?P<scaled>\$\w+),\s*(?P=byte),\s*({NUMBER})\n(?:[^\n]*\n){{0,6}}andi \$\w+,\s*(?P=scaled),\s*{BYTE_MASK}$"
    ));
    witness
        .find_all(&text)
        .iter()
        .filter_map(|hit| integer(group(&text, hit, 3)).and_then(|n| u32::try_from(n).ok()))
        .collect()
}

fn bounded_locals(body: &[char], input: &str, product: &str, product_assignment: (usize, usize)) -> Option<(usize, usize)> {
    if input == product {
        return None;
    }
    let declarations = |local| re_m(&format!(r"^[ \t]*((?:s32|int))\s+{local}\s*;")).find_all(body);
    let [input_decl] = declarations(input).try_into().ok()?;
    let [product_decl] = declarations(product).try_into().ok()?;
    let producer = re_m(&format!(r"^[ \t]*{input}\s*=\s*{IDENT}\s*&\s*{BYTE_MASK}\s*;")).find_all(body);
    let [producer] = producer.try_into().ok()?;
    if span(&input_decl, 0).1 >= span(&producer, 0).0
        || span(&product_decl, 0).1 >= product_assignment.0
        || span(&producer, 0).1 >= product_assignment.0
    {
        return None;
    }
    let input_reads = re(&format!(r"(?:\+\s*{input}\s*\)|\[\s*{input}\s*\])")).find_all(body);
    let masked_product_reads = re_m(&format!(r"^[ \t]*{IDENT}\s*=\s*{product}\s*&\s*{BYTE_MASK}\s*;")).find_all(body);
    if masked_product_reads.is_empty() {
        return None;
    }
    let checked = |name: &str, sites: &[(usize, usize)]| {
        re(&format!(r"\b{name}\b")).find_all(body).iter().all(|hit| {
            let (start, end) = span(hit, 0);
            sites.iter().any(|&(lo, hi)| lo <= start && end <= hi)
        })
    };
    // Require the masked producer to be the only write. Outside these two
    // assignments the input may only feed ordinary pointer/array indexing.
    let mut input_sites = vec![span(&input_decl, 0), span(&producer, 0), product_assignment];
    input_sites.extend(input_reads.iter().map(|hit| span(hit, 0)));
    let mut product_sites = vec![span(&product_decl, 0), product_assignment];
    product_sites.extend(masked_product_reads.iter().map(|hit| span(hit, 0)));
    // A masked read must not also bind its input name on the left of '='.
    if re(&format!(r"\b{input}\s*=\s*{input}\b")).search(body, 0).is_some()
        || re(&format!(r"\b{product}\s*=\s*{product}\b")).search(body, 0).is_some()
        || !checked(input, &input_sites)
        || !checked(product, &product_sites)
    {
        return None;
    }
    Some(span(&product_decl, 1))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    let assignments = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*\*\s*({NUMBER})\s*;")).find_all(body);
    if assignments.is_empty() {
        return vec![];
    }
    let shifts = target_shifts(asm);
    assignments
        .iter()
        .filter_map(|hit| {
            let scale = u32::try_from(integer(group(body, hit, 3))?).ok()?;
            if !matches!(scale, 2 | 4 | 8 | 16) || !shifts.contains(&scale.trailing_zeros()) {
                return None;
            }
            let input: String = group(body, hit, 2).iter().collect();
            let product: String = group(body, hit, 1).iter().collect();
            // 0..255 times at most 16 stays in signed word range. The only
            // observable result is its explicitly masked low byte.
            let (lo, hi) = bounded_locals(body, &input, &product, span(hit, 0))?;
            let offset = part.opening + 1;
            Some((cs(FAMILY), edit(source, &[(offset + lo, offset + hi, cs("u8"))])))
        })
        .take(4)
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else { return None };
    if name != "masked_scaled_byte_local.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(function), &text(asm)), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "int f(int n) {\n    s32 index;\n    s32 scaled;\n    index = n & 255;\n    use(*(table + index));\n    scaled = index * 4;\n    n = scaled & 0xff;\n    return n;\n}";
    const TARGET: &str = "andi $a0, $a3, 0xff\nlw $v0, 0($a0)\nsll $a1, $a0, 2\nlw $v0, 0($a2)\nandi $v0, $a1, 0xff";

    fn candidates(source: &str, target: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(target))
    }

    #[test]
    fn narrows_only_the_declared_storage() {
        assert_eq!(
            candidates(SOURCE, TARGET),
            vec![(cs(FAMILY), cs(&SOURCE.replace("s32 scaled;", "u8 scaled;")))]
        );
    }

    #[test]
    fn requires_masks_for_every_write_and_read_and_target_use() {
        for unsafe_source in [
            SOURCE.replace("n & 255", "n"),
            SOURCE.replace("    scaled = index * 4;", "    index++;\n    scaled = index * 4;"),
            SOURCE.replace("    scaled = index * 4;", "    mutate(&index);\n    scaled = index * 4;"),
            SOURCE.replace("    n = scaled", "    scaled = unknown();\n    n = scaled"),
            SOURCE.replace("return n;", "return scaled;"),
            SOURCE.replace("n = scaled & 0xff", "scaled = scaled & 0xff"),
        ] {
            assert!(candidates(&unsafe_source, TARGET).is_empty());
        }
        assert!(candidates(SOURCE, &TARGET.replace("$a0, 2", "$a0, 3")).is_empty());
        assert!(candidates(SOURCE, &TARGET.replace("$a1, 0xff", "$a2, 0xff")).is_empty());
    }
}
