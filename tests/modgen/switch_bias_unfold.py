"""Generators for switch_bias_unfold (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["update_pickup", "func_80011000", "dispatch_mode"]
PERTURB = [None] * 10 + [
    "hex_bias", "neg_case", "hex_case", "multi_set", "write_then_set", "write_no_set",
    "write_after_switch", "set_after_switch", "bias_zero", "self_bias", "diff_biases",
    "diff_values", "extra_mention", "no_decl", "unsigned_int_decl", "u32_decl", "no_nl_decl",
    "nested_switch", "non_int_case", "empty_switch", "unclosed_switch", "short_local_w",
    "octal_bias", "octal_case", "octal_guarded_out", "huge_case", "missing", "no_brace",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    if p == "no_brace":
        return f"void {name}(int type);\n"
    local = "w" if p == "short_local_w" else rng.choice(["var_v1", "idx"])
    val = "type"
    bias = "0x4" if p == "hex_bias" else ("0" if p == "bias_zero" else ("010" if p == "octal_bias" else "1"))

    decl_ty = "s32"
    if p == "unsigned_int_decl":
        decl_ty = "unsigned int"
    elif p == "u32_decl":
        decl_ty = "u32"

    if p == "no_decl":
        decl = ""
    elif p == "no_nl_decl":
        decl = f"    {decl_ty} {local}; "
    else:
        decl = f"    {decl_ty} {local};\n"

    if p == "self_bias":
        setup = f"    {local} = {local} - 1;\n"
    elif p == "multi_set":
        setup = f"    if (flag) {{\n        {local} = {val} - {bias};\n    }} else {{\n        {local} = {val} - {bias};\n    }}\n"
    elif p == "write_then_set":
        setup = f"    {local} = {val} - {bias};\n    if (flag) {{\n        {val} = roll(1);\n        {local} = {val} - {bias};\n    }}\n"
    elif p == "write_no_set":
        setup = f"    {local} = {val} - {bias};\n    if (flag) {{\n        {val} = roll(1);\n    }}\n"
    elif p == "diff_biases":
        setup = f"    if (flag) {{\n        {local} = {val} - 1;\n    }} else {{\n        {local} = {val} - 2;\n    }}\n"
    elif p == "diff_values":
        setup = f"    if (flag) {{\n        {local} = {val} - 1;\n    }} else {{\n        {local} = other - 1;\n    }}\n"
    else:
        setup = f"    {local} = {val} - {bias};\n"

    extra = ""
    if p == "extra_mention":
        extra = f"    use({local});\n"
    elif p == "set_after_switch":
        extra = f"    {local} = {val} - 1;\n"
    elif p == "write_after_switch":
        extra = f"    {val} = 0;\n"

    if p == "neg_case":
        cases = "    case -2:\n        a();\n        break;\n    case 0:\n        b();\n        break;\n"
    elif p == "hex_case":
        cases = "    case 0x10:\n        a();\n        break;\n"
    elif p == "nested_switch":
        cases = "    case 0:\n        switch (sub) {\n        case 9:\n            x();\n            break;\n        }\n        break;\n    case 5:\n        b();\n        break;\n"
    elif p == "non_int_case":
        cases = "    case ENUM_A:\n        a();\n        break;\n"
    elif p == "empty_switch":
        cases = "    default:\n        a();\n        break;\n"
    elif p == "octal_case":
        cases = "    case 010:\n        a();\n        break;\n"
    elif p == "octal_guarded_out":
        decl = ""
        cases = "    case 010:\n        a();\n        break;\n"
    elif p == "huge_case":
        cases = "    case 9999999999999999999999999999999999999999:\n        a();\n        break;\n"
    else:
        cases = "    case 0:\n        a();\n        break;\n    case 5:\n        b();\n        break;\n"

    end_brace = "" if p == "unclosed_switch" else "    }\n"
    return (
        f"void {name}(int {val}, int other, int flag, int sub) {{\n"
        f"{decl}{setup}"
        f"    switch ({local}) {{\n{cases}{end_brace}"
        f"{extra}}}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"switch_bias_unfold.variants": args}
