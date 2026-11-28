//! ps1_gte.py: fixed GTE operations for PS1 C (register-transfer templates and the operations that may be emitted).

const COMMANDS: &[(&str, u32)] = &[
    ("rtps", 0x0180001), ("rtpt", 0x0280030), ("rt", 0x0480012),
    ("rtv0", 0x0486012), ("rtv1", 0x048E012), ("rtv2", 0x0496012),
    ("rtir", 0x049E012), ("rtir_sf0", 0x041E012),
    ("rtirtr", 0x0498012), ("rtv0tr", 0x0480012),
    ("intpl", 0x0980011), ("ncs", 0x0C8041E), ("nct", 0x0D80420),
    ("nccs", 0x108041B), ("ncct", 0x118043F), ("ncds", 0x0E80413), ("ncdt", 0x0F80416),
    ("dpcs", 0x0780010), ("dpct", 0x0F8002A), ("op12", 0x178000C), ("op0", 0x170000C),
    ("gpf12", 0x198003D), ("gpf0", 0x190003D), ("gpl12", 0x1A8003E), ("gpl0", 0x1A0003E),
    ("nclip", 0x1400006), ("avsz3", 0x158002D), ("avsz4", 0x168002E),
    ("sqr12", 0x0A80428), ("sqr0", 0x0A00428),
];

fn macro_(name: &str, operations: &[&str], clobbers: &[u32]) -> String {
    let code = operations.iter().map(|o| format!("{o};")).collect::<String>();
    let code = code.trim_end_matches(';');
    let lost = clobbers.iter().map(|r| format!("\"${r}\"")).collect::<Vec<_>>().join(", ");
    format!("#define {name}(matrix) __asm__ volatile (\"{code}\" : : \"r\"(matrix) : {lost})\n")
}

fn matrix_header() -> String {
    let rotation = ["lw $12, 0(%0)", "lw $13, 4(%0)", "ctc2 $12, $0", "ctc2 $13, $1", "lw $12, 8(%0)", "lw $13, 12(%0)",
                    "lw $14, 16(%0)", "ctc2 $12, $2", "ctc2 $13, $3", "ctc2 $14, $4"];
    let translation = ["lw $12, 20(%0)", "lw $13, 24(%0)", "ctc2 $12, $5", "lw $14, 28(%0)", "ctc2 $13, $6", "ctc2 $14, $7"];
    format!("#ifndef DECOMP_PS1_GTE\n#define DECOMP_PS1_GTE\n{}{}#endif\n",
            macro_("gte_SetRotMatrix", &rotation, &[12, 13, 14]), macro_("gte_SetTransMatrix", &translation, &[12, 13, 14]))
}

