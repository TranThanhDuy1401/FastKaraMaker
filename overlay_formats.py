# SPDX-License-Identifier: GPL-3.0-or-later
"""Formats and ffmpeg command building for "Export Video Overlay".

This file has NO Qt code on purpose: it only decides WHICH ffmpeg arguments to use.
The windows (dialogs) live in video_export.py.
"""
import os
import re
import shutil
import subprocess
import sys

def ffmpeg_environment():
    """Environment for running the SYSTEM ffmpeg.

    A PyInstaller build points LD_LIBRARY_PATH at its own bundled libraries. The system ffmpeg
    must not see them, or it can crash on start. We only clean it when running as a built app.
    """
    env = os.environ.copy()

    if getattr(sys, "frozen", False):
        original = env.pop("LD_LIBRARY_PATH_ORIG", None)

        if original:
            env["LD_LIBRARY_PATH"] = original      # the user had their own value: put it back
        else:
            env.pop("LD_LIBRARY_PATH", None)       # the user had none: remove the bundled one

    return env


# Where the app sends people who need a different ffmpeg (a page of ready-made builds). Linux uses the system ffmpeg; the Windows zip ships its own
FFMPEG_DOWNLOAD_URL = "https://github.com/BtbN/FFmpeg-Builds/releases"

# ---------- FPS presets: (label, numerator, denominator) ----------
FPS_PRESETS = [
    ("23.976", 24000, 1001),
    ("24", 24, 1),
    ("25", 25, 1),
    ("29.97", 30000, 1001),
    ("30", 30, 1),
    ("50", 50, 1),
    ("59.94", 60000, 1001),
    ("60", 60, 1),
]
DEFAULT_FPS_INDEX = 4          # 30 fps

# ---------- Text shown in the "What to Choose" tab ----------
BEST_CHOICE = ("ProRes 4444 (alpha)",
               "Best quality, keeps alpha (transparency) and works in all the common video editors: "
               "Shotcut, Kdenlive and DaVinci Resolve. A safe pick if you move the overlay to another editor. "
               "The only downside is the big file size.")

# "Key Color" in a name = the format has no alpha, so the background is filled with the Key Color
OTHER_CHOICES = [
    {"title": "Kdenlive and Shotcut", "intro": "", "items": [
        ("WebM VP9 (alpha)", "much smaller files, but the edges are a little softer."),
        ("WebM VP8 (alpha)", "older codec, kept as a fallback."),
        ("Ut Video (alpha, lossless)", "lossless quality, but the files are big."),
    ]},
    {"title": "DaVinci Resolve (Linux Free)", "intro": "", "items": [
        ("QuickTime Animation (alpha, lossless)", "keeps alpha, but the files are very large."),
        ("DNxHR HQ + Key Color", "lighter than ProRes."),
        ("DNxHR HQX (10-bit) + Key Color", "the 10-bit version of DNxHR HQ."),
        ("ProRes 422 HQ + Key Color", "high quality, large files."),
    ]},
    {"title": "DaVinci Resolve (Paid Version)",
     "intro": "Everything in the Linux Free list also works here, plus:", "items": [
        ("H.264 MP4 + Key Color", "small files that play almost everywhere."),
        ("H.265 MP4 + Key Color", "smaller than H.264, but slower to export."),
    ]},
]
KEY_COLOR_NOTE = ("Formats with \"Key Color\" have no alpha: the background is filled with the Key Color, "
                  "and you remove it in your editor with a keyer.")
PAID_LINUX_NOTE = "On Linux, DaVinci Resolve cannot read AAC audio, so do not use \"Export with Audio\" with H.264 or H.265."

# ---------- Key colors: (label, (r, g, b)) ----------
KEY_COLORS = [
    ("Green", (0, 255, 0)),
    ("Pink", (255, 0, 255)),
]

