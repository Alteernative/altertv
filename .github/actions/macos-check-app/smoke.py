#!/usr/bin/env python3
"""usage: smoke.py APP [VO]

Checks that the player bundled in APP works, with the app's own environment
(VK_DRIVER_FILES pointing to the bundled MoltenVK_icd.json, MPVBUNDLE=true):

1. The bundled Vulkan loader creates an instance with portability enumeration,
   finds MoltenVK through MoltenVK_icd.json only, and enumerates a GPU with the
   instance and device extensions mpv needs to draw into a macOS window.
2. The bundled libmpv runs a Lua script, then plays a generated clip
   (av://lavfi:testsrc2) in its own window with VO (default gpu-next, the app's
   VO). It fails unless that VO is the one in use, frames are decoded and
   shown, and two screenshots of the window, rendered by the VO, show different
   frames of the test pattern.

On a virtual GPU (GitHub's runners) MoltenVK 1.4 crashes when it uploads a texture
to a Metal heap, so there the test runs with MVK_CONFIG_USE_MTLHEAP=0. The app does
not set it, so Metal heaps themselves are only exercised on a real Mac.

The main thread runs the Cocoa run loop, as in the app; mpv runs on a worker thread.
"""

import ctypes
import json
import os
import struct
import sys
import tempfile
import threading
import time
import zlib

sys.stdout.reconfigure(line_buffering=True)
if len(sys.argv) not in (2, 3):
    sys.exit(__doc__)
APP = sys.argv[1]
VO = sys.argv[2] if len(sys.argv) == 3 else "gpu-next"
RES = os.path.join(APP, "Contents", "Resources")
CLIP_SECONDS = 6
CLIP_FPS = 30
CLIP = f"av://lavfi:testsrc2=size=640x360:rate={CLIP_FPS}:duration={CLIP_SECONDS}"
TIMEOUT = 120

for k in ("VK_ICD_FILENAMES", "VK_ADD_DRIVER_FILES", "VK_DRIVER_FILES", "VK_LAYER_PATH", "VK_ADD_LAYER_PATH",
          "VK_INSTANCE_LAYERS", "VK_LOADER_LAYERS_ENABLE"):
    os.environ.pop(k, None)
os.environ["VK_DRIVER_FILES"] = os.path.join(RES, "MoltenVK_icd.json")
os.environ["MPVBUNDLE"] = "true"


def fail(msg):
    print(f"::error::{msg}", flush=True)
    os._exit(1)


def loaded_images():
    libc = ctypes.CDLL(None)
    libc._dyld_image_count.restype = ctypes.c_uint32
    libc._dyld_get_image_name.argtypes = [ctypes.c_uint32]
    libc._dyld_get_image_name.restype = ctypes.c_char_p
    return [os.path.realpath(libc._dyld_get_image_name(i).decode()) for i in range(libc._dyld_image_count())]


def bundled(name):
    return os.path.realpath(os.path.join(RES, name))


class VkApplicationInfo(ctypes.Structure):
    _fields_ = [("sType", ctypes.c_int), ("pNext", ctypes.c_void_p), ("pApplicationName", ctypes.c_char_p),
                ("applicationVersion", ctypes.c_uint32), ("pEngineName", ctypes.c_char_p),
                ("engineVersion", ctypes.c_uint32), ("apiVersion", ctypes.c_uint32)]


class VkInstanceCreateInfo(ctypes.Structure):
    _fields_ = [("sType", ctypes.c_int), ("pNext", ctypes.c_void_p), ("flags", ctypes.c_uint32),
                ("pApplicationInfo", ctypes.POINTER(VkApplicationInfo)), ("enabledLayerCount", ctypes.c_uint32),
                ("ppEnabledLayerNames", ctypes.POINTER(ctypes.c_char_p)), ("enabledExtensionCount", ctypes.c_uint32),
                ("ppEnabledExtensionNames", ctypes.POINTER(ctypes.c_char_p))]


class VkExtensionProperties(ctypes.Structure):
    _fields_ = [("extensionName", ctypes.c_char * 256), ("specVersion", ctypes.c_uint32)]


class VkPhysicalDevicePropertiesHead(ctypes.Structure):
    _fields_ = [("apiVersion", ctypes.c_uint32), ("driverVersion", ctypes.c_uint32), ("vendorID", ctypes.c_uint32),
                ("deviceID", ctypes.c_uint32), ("deviceType", ctypes.c_int), ("deviceName", ctypes.c_char * 256)]


