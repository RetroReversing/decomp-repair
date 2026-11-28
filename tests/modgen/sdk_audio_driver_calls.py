"""Generators for sdk_audio_driver_calls (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_8000F000", "snd_fx"]


def _proto_pair(rng, sym, ret_std, has_n_proto, mode):
    nsym = f"n_{sym}"
    if sym.endswith("SetVol"):
        std_args = "ALSynth *s, ALVoice *v, s16 vol, s32 t"
        drv_args = "ALVoice *v, short vol, ALMicroTime t"
    elif sym.endswith("SetPitch"):
        std_args = "ALSynth *s, ALVoice *v, f32 pitch"
        drv_args = "ALVoice *v, float pitch"
    else:
        std_args = "ALSynth *s, ALVoice *v, ALPan pan"
        drv_args = "ALVoice *v, u8 pan"
    if mode == "bad_std_proto":
        std_args = "ALSynth s, ALVoice *v, s16 vol, s32 t"
    elif mode == "bad_vol_proto":
        std_args = "ALSynth *s, ALVoice *v, u8 vol"
    lines = [f"{ret_std} {sym}({std_args});"]
    if has_n_proto:
        lines.append(f"void {nsym}({drv_args});")
    elif mode == "conflict_n_proto":
        lines.append(f"s32 {nsym}(ALVoice *v, int x);")
    return "\n".join(lines) + "\n"


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20), "", ""
    if rng.random() < 0.14:
        hdr = (
            "/* é */\n"
            + _proto_pair(rng, "alSynSetVol", "void", False, "ok")
            + _proto_pair(rng, "alSynSetPan", "void", True, "ok")
            + _proto_pair(rng, "alSynSetPitch", "void", False, "ok")
            + _proto_pair(rng, "alSynSetFXMix", "void", True, "ok")
        )
        src = (
            "/* é */\n"
            f"void {name}(ALSeqPlayer *p, ALVoice *v) {{\n"
            "    alSynSetVol(p->drvr, v, 0x7fff, 0);\n"
            "    alSynSetPan(p->drvr, v, 64);\n"
            "    alSynSetPitch(p->drvr, v, 1.0f);\n"
            "    alSynSetFXMix(p->drvr, v, 32);\n"
            "}\n"
        )
        asm = (
            "    jal n_alSynSetVol\n"
            "    jalx n_alSynSetPan\n"
            "    bal n_alSynSetPitch\n"
            "    jal n_alSynSetFXMix\n"
        )
        return src, hdr, asm

    sym = rng.choice(["alSynSetVol", "alSynSetPan", "alSynSetPitch", "alSynSetFXMix"])
    nsym = f"n_{sym}"
    ret_std = rng.choice(["void", "void", "s32", "u32", "int"])
    has_n = rng.random() < 0.5
    mode = rng.choice(["ok"] * 8 + [
        "body_volatile", "body_asm", "body_pp", "decl_vol_fn", "decl_class",
        "typedef_vol_chain", "member_call", "fn_ptr", "local_shadow", "macro_tok",
        "no_target_call", "comment_target_call", "offset_target_call",
        "bad_std_proto", "bad_vol_proto", "conflict_n_proto",
        "volatile_drvr", "too_few_target",
    ])
    hdr = "/* é */\n" + _proto_pair(rng, sym, ret_std, has_n, mode)
    if mode == "decl_vol_fn":
        hdr += "typedef volatile int (*FnVol)(void);\n"
    elif mode == "decl_class":
        hdr += "class Foo {};\n"
    elif mode == "typedef_vol_chain":
        hdr += "typedef volatile ALSeqPlayer VPlayer;\ntypedef VPlayer VPlayer2;\n"
    elif mode == "macro_tok":
        hdr += f"#define {sym} other_fn\n"
    elif mode == "volatile_drvr":
        hdr += "typedef struct { volatile int drvr; } D;\n"

    pty = "VPlayer2 *" if mode == "typedef_vol_chain" else "ALSeqPlayer *"
    call_args = (
        "v, 0x7fff, 0"
        if sym.endswith("SetVol")
        else ("v, 1.0f" if sym.endswith("SetPitch") else "v, 64")
    )
    body = []
    if mode == "body_volatile":
        body.append("    volatile int x = 0;")
    if mode == "body_asm":
        body.append('    __asm__("nop");')
    if mode == "body_pp":
        body.append("#pragma foo")
    if mode == "fn_ptr":
        body.append(f"    int (*{sym})(void) = 0;")
    if mode == "local_shadow":
        body.append(f"    s32 {sym} = 0;")
    if mode == "member_call":
        body.append(f"    p->{sym}(p->drvr, {call_args});")
    else:
        body.append(f"    {sym}(p->drvr, {call_args});")
    if mode == "too_few_target":
        body.append(f"    {nsym}({call_args});")
    src = f"/* é */\nvoid {name}({pty}p, ALVoice *v) {{\n" + "\n".join(body) + "\n}\n"

    if mode == "no_target_call":
        asm = "    jal other_fn\n"
    elif mode == "comment_target_call":
        asm = f"    # jal {nsym}\n    // bal {nsym}\n    nop # jal {nsym}\n"
    elif mode == "offset_target_call":
        asm = f"    jal {nsym} + 4\n"
    elif mode == "too_few_target":
        asm = f"    jal {nsym}\n"
    else:
        asm = f"    jal {nsym}\n"
    return src, hdr, asm


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    src, hdr, asm = source(rng, fn)
    r = rng.random()
    if r < 0.08:
        return [src, name]
    if r < 0.16:
        return [src, name, None]
    if r < 0.24:
        return [src, name, hdr]
    if rng.random() < 0.08:
        hdr = None
    if rng.random() < 0.08:
        asm = None
    elif rng.random() < 0.06:
        asm = ""
    return [src, name, hdr, asm]


FUNCTIONS = {"sdk_audio_driver_calls.variants": args}