# ---------- Audio choices: list of (encoder name, ffmpeg args); the first one that exists is used ----------
AUDIO_PCM = [("pcm_s16le", ["-c:a", "pcm_s16le"])]
AUDIO_AAC = [("aac", ["-c:a", "aac", "-b:a", "256k"])]
AUDIO_WEBM = [("libopus", ["-c:a", "libopus", "-b:a", "192k"]),
              ("libvorbis", ["-c:a", "libvorbis", "-q:a", "6"])]

# Tags so editors read the colors as Rec.709 (the standard for HD video)
BT709_TAGS = ["-colorspace", "bt709", "-color_primaries", "bt709",
              "-color_trc", "bt709", "-color_range", "tv"]

# ---------- The formats ----------
# alpha      : True = keeps transparency, False = uses the Key Color as background
# kind       : "file" = one video file, "sequence" = a folder of PNG images
# encoder    : ffmpeg encoder that must exist on this computer
# pix        : pixel format written into the file
# yuv        : True = convert RGB -> YUV with the Rec.709 matrix
# needs_even : True = width and height must be even numbers
FORMATS = [
    # ----- With alpha -----
    {"id": "vp9_alpha", "label": "WebM VP9 (alpha)", "alpha": True, "kind": "file", "ext": ".webm",
     "encoder": "libvpx-vp9",
     "args": ["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "18", "-auto-alt-ref", "0",
              "-row-mt", "1", "-deadline", "good", "-cpu-used", "3"],
     "pix": "yuva420p", "yuv": True, "needs_even": True, "audio": AUDIO_WEBM,
     "hint": "Small files. Best for Shotcut and Kdenlive. DaVinci Resolve (Linux free) cannot read it. "
             "Edges are a little softer because the color is stored at half resolution."},
    {"id": "vp8_alpha", "label": "WebM VP8 (alpha)", "alpha": True, "kind": "file", "ext": ".webm",
     "encoder": "libvpx",
     "args": ["-c:v", "libvpx", "-b:v", "20M", "-crf", "8", "-auto-alt-ref", "0"],
     "pix": "yuva420p", "yuv": True, "needs_even": True, "audio": AUDIO_WEBM,
     "hint": "Older codec, kept as a fallback for Shotcut and Kdenlive."},
    {"id": "prores4444", "label": "ProRes 4444 (alpha)", "alpha": True, "kind": "file", "ext": ".mov",
     "encoder": "prores_ks",
     "args": ["-c:v", "prores_ks", "-profile:v", "4444", "-vendor", "apl0", "-qscale:v", "1"],
     "pix": "yuva444p10le", "yuv": True, "needs_even": False, "audio": AUDIO_PCM,
     "hint": "Large files, cleanest edges. Use this for DaVinci Resolve. Also works in Shotcut and Kdenlive."},
    {"id": "utvideo_alpha", "label": "Ut Video (alpha, lossless)", "alpha": True, "kind": "file",
     "ext": ".avi", "encoder": "utvideo",
     "args": ["-c:v", "utvideo"],
     "pix": "gbrap", "yuv": False, "needs_even": False, "audio": AUDIO_PCM,
     "hint": "Lossless and big. Opens in Shotcut and Kdenlive. DaVinci Resolve does not list it as supported."},
    {"id": "qtrle_alpha", "label": "QuickTime Animation (alpha, lossless)", "alpha": True, "kind": "file",
     "ext": ".mov", "encoder": "qtrle",
     "args": ["-c:v", "qtrle"],
     "pix": "argb", "yuv": False, "needs_even": False, "audio": AUDIO_PCM,
     "hint": "Lossless and very large. DaVinci Resolve can read it."},
    {"id": "png_seq", "label": "PNG sequence (alpha)", "alpha": True, "kind": "sequence", "ext": ".png",
     "encoder": "png",
     "args": ["-c:v", "png"],
     "pix": "rgba", "yuv": False, "needs_even": False, "audio": None,
     "hint": "A folder with one PNG image per frame. The biggest and slowest option; use it only if nothing else works. "
             "No audio."},

    # ----- Without alpha (background = Key Color) -----
    {"id": "h264", "label": "H.264 MP4", "alpha": False, "kind": "file", "ext": ".mp4",
     "encoder": "libx264",
     "args": ["-c:v", "libx264", "-preset", "medium", "-crf", "14", "-movflags", "+faststart"],
     "pix": "yuv420p", "yuv": True, "needs_even": True, "audio": AUDIO_AAC,
     "hint": "Plays almost everywhere. DaVinci Resolve (Linux free) cannot read H.264."},
    {"id": "h265", "label": "H.265 MP4", "alpha": False, "kind": "file", "ext": ".mp4",
     "encoder": "libx265",
     "args": ["-c:v", "libx265", "-preset", "medium", "-crf", "16", "-tag:v", "hvc1",
              "-x265-params", "log-level=error", "-movflags", "+faststart"],
     "pix": "yuv420p", "yuv": True, "needs_even": True, "audio": AUDIO_AAC,
     "hint": "Smaller than H.264 but slower to encode. DaVinci Resolve (Linux free) cannot read it."},
    {"id": "vp9", "label": "WebM VP9", "alpha": False, "kind": "file", "ext": ".webm",
     "encoder": "libvpx-vp9",
     "args": ["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "15", "-row-mt", "1",
              "-deadline", "good", "-cpu-used", "3"],
     "pix": "yuv420p", "yuv": True, "needs_even": True, "audio": AUDIO_WEBM,
     "hint": "Small files. Good for Shotcut and Kdenlive."},
    {"id": "prores422hq", "label": "ProRes 422 HQ", "alpha": False, "kind": "file", "ext": ".mov",
     "encoder": "prores_ks",
     "args": ["-c:v", "prores_ks", "-profile:v", "3", "-vendor", "apl0"],
     "pix": "yuv422p10le", "yuv": True, "needs_even": True, "audio": AUDIO_PCM,
     "hint": "High quality, large files. A good choice for DaVinci Resolve with a Key Color."},
    {"id": "dnxhr_hq", "label": "DNxHR HQ", "alpha": False, "kind": "file", "ext": ".mov",
     "encoder": "dnxhd",
     "args": ["-c:v", "dnxhd", "-profile:v", "dnxhr_hq"],
     "pix": "yuv422p", "yuv": True, "needs_even": True, "audio": AUDIO_PCM,
     "hint": "Lighter than ProRes. DaVinci Resolve (Linux free) can read it."},
    {"id": "dnxhr_hqx", "label": "DNxHR HQX (10-bit)", "alpha": False, "kind": "file", "ext": ".mov",
     "encoder": "dnxhd",
     "args": ["-c:v", "dnxhd", "-profile:v", "dnxhr_hqx"],
     "pix": "yuv422p10le", "yuv": True, "needs_even": True, "audio": AUDIO_PCM,
     "hint": "10-bit version of DNxHR HQ. DaVinci Resolve (Linux free) can read it."},
    {"id": "utvideo", "label": "Ut Video (lossless)", "alpha": False, "kind": "file", "ext": ".avi",
     "encoder": "utvideo",
     "args": ["-c:v", "utvideo"],
     "pix": "gbrp", "yuv": False, "needs_even": False, "audio": AUDIO_PCM,
     "hint": "Lossless and big. Opens in Shotcut and Kdenlive. DaVinci Resolve does not list it as supported."},
]


