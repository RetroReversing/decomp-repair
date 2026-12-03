"""Generators for leading_parameter_repairs: the three wrapper shapes (forwarding, indirect zero call, swapped trailing arguments)."""
from . import common


def forwarding(rng):
    first = rng.choice([2, 2, 2, 1, 3, 0, 4])
    n = rng.randint(1, 4)
    kinds = [rng.choice(["s32", "u16", "u8", "s32", "s16"]) for _ in range(n)]
    names = [f"arg{first + i}" for i in range(n)]
    ret = rng.choice(["void *", "s32", "void"])
    params = ", ".join(f"{k} {a}" for k, a in zip(kinds, names))
    args = []
    for k, a in zip(kinds, names):
        c = rng.random()
        if c < .35 and k in ("u16", "u8", "s32"):
            args.append(f"{a} & {rng.choice(['0xFFFF', '0xFF'])}")
        elif c < .5:
            args.append(f"(s32) {a}")
        elif c < .55:
            args.append(f"({a} & 0xFFFF)")
        else:
            args.append(a)
    call = f"g({', '.join(args)})"
    body = f"    return {call};" if ret != "void" else f"    {call};"
    if rng.random() < .08:
        body = f"    h({first});\n" + body
    proto = rng.choice([f"{ret} g({', '.join(['s32'] * (n + first))});", f"{ret} g(void);", f"{ret} g();", ""])
    src = (proto + "\n\n" if proto else "") + f"{ret}f({params}) {{\n{body}\n}}\n".replace(f"{ret}f", f"{ret} f" if ret.endswith("*") is False else f"{ret}f")
    sp = rng.choice([0x20, 0x20, 0x28, 0x08])
    rows = [f"addiu $sp, $sp, -0x{sp:X}"]
    for _ in range(rng.randint(0, 3)):
        rows.append(rng.choice(["lhu", "lh", "lbu", "lb", "lw"]) + f" $t0, 0x{sp + rng.choice([0x10, 0x14, 0x18, 0x12, 0x32 - 0x20]):X}($sp)")
    if rng.random() < .3:
        rows.append("andi $a2, $a2, 0xFFFF")
    return src, "f", "\n".join(rows) + "\n"


def indirect(rng):
    cb = rng.choice(["callback", "cb"])
    src = f"extern s32 (*{cb})(s32);\nvoid f(void) {{\n    {cb}(0);\n}}\n"
    if rng.random() < .1:
        src = src.replace(f"{cb}(0)", f"if (ready) {cb}(0)")
    if rng.random() < .05:
        src = src.replace("(s32)", "(void)")
    rows = ["glabel f", "lui $v0, %hi(slot)", "lw $v0, %lo(slot)($v0)", "addiu $sp, $sp, -0x18", "sw $ra, 0x10($sp)", "jalr $v0",
            rng.choice(["addu $a1, $zero, $zero", "or $a1, $zero, $zero", "move $a1, $zero"]), "lw $ra, 0x10($sp)", "jr $ra",
            "addiu $sp, $sp, 0x18", "endlabel f"]
    asm = "\n".join(rows) + "\n"
    c = rng.random()
    if c < .08:
        asm = asm.replace("$a1", "$a0")
    elif c < .16:
        asm = asm.replace("jalr $v0", "jalr $v1")
    elif c < .22:
        asm = asm.replace("jalr $v0", "move $a0, $zero\njalr $v0")
    return src, "f", asm


def swapped(rng):
    src = f"extern s32 target(s32, s32);\nvoid f(s32 arg1, s32 arg2) {{\n    {rng.choice(['', 'return '])}target(arg2, arg1);\n}}\n"
    if rng.random() < .1:
        src = src.replace("target(arg2, arg1);", "target(arg2, arg1); other();")
    if rng.random() < .1:
        src = src.replace("extern s32 target(s32, s32);", "")
    asm = ("glabel f\naddiu $sp, $sp, -0x18\nsw $ra, 0x10($sp)\naddu $v0, $a1, $zero\naddu $a1, $a2, $zero\njal target\n"
           "addu $a2, $v0, $zero\nlw $ra, 0x10($sp)\njr $ra\naddiu $sp, $sp, 0x18\nendlabel f\n")
    c = rng.random()
    if c < .1:
        asm = asm.replace("$a2, $v0, $zero", "$a2, $a1, $zero")
    elif c < .2:
        asm = asm.replace("$v0, $a1, $zero", "$a0, $a1, $zero")
    return src, "f", asm


def args(rng):
    k = rng.random()
    src, name, asm = forwarding(rng) if k < .5 else indirect(rng) if k < .75 else swapped(rng)
    return [src, name if rng.random() < .97 else "zz", asm]


FUNCTIONS = {"leading_parameter_repairs.variants": args}
