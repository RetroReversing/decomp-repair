"""Generators for union_pointer_reuse: the test's phase-union shape (a loop through a pointer local, then the union's pointer member
used late) with member names, other pointer locals, overlaps and refusals varied."""
HEADERS = ["", "", "", "", "#define K 3\n", "typedef volatile int vint;\n"]


def source(rng):
    local = rng.choice(["store", "u", "phase"])
    ptr = rng.choice(["pointer", "ptr"])
    val = rng.choice(["value", "count"])
    slot = rng.choice(["slot", "p"])
    pty = rng.choice(["void", "Foo", "u8"])
    ret = f"{pty} *get(void);\n" if rng.random() < .5 else ""
    extra = ""
    if rng.random() < .3:
        extra = f"  {pty} *other;\n"
    body = [f"  {local}.{val} = 0;", "  do {", f"    {slot} = get();", f"    if ({slot} != NULL)", "    {", f"      fill({slot});", "    }",
            f"    {local}.{val} += 1;", f"  }} while ({local}.{val} < n);"]
    if rng.random() < .25:
        body.append(f"  {slot} = get();")
    body += [f"  {local}.{ptr} = get();", f"  if ({local}.{ptr} != NULL)", "  {", f"    fill({local}.{ptr});"]
    if rng.random() < .2:
        body.append(f"    fill({slot});")
    body += ["  }"]
    if rng.random() < .15 and extra:
        body.append("  other = get();\n  use(other);")
    if rng.random() < .1:
        body.append(f"  use(&{slot});")
    text = (f"{ret}void g(s32 n)\n{{\n  {pty} *{slot};\n{extra}  union\n  {{\n    {pty} *{ptr};\n    s32 {val};\n  }} {local};\n"
            + "\n".join(body) + "\n}\n")
    return text


def args(rng):
    return [source(rng), rng.choice(["g"] * 20 + ["h"]), rng.choice(HEADERS)]


FUNCTIONS = {"union_pointer_reuse.variants": args}
