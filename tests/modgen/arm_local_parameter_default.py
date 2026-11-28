"""Generators for arm_local_parameter_default (tests/module_diff.py): a local set by one arm of a test on a pointer parameter."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]


def source(rng, name):
    ty = rng.choice(["Rec *", "void *", "struct S *", "s32", "const Rec *", "u8 *"])
    other = rng.choice(["Rec *", "s32", "u8 *", "void *"])
    params = rng.choice([f"{ty} arg1", f"s32 arg0, {ty} arg1", f"{ty} arg1, {other} arg2", f"{ty} arg1, {ty} arg2"] * 3 + ["void", f"unsigned {ty} arg1", f"{ty}arg1"])
    star = "" if ty.endswith("*") else " "
    local = rng.choice(["var_a1", "p", "cur"])
    decls = [f"    {ty}{star if ty.endswith('*') else ' '}{local};", f"    {ty} {local};", f"    {other} {local};", f"    {ty} {local} = 0;"]
    decl = rng.choice(decls[:2] * 4 + decls[2:])
    cond = rng.choice(["arg1 == NULL", "arg1 != 0", "arg1", "arg1 == NULL && arg2", "!arg1"] * 3 + [f"{local} == 0", "x > 2"])
    then = rng.choice([f"{local} = sp;", f"{local} = &buf;\n        x = 1;", f"{local} += 2;"] * 3 + ["x = 2;"])
    arm = rng.choice(["", "", "", "", " else {\n        y = 3;\n    }", f" else {{\n        {local} = arg2;\n    }}", " else if (z) {\n        y = 4;\n    }", " else y = 5;"])
    brace = rng.choice([" {", "\n    {"]) if rng.random() < .95 else " "
    stmt = f"    if ({cond}){brace}\n        {then}\n    }}{arm}"
    after = rng.choice([f"    x = {local}->field;", f"    x = *{local};"] * 4 + ["    x = 1;", f"    if (a) {{ {local} = 0; }}"])
    pre = rng.choice([""] * 8 + [f"    {local} = 0;\n", "    arg1++;\n", "    p2 = &arg1;\n", "    x = arg1;\n"])
    stray = rng.choice(["", "", common.c_text(rng, 3)])
    head = f"void {name}({params})"
    return f"{head} {{\n{decl}\n{pre}{stmt}\n{after}\n{stray}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"arm_local_parameter_default.variants": args}
