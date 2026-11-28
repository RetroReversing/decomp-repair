"""Generators for call_result_halfword_local (tests/module_diff.py): a `((u16) f())` operand inside a call's sum (shape of tests/test_call_result_halfword_local.py)."""

HELPERS = """inline static u8 *add(s32 arg0, u8 *arg1)
{
  return arg0 + arg1;
}

inline static s32 scale(s32 arg0)
{
  return (arg0 & 0xFFFF) * 0x18;
}
"""
HELPERS2 = """inline static s32 add2(s32 arg0, s32 arg1)
{
  return arg1 + arg0;
}
"""


def args(rng):
    held = rng.choice(["((u16) next())", "((u16) next())", "((u16) next(1))", "((u16) next(g()))", "((u16) next())"])
    mul = rng.choice(["* 8", "* 8", "", "+ 1"])
    left = rng.choice(["scale(slot)", "slot", "ext()", "scale(slot) + 1", "(a + b)", "x[1]"])
    right = rng.choice([f"(({held} {mul}) + (&table))", f"({held} {mul})", f"(&table + {held})", f"{held}"])
    order = rng.random() < .6
    inner = f"{left} + {right}" if order else f"{right} + {left}"
    if rng.random() < .1:
        inner = f"{held} + {held}"
    wrap = rng.choice(["total(%s)", "total(%s)", "total(a, %s)", "total(%s, a)", "if (total(%s))", "%s"])
    stmt = wrap % inner
    if not stmt.endswith(")") or wrap == "%s":
        stmt += ";"
    elif not stmt.startswith("if"):
        stmt += ";"
    else:
        stmt += "\n    now += 1;"
    shapes = [f"  before = {stmt}", f"  {stmt}", f"  if (before <= {stmt.rstrip(';')})\n  {{\n    now += 1;\n  }}", f"  else {stmt}", f"  do {stmt}\n  while (0);"]
    body = rng.choice(shapes[:3] * 3 + shapes[3:])
    if rng.random() < .2:
        body = "  pre(1);\n" + body
    helpers = rng.choice([HELPERS, HELPERS, "", HELPERS2, HELPERS + HELPERS2])
    pre = rng.choice(["u16 next(void);\ns32 total(u8 *p);\nextern u8 table;\n\n", "", "u16 temp_call;\n"])
    src = pre + helpers + "\nvoid run(s32 slot, s32 now)\n{\n  s32 before;\n" + body + "\n}\n"
    if rng.random() < .1:
        src = src.replace("temp_call", "temp_call").replace("before", "temp_call", 1)
    return [src, rng.choice(["run"] * 20 + ["go"]), ""]


FUNCTIONS = {"call_result_halfword_local.variants": args}
