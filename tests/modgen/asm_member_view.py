"""Generators for asm_member_view (tests/module_diff.py): C with D_ externs and MIPS assembly reading a record off a global."""
SYMS = ["gPair", "gTable", "gBuf"]
KINDS = ["u16", "s16", "u32", "s32", "f32", "u8", "s8", "unsigned short", "unsigned  int", "unsigned char", "int", "short", "signed char", "u64", "float"]
OPS = ["lhu", "lh", "lw", "sw", "lbu", "lb", "sb", "sh", "lwc1", "swc1"]


def asm(rng, addrs):
    lines = []
    for _ in range(rng.randint(1, 3)):
        sym = rng.choice(SYMS)
        reg = rng.choice(["s1", "s0", "a0", "v0"])
        lines.append(rng.choice(["lui $a0, %hi({s})", "/* 0 80000000 3C048001 */  lui $a1, %hi({s})"]).format(s=sym))
        lines.append(rng.choice(["addiu $%s, $a0, %%lo(%s)", "/* 4 80000004 24910000 */  addiu $%s, $a1, %%lo(%s)", "addiu $%s, $a0, %%lo(%s)"]) % (reg, sym))
        for _ in range(rng.randint(0, 4)):
            op = rng.choice(OPS)
            at = rng.choice(["2", "4", "0x6", "8", "0", "0x0", "1", "3", "0xA", "12", "0xA", "6", "2", "4"] + ["010"] * (rng.random() < .03))
            r = reg if rng.random() < .85 else "t9"
            lines.append(f"{op} $a1, {at}(${r})")
            if rng.random() < .15:
                lines.append(rng.choice([f"move ${reg}, $zero", f"addu ${reg}, $a0, $a1", f"sw ${reg}, 0($sp)", f"lw ${reg}, 8($sp)", f"jal f", f"bnez ${reg}, 4"]))
        if addrs and rng.random() < .15:
            lines.append(f"lui $a0, %hi({rng.choice(addrs)})")
    return "\n".join(lines) + rng.choice(["\n", "", "\r\n"])


def variants(rng):
    syms = []
    ext = []
    for _ in range(rng.randint(0, 3)):
        n = "D_" + "".join(rng.choice("0123456789ABCDEF") for _ in range(8))
        syms.append(n)
        ext.append(f"extern {rng.choice(KINDS)} {n};")
    for s in rng.sample(SYMS, rng.randint(0, 3)):
        ext.append(rng.choice([f"extern u8 {s}[8];", f"extern struct X {s};", f"extern s32 {s};", f"extern Pair {s};"]))
    uses = [rng.choice(["f({});", "x = {};", "{} = 1;", "y = {} + 1;"]).format(n) for n in syms for _ in range(rng.randint(0, 2))]
    src = "\n".join(ext) + "\nvoid func_80001000(void) {\n" + "\n".join("    " + u for u in uses) + "\n}\n"
    return [src, rng.choice(["func_80001000"] * 9 + ["nope"]), rng.choice([asm(rng, syms)] * 12 + [""])]


FUNCTIONS = {"asm_member_view.variants": variants}
