"""Generators for address_taken_snapshot_split: the module's own `locals.out` snapshot shape, with spoilers."""
from . import common


def variants(rng):
    var, field = rng.choice([("snap", "out"), ("snap", "flags"), ("p", "out")]), rng.choice(["out", "flags"])
    var = var[0]
    src = f"locals.{field}"
    amp = f"&{src}" if rng.random() < .85 else "&locals.other"
    decl = f"  void *{var};" if rng.random() < .93 else f"  s32 {var}_body;"
    cond = rng.choice([f"({var} != NULL) && (locals.flags & 1)", f"{var}", "locals.flags"])
    inner_cond = rng.choice([f"(mode != 1) && (measure(obj, {var}->a) > 2.0f)", "mode", f"{var}->b"])
    use_after = rng.choice(["", "", f"  use({var});\n"])
    blank = rng.choice(["", "\n", "  \n"])
    body_mid = rng.choice([f"      obj->x = {var}->x + {var}->z;\n      settle(obj);\n", "      settle(obj);\n"])
    text = (f"void run(Obj *obj)\n{{\n  struct\n  {{\n    s32 flags;\n    void *out;\n  }} locals;\n{decl}\n  s32 mode;\n"
            f"  query(obj, {amp}, &locals.out);\n  {var} = {src};\n{blank}"
            f"  if ({cond})\n  {{\n    mode = obj->mode;\n    if ({inner_cond})\n    {{\n{body_mid}    }}\n  }}\n{use_after}}}\n")
    if rng.random() < .1:
        text = text.replace("  {\n    mode", "  {\n    mode", 1).replace("{\n      obj", "\n      obj", 1)
    if rng.random() < .05:
        text += common.c_text(rng, 4)
    return [text, rng.choice(["run"] * 12 + ["gone"])]


FUNCTIONS = {"address_taken_snapshot_split.variants": variants}
