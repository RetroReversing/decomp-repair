"""Generators for exit_guard_assign_hoist: a guarded `goto`/`return` followed by an assignment, as in the module's tests."""


def function(rng):
    test = rng.choice(["byte == 0", "byte == 0", "c < 3", "!byte", "byte & 1", "len == 2", "x = 1", "f(byte)", "byte++ > 1", "a != b", "a <= b"])
    rhs = rng.choice(["byte + 8", "byte << 2", "(byte + 8) & 0xFF", "*in + 8", "next(byte)", "byte++", "-byte", "len", "a * b", "0x10", "12u", "byte == 1",
                      "&byte", "a - -b", "byte + c"])
    dest = rng.choice(["len", "len", "total", "byte", "other"])
    exit_ = rng.choice(["goto out;", "goto out;", "return 0;", "return len;", "return total;", "goto loop;", "return;"])
    guards = f"    if ({test}) {{\n        {exit_}\n    }}\n"
    if rng.random() < .25:
        guards += f"    if (c) {{\n        goto out;\n    }}\n    n2 = byte + 1;\n"
    ret = rng.choice(["    return total;\n", "    return total + len;\n", "    return 0;\n", "    return;\n"])
    src = ("int unpack(unsigned char *in)\n{\n    int len;\n    int byte;\n    int total;\n    int n2;\n    int c;\n    int a;\n    int b;\n    int x;\n    total = 0;\nloop:\n    byte = *in;\n"
           f"{guards}    {dest} = {rhs};\n    total += len;\n    in++;\n    goto loop;\nout:\n{ret}}}\n")
    r = rng.random()
    if r < .05:
        src = src.replace("int len;", "volatile int len;", 1)
    elif r < .08:
        src = src.replace("byte = *in;", "asm(\"nop\");\n    byte = *in;", 1)
    elif r < .11:
        src = src.replace("in++;", "foo(&len);\n    in++;", 1)
    elif r < .14:
        src = src.replace("    total = 0;", "    total = 0;\n#define Q 1", 1)
    elif r < .16:
        src = src.replace("\n{", "\n{\n    int q, z;", 1)
    return src


def args_(rng):
    return [function(rng), rng.choice(["unpack"] * 20 + ["nope"])]


FUNCTIONS = {"exit_guard_assign_hoist.variants": args_}
