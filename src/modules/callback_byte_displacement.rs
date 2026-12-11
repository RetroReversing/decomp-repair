//! Correct a pointer-slot stride when an indirect call receives the slot's
//! byte address plus an unscaled signed halfword from the callback owner.

use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Row = (String, String);

const FAMILY: &str = "callback_byte_displacement";
const OFFSET: &str = r"(?:0[xX][0-9a-fA-F]+|[1-9][0-9]*|0)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(PartialEq, Eq)]
struct Site {
    table: String,
    slot: u16,
    owner_slot: u16,
    displacement: u16,
    callback: u16,
}

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn offset(text: &str) -> Option<u16> {
    if text.is_empty() {
        return Some(0);
    }
    text.strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .map_or_else(
            || text.parse().ok(),
            |hex| u16::from_str_radix(hex, 16).ok(),
        )
        .filter(|&n| n <= i16::MAX as u16)
}

fn operands(row: &Row) -> impl Iterator<Item = &str> {
    row.1.split(',').map(str::trim)
}

fn load<'a>(row: &'a Row, opcode: &str) -> Option<(&'a str, &'a str, &'a str)> {
    if row.0 != opcode {
        return None;
    }
    let mut args = operands(row);
    let dest = args.next()?;
    let (displacement, base) = args.next()?.strip_suffix(')')?.rsplit_once('(')?;
    (base.starts_with('$') && dest.starts_with('$') && args.next().is_none()).then_some((
        dest,
        displacement,
        base,
    ))
}

fn relocation<'a>(arg: &'a str, kind: &str) -> Option<&'a str> {
    let (op, symbol) = arg.strip_suffix(')')?.split_once('(')?;
    (op == kind).then_some(symbol)
}

fn table_slot<'a>(rows: &'a [Row], at: usize, root: &str) -> Option<(&'a str, u16)> {
    let (dest, arg, address) = load(&rows[at], "lw")?;
    if dest != root {
        return None;
    }
    let (symbol, slot, hi_end) = if let Some(symbol) = relocation(arg, "%lo") {
        (symbol, 0, at)
    } else {
        let previous = at.checked_sub(1)?;
        let row = &rows[previous];
        if row.0 != "addiu" {
            return None;
        }
        let mut args = operands(row);
        if args.next()? != address || args.next()? != address {
            return None;
        }
        (relocation(args.next()?, "%lo")?, offset(arg)?, previous)
    };
    let high = rows[..hi_end]
        .iter()
        .rev()
        .take(18)
        .find(|row| operands(row).next() == Some(address))?;
    let mut args = operands(high);
    if high.0 != "lui" || args.next()? != address || relocation(args.next()?, "%hi")? != symbol {
        return None;
    }
    Some((symbol, slot))
}

fn callback_site(rows: &[Row], start: usize) -> Option<Site> {
    let site = rows.get(start..start + 7)?;
    let (base, owner_slot, root) = load(&site[1], "lw")?;
    let (owner, zero, actual_base) = load(&site[2], "lw")?;
    let (disp, disp_slot, disp_owner) = load(&site[3], "lh")?;
    if actual_base != base
        || offset(zero)? != 0
        || disp_owner != owner
        || [base, disp].contains(&owner)
        || disp == base
    {
        return None;
    }

    // The byte addition runs either immediately before loading the callback
    // or in its indirect-call delay slot.
    let (add, callee_load, call) = if site[4].0 == "addu" {
        if let Some(delay) = rows.get(start + 7) {
            if operands(delay).next() == Some("$a0") {
                return None;
            }
        } else {
            return None;
        }
        (&site[4], &site[5], &site[6])
    } else {
        (&site[6], &site[4], &site[5])
    };
    let (callee, cb_slot, cb_owner) = load(callee_load, "lw")?;
    if cb_owner != owner
        || add.0 != "addu"
        || call.0 != "jalr"
        || !(operands(call).eq([callee]) || operands(call).eq(["$ra", callee]))
        || !(operands(add).eq(["$a0", base, disp]) || operands(add).eq(["$a0", disp, base]))
    {
        return None;
    }
    if site[4].0 == "addu" {
        if owner == "$a0" || callee == "$a0" {
            return None;
        }
    } else if [base, disp, "$ra"].contains(&callee) || [base, disp].contains(&"$ra") {
        return None;
    }
    let (table, slot) = table_slot(rows, start, root)?;
    Some(Site {
        table: table.to_string(),
        slot,
        owner_slot: offset(owner_slot)?,
        displacement: offset(disp_slot)?,
        callback: offset(cb_slot)?,
    })
}

