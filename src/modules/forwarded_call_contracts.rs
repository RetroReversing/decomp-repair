//! Restore missing direct-call arguments when the callee contract and entry registers agree.
use super::argument_passthrough_to_callees::{parameters, written};
use super::callee_contracts::{signature, Signature};
use super::csource::{blank, find, strip};
use super::integer_repair_support::{calls, edit, split_args, view, View, IDENT, INTEGER};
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
}
