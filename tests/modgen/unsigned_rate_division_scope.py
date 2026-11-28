"""Generators for unsigned_rate_division_scope (tests/module_diff.py): the rate-quotient reset shape plus MIPS multu/mfhi assembly."""
from . import common

IDS = ["count", "rate", "gTimer", "gFlag", "out", "result", "p", "q", "n"]
PTRS = ["p", "ptr", "pTime", "q"]


def expr(rng, ptr, count):
    e = f"((((((*{ptr}) * {count}) / 1000) >> 6) / 3) * {rng.choice(['0xC0', '192', '0xc0'])}) + {rng.choice(['0xC0', '192', '0xc0'])}"
    r = rng.random()
    if r < .1:
        e = e.replace(">> 6", ">> 5")
    elif r < .18:
        e = e[1:-1] if e.startswith("(") else e
    elif r < .25:
        e = e.replace(" ", rng.choice(["", "  ", "\n"]))
    return e


def source(rng):
    count, glob, out, ptr = rng.choice(IDS[:3]), rng.choice(IDS[2:4]), rng.choice(IDS[4:7]), rng.choice(PTRS)
    if rng.random() < .1:
        out = glob
    ind = rng.choice(["    ", "\t", ""])
    body = f"{ind}if ({count} != 0) {{ {glob} = 0; {out} = {expr(rng, ptr, count)}; }}"
    pre = [f"    u32 __repair_rate_quotient;"] if rng.random() < .15 else []
    if rng.random() < .5:
        body = f"{ind}if ({count} != 0) {{\n{ind}    {glob} = 0;\n{ind}    {out} = {expr(rng, ptr, count)};\n{ind}}}"
    lines = ["void f(u32 *p, int count) {"] + pre + [body] + ([common.c_text(rng, 3)] if rng.random() < .3 else []) + ["}"]
    if rng.random() < .1:
        lines.insert(0, "/* if (count != 0) { x = 0; y = 1; } */")
    return "\n".join(lines), glob


def asm(rng, glob):
    sym = glob if rng.random() < .88 else "other"
    head = ["lui $at, 0xaaaa" if rng.random() < .8 else "lui $at, 0x1234", "ori $at, $at, 0xAAAB" if False else "li $at, 0xaaaaaaab",
            rng.choice(["li $t0, 0x10624dd3"] * 4 + ["ori $t0, $t0, 0x10624DD3"] * 3 + ["li $t0, 0x0"])]
    if rng.random() < .1:
        head = head[1:]
    mid = ["multu $a0, $t0"] + [rng.choice(["nop", "lw $v0, 0($a1)", "addu $v1, $v0, $a2"]) for _ in range(rng.randint(0, 4 if rng.random() < .9 else 6))]
    mid.insert(len(mid) if rng.random() < .9 else rng.randint(1, len(mid)), f"sw $zero, %lo({sym})($t3)")
    tail = [f"mfhi $t{rng.randint(1, 4)}", ]
    reg = tail[0].split()[1]
    tail.append(f"srl $t5, {reg if rng.random() < .9 else '$t9'}, {rng.choice(['7', '0x7', '8'])}")
    lines = head + mid + tail
    if rng.random() < .2:
        lines.insert(1, "/* 0x10624dd3 */")
    return "\n".join(lines)


def variants(rng):
    src, glob = source(rng)
    name = rng.choice(["f"] * 19 + ["g"])
    arch = rng.choice(["mips"] * 19 + ["ppc"])
    return [src, name, arch, asm(rng, glob)] + ([rng.choice(["", "u32 x;", "__repair_rate_quotient"])] if rng.random() < .3 else [])


FUNCTIONS = {"unsigned_rate_division_scope.variants": variants}
