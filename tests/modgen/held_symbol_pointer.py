"""Generators for held_symbol_pointer (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "setup", "f"]
SYMS = ["D_80001000", "D_x", "gTab", "gSel"]


def asm(rng, syms):
    lines = []
    for sym in syms:
        reg = rng.choice(["s0", "s1", "s6", "s6", "s7", "s8", "s0", "s1", "s9", "a0"])
        reg2 = reg if rng.random() < .9 else "s2"
        lines.append(f"lui ${reg}, %hi({sym})")
        lines += [rng.choice(["nop", "lw $v0, 4($sp)", "sw $ra, 0x1c($sp)", "move $a0, $s0"]) for _ in range(rng.randint(0, 3))]
        lines.append(f"addiu ${reg2}, ${reg}, %lo({sym})" if rng.random() < .1 else f"addiu ${reg}, ${reg2}, %lo({sym})")
        if rng.random() < .08:
            lines.append("jal func_80002000")
    return "\n".join(lines)


def source(rng, name, syms):
    decls = []
    for sym in syms:
        kind = rng.choice(["array", "struct", "struct", "struct", "array", "bad"])
        if kind == "array":
            decls.append(f"extern u16 {sym}[{rng.choice(['', '4', '3][2'])}];")
        elif kind == "struct":
            decls.append(f"extern {rng.choice(['T', 'struct S', 'unsigned int', 'T', 'T', 'volatile', 'return'])} {sym};")
        else:
            decls.append(f"u32 {sym};")
    body = []
    for _ in range(rng.randint(0, 5)):
        sym = rng.choice(syms + SYMS[:1])
        body.append(rng.choice(["x = {s}.sel;", "y = &{s};", "z = {s}[2];", "w = {s} .a + &{s}.b;", "f(&{s}[1]);", "g(&{s});", "/* {s}.q */",
                                "u = &{s} . x;", "held_{s} = 0;", "v = a->{s}.z;", "x = 1;"]).format(s=sym))
    return "\n".join(decls) + "\nvoid %s(void) {\n  %s\n}\n" % (name, "\n  ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    syms = rng.sample(SYMS, rng.randint(1, 3))
    args = [source(rng, name if rng.random() < .95 else "other", syms), name]
    r = rng.random()
    if r < .85:
        args.append(asm(rng, syms + ([rng.choice(SYMS)] if rng.random() < .3 else [])))
    elif r < .92:
        args.append("")
    return args


FUNCTIONS = {"held_symbol_pointer.variants": variants}
