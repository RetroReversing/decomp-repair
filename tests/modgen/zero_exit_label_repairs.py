"""Generators for zero_exit_label_repairs (tests/module_diff.py): an m2c-shaped segment test with guard-then-return exits and a final
`if (c) goto L; return v; L:` whose value is 0 or a variable forced to 0, with the pieces randomly varied or damaged."""

GUARDS = ["if (*(f32 *) q < d)\n      {\n        return 0;\n      }\n      goto inner;",
          "if (*(f32 *) q < d) { return 0; } goto inner;",
          "if (c) { if (1) { } return 0; } goto inner;",
          "if (c)\n      return 0;\n      goto inner;",
          "if (c) { return 1; } goto inner;"]


def args(rng):
    held = rng.choice(["high", "high", "hi"])
    value = rng.choice(["bit", "bit", "0", "other", "low"])
    copy = rng.choice([f"{held} = bit;", f"{held} = bit;", f"{held} = low;", f"{held} = other;"])
    guard = rng.choice(["(low | %s) != 0" % held, "((low | %s) != 0)" % held, "low != 0", "(%s) != 0" % held, "(low|%s)!=0" % held, "x == 0"])
    tail = rng.choice(["return fail;", "return 0;", "return fail;", "return other;", "return 1;"])
    bit_init = rng.choice(["bit = 0;", "bit = 0;", "bit = 1;", "bit = 0;\n  bit = 2;"])
    skip = rng.choice(["done", "done", "skip"])
    retfinal = rng.choice([f"return {value};", f"return {value};"])
    ret2 = rng.choice(["", "return bit;", "return 0;"])
    label = rng.choice(["__zero_exit:;\n", "", "", ""])
    src = f"""s32 seg(void *p, void *q)
{{
  f32 d;
  s32 bit;
  s32 low;
  s32 {held};
  s32 fail;
  {bit_init}
  d = *(f32 *) p - *(f32 *) q;
  if (d > 0.0f)
  {{
    if (!(d < 1.0f))
    {{
      {rng.choice(GUARDS)}
    }}
    return bit;
  }}
  fail = 0;
  if ((!(d < 2.0f)) && (!(d > 3.0f)))
  {{
    inner:
    low = d > 4.0f;
    {copy}
    if ({guard})
    {{
      return 0;
    }}
    if (!(low | {held}))
      goto {skip};
    {rng.choice(["return bit;", "return fail;", "return 0;"])}
    {skip}:;
    {retfinal}
  }}
  {label}{ret2}
  {tail}
}}
"""
    if rng.random() < .15:
        src = src.replace("goto " + skip, "goto " + rng.choice(["done", "other"]))
    return [src, "seg" if rng.random() < .95 else "g"]


FUNCTIONS = {"zero_exit_label_repairs.variants": args}
