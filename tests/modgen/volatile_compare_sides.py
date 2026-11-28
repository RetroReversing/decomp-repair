"""Generators for volatile_compare_sides (tests/module_diff.py): loop conditions comparing a plain value with a volatile read."""
from . import common


def source(rng, name):
    op = rng.choice(["<", ">", "<=", ">=", "<", "<<", "==", "->"])
    vol = lambda: rng.choice(["rd((volatile s32 *) (&gBound))", "*(volatile s32 *) &gBound", "gBound", "*(s32 *)&x", "volatile_read(p)", "(*(volatile s32 *) &gBound)"])
    plain = lambda: rng.choice(["((s16) i)", "i", "a + 1", "f(i)", "i++", "x = 1", "a && b", "(u8) c", "p->n", "i >> 2", "-1", ""])
    cond = rng.choice([f"{plain()} {op} {vol()}", f"{vol()} {op} {plain()}", f"{plain()} {op} {vol()} && {plain()} {op} {plain()}",
                       f"a || {plain()} {op} {vol()}", f"x = {plain()} {op} {vol()}", f"{plain()} {op} {vol()} ? 1 : 0", f"{plain()} {op} {vol()} {op} 3"])
    shape = rng.choice([f"  while ({cond});\n", f"  do {{ i++; }} while ({cond});\n", f"  if ({cond}) {{ i = 0; }}\n", f"  x = ({cond});\n",
                        f"  if ({cond}) {{ i = 0; }}\n  while ({cond}) i++;\n"])
    return f"extern s32 gBound;\nvoid {name}(void)\n{{\n  s16 i = 0;\n{shape}}}\n"


def args(rng):
    name = rng.choice(["f", "func_80001000"])
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"volatile_compare_sides.variants": args}
