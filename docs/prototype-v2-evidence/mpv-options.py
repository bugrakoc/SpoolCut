#!/usr/bin/env python3
"""Read the options of the selected libmpv in a disposable initialized client."""
import argparse
import ctypes as C
import json
from pathlib import Path

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("library", type=Path)
p.add_argument("profile", choices=("egui", "egui-fast", "qt"))
args = p.parse_args()
mpv = C.CDLL(str(args.library.resolve()))
mpv.mpv_create.restype = C.c_void_p
mpv.mpv_client_api_version.restype = C.c_ulong
mpv.mpv_set_option_string.argtypes = (C.c_void_p, C.c_char_p, C.c_char_p)
mpv.mpv_initialize.argtypes = (C.c_void_p,)
mpv.mpv_get_property_string.argtypes = (C.c_void_p, C.c_char_p)
mpv.mpv_get_property_string.restype = C.c_void_p
mpv.mpv_free.argtypes = (C.c_void_p,)
mpv.mpv_terminate_destroy.argtypes = (C.c_void_p,)
handle = mpv.mpv_create()
assert handle
try:
    options = {}
    if args.profile != "egui":
        options["profile"] = "fast"
    if args.profile.startswith("egui"):
        options["video-timing-offset"] = "0"
    options.update(hwdec="no", vo="libmpv", config="no", terminal="no")
    for option, value in options.items():
        assert mpv.mpv_set_option_string(handle, option.encode(), value.encode()) >= 0, option
    assert mpv.mpv_initialize(handle) >= 0
    observed = {}
    for option in (
        "hwdec", "vd-lavc-threads", "scale", "dscale", "cscale", "correct-downscaling",
        "linear-downscaling", "sigmoid-upscaling", "deband", "interpolation", "dither-depth",
        "hdr-compute-peak", "target-prim", "target-trc", "fbo-format", "video-sync",
        "video-timing-offset",
    ):
        value = mpv.mpv_get_property_string(handle, b"options/" + option.encode())
        observed[option] = C.string_at(value).decode() if value else None
        if value:
            mpv.mpv_free(value)
    print(json.dumps(dict(library=args.library.name, api=mpv.mpv_client_api_version(),
                          profile=args.profile, options=observed), indent=2))
finally:
    mpv.mpv_terminate_destroy(handle)
