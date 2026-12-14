//! Rust-only repair: a short function whose frame holds dead word copies (stores never read, slot-to-slot copies
//! after a call), written from the target as one 8-byte local record per slot.
//!
//! In an N64 game built with SN GCC 2.8.1 `-G0 -mips3 -O2`, a 17-instruction function stores its second argument to
//! three frame slots (`sw $a1, 0x18($sp)`, `0x30`, `0x28`), passes the address of a fourth (`addiu $a1, $sp, 0x38`,
//! filled in the call's delay slot from `8($a0)`), and after the call copies two slots into two more (`lw $v0,
//! 0x28($sp)` ... `sw $v0, 0x20($sp)`). Nothing reads the copies: they are stores into locals that live in memory,
//! which GCC 2.x never deletes (it has no dead-store pass for frame memory). Every slot sits 8 bytes from the next
//! with only the first word used: an aggregate local (a record or a two-word array) gets a `BIGGEST_ALIGNMENT` slot
//! under `-mips3`, and only aggregates stay in memory without having their address taken. m2c folds the copies
//! into a few scalars, merges two slots into one array and drops the last copy, so no rewrite of its text gets the
//! frame back (the draft scored 625; every one of the library's children too).
//!
//! The body is re-read from the target instead: for a straight-line function (frame stores and loads, field loads
//! off a parameter, register copies, slot addresses and at most a few calls, no branches, no saved registers) each
//! slot store becomes `spXX[0] = value;`, each argument a parameter, a slot (`spXX`) or a loaded value, and every
//! slot is declared `s32 spXX[2];` in ascending offset order (GCC lays locals out in declaration order). The call's
//! prototype must be in the source (its argument count). Byte-identical on that function (625 -> 0); a hypothesis
//! about the original (records of which only the first word is used), not a controlled study.
//!
//! A slot may also hold a parameter plus a constant (`addiu $a0, $a0, 8; sw $a0, 0x38($sp)`), written `(s32)arg0 + 0x8`:
//! a look-alike's saved best (scalars behind m2c's addressable-parameter scaffolding) went 525 -> 0 in one child.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeSet, HashMap};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_slot_copy_records",
    families: &["frame_slot_copy_records"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_slot_copy_records";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// One target instruction: mnemonic and operands (spaces removed).
fn instructions(asm: &str) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    for raw in asm.lines() {
        let mut line = raw.to_string();
        while let (Some(a), Some(b)) = (line.find("/*"), line.find("*/")) {
            if b < a {
                break;
            }
            line.replace_range(a..b + 2, " ");
        }
        let line = line.split('#').next().unwrap_or("").split("//").next().unwrap_or("").trim().to_string();
        if line.is_empty() || line.ends_with(':') || line.starts_with('.') || line.starts_with("glabel") || line.starts_with("endlabel")
            || line.starts_with("nonmatching") || line.starts_with("dlabel") || line.starts_with("jlabel")
        {
            continue;
        }
        let mut words = line.splitn(2, char::is_whitespace);
        let op = words.next().unwrap_or("").to_string();
        let operands: Vec<String> =
            words.next().unwrap_or("").split(',').map(|o| o.trim().replace(' ', "")).filter(|o| !o.is_empty()).collect();
        out.push((op, operands));
    }
    out
}

fn reg(o: &str) -> String {
    let o = o.strip_prefix('$').unwrap_or(o);
    match o {
        "4" => "a0".into(),
        "5" => "a1".into(),
        "6" => "a2".into(),
        "7" => "a3".into(),
        _ => o.to_string(),
    }
}

