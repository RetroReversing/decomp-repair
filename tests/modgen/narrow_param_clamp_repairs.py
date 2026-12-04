"""Generators for narrow_param_clamp_repairs (tests/module_diff.py): a key/velocity dispatch with casts, masks and clamps."""


def args(rng):
    name = rng.choice(["play"] * 14 + ["A::play"])
    mask = lambda: rng.choice(["0xff", "0x7f", "0x80", "0xFF", "0x1ff", "0X7F", "255", "127", "0x0f", "00", "0755", "0xf", "256"])
    ptype = rng.choice(["s32", "u32", "int", "unsigned int", "unsigned", "u8", "s16", "char"])
    helper = ""
    if rng.random() < .6:
        helper = (f"static s32 lookup({rng.choice(['s32', 'u32', 'int', 'u8'])} note, u8 bank)\n{{\n  if (bank != 255)\n  {{\n"
                  f"    return find(note & {mask()}, bank);\n  }}\n  return {rng.choice(['-1', 'note', 'note & 3'])};\n}}\n\n")
        if rng.random() < .2:
            helper = helper.replace("static ", "")
    use_note = [f"note & {mask()}", "note", "note & 0xff", "note & 0x80", f"note & {mask()} & 1", "note + 1", "&note", "(note)"]
    casts = rng.choice(["((unsigned short) packed) >> 16", "((u16) packed) >> 16", "(u16) packed >> 16", "packed >> 16", "packed>>16"])
    idtype = rng.choice(["u32", "s32", "int", "unsigned", "unsigned int"])
    params = [f"{rng.choice(['u32', 's32', 'unsigned', 'int', 'u8'])} packed", f"{ptype} note", "s32 volume", "u8 bank", "s32 trim"]
    if rng.random() < .1:
        params[0] = params[0].replace("packed", "pk")
    body = [f"  {idtype} id = {casts};", "  s32 level;", "  s32 mix;", "  level = trim + 1;", "  switch (id & 0xc000)", "  {", "    case 0:"]
    body.append(f"      return {rng.choice(['lookup(note, bank)', 'lookup(note & 0xff, bank)', 'lookup(note + 1, bank)', 'other(note)', 'lookup(note , bank )'])};")
    body.append("    case 0x4000:")
    body.append(f"      mix = table[{rng.choice(use_note)}] - 0x40;")
    if rng.random() < .3:
        body.append(rng.choice(["      note = 3;", "      note += 1;", "      note++;", "      --note;", "      id = 4;", "      id |= 1;"]))
    body.append("      mix += volume & 0xff;")
    k, c = rng.choice([("0x80", "0x7f"), ("128", "127"), ("0x100", "0xff")])
    braces = rng.random() < .6
    if rng.random() < .85:
        if braces:
            body.append(f"      if (mix < 0)\n      {{\n        volume = 0;\n      }}\n      else\n        if (mix < {k})\n      {{\n        volume = mix;\n      }}\n      else\n      {{\n        volume = {c};\n      }}")
        else:
            body.append(f"      if (mix < 0) volume = 0; else if (mix < {k}) volume = mix; else volume = {c};")
        if rng.random() < .15:
            body.append(f"      if (mix < 0) volume = 0; else if (mix < {k}) volume = mix; else volume = {c};")
    body.append(f"      return emit(id, {rng.choice(use_note)}, {rng.choice(use_note)}, volume, level);")
    body += ["  }", "  return -1;"]
    src = helper + f"s32 {name}(" + ", ".join(params) + ")\n{\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("mix", "mixInRange", 1)
    return [src, name if rng.random() < .96 else "g"]


FUNCTIONS = {"narrow_param_clamp_repairs.variants": args}