# ---------- GPU encoders ----------
# Only for the formats that have a hardware encoder in ffmpeg (H.264 / H.265, no alpha).
# Each entry replaces the CPU encoder of the format. "hw_init" = ffmpeg options needed before the input,
# "hwupload" = frames must be sent to the GPU first (VAAPI). Whether one really works on this computer
# is tested once with a tiny encode (see available_gpu_encoders), so only working ones are shown.
FAST_START = ["-movflags", "+faststart"]


def _gpu(gid, label, encoder, pix, args, tag=False, hw_init=None, hwupload=False):
    return {"id": gid, "label": label, "encoder": encoder, "pix": pix,
            "args": ["-c:v", encoder] + args + (["-tag:v", "hvc1"] if tag else []) + FAST_START,
            "hw_init": hw_init or [], "hwupload": hwupload}


def _vaapi_init():
    import glob
    nodes = sorted(glob.glob("/dev/dri/renderD*"))
    return ["-vaapi_device", nodes[0]] if nodes else None


def gpu_candidates():
    """{format id: [GPU entries to try]}"""
    vaapi = _vaapi_init()
    result = {"h264": [], "h265": []}
    for fid, enc_prefix, tag, cq in (("h264", "h264", False, 18), ("h265", "hevc", True, 20)):
        cq_s = str(cq)
        result[fid].append(_gpu("nvenc", "NVIDIA GPU (NVENC)", f"{enc_prefix}_nvenc", "yuv420p",
                                ["-preset", "p5", "-rc", "vbr", "-cq", cq_s, "-b:v", "0"], tag))
        result[fid].append(_gpu("qsv", "Intel GPU (Quick Sync)", f"{enc_prefix}_qsv", "nv12",
                                ["-preset", "medium", "-global_quality", cq_s], tag))
        result[fid].append(_gpu("amf", "AMD GPU (AMF)", f"{enc_prefix}_amf", "yuv420p",
                                ["-quality", "quality", "-rc", "cqp", "-qp_i", cq_s, "-qp_p", cq_s], tag))
        if vaapi:
            result[fid].append(_gpu("vaapi", "GPU (VAAPI)", f"{enc_prefix}_vaapi", "nv12",
                                    ["-qp", cq_s], tag, hw_init=vaapi, hwupload=True))
        result[fid].append(_gpu("videotoolbox", "Apple GPU (VideoToolbox)", f"{enc_prefix}_videotoolbox",
                                "yuv420p", ["-q:v", "70" if fid == "h264" else "65"], tag))
    return result


