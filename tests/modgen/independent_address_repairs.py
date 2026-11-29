"""Generators for independent_address_repairs: a `u8 *p = (u8 *)&D_xxxxxxxx;` local used as `p + offset` in straight-line code, with
instruction rows (target / compiled / extra columns) that materialise `base + offset` more often in the target than in the compiled code,
header macros that make the repair refuse, and shapes that stop it (jumps between, address taken, second assignment, existing alias)."""
BASE = 0x80012340


def pair(rng, address, reg="$at"):
    if rng.random() < .75:
        sym = f"D_{address:08X}"
        return [f"lui {reg}, %hi({sym})", f"addiu {reg}, {reg}, %lo({sym})"]
    hi, lo = address >> 16, address & 0xFFFF
    if lo >= 0x8000:
        return [f"lui {reg}, 0x{hi + 1:X}", f"addiu {reg}, {reg}, {lo - 0x10000}"]
    return [f"lui {reg}, 0x{hi:X}", rng.choice([f"addiu {reg}, {reg}, 0x{lo:X}", f"ori {reg}, {reg}, 0x{lo:X}"])]


def rows(rng, targets):
    cols = [[], []]
    for side in (0, 1):
        for address, count in targets[side]:
            for _ in range(count):
                cols[side] += pair(rng, address, rng.choice(["$at", "$v0", "$t0"]))
                if rng.random() < .3:
                    cols[side].append("nop")
    n = max(len(cols[0]), len(cols[1]))
    out = []
    for i in range(n):
        a = cols[0][i] if i < len(cols[0]) else ""
        b = cols[1][i] if i < len(cols[1]) else ""
        row = [a, a, b] if rng.random() < .5 else [a, a, b]
        out.append(row)
    # column 0 = target-side text read as side 1 below; make columns: [x, wanted, compiled]
    return [[f"x{i}", r[1], r[2]] for i, r in enumerate(out)]


def args(rng):
    offsets = rng.sample([0x10, 0x20, 0x40, 0x100, 0x8, 0xFFFF, 0x10000, 0x7FFF, 0x4], rng.randint(1, 3))
    var = rng.choice(["p", "base", "q"])
    sym = f"D_{BASE:08X}" if rng.random() < .93 else rng.choice(["D_1234", "gData", "D_800123"])
    cast = rng.choice(["(u8 *)&", "(u8 *)(&", "(char *)&", "(unsigned char *)&", "(s32 *)&"])
    close = ")" if cast.endswith("(&") else ""
    lines = ["void f(void) {", f"    u8 *{var};"]
    if rng.random() < .1:
        lines.append(f"    s32 x;")
    if rng.random() < .1:
        lines.append("    " + rng.choice(["asm(\"nop\");", "volatile int v;"]))
    lines.append(f"    {var} = {cast}{sym}{close};")
    if rng.random() < .08:
        lines.append(f"    {var} = {cast}{sym}{close};")
    for off in offsets:
        if rng.random() < .1:
            lines.append("    " + rng.choice(["if (x) {", "goto out;", "while (x) x--;", "{"]))
        lines.append(f"    use({var} + {rng.choice([hex(off), str(off), hex(off) + 'u', hex(off).upper().replace('X', 'x')])});")
    if rng.random() < .08:
        lines.append(f"    use(&{var});")
    if rng.random() < .05:
        lines.append(f"    {var}++;")
    lines.append("}")
    src = "\n".join(lines) + "\n"
    if rng.random() < .05:
        src = f"extern char RO_{BASE + offsets[0]:08X};\n" + src
    wanted = [(BASE + o, rng.choice([2, 2, 3])) for o in offsets]
    compiled = [(a, rng.choice([0, 0, 1, 2])) for a, _ in wanted]
    if rng.random() < .15:
        wanted.append((BASE + rng.choice([0x1000, 0x30]), 2))
    header = rng.choice(["", "", "", "", "#define K 3\n", "#define SETP(x) (p = x)\n", f"#define {var} 0\n", "#define ADD(x) ((x) + 1)\n"])
    arch = rng.choice(["mips"] * 12 + ["x86", "none"])
    fn = rng.choice(["f"] * 15 + ["g"])
    a = [src, fn, arch, rows(rng, [wanted, compiled])]
    if rng.random() < .85:
        a.append(header)
    return a


FUNCTIONS = {"independent_address_repairs.variants": args}
