"""Generators for branch_slot_scope (tests/module_diff.py): guarded inner loops starting with a constant initializer."""
from . import common


def cases(rng):
    var = rng.choice(["i", "j", "k"])
    copies = [f"  s{n} = {rng.choice(['slot', 'arg0', 'count'])};" for n in range(rng.randint(0, 3))]
    if rng.random() < .1:
        copies.append("  s0 = s0;")
    cond = rng.choice(["count != 0", "count", "arg0 > 3", "count++", f"{var} < 2", "f2(count)", "(x = 1)", "a == b"])
    init = rng.choice([f"{var} = 0;", f"{var} = 0x10;", f"{var} = - 1;", f"{var} = 5U;", f"{var} = other;", f"{var} += 1;"])
    uses = rng.choice(["s0 + s1", "slot", "s0", "s1 + s2"])
    body = rng.choice([f"    do\n    {{\n      {var} += 1;\n    }}\n    while ({var} < {uses});", f"    {var}++;\n    x = {uses};", f"    {var} = 3;\n"])
    after = rng.choice(["", f"  y = {var};", "  if (count) { z = 1; }", "  return;"])
    decls = ["  s32 slot;", "  u32 count;", f"  u32 {var};", "  s32 s0;", "  s32 s1;", "  s32 s2;"]
    if rng.random() < .1:
        decls.remove(f"  u32 {var};")
    pre = ["  slot = arg0 << 4;", "  count = *((volatile u32 *) (slot + 4));"]
    src = "extern s32 D_8000;\nvoid f(s32 arg0)\n{\n" + "\n".join(decls + pre + copies) + f"\n  if ({cond})\n  {{\n    {init}\n{body}\n  }}\n{after}\n}}\n"
    if rng.random() < .05:
        src = src.replace("  if (", "#if 1\n  if (", 1)
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    args = [src, rng.choice(["f"] * 19 + ["zz"])]
    if rng.random() < .1:
        args.append(rng.choice(["arm", "mips", "x86"]))
    return args


FUNCTIONS = {"branch_slot_scope.variants": cases}
