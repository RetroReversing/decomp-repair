"""Generators for zero_result_dead_guard: rewrite early/wrapped NULL guards with u32 __repair_result."""
from . import common


def args(rng):
    name = rng.choice(["mesh_walk", "func_80050000", "missing"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]
    if rng.random() < 0.02:
        return [None, name]

    ret_t = rng.choice(["s32", "u8", "s16", "unsigned int", "unsigned short", "unsigned char", "short", "char", "void"])
    ptr_t = rng.choice(["Model *", "u8 **", "s32"])
    has_other = rng.random() < 0.6
    params = "Obj *obj, Model *clip" if has_other else "Obj *obj"

    load_mode = rng.choice(["idx", "idx_nl", "none", "intervene"])
    if load_mode == "idx":
        pre_load = "    model = table[obj->id];"
    elif load_mode == "idx_nl":
        pre_load = "    model = table[\n        obj->id\n    ];\n"
    elif load_mode == "intervene":
        pre_load = "    model = table[obj->id];\n    other = 1;"
    else:
        pre_load = "    model = obj->model;"

    scratch_mode = rng.choice(["none", "one", "many", "blocked", "with_count"])
    scratch_lines = []
    if scratch_mode == "one":
        scratch_lines = ["    i = 0;"]
    elif scratch_mode == "many":
        scratch_lines = ["    i = 0;", "    j = 0;", "    k = 0;", "    m = 0;"]
    elif scratch_mode == "blocked":
        scratch_lines = ["    i = 1;", "    if (flag) { j = 0; }", "    i = 0;"]
    elif scratch_mode == "with_count":
        scratch_lines = ["    count = 0;", "    i = 0;", "    j = 0;"]

    other_check = ["    if (clip != NULL) { draw(clip); }"] if (has_other and rng.random() < 0.7) else []
    extra_ret = ["    if (flag) { return 1; }"] if rng.random() < 0.1 else []
    body_lines = scratch_lines + other_check + extra_ret + ["    work(model);", "    count += 1;"]

    shape = rng.choice(["early_bang", "early_eq_null", "early_eq_0", "early_braced", "wrapped_ne", "wrapped_bare", "bad_unclosed"])
    if shape == "early_bang":
        core = f"{pre_load}\n    if (!model) return 0;\n" + "\n".join(body_lines) + "\n    return count;"
    elif shape == "early_eq_null":
        core = f"{pre_load}\n    if (model == NULL) return 0;\n" + "\n".join(body_lines) + "\n    return count;"
    elif shape == "early_eq_0":
        core = f"{pre_load}\n    if (model == 0) return 0;\n" + "\n".join(body_lines) + "\n    return count;"
    elif shape == "early_braced":
        core = f"{pre_load}\n    if (model == NULL) {{ return 0; }}\n" + "\n".join(body_lines) + "\n    return count;"
    elif shape == "wrapped_ne":
        inner = "\n".join("    " + ln for ln in body_lines + ["    return count;"])
        core = f"{pre_load}\n    if (model != NULL) {{\n{inner}\n    }}\n    return 0;"
    elif shape == "wrapped_bare":
        inner = "\n".join("    " + ln for ln in body_lines + ["    return count;"])
        core = f"{pre_load}\n    if (model) {{\n{inner}\n    }}\n    return 0;"
    else:
        core = f"{pre_load}\n    if (model == NULL) {{ return 0;\n" + "\n".join(body_lines) + "\n    return count;"

    extra_decl = "    u32 __repair_result;\n" if rng.random() < 0.05 else ""
    null_hint = "" if rng.random() < 0.05 else "/* NULL */\n"
    fn_name = "mesh_walk" if name == "missing" else name
    src = (
        null_hint
        + f"{ret_t} {fn_name}({params}) {{\n"
        + f"    {ptr_t} model;\n"
        + "    s32 count;\n    s32 i;\n    s32 j;\n    s32 k;\n    s32 m;\n"
        + extra_decl
        + core
        + "\n}\n"
    )
    return [src, name]


FUNCTIONS = {"zero_result_dead_guard.variants": args}
