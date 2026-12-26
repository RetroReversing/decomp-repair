//! Restore missing direct-call arguments when the callee contract and entry registers agree.
use super::argument_passthrough_to_callees::{parameters, written};
use super::callee_contracts::{signature, Signature};
use super::csource::{blank, find, strip};
use super::integer_repair_support::{calls, edit, integer, split_args, view, View, IDENT, INTEGER};
use super::mips_runtime::incoming_arguments;
use super::passthrough_argument_repairs::{entry_arguments_reach_site, transfer};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "forwarded_call_contracts";
const ARGUMENTS: [&str; 4] = ["a0", "a1", "a2", "a3"];
const SEED_EVIDENCE: &str = "/* decompdecomp MIPS callee seed:";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header", "callees"],
    order: 110,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn as_string(text: &[char]) -> String {
    text.iter().collect()
}

fn abi_type(ty: &str) -> bool {
    ty.ends_with('*') && !ty.contains('?')
        || matches!(ty, "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "void")
}

fn callee_signature(text: &[char], callee: &str, suffix: &str, named: bool) -> Option<Signature> {
    let ty = format!(r"(?:{INTEGER}|void)(?:[ \t]*\*)*");
    let declaration = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?({ty})[ \t]*\b{callee}[ \t]*\(([^(){{}};]*)\)[ \t\r\n]*{suffix}"
    ));
    let found = declaration.find_all(text);
    let [hit] = found.as_slice() else { return None };
    let sig = signature(group(text, hit, 1), group(text, hit, 2), named)?;
    (abi_type(&sig.0)
        && !sig.1.is_empty()
        && sig.1.len() <= ARGUMENTS.len()
        && sig.1.iter().all(|ty| abi_type(ty)))
    .then_some(sig)
}

fn contract(context: &[char], clean: &[char], callee: &str) -> Option<Signature> {
    if let Some(confirmed) = callee_signature(clean, callee, r"\{", true) {
        return Some(confirmed);
    }
    // An open callee's seed is only a hypothesis. Use its argument types when
    // the callee actually reads precisely those incoming integer registers.
    let text = as_string(context);
    let mut candidates = text.split(SEED_EVIDENCE).skip(1).filter_map(|record| {
        let (record, _) = record.split_once("*/")?;
        let (declaration, target) = record.trim_start().split_once('\n')?;
        let seed = callee_signature(&cs(declaration), callee, r";", true)?;
        // Infer an unused call's prototype only for the seed's void form.
        if seed.0 != "void" {
            return None;
        }
        let incoming = incoming_arguments(&cs(target)).ok()?;
        let expected: Vec<_> = ARGUMENTS[..seed.1.len()]
            .iter()
            .map(|arg| format!("${arg}"))
            .collect();
        (incoming.integer == expected
            && incoming.floating.is_empty()
            && incoming.incoming_stack_slots.is_empty())
        .then_some(seed)
    });
    let first = candidates.next()?;
    candidates.next().is_none().then_some(first)
}

fn reconstruct(
    part: &View,
    asm: &[char],
    callee: &[char],
    site: usize,
    delay: &(String, Text),
    parameters: usize,
    args: &[&[char]],
    named: &[usize],
) -> Option<Text> {
    let mut origins = Vec::new();
    for (slot, reg) in ARGUMENTS.iter().enumerate() {
        if entry_arguments_reach_site(asm, callee, &[slot], &[], Some(site)).ok()? {
            origins.push((reg.to_string(), slot));
        }
    }
    // A delay-slot move from one of those still-live registers can populate a
    // different argument slot, e.g. `jal read; move $a1, $a2`.
    if !transfer(&mut origins, &delay.0, &delay.1) {
        return None;
    }

    let mut existing = args.iter().copied().peekable();
    let mut rebuilt = Vec::with_capacity(parameters);
    for reg in &ARGUMENTS[..parameters] {
        let origin = origins.iter().find(|(r, _)| r == reg).map(|(_, slot)| slot);
        let value = if let Some(origin) = origin {
            if !named.contains(origin) {
                return None;
            }
            let parameter = cs(&format!("arg{origin}"));
            if existing.peek().is_some_and(|&arg| arg == parameter) {
                existing.next()?;
            } else if written(part.body(), &parameter)
                || re(&format!(r"\b{IDENT}\s+(?:\*\s*)*arg{origin}\b"))
                    .search(part.body(), 0)
                    .is_some()
                || args.iter().any(|arg| *arg == parameter)
                || rebuilt.contains(&parameter)
            {
                return None;
            }
            parameter
        } else {
            existing.next()?.to_vec()
        };
        rebuilt.push(value);
    }
    existing
        .next()
        .is_none()
        .then(|| rebuilt.join(&[',', ' '][..]))
}

