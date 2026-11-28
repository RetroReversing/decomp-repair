"""Generators for halfword_store_scheduling (tests/module_diff.py): a volatile s32 load and its s32 store, and target assembly with `lh` ... `sw`."""
from decomprepair import halfword_store_scheduling as hss

SYMS = ["D_80001000", "D_80001004", "src", "dst", "gSrc", "gDst"]
STEPS = ["", "", "a++;", "i += 4;", "p += 0x10;", "a++; b += 2;", "x = 3;", "f();"]


def source(rng, pairs):
    out = ["void f(void) {", "    s32 v;"]
    for s, d in pairs:
        v = rng.choice(["v", "tmp", "w"])
        plus = rng.choice(["", "", " + idx", " + 4"])
        out.append(f"    {v} = *(volatile s32 *)({s}{plus});")
        if rng.random() < .15:
            out.append(rng.choice([f"    use({v});", f"    {v} = 1;", "    /* *(s32 *)(dst) = v; */"]))
        out.append("    " + rng.choice(STEPS))
        dtype = rng.choice(["s32"] * 6 + ["u32", "volatile s32"])
        dplus = rng.choice(["", "", " + off"])
        out.append(f"    *({dtype} *)({d}{dplus}) = {rng.choice([v] * 8 + ['other'])};")
        if rng.random() < .3:
            out.append("    g();")
    out.append("}")
    return "\n".join(out)


def asm(rng, pairs):
    lines = []
    for s, d in pairs:
        reg = rng.choice(["$v0", "$t0", "$a1"])
        lines.append(f"/* 1234 80000000 3C01 */ lui $at, %hi({s})" if rng.random() < .5 else "nop")
        lines.append(f"lh {reg}, %lo({s})($at)")
        for _ in range(rng.choice([0, 0, 1, 2, 8])):
            lines.append(rng.choice(["addiu $a0, $a0, 4", "addu $t1, $t1, $t2", "lui $at, 0x8000", "nop", "move $a0, $a1"]))
        lines.append(f"sw {rng.choice([reg] * 6 + ['$v1'])}, %lo({d})($at)")
    return "\n".join(lines) + "\n"


def cases(rng):
    pairs = [(rng.choice(SYMS), rng.choice(SYMS)) for _ in range(rng.randint(1, 3))]
    src = source(rng, pairs)
    a_pairs = pairs if rng.random() < .8 else [(rng.choice(SYMS), rng.choice(SYMS))]
    name = "f" if rng.random() < .93 else "g"
    return [rng.choice(["mips"] * 20 + ["arm"]), src, name, asm(rng, a_pairs) if rng.random() < .95 else None,
            rng.choice(["gcc-2.7.2-kmc"] * 15 + ["other"]),
            rng.choice([["-O2"], ["-O2", "-fschedule-insns"], ["-O1", "-fno-schedule-insns", "-g"], []])]


def python(arch, source, name, asm, toolchain, flags):
    return hss.probes({"arch": arch}, {"best_source": source, "name": name, "asm": asm}, {"toolchain": toolchain, "flags": flags})


cases.python = python
FUNCTIONS = {"halfword_store_scheduling.probes": cases}
