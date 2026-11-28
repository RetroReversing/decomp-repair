"""Generators for search_loop_repairs: m2c's goto list search (`var_v0 = NULL; if (var_a2 != NULL) { loop_1: ... goto loop_1; } return var_v0;`)
with the inline copy form and the standalone-copy form, plus spoilers."""
MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"


def args(rng):
    res, node, loop = rng.choice([("var_v0", "var_a2", "loop_1"), ("r", "n", "again"), ("n", "n", "l")])
    ind = rng.choice(["    ", "    ", "\t"])
    standalone = rng.random() < .5
    if standalone:
        before = f"{ind}{res} = {node};\n" if rng.random() < .9 else ""
        cond = f"M2C_FIELD({node}, s32 *, 0x3C) != {rng.choice(['arg1', 'arg1', node, 'k'])}"
        nxt = f"M2C_FIELD({node}, void **, {rng.choice(['0x10', '16'])})"
        decl = f"void *{res}; void *{node}; " if rng.random() < .9 else f"void *{res};"
        sig = f"void *func_80001(s32 arg1)"
    else:
        before = f"{ind}temp_v0 = M2C_FIELD({node}, void **, 0x3C);\n"
        cond = f"(temp_v0 == NULL) || (...) || ({res} = {node}, (... != arg1))" if rng.random() < .85 else "(temp_v0 == NULL) || (x != arg1)"
        nxt = f"M2C_FIELD({node}, void **, 0x10)"
        decl = f"void *{res}; void *temp_v0;"
        sig = "void *func_80001(void *arg0, s32 arg1)"
    z = rng.choice(["NULL", "NULL", "0"])
    body = (f"{ind}{res} = {z};\n{ind}if ({node} != NULL) {{\n{ind}{loop}:\n{before}{ind}if ({cond}) {{\n{ind}    {node} = {nxt};\n"
            f"{ind}    {res} = NULL;\n{ind}    if ({node} != NULL) {{\n{ind}        goto {loop};\n{ind}    }}\n{ind}}}\n{ind}}}\n{ind}return {res};\n")
    if rng.random() < .1:
        body = body.replace("goto", "goto") + f"{ind}goto {loop};\n"
    src = f"{sig} {{\n{ind}{decl}\n" + body + "}\n"
    if rng.random() < .1:
        src = src.replace("temp_v0 = ", "/* c */ temp_v0 = ", 1)
    header = rng.choice([MACRO] * 7 + ["", "#define var_v0 1", MACRO + "\n#undef M2C_FIELD"])
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), header]


FUNCTIONS = {"search_loop_repairs.variants": args}
