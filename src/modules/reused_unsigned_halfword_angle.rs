//! Give a scaled signed angle and its volatile halfword reload one reusable unsigned carrier.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, view_with_defines, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re, re_m, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reused_unsigned_halfword_angle";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

fn target_supports(asm: &[char]) -> bool {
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
    let capture = re_m(r"^addu[ \t]+(\$s[0-7]),\s*\$a0,\s*\$zero$");
    for hit in capture.find_all(&lines) {
        let register: String = group(&lines, &hit, 1).iter().collect();
        let after = &lines[span(&hit, 0).1..];
        let scale = re_m(&format!(
            r"^sll[ \t]+(?P<word>\$\w+),\s*\{register},\s*(?:16|0x10)\nsra[ \t]+(?P=word),\s*(?P=word),\s*(?:4|0x4)$"
        ));
        let Some(scale) = scale.search(after, 0) else {
            continue;
        };
        let after = &after[span(&scale, 0).1..];
        let store = re_m(&format!(r"^sh[ \t]+\$\w+,\s*({NUMBER})\(\$sp\)$"));
        let reload = re_m(&format!(r"^lhu[ \t]+\{register},\s*({NUMBER})\(\$sp\)$",));
        let (Some(store), Some(reload)) = (store.search(after, 0), reload.search(after, 0)) else {
            continue;
        };
        if span(&store, 0).0 >= span(&reload, 0).0
            || super::integer_repair_support::integer(group(after, &store, 1))
                != super::integer_repair_support::integer(group(after, &reload, 1))
        {
            continue;
        }
        let after = &after[span(&reload, 0).1..];
        let float = re_m(&format!(
            concat!(
                r"^sll[ \t]+(?P<word>\$\w+),\s*\{register},\s*(?:16|0x10)\n",
                r"sra[ \t]+(?P=word),\s*(?P=word),\s*(?:16|0x10)\n",
                r"mtc1[ \t]+(?P=word),\s*(?P<float>\$\w+)\n",
                r"cvt\.s\.w[ \t]+(?P=float),\s*(?P=float)$"
            ),
            register = register,
        ));
        if float.search(&after[..after.len().min(1600)], 0).is_some() {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some((part, defines)) = view_with_defines(source, name) else {
        return vec![];
    };
    if defines.is_empty() {
        return vec![];
    }
    let body = part.body();
    let at = part.opening + 1;
    let scale = re_m(&format!(
        r"^[ \t]*s32\s+({IDENT})\s*=\s*(?P<scale>\((?P<param>{IDENT})\s*<<\s*16\)\s*>>\s*4);[ \t]*\n[ \t]*(?P<slot>{IDENT})\s*=\s*\1\s*/\s*360;"
    ));
    let scales = scale.find_all(body);
    let [scaled] = scales.as_slice() else {
        return vec![];
    };
    let field = |key: &str| {
        group(body, scaled, scale.names[key])
            .iter()
            .collect::<String>()
    };
    let (param, slot) = (field("param"), field("slot"));
    let function: String = escape(name).iter().collect();
    if re(&format!(r"\b{function}\s*\(\s*s32\s+{param}\s*[,)]"))
        .search(&part.clean[..part.opening], 0)
        .is_none()
        || re(&format!(r"\b{param}\b")).find_all(body).len() != 3
        || re(&format!(r"\b{slot}\b")).find_all(body).len() != 2
    {
        return vec![];
    }
    let alias = re(&format!(
        r"^[ \t]*#define[ \t]+{slot}[ \t]+({IDENT})\.({IDENT})[ \t]*$"
    ));
    let mut fields = defines.iter().filter_map(|line| {
        let line = cs(line);
        let hit = alias.match_at(&line, 0)?;
        Some((
            group(&line, &hit, 1).iter().collect::<String>(),
            group(&line, &hit, 2).iter().collect::<String>(),
        ))
    });
    let Some((object, member)) = fields.next() else {
        return vec![];
    };
    let undef = re(&format!(r"^[ \t]*#undef[ \t]+{slot}\b"));
    if fields.next().is_some()
        || defines
            .iter()
            .any(|line| undef.match_at(&cs(line), 0).is_some())
    {
        return vec![];
    }
    let structures = re(r"\bstruct\s*\{");
    let volatile_halfwords = re(r"\bvolatile\s+u16\s+([^;{}]+);");
    let aggregate = re(&format!(r"\s*{object}\s*;"));
    let member_word = re(&format!(r"\b{member}\b"));
    let prefix = &body[..span(scaled, 0).0];
    let Some(after_object) = structures.find_all(prefix).into_iter().find_map(|hit| {
        let opening = span(&hit, 0).1 - 1;
        let close = close(prefix, opening, '{', '}')?;
        let aggregate = aggregate.match_at(&prefix[close..], 0)?;
        let members = volatile_halfwords.search(&prefix[opening + 1..close], 0)?;
        member_word.search(group(&prefix[opening + 1..close], &members, 1), 0)?;
        Some(close + span(&aggregate, 0).1)
    }) else {
        return vec![];
    };
    // Append the carrier at the end of the leading scalar declaration run
    // following the anonymous volatile frame object and its field aliases.
    let declarations = re(&format!(
        r"\s*(?:s8|s16|s32|u8|u16|u32|f32|f64|void\s*\*)\s*{IDENT};"
    ));
    let mut declaration_end = after_object;
    while let Some(decl) = declarations.match_at(&body[declaration_end..], 0) {
        declaration_end += span(&decl, 0).1;
    }
    if declaration_end == after_object || block_path(&part, at + declaration_end).len() != 1 {
        return vec![];
    }

    let reload = re_m(&format!(r"^[ \t]*({param})\s*=\s*{slot};"));
    let rebuild = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*\(u32\)({param})\s*<<\s*16;\s*\1\s*>>=\s*16;\s*{IDENT}\s*=\s*\(f32\)\1;"
    ));
    let (reloads, rebuilds) = (reload.find_all(body), rebuild.find_all(body));
    let ([loaded], [rebuilt]) = (reloads.as_slice(), rebuilds.as_slice()) else {
        return vec![];
    };
    let a = span(loaded, 1);
    let b = span(rebuilt, 2);
    if !(span(scaled, 0).1 < a.0 && a.1 < b.0)
        || block_path(&part, at + a.0) != block_path(&part, at + b.0)
        || !target_supports(asm)
    {
        return vec![];
    }
    // The only incoming control transfers may repeat the row, before its
    // reload. No jump can enter after an assignment needed by the new local.
    let label = re_m(&format!(
        r"^[ \t]*({IDENT}):\s*\{{\s*(?:void\s*\*\s*{IDENT};\s*)?{param}\s*="
    ));
    let back = label.search(body, declaration_end);
    let Some(back) = back else { return vec![] };
    let row: String = group(body, &back, 1).iter().collect();
    let gotos = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    if gotos
        .find_all(body)
        .iter()
        .any(|hit| group(body, hit, 1) != cs(&row))
    {
        return vec![];
    }
    let fresh = (0..)
        .map(|n| {
            if n == 0 {
                "angle".into()
            } else {
                format!("angle_{n}")
            }
        })
        .find(|n| re(&format!(r"\b{n}\b")).search(source, 0).is_none())
        .unwrap();
    let (s, e) = span(scaled, scale.names["scale"]);
    let edits = [
        (
            at + declaration_end,
            at + declaration_end,
            cs(&format!("\n  u16 {fresh};\n  {fresh} = {param};")),
        ),
        (at + s, at + e, cs(&format!("((s32)(s16){fresh}) * 4096"))),
        (at + a.0, at + a.1, cs(&fresh)),
        (at + b.0, at + b.1, cs(&fresh)),
    ];
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "reused_unsigned_halfword_angle.variants" {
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
    const SOURCE: &str = "void draw(s32 input, s32 count) {
  struct {
    volatile u16 x, z;
  } frame;
#define slot frame.z
  s32 scratch;
  f32 f;
  {
    s32 scaled = (input << 16) >> 4;
    slot = scaled / 360;
  }
row:
  {
    void *scene;
    input = slot;
    scene = current();
    scratch = (u32)input << 16; scratch >>= 16; f = (f32)scratch;
    emit(scene, f);
  }
  if (--count) goto row;
}
";
    const ASM: &str = "addu $s3, $a0, $zero
sll $v0, $s3, 16
sra $v0, $v0, 4
sh $v1, 0x14($sp)
.Lrow:
lhu $s3, 0x14($sp)
sll $v0, $s3, 16
sra $v0, $v0, 16
mtc1 $v0, $fs1
cvt.s.w $fs1, $fs1";

    #[test]
    fn shares_the_unsigned_carrier_and_keeps_the_volatile_reload() {
        let children = variants(&cs(SOURCE), &cs("draw"), &cs(ASM));
        assert_eq!(children.len(), 1);
        let source: String = children[0].1.iter().collect();
        assert!(source.contains("u16 angle;\n  angle = input;"));
        assert!(source.contains("s32 scaled = ((s32)(s16)angle) * 4096;"));
        assert!(source.contains("angle = slot;"));
        assert!(source.contains("scratch = (u32)angle << 16; scratch >>= 16; f = (f32)scratch;"));
    }

    #[test]
    fn needs_the_same_volatile_stack_slot_and_no_observer_of_the_parameter() {
        assert!(variants(
            &cs(SOURCE),
            &cs("draw"),
            &cs(&ASM.replace("lhu $s3, 0x14", "lhu $s3, 0x16"))
        )
        .is_empty());
        let changed = SOURCE.replace(
            "    emit(scene, f);",
            "    emit(scene, f);\n    observe(input);",
        );
        assert!(variants(&cs(&changed), &cs("draw"), &cs(ASM)).is_empty());
        assert!(variants(
            &cs(&SOURCE.replace("volatile u16", "u16")),
            &cs("draw"),
            &cs(ASM)
        )
        .is_empty());
    }
}
