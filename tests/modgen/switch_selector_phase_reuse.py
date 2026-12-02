"""Generators for switch_selector_phase_reuse (tests/module_diff.py): a masked selector local, and a case-local word reused for it."""
from modgen.common import mutate

SOURCE = '''void f(int input) {
    s32 status;
    s32 local;
    status = input & 0xF0;
    switch (status) {
    case 1:
        status = helper();
        use(status);
        break;
    case 2:
        local = input & 0xFF;
        use(local);
        break;
    }
}
'''

EDITS = [("        status = helper();\n", ""), ("        local = input & 0xFF;\n", ""), ("        use(status);", "        use(status); use(local);"),
         ("0xF0", "240"), ("0xF0", "0xf0"), ("0xF0", "0xF1"), ("    s32 local;\n", "    s32 local;\n    s32 other;\n"), ("    s32 local;\n", "    u32 local;\n"),
         ("    s32 local;\n", "    s32 local = 0;\n"), ("    s32 local;\n", "    s32 local;\n    s32 local;\n"), ("        break;\n    case 2:", "    case 2:"),
         ("    case 2:", "    case 3:\n        local = 1;\n        use(local);\n        break;\n    case 2:"), ("    }\n}", "    }\n    use(local);\n}"),
         ("    }\n}", "    }\n    use(status);\n}"), ("        use(local);", "        use(&local);"), ("    switch (status) {", "    asm(\"\");\n    switch (status) {"),
         ("    s32 status;", "    s32 status, extra;"), ("        use(status);\n        break;", "        use(status);\n        goto out;"),
         ("    case 2:", "    case 2: {"), ("        use(local);\n        break;", "        use(local);\n        break;\n    }"), ("void f(", "void g("),
         ("    status = input", "    local = 0;\n    status = input"), ("    case 1:", "    case 1:\n        use(local);"), ("        local = input & 0xFF;", "        if (input) {\n        local = input & 0xFF;\n        }")]
HEADERS = ["", "", "", "", "#define local hidden", "#define status 1", "typedef volatile int s32;", "#define s32 int"]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2, 3)), rng.choice(["f"] * 20 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"switch_selector_phase_reuse.variants": args}
