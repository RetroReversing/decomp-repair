"""Generators for local_pointer_web_split: a pointer local assigned twice in one block."""
from . import common


def variants(rng):
    var = rng.choice(["tbl", "tbl", "t"])
    ty = rng.choice(["void **", "void **", "int *", "int", "s32 *", "char *"])
    star = ""
    decl = f"  {ty.rstrip('*').strip() if False else ty}{var};"
    decl = rng.choice([f"  void **{var};\n  s32 n;"] * 4 + [decl, f"  void **{var}, **other;", f"  s32 n;\n  void **{var};"])
    stmts = []
    for i in range(rng.randint(2, 4)):
        stmts.append(rng.choice([f"{var} = &sTable[id];", f"{var} = &sTable[id + {i}];", f"{var} == 3;", f"{var} = {var} + 1;"] if rng.random() < .3 else [f"{var} = &sTable[id];"]))
        for _ in range(rng.randint(0, 2)):
            stmts.append(rng.choice([f"put(*{var}, 1);", f"clear(*{var});", f"{var}->x = 1;", "spawn(obj);", f"put(*{var}, 1);", f"clear(*{var});", "spawn(obj);", f"foo(&{var});", f"x.{var} = 1;"]))
    inner = "\n".join("    " + x for x in stmts)
    wrap = rng.choice(["if (obj != NULL) {"] * 5 + [ "while (n < 3) {", "do {", "for (;;) {", "{", "if (c)\n  {"])
    closer = "  } while (n);" if wrap == "do {" else "  }"
    tail = rng.choice(["", "", "", "", "", f"  last(*{var});", "  goto out;\nout:\n  n = 1;", "  lbl:\n  n = 2;", "  switch (n) {\n  case 1:\n    n = 2;\n  }"])
    src = f"void f(s16 id, void *obj) {{\n{decl}\n  n = 0;\n  {wrap}\n{inner}\n{closer}\n{tail}\n}}\n"
    if rng.random() < .1:
        src = src.replace("  n = 0;", "  s32 m;\n  n = 0;")
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"local_pointer_web_split.variants": variants}
