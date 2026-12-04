"""Generators for loop_guard_counter_compare (tests/module_diff.py)."""
GUARDS = ["if (count != 0)", "if (count > 0)", "if (count != 0)", "if (count > 0)", "if (n != 0)", "if (n > 0)", "if (other != 0)", "if (  count  >  0 )"]
LOOPS = ["while (i < count);", "while (i < n);", "while (j < count);", "if (i < (u8) count) goto L;", "while (i < count) {"]
KINDS = ["u32", "s32", "unsigned int", "int", "unsigned short", "u8", "long", "signed char"]


def args(rng):
    decls = [f"  {rng.choice(KINDS)} {v};" for v in ["count", "i", "j", "n"] if rng.random() < .85]
    pre = [rng.choice(["  count = 5;", "  j = 0;", "  n = g();", "  j = 7;", "  i += 1;", "  p = &i;", "  i++;"] if rng.random() < .15
                      else ["  count = 5;", "  j = 0;", "  n = g();", "  j = 7;"]) for _ in range(rng.randint(0, 4))]
    if rng.random() < .85:
        pre.insert(rng.randint(0, len(pre)), "  i = 0;")
    body = ["  g(i);", "  i += 1;", "  j = 0;"]
    guard = rng.choice(GUARDS)
    if rng.random() < .85:
        mid = [guard, rng.choice(["  {", "{"]), "    do", "    {", "      " + rng.choice(body).strip(), "      i += 1;", "    }",
               "    " + rng.choice(LOOPS)]
        if rng.random() < .7:
            mid.append("  }")
        else:
            mid.append("}")
    else:
        mid = [guard]
    ext = ["extern u32 count;"] if rng.random() < .3 else []
    asm = ["  asm(\"nop\");"] if rng.random() < .05 else []
    src = "\n".join(ext + ["void f(int n)", "{"] + decls + pre + asm + mid + ["}", ""])
    if rng.random() < .03:
        src = src.rstrip("}\n") + "\n  if (count != 0)   "
    return [src, rng.choice(["f"] * 15 + ["nope"])]


FUNCTIONS = {"loop_guard_counter_compare.variants": args}