fn transfer(name: &str, operations: &[String], count: usize, clobbers: &[u32], memory: bool) -> String {
    let params = (0..count).map(|i| format!("p{i}")).collect::<Vec<_>>().join(",");
    let inputs = (0..count).map(|i| format!("\"r\"(p{i})")).collect::<Vec<_>>().join(",");
    let mut lost: Vec<String> = clobbers.iter().map(|r| format!("\"${r}\"")).collect();
    if memory {
        lost.push("\"memory\"".into());
    }
    let tail = if lost.is_empty() { String::new() } else { format!(" : {}", lost.join(",")) };
    format!("#define gte_{name}({params}) __asm__ volatile (\"{}\" : : {inputs}{tail})\n", operations.join(";"))
}

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// `header()`: the GTE macro header text.
pub fn header() -> String {
    let t = |name: &str, ops: Vec<String>| transfer(name, &ops, 1, &[], false);
    let tm = |name: &str, ops: Vec<String>| transfer(name, &ops, 1, &[], true);
    let mut out = matrix_header();
    for index in 0..3 {
        out += &t(&format!("ldv{index}"), vec![format!("lwc2 ${}, 0(%0)", 2 * index), format!("lwc2 ${}, 4(%0)", 2 * index + 1)]);
    }
    for (name, regs) in [("ldv3c", 0..6), ("ldlvl", 9..12)] {
        out += &t(name, regs.enumerate().map(|(i, r)| format!("lwc2 ${r}, {}(%0)", 4 * i)).collect());
    }
    out += &transfer("ldv3", &(0..6).map(|i| format!("lwc2 ${i}, {}(%{})", 4 * (i % 2), i / 2)).collect::<Vec<_>>(), 3, &[], false);
    for (name, regs) in [("ldsxy3", 12..15), ("ldsz3", 17..20), ("ldsz4", 16..20)] {
        let n = regs.len();
        out += &transfer(name, &regs.enumerate().map(|(i, r)| format!("mtc2 %{i}, ${r}")).collect::<Vec<_>>(), n, &[], false);
    }
    out += &transfer("ldsxy3_fifo", &v(&["mtc2 %0, $12", "mtc2 %2, $14", "mtc2 %1, $13"]), 3, &[], false);
    out += &t("lddp", v(&["mtc2 %0, $8"]));
    out += &t("ldrgb", v(&["lwc2 $6, 0(%0)"]));
    for (name, reg) in [("stsxy", 14), ("stotz", 7), ("stopz", 24), ("stsz", 19), ("stdp", 8)] {
        out += &tm(name, vec![format!("swc2 ${reg}, 0(%0)")]);
    }
    for (name, regs, offsets) in [
        ("stsxy3c", 12..15, [0, 4, 8]), ("stsxy3_gt3", 12..15, [8, 20, 32]), ("stsxy3_gt4", 12..15, [8, 20, 32]),
        ("stlvl", 9..12, [0, 4, 8]), ("stlvnl", 25..28, [0, 4, 8]),
    ] {
        out += &tm(name, regs.zip(offsets).map(|(r, o)| format!("swc2 ${r}, {o}(%0)")).collect());
    }
    for (name, regs) in [("stsxy3", 12..15), ("stsz3", 17..20)] {
        out += &transfer(name, &regs.enumerate().map(|(i, r)| format!("swc2 ${r}, 0(%{i})")).collect::<Vec<_>>(), 3, &[], true);
    }
    out += &tm("stsz3c", (0..3).map(|i| format!("swc2 ${}, {}(%0)", 17 + i, 4 * i)).collect());
    for (name, stride) in [("stsv", 2), ("stclmv", 6)] {
        let mut ops: Vec<String> = (0..3).map(|i| format!("mfc2 ${}, ${}", 12 + i, 9 + i)).collect();
        ops.extend((0..3).map(|i| format!("sh ${}, {}(%0)", 12 + i, stride * i)));
        out += &transfer(name, &ops, 1, &[12, 13, 14], true);
    }
    let mut ops: Vec<String> = (0..3).map(|i| format!("lhu ${}, {}(%0)", 12 + i, 6 * i)).collect();
    ops.extend((0..3).map(|i| format!("mtc2 ${}, ${}", 12 + i, 9 + i)));
    out += &transfer("ldclmv", &ops, 1, &[12, 13, 14], false);
    out += &transfer("stszotz", &v(&["mfc2 $12, $19", "nop", "sra $12, $12, 2", "sw $12, 0(%0)"]), 1, &[12], true);
    out += &transfer("ReadGeomScreen", &v(&["cfc2 $12, $26", "nop", "sw $12, 0(%0)"]), 1, &[12], true);
    out += &transfer("stflg", &v(&["cfc2 $12, $31", "nop", "sw $12, 0(%0)"]), 1, &[12], true);
    for index in 0..8 {
        out += &format!("#define PS1_REGISTER_S{index} __asm__(\"${}\")\n", 16 + index);
    }
    for (name, reg) in [("stopz_cpu", 24), ("stotz_cpu", 7)] {
        out += &format!("#define gte_{name}(value) __asm__ volatile (\"mfc2 %0, ${reg};\" : \"=r\"(value) : \"0\"(value))\n");
    }
    for (name, reg) in [("SetLDDQA", 27), ("SetLDDQB", 28)] {
        out += &t(name, vec![format!("ctc2 %0, ${reg}")]);
    }
    for (name, load, destination) in [("ld_intpol_sv0", "lh", "mtc2"), ("ld_intpol_sv1", "lh", "ctc2"), ("ldsv", "lhu", "mtc2"), ("ldfc", "lw", "ctc2")] {
        let (stride, first) = if name == "ldfc" { (4, 21) } else { (2, if destination == "ctc2" { 21 } else { 9 }) };
        let mut ops: Vec<String> = (0..3).map(|i| format!("{load} ${}, {}(%0)", 12 + i, stride * i)).collect();
        ops.extend((0..3).map(|i| format!("{destination} ${}, ${}", 12 + i, first + i)));
        out += &transfer(name, &ops, 1, &[12, 13, 14], false);
    }
    for (name, operation, first) in [("ld_intpol_far", "ctc2", 21), ("ld_intpol_ir", "mtc2", 9)] {
        let mut ops: Vec<String> = (0..3).map(|i| format!("lh ${}, {}(%0)", 12 + i, 2 * i)).collect();
        ops.extend((0..3).map(|i| format!("{operation} ${}, ${}", 12 + i, first + i)));
        out += &transfer(name, &ops, 1, &[12, 13, 14], false);
    }
    out += &tm("strgb", v(&["swc2 $22, 0(%0)"]));
    out += &transfer("strgb3", &(0..3).map(|i| format!("swc2 ${}, 0(%{i})", 20 + i)).collect::<Vec<_>>(), 3, &[], true);
    let mut ops: Vec<String> = (0..3).map(|i| format!("lwc2 ${}, 0(%{i})", 20 + i)).collect();
    ops.push("lwc2 $6, 0(%2)".into());
    out += &transfer("ldrgb3", &ops, 3, &[], false);
    for name in ["stsxy3_g3", "stsxy3_g4", "stsxy3_ft3", "stsxy3_ft4"] {
        out += &tm(name, (0..3).map(|i| format!("swc2 ${}, {}(%0)", 12 + i, 8 + 8 * i)).collect());
    }
    for (name, command) in COMMANDS {
        out += &format!("#define gte_{name}() __asm__ volatile (\"nop;nop;cop2 0x{command:07X}\")\n");
        out += &format!("#define gte_{name}_wait() __asm__ volatile (\"nop;cop2 0x{command:07X}\")\n");
        out += &format!("#define gte_{name}_b() __asm__ volatile (\"cop2 0x{command:07X}\")\n");
    }
    out
}

