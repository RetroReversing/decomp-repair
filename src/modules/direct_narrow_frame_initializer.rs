//! Write a bounded byte sum directly when the target skips a wide scratch local.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "direct_narrow_frame_initializer";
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

fn target_supports(asm: &[char], offset: i128, increment: i128) -> bool {
    let assembly: String = asm.iter().collect();
    let lines = assembly
        .lines()
        .map(|line| {
            let line = line.trim();
            if line.starts_with("/*") {
                line.split_once("*/").map_or(line, |(_, body)| body.trim())
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let lines = cs(&lines);
    let gate = re_m(&format!(
        concat!(
            r"^lbu[ \t]+(?P<byte>\$s[0-7]),\s*(?P<offset>{n})\(\$\w+\)\n",
            r"(?:addu[ \t]+\$\w+,\s*(?P=byte),\s*\$zero|move[ \t]+\$\w+,\s*(?P=byte))\n",
            r"addiu[ \t]+(?P<result>\$s[0-7]),\s*(?P=byte),\s*(?P<increment>{n})$",
        ),
        n = NUMBER,
    ));
    if re_m(r"^addiu[ \t]+\$sp,\s*\$sp,\s*-")
        .search(&lines, 0)
        .is_none()
    {
        return false;
    }
    gate.find_all(&lines).iter().any(|hit| {
        let field = |name: &str| group(&lines, hit, gate.names[name]);
        field("byte") != field("result")
            && integer(field("offset")) == Some(offset)
            && integer(field("increment")) == Some(increment)
    })
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let shape = re_m(&format!(
        concat!(
            r"^[ \t]*(?P<raw>{id})\s*=\s*\(\*\(u8\s*\*\)\(\(s8\s*\*\){id}\s*\+\s*(?P<offset>{n})\)\);[ \t]*\n",
            r"[ \t]*(?P<copy>{id})\s*=\s*(?P=raw);[ \t]*\n",
            r"(?P<init>(?P<indent>[ \t]+)(?P<scratch>{id})\s*=\s*(?P<sum>(?P=raw)\s*\+\s*(?P<increment>{n}));[ \t]*\n",
            r"[ \t]*(?P<dest>{id})\s*=\s*(?P=scratch);)",
        ),
        n = NUMBER,
        id = IDENT,
    ));
    let matches = shape.find_all(body);
    let [hit] = matches.as_slice() else {
        return vec![];
    };
    let field = |name: &str| group(body, hit, shape.names[name]);
    let text = |name: &str| field(name).iter().collect::<String>();
    let number = |name: &str| integer(field(name));
    let (Some(offset), Some(increment)) = (number("offset"), number("increment")) else {
        return vec![];
    };
    if !(1..=255).contains(&increment) || !target_supports(asm, offset, increment) {
        return vec![];
    }

    let at = part.opening + 1;
    let start = span(hit, 0).0;
    let scope = block_path(&part, at + start);
    let declaration = |local: &str, kind: &str| {
        let shape = re_m(&format!(r"^[ \t]*{kind}\s+{local};[ \t]*\n"));
        let hits = shape.find_all(&body[..start]);
        let [hit] = hits.as_slice() else { return None };
        let span = span(hit, 0);
        scope
            .starts_with(&block_path(&part, at + span.0))
            .then_some(span)
    };
    let (raw, copy, scratch, dest) = (text("raw"), text("copy"), text("scratch"), text("dest"));
    let mut identities = [&raw, &copy, &scratch, &dest];
    identities.sort_unstable();
    if identities.windows(2).any(|pair| pair[0] == pair[1])
        || [&raw, &copy, &dest]
            .iter()
            .any(|name| declaration(name, "u8").is_none())
        || re(&format!(r"\b{scratch}\b")).find_all(body).len() != 3
    {
        return vec![];
    }
    let Some((decl_start, decl_end)) = declaration(&scratch, "int") else {
        return vec![];
    };
    let (begin, end) = span(hit, shape.names["init"]);
    let replacement = format!("{}{dest} = {};", text("indent"), text("sum"));
    vec![(
        cs(FAMILY),
        edit(
            source,
            &[
                (at + decl_start, at + decl_end, vec![]),
                (at + begin, at + end, cs(&replacement)),
            ],
        ),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "direct_narrow_frame_initializer.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(asm)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void init(void) {
    int scratch;
    u8 value;
    u8 snapshot;
    u8 end;
    value = (*(u8 *)((s8 *)config + 4));
    snapshot = value;
    scratch = value + 2;
    end = scratch;
    observe(snapshot, end);
}";
    const ASM: &str = "addiu $sp, $sp, -0x40
lbu $s5, 4($v0)
move $v1, $s5
addiu $s3, $s5, 2";

    #[test]
    fn assigns_the_sum_directly_to_the_same_byte() {
        let found = variants(&cs(SOURCE), &cs("init"), &cs(ASM));
        assert_eq!(found.len(), 1);
        let expected = SOURCE.replace("    int scratch;\n", "").replace(
            "    scratch = value + 2;\n    end = scratch;",
            "    end = value + 2;",
        );
        assert_eq!(found[0].1, cs(&expected));
    }

    #[test]
    fn needs_target_load_and_result_and_a_private_scratch() {
        assert!(variants(
            &cs(SOURCE),
            &cs("init"),
            &cs(&ASM.replace("4($v0)", "6($v0)"))
        )
        .is_empty());
        let escaped = SOURCE.replace(
            "    observe(snapshot, end);",
            "    observe(snapshot, end);\n    consume(&scratch);",
        );
        assert!(variants(&cs(&escaped), &cs("init"), &cs(ASM)).is_empty());
    }
}
