"""Generators for measured_command_word_schedule (tests/module_diff.py): assembly rows (target/candidate) and C that packs a command word."""
from .wave5_l_common import noise

NAME = "func_80001234"


def rows(rng):
    byte, half, const = rng.choice([("0x4", "0x6", "0x1000"), ("5", "8", "0xE700"), ("0x0", "2", "7")])
    end = rng.choice(["0x8", "16", "0x10"])
    pack_t = "sll $a1, $a1, 0x10\nsll $a2, $a2, 1\nandi $a2, $a2, 0xffff\nor $a1, $a1, $a2"
    pack_c = "sll $a2, $a2, 1\nandi $a2, $a2, 0xffff\nsll $a1, $a1, 0x10\nor $a1, $a1, $a2"
    byte2, half2, const2 = byte, half, const
    if rng.random() < .08:
        half2 = "0x7"
    if rng.random() < .05:
        byte, byte2 = "04", "4"
    or_t = "lbu $v0, %s($s1)\nlhu $v1, %s($s1)\nlui $a0, %s\nsll $v0, $v0, 0x10\nor $v1, $v1, $a0\nor $v0, $v0, $v1" % (byte, half, const)
    or_c = "lbu $v0, %s($s1)\nlhu $a0, %s($s1)\nlui $v1, %s\nsll $v0, $v0, 0x10\nor $v0, $v0, $v1\nor $v0, $v0, $a0" % (byte2, half2, const2)
    end_t = "addiu $s0, $s0, %s\nmove $v0, $s0" % end
    end_c = "addiu $v0, $s0, %s" % (end if rng.random() < .93 else "0x20")
    if rng.random() < .1:
        pack_t = pack_t.replace("0x10", "0x11", 1)
    if rng.random() < .1:
        end_t = "nop"
    t = [pack_t, or_t, end_t]
    c = [pack_c, or_c, end_c]
    out = []
    for i in range(3):
        for line in t[i].split("\n"):
            out.append(["", line.replace("  ", " "), ""])
        for line in c[i].split("\n"):
            out.append(["", "", line])
    if rng.random() < .3:
        out.append(["", "  nop   ", "nop"])
    return out, byte, half, const, end


def make(rng):
    rws, byte, half, const, end = rows(rng)
    constv = int(const, 0) << 16 if rng.random() < .92 else int(const, 0)
    temp, arg, out, owner = "temp", "arg2", "arg0", "arg1"
    body = ["    s32 %s;" % temp if rng.random() < .95 else "    u32 %s;" % temp]
    body.append("    %s = (%s * 2) & 0xFFFF;" % (temp, arg))
    body += noise(rng, rng.randint(0, 1))
    if rng.random() < .95:
        body.append("    x = (arg1 << 0x10) | %s;" % temp)
        body.append("    func_80002000(arg3, arg1, %s);" % temp)
    body += noise(rng, rng.randint(0, 1))
    body.append("    M2C_FIELD(%s, s32 *, 0) = (s32) ((M2C_FIELD(%s, u8 *, %s) << 0x10) | (M2C_FIELD(%s, u16 *, %s) | 0x%X));" % (out, owner, byte, owner, half, constv))
    body.append("    %s" % rng.choice(["return %s + %s;" % (out, end), "return %s + %s;" % (out, end), "return %s + 4;" % out]))
    if rng.random() < .1:
        body.insert(2, "    %s++;" % arg)
    src = "void *%s(void *%s, s32 %s, s32 %s) {\n%s\n}\n" % (NAME, out, "arg1", arg, "\n".join(body))
    if rng.random() < .85:
        src = src.replace("s32 arg1", "void *arg1" if False else "s32 arg1")
    hdr = rng.choice(["", "", "#define temp 1\n", "extern s32 __repair_command_end;"])
    return [src, NAME if rng.random() < .95 else "other", hdr, rws]


FUNCTIONS = {"measured_command_word_schedule.variants": make}
