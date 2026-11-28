"""Generator for indexed_record_stores.variants (tests/module_diff.py): menu setup stores through T[i].p."""
from . import common, jcommon

SPELL = ["T[i].p", "T[i].p", "(T + i)->p", "(*(&T[i])).p", "U[j].q", "(T+i)->p", "( * ( & T[i] ) ) . p"]


def store(rng, base):
    off = rng.choice(["0x24", "9", "6", "0xA", "0x9", "12", "0", "5"])
    ty = rng.choice(["s8", "s16", "s32", "u8", "u16", "u32"])
    value = rng.choice(["0", "0", "1", "-1", "0x10", "7"])
    if rng.random() < .25:
        return f"  *(({ty} *) {base}) = {value};"
    return f"  *(({ty} *) (((char *) {base}) + {off})) = {value};"


def case(rng):
    base = rng.choice(["T[i].p", "T[i].p"] + SPELL)
    lines = ["void f(void) {", "  unsigned dead;"]
    for _ in range(rng.randint(1, 6)):
        lines.append(store(rng, rng.choice(SPELL[:4]) if rng.random() < .8 else base))
        if rng.random() < .3:
            lines.append(rng.choice(["  dead = i * 0x64;", "  other = 3;", "  g(dead);", "  x = dead;", "  dead += 1;", "  y == 2;", "  dead = a == b;"]))
    if rng.random() < .06:
        lines.insert(3, "  *((s8 *) (((char *) T[i].p) + 010)) = 0;")
    lines.append("}")
    src = "\n".join(lines) + "\n"
    ops = rng.sample(["sb", "sh", "sw"], 3)
    asm = "\n".join(f"{rng.choice(ops)} $zero, {rng.choice(['0x0', '0x6', '0x9', '0xA', '0x24', '12', '5'])}(${rng.choice(['v0', 'v1', 'sp', 'a0'])})"
                    for _ in range(rng.randint(0, 6))) + "\n"
    asm = rng.choice([asm, asm, asm, ""])
    if rng.random() < .03:
        asm += "sb $zero, 010($v0)\n"
    if rng.random() < .05:
        src = jcommon.mutate(rng, src, [("char", ["short"]), ("T[i]", ["T [ i ]"])], .3)
    if rng.random() < .03:
        src = common.c_text(rng, 4) + src
    return [src, rng.choice(["f"] * 12 + ["g"]), asm]


FUNCTIONS = {"indexed_record_stores.variants": case}
