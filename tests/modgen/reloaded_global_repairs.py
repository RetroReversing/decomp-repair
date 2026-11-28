"""Generators for reloaded_global_repairs (tests/module_diff.py): a global pointer tested and stored through."""
from .wave5_l_common import wrap, maybe, noise

NAMES = ["func_80001234", "foo"]
GLOBALS = ["D_80001000", "D_80002000", "gPtr", "g"]


def make(rng):
    name = rng.choice(NAMES)
    gs = rng.sample(GLOBALS, rng.randint(1, 3))
    decls, body, asm = [], [], []
    for g in gs:
        decls.append(rng.choice(["extern s32 *%s;", "extern u8 * %s;", "extern volatile s32 *%s;", "extern s32 *%s ;", "  extern  void **%s;",
                                 "extern s32 %s;", "extern struct foo *%s;"]) % g)
        k = rng.randint(1, 3)
        body += ["    if (%s != 0) {" % g] if k >= 2 else []
        body += ["        *%s = arg0;" % g] if k >= 2 else ["    arg0 = *%s;" % g]
        body += ["    }"] if k >= 2 else []
        mentions = 2 if k >= 2 else 1
        mentions += (k - 2 if k > 2 else 0)
        if k > 2:
            body += ["    foo(%s);" % g] * (k - 2)
        loads = mentions if rng.random() < .75 else rng.randint(0, 3)
        for _ in range(loads):
            asm.append(rng.choice(["lw $v0, %%lo(%s)($at)", "lw  $t0 , %%lo( %s )($v1)", "sw $v0, %%lo(%s)($at)"]) % g)
        asm.insert(rng.randint(0, len(asm)), "lui $at, 0x8010")
    body += noise(rng)
    src = "\n".join(decls) + "\n" + wrap(rng, name, "\n".join(body))
    if rng.random() < .1:
        src = "/* extern s32 *D_80001000; */\n" + src
    return [src, name if rng.random() < .93 else "other", "\n".join(asm) if rng.random() < .96 else ""]


FUNCTIONS = {"reloaded_global_repairs.variants": make}