/// A pointer followed by two o32 doubles leaves a1 free, uses a2/a3 for
/// the first pair, and passes the second through two stack words.
fn split_double_target(asm: &[char], callee: &str, offsets: [usize; 5]) -> bool {
    let rows = instructions(asm);
    let body: String = rows
        .iter()
        .filter(|(op, _)| op != "nonmatching")
        .map(|(op, arguments)| {
            format!(
                "{op} {}",
                as_string(arguments).split_whitespace().collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let imm = r"(0[xX][0-9a-fA-F]+|[0-9]+)";
    let callee = as_string(&super::escape(&cs(callee)));
    let pattern = format!(
        concat!(
            r"\Aaddiu \$sp,\$sp,-{imm}\nsw \$ra,{imm}\(\$sp\)\n",
            r"(?:or \$a1,\$a0,\$zero|move \$a1,\$a0)\n",
            r"lwc1 (\$[a-z0-9]+),{imm}\(\$a1\)\nlwc1 (\$[a-z0-9]+),{imm}\(\$a1\)\n",
            r"lw \$a2,{imm}\(\$a1\)\nlw \$a3,{imm}\(\$a1\)\n",
            r"addiu \$a0,\$a0,{imm}\nswc1 \3,(?:0x10|16)\(\$sp\)\n",
            r"jal {callee}\nswc1 \5,(?:0x14|20)\(\$sp\)\n",
            r"lw \$ra,\2\(\$sp\)\naddiu \$sp,\$sp,\1\njr \$ra\nnop *\Z",
        ),
        imm = imm,
        callee = callee,
    );
    let body = cs(&body);
    let Some(hit) = re(&pattern).match_at(&body, 0) else {
        return false;
    };
    let odd = as_string(group(&body, &hit, 3));
    let even = as_string(group(&body, &hit, 5));
    let numbered = |register: &str| register.strip_prefix("$f")?.parse::<u8>().ok();
    let paired = match (numbered(&odd), numbered(&even)) {
        (Some(odd), Some(even)) => even < 32 && even % 2 == 0 && odd == even + 1,
        _ => even == "$ft0" && odd == "$ft0f",
    };
    paired
        && [9, 7, 8, 4, 6]
            .iter()
            .zip(offsets)
            .all(|(&index, offset)| integer(group(&body, &hit, index)) == Some(offset as i128))
}

fn split_double_wrapper(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
    callees: &[char],
) -> Option<Text> {
    let part = view(source, name)?;
    let caller = as_string(name);
    let imm = r"(0[xX][0-9a-fA-F]+|[0-9]+)";
    let pattern = format!(
        concat!(
            r"\A\s*void\s+({ident})\(\s*void\s*\*\s*,\s*void\s*\*\s*,\s*s32\s*,\s*s32\s*,\s*f32\s*,\s*f32\s*\)\s*;",
            r"\s*void\s+{caller}\(\s*u8\s*\*\s*({ident})\s*\)\s*\{{",
            r"\s*f32\s+({ident})\s*=\s*\*\(\s*f32\s*\*\s*\)\(\s*\2\s*\+\s*{imm}\s*\)\s*;",
            r"\s*f32\s+({ident})\s*=\s*\*\(\s*f32\s*\*\s*\)\(\s*\2\s*\+\s*{imm}\s*\)\s*;",
            r"\s*\1\(\s*\2\s*\+\s*{imm}\s*,\s*\2\s*,",
            r"\s*\*\(\s*s32\s*\*\s*\)\(\s*\2\s*\+\s*{imm}\s*\)\s*,",
            r"\s*\*\(\s*s32\s*\*\s*\)\(\s*\2\s*\+\s*{imm}\s*\)\s*,",
            r"\s*\3\s*,\s*\5\s*\)\s*;\s*\}}\s*\Z",
        ),
        ident = IDENT,
        caller = as_string(&super::escape(name)),
        imm = imm,
    );
    let hit = re(&pattern).match_at(&part.clean, 0)?;
    let callee = as_string(group(&part.clean, &hit, 1));
    let record = format!("{caller}CallRecord");
    let conflict = re(&format!(r"\b(?:{callee}|{record})\b"));
    if conflict.search(&blank(header), 0).is_some() || callee == caller {
        return None;
    }

    // A matched definition is required. A machine seed is only a guess and
    // does not distinguish double arguments from adjacent unrelated words.
    let declaration = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?({INTEGER}|void)[ \t]+{callee}[ \t]*\(([^(){{}};]*)\)\s*\{{"
    ));
    let context = blank(callees);
    let hits = declaration.find_all(&context);
    let [definition] = hits.as_slice() else {
        return None;
    };
    let sig = signature(
        group(&context, definition, 1),
        group(&context, definition, 2),
        true,
    )?;
    let [pointer, first, second] = sig.1.as_slice() else {
        return None;
    };
    let field_type = match pointer.as_str() {
        "s16*" => "s16",
        "u16*" => "u16",
        _ => return None,
    };
    if first != "f64" || second != "f64" {
        return None;
    }

    let offset = |index| usize::try_from(integer(group(&part.clean, &hit, index))?).ok();
    let dest = offset(7)?;
    let low_first = offset(8)?;
    let high_first = offset(9)?;
    let low_second = offset(4)?;
    let high_second = offset(6)?;
    if [dest, low_first, low_second]
        .into_iter()
        .any(|off| off > 0x7fff)
        || low_first % 8 != 0
        || low_second % 8 != 0
        || dest % 2 != 0
        || high_first != low_first + 4
        || high_second != low_second + 4
        || !split_double_target(
            asm,
            &callee,
            [dest, low_first, high_first, low_second, high_second],
        )
    {
        return None;
    }
    let mut fields = [
        (dest, 2, field_type, "destination"),
        (low_first, 8, "f64", "first"),
        (low_second, 8, "f64", "second"),
    ];
    fields.sort_by_key(|field| field.0);
    let mut layout = String::new();
    let mut end = 0;
    for (start, size, ty, field) in fields {
        if start < end {
            return None;
        }
        if start > end {
            layout.push_str(&format!("    u8 pad_{end:X}[0x{:X}];\n", start - end));
        }
        layout.push_str(&format!("    {ty} {field};\n"));
        end = start + size;
    }
    let base = as_string(group(&part.clean, &hit, 2));
    let result = sig.0;
    Some(cs(&format!(
        "typedef struct {{\n{layout}}} {record};\n\n{result} {callee}({field_type} *, f64, f64);\n\n\
         void {caller}({record} *{base}) {{\n    {callee}(&{base}->destination, {base}->first, {base}->second);\n}}\n"
    )))
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
    callees: &[char],
) -> Vec<(Text, Text)> {
    if asm.is_empty() || callees.is_empty() {
        return vec![];
    }
    if let Some(child) = split_double_wrapper(source, name, asm, header, callees) {
        return vec![(cs(FAMILY), child)];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some(named) = parameters(&part) else {
        return vec![];
    };
    let named: Vec<_> = named.into_iter().map(|(_, slot)| slot).collect();
    if named.iter().copied().ne(0..named.len()) {
        return vec![];
    }
    let Some((fn_start, _)) = find(source, name) else {
        return vec![];
    };
    let rows = instructions(asm);
    if rows.len() > 64 {
        return vec![];
    }
    let mut site_delays = BTreeMap::<Text, Vec<_>>::new();
    for pair in rows.windows(2) {
        if pair[0].0 == "jal" {
            site_delays
                .entry(pair[0].1.clone())
                .or_default()
                .push(&pair[1]);
        }
    }
    let context = blank(callees);
    let header = blank(header);
    let mut edits: Vec<Edit> = vec![];
    let mut declarations = String::new();
    for (callee, delays) in site_delays {
        let spelling = as_string(&callee);
        if callee == name || re(&format!(r"{IDENT}\Z")).match_at(&callee, 0).is_none() {
            continue;
        }
        let Some(sig) = contract(callees, &context, &spelling) else {
            continue;
        };
        let decl = re_m(&format!(
            r"^[ \t]*[^#;{{}}\n]*\b{spelling}\s*\(([^(){{}};]*)\)\s*;"
        ));
        let header_decl = decl.find_all(&header);
        if !header_decl.is_empty()
            && callee_signature(&header, &spelling, r";", false).as_ref() != Some(&sig)
        {
            continue;
        }
        let local = decl.find_all(&part.clean[..fn_start]);
        if local.len() > 1
            || local.first().is_some_and(|hit| {
                let (start, stop) = span(hit, 0);
                re(r"\b(?:static|typedef|inline|asm|__asm__)\b")
                    .search(&part.clean[start..stop], 0)
                    .is_some()
            })
        {
            continue;
        }
        let sites = calls(&part, &callee);
        if sites.is_empty() || sites.len() != delays.len() {
            continue;
        }
        let mut replacements = Vec::new();
        for (site, ((start, stop), delay)) in sites.into_iter().zip(delays).enumerate() {
            let args = &part.clean[start..stop];
            let args: Vec<_> = if strip(args).is_empty() {
                vec![]
            } else {
                split_args(args)
                    .into_iter()
                    .map(|(a, b)| strip(&args[a..b]))
                    .collect()
            };
            if args.len() == sig.1.len() {
                continue;
            }
            if args.len() > sig.1.len()
                || (sig.0 == "void"
                    && !re(r"(?:\A|[;{{}}])[ \t\r\n]*[A-Za-z_]\w*[ \t]*\(\Z")
                        .search(&part.clean[part.opening..start], 0)
                        .is_some())
            {
                replacements.clear();
                break;
            }
            let Some(rebuilt) =
                reconstruct(&part, asm, &callee, site, delay, sig.1.len(), &args, &named)
            else {
                replacements.clear();
                break;
            };
            replacements.push((start, stop, rebuilt));
        }
        if replacements.is_empty() {
            continue;
        }
        let prototype = format!("{} {spelling}({});", sig.0, sig.1.join(", "));
        if let Some(hit) = local.first() {
            let (start, stop) = span(hit, 0);
            replacements.push((start, stop, cs(&prototype)));
        } else if header_decl.is_empty() {
            declarations.push_str(&prototype);
            declarations.push('\n');
        }
        edits.extend(replacements);
    }
    if edits.is_empty() {
        return vec![];
    }
    if !declarations.is_empty() {
        declarations.push('\n');
        edits.push((fn_start, fn_start, cs(&declarations)));
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "forwarded_call_contracts.variants" => Some(list(
            &variants(
                &text(args[0]),
                &text(args[1]),
                &text(args[2]),
                &text(args[3]),
                &text(args[4]),
            ),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void sample(void *arg0, u16 *arg1, s32 arg2) {
    if (enabled(arg0)) {
        write_value(arg0, *arg1);
        return;
    }
    *arg1 = read_value(arg2);
}";

    const TARGET: &str = "
/* 00 80000000 00000000 */ beqz $t0, .Lread
/* 04 80000004 00000000 */ move $s0, $a1
/* 08 80000008 00000000 */ lhu $a1, 0($s0)
/* 0C 8000000C 00000000 */ jal write_value
/* 10 80000010 00000000 */ nop
/* 14 80000014 00000000 */ b .Ldone
/* 18 80000018 00000000 */ nop
.Lread:
/* 1C 8000001C 00000000 */ jal read_value
/* 20 80000020 00000000 */ move $a1, $a2
/* 24 80000024 00000000 */ sh $v0, 0($s0)
.Ldone:
/* 28 80000028 00000000 */ jr $ra
/* 2C 8000002C 00000000 */ nop";

    const CONTEXT: &str = "
s32 read_value(void *ctx, s32 count) { return fetch(ctx, count); }
/* decompdecomp MIPS callee seed: void write_value(void *ctx, s32 bits, s32 count);
move $s0, $a0
or $t0, $a1, $a2
jr $ra
nop
*/";

    fn proposal(source: &str, asm: &str, header: &str, callees: &str) -> String {
        let children = variants(
            &cs(source),
            &cs("sample"),
            &cs(asm),
            &cs(header),
            &cs(callees),
        );
        assert_eq!(children.len(), 1);
        as_string(&children[0].1)
    }

    #[test]
    fn restores_both_calls_with_their_prototypes() {
        let child = proposal(SOURCE, TARGET, "", CONTEXT);
        assert!(
            child.starts_with("s32 read_value(void*, s32);\nvoid write_value(void*, s32, s32);\n")
        );
        assert!(child.contains("write_value(arg0, *arg1, arg2);"));
        assert!(child.contains("*arg1 = read_value(arg0, arg2);"));
        assert!(child.contains("if (enabled(arg0)) {"));
    }

    #[test]
    fn keeps_unproven_seed_and_clobbered_parameter_unchanged() {
        let seed_disagrees = CONTEXT.replace("or $t0, $a1, $a2", "or $t0, $a1, $zero");
        let child = proposal(SOURCE, TARGET, "", &seed_disagrees);
        assert!(child.contains("write_value(arg0, *arg1);"));
        assert!(child.contains("*arg1 = read_value(arg0, arg2);"));
        let target_clobbers = TARGET.replace("lhu $a1, 0($s0)", "lhu $a2, 0($s0)");
        let child = proposal(SOURCE, &target_clobbers, "", CONTEXT);
        assert!(child.contains("write_value(arg0, *arg1);"));
        let header_disagrees = "void write_value(void *, s32);";
        let child = proposal(SOURCE, TARGET, header_disagrees, CONTEXT);
        assert!(child.contains("write_value(arg0, *arg1);"));
    }

    #[test]
    fn combines_split_double_fields_using_a_matched_contract() {
        let source = "void visit(void *, void *, s32, s32, f32, f32);
void route(u8 *arg0) {
    f32 left = *(f32 *)(arg0 + 0x20);
    f32 right = *(f32 *)(arg0 + 0x24);
    visit(arg0 + 0x42, arg0, *(s32 *)(arg0 + 0x10), *(s32 *)(arg0 + 0x14), left, right);
}";
        let target = "addiu $sp, $sp, -32
sw $ra, 28($sp)
move $a1, $a0
lwc1 $f7, 32($a1)
lwc1 $f6, 36($a1)
lw $a2, 16($a1)
lw $a3, 20($a1)
addiu $a0, $a0, 66
swc1 $f7, 16($sp)
jal visit
swc1 $f6, 20($sp)
lw $ra, 28($sp)
addiu $sp, $sp, 32
jr $ra
nop";
        let contract = "s16 visit(s16 *out, double x, double y) { return *out; }";
        let run = |target: &str, header: &str, callees: &str| {
            variants(
                &cs(source),
                &cs("route"),
                &cs(target),
                &cs(header),
                &cs(callees),
            )
        };
        let children = run(target, "", contract);
        assert_eq!(children.len(), 1);
        let child = as_string(&children[0].1);
        assert!(child.contains("u8 pad_0[0x10];\n    f64 first;"));
        assert!(child.contains("u8 pad_18[0x8];\n    f64 second;"));
        assert!(child.contains("u8 pad_28[0x1A];\n    s16 destination;"));
        assert!(child.contains("s16 visit(s16 *, f64, f64);"));
        assert!(child.contains("visit(&arg0->destination, arg0->first, arg0->second);"));
        assert!(run(
            &target.replace("swc1 $f6, 20", "swc1 $f7, 20"),
            "",
            contract
        )
        .is_empty());
        assert!(run(&target.replace("lw $a3, 20", "lw $a3, 24"), "", contract).is_empty());
        assert!(run(
            target,
            "void visit(void *, void *, s32, s32, f32, f32);",
            contract
        )
        .is_empty());
        assert!(run(target, "", "s16 visit(s16 *out, double x, double y);").is_empty());
    }
}
