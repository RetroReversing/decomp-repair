"""Generators for pointer_local_merge_repairs (tests/module_diff.py)."""
TYPES = ["Obj *", "Obj *", "u8 *", "s32 *", "struct Foo *", "volatile Obj *", "Obj  *", "register Obj *"]
NAMES = ["a", "b", "c", "p", "q", "elem", "picked"]


def args(rng):
    names = rng.sample(NAMES, rng.randint(2, 4))
    decls = []
    for n in names:
        t = rng.choice(TYPES) if rng.random() < .4 else TYPES[0]
        decls.append(f"  {t}{n};" if rng.random() < .8 else f"  {t} {n};")
        if rng.random() < .1:
            decls.append("  s32 i;")
    body = []
    for n in names:
        for _ in range(rng.randint(1, 3)):
            body.append(rng.choice([f"  {n} = tbl[i];", f"  {n} = g();", f"  if ({n} == 0) {{ i = 1; }}", f"  use({n}->x);",
                                     f"  i = {n}->y;", f"  {n} = {n}->next;", f"  h(&{n});", f"  {n} += 1;", f"  x = {n}2;"]))
        if rng.random() < .3:
            body.append("  /* gap */")
    if rng.random() < .3:
        rng.shuffle(body)
    src = "void handler(void)\n{\n" + "\n".join(decls) + "\n  \n" + "\n".join(body) + "\n}\n"
    return [src, rng.choice(["handler"] * 15 + ["nope"]), ""]


FUNCTIONS = {"pointer_local_merge_repairs.variants": args}
