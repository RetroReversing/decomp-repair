//! Cache a nonvolatile global when the target loads it once in the loop preheader.
//! Only read-only functions with assignments to proven locals can reuse the load.
use super::integer_repair_support::{edit, view, IDENT};
use super::jutil::named;
use super::pattern_repairs::{group, re, re_m, span};
use super::target_guarded_record_byte_offset::{assembly_lines, plain_alias, standard_field_macro};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "target_readonly_loop_bound_snapshot";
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

fn target_supports(asm: &[char], bound: &str) -> bool {
    let ops = assembly_lines(asm);
    let load = re(&format!(r"\Alui (?P<base>\$\w+),%hi\({bound}\)\nlw (?P<value>\$\w+),%lo\({bound}\)\((?P=base)\)\n"));
    let Some(hit) = load.match_at(&ops, 0) else { return false };
    let value = s(named(&load, &ops, &hit, "value").unwrap());
    let compare = re_m(&format!(r"^slt \$\w+,\$a1,\{value}$"));
    let text = s(&ops);
    let after = &ops[hit[1].unwrap()..];
    compare.search(after, 0).is_some()
        && text.matches(&format!("%lo({bound})")).count() == 1
        && !s(after).lines().any(|line| line.split_once(' ').is_some_and(
            |(_, args)| args.split(',').next() == Some(value.as_str())
        ))
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if !standard_field_macro(source, header)
        || re(r"\b(?:volatile|_Atomic|asm|__asm__|goto|setjmp)\b|\+\+|--").search(body, 0).is_some()
    {
        return vec![];
    }
    let sig = re(&format!(r"\bs32\s+{}\s*\(\s*void\s*\*\s*({IDENT})\s*,\s*s32\s+({IDENT})\s*\)\s*\{{", s(name)));
    let Some(signature) = sig.search(&part.clean[..part.opening + 1], 0) else { return vec![] };
    let declarations = re(&format!(r"\A\n(?P<decls>(?:[ \t]*(?:s32\s+|(?:void|M2C_UNK)\s*\*\s*){IDENT}[ \t]*;[ \t]*\n)+)"));
    let Some(decl) = declarations.match_at(body, 0) else { return vec![] };
    let params = [group(&part.clean, &signature, 1), group(&part.clean, &signature, 2)];
    let lhs = re(&format!(r"(?:^|[;{{}}])\s*({IDENT})\s*(?:\+=|=(?!=))"));
    let assigns = re(r"(?<![=!<>])=(?!=)");
    let declared = named(&declarations, body, &decl, "decls").unwrap();
    let declaration = re(&format!(r"(?:s32\s+|(?:void|M2C_UNK)\s*\*\s*)({IDENT})\s*;"));
    let locals: Vec<_> = declaration.find_all(declared).iter().map(|m| group(declared, m, 1)).collect();
    let tail = &body[decl[1].unwrap()..];
    let writes = lhs.find_all(tail);
    if writes.len() != assigns.find_all(tail).len()
        || writes.iter().any(|m| !locals.contains(&group(tail, m, 1)))
    {
        return vec![];
    }
    let calls = re(&format!(r"\b({IDENT})\s*\("));
    if calls.find_all(tail).iter().any(|m| !matches!(s(group(tail, m, 1)).as_str(), "for" | "if" | "M2C_FIELD")) {
        return vec![];
    }

    let guard = re(&format!(r"\bfor\s*\(\s*;\s*;\s*\)\s*\{{\s*if\s*\(\s*(?P<index>{IDENT})\s*>=\s*(?P<bound>{IDENT})\s*\)\s*\{{\s*(?P=index)\s*=\s*0\s*;\s*\}}"));
    let Some(hit) = guard.search(body, 0) else { return vec![] };
    let bound = named(&guard, body, &hit, "bound").unwrap();
    let index = named(&guard, body, &hit, "index").unwrap();
    let bound_name = s(bound);
    let scope = &part.clean[..part.opening];
    let symbol = re(&format!(r"\b{bound_name}\b"));
    if !locals.contains(&index) || locals.contains(&bound) || params.contains(&bound)
        || symbol.find_all(body).len() != 1 || symbol.find_all(scope).len() != 1
        || symbol.search(header, 0).is_some()
        || re_m(&format!(r"^[ \t]*extern\s+s32\s+{bound_name}\s*;")).search(scope, 0).is_none()
        || !target_supports(asm, &bound_name)
    {
        return vec![];
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let macros = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})\b"));
    if !plain_alias(&context, "s32", r"(?:signed\s+)?int") || macros.find_all(&context).iter().any(|m| {
        let token = s(group(&context, m, 1));
        token != "M2C_FIELD" && re(&format!(r"\b{token}\b")).search(body, 0).is_some()
    }) {
        return vec![];
    }

    let mut local = "limit".to_string();
    while re(&format!(r"\b{local}\b")).search(&context, 0).is_some() {
        local.push('_');
    }
    let lo = part.opening + 1;
    let first_end = body[..decl[1].unwrap()].iter().enumerate().filter(|(_, c)| **c == '\n').nth(1).unwrap().0 + 1;
    let indent: String = body[1..first_end].iter().take_while(|c| matches!(c, ' ' | '\t')).collect();
    let (a, b) = span(&hit, guard.names["bound"]);
    let init = lo + decl[1].unwrap();
    let declaration = format!("{indent}s32 {local};\n");
    let assignment = format!("\n{indent}{local} = {bound_name};");
    let mut edits = vec![(lo + a, lo + b, cs(&local))];
    if lo + first_end == init {
        edits.push((init, init, cs(&(declaration + &assignment))));
    } else {
        edits.push((lo + first_end, lo + first_end, cs(&declaration)));
        edits.push((init, init, cs(&assignment)));
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "target_readonly_loop_bound_snapshot.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "typedef signed int s32;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern s32 bound;
s32 f(void *row, s32 start) {
    s32 i;

    i = start + 1;
    for (;;) {
        if (i >= bound) {
            i = 0;
        }
        if (i == M2C_FIELD(row, s32 *, 12)) {
            return 1;
        }
        i += 1;
    }
}
";
    const TARGET: &str = "lui $v0,%hi(bound)
lw $t0,%lo(bound)($v0)
addiu $a1,$a1,1
slt $v0,$a1,$t0
beql $v0,$zero,.Lend
addu $a1,$zero,$zero
";

    #[test]
    fn takes_one_snapshot_after_declarations_in_a_readonly_loop() {
        let found = variants(&cs(SOURCE), &cs("f"), &[], &cs(TARGET));
        assert_eq!(found.len(), 1);
        let expected = SOURCE.replace("s32 i;\n", "s32 i;\n    s32 limit;\n")
            .replace("    s32 limit;\n\n", "    s32 limit;\n\n    limit = bound;\n")
            .replace("i >= bound", "i >= limit");
        assert_eq!(s(&found[0].1), expected);
    }

    #[test]
    fn refuses_calls_aliasing_writes_volatility_and_loop_reload() {
        for source in [
            SOURCE.replace("        i += 1;", "        update();\n        i += 1;"),
            SOURCE.replace("        i += 1;", "        M2C_FIELD(row, s32 *, 4) = 0;\n        i += 1;"),
            SOURCE.replace("extern s32 bound", "extern volatile s32 bound"),
            SOURCE.replace("typedef signed int", "typedef volatile signed int"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &[], &cs(TARGET)).is_empty());
        }
        let target = TARGET.replace("slt $v0,$a1,$t0", "lw $t0,%lo(bound)($v0)\nslt $v0,$a1,$t0");
        assert!(variants(&cs(SOURCE), &cs("f"), &[], &cs(&target)).is_empty());
    }
}