def _test_gpu_encoder(ffmpeg, gpu):
    """(works, error text): does this GPU encoder really work here? (encodes 3 tiny frames)"""
    filters = ["format=" + gpu["pix"]] + (["hwupload"] if gpu["hwupload"] else [])
    args = list(gpu["args"])
    for i in range(len(args) - 1):                       # muxer option, not needed for the test
        if args[i] == "-movflags":
            del args[i:i + 2]
            break
    cmd = (ffmpeg_cmd(ffmpeg) + ["-hide_banner", "-loglevel", "error", "-y"] + gpu["hw_init"] +
           ["-f", "lavfi", "-i", "color=c=black:s=320x240:r=10:d=1", "-vf", ",".join(filters),
            "-frames:v", "3"] + args + ["-f", "null", "-"])
    try:
        run = subprocess.run(cmd, capture_output=True, timeout=20, env=ffmpeg_environment())
    except (OSError, subprocess.SubprocessError):
        return False, ""
    return run.returncode == 0, run.stderr.decode(errors="replace")


_gpu_cache = {}
_nvenc_problem = {}      # ffmpeg -> True when NVENC is there but the NVIDIA driver is not compatible with it


def nvenc_version_problem(ffmpeg):
    """True if this ffmpeg has NVENC but the NVIDIA driver cannot work with it
    (ffmpeg says "Driver does not support the required nvenc API version")."""
    return _nvenc_problem.get(tuple(ffmpeg_cmd(ffmpeg)), False)


