"""Generators for outer_cursor_entry_copy_repairs (tests/module_diff.py): nested loops where the inner reads the outer's stepped cursor."""


def args(rng):
    ctype = rng.choice(["void *", "void *", "u8 *", "s32 *", "volatile int ", "s32 ", "u8 *"])
    cur = rng.choice(["cursor", "cursor", "p", "i0"])
    step = rng.choice([f"{cur} += 8;", f"{cur}++;", f"{cur} = {cur} + 4;", f"++{cur};", f"{cur} -= 2;", f"{cur} = list;"])
    reads = rng.choice([f"h(*((s32 *) (((char *) {cur}) + 0)), *((u16 *) (((char *) {cur}) + 4)));", f"h({cur}[1], {cur}[2]);", f"h({cur});",
                        f"h(&{cur});", f"h({cur}, ({cur})++);", f"h(x_{cur});", f"{cur}b = 1; h({cur});"])
    inner_kind = rng.choice(["do", "for", "while", "goto"])
    ind = "            "
    if inner_kind == "do":
        inner = f"i = 0;\n{ind}do\n{ind}{{\n{ind}    {reads}\n{ind}    i += 1;\n{ind}}}\n{ind}while (i < inner);"
    elif inner_kind == "for":
        inner = f"for (i = 0; i < inner; i++)\n{ind}{{\n{ind}    {reads}\n{ind}}}"
    elif inner_kind == "while":
        inner = f"while (i < inner)\n{ind}{{\n{ind}    {reads}\n{ind}    i++;\n{ind}}}"
    else:
        inner = f"i = 0;\nL:\n{ind}{reads}\n{ind}i++;\n{ind}if (i < inner) {{ goto L; }}"
    guard = rng.random() < .6
    if guard:
        inner = f"if (inner > 0)\n{ind}{{\n{ind}    " + inner.replace("\n", "\n    ") + f"\n{ind}}}"
    decl_cur = f"    {ctype}{cur};\n"
    if rng.random() < .1:
        decl_cur = f"    {ctype}{cur}[4];\n"
    if rng.random() < .1:
        decl_cur = ""
    outer_kind = rng.choice(["do", "do", "for", "while"])
    body = f"{ind}g(*((u16 *) (((char *) {cur}) + 6)));\n{ind}{inner}\n{ind}{step}\n"
    if outer_kind == "do":
        loop = f"        do\n        {{\n{body}        }}\n        while (((u32) {cur}) < ((u32) list + count * 8));\n"
    elif outer_kind == "for":
        loop = f"        for (i = 0; i < count; i++)\n        {{\n{body}        }}\n"
    else:
        loop = f"        while (count--)\n        {{\n{body}        }}\n"
    pre = rng.choice([f"    {cur} = list;\n", ""])
    prefix = "__repair_entry_" + cur + ";\n" if rng.random() < .03 else ""
    src = f"{prefix}void f(void *list, s32 count, s32 inner)\n{{\n{decl_cur}    s32 i;\n{pre}    if (count != 0)\n    {{\n{loop}    }}\n}}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"]), ""]


FUNCTIONS = {"outer_cursor_entry_copy_repairs.variants": args}
