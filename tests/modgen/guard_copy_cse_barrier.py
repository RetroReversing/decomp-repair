"""Generators for guard_copy_cse_barrier (tests/module_diff.py): a guarded loaded pointer used in the block."""
from . import common
from .wave3_m_common import func


def variants(rng):
    v = rng.choice(["temp", "p", "ent"])
    ty = rng.choice(["s32 *", "Foo *", "int", "u8 *", "struct S *", "volatile int", "register int", "Foo*"])
    star = "*" in ty
    decl = f"{ty}{'' if ty.endswith('*') else ' '}{v};"
    lines = [decl]
    if rng.random() < .8:
        lines.append(f"{v} = table[i];")
    guard = rng.choice([f"if ({v} != NULL) {{", f"if ({v} != 0) {{", f"if ({v}) {{", f"if ( {v}  ) {{"])
    inner = [rng.choice([f"use({v});", f"call({v});", f"x = {v}->f;", f"y = {v} + 1;", f"{v} = 2;"]) for _ in range(rng.randint(0, 4))]
    if rng.random() < .1:
        inner.append(rng.choice([f"q = &{v};", "return;", "goto out;", "lbl:", "if (z) { w = 1; }"]))
    lines.append(guard)
    lines += ["    " + i for i in inner]
    lines.append("}")
    if rng.random() < .2:
        lines.append(rng.choice([f"use({v});", f"{v} = 0;"]))
    if rng.random() < .1:
        lines.insert(2, f"foo({v});")
    if rng.random() < .1:
        lines.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "    " + "\n    ".join(lines)), name]


FUNCTIONS = {"guard_copy_cse_barrier.variants": variants}