def available_gpu_encoders(ffmpeg, encoders):
    """{format id: [GPU entries that work on this computer]} (tested once, then remembered)."""
    key = tuple(ffmpeg_cmd(ffmpeg))
    if key in _gpu_cache:
        return _gpu_cache[key]
    from concurrent.futures import ThreadPoolExecutor
    todo = [(fid, g) for fid, entries in gpu_candidates().items() for g in entries if g["encoder"] in encoders]
    result = {}
    if todo:
        with ThreadPoolExecutor(max_workers=min(6, len(todo))) as pool:
            ok = list(pool.map(lambda item: _test_gpu_encoder(ffmpeg, item[1]), todo))
        for (fid, g), (works, error_text) in zip(todo, ok):
            if works:
                result.setdefault(fid, []).append(g)
            elif g["encoder"].endswith("_nvenc") and "nvenc api version" in error_text.lower():
                _nvenc_problem[key] = True
    _gpu_cache[key] = result
    return result


def with_encoder(fmt, gpu):
    """A copy of the format that uses the given GPU entry (or the format itself for the CPU encoder)."""
    if not gpu:
        return fmt
    new = dict(fmt)
    new.update(encoder=gpu["encoder"], args=gpu["args"], pix=gpu["pix"],
               hw_init=gpu["hw_init"], hwupload=gpu["hwupload"], gpu_label=gpu["label"])
    return new


def find_bundled_ffmpeg():
    """Full path of the ffmpeg that ships with the app (the Windows zip has it in an "ffmpeg" folder
    next to the app's .exe), or None. Only a built app can have one, so running from source gives None."""
    if not getattr(sys, "frozen", False):
        return None
    name = "ffmpeg.exe" if sys.platform == "win32" else "ffmpeg"
    path = os.path.join(os.path.dirname(sys.executable), "ffmpeg", name)
    return path if os.path.isfile(path) else None


def find_ffmpeg():
    """Full path of ffmpeg, or None if there is none. The one that ships with the app comes first."""
    return find_bundled_ffmpeg() or shutil.which("ffmpeg")


def ffmpeg_cmd(ffmpeg):
    """The ffmpeg 'program' as a list of words: normally just one path, like ["/usr/bin/ffmpeg"]."""
    return list(ffmpeg) if isinstance(ffmpeg, (tuple, list)) else [ffmpeg]


_ffmpeg_list_cache = []


def list_ffmpegs():
    """[(label, ffmpeg start as a tuple)] for every ffmpeg found on this computer.
    Only the system ffmpeg is listed here; the ones the user adds are added by the dialog."""
    if _ffmpeg_list_cache:
        return list(_ffmpeg_list_cache)
    found = []
    bundled = find_bundled_ffmpeg()
    if bundled:
        found.append(("Bundled ffmpeg", (bundled,)))
    system = shutil.which("ffmpeg")
    if system:
        found.append(("System ffmpeg", (system,)))
    _ffmpeg_list_cache.extend(found)
    return found




_encoder_cache = {}

def available_encoders(ffmpeg):
    key = tuple(ffmpeg_cmd(ffmpeg))

    if key in _encoder_cache:
        return _encoder_cache[key]

    names = set()

    try:
        result = subprocess.run(
            ffmpeg_cmd(ffmpeg) + ["-hide_banner", "-encoders"],
            capture_output=True,
            text=True,
            timeout=15,
            env=ffmpeg_environment()
        )

        out = result.stdout + "\n" + result.stderr

        if result.returncode != 0:
            print("FFmpeg encoder detection error:", out)

        for line in out.splitlines():
            parts = line.split()

            if len(parts) >= 2 and re.fullmatch(r"[VAS][.A-Z]{5}", parts[0]) and parts[1] != "=":
                names.add(parts[1])

    except (OSError, subprocess.SubprocessError) as e:
        print("FFmpeg encoder detection failed:", e)

    print("Detected FFmpeg encoders:", sorted(names))

    _encoder_cache[key] = names
    return names




def audio_args_for(fmt, encoders):
    """ffmpeg audio arguments for this format, or None if audio is not possible."""
    for codec, args in fmt["audio"] or []:
        if codec in encoders:
            return args
    return None


