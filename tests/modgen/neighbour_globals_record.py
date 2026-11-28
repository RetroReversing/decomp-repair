"""Generators for neighbour_globals_record (tests/module_diff.py): scalar externs named by address, and the assembly that
forms one global's address and reaches others through offsets from it."""


def args(rng):
    ind = "    "
    base = rng.choice([0x8021E1A0, 0x80100000, 0x80200010])
    offs = sorted(rng.sample([-0x14, -0x12, -2, 0, 4, 8, 0xC, 0x10, 1], rng.randint(2, 5)))
    types = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "float", "int", "unsigned short", "unsigned  int", "char", "signed char",
             "signed short", "foo_t", "unsigned"]
    ext = []
    names = []
    for o in offs:
        nm = f"D_{base + o:08X}"
        names.append(nm)
        t = rng.choice(types[:12] if rng.random() < .9 else types)
        ext.append(f"extern {t} {nm};")
    if rng.random() < .1:
        ext.append(ext[0])
    uses = "\n".join(f"{ind}{rng.choice(names)} = {rng.randint(0, 5)};" for _ in range(rng.randint(1, 5)))
    if rng.random() < .1:
        uses += f"\n{ind}s32 {rng.choice(names)};"
    other = "void other(void) { x = " + rng.choice(names) + "; }\n" if rng.random() < .15 else ""
    src = "\n".join(ext) + f"\n{other}void f(void) {{\n{uses}\n}}\n"
    reg = rng.choice(["$s0", "$v0", "$a1"])
    asm = []
    def add(t):
        asm.append(f"/* {len(asm) * 4:X} {0x80000000 + 4 * len(asm):X} 00000000 */  {t}")
    first = rng.choice(names)
    add(f"lui {reg}, %hi({first})")
    add(f"addiu {reg}, {reg}, %lo({first})")
    anchor = int(first[2:], 16)
    for _ in range(rng.randint(1, 5)):
        r = rng.random()
        target = rng.choice(offs) + base - anchor
        form = rng.choice([f"{target}", f"-0x{-target:X}" if target < 0 else f"0x{target:X}", f"0{target}" if target > 7 and rng.random() < .1 else f"{target}"])
        if r < .6:
            add(f"{rng.choice(['sb', 'sh', 'sw', 'lbu', 'lw', 'lwc1', 'swc1', 'lhu'])} {rng.choice(['$zero', '$t0', '$f2'])}, {form}({reg})")
        elif r < .7:
            add(f"addu {reg}, $t1, $t2")
        elif r < .8:
            add("jal func_80001000")
        elif r < .9:
            add(f"addiu $t3, $t3, %lo({rng.choice(names)})")
        else:
            add("nop")
    return [src, "f", rng.choice(["", "", f"extern s16 {rng.choice(names)};"]), "\n".join(asm) + "\n"]


FUNCTIONS = {"neighbour_globals_record.variants": args}
