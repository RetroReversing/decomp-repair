"""Generators for scope_unwrap_rewrap (tests/module_diff.py)."""


def chain(rng, n):
    loads = " + ".join(f"*((f32 *) (p + {4 * i})) * *((f32 *) (q + {4 * i}))" for i in range(n))
    return f"    d = {loads};"


def args(rng):
    ind = "  "
    inner = ["    while (i < 4) {"]
    for _ in range(rng.randint(1, 3)):
        r = rng.random()
        if r < .45:
            inner.append("  " + chain(rng, rng.choice([1, 2, 3, 3, 4])))
            if rng.random() < .7:
                inner += ["      if (d < 1.0f) {", "        i = 9;", "      }"] if rng.random() < .8 else ["      if (d < 1.0f)", "        i = 9;"]
        else:
            inner.append(rng.choice(["      i += 1;", "      g(i);", "      /* c */ j = 0;", "      break;", "      case 1:"] if rng.random() < .25 else ["      i += 1;", "      g(i);"]))
    inner.append("    }")
    wrap = [ind + "do {"] + inner + [ind + "} while (0);"]
    if rng.random() < .15:
        wrap[1] = "    for (;;) {"
    if rng.random() < .15:
        wrap = wrap[:1] + ["    i = 0;"] + wrap[1:]
    lines = ["  s32 i;", "  f32 d;"] + wrap
    if rng.random() < .3:
        lines += ["  do {", "    while (j) {", chain(rng, 6), "    }", "  } while (0);"]
    src = "void handler(u8 *p, u8 *q)\n{\n" + "\n".join(lines) + "\n}\n"
    return [src, rng.choice(["handler"] * 15 + ["nope"])]


FUNCTIONS = {"scope_unwrap_rewrap.variants": args}
