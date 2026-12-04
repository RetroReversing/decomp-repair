"""Generators for goto_loop_sibling_shape (tests/module_diff.py): parallel `P[k] = E` statements, one commuted, in a goto row loop."""
from .common import mutate

HEAD = "typedef struct { f32 scale[3]; f32 offset[3]; } Frame;\n"
TEMPLATES = ["(packed[{k}] * frame->scale[{k}]) + frame->offset[{k}]", "packed[{k}] * frame->scale[{k}] + frame->offset[{k}]",
             "(u8)packed[{k}] + frame->offset[{k}]", "frame->scale[{k}] * (f32)packed[{k}]", "(packed[{k}] - frame->offset[{k}]) << 2"]
ODD = ["frame->offset[{k}] + (frame->scale[{k}] * packed[{k}])", "frame->offset[{k}] + (packed[{k}] * frame->scale[{k}])",
       "(frame->scale[{k}] * packed[{k}]) + frame->offset[{k}]", "frame->scale[{k}] + packed[{k}]",
       "frame->offset[{k}] + frame->scale[{k}] * packed[{k}]", "(frame->offset[{k}] + (packed[{k}] * (f32)frame->scale[{k}]))"]


def args(rng):
    t = rng.choice(TEMPLATES)
    n = rng.choice([2, 2, 3])
    body = [f"coords[{k}] = {t.format(k=k)};" for k in range(n)]
    odd = rng.choice(ODD).format(k=n) if rng.random() < .8 else t.format(k=n)
    if rng.random() < .6:
        body.append(f"z = {odd};")
        body.append("i++;")
        body.append(f"coords[{n}] = z;" if rng.random() < .9 else "coords[7] = z;")
        pre = "      f32 z;\n"
    else:
        body.append(f"coords[{n}] = {odd};")
        body.append("i++;")
        pre = ""
    if rng.random() < .15:
        body.insert(rng.randint(0, len(body)), "step(i);")
    if rng.random() < .1:
        body.insert(1, "break;")
    inner = pre + "".join(f"      {b}\n" for b in body) + "      packed += 3;\n"
    if rng.random() < .8:
        core = f"  i = 0;\n  if (n > 0)\n  {{\n    __repair_rows:\n    {{\n{inner}    }}\n\n    if (i < n)\n    {{\n      goto __repair_rows;\n    }}\n  }}\n"
    else:
        core = f"  i = 0;\n  while (i < n)\n  {{\n{inner}  }}\n"
    src = HEAD + "void f(f32 *coords, u16 *packed, Frame *frame, s32 n)\n{\n  s32 i;\n" + core + "}\n"
    src = mutate(rng, src, [("goto __repair_rows;", "goto __repair_rows; goto __repair_rows;"), ("if (i < n)", "if (i < n && n)"),
                            ("__repair_rows:", "__repair_x:"), ("{\n      goto", "{\n      i = 1;\n      goto"), ("i++;", "i = i + 1;")],
                 rounds=(0, 0, 0, 0, 1))
    return [src, rng.choice(["f"] * 30 + ["nope"])]


FUNCTIONS = {"goto_loop_sibling_shape.variants": args}
