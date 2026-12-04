"""Generators for counter_step_after_reader (tests/module_diff.py): loops that step counters before a call, with a listing that copies then steps."""
from . import common


def args(rng):
    names = ["y", "x", "i"]
    steps = []
    stepped = rng.sample(names, rng.randint(1, 2))
    for n in stepped:
        k = rng.choice(["0xC", "0xA", "4", "1", "0x10"])
        steps.append(rng.choice([f"{n} += {k};", f"{n} += {k};", f"{n} = {n} + {k};", f"{n}++;" if k == "1" else f"{n} += {k};"]))
    callee = rng.choice(["drawRow", "emit"])
    argl = [rng.choice(["id", "0xA7", "k"]) for _ in range(rng.randint(0, 2))]
    pos = rng.randint(0, len(argl))
    n0 = rng.choice(stepped)
    argl.insert(pos, rng.choice([n0, n0, f"(s32) {n0}"] + ([f"{n0} + 1"] if rng.random() < .2 else [])))
    if len(stepped) > 1 and rng.random() < .3:
        argl.append(stepped[1])
    call = rng.choice([f"{callee}({', '.join(argl)});", f"v = {callee}({', '.join(argl)});", f"{callee}({', '.join(argl)}) ;"])
    local_decls = "".join(f"    s32 {n};\n" for n in names if rng.random() < .92)
    pre = rng.choice(["        id = 0;\n", "        if (gMode == 1) {\n            goto block_3;\n        }\n        if (gMode == 2) {\nblock_3:\n            id = 1;\n        }\n", ""])
    body = pre + "".join(f"        {s}\n" for s in steps) + f"        {call}\n"
    src = f"void {callee}(s32, s32);\nvoid loop(void) {{\n{local_decls}    s32 id;\n    s32 k;\n    s32 v;\n    do {{\n{body}    }} while (i < 4);\n}}\n"
    asm = []
    for n in stepped:
        reg = rng.choice(["$s1", "$s2"])
        step_k = next((s for s in steps if s.startswith(n)), "")
        digits = step_k.replace(";", "").replace("+", " ").replace("=", " ").split()
        amount = "0x1" if "++" in step_k else digits[-1]
        if rng.random() < .15:
            amount = rng.choice(["0xC", "0xA", "0x4", "0x10", "-4", "12"])
        for ai, text in enumerate(argl[:4]):
            if n in text and rng.random() < .9:
                asm.append(f"/* 000 80001000 02203021 */  addu       $a{ai}, {reg}, $zero")
        asm.append(f"/* 004 80001004 26310000 */  addiu      {reg}, {reg}, {amount}")
    asm.append(f"/* 00C 8000100C 0C000000 */  jal        {rng.choice([callee] * 8 + ['other'])}")
    asm.append(rng.choice(["/* 010 */  nop"] * 6 + [f"/* 010 */  addu       $a{rng.randint(0, 3)}, $a0, $zero", "/* 010 */  addiu      $a1, $zero, 0x1"]))
    if rng.random() < .3:
        asm.insert(0, "glabel loop")
    return [src, rng.choice(["loop"] * 19 + ["nope"]), "\n".join(asm) if rng.random() < .96 else ""]


FUNCTIONS = {"counter_step_after_reader.variants": args}
