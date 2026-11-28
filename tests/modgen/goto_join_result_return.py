"""Generators for goto_join_result_return (tests/module_diff.py): m2c's preset result jumped into from an earlier arm."""
from . import common


def variants(rng):
    v = rng.choice(["v", "ret", "res"])
    r = rng.choice(["index", "idx", "0", "5", "arg1", "q"])
    label = rng.choice(["block_6", "L1", "done"])
    k = rng.choice(["0", "0", "1", "0x10", "0x7F", "0x80", "-1", "3U", "7"])
    kind = rng.choice(["s32", "s32", "s8", "u16", "int", "unsigned int", "f32"])
    guards = []
    for g in range(rng.randint(0, 3) if rng.random() < .1 else rng.randint(1, 3)):
        cond = rng.choice([f"kind == {g + 3}", "a < b", "(c)"])
        guards.append(f"    if ({cond}) {{\n        A{g}();\n        goto {label};\n    }}")
    inner_cond = rng.choice(["n < 100", "n < K2", "(n >= 5)", "a == b", "!x"])
    outer_cond = rng.choice(["kind == 8", "c2"])
    arm_extra = rng.choice(["", "        B();\n", "        B();\n        C();\n"])
    nested = rng.random() < .08
    set_line = f"        {v} = {k};\n"
    if nested:
        set_line = f"        if (z) {{\n            {v} = {k};\n        }}\n"
    ret_line = f"    return {v};" if rng.random() < .95 else "    return 0;"
    r_decl = ""
    if not r.isdigit() and r not in ("arg1",):
        r_decl = f"    {rng.choice([kind, kind, kind, 'u8'])} {r};\n"
    body = (f"    {kind} {v};\n{r_decl}" + "\n".join(guards) + "\n" + f"    {v} = {r};\n"
            f"    if ({outer_cond}) {{\n{set_line}{arm_extra}        if ({inner_cond}) {{\n"
            f"{label}:\n            {v} = {r};\n        }}\n    }}\n{ret_line}")
    if rng.random() < .03:
        k = "012"
        body = body.replace(f"= {v}", f"= {v}", 1)
    if rng.random() < .1:
        body = body.replace(f"goto {label}", f"goto {label}2", 1)
    if rng.random() < .08:
        body = body.replace(f"    {v} = {r};\n    if (", f"    {v} = {r};\n    else if (", 1)
    if rng.random() < .1:
        body += "\n    " + common.c_text(rng, 3)
    if rng.random() < .1:
        body = body.replace(f"n < 100", f"{r}++ < 100", 1)
    name = "func_80001234" if rng.random() < .95 else "missing"
    head = rng.choice([f"s32 {name}(s32 arg0, s32 arg1)", f"void {name}(void)"])
    return [head + " {\n" + body + "\n}\n", name]


FUNCTIONS = {"goto_join_result_return.variants": variants}
