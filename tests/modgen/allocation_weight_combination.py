"""Generators for allocation_weight_combination (tests/module_diff.py): do/while(0) wrappers around m2c's labels, spill-slot copies, inits before guards."""

CONSTS = ["0", "NULL", "1", "0x10", "((void *) 0)", "5U", "x"]
NAMES = ["res", "keep", "v", "w", "cnt"]


def sink_part(rng, n_sinks):
    out = ""
    for k in range(n_sinks):
        v = rng.choice(NAMES)
        c = rng.choice(CONSTS)
        cond = rng.choice(["arg0 != NULL", f"!{v}", "g(1)", "arg0"])
        block = rng.choice([f"h({v});", f"{v} = 0;", "k(1);", "{ k(2); }", "h(arg0);"])
        out += f"  {v} = {c}; if ({cond})\n  {{\n    {block}\n  }}\n" if rng.random() < .8 else f"  {v} = {c};\n  if ({cond})\n  {{\n    k(3);\n  }}\n"
        if rng.random() < .3:
            out += f"  h({v});\n"
    return out


def args(rng):
    decl_style = rng.choice(["sep", "comma", "ptr"])
    names = "".join(f"  s32 *{n};\n" for n in ["slot", "temp", "next"] + NAMES) if decl_style != "comma" else "  s32 *slot;\n  s32 *temp;\n  s32 *next;\n  s32 res, keep, v, w, cnt;\n"
    if decl_style == "sep":
        names += "  s32 q;\n"
    copy = ""
    if rng.random() < .85:
        copy = rng.choice(["  temp = &arg0[g(1)]; next = &temp[g(1)]; slot = temp;\n  h(next);\n", "  temp = &arg0[g(1)];\n  slot = temp;\n  h(slot);\n",
                           "  temp = arg0; slot = temp; slot += 4;\n", "  temp = &arg0[1]; slot = temp; temp = 0;\n"])
    inner = ""
    for _ in range(rng.randint(0, 2)):
        inner += rng.choice(["  do\n  {\n    k(res);\n  }\n  while (0);\n", "  do { h(v); } while (0);\n", "  do { l: h(v); goto l; } while (0);\n",
                             "  do { if (q) { break; } } while (0);\n", "  do { s32 z; z = 1; } while (0);\n", "  do { goto out; } while (0);\n",
                             "  do { h(1); k(2); } while (0);\n", "  do { default: h(1); } while (0);\n"])
    sink = sink_part(rng, rng.choice([0, 1, 1, 2, 3]))
    use = rng.choice(["  keep = slot;\n  h(keep);\n", "  h(slot);\n", "  slot = next; keep = slot;\n", ""])
    label = rng.choice(["  out:\n  h(res);\n", "  if (res != NULL) { goto out; }\n  out:\n  h(res);\n", ""])
    body = copy + inner + sink + use + label
    wrap = rng.choice(["  do\n  {\n%s  }\n  while (0);\n", "%s", "  do {\n%s  } while (0);\n  h(1);\n", "  do\n  {\n%s  }\n  while (0);\n  return;\n"])
    src = f"void f(s32 *arg0) {{\n{names}{wrap % body}}}\n"
    if rng.random() < .05:
        src = src.replace("temp", "slot", 1)
    return [src, rng.choice(["f"] * 19 + ["z"])]


FUNCTIONS = {"allocation_weight_combination.variants": args}