/// `supported(word)`: whether a GTE instruction can come from the fixed intrinsics.
pub fn supported(word: i64) -> bool {
    let opcode = word >> 26;
    let reg = (word >> 11) & 31;
    if opcode == 0x32 || opcode == 0x3A {
        let data = (word >> 16) & 31;
        return if opcode == 0x32 {
            matches!(data, 0..=6 | 9 | 10 | 11 | 20 | 21 | 22)
        } else {
            matches!(data, 7..=14 | 17..=22 | 24..=27)
        };
    }
    if opcode != 0x12 {
        return false;
    }
    if word & (1 << 25) != 0 {
        return COMMANDS.iter().any(|(_, c)| *c as i64 == (word & 0x1FFFFFF));
    }
    let op = (word >> 21) & 31;
    (op == 6 && (reg <= 7 || (21..=23).contains(&reg) || reg == 27 || reg == 28))
        || (op == 2 && (reg == 26 || reg == 31))
        || (op == 0 && matches!(reg, 7 | 9 | 10 | 11 | 19 | 24))
        || (op == 4 && (8..=19).contains(&reg))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ps1_gte.header" => Some(s(&header().chars().collect::<Vec<_>>())),
        "ps1_gte.supported" => Some(b(supported(int(a[0]) as i64))),
        _ => None,
    }
}
