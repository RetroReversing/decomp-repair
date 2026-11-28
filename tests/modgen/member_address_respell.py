"""Generators for member_address_respell (tests/module_diff.py)."""
from . import common

NAMES = ["frame", "func_80003000", "step"]


def source(rng, name):
    param_spec = rng.choice([
        "Task *task",
        "Task *task, s32 count",
        "struct Node *node, u8 *buf",
        "void",
    ])
    base = "task" if "task" in param_spec else ("node" if "node" in param_spec else "global_p")
    if rng.random() < 0.1:
        base = "global_p"
    local = rng.choice(["work", "work", "ptr", "count" if "count" in param_spec else "item"])
    cast = rng.choice(["", "(Work *) ", "(struct Node *) ", "(u8 **) "])
    rhs = rng.choice([
        f"{cast}&{base}->work",
        f"{cast}&{base}->sub.field",
        f"{cast}&{base}[0x10]",
        f"{cast}{base} + 0x58",
        f"{cast}({base} + 8)",
        f"{cast}{base} /* c */ + 4",
    ])
    uses = []
    n_stmts = rng.randint(1, 12)
    for k in range(n_stmts):
        if rng.random() < 0.35:
            uses.append(f"    flush({local}, (u32) end - (u32) {local});")
        else:
            uses.append(f"    use({local}, {k});")
    if rng.random() < 0.3:
        uses.append(f"    if (flag) {{ draw({local}); }}")
    mut = rng.choice([
        "", "", "", "",
        f"    {local}++;",
        f"    ++{local};",
        f"    {local} += 1;",
        f"    start(&{local});",
        f"    {base} = next({base});",
        f"    x = y & {local};",
        f"    use(&{local}->field);",
    ])
    if mut:
        uses.append(mut)
    if rng.random() < 0.1:
        uses.append(f"    {common.c_text(rng, 4)}")
    body = f"    Work *{local};\n\n    {local} = {rhs};\n" + "\n".join(uses)
    return f"void {name}({param_spec}) {{\n{body}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"member_address_respell.variants": args}
