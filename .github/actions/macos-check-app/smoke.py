#!/usr/bin/env python3
"""usage: smoke.py APP

Loads the libmpv bundled in APP, initialises an idle player with the options the
app relies on (vo=gpu-next, gpu-context=macvk), runs a Lua script in it, and loads
the bundled Vulkan loader and MoltenVK. No video is played.
"""

import ctypes
import os
import sys
import tempfile
import time

app = sys.argv[1]
res = os.path.join(app, "Contents", "Resources")
os.environ["VK_DRIVER_FILES"] = os.path.join(res, "MoltenVK_icd.json")
os.environ["MPVBUNDLE"] = "true"

mpv = ctypes.CDLL(os.path.join(res, "libmpv.2.dylib"))
mpv.mpv_client_api_version.restype = ctypes.c_ulong
mpv.mpv_create.restype = ctypes.c_void_p
mpv.mpv_initialize.argtypes = [ctypes.c_void_p]
mpv.mpv_set_option_string.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_char_p]
mpv.mpv_get_property_string.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
mpv.mpv_get_property_string.restype = ctypes.c_void_p
mpv.mpv_free.argtypes = [ctypes.c_void_p]
mpv.mpv_command.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_char_p)]
mpv.mpv_error_string.restype = ctypes.c_char_p
mpv.mpv_terminate_destroy.argtypes = [ctypes.c_void_p]


def check(rc, what):
    if rc < 0:
        sys.exit(f"::error::{what}: {mpv.mpv_error_string(rc).decode()}")


def prop(h, name):
    p = mpv.mpv_get_property_string(h, name.encode())
    if not p:
        return None
    s = ctypes.cast(p, ctypes.c_char_p).value.decode()
    mpv.mpv_free(p)
    return s


v = mpv.mpv_client_api_version()
print(f"libmpv client API {v >> 16}.{v & 0xFFFF}")
h = mpv.mpv_create()
if not h:
    sys.exit("::error::mpv_create failed")
for k, val in [("vo", "gpu-next"), ("gpu-api", "vulkan"), ("gpu-context", "macvk"), ("hwdec", "auto-safe"),
               ("idle", "yes"), ("audio", "no"), ("terminal", "yes"), ("msg-level", "all=warn")]:
    check(mpv.mpv_set_option_string(h, k.encode(), val.encode()), f"option {k}={val}")
check(mpv.mpv_initialize(h), "mpv_initialize")
print("mpv", prop(h, "mpv-version"))
print("ffmpeg", prop(h, "ffmpeg-version"))

with tempfile.NamedTemporaryFile("w", suffix=".lua", delete=False) as f:
    f.write('mp.set_property("user-data/smoke", jit and jit.version or _VERSION)\n')
args = (ctypes.c_char_p * 3)(b"load-script", f.name.encode(), None)
check(mpv.mpv_command(h, args), "load-script")
lua = None
for _ in range(100):
    lua = prop(h, "user-data/smoke")
    if lua:
        break
    time.sleep(0.1)
if not lua:
    sys.exit("::error::the Lua test script did not run")
print("lua", lua)
mpv.mpv_terminate_destroy(h)

vk = ctypes.CDLL(os.path.join(res, "libvulkan.1.dylib"))
n = ctypes.c_uint32()
rc = vk.vkEnumerateInstanceExtensionProperties(None, ctypes.byref(n), None)
if rc != 0:
    sys.exit(f"::error::vkEnumerateInstanceExtensionProperties returned {rc}")
print(f"vulkan loader: {n.value} instance extensions")
mvk = ctypes.CDLL(os.path.join(res, "libMoltenVK.dylib"))
if not hasattr(mvk, "vkGetInstanceProcAddr"):
    sys.exit("::error::libMoltenVK.dylib has no vkGetInstanceProcAddr")
print("MoltenVK loaded")