fn number(t: &str) -> Option<i64> {
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        t.parse::<i64>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// `off(base)` as `(offset, base register)`.
fn memory(o: &str) -> Option<(i64, String)> {
    let open = o.find('(')?;
    let close = o.rfind(')')?;
    let off = if open == 0 { 0 } else { number(&o[..open])? };
    Some((off, reg(&o[open + 1..close])))
}

/// The parameter names of the definition whose body opens at `opening`.
fn parameter_names(clean: &[char], opening: usize) -> Option<(usize, usize, Vec<(String, String)>)> {
    let close = clean[..opening].iter().rposition(|&c| c == ')')?;
    let open = clean[..close].iter().rposition(|&c| c == '(')?;
    let inner = st(&clean[open + 1..close]);
    let mut out = vec![];
    for part in inner.split(',') {
        let text = part.trim();
        if text.is_empty() || text == "void" {
            continue;
        }
        if text.contains('(') || text.contains('[') || text == "..." {
            return None;
        }
        let at = text.rfind(|c: char| !ident_char(c)).map(|p| p + 1)?;
        let (ty, name) = (text[..at].trim().to_string(), text[at..].to_string());
        if name.is_empty() || ty.is_empty() {
            return None;
        }
        out.push((ty, name));
    }
    Some((open, close, out))
}

/// How many arguments the source's prototype of `callee` takes (`None` when it has no prototype or takes `...`).
fn prototype_arity(clean: &str, callee: &str, before: usize) -> Option<usize> {
    let head = &clean[..before];
    let mut from = 0;
    let mut found = None;
    while let Some(i) = head[from..].find(callee) {
        let at = from + i;
        from = at + callee.len();
        let prev = head[..at].chars().last();
        if prev.map_or(false, ident_char) {
            continue;
        }
        let rest = head[from..].trim_start();
        if !rest.starts_with('(') {
            continue;
        }
        let close = rest.find(')')?;
        let after = rest[close + 1..].trim_start();
        if !after.starts_with(';') {
            continue;
        }
        let inner = rest[1..close].trim();
        if inner.contains("...") {
            return None;
        }
        found = Some(if inner.is_empty() || inner == "void" { 0 } else { inner.split(',').count() });
    }
    found
}

fn is_float(ty: &str) -> bool {
    !ty.contains('*') && ty.split(|c: char| !ident_char(c)).any(|w| matches!(w, "float" | "double" | "f32" | "f64"))
}

/// The new body's statements and slots, read from the target; `None` when the function is not that shape.
fn read_body(ins: &[(String, Vec<String>)], params: &[String], clean: &str, before: usize) -> Option<(Vec<String>, BTreeSet<i64>)> {
    let mut regs: HashMap<String, String> = HashMap::new();
    for (k, p) in params.iter().enumerate().take(4) {
        regs.insert(format!("a{k}"), p.clone());
    }
    let mut frame = None;
    let mut ra_slot = None;
    let mut statements = vec![];
    let mut slots = BTreeSet::new();
    let (mut stored, mut read) = (BTreeSet::new(), BTreeSet::new());
    let mut calls = 0;
    let mut i = 0;
    let mut ended = false;
    // Executes one non-control instruction.
    fn step(
        op: &str,
        a: &[String],
        regs: &mut HashMap<String, String>,
        frame: &mut Option<i64>,
        ra_slot: &mut Option<i64>,
        statements: &mut Vec<String>,
        slots: &mut BTreeSet<i64>,
        stored: &mut BTreeSet<i64>,
        read: &mut BTreeSet<i64>,
    ) -> Option<()> {
        let local = |o: i64, frame: &Option<i64>, ra: &Option<i64>| -> bool {
            matches!(frame, Some(f) if o >= 0x10 && o < *f && o % 8 == 0 && Some(o) != *ra)
        };
        match op {
            "nop" => {}
            "addiu" if a.len() == 3 && reg(&a[0]) == "sp" && reg(&a[1]) == "sp" => {
                let n = number(&a[2])?;
                if n < 0 {
                    if frame.is_some() {
                        return None;
                    }
                    *frame = Some(-n);
                }
            }
            "addiu" if a.len() == 3 && reg(&a[1]) == "sp" => {
                let o = number(&a[2])?;
                if !local(o, frame, ra_slot) {
                    return None;
                }
                slots.insert(o);
                read.insert(o);
                regs.insert(reg(&a[0]), format!("sp{o:X}"));
            }
            // A parameter plus a constant (`addiu $a0, $a0, 8` stored to a slot): the word `(s32)p + 0x8`,
            // whatever the parameter's type.
            "addiu" if a.len() == 3 => {
                let p = regs.get(&reg(&a[1]))?.clone();
                if !p.chars().all(ident_char) {
                    return None;
                }
                let n = number(&a[2])?;
                let value = if n < 0 { format!("(s32){p} - {:#X}", -n) } else { format!("(s32){p} + {n:#X}") };
                regs.insert(reg(&a[0]), value);
            }
            "sw" if a.len() == 2 => {
                let r = reg(&a[0]);
                let (o, base) = memory(&a[1])?;
                if base != "sp" {
                    return None;
                }
                if r == "ra" {
                    *ra_slot = Some(o);
                    return Some(());
                }
                if !local(o, frame, ra_slot) {
                    return None;
                }
                let value = regs.get(&r)?.clone();
                slots.insert(o);
                stored.insert(o);
                statements.push(format!("sp{o:X}[0] = {value};"));
            }
            "lw" if a.len() == 2 => {
                let r = reg(&a[0]);
                let (o, base) = memory(&a[1])?;
                if r == "ra" {
                    return (base == "sp").then_some(());
                }
                if base == "sp" {
                    if !local(o, frame, ra_slot) {
                        return None;
                    }
                    slots.insert(o);
                    read.insert(o);
                    regs.insert(r, format!("sp{o:X}[0]"));
                } else {
                    let p = regs.get(&base)?.clone();
                    if !p.chars().all(ident_char) {
                        return None;
                    }
                    let value = if o == 0 { format!("*(s32 *){p}") } else { format!("*(s32 *)((s8 *){p} + {o:#X})") };
                    regs.insert(r, value);
                }
            }
            "move" if a.len() == 2 => {
                let v = regs.get(&reg(&a[1]))?.clone();
                regs.insert(reg(&a[0]), v);
            }
            "addu" | "or" if a.len() == 3 && reg(&a[2]) == "zero" => {
                let v = regs.get(&reg(&a[1]))?.clone();
                regs.insert(reg(&a[0]), v);
            }
            _ => return None,
        }
        Some(())
    }
    while i < ins.len() {
        let (op, a) = (&ins[i].0, &ins[i].1);
        if ended {
            if op != "nop" {
                return None;
            }
            i += 1;
            continue;
        }
        if op == "jal" && a.len() == 1 {
            let callee = a[0].clone();
            if !callee.chars().all(ident_char) {
                return None;
            }
            let slot = ins.get(i + 1)?;
            step(&slot.0, &slot.1, &mut regs, &mut frame, &mut ra_slot, &mut statements, &mut slots, &mut stored, &mut read)?;
            let n = prototype_arity(clean, &callee, before)?;
            if n > 4 {
                return None;
            }
            let mut args = vec![];
            for k in 0..n {
                args.push(regs.get(&format!("a{k}"))?.clone());
            }
            statements.push(format!("{callee}({});", args.join(", ")));
            for r in ["v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9", "at"] {
                regs.remove(r);
            }
            calls += 1;
            i += 2;
            continue;
        }
        if op == "jr" && a.len() == 1 && reg(&a[0]) == "ra" {
            let slot = ins.get(i + 1)?;
            step(&slot.0, &slot.1, &mut regs, &mut frame, &mut ra_slot, &mut statements, &mut slots, &mut stored, &mut read)?;
            ended = true;
            i += 2;
            continue;
        }
        if op.starts_with('b') || op.starts_with('j') {
            return None;
        }
        step(op, a, &mut regs, &mut frame, &mut ra_slot, &mut statements, &mut slots, &mut stored, &mut read)?;
        i += 1;
    }
    // Only the dead-copy shape: some slot is stored and never read again (or copied from another slot).
    let dead = stored.iter().any(|o| !read.contains(o));
    if !ended || calls == 0 || !dead || slots.len() < 2 {
        return None;
    }
    Some((statements, slots))
}

/// `variants(source, name, asm)`: one `(family, text)` pair, the body re-read from the target, when it fits.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((_, _, params)) = parameter_names(&part.clean, part.opening) else { return vec![] };
    if params.iter().take(4).any(|(ty, _)| is_float(ty)) {
        return vec![];
    }
    // The return type: void only (a value the target returns would need its register read).
    let head = st(&part.clean[..part.opening]);
    let line_start = head[..head.rfind(&st(name)).unwrap_or(0)].rfind(['\n', ';', '}']).map_or(0, |p| p + 1);
    if head[line_start..].split(|c: char| !ident_char(c)).filter(|w| !w.is_empty()).next() != Some("void") {
        return vec![];
    }
    let body = st(part.body());
    // m2c's addressable-parameter scaffolding (`s32 arg1; (void)&arg1; arg1 = arg1_in;`): the parameter is `arg1`.
    let mut renames = vec![];
    let mut names = vec![];
    for (_, p) in &params {
        if let Some(base) = p.strip_suffix("_in") {
            if body.contains(&format!("{base} = {p};")) {
                renames.push((p.clone(), base.to_string()));
                names.push(base.to_string());
                continue;
            }
        }
        names.push(p.clone());
    }
    let clean = st(&part.clean);
    let ins = instructions(&st(asm));
    let Some((statements, slots)) = read_body(&ins, &names, &clean, part.opening) else { return vec![] };
    let Some(close) = part.clean[..part.end].iter().rposition(|&c| c == '}') else { return vec![] };
    let mut text = String::from("\n");
    for o in &slots {
        text.push_str(&format!("    s32 sp{o:X}[2];\n"));
    }
    text.push('\n');
    for s in &statements {
        text.push_str(&format!("    {s}\n"));
    }
    let mut edits = vec![(part.opening + 1, close, cs(&text))];
    if let Some((open, pclose, _)) = parameter_names(&part.clean, part.opening) {
        let mut sig = st(&source[open..=pclose]);
        for (from, to) in &renames {
            sig = sig.replace(&format!(" {from})"), &format!(" {to})")).replace(&format!(" {from},"), &format!(" {to},"));
        }
        edits.push((open, pclose + 1, cs(&sig)));
    }
    let out = edit(source, &edits);
    if out == source {
        return vec![];
    }
    vec![(cs(FAMILY), out)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_slot_copy_records.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("frame_slot_copy_records.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "M2C_UNK func_8001C210(s32, s32 *);                  /* extern */\n\n\
void func_800224D8(void *arg0, s32 arg1_in) {\n  s32 arg1;\n    s32 sp18;\n    s32 sp20;\n    s32 sp28;\n    s32 sp30[2];\n\
  (void)&arg1;\n  arg1 = arg1_in;\n\n    sp18 = arg1;\n    sp30[0] = arg1;\n    arg1 = sp30[0];\n    sp28 = arg1;\n\
    sp30[0] = M2C_FIELD(arg0, s32 *, 8);\n    func_8001C210(arg1, sp30);\n    sp20 = sp28;\n}\n";

    const ASM: &str = "glabel func_800224D8\naddiu      $sp, $sp, -0x48\nsw         $ra, 0x40($sp)\nsw         $a1, 0x18($sp)\n\
sw         $a1, 0x30($sp)\nsw         $a1, 0x28($sp)\nlw         $v0, 8($a0)\nmove       $a0, $a1\naddiu      $a1, $sp, 0x38\n\
jal        func_8001C210\nsw         $v0, 0x38($sp)\nlw         $v0, 0x28($sp)\nlw         $v1, 0x18($sp)\nlw         $ra, 0x40($sp)\n\
sw         $v0, 0x20($sp)\nsw         $v1, 0x10($sp)\njr         $ra\naddiu      $sp, $sp, 0x48\nendlabel func_800224D8\n";

    #[test]
    fn rebuilds_the_dead_copies_as_records() {
        let v = variants(&cs(DRAFT), &cs("func_800224D8"), &cs(ASM));
        assert_eq!(v.len(), 1);
        let t = st(&v[0].1);
        assert!(t.contains("void func_800224D8(void *arg0, s32 arg1) {"), "{t}");
        let want = concat!(
            "    s32 sp10[2];\n    s32 sp18[2];\n    s32 sp20[2];\n    s32 sp28[2];\n    s32 sp30[2];\n    s32 sp38[2];\n\n",
            "    sp18[0] = arg1;\n    sp30[0] = arg1;\n    sp28[0] = arg1;\n",
            "    sp38[0] = *(s32 *)((s8 *)arg0 + 0x8);\n",
            "    func_8001C210(arg1, sp38);\n    sp20[0] = sp28[0];\n    sp10[0] = sp18[0];\n}\n",
        );
        assert!(t.ends_with(want), "{t}");
    }

    #[test]
    fn declines_branches_live_slots_and_missing_prototypes() {
        let branchy = ASM.replace("move       $a0, $a1\n", "beqz $a1, .L1\nnop\n");
        assert!(variants(&cs(DRAFT), &cs("func_800224D8"), &cs(&branchy)).is_empty());
        let no_proto = DRAFT.replace("M2C_UNK func_8001C210(s32, s32 *);", "");
        assert!(variants(&cs(&no_proto), &cs("func_800224D8"), &cs(ASM)).is_empty());
        // Every slot read again: an ordinary spill, not dead copies.
        let live = "addiu $sp, $sp, -0x20\nsw $ra, 0x18($sp)\nsw $a0, 0x10($sp)\njal g\nnop\nlw $a0, 0x10($sp)\njal g\nnop\nlw $ra, 0x18($sp)\njr $ra\naddiu $sp, $sp, 0x20\n";
        let src = "void g(s32);\nvoid f(s32 a) {\n    g(a);\n    g(a);\n}\n";
        assert!(variants(&cs(src), &cs("f"), &cs(live)).is_empty());
        let saved = ASM.replace("sw         $a1, 0x18($sp)\n", "sw $s0, 0x18($sp)\n");
        assert!(variants(&cs(DRAFT), &cs("func_800224D8"), &cs(&saved)).is_empty());
    }
    #[test]
    fn reads_a_parameter_plus_constant_slot() {
        // A look-alike whose fourth slot holds `arg0 + 8` (`addiu $a0, $a0, 8; sw $a0, 0x38($sp)`), from a saved
        // best that wrote the slots as scalars behind m2c's addressable-parameter scaffolding (525 -> 0).
        let saved = "M2C_UNK func_8001C210(s32, s32 *);\n\nvoid func_80022494(s32 arg0, s32 arg1_in) {\n  s32 arg1;\n\
    s32 sp18;\n    s32 sp20;\n    s32 sp28;\n    s32 sp30;\n    s32 sp38[2];\n  (void)&arg1;\n  arg1 = arg1_in;\n\n\
    sp38[0] = arg0 + 8;\n    sp18 = arg1;\n    arg1 = sp18;\n    sp30 = arg1;\n    sp28 = arg1;\n\
    func_8001C210(arg1, sp38);\n    sp20 = sp28;\n}\n";
        let asm = "nonmatching func_80022494, 0x44\n\nglabel func_80022494\naddiu $sp, $sp, -0x48\naddiu $a0, $a0, 0x8\nsw $a0, 0x38($sp)\naddu $a0, $a1, $zero\n\
sw $a1, 0x18($sp)\nsw $a1, 0x30($sp)\nsw $a1, 0x28($sp)\nsw $ra, 0x40($sp)\njal func_8001C210\naddiu $a1, $sp, 0x38\n\
lw $v0, 0x28($sp)\nlw $v1, 0x18($sp)\nlw $ra, 0x40($sp)\nsw $v0, 0x20($sp)\nsw $v1, 0x10($sp)\njr $ra\naddiu $sp, $sp, 0x48\nendlabel func_80022494\n";
        let v = variants(&cs(saved), &cs("func_80022494"), &cs(asm));
        assert_eq!(v.len(), 1);
        let t = st(&v[0].1);
        assert!(t.contains("void func_80022494(s32 arg0, s32 arg1) {"), "{t}");
        assert!(t.contains("    sp38[0] = (s32)arg0 + 0x8;\n    sp18[0] = arg1;\n"), "{t}");
        assert!(t.ends_with("    func_8001C210(arg1, sp38);\n    sp20[0] = sp28[0];\n    sp10[0] = sp18[0];\n}\n"), "{t}");
    }
}