def vulkan():
    vk = ctypes.CDLL(os.path.join(RES, "libvulkan.1.dylib"))
    handle = ctypes.c_void_p
    u32p = ctypes.POINTER(ctypes.c_uint32)
    vk.vkEnumerateInstanceExtensionProperties.argtypes = [ctypes.c_char_p, u32p, ctypes.POINTER(VkExtensionProperties)]
    vk.vkEnumerateInstanceExtensionProperties.restype = ctypes.c_int
    vk.vkCreateInstance.argtypes = [ctypes.POINTER(VkInstanceCreateInfo), ctypes.c_void_p, ctypes.POINTER(handle)]
    vk.vkCreateInstance.restype = ctypes.c_int
    vk.vkEnumeratePhysicalDevices.argtypes = [handle, u32p, ctypes.POINTER(handle)]
    vk.vkEnumeratePhysicalDevices.restype = ctypes.c_int
    vk.vkGetPhysicalDeviceProperties.argtypes = [handle, ctypes.c_void_p]
    vk.vkGetPhysicalDeviceProperties.restype = None
    vk.vkEnumerateDeviceExtensionProperties.argtypes = [handle, ctypes.c_char_p, u32p,
                                                        ctypes.POINTER(VkExtensionProperties)]
    vk.vkEnumerateDeviceExtensionProperties.restype = ctypes.c_int
    vk.vkDestroyInstance.argtypes = [handle, ctypes.c_void_p]
    vk.vkDestroyInstance.restype = None

    def extensions(fn, *args):
        n = ctypes.c_uint32()
        rc = fn(*args, ctypes.byref(n), None)
        if rc != 0:
            fail(f"{fn.__name__} returned {rc}")
        props = (VkExtensionProperties * n.value)()
        rc = fn(*args, ctypes.byref(n), props)
        if rc != 0:
            fail(f"{fn.__name__} returned {rc}")
        return {p.extensionName.decode() for p in props[: n.value]}

    instance_ext = extensions(vk.vkEnumerateInstanceExtensionProperties, None)
    wanted = [b"VK_KHR_portability_enumeration", b"VK_KHR_surface", b"VK_EXT_metal_surface"]
    missing = [w.decode() for w in wanted if w.decode() not in instance_ext]
    if missing:
        fail(f"the Vulkan loader offers no {', '.join(missing)} (MoltenVK not found through MoltenVK_icd.json?)")
    print(f"vulkan: {len(instance_ext)} instance extensions, including {', '.join(w.decode() for w in wanted)}")

    app_info = VkApplicationInfo(sType=0, pApplicationName=b"smoke", apiVersion=(1 << 22) | (2 << 12))
    names = (ctypes.c_char_p * len(wanted))(*wanted)
    info = VkInstanceCreateInfo(sType=1, flags=0x1, pApplicationInfo=ctypes.pointer(app_info),
                                enabledExtensionCount=len(wanted), ppEnabledExtensionNames=names)
    instance = handle()
    rc = vk.vkCreateInstance(ctypes.byref(info), None, ctypes.byref(instance))
    if rc != 0:
        fail(f"vkCreateInstance returned {rc}")
    n = ctypes.c_uint32()
    rc = vk.vkEnumeratePhysicalDevices(instance, ctypes.byref(n), None)
    if rc != 0 or n.value == 0:
        fail(f"vkEnumeratePhysicalDevices returned {rc} with {n.value} devices")
    devices = (handle * n.value)()
    rc = vk.vkEnumeratePhysicalDevices(instance, ctypes.byref(n), devices)
    if rc != 0:
        fail(f"vkEnumeratePhysicalDevices returned {rc}")
    virtual = False
    for dev in devices[: n.value]:
        buf = ctypes.create_string_buffer(4096)
        vk.vkGetPhysicalDeviceProperties(dev, buf)
        props = VkPhysicalDevicePropertiesHead.from_buffer(buf)
        dev_ext = extensions(vk.vkEnumerateDeviceExtensionProperties, dev, None)
        api = props.apiVersion
        virtual = virtual or "Paravirtual" in props.deviceName.decode()
        print(f"vulkan device: {props.deviceName.decode()} (Vulkan {api >> 22}.{(api >> 12) & 0x3FF}.{api & 0xFFF},"
              f" type {props.deviceType}, {len(dev_ext)} device extensions)")
        for e in ("VK_KHR_swapchain", "VK_KHR_portability_subset"):
            if e not in dev_ext:
                fail(f"{props.deviceName.decode()} has no {e}")
    images = loaded_images()
    for name in ("libvulkan.1.dylib", "libMoltenVK.dylib"):
        if bundled(name) not in images:
            fail(f"{name} in use is not the bundled one: {[i for i in images if 'vulkan' in i.lower() or 'moltenvk' in i.lower()]}")
    print(f"vulkan: the bundled loader loaded the bundled MoltenVK through {os.environ['VK_DRIVER_FILES']}")
    vk.vkDestroyInstance(instance, None)
    return virtual


