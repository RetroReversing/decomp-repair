//! Share an explicit signed halfword conversion between a store and a call.
//!
//! SN64 GCC 2.8.1 can keep the sign-extended value in the argument register
//! when the halfword store and the already narrowed call use the same s32
//! local. This does not infer an argument count or remove an argument.
use super::integer_repair_support::{edit, plain_repair_view, IDENT};
use super::jutil::named;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "shared_signed_halfword_call_conversion";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn s(text: &[char]) -> String {
    text.iter().collect()
}

fn target_supports(asm: &[char], callee: &str, global: &str) -> bool {
    let text: Text = instructions(asm).iter().map(|(op, operands)| {
        format!("{op} {}", operands.iter().filter(|c| !c.is_whitespace()).collect::<String>())
    }).collect::<Vec<_>>().join("\n").chars().collect();
    re_m(&format!(concat!(
        r"^sll \$a1,\$a1,(?:16|0x10)\n",
        r"sra \$a1,\$a1,(?:16|0x10)\n",
        r"lui (?P<address>\$\w+),%hi\({global}\)\n",
        r"jal {callee}\nsh \$a1,%lo\({global}\)\((?P=address)\)$"
    ), callee = callee, global = global)).search(&text, 0).is_some()
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    // Keep macro screening without treating unrelated volatile header
    // typedefs as qualifications of these explicitly typed bindings.
    let header_text = s(header);
    let directives: Text = header_text.lines().filter(|l| l.trim_start().starts_with('#'))
        .flat_map(|l| l.chars().chain(std::iter::once('\n'))).collect();
    // Recognize the standard field macro on unrelated earlier statements.
    // Keep its source offsets stable and leave other macro uses screened.
    let field = re_m(r"^[ \t]*#\s*define\s+M2C_FIELD([^\n]*)");
    let definitions = field.find_all(source);
    let mut screened = source.to_vec();
    if let [definition] = definitions.as_slice() {
        let body: String = group(source, definition, 1).iter().filter(|c| !c.is_whitespace()).collect();
        if body == "(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))" {
            let (a, b) = span(definition, 0);
            screened[a..b].fill(' ');
        }
    }
    let Some(part) = plain_repair_view(&screened, name, &directives) else { return vec![] };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend(&part.clean[..part.opening]);
    for (name, ty) in [("s16", r"(?:signed\s+)?short(?:\s+int)?"), ("s32", r"(?:signed\s+)?int")] {
        let decl = re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{name}\s*;"));
        let defs = decl.find_all(&context);
        let [def] = defs.as_slice() else { return vec![] };
        if re(&format!(r"^(?:{ty})\Z")).match_at(group(&context, def, 1), 0).is_none() {
            return vec![];
        }
    }
    let body = part.body();
    let body = body.strip_suffix(&['}']).unwrap_or(body);
    if !body.starts_with(&['\n']) || body.iter().any(|c| matches!(c, '{' | '}'))
        || re(r"\b(?:if|else|for|while|do|switch|_Atomic)\b").search(body, 0).is_some()
    {
        return vec![];
    }
    let sig = re(&format!(r"\b{}\s*\(\s*void\s*\*\s*({IDENT})\s*,\s*s32\s+({IDENT})\s*\)\s*\{{", s(name)));
    let Some(params) = sig.search(&part.clean[..part.opening + 1], 0) else { return vec![] };
    let root = s(group(&part.clean, &params, 1));
    let value = s(group(&part.clean, &params, 2));
    let pair = re_m(&format!(concat!(
        r"^(?P<indent>[ \t]*)(?P<global>{id})\s*=\s*(?P<initial>{value})\s*;\s*",
        r"(?P<callee>{id})\s*\(\s*{id}\s*,\s*(?P<cast>\(\s*s16\s*\)\s*{value})\s*\)\s*;"
    ), id = IDENT, value = value));
    let mut out = vec![];
    for hit in finditer(&pair, body, 0, body.len()) {
        let g = |key| named(&pair, body, &hit, key).unwrap();
        let (callee, global) = (s(g("callee")), s(g("global")));
        if !re_m(&format!(r"^[ \t]*extern\s+s16\s+{global}\s*;")).search(&context, 0).is_some()
            || !re_m(&format!(r"^[ \t]*(?:extern\s+)?(?:s32|void)\s+{callee}\s*\(\s*\)\s*;")).search(&context, 0).is_some()
            || global == root || global == value
            || re(&format!(r"\b{global}\b")).find_all(body).len() != 1
            || !target_supports(asm, &callee, &global)
        {
            continue;
        }
        let start = hit[0].unwrap();
        if body[..start].iter().rfind(|c| !c.is_whitespace()).is_some_and(|&c| c != ';') {
            continue;
        }
        let mut local = "converted".to_string();
        while re(&format!(r"\b{local}\b")).search(source, 0).is_some()
            || re(&format!(r"\b{local}\b")).search(header, 0).is_some()
        {
            local.push('_');
        }
        let offset = part.opening + 1;
        let indent = s(g("indent"));
        let edits = [
            (offset, offset, cs(&format!("\n{indent}s32 {local};"))),
            (offset + start, offset + start, cs(&format!("{indent}{local} = (s16){value};\n"))),
            {
                let (a, b) = span(&hit, pair.names["initial"]);
                (offset + a, offset + b, cs(&local))
            },
            {
                let (a, b) = span(&hit, pair.names["cast"]);
                (offset + a, offset + b, cs(&local))
            },
        ];
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "shared_signed_halfword_call_conversion.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed short s16;\ntypedef signed int s32;\n";
    const SOURCE: &str = "extern s16 saved;
extern void send();
void f(void *root, s32 value) {
    saved = value;
    send(table, (s16)value);
}
";
    const TARGET: &str = "sll $a1, $a1, 16
sra $a1, $a1, 16
lui $v0, %hi(saved)
jal send
sh $a1, %lo(saved)($v0)
";

    fn proposals(source: &str, target: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER), &cs(target))
    }

    #[test]
    fn shares_narrowing_between_the_halfword_store_and_the_existing_call() {
        let found = proposals(SOURCE, TARGET);
        assert_eq!(found.len(), 1);
        let child = s(&found[0].1);
        assert!(child.contains("s32 converted;\n    converted = (s16)value;\n    saved = converted;"));
        assert!(child.contains("send(table, converted);"));
    }

    #[test]
    fn leaves_wrong_arity_width_or_conversion_to_separate_repairs() {
        for source in [
            SOURCE.replace("(s16)value", "value, saved"),
            SOURCE.replace("(s16)value", "value"),
            SOURCE.replace("s16 saved", "s32 saved"),
            SOURCE.replace("s16 saved", "volatile s16 saved"),
            SOURCE.replace("    send(", "    mutate();\n    send("),
            SOURCE.replace("    saved = value;", "    s32 a, saved;\n    saved = value;"),
            SOURCE.replace("void *root", "void *saved"),
        ] {
            assert!(proposals(&source, TARGET).is_empty());
        }
    }

    #[test]
    fn requires_the_same_signed_argument_at_the_target_store() {
        for target in [
            String::new(),
            TARGET.replace("sra ", "srl "),
            TARGET.replace("sh $a1", "sh $a2"),
            TARGET.replace("%lo(saved)", "%lo(other)"),
        ] {
            assert!(proposals(SOURCE, &target).is_empty());
        }
    }
}
