"""Generators for phase_storage_split_repairs: a local union of pointer and integer phases, used by member or whole."""
from . import common


def generate(rng):
    local = rng.choice(["store", "u", "phase"])
    ptr = rng.choice(["pointer", "ptr", "value"])
    members = [(rng.choice(["s32 *", "u8 *", "unsigned int ", "const s32 *", "float "]), ptr), (rng.choice(["s32 ", "u16 ", "unsigned  short "]), rng.choice(["value", "num", ptr]))]
    if rng.random() < .25:
        members.append(("s16 ", rng.choice(["third", "value"])))
    if rng.random() < .1:
        members[0] = ("struct Foo bar[", "x")
    tag = rng.choice(["", " T", "  "])
    mem_lines = "".join(f"    {k}{m};\n" for k, m in members)
    init = rng.choice(["", "", "", " = {&table[1]}", " = { 0 }", " = {  }"])
    names = [m for _, m in members]
    uses = []
    for _ in range(rng.randint(1, 6)):
        m = rng.choice(names)
        uses.append(rng.choice([f"{local}.{m} = arg0;", f"if ({local}.{m} == NULL) {{ x = 1; }}", f"use2(x, {local} . {m});", f"{local}.{m}++;",
                                f"fill({local}.{m});", f"y = {local}_{m} + {local}.{m};", f"z = sp.{local}.{m};", f"q = a->{local}.{m};"]))
    if rng.random() < .3:
        uses.append(rng.choice([f"fill(&{local});", f"copy({local});", f"{local};", f"w = {local}.missing;"]))
    if rng.random() < .2:
        uses.append(f"s32 {local}_{names[0]};")
    if rng.random() < .1:
        uses.append(rng.choice(["asm(\"nop\");", "setjmp(env);", common.c_text(rng, 4)]))
    head = rng.choice(["", "#define X 1\n"]) if rng.random() < .1 else ""
    src = f"{head}void f(s32 *arg0, u8 flag)\n{{\n  s32 x;\n  union{tag}\n  {{\n{mem_lines}  }} {local}{init};\n  " + "\n  ".join(uses) + "\n}\n"
    if rng.random() < .5:
        src = src.replace("  s32 x;\n", "  s32 x;\n  if (((s8) flag) == 0) { x = 1; }\n", 1).replace("}\n", "  if (((s8) flag) != 0) { x = 2; }\n}\n", 1) if rng.random() < .5 else src
        src = src.rstrip("\n")
        if not src.endswith("}"):
            src += "}"
        src += "\n"
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"phase_storage_split_repairs.split": generate, "phase_storage_split_repairs.variants": generate}