fn declared_pointer(body: &[char], name: &str, stars: &str, assignment: usize) -> bool {
    let declaration = re_m(&format!(r"^[ \t]*void\s*{stars}\s*{name}\s*;"));
    let declarator = re(&format!(
        r"\b({IDENT})\s*(?:\(\s*)*\*+(?:\s*(?:const|restrict|volatile))*\s*{name}\b"
    ));
    let Some(first) = declaration.search(&body[..assignment], 0) else {
        return false;
    };
    !body[..span(&first, 0).0].contains(&'{')
        && declarator
            .find_all(body)
            .iter()
            .filter(|m| {
                !matches!(
                    string(group(body, m, 1)).as_str(),
                    "if" | "while" | "for" | "switch" | "return" | "sizeof"
                )
            })
            .count()
            == 1
}

fn safe_alias(context: &[char], alias: &str, definition: &str) -> bool {
    let aliases = re(&format!(r"\btypedef\b[^;]*\b{alias}\s*;")).find_all(context);
    let canonical = re(definition);
    !aliases.is_empty()
        && aliases
            .iter()
            .all(|m| canonical.match_at(group(context, m, 0), 0).is_some())
}

fn standard_field(context: &[char]) -> bool {
    let defines = re_m(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b[^\n]*").find_all(context);
    !defines.is_empty()
        && defines.iter().all(|m| {
            group(context, m, 0)
                .iter()
                .copied()
                .filter(|c| !c.is_whitespace())
                .eq(
                    "#defineM2C_FIELD(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))"
                        .chars(),
                )
        })
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let rows: Vec<_> = instructions(asm)
        .into_iter()
        .map(|(op, args)| (op, string(&args)))
        .collect();
    let witnessed: Vec<_> = (0..rows.len())
        .filter_map(|at| callback_site(&rows, at))
        .collect();
    if witnessed.is_empty()
        || re(r"\b(?:volatile|_Atomic|asm|__asm|__asm__|typedef)\b")
            .search(body, 0)
            .is_some()
    {
        return vec![];
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if !standard_field(&context)
        || !safe_alias(&context, "s8", r"^typedef\s+signed\s+char\s+s8\s*;$")
        || !safe_alias(
            &context,
            "s16",
            r"^typedef\s+(?:signed\s+)?short(?:\s+int)?\s+s16\s*;$",
        )
    {
        return vec![];
    }

    let pattern = re_m(&format!(
        r"(?x)
        ^[ \t]*(?P<base>{IDENT})\s*=\s*
        M2C_FIELD\(\s*M2C_FIELD\(\s*&(?P<table>{IDENT})\s*,\s*void\s*\*\s*\*\s*,\s*(?P<slot>{OFFSET})\s*\)\s*,
            \s*void\s*\*\s*\*\s*\*\s*,\s*(?P<owner_slot>{OFFSET})\s*\)\s*;\s*
        (?P<owner>{IDENT})\s*=\s*\*\s*(?P=base)\s*;\s*
        M2C_FIELD\(\s*(?P=owner)\s*,\s*{IDENT}\s*\(\s*\*\s*\*\s*\)\s*\(\s*void\s*\*\s*\)\s*,\s*(?P<callback>{OFFSET})\s*\)\s*
        \(\s*(?P<byte_cast>\(\s*s8\s*\*\s*\)\s*)?(?P<base_use>(?P=base))\s*\+\s*
        M2C_FIELD\(\s*(?P=owner)\s*,\s*s16\s*\*\s*,\s*(?P<displacement>{OFFSET})\s*\)\s*\)\s*;"
    ));
    let directives = re_m(r"^[ \t]*#[^\n]*").find_all(&context);
    let mut sites = vec![];
    for m in pattern.find_all(body) {
        let get = |key| group(body, &m, pattern.names[key]);
        let number = |key| offset(&string(get(key)));
        let (Some(slot), Some(owner_slot), Some(displacement), Some(callback)) = (
            number("slot"),
            number("owner_slot"),
            number("displacement"),
            number("callback"),
        ) else {
            continue;
        };
        let (base, owner, table) = (
            string(get("base")),
            string(get("owner")),
            string(get("table")),
        );
        let site = Site {
            table,
            slot,
            owner_slot,
            displacement,
            callback,
        };
        let safe = || {
            let macro_use = re(&format!(
                r"\b(?:{base}|{owner}|{}|s8|s16)\b|##|\\[ \t]*$",
                site.table
            ));
            let (start, _) = span(&m, 0);
            let table_declaration = re_m(&format!(
                r"^[ \t]*extern[ \t]+{IDENT}\s+{}\s*(?:\[\s*\])?\s*;",
                site.table
            ));
            let possible_shadow = re(&format!(r"\b{IDENT}\s+(?:\*\s*)*{}\s*[;=,\[)]", site.table));
            table_declaration.search(&context, 0).is_some()
                && !possible_shadow.search(body, 0).is_some()
                && declared_pointer(body, &base, r"\*\s*\*", start)
                && declared_pointer(body, &owner, r"\*", start)
                && directives.iter().all(|d| {
                    let line = group(&context, d, 0);
                    re(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b")
                        .search(line, 0)
                        .is_some()
                        || macro_use.search(line, 0).is_none()
                })
        };
        let eligible = m[2 * pattern.names["byte_cast"]].is_none() && safe();
        let at = part.opening + 1 + span(&m, pattern.names["base_use"]).0;
        sites.push((site, eligible, at));
    }

    let edits: Vec<Edit> = sites
        .iter()
        .filter(|(site, eligible, _)| {
            *eligible
                && witnessed
                    .iter()
                    .filter(|candidate| *candidate == site)
                    .count()
                    == 1
                && sites
                    .iter()
                    .filter(|(candidate, _, _)| candidate == site)
                    .count()
                    == 1
        })
        .take(4)
        .map(|(_, _, at)| (*at, *at, cs("(s8 *)")))
        .collect();
    let candidate = |changes: &[Edit]| (cs(FAMILY), edit(source, changes));
    let mut variants = vec![];
    if edits.len() > 1 {
        variants.push(candidate(&edits));
    }
    variants.extend(edits.iter().map(|one| candidate(std::slice::from_ref(one))));
    variants
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callback_byte_displacement.variants" if a.len() == 4 => Some(list(
            &variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed char s8;\ntypedef signed short s16;\n";
    const SOURCE: &str = r#"
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern int callbacks;
void f(void) {
    void **first;
    void **second;
    void *left;
    void *right;

    first = M2C_FIELD(M2C_FIELD(&callbacks, void **, 0), void ***, 0x10);
    left = *first;
    M2C_FIELD(left, void (**)(void *), 0x20)(first + M2C_FIELD(left, s16 *, 0x18));
    second = M2C_FIELD(M2C_FIELD(&callbacks, void **, 4), void ***, 0x10);
    right = *second;
    M2C_FIELD(right, void (**)(void *), 0x20)(second + M2C_FIELD(right, s16 *, 0x18));
}
"#;
    const ASM: &str = r#"
    lui $s0, %hi(callbacks)
    lw $v0, %lo(callbacks)($s0)
    lw $v0, 0x10($v0)
    lw $v1, ($v0)
    lh $a0, 0x18($v1)
    addu $a0, $v0, $a0
    lw $v0, 0x20($v1)
    jalr $v0
    addiu $s0, $s0, %lo(callbacks)
    lw $v0, 4($s0)
    lw $v1, 16($v0)
    lw $v0, 0($v1)
    lh $a0, 24($v0)
    lw $v0, 32($v0)
    jalr $v0
    addu $a0, $v1, $a0
"#;

    fn options(source: &str, asm: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm), &cs(header))
            .into_iter()
            .map(|(_, child)| string(&child))
            .collect()
    }

    #[test]
    fn repairs_each_site_and_composes_both_call_delay_shapes() {
        let out = options(SOURCE, ASM, HEADER);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("((s8 *)first + M2C_FIELD"));
        assert!(out[0].contains("((s8 *)second + M2C_FIELD"));
        assert!(out[0].contains("void **first;"));
        assert!(out[1].contains("(second + M2C_FIELD"));
        assert!(out[2].contains("(first + M2C_FIELD"));
        assert!(options(&out[0], ASM, HEADER).is_empty());
    }

    #[test]
    fn refuses_scaled_target_math_or_an_unrelated_table() {
        let scaled = ASM.replace(
            "addu $a0, $v0, $a0",
            "sll $a0, $a0, 2\n    addu $a0, $v0, $a0",
        );
        let unrelated = ASM.replace("callbacks", "others");
        let other_slot = ASM.replace("4($s0)", "8($s0)");
        for one in [&scaled, &other_slot] {
            assert_eq!(options(SOURCE, one, HEADER).len(), 1);
        }
        assert!(options(SOURCE, &unrelated, HEADER).is_empty());
        assert!(options(
            SOURCE,
            &ASM.replace("%hi(callbacks)", "%hi(others)"),
            HEADER
        )
        .is_empty());
    }

    #[test]
    fn checks_callback_owner_signed_offset_and_pointer_declaration() {
        let volatile = SOURCE.replace("s16 *,", "volatile s16 *,");
        let foreign = SOURCE.replace("M2C_FIELD(left, s16 *", "M2C_FIELD(right, s16 *");
        let byte_pointer = SOURCE.replace("void **first;", "s8 *first;");
        let alias = "typedef signed char s8;\ntypedef unsigned short s16;\n";
        let different_macro =
            SOURCE.replace("((s8 *)(expr) + (offset))", "((s8 *)(expr) - (offset))");
        for one in [&foreign, &byte_pointer] {
            assert_eq!(options(one, ASM, HEADER).len(), 1);
        }
        for source in [&volatile, &different_macro] {
            assert!(options(source, ASM, HEADER).is_empty());
        }
        assert!(options(SOURCE, ASM, alias).is_empty());
    }

    #[test]
    fn requires_a_unique_source_site_for_each_target_slot() {
        let duplicated = SOURCE.replace("&callbacks, void **, 4", "&callbacks, void **, 0");
        assert!(options(&duplicated, ASM, HEADER).is_empty());
    }
}
