"""Generators for loaded_call_argument.variants: assembly where one call loads its argument through the address another call's argument loads
from (plain, symbol-relative, shifted, indexed), and C whose first call spells that address, with headers, mutated."""
from . import common

OPS = ["lw", "lw", "lw", "lh", "lbu", "lhu", "lb"]


def block(rng, callee, reg, offset, op, shift, symbol_low):
    lines = []
    if symbol_low:
        lines += [f"lui $v0, %hi(tab)", f"addiu $v0, $v0, %lo(tab)"]
        lines += ["lui $v1, %hi(index)", f"lh $v1, %lo(index)($v1)", f"sll $v1, $v1, {shift}", "addu $v0, $v0, $v1"]
    else:
        lines += ["lui $v0, %hi(index)", f"{rng.choice(['lh', 'lw'])} $v0, %lo(index)($v0)", f"sll $v0, $v0, {shift}", "addu $v0, $v0, $s0"]
    lines += [f"{op} ${reg}, {offset}($v0)", f"jal {callee}", "nop"]
    return lines


def args(rng):
    shift = rng.choice([2, 3, 4])
    sym = rng.random() < .3
    show_off, wrap_off = rng.choice([(0, 4), (4, 8), (0, 8), (0, 0), (8, 4)])
    op = rng.choice(OPS)
    n_show, n_wrap = rng.choice([(1, 1), (1, 1), (1, 2), (2, 1), (2, 2)])
    lines = ["glabel f", "addiu $sp, $sp, -24"] if rng.random() < .7 else []
    order = ["show"] * n_show + ["wrap"] * n_wrap
    if rng.random() < .5:
        rng.shuffle(order)
    for c in order:
        if rng.random() < .15:
            lines.append(rng.choice([".L1:", "j .L2", "nop", "beqz $a0, .L1"]))
        lines += block(rng, c, "a0" if rng.random() > .1 else "a1", show_off if c == "show" else wrap_off, op, shift, sym)
        if rng.random() < .1:
            lines.append("move $s1, $v0")
    asm = "\n".join(lines) + "\n"
    if rng.random() < .3:
        asm = "\n".join(f"/* {i * 4:04X} {0x80001000 + i * 4:08X} 00000000 */  {l}" if not l.endswith(":") and not l.startswith("glabel") else l for i, l in enumerate(asm.split("\n")[:-1])) + "\n"
    addr = rng.choice(["s0 + (index << 4)", "(u8 *)D_80001000 + (idx * 8)", "p->field", "base + i"])
    first = rng.choice([f"*(s32 *)({addr})", f"M2C_FIELD({addr}, s32 *, {show_off})", f"*(s16 *)({addr})"])
    calls = []
    for c in order:
        calls.append(f"    show({first});" if c == "show" else "    wrap();")
    src = "void f(void) {\n" + "\n".join(calls) + "\n}\n"
    if rng.random() < .2:
        src = src.replace("wrap();", "wrap(1);", 1)
    header = rng.choice(["", "", "void wrap(void);", "void wrap(s32);", "s32 wrap();", "void wrap(s32, s32);", "void wrap(s32, ...);", "void show(s32);", "void wrap(void);\nvoid show();"])
    src = rng.choice(["", "void wrap();\n", "void wrap(void);\n", "void wrap(s32 a);\n"]) + src
    src = common.mutate(rng, src, [("show(", "other("), ("wrap()", "wrap( )"), ("s0", "s0++"), ("f(void)", "f(s32 a)"), ("(u8 *)", "(u8*)")], (0, 0, 0, 1))
    return [src, "f" if rng.random() > .03 else "g", asm if rng.random() > .02 else None, header]


FUNCTIONS = {"loaded_call_argument.variants": args}