def hex_color(rgb):
    return "#%02x%02x%02x" % tuple(rgb)


def build_command(ffmpeg, fmt, width, height, fps_text, out_target, key_rgb=None,
                  audio_path=None, audio_args=None, audio_track=0):
    """The full ffmpeg command (a list). Frames arrive on stdin as raw RGBA (straight alpha).

    fps_text   : "30" or "30000/1001"
    out_target : output file, or a pattern like "name_%06d.png" for a PNG sequence
    key_rgb    : (r, g, b) background color, only used when the format has no alpha
    audio_track: which audio track of audio_path to use (0 = the first one)
    """
    cmd = ffmpeg_cmd(ffmpeg) + ["-hide_banner", "-loglevel", "error", "-nostats", "-y"] + fmt.get("hw_init", []) + [
           "-f", "rawvideo", "-pixel_format", "rgba", "-video_size", f"{width}x{height}",
           "-framerate", fps_text, "-i", "pipe:0"]
    if audio_path and audio_args:
        cmd += ["-i", audio_path]
    cmd += ["-map", "0:v:0"]
    if audio_path and audio_args:
        cmd += ["-map", f"1:a:{audio_track}"]

    filters = []
    if fmt["needs_even"] and (width % 2 or height % 2):
        # Add one extra row/column so the size becomes even
        pad_color = "black@0" if fmt["alpha"] else hex_color(key_rgb or (0, 0, 0))
        filters.append(f"pad=ceil(iw/2)*2:ceil(ih/2)*2:0:0:color={pad_color}")
    if fmt["yuv"]:
        filters.append("scale=out_color_matrix=bt709:out_range=tv")
    filters.append(f"format={fmt['pix']}")
    if fmt.get("hwupload"):
        filters.append("hwupload")
    cmd += ["-vf", ",".join(filters)]

    cmd += fmt["args"]
    if fmt["yuv"]:
        cmd += BT709_TAGS
    if audio_path and audio_args:
        cmd += audio_args
    if fmt["kind"] == "sequence":
        cmd += ["-start_number", "1"]
    cmd.append(out_target)
    return cmd


def find_ffprobe(ffmpeg):
    """Full path of ffprobe (usually installed next to ffmpeg), or None."""
    path = shutil.which("ffprobe")
    if path:
        return path
    if isinstance(ffmpeg, (tuple, list)):
        ffmpeg = ffmpeg[0] if len(ffmpeg) == 1 else None
    if ffmpeg:
        import os
        for name in ("ffprobe.exe", "ffprobe"):          # Windows files end in .exe
            sibling = os.path.join(os.path.dirname(ffmpeg), name)
            if os.path.exists(sibling):
                return sibling
    return None


def probe_fps(ffmpeg, video_path):
    """Frame rate of a video file as a float (24.0, 29.97...), or None if it cannot be read."""
    ffprobe = find_ffprobe(ffmpeg)
    if not ffprobe:
        return None
    try:
        out = subprocess.run([ffprobe, "-v", "error", "-select_streams", "v:0",
                              "-show_entries", "stream=avg_frame_rate", "-of", "csv=p=0", video_path],
                             capture_output=True, text=True, timeout=15,
                             env=ffmpeg_environment()).stdout.strip()
        num, _, den = out.partition("/")
        value = float(num) / float(den or 1)
        return value if value > 0 else None
    except (OSError, subprocess.SubprocessError, ValueError, ZeroDivisionError):
        return None