class MpvEvent(ctypes.Structure):
    _fields_ = [("event_id", ctypes.c_int), ("error", ctypes.c_int), ("reply_userdata", ctypes.c_uint64),
                ("data", ctypes.c_void_p)]


class MpvEventEndFile(ctypes.Structure):
    _fields_ = [("reason", ctypes.c_int), ("error", ctypes.c_int)]


MPV_EVENT_SHUTDOWN = 1
MPV_EVENT_END_FILE = 7
MPV_EVENT_FILE_LOADED = 8
MPV_EVENT_PLAYBACK_RESTART = 21
MPV_END_FILE_REASON_EOF = 0


def png_pixels(path):
    data = open(path, "rb").read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        fail(f"{path} is not a PNG")
    pos, idat, header = 8, b"", None
    while pos < len(data):
        length, kind = struct.unpack(">I4s", data[pos : pos + 8])
        chunk = data[pos + 8 : pos + 8 + length]
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", chunk)
        elif kind == b"IDAT":
            idat += chunk
        pos += 12 + length
    w, h, depth, color, _, _, interlace = header
    channels = {2: 3, 6: 4}.get(color)
    if depth != 8 or channels is None or interlace:
        fail(f"{path}: unsupported PNG (depth {depth}, color type {color}, interlace {interlace})")
    raw = zlib.decompress(idat)
    stride = w * channels
    rows, prev = [], bytearray(stride)
    for y in range(h):
        f = raw[y * (stride + 1)]
        line = bytearray(raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - channels] if i >= channels else 0
            b = prev[i]
            c = prev[i - channels] if i >= channels else 0
            if f == 1:
                line[i] = (line[i] + a) & 0xFF
            elif f == 2:
                line[i] = (line[i] + b) & 0xFF
            elif f == 3:
                line[i] = (line[i] + (a + b) // 2) & 0xFF
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 0xFF
        rows.append(bytes(line))
        prev = line
    return w, h, channels, rows


def screenshot_summary(path):
    w, h, ch, rows = png_pixels(path)
    colors = set()
    for row in rows[:: max(1, h // 60)]:
        for x in range(0, w, max(1, w // 80)):
            colors.add(row[x * ch : x * ch + 3])
    return w, h, len(colors), zlib.crc32(b"".join(rows))


def player(result):
    mpv = ctypes.CDLL(os.path.join(RES, "libmpv.2.dylib"))
    mpv.mpv_client_api_version.restype = ctypes.c_ulong
    mpv.mpv_create.restype = ctypes.c_void_p
    mpv.mpv_initialize.argtypes = [ctypes.c_void_p]
    mpv.mpv_set_option_string.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_char_p]
    mpv.mpv_get_property_string.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
    mpv.mpv_get_property_string.restype = ctypes.c_void_p
    mpv.mpv_free.argtypes = [ctypes.c_void_p]
    mpv.mpv_command.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_char_p)]
    mpv.mpv_wait_event.argtypes = [ctypes.c_void_p, ctypes.c_double]
    mpv.mpv_wait_event.restype = ctypes.POINTER(MpvEvent)
    mpv.mpv_event_name.argtypes = [ctypes.c_int]
    mpv.mpv_event_name.restype = ctypes.c_char_p
    mpv.mpv_error_string.argtypes = [ctypes.c_int]
    mpv.mpv_error_string.restype = ctypes.c_char_p
    mpv.mpv_terminate_destroy.argtypes = [ctypes.c_void_p]

    tmp = tempfile.mkdtemp()
    log = os.path.join(tmp, "mpv.log")
    result["log"] = log

    def check(rc, what):
        if rc < 0:
            raise RuntimeError(f"{what}: {mpv.mpv_error_string(rc).decode()}")

    def prop(name):
        p = mpv.mpv_get_property_string(h, name.encode())
        if not p:
            return None
        s = ctypes.cast(p, ctypes.c_char_p).value.decode()
        mpv.mpv_free(p)
        return s

    def command(*args):
        argv = (ctypes.c_char_p * (len(args) + 1))(*[a.encode() for a in args], None)
        check(mpv.mpv_command(h, argv), " ".join(args))

    v = mpv.mpv_client_api_version()
    print(f"libmpv client API {v >> 16}.{v & 0xFFFF}")
    h = mpv.mpv_create()
    if not h:
        raise RuntimeError("mpv_create failed")
    options = [("vo", VO), ("hwdec", "auto-safe"), ("idle", "yes"), ("force-window", "yes"), ("keep-open", "no"),
               ("geometry", "640x360"), ("audio", "no"), ("terminal", "yes"), ("msg-level", "all=warn"),
               ("log-file", log), ("osc", "no"), ("osd-level", "0"), ("load-scripts", "no"),
               ("screenshot-format", "png"), ("screenshot-png-compression", "1"),
               ("screenshot-high-bit-depth", "no")]
    for k, val in options:
        check(mpv.mpv_set_option_string(h, k.encode(), val.encode()), f"option {k}={val}")
    check(mpv.mpv_initialize(h), "mpv_initialize")
    print("mpv", prop("mpv-version"))
    print("ffmpeg", prop("ffmpeg-version"))

    with open(os.path.join(tmp, "smoke.lua"), "w") as f:
        f.write('mp.set_property("user-data/smoke", jit and jit.version or _VERSION)\n')
    command("load-script", f.name)
    deadline = time.monotonic() + 10
    while not prop("user-data/smoke"):
        if time.monotonic() > deadline:
            raise RuntimeError("the Lua test script did not run")
        time.sleep(0.1)
    print("lua", prop("user-data/smoke"))

    command("loadfile", CLIP)
    loaded = restarted = False
    end = None
    samples = {}
    shots = []
    deadline = time.monotonic() + CLIP_SECONDS * 6 + 30
    while end is None:
        if time.monotonic() > deadline:
            raise RuntimeError("playback did not end in time")
        ev = mpv.mpv_wait_event(h, 0.1).contents
        if ev.event_id == MPV_EVENT_FILE_LOADED:
            loaded = True
        elif ev.event_id == MPV_EVENT_PLAYBACK_RESTART:
            restarted = True
        elif ev.event_id == MPV_EVENT_END_FILE:
            end = ctypes.cast(ev.data, ctypes.POINTER(MpvEventEndFile)).contents
            end = (end.reason, end.error)
            break
        elif ev.event_id == MPV_EVENT_SHUTDOWN:
            raise RuntimeError("mpv shut down during playback")
        if not restarted:
            continue
        for name in ("current-vo", "current-gpu-context", "hwdec-current", "video-params/pixelformat",
                     "video-out-params/w", "video-out-params/h", "estimated-frame-number", "frame-drop-count",
                     "vo-delayed-frame-count", "vo-configured"):
            value = prop(name)
            if value is not None:
                samples.setdefault(name, []).append(value)
        pos = prop("time-pos")
        if VO in ("gpu", "gpu-next") and pos is not None:
            pos = float(pos)
            want = [1.0, CLIP_SECONDS / 2 + 1]
            if len(shots) < len(want) and pos >= want[len(shots)]:
                path = os.path.join(tmp, f"shot{len(shots)}.png")
                command("screenshot-to-file", path, "window")
                shots.append((pos, path))

    result.update(loaded=loaded, restarted=restarted, end=end, samples=samples, shots=shots)
    mpv.mpv_terminate_destroy(h)


def run_player():
    objc = ctypes.CDLL("/usr/lib/libobjc.A.dylib")
    ctypes.CDLL("/System/Library/Frameworks/AppKit.framework/AppKit")
    cf = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    objc.objc_getClass.argtypes = [ctypes.c_char_p]
    objc.objc_getClass.restype = ctypes.c_void_p
    objc.sel_registerName.argtypes = [ctypes.c_char_p]
    objc.sel_registerName.restype = ctypes.c_void_p
    send_addr = ctypes.cast(objc.objc_msgSend, ctypes.c_void_p).value
    send = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p)(send_addr)
    send_long = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_long)(send_addr)
    nsapp = send(objc.objc_getClass(b"NSApplication"), objc.sel_registerName(b"sharedApplication"))
    send_long(nsapp, objc.sel_registerName(b"setActivationPolicy:"), 0)
    send(nsapp, objc.sel_registerName(b"finishLaunching"))
    cf.CFRunLoopRunInMode.argtypes = [ctypes.c_void_p, ctypes.c_double, ctypes.c_ubyte]
    cf.CFRunLoopRunInMode.restype = ctypes.c_int32
    mode = ctypes.c_void_p.in_dll(cf, "kCFRunLoopDefaultMode")

    result = {}

    def work():
        try:
            player(result)
        except Exception as e:
            result["error"] = str(e)

    t = threading.Thread(target=work, daemon=True)
    t.start()
    deadline = time.monotonic() + TIMEOUT
    while t.is_alive():
        cf.CFRunLoopRunInMode(mode, 0.05, 0)
        if time.monotonic() > deadline:
            dump_log(result)
            fail(f"the player did not finish in {TIMEOUT} s")
    return result


