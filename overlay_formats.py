"""Formats and ffmpeg command building for "Export Video Overlay".

This file has NO Qt code on purpose: it only decides WHICH ffmpeg arguments to use.
The windows (dialogs) live in video_export.py.
"""
import re
import shutil
import subprocess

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


def find_ffmpeg():
    """Full path of ffmpeg, or None if it is not installed."""
    return shutil.which("ffmpeg")


_encoder_cache = {}


def available_encoders(ffmpeg):
    """Set of encoder names this ffmpeg can use (asked once, then remembered)."""
    if ffmpeg in _encoder_cache:
        return _encoder_cache[ffmpeg]
    names = set()
    try:
        out = subprocess.run([ffmpeg, "-hide_banner", "-encoders"],
                             capture_output=True, text=True, timeout=15).stdout
        for line in out.splitlines():
            parts = line.split()
            if len(parts) >= 2 and re.fullmatch(r"[VAS][.A-Z]{5}", parts[0]) and parts[1] != "=":
                names.add(parts[1])
    except (OSError, subprocess.SubprocessError):
        pass
    _encoder_cache[ffmpeg] = names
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
    cmd = [ffmpeg, "-hide_banner", "-loglevel", "error", "-nostats", "-y",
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
    if ffmpeg:
        import os
        sibling = os.path.join(os.path.dirname(ffmpeg), "ffprobe")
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
                             capture_output=True, text=True, timeout=15).stdout.strip()
        num, _, den = out.partition("/")
        value = float(num) / float(den or 1)
        return value if value > 0 else None
    except (OSError, subprocess.SubprocessError, ValueError, ZeroDivisionError):
        return None


def build_video_command(ffmpeg, fmt, width, height, fps_text, video_path, out_target, duration,
                        audio_source=None, audio_path=None, audio_args=None, audio_track=0):
    """ffmpeg command for "Export Video": the lyrics (raw RGBA frames on stdin, straight alpha)
    are drawn on top of an existing video file.

    The video is fitted inside width x height with black bars (the same as the preview),
    and everything is blended in RGB so the lyrics keep exactly the colors of the preview.

    duration     : seconds to export
    audio_source : "music" (audio_path is used), "video" (the audio of video_path) or None
    audio_track  : which audio track of audio_path to use (0 = the first one)
    """
    cmd = [ffmpeg, "-hide_banner", "-loglevel", "error", "-nostats", "-y",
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
    if fmt["needs_even"] and (width % 2 or height % 2):
        graph += ",pad=ceil(iw/2)*2:ceil(ih/2)*2:0:0:color=black"
    if fmt["yuv"]:
        graph += ",scale=out_color_matrix=bt709:out_range=tv"
    graph += f",format={fmt['pix']}[v]"
    cmd += ["-filter_complex", graph, "-map", "[v]"]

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