def build_video_command(ffmpeg, fmt, width, height, fps_text, video_path, out_target, duration,
                        audio_source=None, audio_path=None, audio_args=None, audio_track=0,
                        preview_fps=None, preview_width=640, video_layer=None):
    """ffmpeg command for "Export Video": the lyrics (raw RGBA frames on stdin, straight alpha)
    are drawn on top of an existing video file.

    The video is fitted inside width x height with black bars (the same as the preview),
    and everything is blended in RGB so the lyrics keep exactly the colors of the preview.

    duration     : seconds to export
    audio_source : "music" (audio_path is used), "video" (the audio of video_path) or None
    audio_track  : which audio track of audio_path to use (0 = the first one)
    preview_fps  : if set, ffmpeg also writes a small JPEG of the finished picture (video + lyrics) this many
                   times per second to stdout (pipe:1), so the app can show the real result while exporting
                   without decoding the video a second time.
    """
    cmd = ffmpeg_cmd(ffmpeg) + ["-hide_banner", "-loglevel", "error", "-nostats", "-y"] + fmt.get("hw_init", []) + [
           "-f", "rawvideo", "-pixel_format", "rgba", "-video_size", f"{width}x{height}",
           "-framerate", fps_text, "-i", "pipe:0",
           "-i", video_path]
    use_music = audio_source == "music" and bool(audio_path)
    if use_music:
        cmd += ["-i", audio_path]

    graph = (f"[1:v]fps={fps_text},setpts=PTS-STARTPTS,"
             f"scale={width}:{height}:force_original_aspect_ratio=decrease,"
             f"pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=black,format=rgba[bg];"
             f"[bg][0:v]overlay=0:0:format=auto:shortest=1")
    t = video_layer                                 # x, y (center), scale_x, scale_y, opacity (percent)
    if t and (t["x"], t["y"], t["scale_x"], t["scale_y"], t["opacity"]) != (width // 2, height // 2, 100, 100, 100):
        graph = (f"color=c=black:s={width}x{height}:r={fps_text},format=rgba[base];"
                 f"[1:v]fps={fps_text},setpts=PTS-STARTPTS,"
                 f"scale={width}:{height}:force_original_aspect_ratio=decrease,"
                 f"scale=w='max(1,round(iw*{t['scale_x'] / 100}))':h='max(1,round(ih*{t['scale_y'] / 100}))',"
                 f"format=rgba,colorchannelmixer=aa={t['opacity'] / 100}[vid];"
                 f"[base][vid]overlay=x={t['x']}-w/2:y={t['y']}-h/2:format=auto:shortest=1[bg];"
                 f"[bg][0:v]overlay=0:0:format=auto:shortest=1")
    post = []                                       # what happens to the picture before the encoder
    if fmt["needs_even"] and (width % 2 or height % 2):
        post.append("pad=ceil(iw/2)*2:ceil(ih/2)*2:0:0:color=black")
    if fmt["yuv"]:
        post.append("scale=out_color_matrix=bt709:out_range=tv")
    post.append(f"format={fmt['pix']}" + (",hwupload" if fmt.get("hwupload") else ""))
    if preview_fps:
        graph += ",split=2[mainv][pv];[mainv]" + ",".join(post) + "[v];"
        graph += f"[pv]fps={preview_fps},scale={int(preview_width)}:-2:flags=fast_bilinear,format=yuvj420p[pvo]"
    else:
        graph += "," + ",".join(post) + "[v]"
    cmd += ["-filter_complex", graph]
    if preview_fps:                                 # first output: the small preview pictures -> stdout
        cmd += ["-map", "[pvo]", "-an", "-t", f"{duration:.3f}", "-c:v", "mjpeg", "-q:v", "5",
                "-flush_packets", "1", "-f", "image2pipe", "pipe:1"]
    cmd += ["-map", "[v]"]

    with_audio = bool(audio_args) and (use_music or audio_source == "video")
    if with_audio:
        cmd += ["-map", f"2:a:{audio_track}" if use_music else "1:a:0?"]

    cmd += ["-t", f"{duration:.3f}"]
    cmd += fmt["args"]
    if fmt["yuv"]:
        cmd += BT709_TAGS
    if with_audio:
        cmd += audio_args
    cmd.append(out_target)
    return cmd