def dump_log(result):
    log = result.get("log")
    if log and os.path.exists(log):
        lines = open(log, encoding="utf-8", errors="replace").read().splitlines()
        print(f"--- last lines of the mpv log ({len(lines)} lines)")
        for line in lines[-120:]:
            print(line)


def main():
    if vulkan() and "MVK_CONFIG_USE_MTLHEAP" not in os.environ:
        print("virtual GPU: playing without Metal heaps, which crash MoltenVK on it", flush=True)
        os.environ["MVK_CONFIG_USE_MTLHEAP"] = "0"
        os.execv(sys.executable, [sys.executable, *sys.orig_argv[1:]])
    r = run_player()
    if "error" in r:
        dump_log(r)
        fail(r["error"])
    s = r["samples"]

    def last(name):
        return s.get(name, [None])[-1]

    print(f"played {CLIP}")
    for name in sorted(s):
        print(f"  {name}: {last(name)}")
    errors = []
    if not (r["loaded"] and r["restarted"]):
        errors.append("the clip never started playing")
    if r["end"] != (MPV_END_FILE_REASON_EOF, 0):
        errors.append(f"playback ended with reason {r['end']}, not at the end of the clip")
    if last("current-vo") != VO:
        errors.append(f"the VO in use is {last('current-vo')}, expected {VO}")
    if VO in ("gpu", "gpu-next") and last("current-gpu-context") != "macvk":
        errors.append(f"the GPU context in use is {last('current-gpu-context')}, expected macvk")
    frames = max((int(x) for x in s.get("estimated-frame-number", [])), default=0)
    expected = (CLIP_SECONDS - 1) * CLIP_FPS
    if frames < expected:
        errors.append(f"only {frames} frames were shown, expected at least {expected}")
    drops = int(last("frame-drop-count") or 0)
    if drops > frames // 2:
        errors.append(f"{drops} of {frames} frames were dropped")
    print(f"frames shown: {frames} (dropped {drops})")
    if VO in ("gpu", "gpu-next"):
        if len(r["shots"]) != 2:
            errors.append(f"took {len(r['shots'])} window screenshots, expected 2")
        else:
            summaries = []
            for pos, path in r["shots"]:
                w, h, colors, crc = screenshot_summary(path)
                print(f"window screenshot at {pos:.2f} s: {w}x{h}, {colors} distinct colours sampled, crc {crc:08x}")
                if colors < 16:
                    errors.append(f"the screenshot at {pos:.2f} s has only {colors} colours; nothing was drawn")
                summaries.append(crc)
            if summaries[0] == summaries[1]:
                errors.append("both screenshots are identical; the picture did not move")
    if errors:
        dump_log(r)
        for e in errors:
            print(f"::error::{e}")
        os._exit(1)
    print(f"playback through {VO} OK")
    os._exit(0)


main()
