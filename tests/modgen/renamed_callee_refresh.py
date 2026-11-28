"""Generators for renamed_callee_refresh: a function calling a stale name against assembly that `jal`s a new one."""
import random
from .wave5_l_common import wrap, noise

NAME = "func_80001234"
OLD = ["func_80008434", "oldHelper", "stale_a", "stale_b"]
NEW = ["appendProjectionViewportCommands", "newHelper", "?renamed", "realName2", "func_80008434"]


def make(rng):
    calls = []
    asm = []
    for _ in range(rng.randint(1, 3)):
        old = rng.choice(OLD)
        new = rng.choice(NEW)
        k = rng.randint(1, 2)
        for _ in range(k):
            calls.append("    %s(arg0);" % old if rng.random() < .9 else "    x = %s (arg0, 1);" % old)
        k2 = k if rng.random() < .85 else rng.randint(1, 3)
        for _ in range(k2):
            asm.append("jal %s" % new if rng.random() < .9 else "jal   %s" % new)
        if rng.random() < .15:
            asm.append("lui $a0, %%hi(%s)" % old)
    if rng.random() < .3:
        calls.append("    if (arg0) { while (arg0) { sizeof(x); } }")
    if rng.random() < .2:
        calls.append("    keep(arg0);")
        asm.append("jal keep")
    body = calls + noise(rng, rng.randint(0, 2))
    rng.shuffle(body)
    pre = rng.choice(["", "extern void %s();\n" % rng.choice(OLD), "extern void %s();\n" % rng.choice(NEW), "static void inl(void) {\n}\n"])
    src = wrap(rng, NAME, "\n".join(body), pre=pre)
    asm_text = "\n".join(asm + ["nop", "jr $ra"]) if rng.random() < .93 else ""
    return [src, NAME if rng.random() < .95 else "other", asm_text]


FUNCTIONS = {"renamed_callee_refresh.variants": make}
