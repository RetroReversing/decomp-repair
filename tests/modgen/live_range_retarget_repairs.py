"""Generators for live_range_retarget_repairs (tests/module_diff.py): an integer local assigned twice, its first short range
rewritten through another local that is next assigned."""


def segment(rng, names):
    v = rng.choice(names)
    w = rng.choice(names)
    out = [f"  {v} = {rng.choice(['0', 'g(1)', w + ' + 4', 'x', 'x & 0xFF'])};"]
    for _ in range(rng.randint(0, 3)):
        k = rng.random()
        if k < .4:
            out.append(f"  g({v});")
        elif k < .6:
            out.append(f"  p->a = {v};")
        elif k < .7:
            out.append(f"  if ({v} != 0) {{")
            out.append(f"    h(1);")
            out.append("  }")
        elif k < .78:
            out.append(f"  {v} += 2;")
        elif k < .84:
            out.append(f"  lbl:")
        elif k < .88:
            out.append(f"  goto lbl;")
        elif k < .92:
            out.append(f"  while ({v}) {{")
            out.append(f"    h({v});")
            out.append("  }")
        elif k < .96:
            out.append(f"  h({w});")
        else:
            out.append(f"  }}")
    return out


def variants(rng):
    names = rng.sample(["low", "end", "v", "flag", "t", "n"], rng.randint(2, 4))
    decl = rng.choice(["s32", "u32", "int", "unsigned int", "s32", "s32"])
    lines = [f"  {decl} {n};" for n in names]
    if rng.random() < .1:
        lines.append(f"  f32 {rng.choice(names)}_f;")
    for _ in range(rng.randint(3, 6)):
        lines += segment(rng, names)
    if rng.random() < .3:
        lines.append(f"  return {rng.choice(names)};")
    src = "s32 fn(s32 x, T *p)\n{\n" + "\n".join(lines) + "\n}\n"
    return [src, "fn" if rng.random() < .97 else "gn"]


FUNCTIONS = {"live_range_retarget_repairs.variants": variants}
