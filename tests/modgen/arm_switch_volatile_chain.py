"""Generators for arm_switch_volatile_chain: a range-test tree whose arms store the same flag, then reads it."""
import random
from . import range_assignment_switch_repairs as r
from . import identical_arm_collapse_repairs as c

FLAGS = ["gAction", "gFlag"]


def variants(rng):
    src, name = r.args(rng)
    if rng.random() < .8:
        g = rng.choice(FLAGS)
        ty = rng.choice(["u16", "s32", "u8"])
        pre = f"extern {ty} {g};\n"
        src = pre + src.replace("gAction", g).replace("  g(gAction);", f"  {g} = 1;\n  g({g});")
        if rng.random() < .5:
            src = src.replace("{\n  state", "{\n  if (q) { %s = 2; } else { %s = 2; }\n  state" % (g, g), 1)
    if rng.random() < .3:
        src, name = c.variants(rng)
    return [src, name]


FUNCTIONS = {"arm_switch_volatile_chain.variants": variants}
