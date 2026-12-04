"""Generators for counter_array_push (tests/module_diff.py): the stack push of tests/test_counter_array_push.py, in m2c's spellings."""
from . import common


def args(rng):
    cnt = rng.choice(["D_800DA840", "gCount"])
    arr = rng.choice(["D_800DA848", "gStack"])
    ty = rng.choice(["s32", "s32", "s32", "s16", "u8", "u32"])
    size = {"s32": 4, "s16": 2, "u8": 1, "u32": 4}[ty]
    amp = rng.random() < .2
    base_local = rng.random() < .5 and not amp
    ctype = rng.choice(["s32", "s32", "s32", "u8", "u32", "int"])
    header = f"extern {ctype} {cnt};\n" + (f"extern M2C_UNK {arr};\n" if amp else f"extern {rng.choice(['char', 'char', 'u8', 's32'])} {arr}[];\n")
    sym = f"{'&' if amp else ''}{arr}"
    scaled = rng.choice([f"{cnt} * {size}", f"{cnt} * {size}", f"{cnt} << {size.bit_length() - 1}"] if rng.random() < .85 else [f"{cnt} * {rng.choice([1, 2, 4, 8])}"])
    forms = [f"({scaled}) + {sym}", f"{sym} + ({scaled})", f"(s32 *)(({scaled}) + {sym})"]
    if base_local:
        forms = [f"bp - (-({scaled}))", f"bp + ({scaled})"]
    decls = [f"    {ty} *temp_v0;", f"    {rng.choice(['s32', 's32', 's32', 's32', 'u32', 's16'])} temp_v1;"]
    if base_local:
        decls.append(f"    {rng.choice(['u8', 'char', 'char', 'void', 's32'] if rng.random() < .9 else ['s32'])} *bp;")
    ordering = []
    if base_local and rng.random() < .85:
        ordering.append(f"bp = {arr};")
    if rng.random() < .3:
        ordering.append("D_800DA844 = 1;")
    if base_local and rng.random() < .3:
        ordering.append(f"bp = {arr};")
    ordering += [f"temp_v0 = {rng.choice(forms)};", f"temp_v1 = {rng.choice([cnt + ' + 1', cnt + ' + 1', cnt + ' + 1', '1 + ' + cnt, cnt + ' - 1', cnt + ' + 2'])};",
                 f"{cnt} = {rng.choice(['temp_v1'] * 9 + ['temp_v0'])};", f"{rng.choice(['*temp_v0', '*temp_v0', 'temp_v0[0]'])} = {rng.choice(['arg0', 'arg0', 'arg0', '5', 'arg1'] if rng.random() < .93 else ['temp_v1'])};"]
    tail = rng.choice([f"    if (temp_v1 >= 0xC8) {{\n        {cnt} = 0xC7;\n    }}\n", "", "    return temp_v1;\n"])
    if rng.random() < .1:
        ordering.insert(rng.randint(0, len(ordering)), "foo:")
    body = "\n".join("    " + l for l in ordering)
    src = f"void f(s32 arg0, s32 arg1) {{\n" + "\n".join(decls) + "\n\n" + body + "\n" + tail + "}\n"
    if rng.random() < .1:
        src = src.replace("temp_v1 >=", "temp_v1 + temp_v0 >=")
    if rng.random() < .85:
        src = header + src
        header = ""
    return [src, rng.choice(["f"] * 14 + ["g"]), header]


FUNCTIONS = {"counter_array_push.variants": args}
