# SPDX-License-Identifier: GPL-3.0-or-later
import sys
import math
import json
import os
import re
import time
from pathlib import Path

# ---------- Cài đặt lưu ra file (phải đọc TRƯỚC khi import PySide6) ----------
# File nằm ở: <thư mục config>/FastKaraMaker/settings.json
#   - chạy bình thường:   ~/.config/FastKaraMaker/settings.json
def settings_path():
    base = os.environ.get("XDG_CONFIG_HOME") or os.path.join(os.path.expanduser("~"), ".config")
    return os.path.join(base, "FastKaraMaker", "settings.json")

def load_settings():
    try:
        with open(settings_path(), "r", encoding="utf-8") as f:
            data = json.load(f)
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):          # chưa có file, hoặc file hỏng: dùng cài đặt mặc định
        return {}

def save_settings(data):
    path = settings_path()
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)

# Cách giải mã video để xem preview: tên lưu trong file -> giá trị của biến môi trường Qt
DECODER_VALUES = {"cpu": ",", "cuda": "cuda", "vaapi": "vaapi"}
HAS_NVIDIA = os.path.exists("/dev/nvidiactl")      # có card NVIDIA (driver đang chạy) hay không

app_settings = load_settings()
video_decoder = app_settings.get("video_decoder", "cpu")
if video_decoder not in DECODER_VALUES or (video_decoder == "cuda" and not HAS_NVIDIA):
    video_decoder = "cpu"                           # giá trị lạ, hoặc chọn cuda mà máy không có NVIDIA: về CPU

# setdefault: nếu người dùng tự đặt biến này khi chạy app (vd --env=...) thì giữ giá trị của họ.
# Dòng này phải nằm TRƯỚC các dòng import PySide6 bên dưới.
os.environ.setdefault("QT_FFMPEG_DECODING_HW_DEVICE_TYPES", DECODER_VALUES[video_decoder])

from PySide6.QtUiTools import QUiLoader
from PySide6.QtWidgets import QApplication, QInputDialog, QMenu, QMessageBox, QStyle, QFileDialog, QWidget, QVBoxLayout, QListWidgetItem, QFrame, QColorDialog, QAbstractItemView, QGroupBox, QTabWidget, QTabBar, QStyledItemDelegate, QStyleOptionViewItem, QLabel, QHBoxLayout, QLabel, QHBoxLayout, QDialog, QPushButton, QDialogButtonBox, QSpinBox, QFormLayout, QComboBox, QSlider, QToolTip, QCheckBox
from PySide6.QtCore import QFile, Qt, QSize, QUrl, QByteArray, QRectF, QPointF, Signal, QObject, QTimer, QEvent, QRect, QLocale, QProcess
from PySide6.QtMultimedia import QMediaPlayer, QAudioOutput, QAudioDecoder, QAudioFormat, QVideoSink, QMediaMetaData
from PySide6.QtGui import QShortcut, QKeySequence, QPixmap, QPainter, QColor, QIcon, QPalette, QPolygonF, QFont, QPainterPath, QPen, QFontMetricsF, QPainterPathStroker, QImage, QImageReader, QAction, QDesktopServices
from PySide6.QtSvg import QSvgRenderer
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest, QNetworkReply
from array import array
import video_export        # the Export Video Overlay windows
import overlay_formats     # export formats and ffmpeg commands

# Thời gian fade của chữ (giây): fade out xong rồi mới fade in dòng mới
FADE_OUT = 0.25
FADE_IN = 0.25

CD_FADE = 0.25     # thời gian fade riêng của countdown signal

REPLACE_AT = 0.3   # line kế đã hát được bao nhiêu phần (0.3 = 30%) thì line cũ mới đổi

FADE_IN = 0.25
BREAK_GAP = 4.0    # khoảng lặng giữa 2 đoạn từ bao nhiêu giây trở lên thì tính là dạo nhạc



# Header .ass theo đúng file mặc định của Aegisub: chỉ có 1 style "Default", {w}/{h} là độ phân giải video
ASS_HEADER = """[Script Info]
Title: Default Aegisub file
ScriptType: v4.00+
WrapStyle: 0
ScaledBorderAndShadow: yes
YCbCr Matrix: None
PlayResX: {w}
PlayResY: {h}

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"""

# ---------- Profiler (chỉ bật khi chạy: KARAOKE_PROF=1 python main.py) ----------
PROFILE = os.environ.get("KARAOKE_PROF") == "1"
_prof = {}
shutting_down = {"on": False}         # True khi app đang thoát: các callback bỏ qua, tránh lỗi "already deleted"
_vseeks = [0]                       # số lần video bị seek (để debug đồng bộ)

def timed(name):
    def deco(fn):
        if not PROFILE:
            return fn
        def wrapper(*a, **k):
            t = time.perf_counter()
            try:
                return fn(*a, **k)
            finally:
                d = time.perf_counter() - t
                n, tot, mx = _prof.get(name, (0, 0.0, 0.0))
                _prof[name] = (n + 1, tot + d, max(mx, d))
        return wrapper
    return deco

class VideoPreview(QFrame):
    def __init__(self, parent=None):
        super().__init__(parent)
        self.video_w = 1920
        self.video_h = 1080
        self.lines = [["Line 1 sample", 640, 600], ["Line 2 sample", 640, 670]]
        self.font_family = "Noto Sans"
        self.font_size = 32
        self.font_bold = True
        self.font_italic = False
        self.font_aspect = 100
        
        

        self.unsung_fill = QColor(255, 255, 255)
        self.unsung_stroke = QColor(0, 0, 0)
        self.unsung_stroke_w = 2
        self.sung_fill = QColor(255, 255, 0)
        self.sung_stroke = QColor(0, 0, 0)
        self.sung_stroke_w = 2
        self.unsung_stroke_angle = -1
        self.sung_stroke_angle = -1
        self.unsung_shadow_x = 0
        self.unsung_shadow_y = 0
        self.sung_shadow_x = 0
        self.sung_shadow_y = 0

        self.segments = [[], []]
        self.alphas = [1.0, 1.0]      #alpha để fade out in lyrics khi chuyển lời mới
        self.checker = None            # ảnh nền caro đã vẽ sẵn
        self.checker_size = None
        self.video_image = None           # khung hình video hiện tại (None = chưa có video)
        self.bg_image = None              # ảnh nền sau lyrics (None = không có)
        self.bg_scaled = None             # ảnh nền đã co sẵn theo kích thước preview
        self.logo_image = None
        self.logo_scaled = None
        self.layers = {}                  # "video"/"image"/"logo" -> x, y, scale_x, scale_y, opacity
        self.export_view = False          # True khi đang Export Video: hình video+lyrics lấy từ ffmpeg, không tự vẽ lyrics nữa
        self.key_color_preview = None     # QColor = vẽ màu Key Color phía sau lyrics; None = tắt
        self.bg_preview_color = None      # QColor = nền đặc của preview (Black / Custom Color); None = nền caro (Transparent)
        self.video_scaled = None          # frame đã co sẵn theo kích thước preview (chỉ co 1 lần mỗi frame, không co mỗi lần repaint)
        self.path_cache = {}
        self.line_pixmap_cache = {}     # cache QPixmap (unsung, sung) theo chữ/style/tỉ lệ để không fillPath lại mỗi frame
        self.align_mode = 0          # 0 = căn giữa, 1 = line 1 trái / line 2 phải
        self.now = 0.0
        self.record_mode = False
        self.frame_cache_key = None       # frame cache for export: same look as the last frame -> reuse its bytes
        self.frame_cache_bytes = None
        self.record_cache = None          # ảnh lyrics đã vẽ sẵn ở chế độ record (chỉ vẽ lại khi có gì đổi)
        self.record_cache_key = None

        self.rec_x = 60               # Cố định khi ở record mode: cách mép TRÁI video 60 px
        self.rec_bottom = [200, 100]  # Cách mép DƯỚI video (px): [Line 1, Line 2]
        self.rec_y = [self.video_h - b for b in self.rec_bottom]    # 1080 -> [880, 980]

        self.rec_pieces = [[], []]
        self.rec_colors = [QColor(255, 0, 0), QColor(255, 255, 255), QColor(0, 110, 30)]

        self.line_rows = [0, 1]
        self.style_provider = None
        self.rtl = False

        # Countdown Signal: [Line 1, Line 2], mỗi line có style riêng (xem default_cd_style)
        self.cd_styles = [self.default_cd_style(), self.default_cd_style()]
        self.cd_active = []        # countdown đang hiện: mỗi phần tử {row, visible, total, alpha, last_alpha, text}

        self.ci_provider = None    # hàm (row) -> True nếu dòng đó có Character Indicator
        self.ci_size = 40
        self.ci_stroke_w = 2
        self.ci_pixmap = None
        self.ci_align = 0           # 0 = Left (bên trái chữ), 1 = Right (bên phải chữ)
        self.ci_pix_cache = {}      # path -> QPixmap, cho CI của các character không phải cái đang chọn

    @staticmethod
    def default_cd_style():
        return {"x": 640, "y": 540, "size": 60,
                "fill": QColor(255, 255, 255), "stroke": QColor(0, 0, 0), "stroke_w": 2,
                "use_char": False,       # True = lấy màu theo character của dòng
                "mode": 0,               # 0 = Default (chấm tròn), 1 = Custom Image, 2 = Countdown Numbers, 3 = Countdown Numbers (Line)
                "pixmap": None,          # ảnh của Custom Image
                "direction": 0,          # 0 = Left to Right (chấm biến mất từ trái), 1 = Right to Left (từ phải)
                "font": "Noto Sans", "font_size": 32, "bold": False, "italic": False}   # chữ số của Countdown Numbers

    def video_rect(self):
        scale = min(self.width() / self.video_w, self.height() / self.video_h)
        w = int(self.video_w * scale)
        h = int(self.video_h * scale)
        x = (self.width() - w) // 2
        y = (self.height() - h) // 2
        return QRect(x, y, w, h)

    def make_outline(self, path, width):
        if width <= 0:
            return None
        stroker = QPainterPathStroker()
        stroker.setWidth(width)
        stroker.setJoinStyle(Qt.RoundJoin)
        return stroker.createStroke(path)

    def line_paths(self, text, font, scale, unsung_stroke_w, sung_stroke_w):
        unsung_w = unsung_stroke_w * 2 * scale
        sung_w = sung_stroke_w * 2 * scale
        key = (text, font.family(), font.pixelSize(), font.bold(), font.italic(),
               round(unsung_w, 2), round(sung_w, 2))

        entry = self.path_cache.get(key)
        if entry is None:
            if len(self.path_cache) > 300:
                self.path_cache.clear()
            path = QPainterPath()
            path.addText(0, 0, font, text)
            entry = (path, self.make_outline(path, unsung_w), self.make_outline(path, sung_w))
            self.path_cache[key] = entry
        return entry

    def _render_styled_pixmap(self, w_log, h_log, ratio, x0, y0, aspect_x, path, outline, fill, stroke, shift):
        pix = QPixmap(max(1, math.ceil(w_log * ratio)), max(1, math.ceil(h_log * ratio)))
        pix.setDevicePixelRatio(ratio)
        pix.fill(Qt.transparent)
        p = QPainter(pix)
        p.setRenderHint(QPainter.Antialiasing)
        p.translate(-x0, -y0)
        p.scale(aspect_x, 1)
        self.draw_styled(p, path, outline, fill, stroke, shift)
        p.end()
        return pix

    @timed("scene.pixmaps")
    def styled_line_pixmaps(self, text, font, scale, ratio, aspect_x,
                            unsung_fill, unsung_stroke, unsung_stroke_w, unsung_shift,
                            sung_fill, sung_stroke, sung_stroke_w, sung_shift):
        key = (text, font.family(), font.pixelSize(), font.bold(), font.italic(),
               round(aspect_x, 4), round(ratio, 3),
               round(unsung_stroke_w * scale, 2), round(sung_stroke_w * scale, 2),
               unsung_fill.rgba(), unsung_stroke.rgba(), round(unsung_shift.x(), 2), round(unsung_shift.y(), 2),
               sung_fill.rgba(), sung_stroke.rgba(), round(sung_shift.x(), 2), round(sung_shift.y(), 2))
        entry = self.line_pixmap_cache.get(key)
        if entry is not None:
            return entry

        path, unsung_outline, sung_outline = self.line_paths(
            text, font, scale, unsung_stroke_w, sung_stroke_w)
        bbox = path.boundingRect()
        if unsung_outline is not None:
            bbox = bbox.united(unsung_outline.boundingRect().translated(unsung_shift))
        if sung_outline is not None:
            bbox = bbox.united(sung_outline.boundingRect().translated(sung_shift))
        pad = 2
        x0 = math.floor(bbox.left() * aspect_x) - pad
        y0 = math.floor(bbox.top()) - pad
        w_log = max(1, math.ceil(bbox.right() * aspect_x) + pad - x0)
        h_log = max(1, math.ceil(bbox.bottom()) + pad - y0)

        unsung_pix = self._render_styled_pixmap(
            w_log, h_log, ratio, x0, y0, aspect_x,
            path, unsung_outline, unsung_fill, unsung_stroke, unsung_shift)
        sung_pix = self._render_styled_pixmap(
            w_log, h_log, ratio, x0, y0, aspect_x,
            path, sung_outline, sung_fill, sung_stroke, sung_shift)

        if len(self.line_pixmap_cache) >= 64:
            self.line_pixmap_cache.pop(next(iter(self.line_pixmap_cache)))
        entry = (x0, y0, unsung_pix, sung_pix)
        self.line_pixmap_cache[key] = entry
        return entry

    def draw_styled(self, painter, path, outline, fill, stroke, shift=QPointF(0, 0)):
        if outline is not None:
            painter.save()
            painter.translate(shift)
            painter.fillPath(outline, stroke)
            painter.restore()
        painter.fillPath(path, fill)

    def stroke_shift(self, angle, width, scale, off_x=0, off_y=0):
        # Hướng theo angle (khoảng cách = stroke width) + thêm offset X/Y (pixel video)
        dx = dy = 0.0
        if angle >= 0:
            rad = math.radians(angle)
            dist = width * scale
            dx = math.cos(rad) * dist
            dy = -math.sin(rad) * dist
        return QPointF(dx + off_x * scale, dy + off_y * scale)

    def set_shadow_offsets(self, unsung_x, unsung_y, sung_x, sung_y):
        self.unsung_shadow_x, self.unsung_shadow_y = unsung_x, unsung_y
        self.sung_shadow_x, self.sung_shadow_y = sung_x, sung_y
        self.update()

    def set_stroke_angles(self, unsung, sung):
        self.unsung_stroke_angle = unsung
        self.sung_stroke_angle = sung
        self.update()

    @timed("scene.wipe")
    def wipe_boundary(self, index, metrics, end_margin=0.0):
        # end_margin: phần viền/đổ bóng/độ nghiêng thò ra ngoài advance của chữ cuối từ/cuối dòng,
        # để wipe quẹt hết luôn phần đó thay vì dừng ở mép glyph rồi để lại một chút màu unsung
        boundary = 0.0
        segments = self.segments[index]
        last = len(segments) - 1
        for n, (prefix, text, start, end) in enumerate(segments):
            left = metrics.horizontalAdvance(prefix)
            right = metrics.horizontalAdvance(prefix + text)
            # chỉ kéo dài ở cuối từ (phía sau có dấu cách) hoặc cuối dòng; giữa từ thì không,
            # để khỏi tô sớm sang viền của âm tiết kế bên
            if n == last or len(segments[n + 1][0]) > len(prefix + text):
                right += end_margin
            if self.now >= end:
                boundary = max(boundary, right)
            elif self.now > start:
                return max(boundary, left + (right - left) * (self.now - start) / (end - start))
            else:
                return boundary
        return 1000000.0 if segments else 0.0

    def set_resolution(self, w, h):
        self.video_w = max(1, w)
        self.video_h = max(1, h)
        self.rec_y = [self.video_h - b for b in self.rec_bottom]    # tính lại vị trí dòng record theo chiều cao mới
        self.update()

    def set_line_pos(self, index, x, y):
        self.lines[index][1] = x
        self.lines[index][2] = y
        self.update()

    def set_line(self, index, text, segments):
        self.lines[index][0] = text
        self.segments[index] = segments

    def set_line_row(self, index, row):
        self.line_rows[index] = row

    def ci_pixmap_for(self, path):
        if not path:
            return None
        if path not in self.ci_pix_cache:
            pix = QPixmap(path)
            self.ci_pix_cache[path] = None if pix.isNull() else pix
        return self.ci_pix_cache[path]

    def style_of_row(self, row):
        d = self.style_provider(row) if self.style_provider else None
        if d is None:
            return {"font": self.font_family, "size": self.font_size, "bold": self.font_bold,
                    "italic": self.font_italic,
                    "aspect": self.font_aspect,
                    "unsung_fill": self.unsung_fill, "unsung_stroke": self.unsung_stroke,
                    "unsung_stroke_w": self.unsung_stroke_w,
                    "sung_fill": self.sung_fill, "sung_stroke": self.sung_stroke,
                    "sung_stroke_w": self.sung_stroke_w,
                    "unsung_stroke_angle": self.unsung_stroke_angle,
                    "sung_stroke_angle": self.sung_stroke_angle,
                    "ci_size": self.ci_size, "ci_stroke_w": self.ci_stroke_w,
                    "ci_pixmap": self.ci_pixmap, "ci_align": self.ci_align}
        out = dict(d)
        for key in ("unsung_fill", "unsung_stroke", "sung_fill", "sung_stroke"):
            out[key] = QColor(d[key])
        out["ci_size"] = d.get("ci_size", self.ci_size)
        out["ci_stroke_w"] = d.get("ci_stroke", self.ci_stroke_w)
        out["ci_pixmap"] = self.ci_pixmap_for(d.get("ci_image")) if d.get("ci_type") == 1 else None
        return out

    @timed("scene.style")
    def line_style(self, index):
        return self.style_of_row(self.line_rows[index])     


    def set_align_mode(self, mode):
        self.align_mode = mode
        self.update()

    def set_rtl(self, value):
        self.rtl = value
        self.update()


    def set_record_mode(self, value):
        self.record_mode = value
        self.update()

    def set_record_pieces(self, index, pieces):
        self.rec_pieces[index] = pieces    

    def set_countdown_style(self, line, style):
        # line 0 = Line 1, line 1 = Line 2
        self.cd_styles[line] = dict(style)
        self.update()

    def set_ci_style(self, size, stroke_w):
        self.ci_size = size
        self.ci_stroke_w = stroke_w
        self.update()

    def set_ci_pixmap(self, pixmap):
        self.ci_pixmap = pixmap
        self.update()    

    def set_ci_align(self, align):
        self.ci_align = align
        self.update()

    def set_countdowns(self, active):
        # active = list các countdown đang hiện (mỗi cái là dict: row, visible, total, alpha, last_alpha, text)
        self.cd_active = list(active)

    def align_offset(self, index, metrics, text):
        width = metrics.horizontalAdvance(text)
        if self.align_mode == 0:
            return -width / 2                    # căn giữa quanh điểm X
        return 0 if index == 0 else -width       # line 1 bắt đầu từ X, line 2 kết thúc tại X


    def set_alpha(self, index, alpha):
        self.alphas[index] = max(0.0, min(1.0, alpha))
    def set_time(self, now):
        self.now = now
        self.update()       

    def set_font_settings(self, family, size, bold, aspect, italic=False):
        self.font_family = family
        self.font_size = max(1, size)
        self.font_bold = bold
        self.font_italic = italic
        self.font_aspect = max(1, aspect)
        self.update()

    def set_styles(self, unsung, sung):
        self.unsung_fill, self.unsung_stroke, self.unsung_stroke_w = unsung
        self.sung_fill, self.sung_stroke, self.sung_stroke_w = sung
        self.update()        

    def checker_pixmap(self, rect):
        size = (rect.width(), rect.height())
        if self.checker is None or self.checker_size != size:
            pix = QPixmap(rect.width(), rect.height())
            p = QPainter(pix)
            tile = 16
            light = QColor(130, 130, 130)
            dark = QColor(95, 95, 95)
            for row in range(rect.height() // tile + 1):
                for col in range(rect.width() // tile + 1):
                    color = light if (row + col) % 2 == 0 else dark
                    p.fillRect(col * tile, row * tile, tile, tile, color)
            p.end()
            self.checker = pix
            self.checker_size = size
        return self.checker

    def set_key_color_preview(self, color):
        # color = QColor -> fill the video area with it (behind the lyrics); None -> off
        self.key_color_preview = QColor(color) if color is not None else None
        self.update()

    def set_background_preview(self, color):
        # color = QColor -> nền preview là màu đặc đó; None -> nền caro (Transparent)
        self.bg_preview_color = QColor(color) if color is not None else None
        self.update()

    def set_background_image(self, image):
        self.bg_image = image
        self.bg_scaled = None
        self.update()

    def set_logo_image(self, image):
        self.logo_image = image
        self.logo_scaled = None
        self.update()

    def draw_layer(self, painter, rect, name, image, cache_attr, transform=True):
        # Vẽ 1 lớp: vừa khung (giữ tỉ lệ), rồi áp scale X/Y, vị trí tâm X/Y và opacity
        if image is None:
            return
        scale = rect.width() / self.video_w
        t = self.layers.get(name) if transform else None
        size = image.size().scaled(rect.size(), Qt.KeepAspectRatio)
        cx, cy = rect.x() + rect.width() / 2, rect.y() + rect.height() / 2
        opacity = 1.0
        if t:
            size = QSize(max(1, round(size.width() * t["scale_x"] / 100)),
                         max(1, round(size.height() * t["scale_y"] / 100)))
            cx, cy = rect.x() + t["x"] * scale, rect.y() + t["y"] * scale
            opacity = t["opacity"] / 100
        pix = getattr(self, cache_attr)
        if pix is None or pix.size() != size:     # chỉ co lại khi ảnh hoặc kích thước đổi
            pix = QPixmap.fromImage(image.scaled(size, Qt.IgnoreAspectRatio, Qt.SmoothTransformation))
            setattr(self, cache_attr, pix)
        painter.save()
        painter.setOpacity(opacity)
        painter.drawPixmap(round(cx - size.width() / 2), round(cy - size.height() / 2), pix)
        painter.restore()

    def set_video_image(self, image, repaint=True):
        self.video_image = image
        self.video_scaled = None
        if repaint:
            self.update()

    @timed("preview.paint")
    def paintEvent(self, event):  #vẽ background transparent cho nền video
        super().paintEvent(event)
        painter = QPainter(self)
        rect = self.video_rect()
        painter.setClipRect(rect)
        if self.bg_preview_color is None:
            painter.drawPixmap(rect.x(), rect.y(), self.checker_pixmap(rect))     # Transparent: nền caro
        else:
            painter.fillRect(rect, self.bg_preview_color)                         # Black / Custom Color
        # Đang Export Video: hình từ ffmpeg vẽ nguyên khung, ẩn ảnh và logo
        live = not self.export_view
        self.draw_layer(painter, rect, "video", self.video_image, "video_scaled", transform=live)
        if live:
            self.draw_layer(painter, rect, "image", self.bg_image, "bg_scaled")
        if live:
            self.draw_layer(painter, rect, "logo", self.logo_image, "logo_scaled")
        if live and self.key_color_preview is not None:     # Key Color preview: nằm trên video, image, logo; dưới lyrics
            painter.fillRect(rect, self.key_color_preview)
        if self.record_mode:
            self.paint_record_cached(painter, rect)
        elif not self.export_view:
            self.paint_scene(painter, rect)

    def make_record_cache_key(self, rect, ratio):
        # Mọi thứ làm hình lyrics ở chế độ record thay đổi. Giống key => hình y hệt => dùng lại ảnh cũ.
        lines = []
        for index, (text, x, y) in enumerate(self.lines):
            size = self.line_style(index)["size"] if text else 0
            lines.append((text, self.alphas[index], size, tuple(self.rec_pieces[index])))
        colors = tuple(c.rgba() for c in self.rec_colors)
        return (rect.width(), rect.height(), ratio, self.video_w, self.video_h, self.rec_x,
                tuple(self.rec_y), colors, tuple(lines),
                tuple((c["row"], c["visible"], c["alpha"]) for c in self.cd_active))

    def paint_record_cached(self, painter, rect):
        ratio = self.devicePixelRatioF()
        key = self.make_record_cache_key(rect, ratio)
        if key != self.record_cache_key:
            pixmap = QPixmap(int(rect.width() * ratio), int(rect.height() * ratio))
            pixmap.setDevicePixelRatio(ratio)
            pixmap.fill(Qt.transparent)
            layer = QPainter(pixmap)
            self.paint_scene(layer, QRect(0, 0, rect.width(), rect.height()))
            layer.end()
            self.record_cache = pixmap
            self.record_cache_key = key
        painter.drawPixmap(rect.x(), rect.y(), self.record_cache)

    @timed("preview.scene")
    def paint_scene(self, painter, rect):
        # Draws the lyrics and the countdown dots inside `rect`.
        # Used by paintEvent (the preview) and by render_overlay_frame (video export),
        # so the exported video looks exactly like the preview.
        scale = rect.width() / self.video_w
        painter.setRenderHint(QPainter.Antialiasing)
        for index, (text, x, y) in enumerate(self.lines):
            if self.alphas[index] <= 0 or not text:
                continue
            st = self.line_style(index)
            font = QFont(st["font"])
            font.setPixelSize(max(1, int(st["size"] * scale)))
            font.setBold(st["bold"])
            font.setItalic(st.get("italic", False))
            font.setHintingPreference(QFont.PreferNoHinting)     # no pixel-snapping of glyph outlines
            metrics = QFontMetricsF(font)

            if self.record_mode:
                rec_font = QFont("Noto Sans")
                rec_font.setPixelSize(max(1, int(st["size"] * scale)))
                rec_font.setBold(True)
                rec_font.setHintingPreference(QFont.PreferNoHinting)
                rec_metrics = QFontMetricsF(rec_font)
                white = QColor(255, 255, 255)
                painter.save()
                painter.setOpacity(self.alphas[index])
                painter.translate(rect.x() + self.rec_x * scale, rect.y() + self.rec_y[index] * scale)
                path, outline, _ = self.line_paths(text, rec_font, scale, 2, 2)
                self.draw_styled(painter, path, outline, white, self.rec_colors[0])
                pieces = self.rec_pieces[index]
                clips = {}                               # state -> phần cần lộ ra (gom hết các từ cùng trạng thái)
                for n, (prefix, piece, state) in enumerate(pieces):
                    if state == 0:
                        continue
                    left = rec_metrics.horizontalAdvance(prefix)
                    right = rec_metrics.horizontalAdvance(prefix + piece)
                    if prefix == "":
                        left = -1000
                    if n == len(pieces) - 1:
                        right = 1000000
                    if state not in clips:
                        clips[state] = QPainterPath()
                        clips[state].setFillRule(Qt.WindingFill)
                    clips[state].addRect(QRectF(left, -1000, right - left, 2000))
                for state, clip in clips.items():        # tối đa 2 lần vẽ, dù dòng có bao nhiêu từ
                    painter.save()
                    painter.setClipPath(clip, Qt.IntersectClip)
                    self.draw_styled(painter, path, outline, white, self.rec_colors[state])
                    painter.restore()
                painter.restore()
                continue

            painter.save()
            painter.setOpacity(self.alphas[index])
            painter.translate(rect.x() + x * scale, rect.y() + y * scale)
            if self.ci_provider and self.ci_provider(self.line_rows[index]):
                ci_pix = st["ci_pixmap"]
                left = self.align_offset(index, metrics, text) * st["aspect"] / 100
                radius = st["ci_size"] * scale / 2
                border = 0 if ci_pix is not None else st["ci_stroke_w"] * scale
                gap = max(6 * scale, st["ci_size"] * scale * 0.3)
                if st.get("ci_align", 0) == 0:
                    cx = left - gap - radius - border
                else:
                    right = left + metrics.horizontalAdvance(text) * st["aspect"] / 100
                    cx = right + gap + radius + border
                cy = -(metrics.capHeight() or metrics.ascent() * 0.7) / 2
                if ci_pix is not None:
                    painter.setRenderHint(QPainter.SmoothPixmapTransform)
                    side = st["ci_size"] * scale
                    factor = min(side / ci_pix.width(), side / ci_pix.height())
                    target_w = ci_pix.width() * factor
                    target_h = ci_pix.height() * factor
                    target = QRectF(cx - target_w / 2, cy - target_h / 2, target_w, target_h)
                    painter.drawPixmap(target, ci_pix, QRectF(ci_pix.rect()))
                else:
                    painter.setPen(Qt.NoPen)
                    painter.setBrush(st["sung_stroke"])
                    painter.drawEllipse(QPointF(cx, cy), radius + border, radius + border)
                    painter.setBrush(st["sung_fill"])
                    painter.drawEllipse(QPointF(cx, cy), radius, radius)
            aspect_x = st["aspect"] / 100
            painter.translate(self.align_offset(index, metrics, text) * aspect_x, 0)
            unsung_shift = self.stroke_shift(self.unsung_stroke_angle, self.unsung_stroke_w, scale,
                                             self.unsung_shadow_x, self.unsung_shadow_y)
            sung_shift = self.stroke_shift(self.sung_stroke_angle, self.sung_stroke_w, scale,
                                           self.sung_shadow_x, self.sung_shadow_y)
            ratio = painter.device().devicePixelRatioF()
            x0, y0, unsung_pix, sung_pix = self.styled_line_pixmaps(
                text, font, scale, ratio, aspect_x,
                st["unsung_fill"], st["unsung_stroke"], self.unsung_stroke_w, unsung_shift,
                st["sung_fill"], st["sung_stroke"], self.sung_stroke_w, sung_shift,
            )
            painter.drawPixmap(QPointF(x0, y0), unsung_pix)
            end_margin = (max(self.unsung_stroke_w, self.sung_stroke_w) * scale
                          + abs(sung_shift.x()) + abs(unsung_shift.x())
                          + (font.pixelSize() * 0.25 if font.italic() else 0))
            boundary = self.wipe_boundary(index, metrics, end_margin)
            if boundary > 0:
                if self.rtl:
                    width = metrics.horizontalAdvance(text)
                    clip = QRectF((width - boundary) * aspect_x, -1000, (boundary + 1000) * aspect_x, 2000)
                else:
                    clip = QRectF(-1000, -1000, 1000 + boundary * aspect_x, 2000)
                painter.setClipRect(clip, Qt.IntersectClip)
                painter.drawPixmap(QPointF(x0, y0), sung_pix)
            painter.restore()

        self.paint_countdowns(painter, rect, scale)

    def countdown_fill(self, st, row):
        return self.style_of_row(row)["sung_fill"] if st["use_char"] else st["fill"]

    def countdown_anchor(self, line, st, rect, scale, radius, border):
        """Trả về (hàm tâm_x(i, n_slot), cy) của countdown ở line này, tính bằng pixel màn hình.
        Line 1: X, Y là toạ độ cố định (chấm đầu tiên nằm ở X).
        Line 2: bám theo câu ĐANG hiện ở ngăn 2 (câu cũ nếu nó chưa mờ, câu mới khi đã đổi), nằm ở phía trước chữ:
        Left to Right = bên trái chữ, Right to Left = bên phải chữ. X = khoảng cách tới chữ, Y = lệch so với giữa dòng chữ."""
        spacing = st["size"] * 1.5 * scale
        if line == 0:
            cy = rect.y() + st["y"] * scale
            return (lambda i, n: rect.x() + st["x"] * scale + i * spacing), cy
        text, lx, ly = self.lines[1]
        rs = self.style_of_row(self.line_rows[1])
        font = QFont(rs["font"])
        font.setPixelSize(max(1, int(rs["size"] * scale)))
        font.setBold(rs["bold"])
        font.setItalic(rs.get("italic", False))
        font.setHintingPreference(QFont.PreferNoHinting)
        metrics = QFontMetricsF(font)
        aspect_x = rs["aspect"] / 100
        left = rect.x() + lx * scale + self.align_offset(1, metrics, text) * aspect_x      # mép trái chữ
        right = left + metrics.horizontalAdvance(text) * aspect_x                           # mép phải chữ
        cy = rect.y() + ly * scale - (metrics.capHeight() or metrics.ascent() * 0.7) / 2 + st["y"] * scale
        if st["direction"] == 0:
            last_cx = left - st["x"] * scale - radius - border                              # tâm chấm ngoài cùng bên phải
            return (lambda i, n: last_cx - (n - 1 - i) * spacing), cy
        first_cx = right + st["x"] * scale + radius + border                                # tâm chấm đầu tiên bên trái
        return (lambda i, n: first_cx + i * spacing), cy

    def draw_countdown_digits(self, painter, st, scale, cx, cy, digits):
        # Vẽ chữ số `digits` nằm chính giữa chấm tại (cx, cy)
        font = QFont(st["font"])
        font.setPixelSize(max(1, int(st["font_size"] * scale)))
        font.setBold(st["bold"])
        font.setItalic(st["italic"])
        font.setHintingPreference(QFont.PreferNoHinting)
        box = QFontMetricsF(font).tightBoundingRect(digits)
        painter.setFont(font)
        painter.setPen(st["stroke"])                         # chữ số dùng màu Stroke color
        painter.drawText(QPointF(cx - box.center().x(), cy - box.center().y()), digits)

    def paint_countdowns(self, painter, rect, scale):
        for cd in self.cd_active:
            visible, total, alpha, last_alpha = cd["visible"], cd["total"], cd["alpha"], cd["last_alpha"]
            if visible <= 0 or alpha <= 0:
                continue
            row = cd["row"]
            line = row % 2                                   # row chẵn = Line 1, row lẻ = Line 2
            st = self.cd_styles[line]
            if line == 1:
                # Line 2 đi cùng câu ở ngăn 2: câu đó mờ thì countdown mờ theo, câu mới hiện thì countdown hiện chung
                if not self.lines[1][0] or self.alphas[1] <= 0:
                    continue
                alpha *= self.alphas[1]
            numbers = st["mode"] == 2
            fill = self.countdown_fill(st, row)
            radius = st["size"] * scale / 2
            border = st["stroke_w"] * scale
            center_x, cy = self.countdown_anchor(line, st, rect, scale, radius, border)
            painter.save()
            if numbers:
                # 1 hình tròn duy nhất; số đổi thẳng (không fade giữa các số), chỉ fade in lúc hiện và fade out lúc hết
                painter.setOpacity(alpha * (last_alpha if visible == 1 else 1.0))
                cx = center_x(0, 1)
                painter.setPen(Qt.NoPen)
                painter.setBrush(st["stroke"])
                painter.drawEllipse(QPointF(cx, cy), radius + border, radius + border)
                painter.setBrush(fill)
                painter.drawEllipse(QPointF(cx, cy), radius, radius)
                font = QFont(st["font"])
                font.setPixelSize(max(1, int(st["font_size"] * scale)))
                font.setBold(st["bold"])
                font.setItalic(st["italic"])
                font.setHintingPreference(QFont.PreferNoHinting)
                digits = str(visible)
                box = QFontMetricsF(font).tightBoundingRect(digits)
                painter.setFont(font)
                painter.setPen(st["stroke"])                 # chữ số dùng màu Stroke color
                painter.drawText(QPointF(cx - box.center().x(), cy - box.center().y()), digits)
                painter.restore()
                continue
            pix = st["pixmap"] if st["mode"] == 1 else None
            if pix is not None:
                painter.setRenderHint(QPainter.SmoothPixmapTransform)
                side = st["size"] * scale
                factor = min(side / pix.width(), side / pix.height())
                target_w = pix.width() * factor
                target_h = pix.height() * factor
            if st["direction"] == 0:                         # Left to Right: chấm bên trái biến mất trước
                slots = range(total - visible, total)
                vanishing = total - visible
            else:                                            # Right to Left: chấm bên phải biến mất trước
                slots = range(visible)
                vanishing = visible - 1
            for i in slots:
                dot_alpha = alpha
                if i == vanishing:                           # chấm đang biến mất
                    dot_alpha *= last_alpha
                painter.setOpacity(dot_alpha)
                cx = center_x(i, total)
                if pix is not None:
                    target = QRectF(cx - target_w / 2, cy - target_h / 2, target_w, target_h)
                    painter.drawPixmap(target, pix, QRectF(pix.rect()))
                    continue
                painter.setPen(Qt.NoPen)
                painter.setBrush(st["stroke"])
                painter.drawEllipse(QPointF(cx, cy), radius + border, radius + border)
                painter.setBrush(fill)
                painter.drawEllipse(QPointF(cx, cy), radius, radius)
                if st["mode"] == 3:                          # Countdown Numbers (Line): có số nằm trong chấm
                    number = total - i if st["direction"] == 0 else i + 1
                    self.draw_countdown_digits(painter, st, scale, cx, cy, str(number))
            painter.restore()

    def frame_key(self, background):
        # Boils down everything that changes how paint_scene looks into one tuple.
        # Two frames with the same key are pixel-identical, so the second one can reuse the first one's bytes.
        # An empty frame (nothing on screen) always gives the same key: (w, h, background, ()).
        bg = background.rgba() if background is not None else None
        parts = []
        for index, (text, x, y) in enumerate(self.lines):
            if self.alphas[index] <= 0 or not text:      # same test as paint_scene: this line is not drawn
                continue
            states = []                                  # per segment: 0 = not sung, 1 = being sung, 2 = done
            moving = None
            for prefix, seg_text, start, end in self.segments[index]:
                if self.now >= end:
                    states.append(2)
                elif self.now > start:
                    states.append(1)
                    moving = self.now                    # wipe is moving: every frame is different
                else:
                    states.append(0)
            parts.append((index, text, self.alphas[index], self.line_rows[index], tuple(states), moving))
        for cd in self.cd_active:                        # same test as paint_countdowns: this countdown is drawn
            if cd["visible"] > 0 and cd["alpha"] > 0:
                parts.append(("cd", cd["row"], cd["visible"], cd["total"], cd["alpha"], cd["last_alpha"]))
        return (self.video_w, self.video_h, bg, tuple(parts))

    def clear_frame_cache(self):
        # Call before and after an export: styles may have changed in between
        self.frame_cache_key = None
        self.frame_cache_bytes = None
        self.bg_export = None            # ảnh / logo đã co theo cỡ export
        self.logo_export = None

    def render_overlay_frame(self, background=None):
        # Draws ONE full-size frame (video_w x video_h) without the checkerboard.
        # background=None -> transparent; background=QColor -> solid color (the Key Color).
        # Returns raw RGBA bytes with straight (not premultiplied) alpha, the way ffmpeg expects.
        # If this frame looks exactly like the previous one (empty gaps, lyrics just sitting there),
        # the previous bytes are returned and nothing is drawn.
        key = self.frame_key(background)
        if key == self.frame_cache_key:
            return self.frame_cache_bytes
        image = QImage(self.video_w, self.video_h, QImage.Format_ARGB32_Premultiplied)
        image.fill(background if background is not None else Qt.transparent)
        painter = QPainter(image)
        full = QRect(0, 0, self.video_w, self.video_h)
        painter.setRenderHint(QPainter.SmoothPixmapTransform)
        self.draw_layer(painter, full, "image", self.bg_image, "bg_export")     # cùng thứ tự với preview:
        self.draw_layer(painter, full, "logo", self.logo_image, "logo_export")  # ảnh -> logo -> lyrics
        self.paint_scene(painter, full)
        painter.end()
        image = image.convertToFormat(QImage.Format_RGBA8888)
        data = bytes(image.constBits())
        self.frame_cache_key = key
        self.frame_cache_bytes = data
        return data


# ---------- Khởi động app và nạp giao diện ----------
APP_NAME = "FastKaraMaker"
APP_VERSION = "0.1.1-beta1"

app = QApplication(sys.argv)
app.setApplicationName("FastKaraMaker")
app.setDesktopFileName("io.github.TranThanhDuy1401.FastKaraMaker")
_theme_icon = QIcon.fromTheme("io.github.TranThanhDuy1401.FastKaraMaker")
if not _theme_icon.isNull():
    app.setWindowIcon(_theme_icon)

APP_DIR = Path(__file__).resolve().parent

# Windows không có icon theme như Linux: nếu chưa có icon thì lấy từ file FastKaraMaker.ico đi kèm app
_icon_file = APP_DIR / "FastKaraMaker.ico"
if app.windowIcon().isNull() and _icon_file.exists():
    app.setWindowIcon(QIcon(str(_icon_file)))

ui_path = APP_DIR / "karaoke-maker-ui.ui"

ui_file = QFile(str(ui_path))
ui_file.open(QFile.ReadOnly)

ui_loader = QUiLoader()
ui_loader.registerCustomWidget(VideoPreview)
window = ui_loader.load(ui_file)
window.setWindowTitle(APP_NAME)                 # file .ui đặt tên cửa sổ là "MainWindow", đổi lại thành tên app
print(type(window.video_preview_frame))
ui_file.close()

# Lấy các mảnh giao diện đã vẽ trong Designer
lyrics = window.lyrics_list
add_button = window.add_lyrics_button

def update_preview_resolution(*args):
    window.video_preview_frame.set_resolution(window.width_res_sbox_2.value(), window.height_res_box_2.value())

def update_line_pos(*args):
    preview = window.video_preview_frame
    preview.set_line_pos(0, window.line_1_x_box_2.value(), window.line_1_y_box_2.value())
    preview.set_line_pos(1, window.line_2_x_box_2.value(), window.line_2_y_box_2.value())

def update_font_settings(*args):
    window.video_preview_frame.set_font_settings(
        window.font_change_box.currentFont().family(),
        window.font_size_sbox.value(),
        window.bold_checkbox.isChecked(),
        window.font_aspect_sbox.value(),
        window.italic_checkbox.isChecked(),
    )

style = {
    "unsung_fill": QColor(255, 255, 255),
    "unsung_stroke": QColor(0, 0, 0),
    "sung_fill": QColor(255, 255, 0),
    "sung_stroke": QColor(0, 0, 0),
}
color_buttons = {
    "unsung_fill": window.unsung_lyrics_fill_button,
    "unsung_stroke": window.unsung_lyrics_stroke_button,
    "sung_fill": window.sung_lyrics_fill_button,
    "sung_stroke": window.sung_lyrics_stroke_button,
}

def update_styles(*args):
    window.video_preview_frame.set_styles(
        (style["unsung_fill"], style["unsung_stroke"], window.unsung_lyrics_stroke_w_sbox.value()),
        (style["sung_fill"], style["sung_stroke"], window.sung_lyrics_stroke_w_sbox.value()),
    )   

def pick_color(key):
    color = QColorDialog.getColor(style[key], window, "Choose color")
    if color.isValid():
        style[key] = color
        color_buttons[key].setStyleSheet(f"background-color: {color.name()};")
        update_styles()
        on_setting_changed()

for key, button in color_buttons.items():
    button.setStyleSheet(f"background-color: {style[key].name()};")
    button.clicked.connect(lambda checked=False, k=key: pick_color(k))

window.unsung_lyrics_stroke_w_sbox.valueChanged.connect(update_styles)
window.sung_lyrics_stroke_w_sbox.valueChanged.connect(update_styles)
update_styles()

# ---------- Advanced stroke (dùng chung cho mọi Character) ----------
stroke_fx_widgets = {          # key lưu trong file -> tên widget
    "unsung_w": "unsung_lyrics_stroke_w_sbox",
    "sung_w": "sung_lyrics_stroke_w_sbox",
    "unsung_enabled": "unsung_lyrics_adv_stroke_check",
    "unsung_angle": "unsung_lyrics_stroke_angle_sbox",
    "unsung_x": "unsung_lyrics_shadow_x_sbox",
    "unsung_y": "unsung_lyrics_shadow_y_sbox",
    "sung_enabled": "sung_lyrics_adv_stroke_check",
    "sung_angle": "sung_lyrics_stroke_angle_sbox",
    "sung_x": "sung_lyrics_shadow_x_sbox",
    "sung_y": "sung_lyrics_shadow_y_sbox",
}

def update_stroke_fx(*args):
    for side in ("unsung", "sung"):          # khoá / mở khoá các ô bên dưới checkbox
        on = getattr(window, f"{side}_lyrics_adv_stroke_check").isChecked()
        for part in ("stroke_angle", "shadow_x", "shadow_y"):
            getattr(window, f"{side}_lyrics_{part}_label").setEnabled(on)
            getattr(window, f"{side}_lyrics_{part}_sbox").setEnabled(on)

    def effective(side):                     # tắt checkbox = không có angle, không offset
        if not getattr(window, f"{side}_lyrics_adv_stroke_check").isChecked():
            return -1, 0, 0
        return (getattr(window, f"{side}_lyrics_stroke_angle_sbox").value(),
                getattr(window, f"{side}_lyrics_shadow_x_sbox").value(),
                getattr(window, f"{side}_lyrics_shadow_y_sbox").value())

    u_angle, u_x, u_y = effective("unsung")
    s_angle, s_x, s_y = effective("sung")
    window.video_preview_frame.set_stroke_angles(u_angle, s_angle)
    window.video_preview_frame.set_shadow_offsets(u_x, u_y, s_x, s_y)

def read_stroke_fx_settings():
    d = {}
    for key, name in stroke_fx_widgets.items():
        w = getattr(window, name)
        d[key] = w.isChecked() if key.endswith("enabled") else w.value()
    return d

def apply_stroke_fx_settings(d):
    for key, name in stroke_fx_widgets.items():
        if key in d:
            w = getattr(window, name)
            if key.endswith("enabled"):
                w.setChecked(bool(d[key]))
            else:
                w.setValue(d[key])
    update_stroke_fx()

for _key, _name in stroke_fx_widgets.items():
    _w = getattr(window, _name)
    (_w.toggled if _key.endswith("enabled") else _w.valueChanged).connect(update_stroke_fx)
update_stroke_fx()

# ================ nhóm xử lí unsung - sung  ^--- =====================    

window.font_change_box.currentFontChanged.connect(update_font_settings)
window.font_size_sbox.valueChanged.connect(update_font_settings)
window.bold_checkbox.toggled.connect(update_font_settings)
window.italic_checkbox.toggled.connect(update_font_settings)
window.font_aspect_sbox.valueChanged.connect(update_font_settings)

def update_rtl(*args):
    window.video_preview_frame.set_rtl(window.rtl_check_2.isChecked())

window.rtl_check_2.toggled.connect(update_rtl)
update_rtl()

update_font_settings()

for box in (window.line_1_x_box_2, window.line_1_y_box_2, window.line_2_x_box_2, window.line_2_y_box_2):
    box.valueChanged.connect(update_line_pos)
update_line_pos()

window.width_res_sbox_2.valueChanged.connect(update_preview_resolution)
window.height_res_box_2.valueChanged.connect(update_preview_resolution)
update_preview_resolution()

# ---------- Chế độ căn lề ----------
ALIGN_MARGIN = 100        # chế độ 2: cách mép trái/phải bao nhiêu px

def update_align_mode(*args):
    window.video_preview_frame.set_align_mode(window.align_mode_box.currentIndex())

def on_align_mode_changed(index):
    w = window.width_res_sbox_2.value()
    if index == 0:
        window.line_1_x_box_2.setValue(w // 2)
        window.line_2_x_box_2.setValue(w // 2)
    else:
        window.line_1_x_box_2.setValue(ALIGN_MARGIN)
        window.line_2_x_box_2.setValue(w - ALIGN_MARGIN)
    update_align_mode()

window.align_mode_box.currentIndexChanged.connect(on_align_mode_changed)
on_align_mode_changed(window.align_mode_box.currentIndex())

# ---------- Character ----------
ci_image = {"path": "", "pixmap": None}     # ảnh CI của character đang chọn
CI_LABEL_DEFAULT = window.ci_image_label.text()
characters = {}                      # tên -> dict settings
char_state = {"current": None}       # tên character đang được chỉnh

def read_char_settings():
    """Đọc settings hiện tại từ các widget trong tab Text."""
    return {
        "font": window.font_change_box.currentFont().family(),
        "size": window.font_size_sbox.value(),
        "bold": window.bold_checkbox.isChecked(),
        "italic": window.italic_checkbox.isChecked(),
        "aspect": window.font_aspect_sbox.value(),
        "unsung_fill": style["unsung_fill"].name(),
        "unsung_stroke": style["unsung_stroke"].name(),
        "sung_fill": style["sung_fill"].name(),
        "sung_stroke": style["sung_stroke"].name(),
        "ci_type": window.ci_type_box.currentIndex(),
        "ci_size": window.ci_size_sbox.value(),
        "ci_stroke": window.ci_stroke_sbox.value(),
        "ci_image": ci_image["path"],
        "ci_align": window.ci_alignment_box.currentIndex(),
    }

def _apply_char_settings(d):
    """Đổ settings của một character ngược lại vào các widget."""
    d = {**read_char_settings(), "italic": False, **d}    # key nào thiếu thì giữ giá trị hiện tại
    window.font_change_box.setCurrentFont(QFont(d["font"]))
    window.font_size_sbox.setValue(d["size"])
    window.bold_checkbox.setChecked(d["bold"])
    window.italic_checkbox.setChecked(d["italic"])
    window.font_aspect_sbox.setValue(d["aspect"])
    for key in color_buttons:
        style[key] = QColor(d[key])
        color_buttons[key].setStyleSheet(f"background-color: {style[key].name()};")
    window.ci_type_box.setCurrentIndex(d["ci_type"])
    window.ci_size_sbox.setValue(d["ci_size"])
    window.ci_stroke_sbox.setValue(d["ci_stroke"])
    window.ci_alignment_box.setCurrentIndex(d["ci_align"])
    set_ci_image(d["ci_image"])
    update_font_settings()
    update_styles()
    update_ci_type()
    update_ci_style()

def apply_char_settings(d):
    was = settings_hist["applying"]
    settings_hist["applying"] = True          # bật cờ: đang nạp, đừng ghi undo
    try:
        _apply_char_settings(d)
    finally:
        settings_hist["applying"] = was       # trả cờ về như cũ, kể cả khi có lỗi

def store_current_character():
    """Cất settings đang hiện trên widget vào character đang chọn."""
    name = char_state["current"]
    if name in characters:
        characters[name] = read_char_settings()

def init_characters():
    """Reset về đúng 1 character, dùng settings đang hiện trên widget."""
    box = window.character_box
    characters.clear()
    characters["Character 1"] = read_char_settings()
    box.blockSignals(True)
    box.clear()
    box.addItem("Character 1")
    box.setCurrentIndex(0)
    box.blockSignals(False)
    char_state["current"] = "Character 1"

def on_character_changed(index):
    name = window.character_box.itemText(index)
    if name and name in characters and name != char_state["current"]:
        store_current_character()            # cất character cũ trước khi đổi
        char_state["current"] = name
        apply_char_settings(characters[name])
        sync_settings_baseline()

def add_character():
    name, ok = QInputDialog.getText(window, "New character", "Character name:")
    name = name.strip()
    if not ok or not name:
        return
    if name in characters:
        QMessageBox.information(window, "Character", f'"{name}" already exists.')
        return
    store_current_character()
    characters[name] = read_char_settings()  # character mới copy settings đang chọn
    box = window.character_box
    box.blockSignals(True)
    box.addItem(name)
    box.setCurrentIndex(box.count() - 1)
    box.blockSignals(False)
    char_state["current"] = name
    sync_settings_baseline()

def rename_character():
    old = char_state["current"]
    name, ok = QInputDialog.getText(window, "Rename character", "New name:", text=old)
    name = name.strip()
    if not ok or not name or name == old:
        return
    if name in characters:
        QMessageBox.information(window, "Character", f'"{name}" already exists.')
        return
    store_current_character()
    characters[name] = characters.pop(old)
    box = window.character_box
    box.blockSignals(True)
    box.setItemText(box.currentIndex(), name)
    box.blockSignals(False)
    char_state["current"] = name

    for r in range(window.lyrics_list.count()):          # đổi tên trên các dòng lyrics
        item = window.lyrics_list.item(r)
        if item.data(CHAR_ROLE) == old:
            item.setData(CHAR_ROLE, name)
    window.lyrics_list.viewport().update()
    refresh_preview_text()

def delete_character():
    box = window.character_box
    if box.count() <= 1:
        QMessageBox.information(window, "Character", "You need at least one character.")
        return
    name = char_state["current"]
    answer = QMessageBox.question(window, "Delete character", f'Delete "{name}"?')
    if answer != QMessageBox.Yes:
        return
    removed_index = box.currentIndex()
    del characters[name]
    box.blockSignals(True)
    box.removeItem(removed_index)
    box.setCurrentIndex(min(removed_index, box.count() - 1))
    box.blockSignals(False)
    char_state["current"] = box.currentText()
    apply_char_settings(characters[char_state["current"]])
    sync_settings_baseline()

def characters_to_list():
    """Dùng khi lưu project. Giữ đúng thứ tự trong combo box."""
    box = window.character_box
    store_current_character()
    return [{"name": box.itemText(i), "settings": characters[box.itemText(i)]}
            for i in range(box.count())]

def load_characters(items, current):
    """Dùng khi mở project. items = None nếu là project cũ chưa có character."""
    box = window.character_box
    if not items:
        init_characters()
        return
    characters.clear()
    box.blockSignals(True)
    box.clear()
    for item in items:
        characters[item["name"]] = item["settings"]
        box.addItem(item["name"])
    box.setCurrentIndex(max(0, box.findText(current)))
    box.blockSignals(False)
    char_state["current"] = box.currentText()
    apply_char_settings(characters[char_state["current"]])

window.character_box.currentIndexChanged.connect(on_character_changed)
window.add_character_button.clicked.connect(add_character)
window.rename_char_button.clicked.connect(rename_character)
window.del_char_button.clicked.connect(delete_character)
init_characters()
CHAR_ROLE = Qt.UserRole + 1     # ngăn dữ liệu chứa tên character của dòng
SIGNAL_ROLE = Qt.UserRole + 2   # ngăn dữ liệu: dòng này có countdown signal không (True/False)
CI_ROLE = Qt.UserRole + 3       # ngăn dữ liệu: dòng này có Character Indicator không (True/False)
REC_RAW_ROLE = Qt.UserRole + 4  # ngăn dữ liệu: lời gốc lúc record (chỉ có khi lời đã sửa không còn khớp số chữ/âm tiết đã record)
SIGNAL_COL_WIDTH = 40           # độ rộng cột Signal (pixel)
CHAR_COL_WIDTH = 80             # độ rộng cột Character (pixel)

class LyricDelegate(QStyledItemDelegate):
    def paint(self, painter, option, index):
        opt = QStyleOptionViewItem(option)
        self.initStyleOption(opt, index)
        lyric_text = opt.text
        opt.text = ""
        widget = opt.widget
        widget.style().drawControl(QStyle.CE_ItemViewItem, opt, painter, widget)

        char_name = index.data(CHAR_ROLE) or ""
        if option.state & QStyle.State_Selected:
            color = opt.palette.highlightedText().color()
        else:
            color = opt.palette.text().color()
        painter.setPen(color)

        rect = opt.rect
        signal_end = rect.left() + SIGNAL_COL_WIDTH
        char_end = signal_end + CHAR_COL_WIDTH
        char_rect = rect.adjusted(SIGNAL_COL_WIDTH + 6, 0, 0, 0)
        char_rect.setWidth(CHAR_COL_WIDTH - 12)
        lyric_rect = rect.adjusted(SIGNAL_COL_WIDTH + CHAR_COL_WIDTH + 6, 0, 0, 0)

        has_signal = bool(index.data(SIGNAL_ROLE))
        has_ci = bool(index.data(CI_ROLE))

        if has_signal:
            painter.save()
            painter.setRenderHint(QPainter.Antialiasing)
            painter.setPen(Qt.NoPen)
            painter.setBrush(QColor(230, 60, 60))
            dot_x = rect.left() + (10 if has_ci else SIGNAL_COL_WIDTH / 2)
            painter.drawEllipse(QPointF(dot_x, rect.center().y()), 4, 4)
            painter.restore()

        if has_ci:
            ci_rect = QRect(rect.left() + (18 if has_signal else 0), rect.top(),
                            SIGNAL_COL_WIDTH - (18 if has_signal else 0), rect.height())
            painter.drawText(ci_rect, Qt.AlignCenter, "CI")

        fm = opt.fontMetrics
        char_name = fm.elidedText(char_name, Qt.ElideRight, char_rect.width())
        painter.drawText(char_rect, Qt.AlignVCenter | Qt.AlignLeft, char_name)
        painter.drawText(lyric_rect, Qt.AlignVCenter | Qt.AlignLeft, lyric_text)

        painter.drawLine(signal_end, rect.top(), signal_end, rect.bottom())
        painter.drawLine(char_end, rect.top(), char_end, rect.bottom())


window.lyrics_list.setItemDelegate(LyricDelegate(window.lyrics_list))

header = QWidget()
header_layout = QHBoxLayout(header)
header_layout.setContentsMargins(0, 0, 0, 0)
header_layout.setSpacing(0)

signal_header = QLabel("Signal")
signal_header.setFixedWidth(SIGNAL_COL_WIDTH)
signal_header.setToolTip("Countdown signal")
char_header = QLabel("Character")
char_header.setFixedWidth(CHAR_COL_WIDTH)
lyric_header = QLabel("Lyrics")
header_layout.addWidget(signal_header)
header_layout.addWidget(char_header)
header_layout.addWidget(lyric_header)

window.lyrics_panel.layout().insertWidget(0, header)

# ---------- Các hàm "làm việc gì" ----------
def make_item(raw):                                    #nhóm xử lí dấu "/" tách âm tiết
    item = QListWidgetItem(raw.replace("/", ""))
    item.setData(Qt.UserRole, raw)
    return item

def raw_text(item):
    return item.data(Qt.UserRole)

def item_meta(item):
    """Character + Signal + Character Indicator của 1 dòng, để lưu vào file / snapshot undo."""
    return {"char": item.data(CHAR_ROLE) or "",
            "signal": bool(item.data(SIGNAL_ROLE)),
            "ci": bool(item.data(CI_ROLE)),
            "rec_raw": item.data(REC_RAW_ROLE) or ""}

def apply_item_meta(item, meta):
    if not meta:
        return
    item.setData(CHAR_ROLE, meta.get("char", ""))
    item.setData(SIGNAL_ROLE, bool(meta.get("signal", False)))
    item.setData(CI_ROLE, bool(meta.get("ci", False)))
    item.setData(REC_RAW_ROLE, meta.get("rec_raw") or None)

def lyrics_meta_list():
    return [item_meta(lyrics.item(r)) for r in range(lyrics.count())]

def fill_lyrics(lines, metas=None):
    """Nạp lại toàn bộ lyrics (kèm Character/Signal nếu có)."""
    metas = metas or []
    lyrics.clear()
    for n, line in enumerate(lines):
        item = make_item(line)
        if n < len(metas):
            apply_item_meta(item, metas[n])
        lyrics.addItem(item)
    lyrics.viewport().update()
    refresh_preview_text()

def line_units(raw):
    units = []
    for word in raw.split():
        parts = [p for p in word.split("/") if p]
        for k, part in enumerate(parts):
            units.append((part, k == len(parts) - 1))
    return units    


def row_units(row, n_blocks):
    """Các (chữ/âm tiết, hết từ?) của dòng, nếu khớp với số block đã record. Không khớp -> None."""
    item = lyrics.item(row)
    for raw in (raw_text(item), item.data(REC_RAW_ROLE)):
        if raw:
            units = line_units(raw)
            if len(units) == n_blocks:
                return units
    return None

def sync_blocks_to_text(row, old_raw):
    """Sau khi sửa lời 1 dòng đã record: chữ trong các block đổi theo lời mới (giữ nguyên thời gian).
    - Khớp số chữ/âm tiết (hoặc record theo "Line by line", 1 block = cả dòng): block lấy chữ mới.
    - Lời mới ngắn hơn: các block dư ở cuối bị xoá.
    - Lời mới dài hơn: để y chang line cũ (chữ, số block, cách chia từ), nhớ lời cũ để còn chia từ đúng."""
    item = lyrics.item(row)
    row_blocks = sorted((b for b in blocks if b[3] == row), key=lambda b: b[1])
    if not row_blocks:
        item.setData(REC_RAW_ROLE, None)
        return
    new_raw = raw_text(item)
    if len(row_blocks) == 1 and row_blocks[0][0] == old_raw.replace("/", ""):    # record "Line by line"
        row_blocks[0][0] = new_raw.replace("/", "")
        item.setData(REC_RAW_ROLE, None)
        return
    units = line_units(new_raw)
    n = len(row_blocks)
    partial_ok = n < len(units) == len(line_units(old_raw))      # record thiếu chữ, nhưng dòng vẫn đủ số chữ/âm tiết như cũ
    if len(units) == n or partial_ok:
        for block, (part, _) in zip(row_blocks, units):
            block[0] = part
        item.setData(REC_RAW_ROLE, None)
    elif len(units) < n:
        # Lời mới ngắn hơn: chữ dư ở cuối bị xoá khỏi timeline luôn (các chữ còn lại giữ nguyên thời gian)
        for block, (part, _) in zip(row_blocks, units):
            block[0] = part
        drop = {id(b) for b in row_blocks[len(units):]}
        blocks[:] = [b for b in blocks if id(b) not in drop]
        timeline.selected = set()
        item.setData(REC_RAW_ROLE, None)
    elif not item.data(REC_RAW_ROLE):                            # lời mới dài hơn: giữ y chang line cũ
        item.setData(REC_RAW_ROLE, old_raw)

def edit_selected(item=None):                    #hộp thoại chỉnh lời
    items = window.lyrics_list.selectedItems()
    if not items:
        return
    rows = sorted(window.lyrics_list.row(i) for i in items)
    old_text = "\n".join(raw_text(window.lyrics_list.item(r)) for r in rows)
    new_text, ok = QInputDialog.getMultiLineText(window, "Edit lyrics","Edit the song lyrics here. Each line will be separated, alternating between line 1 and line 2.\nUse '/' to separate the syllables of a word.", old_text)
    if not ok:
        return
    push_undo()
    new_lines = [line for line in new_text.split("\n") if line.strip()]
    same_place = rows == list(range(rows[0], rows[0] + len(rows)))
    if not (same_place and len(new_lines) == len(rows)):
        remap_blocks(rows, len(new_lines))
    old_metas = [item_meta(window.lyrics_list.item(r)) for r in rows]
    old_raws = [raw_text(window.lyrics_list.item(r)) for r in rows]
    keep_meta = len(new_lines) == len(rows)       # số dòng không đổi thì giữ Character/Signal
    for r in reversed(rows):
        window.lyrics_list.takeItem(r)
    for n, line in enumerate(new_lines):
        item = make_item(line)
        if keep_meta:
            apply_item_meta(item, old_metas[n])
        window.lyrics_list.insertItem(rows[0] + n, item)
    if same_place and len(new_lines) == len(rows):      # blocks còn nguyên: cho chữ của chúng đổi theo lời mới
        for n, old_raw in enumerate(old_raws):
            sync_blocks_to_text(rows[0] + n, old_raw)
        refresh_preview_text()
    timeline.update()


def remap_blocks(old_rows, new_count): #sửa lỗi khi chỉnh lời không thể undo-redo ổn
    first = old_rows[0]
    gone = set(old_rows)
    kept = []
    for b in blocks:
        row = b[3]
        if row in gone:
            continue
        shift = sum(1 for r in old_rows if r < row)
        b[3] = row - shift + (new_count if row > first else 0)
        kept.append(b)
    blocks[:] = kept
    timeline.selected = set()

def delete_selected():               #xoá lời đang chọn
    items = window.lyrics_list.selectedItems()
    if not items:
        return
    answer = QMessageBox.question(window, "Confirm Delete", f"Delete {len(items)} selected lines?")
    if answer != QMessageBox.Yes:
        return
    push_undo()
    rows = sorted(window.lyrics_list.row(i) for i in items)
    for item in items:
        window.lyrics_list.takeItem(window.lyrics_list.row(item))
    remap_blocks(rows, 0)
    timeline.update()

def set_character(name):
    rows = sorted(window.lyrics_list.row(i) for i in window.lyrics_list.selectedItems())
    item = window.lyrics_list.item(rows[0])
    if (item.data(CHAR_ROLE) or "") == name:
        return
    push_undo()
    item.setData(CHAR_ROLE, name)
    window.lyrics_list.viewport().update()
    refresh_preview_text()

def toggle_signal():
    rows = sorted(window.lyrics_list.row(i) for i in window.lyrics_list.selectedItems())
    item = window.lyrics_list.item(rows[0])
    push_undo()
    item.setData(SIGNAL_ROLE, not item.data(SIGNAL_ROLE))
    window.lyrics_list.viewport().update()
    refresh_preview_text()

def toggle_ci():
    rows = sorted(window.lyrics_list.row(i) for i in window.lyrics_list.selectedItems())
    new_value = not window.lyrics_list.item(rows[0]).data(CI_ROLE)   # dựa vào dòng đầu tiên
    push_undo()
    for r in rows:
        window.lyrics_list.item(r).setData(CI_ROLE, new_value)
    window.lyrics_list.viewport().update()
    refresh_preview_text()

def row_character(row):
    while row >= 0:
        item = window.lyrics_list.item(row)
        if item is not None and item.data(CHAR_ROLE):
            return item.data(CHAR_ROLE)
        row -= 1
    return window.character_box.itemText(0)

def style_for_row(row):
    name = row_character(row)
    if name == char_state["current"]:
        return None
    return characters.get(name)

window.video_preview_frame.style_provider = style_for_row        



def show_menu(pos):                                #hiện menu khi click vào 1 hoặc nhiều lời
    if not window.lyrics_list.selectedItems():
        return
    menu = QMenu(window.lyrics_list)
    edit_action = menu.addAction("Edit")
    delete_action = menu.addAction("Delete")

    char_menu = menu.addMenu("Set character")
    char_actions = {}
    box = window.character_box
    for i in range(box.count()):
        name = box.itemText(i)
        char_actions[char_menu.addAction(name)] = name
    char_menu.addSeparator()
    clear_action = char_menu.addAction("(No character)")

    rows = sorted(window.lyrics_list.row(i) for i in window.lyrics_list.selectedItems())
    marked = window.lyrics_list.item(rows[0]).data(SIGNAL_ROLE)
    signal_action = menu.addAction("Remove countdown signal here" if marked else "Set countdown signal here")
    ci_marked = window.lyrics_list.item(rows[0]).data(CI_ROLE)
    ci_action = menu.addAction("Remove character indicator here" if ci_marked else "Add character indicator here")

    chosen = menu.exec(window.lyrics_list.mapToGlobal(pos))
    if chosen == edit_action:
        edit_selected()
    elif chosen == delete_action:
        delete_selected()
    elif chosen == clear_action:
        set_character("")
    elif chosen in char_actions:
        set_character(char_actions[chosen])
    elif chosen == signal_action:
        toggle_signal()
    elif chosen == ci_action:
        toggle_ci()

def update_add_button(*args):
    add_button.setVisible(lyrics.count() == 0)

def add_lyrics():
    text, ok = QInputDialog.getMultiLineText(window, "Add lyrics", "Enter the song lyrics here. Each line will be separated, alternating between line 1 and line 2.\nUse '/' to separate the syllables of a word.")
    if ok and text.strip():
        push_undo()
        for line in text.splitlines():
            if line.strip():
                lyrics.addItem(make_item(line))      #xoá line nếu ng dùng để trống

# ---------- Nối sự kiện với hàm ----------
window.lyrics_list.itemDoubleClicked.connect(edit_selected)

# Nhóm các phím đã đặt
QShortcut(QKeySequence("F2"), window.lyrics_list).activated.connect(edit_selected)
delete_key = QShortcut(QKeySequence("Delete"), window.lyrics_list)
delete_key.setContext(Qt.WidgetShortcut)
delete_key.activated.connect(delete_selected)



window.lyrics_list.setContextMenuPolicy(Qt.CustomContextMenu)
window.lyrics_list.customContextMenuRequested.connect(show_menu)

add_button.clicked.connect(add_lyrics)
lyrics.model().rowsInserted.connect(update_add_button)
lyrics.model().rowsRemoved.connect(update_add_button)
lyrics.model().modelReset.connect(update_add_button)
update_add_button()


# ---------- Nhóm Player ----------
player = QMediaPlayer()
audio_output = QAudioOutput()
player.setAudioOutput(audio_output)

chosen_audio_track = {"index": 0}      # video có nhiều audio track: số thứ tự track đang dùng (0 = track đầu)
audio_track_pending = {"ask": False, "restore": None}   # ask: hỏi chọn track khi load xong | restore: số track cần khôi phục (mở project)

def load_music(path):
    chosen_audio_track["index"] = 0                  # nhạc mới -> về track đầu
    audio_track_pending["ask"] = False
    audio_track_pending["restore"] = None
    player.setSource(QUrl.fromLocalFile(path))
    loader.start(path)
    window.statusBar().showMessage(f"Loaded: {path}")

def open_music():
    path, _ = QFileDialog.getOpenFileName(window, "Open music file", "", "Audio (*.mp3 *.wav *.flac *.ogg *.m4a)")
    if not path:
        return
    load_music(path)

window.open_music_button.clicked.connect(open_music)
window.play_music_button.clicked.connect(player.play)
window.pause_music_button.clicked.connect(player.pause)

# ---------- File > Import ----------
VIDEO_FILTER = "Video (*.mp4 *.mkv *.mov *.avi *.webm *.m4v *.flv *.wmv *.ts *.mpg *.mpeg);;All files (*)"

video_player = QMediaPlayer()
video_audio = QAudioOutput()
video_audio.setVolume(0)                 # video chạy câm, nhạc đã có `player` lo
video_player.setAudioOutput(video_audio) # có audio output giả để đồng hồ chạy ổn định
video_sink = QVideoSink()
video_player.setVideoSink(video_sink)

last_video_seek = {"t": 0.0}
last_video_state_change = {"t": 0.0}     # lúc nhạc vừa play/pause (để video không bị seek giật ngay sau đó)
RESYNC_MS = 100                          # lệch dưới mức này thì KHÔNG seek lại khi play/pause (seek làm decoder flush -> khựng)

def seek_video(ms):
    _vseeks[0] += 1
    last_video_seek["t"] = time.perf_counter()
    video_player.setPosition(ms)

@timed("video_frame")
def on_video_frame(frame):
    image = frame.toImage().copy()
    # Đang phát: chỉ lưu frame, để timer 30Hz (frame_tick) vẽ luôn thể. Không gọi update() riêng cho mỗi frame video,
    # nếu không preview bị vẽ lại từ 2 nguồn lệch pha (~50 lần/giây, mỗi lần vẽ lyrics tốn ~10ms).
    # Đang pause/tua: không có tick nên phải vẽ ngay.
    playing = player.playbackState() == QMediaPlayer.PlayingState
    window.video_preview_frame.set_video_image(None if image.isNull() else image, repaint=not playing)

video_sink.videoFrameChanged.connect(on_video_frame)
video_player.errorOccurred.connect(
    lambda error, text: QTimer.singleShot(0, lambda: QMessageBox.warning(window, "Import video", f"Can't play this video:\n{text}")))

def video_held_for_recording():
    """True = đang record và người dùng chọn cho video đứng yên."""
    return rec["on"] and pause_video_when_recording

def sync_video_state(state):
    if video_player.source().isEmpty():
        return
    last_video_state_change["t"] = time.perf_counter()
    off = abs(video_player.position() - player.position())
    if state == QMediaPlayer.PlayingState and not video_held_for_recording():
        if off > RESYNC_MS:                  # lệch ít thì play luôn, không seek (lúc pause video đã được giữ sát nhạc rồi)
            seek_video(player.position())
        video_player.play()
    else:
        video_player.pause()                 # video đứng ngay frame đang hiện, không nhảy sang frame khác
        if off > RESYNC_MS:
            seek_video(player.position())

def sync_video_position(ms):
    if video_player.source().isEmpty() or video_held_for_recording():
        return
    drift = abs(video_player.position() - ms)
    if player.playbackState() == QMediaPlayer.PlayingState:
        # đang phát: để video tự chạy, chỉ kéo lại khi lệch nhiều VÀ đã quá 1s kể từ lần seek trước
        if drift > 400 and time.perf_counter() - last_video_seek["t"] > 1.0:
            seek_video(ms)
    else:
        # ngay sau khi pause/play: nới ngưỡng để không seek nhích 1 frame; lúc khác (tua, nhích từng frame) vẫn 20ms
        settling = time.perf_counter() - last_video_state_change["t"] < 0.3
        if drift > (80 if settling else 20):
            seek_video(ms)

def finish_video_load():
    video_player.setPlaybackRate(player.playbackRate())
    sync_video_state(player.playbackState())

video_init_pending = {"on": False}

def on_video_status(status):
    # Chỉ khởi tạo 1 lần cho mỗi video vừa import. Trước đây mỗi lần seek Qt lại báo LoadedMedia
    # -> finish_video_load -> seek -> LoadedMedia ... lặp vô tận (hàng nghìn seek/giây), video không kịp phát.
    if status == QMediaPlayer.LoadedMedia and video_init_pending["on"]:
        video_init_pending["on"] = False
        QTimer.singleShot(0, finish_video_load)

player.playbackStateChanged.connect(sync_video_state)
player.positionChanged.connect(sync_video_position)
player.playbackRateChanged.connect(video_player.setPlaybackRate)
video_player.mediaStatusChanged.connect(on_video_status)

def ask_audio_choice():
    """Hỏi dùng audio nào. Trả về "current", "video", "file", hoặc None nếu người dùng bấm Cancel."""
    box = QMessageBox(window)
    box.setWindowTitle("Import video")
    box.setText("Which audio do you want to use for this project?")
    keep_button = box.addButton("Use current audio track", QMessageBox.ActionRole)
    video_button = box.addButton("Use audio track from video", QMessageBox.ActionRole)
    file_button = box.addButton("Use another audio track file", QMessageBox.ActionRole)
    box.addButton(QMessageBox.Cancel)
    has_music = not player.source().isEmpty()
    keep_button.setEnabled(has_music)                # chưa có nhạc thì không có "current audio" để giữ
    box.setDefaultButton(keep_button if has_music else video_button)
    box.exec()
    clicked = box.clickedButton()
    if clicked == keep_button:
        return "current"
    if clicked == video_button:
        return "video"
    if clicked == file_button:
        return "file"
    return None

def audio_track_name(i, track):
    name = f"Track {i + 1}"
    title = track.stringValue(QMediaMetaData.Key.Title)
    if title:
        name += f" - {title}"
    try:
        lang = track.value(QMediaMetaData.Key.Language)
        if lang and lang != QLocale.Language.AnyLanguage:
            name += f" ({QLocale.languageToString(lang)})"
    except Exception:
        pass                                         # không đọc được ngôn ngữ thì thôi, vẫn có "Track N"
    return name

def choose_audio_track():
    tracks = player.audioTracks()
    if not tracks:
        QMessageBox.information(window, "Import video", "This video has no audio track.")
        return
    index = 0
    if len(tracks) > 1:
        names = [audio_track_name(i, t) for i, t in enumerate(tracks)]
        name, ok = QInputDialog.getItem(window, "Audio track",
                                        "This video has several audio tracks. Choose one:", names, 0, False)
        if ok:
            index = names.index(name)
    apply_audio_track(index)

def apply_audio_track(index):
    """Phát track số `index` và vẽ lại waveform đúng track đó."""
    if index >= len(player.audioTracks()):
        index = 0                                    # project lưu số track không còn tồn tại -> track đầu
    player.setActiveAudioTrack(index)
    chosen_audio_track["index"] = index
    if index > 0:                                    # track 0: waveform load sẵn từ lúc load_music rồi
        loader.start_track(player.source().toLocalFile(), index)

def on_music_status(status):
    if status != QMediaPlayer.LoadedMedia:
        return
    if audio_track_pending["ask"]:
        audio_track_pending["ask"] = False
        QTimer.singleShot(0, choose_audio_track)     # đợi 1 nhịp rồi mới mở hộp thoại, đừng mở ngay trong signal
    elif audio_track_pending["restore"] is not None:
        index = audio_track_pending["restore"]
        audio_track_pending["restore"] = None
        QTimer.singleShot(0, lambda: apply_audio_track(index))

player.mediaStatusChanged.connect(on_music_status)

def load_video(path):
    """Nạp video vào preview (không hỏi gì). import_video và mở project đều dùng hàm này."""
    video_init_pending["on"] = True
    video_player.setSource(QUrl.fromLocalFile(path))
    frame_timer.setInterval(1)
    window.statusBar().showMessage(f"Imported video: {path}")

def import_video():
    path, _ = QFileDialog.getOpenFileName(window, "Import video file", "", VIDEO_FILTER)
    if not path:
        return
    choice = ask_audio_choice()
    if choice is None:                               # Cancel = không import video luôn
        return
    push_media_undo()                                # ghi 1 bước undo trước khi video/nhạc bị đổi
    load_video(path)
    if choice == "video":
        load_music(path)                             # lấy file video làm nguồn nhạc
        audio_track_pending["ask"] = True            # load xong sẽ tự hỏi chọn track (nếu có nhiều track)
    elif choice == "file":
        open_music()

def remove_video():
    if video_player.source().isEmpty():
        return
    video_init_pending["on"] = False
    audio_was_video = player.source() == video_player.source()   # nhạc đang là chính file video này?
    video_player.stop()
    video_player.setSource(QUrl())                       # gỡ video: nguồn rỗng thì các hàm sync tự bỏ qua
    window.video_preview_frame.set_video_image(None)     # preview về lại nền caro
    frame_timer.setInterval(16)                          # hết video: UI lại 60Hz như cũ
    if audio_was_video:                                  # nhạc lấy từ video thì gỡ luôn
        player.stop()
        player.setSource(QUrl())
        loader.reset()
        chosen_audio_track["index"] = 0
        audio_track_pending["ask"] = False
        audio_track_pending["restore"] = None
        timeline.update()
        window.statusBar().showMessage("Removed video file and its audio")
    else:
        window.statusBar().showMessage("Removed video file")

def remove_video_with_undo():
    """Nút menu Remove Video File: ghi 1 bước undo rồi mới gỡ video."""
    if video_player.source().isEmpty():
        return
    push_media_undo()
    remove_video()

# ---------- Ảnh nền ----------
IMAGE_FILTER = "Images (*.png *.jpg *.jpeg *.bmp *.gif *.webp);;All files (*)"
background = {"path": ""}                # "" = không có ảnh nền

def set_background(path):
    """Đặt ảnh nền theo path ("" = gỡ). Trả về False nếu không mở được ảnh."""
    image = None
    if path:
        reader = QImageReader(path)
        reader.setAutoTransform(True)    # ảnh chụp điện thoại: xoay đúng chiều theo EXIF
        image = reader.read()
        if image.isNull():
            return False
    background["path"] = path
    window.video_preview_frame.set_background_image(image)
    remove_image_action.setEnabled(bool(path))
    update_layer_tabs()
    return True

logo = {"path": ""}

def set_logo(path):
    """Giống set_background nhưng cho ảnh logo."""
    image = None
    if path:
        reader = QImageReader(path)
        reader.setAutoTransform(True)
        image = reader.read()
        if image.isNull():
            return False
    logo["path"] = path
    window.video_preview_frame.set_logo_image(image)
    remove_logo_action.setEnabled(bool(path))
    update_layer_tabs()
    return True

def import_logo():
    path, _ = QFileDialog.getOpenFileName(window, "Import logo image file", "", IMAGE_FILTER)
    if not path or path == logo["path"]:
        return
    before_change = media_state()
    if not set_logo(path):
        QMessageBox.warning(window, "Import logo image", "Can't open this image.")
        return
    push_media_undo(before_change)
    window.statusBar().showMessage(f"Imported logo image: {path}")

def remove_logo_with_undo():
    if not logo["path"]:
        return
    push_media_undo()
    set_logo("")
    window.statusBar().showMessage("Removed logo image file")

def import_image():
    path, _ = QFileDialog.getOpenFileName(window, "Import image file", "", IMAGE_FILTER)
    if not path or path == background["path"]:
        return
    before_change = media_state()
    if not set_background(path):
        QMessageBox.warning(window, "Import image", "Can't open this image.")
        return
    push_media_undo(before_change)       # chỉ ghi undo khi ảnh mở được
    window.statusBar().showMessage(f"Imported image: {path}")

def remove_image_with_undo():
    if not background["path"]:
        return
    push_media_undo()
    set_background("")
    window.statusBar().showMessage("Removed image file")

import_menu = QMenu("Import", window)
import_music_action = import_menu.addAction("Import Music File")
import_video_action = import_menu.addAction("Import Video File")
import_image_action = import_menu.addAction("Import Image File")
import_logo_action = import_menu.addAction("Import Logo Image File")
remove_video_action = import_menu.addAction("Remove Video File")
remove_video_action.setEnabled(False)                    # mờ cho tới khi có video
remove_image_action = import_menu.addAction("Remove Image File")
remove_image_action.setEnabled(False)                    # mờ cho tới khi có ảnh
remove_logo_action = import_menu.addAction("Remove Logo Image File")
remove_logo_action.setEnabled(False)
video_player.sourceChanged.connect(
    lambda *_: remove_video_action.setEnabled(not video_player.source().isEmpty()))
window.menuFile.insertMenu(window.export_action.menuAction(), import_menu)

import_music_action.triggered.connect(open_music)
import_video_action.triggered.connect(import_video)
remove_video_action.triggered.connect(remove_video_with_undo)
import_image_action.triggered.connect(import_image)
remove_image_action.triggered.connect(remove_image_with_undo)
import_logo_action.triggered.connect(import_logo)
remove_logo_action.triggered.connect(remove_logo_with_undo)

# ---------- Menu About ----------
def show_about():
    dialog = QDialog(window)                        # cửa sổ nhỏ, nằm trên cửa sổ chính
    dialog.setWindowTitle(f"About {APP_NAME}")
    dialog.setMinimumWidth(380)                     # hộp không được hẹp hơn 380 px
    layout = QVBoxLayout(dialog)                    # xếp các thứ từ trên xuống dưới

    logo_pixmap = QPixmap(str(APP_DIR / "about-logo.png"))   # file ảnh nằm cạnh main.py, giống file .ui
    if not logo_pixmap.isNull():                    # chỉ hiện logo khi đọc được ảnh (không có thì bỏ qua, app vẫn chạy)
        logo_pixmap = logo_pixmap.scaled(96, 96, Qt.KeepAspectRatio, Qt.SmoothTransformation)
        logo_label = QLabel()
        logo_label.setPixmap(logo_pixmap)
        logo_label.setAlignment(Qt.AlignCenter)
        layout.addWidget(logo_label)

    name_label = QLabel(APP_NAME)
    name_font = name_label.font()                   # lấy font đang dùng...
    name_font.setPointSize(20)                      # ...làm to lên 20...
    name_font.setBold(True)                         # ...và in đậm
    name_label.setFont(name_font)                   # gắn font mới trở lại cho dòng chữ
    name_label.setAlignment(Qt.AlignCenter)         # căn giữa

    version_label = QLabel(f"Version {APP_VERSION}")
    version_label.setAlignment(Qt.AlignCenter)

    description_label = QLabel("A tool for making karaoke lyrics timing and subtitle files")
    description_label.setAlignment(Qt.AlignCenter)
    description_label.setWordWrap(True)             # chữ dài quá thì tự xuống dòng

    author_label = QLabel("Author: Trần Thanh Duy")
    author_label.setAlignment(Qt.AlignCenter)

    license_label = QLabel("License: GPL-3.0-or-later")
    license_label.setAlignment(Qt.AlignCenter)

    ffmpeg_label = QLabel("Uses FFmpeg (ffmpeg.org), licensed under the GPL")
    ffmpeg_label.setAlignment(Qt.AlignCenter)
    ffmpeg_label.setWordWrap(True)                  # chữ dài quá thì tự xuống dòng

    icon_credit_label = QLabel(
        'Music note icon by PianistHere, '
        '<a href="https://creativecommons.org/licenses/by-sa/4.0/">CC BY-SA 4.0</a>, recolored. '
        'Source: <a href="https://commons.wikimedia.org/wiki/File:8thNote.svg">Wikimedia Commons</a>')
    icon_credit_label.setTextFormat(Qt.RichText)     # cho phép dùng thẻ <a> để làm link
    icon_credit_label.setOpenExternalLinks(True)     # bấm vào link thì mở bằng trình duyệt
    icon_credit_label.setAlignment(Qt.AlignCenter)
    icon_credit_label.setWordWrap(True)

    layout.addWidget(name_label)
    layout.addWidget(version_label)
    layout.addSpacing(10)                           # chừa một khoảng trống 10 px
    layout.addWidget(description_label)
    layout.addSpacing(10)
    layout.addWidget(author_label)
    layout.addSpacing(10)
    layout.addWidget(license_label)
    layout.addWidget(ffmpeg_label)
    layout.addWidget(icon_credit_label)
    dialog.exec()                                   # hiện lên và chờ người dùng đóng lại

about_menu = window.menuBar().addMenu("About")      # thêm menu "About" vào cuối thanh menu (sau Edit)
about_action = about_menu.addAction(f"About {APP_NAME}")
about_action.triggered.connect(show_about)          # bấm vào thì gọi hàm show_about

# ---------- Check for updates ----------
RELEASES_API = "https://api.github.com/repos/TranThanhDuy1401/FastKaraMaker/releases"

def parse_version(text):
    """Đổi chuỗi như "v0.1.1-beta2" thành thứ so sánh được. Không hiểu thì trả về None."""
    match = re.match(r"(\d+(?:\.\d+)*)(?:[-.~]?([A-Za-z]+)[-.]?(\d*))?", text.strip().lstrip("vV"))
    if not match:
        return None
    numbers = tuple(int(part) for part in match.group(1).split("."))
    numbers = numbers + (0,) * (3 - len(numbers))        # "0.1" thành (0, 1, 0)
    if match.group(2):                                   # có chữ như beta/rc: bản thử, nhỏ hơn bản chính thức
        pre = (0, int(match.group(3) or 0))
    else:                                                # không có chữ: bản chính thức
        pre = (1, 0)
    return (numbers, pre)

network_manager = QNetworkAccessManager(window)          # một "người đưa thư" dùng chung để gọi mạng

def check_for_updates(silent=False):
    # silent=True (tự kiểm tra lúc mở app): lỗi hay không có bản mới thì im lặng, chỉ báo khi CÓ bản mới
    check_updates_action.setEnabled(False)               # xám mục menu đi, tránh bấm liên tục
    request = QNetworkRequest(QUrl(RELEASES_API))
    request.setRawHeader(b"User-Agent", b"FastKaraMaker")             # GitHub bắt buộc phải có dòng này
    request.setRawHeader(b"Accept", b"application/vnd.github+json")
    request.setTransferTimeout(10000)                    # quá 10 giây không có trả lời thì coi là lỗi
    request.setAttribute(QNetworkRequest.RedirectPolicyAttribute, QNetworkRequest.NoLessSafeRedirectPolicy)
    reply = network_manager.get(request)                 # gửi đi rồi quay lại làm việc khác, không chờ
    reply.finished.connect(lambda: handle_update_reply(reply, silent))   # có trả lời (hoặc lỗi) thì gọi hàm này

def handle_update_reply(reply, silent):
    check_updates_action.setEnabled(True)
    failed = reply.error() != QNetworkReply.NoError
    error_text = reply.errorString()
    if reply.attribute(QNetworkRequest.HttpStatusCodeAttribute) in (403, 429):    # GitHub giới hạn số lần hỏi (60 lần/giờ cho mỗi địa chỉ mạng)
        error_text = "GitHub is limiting requests from your network right now. Please try again later."
    data = bytes(reply.readAll())
    reply.deleteLater()                                  # trả bộ nhớ lại cho Qt

    releases = None
    if not failed:
        try:
            releases = json.loads(data.decode("utf-8"))
        except ValueError:
            pass
    if not isinstance(releases, list):                   # lỗi mạng, hoặc GitHub trả về thứ lạ
        if not silent:
            QMessageBox.warning(window, "Check for updates", f"Couldn't check for updates.\n{error_text if failed else 'Unexpected answer from GitHub.'}")
        return

    current = parse_version(APP_VERSION)
    current_is_beta = current is not None and current[1][0] == 0
    newest = None                                        # (version, release) cao nhất tìm được
    for release in releases:
        if not isinstance(release, dict) or release.get("draft"):
            continue
        if release.get("prerelease") and not current_is_beta:     # đang dùng bản chính thức thì bỏ qua bản thử
            continue
        version = parse_version(str(release.get("tag_name", "")))
        if version and (newest is None or version > newest[0]):
            newest = (version, release)

    if current is None or newest is None or newest[0] <= current:
        if not silent:
            QMessageBox.information(window, "Check for updates", f"You're up to date.\nVersion {APP_VERSION}")
        return

    release = newest[1]
    box = QMessageBox(window)
    box.setIcon(QMessageBox.Information)
    box.setWindowTitle("Check for updates")
    box.setText(f"A new version is available: {release.get('tag_name')}")
    box.setInformativeText(f"You are using version {APP_VERSION}.")
    download_button = box.addButton("Open download page", QMessageBox.AcceptRole)
    box.addButton("Later", QMessageBox.RejectRole)
    box.exec()
    page = str(release.get("html_url", ""))
    if box.clickedButton() == download_button and page.startswith("https://github.com/"):
        QDesktopServices.openUrl(QUrl(page))             # mở bằng trình duyệt mặc định

check_updates_action = about_menu.addAction("Check for updates")    # nằm ngay dưới "About FastKaraMaker"
check_updates_action.triggered.connect(lambda: check_for_updates())

def toggle_play(): # Hàm cho phím cách, Play-Pause
    if player.playbackState() == QMediaPlayer.PlayingState:
        player.pause()
    else:
        player.play()
space_shortcut = QShortcut(QKeySequence("Space"), window)      # shortcut cho phím cách, Play-Pause
space_shortcut.activated.connect(toggle_play) 

# ---------- Tốc độ phát ----------
SPEEDS = [0.1, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0]

def change_speed(index):                               #đổi tốc độ theo mốc trên thanh
    rate = SPEEDS[index]
    player.setPlaybackRate(rate)
    window.speed_label.setText(f"Speed: {rate:g}x")

window.speed_slider.valueChanged.connect(change_speed)
change_speed(window.speed_slider.value())              #đồng bộ nhãn và tốc độ lúc mở app








# ---------- Timeline (3 làn) ----------
class TimelineView(QWidget):
    LABEL_WIDTH = 70
    music_icon_cache = {}
    PEAKS_PER_SECOND = 100
    EDGE_ZONE = 60
    MIN_BLOCK = 0.02
    SCROLL_PIXELS = 30
    EDGE_GRAB = 6
    RULER_HEIGHT = 27
    RULER_STEPS = [0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600]
    seek_requested = Signal(float)
    zoom_requested = Signal(int, float)
    edge_drag_started = Signal()
    open_music_requested = Signal()
    step_requested = Signal(int)          # -1 = lùi 1 frame, +1 = tiến 1 frame

    def keyPressEvent(self, event):       # mũi tên trái/phải khi đang focus timeline: nhích playhead 1 frame
        if (event.key() in (Qt.Key_Left, Qt.Key_Right)
                and not (event.modifiers() & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier))):
            self.step_requested.emit(-1 if event.key() == Qt.Key_Left else 1)
            event.accept()
            return
        super().keyPressEvent(event)

    def __init__(self):   # hàm xử lí playhead time
        super().__init__()
        self.setFocusPolicy(Qt.ClickFocus)
        self.setMouseTracking(True)
        self.view_start = 0.0
        self.pixels_per_second = 100
        self.position = 0.0
        self.dragging = False
        self.duration = 0.0
        self.peaks = []
        self.peaks_left = []
        self.peaks_right = []
        self.wave_tile_cache = {}
        self.wave_tile_width = 512
        self.blocks = []
        self.selected = set()
        self.select_origin = None
        self.select_rect = None
        self.music_hover = False

        self.drag_edge = None                  # nhóm xử lí kéo mép của word
        self.drag_low = 0.0
        self.drag_high = 0.0
        self.drag_moved = False

        self.wheel_accum = 0                   # xử lí zoom timeline
        self.zoom_level = 100
        

        self.mouse_x = 0.0                     # nhóm xử lí khi user kéo playhead qua mép trái phải
        self.scroll_timer = QTimer(self)
        self.scroll_timer.setInterval(30)
        self.scroll_timer.timeout.connect(self.auto_scroll)
        self.follow_mode = "approach_center" # xử lí khi user kéo qua bên trái (không qua giữa ngay)

    def time_to_x(self, seconds):  #các hàm xử lí cách hành xử của playhead trong timeline
        return self.LABEL_WIDTH + (seconds - self.view_start) * self.pixels_per_second


    def x_to_time(self, x): 
        return self.view_start + (x - self.LABEL_WIDTH) / self.pixels_per_second

    def seek_to_x(self, x):                                             #nhóm xử lí zoom timeline
        x = min(max(x, self.LABEL_WIDTH), self.width())
        seconds = max(0.0, self.x_to_time(x))
        if self.duration > 0:
            seconds = min(seconds, self.duration)
        self.position = seconds
        self.update()
        self.seek_requested.emit(seconds)

    def refresh_zoom(self):
        if self.duration <= 0:
            self.pixels_per_second = self.zoom_level or 100
            return
        fit = max((self.width() - self.LABEL_WIDTH) / self.duration, 0.01)
        if self.zoom_level is None:
            self.pixels_per_second = fit
        else:
            self.pixels_per_second = max(self.zoom_level, fit)

    def set_zoom(self, level, anchor_x=None):
        if anchor_x is None:
            anchor_x = self.LABEL_WIDTH + (self.width() - self.LABEL_WIDTH) / 2
        anchor_time = self.x_to_time(anchor_x)
        self.zoom_level = level
        self.refresh_zoom()
        self.view_start = anchor_time - (anchor_x - self.LABEL_WIDTH) / self.pixels_per_second
        self.follow_mode = "approach_center"
        self.update_view()

    def wheelEvent(self, event):
        if not (event.modifiers() & Qt.ControlModifier):
            event.ignore()
            return
        self.wheel_accum += event.angleDelta().y()
        if abs(self.wheel_accum) >= 120:
            step = 1 if self.wheel_accum > 0 else -1
            self.wheel_accum = 0
            self.zoom_requested.emit(step, event.position().x())
        event.accept()    

    def lane_height(self):
        return (self.height() - self.RULER_HEIGHT) // 3

    def lane_top(self, lane):
        return self.RULER_HEIGHT + lane * self.lane_height()

    def music_label_rect(self):
        return QRect(0, self.lane_top(2), self.LABEL_WIDTH, self.lane_height())

    def leaveEvent(self, event):
        if self.music_hover:
            self.music_hover = False
            self.update()
        super().leaveEvent(event)

    def edge_at(self, pos):
        if pos.x() < self.LABEL_WIDTH:
            return None
        lane_h = self.lane_height()
        best = None
        best_dist = self.EDGE_GRAB + 1
        for index, block in enumerate(self.blocks):
            lane = block[3] % 2
            top = self.lane_top(lane)
            if not (top <= pos.y() < top + lane_h):
                continue
            for which, t in (("start", block[1]), ("end", block[2])):
                x = self.time_to_x(t)
                if x < self.LABEL_WIDTH:
                    continue
                dist = abs(pos.x() - x)
                if which == "end" and pos.x() > x:
                    dist += 0.5
                elif which == "start" and pos.x() < x:
                    dist += 0.5
                if dist <= best_dist:
                    best = (index, which)
                    best_dist = dist
        return best


    def edge_limits(self, index, which):  #limit của mép word
        block = self.blocks[index]
        lane = block[3] % 2
        prev_end = 0.0
        next_start = self.duration if self.duration > 0 else float("inf")
        for i, other in enumerate(self.blocks):
            if i == index or other[3] % 2 != lane:
                continue
            if other[2] <= block[1]:
                prev_end = max(prev_end, other[2])
            elif other[1] >= block[2]:
                next_start = min(next_start, other[1])
        if which == "start":
            return prev_end, block[2] - self.MIN_BLOCK
        return block[1] + self.MIN_BLOCK, next_start



    def mousePressEvent(self, event):
        self.setFocus()
        x = event.position().x()

        if event.button() == Qt.LeftButton and self.music_label_rect().contains(event.position().toPoint()):
            self.music_hover = False
            self.update()
            self.open_music_requested.emit()
            return

        if event.button() != Qt.LeftButton or x < self.LABEL_WIDTH:
            return

        edge = self.edge_at(event.position())
        if edge is not None:
            self.drag_edge = edge
            self.drag_moved = False
            self.drag_low, self.drag_high = self.edge_limits(*edge)
            return    

        lanes_top = self.RULER_HEIGHT
        lanes_bottom = self.RULER_HEIGHT + 2 * self.lane_height()
        if lanes_top <= event.position().y() < lanes_bottom:
            self.select_origin = event.position()
            self.select_rect = None
            return

        center_x = self.LABEL_WIDTH + (
            self.width() - self.LABEL_WIDTH
        ) / 2

        self.follow_mode = "free_right" if x > center_x else "approach_center"
        self.dragging = True
        self.mouse_x = x
        self.scroll_timer.start()
        self.seek_to_x(self.mouse_x)

    def mouseMoveEvent(self, event):
        hover = self.music_label_rect().contains(event.position().toPoint())
        if hover != self.music_hover:
            self.music_hover = hover
            self.update()

        if self.select_origin is not None:
            pos = event.position()
            if (self.select_rect is None
                    and abs(pos.x() - self.select_origin.x()) < 4
                    and abs(pos.y() - self.select_origin.y()) < 4):
                return
            self.select_rect = QRectF(self.select_origin, pos).normalized()
            self.update_selection()
            self.update()
        elif self.drag_edge is not None:
            if not self.drag_moved:
                self.drag_moved = True
                self.edge_drag_started.emit()
            index, which = self.drag_edge
            t = self.x_to_time(event.position().x())
            t = min(max(t, self.drag_low), self.drag_high)
            self.blocks[index][1 if which == "start" else 2] = t
            self.update()
        elif self.dragging:
            self.mouse_x = event.position().x()

            center_x = self.LABEL_WIDTH + (
                self.width() - self.LABEL_WIDTH
            ) / 2

            self.follow_mode = "free_right" if self.mouse_x > center_x else "approach_center"
            self.seek_to_x(self.mouse_x)
        elif self.edge_at(event.position()) is not None:
            self.setCursor(Qt.SizeHorCursor)
        elif hover:
            self.setCursor(Qt.PointingHandCursor)
        else:
            self.unsetCursor()

    def update_selection(self):
        lane_h = self.lane_height()
        self.selected = set()
        for index, (text, start, end, row) in enumerate(self.blocks):
            x1 = self.time_to_x(start)
            x2 = self.time_to_x(end)
            block_rect = QRectF(x1, self.lane_top(row % 2), x2 - x1, lane_h)
            if self.select_rect.intersects(block_rect):
                self.selected.add(index)

    def mouseReleaseEvent(self, event):
        if self.select_origin is not None:
            if self.select_rect is None:
                self.selected = set()
                self.seek_to_x(event.position().x())
            self.select_origin = None
            self.select_rect = None
            self.update()
        self.drag_edge = None
        self.dragging = False
        self.scroll_timer.stop()
        self.update_view()

    def auto_scroll(self):
        left_edge = self.LABEL_WIDTH + self.EDGE_ZONE
        right_edge = self.width() - self.EDGE_ZONE
        if self.mouse_x < left_edge:
            depth = (left_edge - self.mouse_x) / self.EDGE_ZONE
            direction = -1
        elif self.mouse_x > right_edge:
            depth = (self.mouse_x - right_edge) / self.EDGE_ZONE
            direction = 1
        else:
            return
        depth = min(depth, 2.0)
        shift = direction * depth * self.SCROLL_PIXELS / self.pixels_per_second
        max_start = max(0.0, self.duration - self.visible_seconds())
        new_start = min(max(self.view_start + shift, 0.0), max_start)
        if new_start == self.view_start:
            return
        self.view_start = new_start
        self.seek_to_x(self.mouse_x)    

    def visible_seconds(self):
        return (self.width() - self.LABEL_WIDTH) / self.pixels_per_second

    def update_view(self):
        visible = self.visible_seconds()
        max_start = max(0.0, self.duration - visible)

        if self.follow_mode == "center":
            self.view_start = self.position - visible / 2

        self.view_start = min(
            max(self.view_start, 0.0),
            max_start
        )

        self.update()
    
    
    
    def set_position(self, seconds):
        if self.dragging:
            return

        self.position = seconds

        x = self.time_to_x(self.position)

        center_x = self.LABEL_WIDTH + (
            self.width() - self.LABEL_WIDTH
        ) / 2

        right_edge = self.width()
        left_x = self.LABEL_WIDTH + self.EDGE_ZONE

        if self.follow_mode == "free_right":
            if x >= right_edge:
                self.view_start = self.position
                self.follow_mode = "approach_center"

        elif self.follow_mode == "approach_center":
            if x >= center_x:
                self.follow_mode = "center"

        self.update_view()


    def jump_to_playhead_if_hidden(self):
        x = self.time_to_x(self.position)
        if x < self.LABEL_WIDTH or x > self.width():
            self.follow_mode = "center"
            self.update_view()

    def set_duration(self, seconds):
        self.duration = seconds
        self.refresh_zoom()
        self.update_view()

    def set_peaks(self, peaks):
        self.peaks = peaks
        self.update()

    def set_stereo_peaks(self, left, right):                  # hàm cho audio waveform Stereo
        self.peaks_left = left
        self.peaks_right = right
        if not left:
            self.wave_tile_cache.clear()
        self.update()

    def waveform_tile(self, tile_idx, lane_h, half_lane, mid_left, mid_right, half, ratio, pen_color):
        tile_w = self.wave_tile_width
        pps = self.pixels_per_second
        tile_t_end = ((tile_idx + 1) * tile_w) / pps
        tile_peak_end = min(len(self.peaks_left), int(tile_t_end * self.PEAKS_PER_SECOND) + 2)
        key = (tile_idx, round(pps, 4), lane_h, round(ratio, 3), pen_color.rgba(), tile_peak_end)
        pix = self.wave_tile_cache.get(key)
        if pix is not None:
            return pix

        pix = QPixmap(max(1, math.ceil(tile_w * ratio)), max(1, math.ceil(lane_h * ratio)))
        pix.setDevicePixelRatio(ratio)
        pix.fill(Qt.transparent)
        p = QPainter(pix)
        p.setPen(pen_color)
        base_x = tile_idx * tile_w
        peaks_l = self.peaks_left
        peaks_r = self.peaks_right
        n_peaks = len(peaks_l)
        peaks_per_sec = self.PEAKS_PER_SECOND
        inv_pps = 1.0 / pps
        for px_local in range(tile_w):
            t = (base_x + px_local) * inv_pps
            i = int(t * peaks_per_sec)
            if 0 <= i < n_peaks:
                j = max(i + 1, int((t + inv_pps) * peaks_per_sec))
                hl = int(max(peaks_l[i:j]) * half)
                hr = int(max(peaks_r[i:j]) * half)
                p.drawLine(px_local, mid_left - hl, px_local, mid_left + hl)
                p.drawLine(px_local, mid_right - hr, px_local, mid_right + hr)
        p.end()

        if len(self.wave_tile_cache) >= 32:
            self.wave_tile_cache.pop(next(iter(self.wave_tile_cache)))
        self.wave_tile_cache[key] = pix
        return pix

    def set_blocks(self, blocks):
        self.blocks = blocks
        self.update()    

    def resizeEvent(self, event):
        super().resizeEvent(event)
        self.refresh_zoom()
        self.update_view()     

 # =============================================       
    def ruler_step(self):
        for step in self.RULER_STEPS:
            if step * self.pixels_per_second >= 90:
                return step
        return self.RULER_STEPS[-1]

    def ruler_text(self, seconds, step):
        seconds = round(seconds, 2)
        minutes = int(seconds // 60)
        secs = seconds - minutes * 60
        if step >= 1:
            return f"{minutes}:{int(secs):02d}"
        return f"{minutes}:{secs:04.1f}"

    def draw_ruler(self, painter, palette, text_color):
        w = self.width()
        painter.fillRect(0, 0, w, self.RULER_HEIGHT, palette.color(QPalette.ColorRole.Window))
        painter.setPen(palette.color(QPalette.ColorRole.Mid))
        painter.drawLine(0, self.RULER_HEIGHT - 1, w, self.RULER_HEIGHT - 1)

        step = self.ruler_step()
        minor = step / 5
        first = int(self.view_start / minor)
        last = int(self.x_to_time(w) / minor) + 1

        painter.save()
        painter.setClipRect(self.LABEL_WIDTH, 0, w - self.LABEL_WIDTH, self.RULER_HEIGHT)
        painter.setPen(text_color)
        for n in range(first, last + 1):
            t = n * minor
            if self.duration > 0 and t > self.duration:
                break
            x = int(self.time_to_x(t))
            if n % 5 == 0:
                painter.drawLine(x, 2, x, self.RULER_HEIGHT)
                painter.drawText(x + 3, 0, 80, 14, Qt.AlignLeft | Qt.AlignVCenter, self.ruler_text(t, step))
            else:
                painter.drawLine(x, self.RULER_HEIGHT - 6, x, self.RULER_HEIGHT)
        painter.restore()

    def draw_gaps(self, painter, palette, lane_h):                          #vẽ khoảng trống giữa các từ bị chỉnh sửa Start-End
        base = palette.color(QPalette.ColorRole.Base) 
        alt = palette.color(QPalette.ColorRole.AlternateBase)
        darkest = base if base.lightness() < alt.lightness() else alt
        gap_color = darkest.darker(150)

        by_row = {}
        for block in self.blocks:
            by_row.setdefault(block[3], []).append(block)

        for row, row_blocks in by_row.items():
            row_blocks.sort(key=lambda b: b[1])
            for left, right in zip(row_blocks, row_blocks[1:]):
                if right[1] <= left[2]:
                    continue
                x1 = max(self.time_to_x(left[2]), self.LABEL_WIDTH)
                x2 = self.time_to_x(right[1])
                if x2 <= self.LABEL_WIDTH or x1 >= self.width():
                    continue
                rect = QRectF(x1, self.lane_top(row % 2) + 2, x2 - x1, lane_h - 4)
                painter.fillRect(rect, gap_color)


    @timed("timeline.paint")
    def paintEvent(self, event): # Nhóm vẽ chữ và biểu tượng trong timeline
        painter = QPainter(self)

        w = self.width()
        lane_h = self.lane_height()
        names = ["Line 1", "Line 2", ""]

        palette = self.palette()
        text_color = palette.color(QPalette.ColorRole.Text)

        icon_color = palette.color(QPalette.ColorRole.Base) if self.music_hover else text_color

        # SVG nốt nhạc đôi
        music_svg = f"""
        <svg xmlns="http://www.w3.org/2000/svg"
     version="1.0" width="90" height="90"
     viewBox="0 0 90 90">

    <path fill="{icon_color.name()}"
    d="M 23.7,87.9 C 18.1,82.8 21.2,74.7 30.4,69.9 C 33.5,68.4 35.8,67.7 39.8,67.8 C 42.3,67.9 45.1,69.3 45.1,69.3 C 45.1,51.2 45.0,17.0 45.0,0.2 C 46.0,0.2 46.7,0.1 48.1,0.1 C 48.1,1.1 48.1,1.9 48.1,2.7 C 48.1,3.6 48.1,4.1 48.2,4.7 C 49.2,11.0 50.6,13.5 57.6,21.2 C 66.5,31.1 69.1,37.0 69.1,44.9 C 69.0,52.3 62.5,68.1 61.1,67.5 C 63.1,61.9 65.9,55.9 66.6,50.9 C 67.5,44.8 65.0,36.2 61.0,31.7 C 57.8,27.9 50.2,24.6 48.1,24.6 C 48.1,24.6 48.0,61.0 48.0,74.8 C 48.0,77.1 45.9,81.2 44.7,82.6 C 39.2,89.2 28.5,92.2 23.7,87.9 z"/>
    </svg>
    """

        music_icon = TimelineView.music_icon_cache.get(icon_color.name())    # chỉ parse SVG 1 lần cho mỗi màu
        if music_icon is None:
            music_icon = QSvgRenderer(QByteArray(music_svg.encode("utf-8")))
            TimelineView.music_icon_cache[icon_color.name()] = music_icon

        for i, name in enumerate(names):
            top = self.lane_top(i)

            color = (
                palette.color(QPalette.ColorRole.Base)
                if i % 2 == 0
                else palette.color(QPalette.ColorRole.AlternateBase)
            )

            painter.fillRect(0, top, w, lane_h, color)
            painter.setPen(text_color)

            if i < 2:
                painter.drawText(
                    0, top,
                    self.LABEL_WIDTH, lane_h,
                    Qt.AlignmentFlag.AlignCenter, name
                )
            else:
                # Vẽ SVG nốt nhạc
                if self.music_hover:
                    painter.fillRect(0, top, self.LABEL_WIDTH, lane_h, text_color)
                icon_size = 32
                music_icon.render(
                    painter,
                    QRectF(
                        (self.LABEL_WIDTH - icon_size) / 2,
                        top + (lane_h - icon_size) / 2,
                        icon_size,
                        icon_size
    )
)


        self.draw_ruler(painter, palette, text_color)
        self.draw_gaps(painter, palette, lane_h)
        for index, (text, start, end, row) in enumerate(self.blocks):
            full_x1 = self.time_to_x(start)
            x2 = self.time_to_x(end)
            if x2 < self.LABEL_WIDTH or full_x1 > w:
                continue
            x1 = max(full_x1, self.LABEL_WIDTH)
            lane = row % 2
            rect = QRectF(x1, self.lane_top(lane) + 2, max(x2 - x1, 2), lane_h - 4)
            text_rect = QRectF(full_x1, self.lane_top(lane) + 2, max(x2 - full_x1, 2), lane_h - 4)
            fill = palette.color(QPalette.ColorRole.Highlight)
            if index in self.selected:
                fill = fill.lighter(160)
            painter.fillRect(rect, fill)
            if index in self.selected:
                painter.setPen(QPen(text_color, 2))
            else:
                painter.setPen(fill.darker(160))
            painter.drawRect(rect)
            painter.save()
            painter.setClipRect(rect)
            painter.setPen(palette.color(QPalette.ColorRole.HighlightedText))
            painter.drawText(text_rect, Qt.AlignmentFlag.AlignCenter, text)
            painter.restore()

        if self.select_rect is not None:
            painter.fillRect(self.select_rect, QColor(255, 255, 255, 50))
            painter.setPen(QPen(text_color, 1, Qt.DashLine))
            painter.drawRect(self.select_rect)

        if self.peaks_left and w > self.LABEL_WIDTH:
            lane2_top = self.lane_top(2)
            half_lane = lane_h // 2
            mid_left = half_lane // 2
            mid_right = half_lane + half_lane // 2
            half = half_lane // 2 - 2
            pen_color = palette.color(QPalette.ColorRole.Highlight)
            ratio = self.devicePixelRatioF()
            tile_w = self.wave_tile_width
            scroll_px = self.view_start * self.pixels_per_second
            first_tile = max(0, int(scroll_px // tile_w))
            last_tile = int((scroll_px + (w - self.LABEL_WIDTH)) // tile_w)
            painter.save()
            painter.setClipRect(self.LABEL_WIDTH, lane2_top, w - self.LABEL_WIDTH, lane_h)
            for tile_idx in range(first_tile, last_tile + 1):
                tile_pix = self.waveform_tile(
                    tile_idx, lane_h, half_lane, mid_left, mid_right, half, ratio, pen_color)
                x_screen = tile_idx * tile_w - scroll_px + self.LABEL_WIDTH
                painter.drawPixmap(QPointF(x_screen, lane2_top), tile_pix)
            painter.restore()

        painter.setPen(palette.color(QPalette.ColorRole.Mid))
        painter.drawLine(self.LABEL_WIDTH, 0, self.LABEL_WIDTH, self.height())

        x = self.time_to_x(self.position)             # vẽ thanh playhead đỏ
        if x >= self.LABEL_WIDTH:
            red = QColor("#e53935")
            painter.setPen(red)
            painter.drawLine(int(x), 0, int(x), self.height())
            painter.setRenderHint(QPainter.Antialiasing)
            painter.setPen(Qt.NoPen)
            painter.setBrush(red)
            painter.drawPolygon(QPolygonF([QPointF(x - 7, 0), QPointF(x + 7, 0), QPointF(x, 12)]))


timeline = TimelineView()
timeline_layout = QVBoxLayout(window.timeline_view)
timeline_layout.setContentsMargins(0, 0, 0, 0)
timeline_layout.addWidget(timeline)


#player.positionChanged.connect(lambda ms: timeline.set_position(ms / 1000)) # kết nối playhead time với bộ phát nhạc
player.durationChanged.connect(lambda ms: timeline.set_duration(ms / 1000))
timeline.seek_requested.connect(lambda s: player.setPosition(int(s * 1000)))
timeline.open_music_requested.connect(open_music)

# ---------- Zoom timeline ----------
ZOOM_LEVELS = [None, 5, 10, 20, 30, 50, 75, 100, 150, 200, 300, 400]   # None = vừa khít cả bài

def apply_zoom(index, anchor_x=None):
    index = min(max(index, 0), len(ZOOM_LEVELS) - 1)
    timeline.set_zoom(ZOOM_LEVELS[index], anchor_x)
    window.zoom_slider.blockSignals(True)
    window.zoom_slider.setValue(index)
    window.zoom_slider.blockSignals(False)

def zoom_step(step, anchor_x=None):
    apply_zoom(window.zoom_slider.value() + step, anchor_x)

window.zoom_slider.setRange(0, len(ZOOM_LEVELS) - 1)
window.zoom_slider.setValue(ZOOM_LEVELS.index(100))
window.zoom_slider.valueChanged.connect(apply_zoom)
timeline.zoom_requested.connect(zoom_step)
QShortcut(QKeySequence("Ctrl++"), window).activated.connect(lambda: zoom_step(1))
QShortcut(QKeySequence("Ctrl+="), window).activated.connect(lambda: zoom_step(1))
QShortcut(QKeySequence("Ctrl+-"), window).activated.connect(lambda: zoom_step(-1))

# ---------- Record Mode ----------
rec = {"on": False, "units": [], "index": 0, "live": None, "live_last": False, "holding": False, "cleared": set()}
record_key = "Space"
theme_mode = "Automatic"
pause_video_when_recording = False     # Preferences: True = video đứng yên khi đang record
flash_record_button = True              # Preferences: True = nút record nhấp nháy khi đang record, False = đỏ đứng yên
auto_check_updates = bool(app_settings.get("auto_check_updates", False))   # Preferences: True = tự kiểm tra bản mới khi mở app (đọc từ settings.json, mặc định tắt)
blocks = []
timeline.set_blocks(blocks)

def is_last_of_line(index):
    units = rec["units"]
    return index == len(units) - 1 or units[index + 1][0] != units[index][0]

def grow_live_block(ms):
    live = rec["live"]
    if live is not None:
        live[2] = ms / 1000
        timeline.update()
#player.positionChanged.connect(grow_live_block)



def build_units(mode):
    units = []
    for row in range(lyrics.count()):
        if mode == "Line by line":
            units.append((row, lyrics.item(row).text(), True))
        else:
            for text, ends_word in line_units(raw_text(lyrics.item(row))):
                units.append((row, text, ends_word))
    return units




def show_current():
    row, text, _ = rec["units"][rec["index"]]
    lyrics.setCurrentRow(row)
    window.statusBar().showMessage(f"Recording - hold {record_key} for: {text}")  

def start_recording():
    if lyrics.count() == 0 or player.source().isEmpty():
        QMessageBox.information(window, "Record", "Add lyrics and open a music file first.")
        return
    mode, ok = QInputDialog.getItem(window, "Record mode", f"Hold {record_key} to time lyrics. You can change this in Edit > Preferences.\nChoose a mode:", ["Line by line", "Word by word"], 1, False)
    if not ok:
        return
    rows = sorted(lyrics.row(i) for i in lyrics.selectedItems())
    start_row = rows[0] if rows else 0
    units = [u for u in build_units(mode) if u[0] >= start_row]
    if not units:
        return
    push_undo()
    timeline.selected = set()
    rec["units"] = units
    rec["index"] = 0
    rec["live"] = None
    rec["holding"] = False
    rec["cleared"] = set()
    rec["on"] = True
    rec["shown"] = None
    window.video_preview_frame.set_record_mode(True)
    update_record_button()
    space_shortcut.setEnabled(False)
    show_current()
    sync_video_state(player.playbackState())     # nhạc đang phát sẵn thì video cũng phải dừng ngay
    player.play()

def stop_recording():
    if rec["live"] is not None:
        rec["live"][2] = current_time()
        rec["live"] = None
    rec["on"] = False
    window.video_preview_frame.set_record_mode(False)
    update_record_button()
    rec["holding"] = False
    space_shortcut.setEnabled(True)
    player.pause()
    window.statusBar().showMessage(f"Recording stopped: {len(blocks)} blocks")

def space_down():
    if rec["holding"]:
        return
    now = current_time()
    if rec["live"] is not None:
        rec["live"][2] = now
    row, text, _ = rec["units"][rec["index"]]
    if row not in rec["cleared"]:
        blocks[:] = [b for b in blocks if b[3] != row]
        rec["cleared"].add(row)
        if row < lyrics.count():
            lyrics.item(row).setData(REC_RAW_ROLE, None)     # record lại: lời hiện tại là chuẩn
    block = [text, now, now, row]
    blocks.append(block)
    rec["live"] = block
    rec["live_last"] = is_last_of_line(rec["index"])
    rec["holding"] = True
    rec["index"] += 1
    if not rec["live_last"]:
        show_current()
    timeline.update()

def space_up():
    if not rec["holding"]:
        return
    rec["holding"] = False
    if not rec["live_last"]:
        return
    rec["live"][2] = current_time()
    rec["live"] = None
    timeline.update()
    if rec["index"] >= len(rec["units"]):
        stop_recording()
    else:
        show_current()




class SpaceFilter(QObject):
    def eventFilter(self, obj, event):
        if not rec["on"]:
            return False
        if event.type() not in (QEvent.KeyPress, QEvent.KeyRelease):
            return False
        if event.key() in (Qt.Key_Left, Qt.Key_Right):
            if event.type() == QEvent.KeyPress and not event.isAutoRepeat():
                stop_recording()
            return True
        if QKeySequence(event.key()).toString() != record_key:
            return False
        if not event.isAutoRepeat():
            if event.type() == QEvent.KeyPress:
                space_down()
            else:
                space_up()
        return True

space_filter = SpaceFilter()
app.installEventFilter(space_filter)

def toggle_record():
    if rec["on"]:
        stop_recording()
    else:
        start_recording()

window.record_button.clicked.connect(toggle_record)
QShortcut(QKeySequence("R"), window).activated.connect(toggle_record)

class KeyButton(QPushButton):
    def __init__(self, key):
        super().__init__(key)
        self.key = key
        self.waiting = False
        self.clicked.connect(self.start_waiting)

    def start_waiting(self):
        self.waiting = True
        self.setText("Press a key...")

    def keyPressEvent(self, event):
        if not self.waiting:
            super().keyPressEvent(event)
            return
        key = event.key()
        if key in (Qt.Key_Shift, Qt.Key_Control, Qt.Key_Alt, Qt.Key_Meta):
            return
        self.waiting = False
        if key != Qt.Key_Escape:
            self.key = QKeySequence(key).toString()
        self.setText(self.key)

def apply_theme(mode):
    hints = app.styleHints()
    if mode == "Light":
        hints.setColorScheme(Qt.ColorScheme.Light)
    elif mode == "Dark":
        hints.setColorScheme(Qt.ColorScheme.Dark)
    else:
        hints.setColorScheme(Qt.ColorScheme.Unknown)

def open_preferences():
    dialog = QDialog(window)
    dialog.setWindowTitle("Preferences")

    key_row = QHBoxLayout()
    key_row.addWidget(QLabel("Record lyrics button:"))
    key_button = KeyButton(record_key)
    key_row.addWidget(key_button)

    theme_row = QHBoxLayout()
    theme_row.addWidget(QLabel("Theme:"))
    theme_box = QComboBox()
    theme_box.addItems(["Light", "Dark", "Automatic"])
    theme_box.setCurrentText(theme_mode)
    theme_row.addWidget(theme_box)

    pause_row = QHBoxLayout()
    pause_row.addWidget(QLabel("Pause the imported video while recording:"))
    pause_check = QCheckBox()
    pause_check.setChecked(pause_video_when_recording)
    pause_row.addWidget(pause_check)

    flash_row = QHBoxLayout()
    flash_row.addWidget(QLabel("Flashing recording button while recording:"))
    flash_check = QCheckBox()
    flash_check.setChecked(flash_record_button)
    flash_row.addWidget(flash_check)

    decoder_row = QHBoxLayout()
    decoder_row.addWidget(QLabel("Video preview decoder:"))
    decoder_box = QComboBox()
    decoder_box.addItem("CPU (default, most stable)", "cpu")
    decoder_box.addItem("NVIDIA GPU (CUDA)" if HAS_NVIDIA else "NVIDIA GPU (CUDA) - no NVIDIA GPU found", "cuda")
    decoder_box.addItem("VAAPI (AMD/Intel GPU)", "vaapi")
    if not HAS_NVIDIA:
        decoder_box.model().item(1).setEnabled(False)        # xám mục CUDA đi: không chọn được
    decoder_box.setCurrentIndex(decoder_box.findData(video_decoder))      # hiện đúng cái đang chạy
    decoder_row.addWidget(decoder_box)

    update_row = QHBoxLayout()
    update_row.addWidget(QLabel("Automatically check for updates on startup:"))
    update_check = QCheckBox()
    update_check.setChecked(auto_check_updates)
    update_row.addWidget(update_check)

    buttons = QDialogButtonBox(QDialogButtonBox.Apply | QDialogButtonBox.Cancel)

    def apply_changes():
        global record_key, theme_mode, pause_video_when_recording, flash_record_button, auto_check_updates
        record_key = key_button.key
        theme_mode = theme_box.currentText()
        pause_video_when_recording = pause_check.isChecked()
        flash_record_button = flash_check.isChecked()
        auto_check_updates = update_check.isChecked()
        if auto_check_updates != app_settings.get("auto_check_updates", False):    # đổi so với đã lưu thì ghi ra file
            app_settings["auto_check_updates"] = auto_check_updates
            app_settings["update_question_asked"] = True     # đã tự chỉnh trong Preferences thì khỏi hỏi lần đầu nữa
            save_settings(app_settings)
        chosen_decoder = decoder_box.currentData()
        if chosen_decoder != app_settings.get("video_decoder", "cpu"):
            app_settings["video_decoder"] = chosen_decoder
            save_settings(app_settings)
            QMessageBox.information(dialog, "Restart required", "The video decoder change will take effect the next time you start the app.")
        apply_theme(theme_mode)
        update_record_button()                       # áp dụng kiểu nhấp nháy ngay (nếu đang record)
        if rec["on"]:                                # đang record mà đổi ý thì áp dụng liền
            sync_video_state(player.playbackState())
        dialog.accept()

    buttons.button(QDialogButtonBox.Apply).clicked.connect(apply_changes)
    buttons.rejected.connect(dialog.reject)

    layout = QVBoxLayout()
    layout.addLayout(key_row)
    layout.addLayout(theme_row)
    layout.addLayout(pause_row)
    layout.addLayout(flash_row)
    layout.addLayout(decoder_row)
    layout.addLayout(update_row)
    layout.addWidget(buttons)
    dialog.setLayout(layout)
    dialog.exec()

window.preferences_action.triggered.connect(open_preferences)


#------------- Nhóm vẽ symbol ---------------
window.play_music_button.setIcon(window.style().standardIcon(QStyle.SP_MediaPlay))
window.pause_music_button.setIcon(window.style().standardIcon(QStyle.SP_MediaPause))

def make_record_icon(color): #làm nút record
    pixmap = QPixmap(32, 32)
    pixmap.fill(Qt.transparent)
    painter = QPainter(pixmap)
    painter.setRenderHint(QPainter.Antialiasing)
    painter.setBrush(QColor(color))
    painter.setPen(Qt.NoPen)
    painter.drawEllipse(4, 4, 24, 24)
    painter.end()
    return QIcon(pixmap)


blink = {"show": True}                 # True = chấm đỏ đang hiện, False = đang ẩn
blink_timer = QTimer()
blink_timer.setInterval(500)           # 0.5 giây

def blink_tick():                      # mỗi 0.5s đảo hiện/ẩn rồi vẽ lại nút
    blink["show"] = not blink["show"]
    update_record_button()

blink_timer.timeout.connect(blink_tick)

def update_record_button():  # cập nhật màu + chữ nút record
    if rec["on"]:
        if flash_record_button:
            if not blink_timer.isActive():      # vừa vào record mode: bắt đầu nhấp nháy
                blink["show"] = True
                blink_timer.start()
            color = "#e53935" if blink["show"] else "transparent"
        else:
            blink_timer.stop()                  # tắt nhấp nháy: đỏ đứng yên
            color = "#e53935"
        window.record_button.setText("Recording")
    else:
        blink_timer.stop()                      # view mode: đỏ đứng yên
        color = "#e53935"
        window.record_button.setText("Record")
    window.record_button.setMaximumWidth(130)
    window.record_button.setIcon(make_record_icon(color))


# ---------- Nhóm giải mã nhạc ra sóng âm ----------
class WaveformLoader(QObject):
    updated = Signal()

    SKIP = 4

    def __init__(self, peaks_per_second):
        super().__init__()
        self.peaks_per_second = peaks_per_second
        self.peaks = []
        self.peaks_left = []
        self.peaks_right = []
        self.leftover = array("h")
        self.last_emit = 0.0
        self.t0 = 0.0
        self.decoder = QAudioDecoder()
        #wanted = QAudioFormat()
        #wanted.setChannelCount(1)
        #wanted.setSampleRate(11025)
        #wanted.setSampleFormat(QAudioFormat.SampleFormat.Int16)
        #self.decoder.setAudioFormat(wanted)
        self.decoder.bufferReady.connect(self.on_buffer)
        self.decoder.finished.connect(self.on_finished)
        self.decoder.error.connect(lambda err: print("Waveform error:", self.decoder.errorString()))
        self.proc = None                  # ffmpeg đọc 1 audio track cụ thể (chỉ dùng khi track > 0)
        self.pending_bytes = b""          # byte lẻ chưa đủ 1 mẫu, để dành cho lần đọc sau

    def stop_process(self):
        if self.proc is None:
            return
        proc, self.proc = self.proc, None
        try:
            proc.readyReadStandardOutput.disconnect()   # ngắt tín hiệu cũ để nó không vẽ chen vào waveform mới
            proc.finished.disconnect()
        except (RuntimeError, TypeError):
            pass
        proc.kill()
        proc.waitForFinished(1000)
        proc.deleteLater()

    def start_track(self, path, track):
        """Vẽ waveform của audio track số `track` (0, 1, 2...). QAudioDecoder không chọn được track nên nhờ ffmpeg."""
        ffmpeg = overlay_formats.find_ffmpeg()
        if not ffmpeg:
            print("Waveform: ffmpeg not found, showing the first audio track")
            return
        self.decoder.stop()
        self.stop_process()
        self.peaks.clear()
        self.peaks_left.clear()
        self.peaks_right.clear()
        self.leftover = array("h")
        self.pending_bytes = b""
        self.t0 = time.monotonic()
        self.proc = QProcess(self)
        self.proc.setProcessEnvironment(video_export.clean_process_environment())
        self.proc.readyReadStandardOutput.connect(self.on_ffmpeg_data)
        self.proc.finished.connect(self.on_ffmpeg_finished)
        self.proc.start(ffmpeg, ["-v", "error", "-i", path, "-map", f"0:a:{track}", "-vn",
                                 "-ac", "2", "-ar", "44100", "-f", "s16le", "pipe:1"])
        self.updated.emit()

    def on_ffmpeg_data(self):
        if self.proc is None:
            return
        data = self.pending_bytes + bytes(self.proc.readAllStandardOutput())
        usable = len(data) - len(data) % 4            # 1 mẫu stereo 16-bit = 4 byte
        self.pending_bytes = data[usable:]
        samples = array("h")
        samples.frombytes(data[:usable])
        self.add_samples(samples, 32768.0, 44100, 2)

    def on_ffmpeg_finished(self, *args):
        self.on_ffmpeg_data()                         # lấy nốt phần còn lại
        self.on_finished()


    def on_finished(self):
        print(f"Waveform done in {time.monotonic() - self.t0:.1f}s, peaks:", len(self.peaks_left))
        self.updated.emit()

    def start(self, path):
        self.stop_process()
        self.decoder.stop()
        self.peaks.clear()
        self.peaks_left.clear()
        self.peaks_right.clear()
        self.leftover = array("h")
        self.t0 = time.monotonic()
        self.decoder.setSource(QUrl.fromLocalFile(path))
        self.decoder.start()
        print("isDecoding:", self.decoder.isDecoding())
        self.updated.emit()

    def reset(self):
        self.stop_process()
        self.decoder.stop()
        self.peaks.clear()
        self.peaks_left.clear()
        self.peaks_right.clear()
        self.leftover = array("h")
        self.updated.emit()        

    def on_buffer(self):
        buf = self.decoder.read()
        if not buf.isValid():
            return
        fmt = buf.format()
        if not self.peaks_left:
            print("first buffer:", fmt.sampleRate(), fmt.channelCount(), fmt.sampleFormat())
        if fmt.sampleFormat() == QAudioFormat.SampleFormat.Int16:
            samples = array("h")
            scale = 32768.0
        elif fmt.sampleFormat() == QAudioFormat.SampleFormat.Float:
            samples = array("f")
            scale = 1.0
        else:
            print("Unsupported audio format:", fmt.sampleFormat())
            return
        data = bytes(buf.constData())
        data = data[: len(data) - len(data) % samples.itemsize]
        samples.frombytes(data)
        self.add_samples(samples, scale, fmt.sampleRate(), fmt.channelCount())

    def add_samples(self, samples, scale, sample_rate, channels):
        # Biến các mẫu âm thanh thành các "đỉnh" (peak) để vẽ waveform. Dùng chung cho QAudioDecoder và ffmpeg.
        if self.leftover and self.leftover.typecode == samples.typecode:
            samples = self.leftover + samples
        per_peak = max(1, sample_rate // self.peaks_per_second) * channels
        count = len(samples) // per_peak
        step = channels * self.SKIP
        for k in range(count):
            start = k * per_peak
            end = start + per_peak
            left = samples[start:end:step]
            right = samples[start + 1:end:step] if channels > 1 else left
            self.peaks_left.append(min(1.0, max(max(left), -min(left)) / scale))
            self.peaks_right.append(min(1.0, max(max(right), -min(right)) / scale))

        self.leftover = samples[count * per_peak:]

        now = time.monotonic()
        if now - self.last_emit > 0.25:
            self.last_emit = now
            self.updated.emit()

# HÀM XỬ LÍ LƯU FILE
project = {"path": None}
def project_to_dict():
    store_current_character()                          
    return {
        "version": 1,
        "music": player.source().toLocalFile(),
        "music_track": chosen_audio_track["index"],     # audio track số mấy của file nhạc/video (0 = đầu tiên)
        "video": video_player.source().toLocalFile(),   # "" = project không có video
        "image": background["path"],                    # "" = project không có ảnh nền
        "logo": logo["path"],
        "layers": read_layers(),
        "lyrics": [raw_text(lyrics.item(r)) for r in range(lyrics.count())],
        "line_meta": lyrics_meta_list(),               # Character + Signal từng dòng
        "blocks": blocks,
        "characters": characters_to_list(),            
        "current_character": char_state["current"],
        "basic": read_basic_settings(), 
        "advanced": read_advanced_settings(),
        "stroke_fx": read_stroke_fx_settings(),
    }

def write_project(path):
    with open(path, "w", encoding="utf-8") as f:
        json.dump(project_to_dict(), f, ensure_ascii=False, indent=2)
    project["path"] = path
    add_recent(path)                                 # project vừa lưu lên đầu danh sách Recent
    window.statusBar().showMessage(f"Saved: {path}")

def save_project_as():
    path, _ = QFileDialog.getSaveFileName(window, "Save project as", "", "FastKaraMaker Project (*.fkp)")
    if not path:
        return
    if not path.endswith(".fkp"):
        path += ".fkp"
    write_project(path)

def save_project():
    if project["path"]:
        write_project(project["path"])
    else:
        save_project_as()  

def locate_music(missing_path):   # Hàm xử lí khi nhạc bị thiếu hoặc đổi tên file
    box = QMessageBox(window)
    box.setIcon(QMessageBox.Warning)
    box.setWindowTitle("Music not found")
    box.setText(f"Cannot find the music file:\n{missing_path}")
    locate_button = box.addButton("Locate...", QMessageBox.AcceptRole)
    box.addButton("Skip", QMessageBox.RejectRole)
    box.exec()
    if box.clickedButton() != locate_button:
        return
    path, _ = QFileDialog.getOpenFileName(window, "Locate music file", os.path.dirname(missing_path), "Audio (*.mp3 *.wav *.flac *.ogg *.m4a)")
    if not path:
        return
    load_music(path)
    if project["path"]:
        write_project(project["path"])


def locate_video(missing_path):   # Giống locate_music: trả về đường dẫn mới, hoặc None nếu bỏ qua
    box = QMessageBox(window)
    box.setIcon(QMessageBox.Warning)
    box.setWindowTitle("Video not found")
    box.setText(f"Cannot find the video file:\n{missing_path}")
    locate_button = box.addButton("Locate...", QMessageBox.AcceptRole)
    box.addButton("Skip", QMessageBox.RejectRole)
    box.exec()
    if box.clickedButton() != locate_button:
        return None
    path, _ = QFileDialog.getOpenFileName(window, "Locate video file", os.path.dirname(missing_path), VIDEO_FILTER)
    return path or None

def locate_image(missing_path):
    box = QMessageBox(window)
    box.setIcon(QMessageBox.Warning)
    box.setWindowTitle("Image not found")
    box.setText(f"Cannot find the image file:\n{missing_path}")
    locate_button = box.addButton("Locate...", QMessageBox.AcceptRole)
    box.addButton("Skip", QMessageBox.RejectRole)
    box.exec()
    if box.clickedButton() != locate_button:
        return None
    path, _ = QFileDialog.getOpenFileName(window, "Locate image file", os.path.dirname(missing_path), IMAGE_FILTER)
    return path or None

# ---------- File -> Recent (các project mở/lưu gần đây) ----------
MAX_RECENT = 3                                       # nhớ tối đa bao nhiêu project; muốn nhiều hơn thì đổi số này

def rebuild_recent_menu():
    menu = window.recent_menu
    menu.clear()                                     # xoá hết mục cũ rồi vẽ lại từ danh sách
    recent = app_settings.get("recent_projects", [])
    if not recent:
        empty = menu.addAction("(No recent projects)")
        empty.setEnabled(False)                      # mờ đi, không bấm được
        return
    for path in recent:
        action = menu.addAction(os.path.basename(path))
        action.setStatusTip(path)                    # rê chuột vào thì thanh trạng thái hiện đường dẫn đầy đủ
        action.triggered.connect(lambda checked=False, p=path: open_recent(p))

def add_recent(path):
    path = os.path.abspath(path)
    recent = [p for p in app_settings.get("recent_projects", []) if p != path]   # bỏ bản trùng
    recent.insert(0, path)                           # project mới nhất lên đầu
    app_settings["recent_projects"] = recent[:MAX_RECENT]
    save_settings(app_settings)
    rebuild_recent_menu()

def open_recent(path):
    if not os.path.exists(path):                     # file đã bị xoá / di chuyển
        QMessageBox.warning(window, "Project not found", f"Cannot find the project file:\n{path}")
        app_settings["recent_projects"] = [p for p in app_settings.get("recent_projects", []) if p != path]
        save_settings(app_settings)
        rebuild_recent_menu()
        return
    open_project_file(path)

rebuild_recent_menu()                                # vẽ menu lần đầu khi mở app

def load_project():
    path, _ = QFileDialog.getOpenFileName(window, "Open project", "", "FastKaraMaker Project (*.fkp)")
    if not path:
        return
    open_project_file(path)

def open_project_file(path):
    with open(path, "r", encoding="utf-8") as f:
        data = json.load(f)
        project["path"] = path

    blocks[:] = [list(b) for b in data["blocks"]]
    timeline.selected = set()
    old_adv = data.get("advanced") or {}
    for item in data.get("characters") or []:         # project cũ: CI từng là cài đặt chung
        for key in ("ci_size", "ci_stroke"):
            if key in old_adv:
                item["settings"].setdefault(key, old_adv[key])
    load_characters(data.get("characters"), data.get("current_character"))
    fill_lyrics(data["lyrics"], data.get("line_meta"))
    apply_basic_settings(data.get("basic") or {}) 
    apply_advanced_settings(data.get("advanced") or {})
    fx = data.get("stroke_fx")
    if fx is None:                                   # project cũ: lấy width từ character đang chọn
        cur = characters.get(char_state["current"]) or {}
        fx = {k: cur[c] for k, c in (("unsung_w", "unsung_stroke_w"), ("sung_w", "sung_stroke_w")) if c in cur}
    apply_stroke_fx_settings(fx)
    apply_layers(data.get("layers") or {})
    timeline.update()

    remove_video()                                   # bỏ video của project trước (nếu có)
    set_background("")                               # và ảnh nền của project trước
    set_logo("")
    logo_path = data.get("logo", "")
    if logo_path and not os.path.exists(logo_path):
        logo_path = locate_image(logo_path) or ""
    if logo_path and not set_logo(logo_path):
        QMessageBox.warning(window, "Open project", f"Can't open the logo image:\n{logo_path}")
    image = data.get("image", "")                    # project cũ không có key này
    if image and not os.path.exists(image):
        image = locate_image(image) or ""
    if image and not set_background(image):
        QMessageBox.warning(window, "Open project", f"Can't open the background image:\n{image}")
    music = data["music"]
    video = data.get("video", "")                    # project cũ không có key này -> không có video
    video_saved = video
    if video and not os.path.exists(video):
        video = locate_video(video) or ""            # bấm Skip -> "" (project mở không có video)
        if music == video_saved and video:
            music = video                            # nhạc chính là audio của video: đi theo video mới
    if video:
        load_video(video)
    if music and os.path.exists(music):
        load_music(music)
        track = data.get("music_track", 0)
        if track > 0:                                # project cũ không có key này -> mặc định 0
            audio_track_pending["restore"] = track
    elif music and music != video_saved:             # nhạc là audio của video đã bỏ qua: đừng hỏi lần nữa
        locate_music(music)

    add_recent(path)                                 # project vừa mở lên đầu danh sách Recent
    window.statusBar().showMessage(f"Opened: {path}")
    reset_settings_history()

# ===========================================================

def subtitle_lines():                       #nhóm xử lí xuất subtitle .srt
    by_row = {}
    for text, start, end, row in blocks:
        if row >= lyrics.count():
            continue
        if row not in by_row:
            by_row[row] = [start, end]
        else:
            by_row[row][0] = min(by_row[row][0], start)
            by_row[row][1] = max(by_row[row][1], end)
    result = []
    for row in sorted(by_row):
        start, end = by_row[row]
        result.append((lyrics.item(row).text(), start, end))
    return result

def srt_time(seconds):
    total_ms = int(round(seconds * 1000))
    hours, rest = divmod(total_ms, 3600000)
    minutes, rest = divmod(rest, 60000)
    secs, ms = divmod(rest, 1000)
    return f"{hours:02d}:{minutes:02d}:{secs:02d},{ms:03d}"

def build_srt():
    parts = []
    for n, (text, start, end) in enumerate(subtitle_lines(), start=1):
        parts.append(f"{n}\n{srt_time(start)} --> {srt_time(end)}\n{text}\n")
    return "\n".join(parts)

def export_subtitle(ext, label, builder):
    if not blocks:
        QMessageBox.information(window, "Export", "Nothing to export yet. Record some lyrics first.")
        return
    path, _ = QFileDialog.getSaveFileName(window, "Export subtitle", "", f"{label} (*{ext})")
    if not path:
        return
    if not path.endswith(ext):
        path += ext
    with open(path, "w", encoding="utf-8") as f:
        f.write(builder())
    window.statusBar().showMessage(f"Exported: {path}")      


# ================ Export Video Overlay ==================
def overlay_text_colors():
    """Every color the lyrics and the countdown can use (for the Key Color warning)."""
    colors = [QColor(c) for c in style.values()]
    for settings in characters.values():
        for key in ("unsung_fill", "unsung_stroke", "sung_fill", "sung_stroke"):
            colors.append(QColor(settings[key]))
    for cd in cd_colors:
        colors.append(QColor(cd["fill"]))
        colors.append(QColor(cd["stroke"]))
    return colors

def overlay_duration():
    """Length of the overlay in seconds: the whole song, or until the last lyric has faded out."""
    starts, ends = row_times()
    song = player.duration() / 1000 if player.duration() > 0 else 0.0
    lyrics_end = (max(ends.values()) + break_hold() + FADE_OUT + 0.5) if ends else 0.0
    return max(song, lyrics_end)

def export_video_overlay():
    if rec["on"]:
        QMessageBox.information(window, "Export Video Overlay", "Stop recording first.")
        return
    if not blocks:
        QMessageBox.information(window, "Export Video Overlay", "Nothing to export yet. Record some lyrics first.")
        return
    player.pause()
    preview = window.video_preview_frame
    width, height = preview.video_w, preview.video_h
    music = player.source().toLocalFile()
    has_audio = bool(music) and os.path.exists(music)

    # Step 1: the options window
    dialog = video_export.ExportOverlayDialog(window, width, height, overlay_text_colors(), has_audio,
                                              settings_key=key_color_state["color"])
    if not dialog.exec():                           # 0 = Cancel was pressed
        return
    fmt = dialog.current_format()

    # Step 2: ask where to save
    base = (os.path.splitext(os.path.basename(music))[0] + "_overlay") if music else "overlay"
    folder = os.path.dirname(music) if music else ""
    if fmt["kind"] == "sequence":
        parent_dir = QFileDialog.getExistingDirectory(window, "Choose a folder for the PNG sequence", folder)
        if not parent_dir:
            return
        out_dir = os.path.join(parent_dir, base + "_frames")
        cleanup = None if os.path.exists(out_dir) else out_dir      # only delete a folder we created
        os.makedirs(out_dir, exist_ok=True)
        out_target = os.path.join(out_dir, base + "_%06d.png")
        shown_path = out_dir
    else:
        path, _ = QFileDialog.getSaveFileName(window, "Export Video Overlay", os.path.join(folder, base + fmt["ext"]),
                                              f"{fmt['label']} (*{fmt['ext']})")
        if not path:
            return
        if not path.lower().endswith(fmt["ext"]):
            path += fmt["ext"]
        out_target = cleanup = shown_path = path

    # Step 3: build the ffmpeg command
    key = dialog.key_color()
    audio_args = overlay_formats.audio_args_for(fmt, dialog.encoders) if dialog.with_audio else None
    command = overlay_formats.build_command(
        dialog.ffmpeg, fmt, width, height, dialog.fps_text(), out_target,
        key_rgb=(key.red(), key.green(), key.blue()),
        audio_path=music if audio_args else None, audio_args=audio_args,
        audio_track=chosen_audio_track["index"])

    # Step 4: draw every frame and send it to ffmpeg
    fps = dialog.fps_float()
    total_frames = max(1, math.ceil(overlay_duration() * fps))
    starts, ends = row_times()
    background = None if fmt["alpha"] else key

    timing = {"show_time": 0.0, "draw": 0.0, "frames": 0}

    def render(n):
        t0 = time.perf_counter()
        show_time(n / fps, starts, ends)            # put the preview at the time of frame n
        t1 = time.perf_counter()
        data = preview.render_overlay_frame(background)
        t2 = time.perf_counter()
        timing["show_time"] += t1 - t0
        timing["draw"] += t2 - t1
        timing["frames"] += 1
        return data

    export_started = time.perf_counter()
    progress = video_export.ExportProgressDialog(window, command, total_frames, width * height * 4, render, cleanup)
    preview.clear_frame_cache()                     # styles may have changed since the last export
    result = progress.start()
    preview.clear_frame_cache()                     # free the memory of the last frame
    total_time = time.perf_counter() - export_started
    print("---- Export timing ----")
    print(f"total               : {total_time:.1f} s for {timing['frames']} frames")
    print(f"show_time (state)   : {timing['show_time']:.1f} s")
    print(f"draw (Qt + convert) : {timing['draw']:.1f} s")
    print(f"waiting for ffmpeg  : {progress.blocked_ticks} blocked ticks")
    refresh_preview_text()                          # put the preview back at the playhead
    if result:                                      # 1 = export finished
        window.statusBar().showMessage(f"Exported: {shown_path}")
        QMessageBox.information(window, "Export Video Overlay", f"Export finished:\n{shown_path}")

def export_video():
    """Export Video: the imported video with the lyrics drawn on top (what the preview shows)."""
    if rec["on"]:
        QMessageBox.information(window, "Export Video", "Stop recording first.")
        return
    if not blocks:
        QMessageBox.information(window, "Export Video", "Nothing to export yet. Record some lyrics first.")
        return
    video_path = video_player.source().toLocalFile()
    if not video_path or not os.path.exists(video_path):
        QMessageBox.information(window, "Export Video", "Import a video file first.")
        return
    player.pause()
    preview = window.video_preview_frame
    width, height = preview.video_w, preview.video_h
    music = player.source().toLocalFile()
    audio_source = "music" if (music and os.path.exists(music)) else "video"
    duration = overlay_duration()                                   # không có nhạc: như Export Video Overlay
    if audio_source == "music" and player.duration() > 0:
        duration = player.duration() / 1000                         # có nhạc: nhạc tới đâu cắt tới đó
    if video_player.duration() > 0:
        duration = min(duration, video_player.duration() / 1000)    # và không bao giờ dài hơn video

    # Step 1: the options window (the frame rate starts at the one of the video)
    source_fps = overlay_formats.probe_fps(overlay_formats.find_ffmpeg(), video_path)
    dialog = video_export.ExportVideoDialog(window, width, height, os.path.basename(video_path),
                                            duration, source_fps, audio_source)
    if not dialog.exec():
        return
    fmt = dialog.current_format()

    # Step 2: ask where to save (never on top of a file we are reading)
    base = os.path.splitext(os.path.basename(video_path))[0] + "_karaoke"
    path, _ = QFileDialog.getSaveFileName(window, "Export Video", os.path.join(os.path.dirname(video_path), base + fmt["ext"]),
                                          f"{fmt['label']} (*{fmt['ext']})")
    if not path:
        return
    if not path.lower().endswith(fmt["ext"]):
        path += fmt["ext"]
    inputs = {os.path.abspath(video_path), os.path.abspath(music) if music else None}
    if os.path.abspath(path) in inputs:
        QMessageBox.warning(window, "Export Video", "Please choose a different file name: "
                            "the output cannot replace the video or music you are exporting from.")
        return

    # Step 3: build the ffmpeg command
    audio_args = overlay_formats.audio_args_for(fmt, dialog.encoders) if dialog.include_audio() else None
    command = overlay_formats.build_video_command(
        dialog.ffmpeg, fmt, width, height, dialog.fps_text(), video_path, path, duration,
        audio_source=audio_source if audio_args else None,
        audio_path=music if audio_source == "music" else None, audio_args=audio_args,
        audio_track=chosen_audio_track["index"],
        video_layer=preview.layers.get("video"),                    # X/Y, scale, opacity của tab Video
        preview_fps=4, preview_width=min(width, 1920))              # ffmpeg gửi thêm hình preview (video + lyrics) theo cỡ project, tối đa 1920

    # Step 4: draw the lyrics frame by frame (transparent background) and send them to ffmpeg,
    # which puts them on top of the video
    fps = dialog.fps_float()
    total_frames = max(1, math.ceil(duration * fps))
    starts, ends = row_times()

    def render(n):
        show_time(n / fps, starts, ends)            # put the preview at the time of frame n
        return preview.render_overlay_frame(None)

    def show_export_frame(jpeg):                    # ffmpeg gửi hình đã ghép (video + lyrics) ~4 lần/giây
        image = QImage.fromData(jpeg, "JPG")
        if not image.isNull():
            preview.set_video_image(image)

    progress = video_export.ExportProgressDialog(window, command, total_frames, width * height * 4, render, path,
                                                 on_preview=show_export_frame)
    progress.setWindowTitle("Exporting video")
    saved_image = preview.video_image               # hình video đang hiện, để trả lại sau khi export
    preview.clear_frame_cache()                     # styles may have changed since the last export
    preview.export_view = True                      # preview chỉ hiện hình từ ffmpeg, không tự vẽ lyrics chồng lên
    try:
        result = progress.start()
    finally:
        preview.export_view = False
    preview.clear_frame_cache()
    preview.set_video_image(saved_image)            # trả video về hình trước khi export
    refresh_preview_text()                          # put the preview back at the playhead
    if result:                                      # 1 = export finished
        window.statusBar().showMessage(f"Exported: {path}")
        QMessageBox.information(window, "Export Video", f"Export finished:\n{path}")

# Menu items (added in code, so the .ui file does not need to change)
export_video_action = QAction("Export Video...", window)
export_video_action.triggered.connect(export_video)
export_overlay_action = QAction("Export Video Overlay...", window)
export_overlay_action.triggered.connect(export_video_overlay)
window.export_action.addSeparator()                 # File > Export: .srt, .ass | Export Video, Export Video Overlay
window.export_action.addAction(export_video_action)
window.export_action.addAction(export_overlay_action)

# Có video -> chỉ Export Video sáng. Không có video -> chỉ Export Video Overlay sáng.
def update_export_actions(*args):
    has_video = not video_player.source().isEmpty()
    export_video_action.setEnabled(has_video)
    export_overlay_action.setEnabled(not has_video)

update_export_actions()                              # trạng thái lúc mới mở app (chưa có video)
video_player.sourceChanged.connect(update_export_actions)

# Tooltip chỉ hiện khi nút đang mờ
class DisabledTipFilter(QObject):
    def __init__(self, menu):
        super().__init__(menu)
        self.menu = menu
        self.tips = {}                               # {action: câu hiện ra khi hover}

    def eventFilter(self, obj, event):
        if event.type() == QEvent.ToolTip:           # chuột đứng yên trên menu một lúc
            action = self.menu.actionAt(event.pos())
            if action in self.tips and not action.isEnabled():
                QToolTip.showText(event.globalPos(), self.tips[action], self.menu)
            else:
                QToolTip.hideText()
            return True                              # chặn tooltip mặc định của Qt
        return False

export_tip_filter = DisabledTipFilter(window.export_action)
export_tip_filter.tips[export_video_action] = "Import a video into this project to use this feature"
export_tip_filter.tips[export_overlay_action] = "Remove the imported video to use this feature"
window.export_action.installEventFilter(export_tip_filter)


# ==========================================================
def ass_time(seconds):                      #nhóm xử lí xuất file .ass
    total_cs = int(round(seconds * 100))
    hours, rest = divmod(total_cs, 360000)
    minutes, rest = divmod(rest, 6000)
    secs, cs = divmod(rest, 100)
    return f"{hours}:{minutes:02d}:{secs:02d}.{cs:02d}"

def group_blocks_by_row():
    by_row = {}
    for block in blocks:
        row = block[3]
        if row >= lyrics.count():
            continue
        by_row.setdefault(row, []).append(block)
    return by_row


def ass_line_text(row, row_blocks):
    line_start = row_blocks[0][1]
    units = row_units(row, len(row_blocks))
    ends_word = [u[1] for u in units] if units else [True] * len(row_blocks)

    pieces = []
    cursor = 0
    for i, (text, start, end, _) in enumerate(row_blocks):
        start_cs = round((start - line_start) * 100)
        end_cs = round((end - line_start) * 100)
        if start_cs > cursor:
            pieces.append(f"{{\\k{start_cs - cursor}}}")
            cursor = start_cs
        dur = max(end_cs - cursor, 0)
        pieces.append(f"{{\\k{dur}}}{text}")
        cursor += dur
        if ends_word[i] and i < len(row_blocks) - 1:
            pieces.append(" ")
    return "".join(pieces)


def build_ass():
    lines = [ASS_HEADER.format(w=window.width_res_sbox_2.value(), h=window.height_res_box_2.value())]
    by_row = group_blocks_by_row()
    for row in sorted(by_row):
        row_blocks = by_row[row]
        start = row_blocks[0][1]
        end = row_blocks[-1][2]
        style = "Default"
        text = ass_line_text(row, row_blocks)
        lines.append(f"Dialogue: 0,{ass_time(start)},{ass_time(end)},{style},,0,0,0,,{text}")
    return "\n".join(lines)    
# ==========================================================

def new_project():
    answer = QMessageBox.question(window, "New project", "Start a new project? Unsaved changes will be lost.")
    if answer != QMessageBox.Yes:
        return
    clear_project("New project")

def close_project():
    answer = QMessageBox.question(window, "Close project", "Close the current project? Unsaved changes will be lost.")
    if answer != QMessageBox.Yes:
        return
    if rec["on"]:
        stop_recording()                             # dừng record trước, để ảnh chụp không dính block đang vẽ dở
    push_full_undo()                                 # chụp TOÀN BỘ project vào undo, rồi mới dọn
    clear_project("Closed project", keep_history=True)

def clear_project(message, keep_history=False):
    """Đưa app về trạng thái trống: New Project và Close Project dùng chung."""
    if rec["on"]:
        stop_recording()
    lyrics.clear()
    blocks.clear()
    timeline.selected = set()
    init_characters()
    project["path"] = None
    remove_video()                                   # project mới thì không còn video của project cũ
    set_background("")
    set_logo("")
    apply_layers({})
    player.stop()
    player.setSource(QUrl())
    loader.reset()
    chosen_audio_track["index"] = 0                  # và không còn track cũ
    audio_track_pending["ask"] = False
    audio_track_pending["restore"] = None
    timeline.update()
    window.statusBar().showMessage(message)
    if keep_history:                                 # Close Project: giữ lịch sử để còn Undo
        settings_hist["last"] = 0.0
        sync_settings_baseline()
    else:                                            # New Project: xoá sạch lịch sử như cũ
        reset_settings_history()

# ---------- Key Color (preview + dùng làm màu mặc định khi Export Video Overlay) ----------
key_color_state = {"color": QColor(0, 255, 0)}

def update_key_color_preview(*args):
    on = window.key_color_preview_check.isChecked()       # Key Color luôn dùng được, có video/ảnh hay không cũng vậy
    window.video_preview_frame.set_key_color_preview(key_color_state["color"] if on else None)

def pick_key_color():
    color = QColorDialog.getColor(key_color_state["color"], window, "Choose Key Color")
    if color.isValid():
        key_color_state["color"] = color
        window.key_color_button.setStyleSheet(f"background-color: {color.name()};")
        update_key_color_preview()
        on_setting_changed()

window.key_color_button.setStyleSheet(f"background-color: {key_color_state['color'].name()};")
window.key_color_button.clicked.connect(pick_key_color)
window.key_color_preview_check.toggled.connect(update_key_color_preview)
window.key_color_preview_check.toggled.connect(lambda *a: on_setting_changed())

update_key_color_preview()                                  # chạy 1 lần lúc mở app

# ---------- Background Preview (chỉ đổi nền của preview, không ảnh hưởng file export) ----------
bg_preview_state = {"color": QColor(255, 255, 255)}      # màu của Custom Color

def update_bg_preview(*args):
    kind = window.bg_preview_type_box.currentIndex()      # 0 = Transparent, 1 = Black, 2 = Custom Color
    window.bg_preview_color_button.setEnabled(kind == 2)
    if kind == 0:
        color = None
    elif kind == 1:
        color = QColor(0, 0, 0)
    else:
        color = bg_preview_state["color"]
    window.video_preview_frame.set_background_preview(color)

def pick_bg_preview_color():
    color = QColorDialog.getColor(bg_preview_state["color"], window, "Choose background color")
    if color.isValid():
        bg_preview_state["color"] = color
        window.bg_preview_color_button.setStyleSheet(f"background-color: {color.name()};")
        update_bg_preview()
        on_setting_changed()

window.bg_preview_color_button.setStyleSheet(f"background-color: {bg_preview_state['color'].name()};")
window.bg_preview_color_button.clicked.connect(pick_bg_preview_color)
window.bg_preview_type_box.currentIndexChanged.connect(update_bg_preview)
window.bg_preview_type_box.currentIndexChanged.connect(lambda *a: on_setting_changed())

update_bg_preview()                                         # chạy 1 lần lúc mở app

    # ---------- Basic (dùng chung toàn project) ----------
basic_spins = {                      # key lưu trong file -> tên widget
    "res_w": "width_res_sbox_2",
    "res_h": "height_res_box_2",
    "line1_x": "line_1_x_box_2",
    "line1_y": "line_1_y_box_2",
    "line2_x": "line_2_x_box_2",
    "line2_y": "line_2_y_box_2",
    "step_in": "step_in_sbox_2",
    "step_out": "step_out_sbox_2",
}

def read_basic_settings():
    d = {key: getattr(window, name).value() for key, name in basic_spins.items()}
    d["rtl"] = window.rtl_check_2.isChecked()
    d["align_mode"] = window.align_mode_box.currentIndex()
    d["key_color"] = key_color_state["color"].name()
    d["key_color_preview"] = window.key_color_preview_check.isChecked()
    d["bg_preview_type"] = window.bg_preview_type_box.currentIndex()
    d["bg_preview_color"] = bg_preview_state["color"].name()
    return d

def apply_basic_settings(d):
    for key, name in basic_spins.items():
        if key in d:
            getattr(window, name).setValue(d[key])
    if "rtl" in d:
        window.rtl_check_2.setChecked(d["rtl"])
    if "key_color" in d:
        key_color_state["color"] = QColor(d["key_color"])
        window.key_color_button.setStyleSheet(f"background-color: {key_color_state['color'].name()};")
    if "key_color_preview" in d:
        window.key_color_preview_check.setChecked(d["key_color_preview"])
    update_key_color_preview()
    if "bg_preview_color" in d:
        bg_preview_state["color"] = QColor(d["bg_preview_color"])
        window.bg_preview_color_button.setStyleSheet(f"background-color: {bg_preview_state['color'].name()};")
    if "bg_preview_type" in d:
        window.bg_preview_type_box.setCurrentIndex(d["bg_preview_type"])
    update_bg_preview()

    if "align_mode" in d:
        window.align_mode_box.blockSignals(True)       # chặn để khỏi ghi đè X vừa nạp từ file
        window.align_mode_box.setCurrentIndex(d["align_mode"])
        window.align_mode_box.blockSignals(False)
        update_align_mode()

# ================ Undo / Redo ==================
def take_snapshot():
    return {
        "lyrics": [raw_text(lyrics.item(r)) for r in range(lyrics.count())],
        "line_meta": lyrics_meta_list(),
        "blocks": [list(b) for b in blocks],
        "settings": read_all_settings(),                 
    }

def restore_snapshot(snap):
    if "settings" in snap:                               
        apply_all_settings(snap["settings"])             
    blocks[:] = [list(b) for b in snap["blocks"]]
    timeline.selected = set()
    fill_lyrics(snap["lyrics"], snap.get("line_meta"))
    timeline.update()  


history = {"undo": [], "redo": []}
HISTORY_LIMIT = 100

def media_state():
    """Chụp trạng thái video/nhạc hiện tại (dùng cho undo của video/ảnh nền). Có khóa "media" để phân biệt với snapshot thường."""
    return {
        "media": True,
        "video": video_player.source().toLocalFile(),
        "music": player.source().toLocalFile(),
        "image": background["path"],
        "logo": logo["path"],
        "track": chosen_audio_track["index"],
    }

def clear_music():
    """Gỡ nhạc đang nạp (giống phần dọn nhạc trong New project)."""
    player.stop()
    player.setSource(QUrl())
    loader.reset()
    chosen_audio_track["index"] = 0
    audio_track_pending["ask"] = False
    audio_track_pending["restore"] = None
    timeline.update()

def apply_media_state(state):
    """Đưa video, ảnh nền và nhạc về đúng trạng thái đã chụp."""
    if logo["path"] != state["logo"] and not set_logo(state["logo"]):
        QMessageBox.warning(window, "Undo / Redo", f"Can't open the logo image:\n{state['logo']}")
    if background["path"] != state["image"] and not set_background(state["image"]):
        QMessageBox.warning(window, "Undo / Redo", f"Can't open the image:\n{state['image']}")
    video = state["video"]
    music = state["music"]
    if video_player.source().toLocalFile() != video:
        if video:
            load_video(video)
        else:
            remove_video()                           # nếu nhạc lấy từ video này thì remove_video gỡ luôn nhạc
    if player.source().toLocalFile() != music:
        if music:
            load_music(music)
            if state["track"] > 0:
                audio_track_pending["restore"] = state["track"]
        else:
            clear_music()

def push_media_undo(state=None):
    history["undo"].append(state or media_state())
    if len(history["undo"]) > HISTORY_LIMIT:
        history["undo"].pop(0)
    history["redo"].clear()

def full_state():
    """Chụp TOÀN BỘ project (lyrics, blocks, settings + video, nhạc, ảnh, logo + đường dẫn file .fkp)."""
    return {
        "full": True,                                # khoá "full" để undo() nhận ra bước này
        "snap": take_snapshot(),
        "media": media_state(),
        "path": project["path"],
    }

def apply_full_state(entry):
    """Đưa toàn bộ project về đúng trạng thái đã chụp bằng full_state()."""
    restore_snapshot(entry["snap"])
    apply_media_state(entry["media"])
    project["path"] = entry["path"]

def push_full_undo():
    history["undo"].append(full_state())
    if len(history["undo"]) > HISTORY_LIMIT:
        history["undo"].pop(0)
    history["redo"].clear()

def push_undo():
    history["undo"].append(take_snapshot())
    if len(history["undo"]) > HISTORY_LIMIT:
        history["undo"].pop(0)
    history["redo"].clear()    
timeline.edge_drag_started.connect(push_undo)

def undo():
    if rec["on"] or not history["undo"]:
        return
    entry = history["undo"].pop()
    if entry.get("full"):                            # bước Close Project
        history["redo"].append({"reclose": True})    # redo chỉ cần biết "đóng project lại"
        apply_full_state(entry)
    elif entry.get("media"):                         # bước đổi video/ảnh nền
        history["redo"].append(media_state())
        apply_media_state(entry)
    else:                                            # bước thường: lyrics, blocks, settings
        history["redo"].append(take_snapshot())
        restore_snapshot(entry)
    window.statusBar().showMessage("Undo")

def redo():
    if rec["on"] or not history["redo"]:
        return
    entry = history["redo"].pop()
    if entry.get("reclose"):                         # redo của Close Project: đóng lại
        history["undo"].append(full_state())         # chụp project hiện tại để còn undo tiếp
        clear_project("Closed project", keep_history=True)
    elif entry.get("media"):
        history["undo"].append(media_state())
        apply_media_state(entry)
    else:
        history["undo"].append(take_snapshot())
        restore_snapshot(entry)
    window.statusBar().showMessage("Redo")    

def delete_selected_blocks():
    if rec["on"] or not timeline.selected:
        return
    push_undo()
    count = len(timeline.selected)
    blocks[:] = [b for i, b in enumerate(blocks) if i not in timeline.selected]
    timeline.selected = set()
    timeline.update()
    window.statusBar().showMessage(f"Deleted {count} block(s)")

block_delete_key = QShortcut(QKeySequence("Delete"), timeline)
block_delete_key.setContext(Qt.WidgetShortcut)
block_delete_key.activated.connect(delete_selected_blocks)

def show_block_menu(pos):
    if rec["on"] or not timeline.selected:
        return
    menu = QMenu(timeline)
    delete_action = menu.addAction("Delete")
    chosen = menu.exec(timeline.mapToGlobal(pos))
    if chosen == delete_action:
        delete_selected_blocks()

timeline.setContextMenuPolicy(Qt.CustomContextMenu)
timeline.customContextMenuRequested.connect(show_block_menu)

# ================ Hàm xử lí phím Home - End ==================
def go_home():
    if rec["on"]:
        return
    timeline.view_start = 0.0
    timeline.follow_mode = "approach_center"
    timeline.update_view()
    player.setPosition(0)

def go_end():
    if rec["on"]:
        return
    timeline.view_start = timeline.duration
    timeline.update_view()
    player.setPosition(player.duration())

QShortcut(QKeySequence("Home"), window).activated.connect(go_home)
QShortcut(QKeySequence("End"), window).activated.connect(go_end)

#nhóm quản lí sự kiện nên làm gì của các nút trong menubar
window.open_project_action.triggered.connect(load_project)
window.save_project_action.triggered.connect(save_project)
window.save_project_as_action.triggered.connect(save_project_as)
window.new_project_action.triggered.connect(new_project)
window.close_project_action.triggered.connect(close_project)

window.undo_action.triggered.connect(undo) #undo - redo
window.redo_action.triggered.connect(redo)


window.srt_action.triggered.connect(lambda: export_subtitle(".srt", "SubRip", build_srt))
window.ass_action.triggered.connect(lambda: export_subtitle(".ass", "Advanced SubStation Alpha", build_ass))


loader = WaveformLoader(TimelineView.PEAKS_PER_SECOND)
timeline.set_peaks(loader.peaks)
timeline.set_stereo_peaks(loader.peaks_left, loader.peaks_right)
loader.updated.connect(timeline.update)
update_record_button()                     #hiện nút record khi app đã mở



# ---------- Tab Video / Image / Logo Image ----------
LAYER_TABS = {"video": "Video", "image": "Image", "logo": "Logo Image"}
layer_boxes = {}                     # tên lớp -> {key: widget}
layer_pages = {}
layer_res = {"w": window.width_res_sbox_2.value(), "h": window.height_res_box_2.value()}

def default_layer():
    return {"x": window.width_res_sbox_2.value() // 2, "y": window.height_res_box_2.value() // 2,
            "scale_x": 100, "scale_y": 100, "opacity": 100}

def read_layers():
    return {name: {k: w.value() for k, w in boxes.items()} for name, boxes in layer_boxes.items()}

def update_layers(*args):
    window.video_preview_frame.layers = read_layers()
    window.video_preview_frame.update()

def apply_layers(d):
    for name, boxes in layer_boxes.items():
        values = {**default_layer(), **(d.get(name) or {})}
        for key, w in boxes.items():
            w.blockSignals(True)
            w.setValue(values[key])
            w.blockSignals(False)
        opacity_spins[name].blockSignals(True)
        opacity_spins[name].setValue(values["opacity"])
        opacity_spins[name].blockSignals(False)
        remember_ratio(name)
    update_layers()

opacity_spins = {}                   # tên lớp -> ô nhập số Transparency (đồng bộ với thanh trượt)
lock_checks = {}                     # tên lớp -> ô "Lock ratio"
lock_ratio = {}                      # tên lớp -> scale Y / scale X lúc khoá

def remember_ratio(name):
    boxes = layer_boxes[name]
    lock_ratio[name] = boxes["scale_y"].value() / boxes["scale_x"].value()

def follow_scale(name, key):
    """Đang khoá tỉ lệ: đổi 1 ô scale thì ô còn lại đổi theo."""
    if not lock_checks[name].isChecked():
        return
    other = "scale_y" if key == "scale_x" else "scale_x"
    factor = lock_ratio[name] if key == "scale_x" else 1 / lock_ratio[name]
    source, target = layer_boxes[name][key], layer_boxes[name][other]
    wanted = source.value() * factor
    for box, value in ((target, wanted), (source, min(source.value(), target.maximum() / factor))):
        box.blockSignals(True)
        box.setValue(max(1, round(value)))
        box.blockSignals(False)

for name in LAYER_TABS:
    # Các widget đã được vẽ sẵn trong file .ui: <name>_x_box, <name>_y_box, <name>_scale_x_box,
    # <name>_scale_y_box, <name>_lock_check, <name>_opacity_slider, <name>_opacity_spin, <name>_tab
    boxes = {
        "x": getattr(window, f"{name}_x_box"),
        "y": getattr(window, f"{name}_y_box"),
        "scale_x": getattr(window, f"{name}_scale_x_box"),
        "scale_y": getattr(window, f"{name}_scale_y_box"),
        "opacity": getattr(window, f"{name}_opacity_slider"),
    }
    defaults = default_layer()
    for key in ("x", "y"):                   # x/y mặc định = giữa khung theo độ phân giải hiện tại
        boxes[key].setValue(defaults[key])
    opacity_spin = getattr(window, f"{name}_opacity_spin")
    check = getattr(window, f"{name}_lock_check")
    check.toggled.connect(lambda on, n=name: remember_ratio(n))
    lock_checks[name] = check
    boxes["opacity"].valueChanged.connect(opacity_spin.setValue)     # kéo thanh trượt -> ô số đổi theo
    opacity_spin.valueChanged.connect(boxes["opacity"].setValue)     # nhập số -> thanh trượt (và preview) đổi theo
    opacity_spins[name] = opacity_spin
    for key in ("scale_x", "scale_y"):
        boxes[key].valueChanged.connect(lambda v, n=name, k=key: follow_scale(n, k))
    for w in boxes.values():
        w.valueChanged.connect(update_layers)
        w.valueChanged.connect(lambda *a: on_setting_changed())
    layer_boxes[name] = boxes
    remember_ratio(name)
    layer_pages[name] = getattr(window, f"{name}_tab")

def update_layer_tabs(*args):
    has = {"video": not video_player.source().isEmpty(),
           "image": bool(background["path"]), "logo": bool(logo["path"])}
    for name, page in layer_pages.items():
        window.settings_tab.setTabEnabled(window.settings_tab.indexOf(page), has[name])

def recenter_layers(*args):
    """Đổi độ phân giải: lớp nào đang nằm giữa thì vẫn nằm giữa."""
    for key, res in (("x", "w"), ("y", "h")):
        new = (window.width_res_sbox_2 if res == "w" else window.height_res_box_2).value()
        for boxes in layer_boxes.values():
            if boxes[key].value() == layer_res[res] // 2:
                boxes[key].blockSignals(True)
                boxes[key].setValue(new // 2)
                boxes[key].blockSignals(False)
        layer_res[res] = new
    update_layers()

window.width_res_sbox_2.valueChanged.connect(recenter_layers)
window.height_res_box_2.valueChanged.connect(recenter_layers)
video_player.sourceChanged.connect(update_layer_tabs)
update_layer_tabs()
update_layers()

class ThemeFilter(QObject):
    def eventFilter(self, obj, event):
        if event.type() in (
            QEvent.PaletteChange,
            QEvent.StyleChange,
        ):
            if obj == window.record_button:
                update_record_button()

            if obj in settings_widgets:
                obj.setPalette(app.palette())
                obj.update()

        return False


theme_filter = ThemeFilter()

window.record_button.installEventFilter(theme_filter)

settings_widgets = [window.settings_tab]
settings_widgets += window.settings_tab.findChildren(QWidget)

for widget in settings_widgets:
    widget.installEventFilter(theme_filter)


def refresh_settings_theme(palette=None):
    current_palette = app.palette()

    for widget in settings_widgets:
        widget.setPalette(current_palette)
        widget.style().unpolish(widget)
        widget.style().polish(widget)
        widget.update()


app.paletteChanged.connect(refresh_settings_theme)

refresh_settings_theme()

# ---------- Thanh nhạc dưới preview ----------

class JumpSlider(QSlider):
    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton:
            value = QStyle.sliderValueFromPosition(self.minimum(), self.maximum(), int(event.position().x()), self.width())
            self.setValue(value)
            self.sliderMoved.emit(value)
        super().mousePressEvent(event)

seek_bar = JumpSlider(Qt.Horizontal)
seek_bar.setFocusPolicy(Qt.NoFocus)
seek_bar.setRange(0, 0)

splitter = window.main_h_splitter
index = splitter.indexOf(window.video_preview_frame)
container = QWidget()
box = QVBoxLayout(container)
box.setContentsMargins(0, 0, 0, 0)
box.addWidget(window.video_preview_frame, 1)
start_label = QLabel("00:00:00")
start_label.setMinimumWidth(start_label.fontMetrics().horizontalAdvance("88:88:88"))
end_label = QLabel("00:00:00")
bar_row = QHBoxLayout()
bar_row.addWidget(start_label)
bar_row.addWidget(seek_bar)
bar_row.addWidget(end_label)
box.addLayout(bar_row)
splitter.insertWidget(index, container)

def format_hms(seconds):
    seconds = int(seconds)
    h = seconds // 3600
    m = seconds % 3600 // 60
    s = seconds % 60
    return f"{h:02d}:{m:02d}:{s:02d}"

def on_duration_for_bar(ms):
    seek_bar.setRange(0, ms)
    end_label.setText(format_hms(ms / 1000))

player.durationChanged.connect(on_duration_for_bar)

def update_seek_bar(seconds):
    start_label.setText(format_hms(seconds))
    if seek_bar.isSliderDown():
        return
    seek_bar.setValue(int(seconds * 1000))

seek_bar.sliderMoved.connect(player.setPosition)

# ---------- Đồng hồ mượt ----------
clock = {"pos": 0.0, "t": 0.0}

def current_time():
    """Vị trí phát hiện tại (giây). Đang phát thì tự nội suy giữa 2 lần nhạc báo vị trí."""
    if player.playbackState() != QMediaPlayer.PlayingState:
        return player.position() / 1000
    pos = clock["pos"] + (time.perf_counter() - clock["t"]) * player.playbackRate()
    if player.duration() > 0:
        pos = min(pos, player.duration() / 1000)
    return pos

def on_position_changed(ms):
    if shutting_down["on"]:
        return
    new = ms / 1000
    if player.playbackState() == QMediaPlayer.PlayingState:
        est = current_time()
        if abs(new - est) < 0.25:
            new = est + (new - est) * 0.2        # sai ít thì sửa dần, không giật lùi
    clock["pos"] = new                           # sai nhiều (tua nhạc) thì lấy luôn
    clock["t"] = time.perf_counter()
    if player.playbackState() != QMediaPlayer.PlayingState:
        timeline.set_position(ms / 1000)         # không phát: cập nhật như cũ
        if not timeline.dragging:
            timeline.jump_to_playhead_if_hidden()    # pause mà playhead khuất (vd kéo seek bar): kéo timeline theo
        update_seek_bar(ms / 1000)
        refresh_preview_text()
    elif not timeline.dragging:
        follow_timeline_with_lyrics(new)         # đang phát: lyrics panel theo dòng hiện tại

def on_playback_state(state):
    clock["pos"] = player.position() / 1000      # bấm play lại: bắt đầu tính từ vị trí thật
    clock["t"] = time.perf_counter()
    if state == QMediaPlayer.PlayingState:
        timeline.jump_to_playhead_if_hidden()    # playhead đang khuất màn hình: kéo timeline tới chỗ nó

@timed("tick")
def frame_tick():
    if player.playbackState() != QMediaPlayer.PlayingState:
        return
    now = current_time()
    timeline.set_position(now)
    update_seek_bar(now)
    grow_live_block(int(now * 1000))             # khối đang record cũng dài ra mượt
    refresh_preview_text()
    if not video_player.source().isEmpty():
        window.video_preview_frame.update()      # bảo đảm mỗi tick đều vẽ frame video mới nhất

player.positionChanged.connect(on_position_changed)
player.playbackStateChanged.connect(on_playback_state)

# ---------- Nhích playhead từng frame (mũi tên trái/phải trong timeline) ----------
VIDEO_FPS = 30                                   # 1 frame = 1 / VIDEO_FPS giây; đổi số này nếu video của bạn là 60fps...

def step_frame(direction):
    if rec["on"] or player.duration() <= 0:      # đang record hoặc chưa có nhạc: không làm gì
        return
    if player.playbackState() == QMediaPlayer.PlayingState:
        cur = current_time()                     # lấy vị trí nội suy trước khi pause cho chính xác
        player.pause()
    else:
        cur = timeline.position                  # đang pause: lấy vị trí playhead hiện tại
    frames = cur * VIDEO_FPS
    if direction > 0:
        target_frame = math.floor(frames + 0.25) + 1     # bám theo lưới frame để không bị trôi do làm tròn ms
    else:
        target_frame = math.ceil(frames - 0.25) - 1
    target = min(max(target_frame / VIDEO_FPS, 0.0), player.duration() / 1000)
    player.setPosition(int(round(target * 1000)))
    timeline.set_position(target)
    update_seek_bar(target)
    refresh_preview_text()

timeline.step_requested.connect(step_frame)
frame_timer = QTimer()
frame_timer.setTimerType(Qt.PreciseTimer)
frame_timer.setInterval(16)                      # ~60 lần mỗi giây
frame_timer.timeout.connect(frame_tick)
frame_timer.start()
app.aboutToQuit.connect(lambda: shutting_down.update(on=True))
app.aboutToQuit.connect(frame_timer.stop)      # thoát app: dừng timer trước khi Qt xoá widget

if PROFILE:
    _lag = {"last": time.perf_counter(), "max": 0.0}
    def _lag_tick():                              # đo GUI thread bị chặn bao lâu (đáng ra 10ms/lần)
        now = time.perf_counter()
        _lag["max"] = max(_lag["max"], now - _lag["last"] - 0.010)
        _lag["last"] = now
    def _prof_report():
        parts = [f"{k}: {n}/s avg {t / n * 1000:.1f}ms max {m * 1000:.0f}ms" for k, (n, t, m) in sorted(_prof.items())]
        print("[prof] " + " | ".join(parts) + f" | loop lag max {_lag['max'] * 1000:.0f}ms", flush=True)
        if not video_player.source().isEmpty():
            a, v = player.position(), video_player.position()
            print(f"[vsync] audio={a} video={v} drift={v - a}ms vstate={video_player.playbackState()} "
                  f"status={video_player.mediaStatus()} rate={video_player.playbackRate()} seeks={_vseeks[0]}", flush=True)
        _prof.clear()
        _lag["max"] = 0.0
    app.aboutToQuit.connect(lambda: (lag_timer.stop(), prof_timer.stop()))
    lag_timer = QTimer(); lag_timer.setTimerType(Qt.PreciseTimer); lag_timer.setInterval(10); lag_timer.timeout.connect(_lag_tick); lag_timer.start()
    prof_timer = QTimer(); prof_timer.setInterval(1000); prof_timer.timeout.connect(_prof_report); prof_timer.start()

def pre_roll():
    return window.step_in_sbox_2.value() / 1000      # ms -> giây

def break_hold():
    return window.step_out_sbox_2.value() / 1000

def row_times():
    starts, ends = {}, {}
    for text, start, end, row in blocks:
        starts[row] = min(start, starts.get(row, start))
        ends[row] = max(end, ends.get(row, end))
    return starts, ends


def has_signal(row):
    item = lyrics.item(row)
    return item is not None and bool(item.data(SIGNAL_ROLE))

CD_END_GAP = 0.5    # chấm cuối biến mất trước lúc hát bao nhiêu giây

CD_PREFIXES = ("cd", "cd2")          # tiền tố widget: Line 1 = cd_*, Line 2 = cd2_*

def cd_w(line, name):
    return getattr(window, f"{CD_PREFIXES[line]}_{name}")

def signal_lead(row):
    line = row % 2                   # row chẵn = Line 1, row lẻ = Line 2
    return cd_w(line, "count_sbox").value() + cd_w(line, "duration_sbox").value() / 1000 + CD_END_GAP

def appear_time(row, starts):
    if has_signal(row):
        return starts[row] - signal_lead(row)
    return starts[row] - pre_roll()    



def break_time(k, starts, ends):
    """Sau row k có khoảng dạo nhạc không? Có thì trả về lúc 2 line cuối bắt đầu fade out."""
    if k not in ends or (k + 1) not in starts:
        return None
    if starts[k + 1] - ends[k] < BREAK_GAP:
        return None
    # giữ break_hold() giây rồi fade out, nhưng phải fade xong trước lúc dòng kế tiếp hiện
    next_in = appear_time(k + 1, starts) if has_signal(k + 1) else starts[k + 1]
    t = min(ends[k] + break_hold(), next_in - FADE_OUT - FADE_IN)
    return max(t, ends[k])


def section_end_out(k, starts, ends, total):
    """Row k là line cuối của đoạn (trước dạo nhạc hoặc hết lời)? Có thì trả về lúc fade out."""
    if k not in ends:
        return None
    if k == total - 1:                       # hết lời
        return ends[k] + break_hold()
    return break_time(k, starts, ends)

def swap_time(k, starts, ends):
    """Lúc line k đã hát được REPLACE_AT phần: line cũ cùng ngăn bắt đầu đổi."""
    return starts[k] + REPLACE_AT * (ends[k] - starts[k])

def planned_show_in(n, starts, ends):
    """Lúc row n fade in theo thứ tự các dòng trước nó. None nếu không đoán được (thiếu dòng trước)."""
    if n < 2:
        if 0 not in starts:
            return None
        return appear_time(0, starts)        # 2 line đầu hiện trước lúc hát
    bt = break_time(n - 1, starts, ends)     # n là line đầu của đoạn mới
    if bt is not None:
        return max(appear_time(n, starts), bt + FADE_OUT)
    bt = break_time(n - 2, starts, ends)     # n là line thứ hai của đoạn mới
    if bt is not None:
        return max(appear_time(n - 1, starts), bt + FADE_OUT)
    if (n - 1) not in starts or (n - 1) not in ends:
        return None                          # line trước chưa record
    return swap_time(n - 1, starts, ends) + FADE_OUT      # hiện sau khi line cũ mờ xong


def show_in(n, starts, ends):
    """Lúc row n bắt đầu fade in. None nếu dòng này chưa record (không hiện)."""
    if not starts:
        return -1e9 if n < 2 else None       # chưa record gì: hiện 2 dòng đầu để căn layout
    if n not in starts:
        return None                          # dòng này chưa record: không hiện
    t = planned_show_in(n, starts, ends)
    if t is None:                            # không có dòng trước để dựa vào: hiện ngay trước lúc hát
        t = appear_time(n, starts)
    return t


def planned_show_out(r, starts, ends, total):
    t = section_end_out(r, starts, ends, total)        # r là line cuối của đoạn
    if t is None and r in ends and (r + 1) not in starts:
        t = ends[r] + break_hold()                     # line cuối của cụm đã record (dòng kế chưa record): giữ một lúc rồi mờ
    if t is not None:
        return t
    t = section_end_out(r + 1, starts, ends, total)    # r là line kế cuối của đoạn
    if t is None and (r + 1) in ends and (r + 2) not in starts:
        t = ends[r + 1] + break_hold()                  # line cuối đã record (Line 1 hay Line 2 đều vậy): line cũ đợi nó, rồi mờ chung một lượt
    if t is not None:
        return t
    if r + 2 < total and (r + 1) in starts and (r + 1) in ends:      # bình thường: fade khi line kế hát được REPLACE_AT
        return swap_time(r + 1, starts, ends)
    return None


def show_out(r, starts, ends, total):
    """Lúc row r bắt đầu fade out."""
    t = planned_show_out(r, starts, ends, total)
    if t is None and r in ends:              # không có gì thay thế dòng này: giữ một lúc rồi mờ như lời cuối
        t = ends[r] + break_hold()
    return t


def slot_state(slot, now, starts, ends, total):
    """Trả về (row đang hiện ở slot, độ mờ) tại thời điểm now.
    Slot 0 chứa các row chẵn, slot 1 chứa các row lẻ."""
    for r in range(slot, total, 2):
        t_in = show_in(r, starts, ends)
        if t_in is None:
            continue                         # dòng chưa record: bỏ qua, xem dòng kế của ngăn này
        if t_in > now:
            break
        alpha = 1.0 if FADE_IN <= 0 else min(1.0, (now - t_in) / FADE_IN)
        t_out = show_out(r, starts, ends, total)
        if t_out is not None and now >= t_out:
            if FADE_OUT <= 0:
                continue
            alpha = min(alpha, 1.0 - (now - t_out) / FADE_OUT)
            if alpha <= 0:
                continue
        return r, alpha
    return slot, 0.0


def row_segments(row):
    if row >= lyrics.count():
        return "", []
    row_blocks = sorted((b for b in blocks if b[3] == row), key=lambda b: b[1])
    if not row_blocks:
        return lyrics.item(row).text(), []
    units = row_units(row, len(row_blocks))
    ends_word = [u[1] for u in units] if units else [True] * len(row_blocks)
    full = ""
    segments = []
    for i, (text, start, end, _) in enumerate(row_blocks):
        segments.append((full, text, start, end))
        full += text
        if ends_word[i] and i < len(row_blocks) - 1:
            full += " "
    return full, segments    

def countdown_state(now, starts, ends):
    """Trả về list các countdown đang hiện (mỗi cái: row, visible, total, alpha, last_alpha, text)."""
    active = []
    for row in sorted(starts):
        if not has_signal(row):
            continue
        line = row % 2
        total = cd_w(line, "count_sbox").value()
        fade = cd_w(line, "transition_box").currentIndex() == 1      # 0 = None, 1 = Fade
        t_in = appear_time(row, starts)      # countdown tự bắt đầu trước lúc hát signal_lead() giây, không phụ thuộc lúc dòng lyrics hiện
        end = starts[row] - CD_END_GAP
        if not (t_in <= now < end):
            continue
        remain = end - now
        visible = min(total, math.ceil(remain))
        if fade:
            alpha = min(1.0, (now - t_in) / CD_FADE)
            last_alpha = max(0.0, min(1.0, (remain - (visible - 1)) / CD_FADE))
        else:
            alpha = 1.0
            last_alpha = 1.0
        active.append({"row": row, "visible": visible, "total": total,
                       "alpha": alpha, "last_alpha": last_alpha})
    return active

def record_rows():                       #hàm xử lí khi trong record mode
    units = rec["units"]
    if rec["holding"] and rec["live_last"]:
        return rec["live"][3]
    if rec["index"] < len(units):
        return units[rec["index"]][0]
    return units[-1][0]

def record_line(row):
    ks = [k for k in range(len(rec["units"])) if rec["units"][k][0] == row]
    cur = rec["index"] - 1
    full = ""
    pieces = []
    for n, k in enumerate(ks):
        _, text, ends_word = rec["units"][k]
        if k < cur:
            state = 2
        elif k == cur:
            state = 1
        else:
            state = 0
        pieces.append((full, text, state))
        full += text
        if ends_word and n < len(ks) - 1:
            full += " "
    return full, pieces


def show_time(now, starts, ends):
    """Puts the preview in the state it has at time `now` (seconds).
    Used by the live preview and by Export Video Overlay."""
    preview = window.video_preview_frame
    for i in (0, 1):
        row, alpha = slot_state(i, now, starts, ends, lyrics.count())
        text, segments = row_segments(row)
        preview.set_line(i, text, segments)
        preview.set_line_row(i, row)
        preview.set_alpha(i, alpha)
    preview.set_countdowns(countdown_state(now, starts, ends))
    preview.set_time(now)

@timed("refresh_text")
def refresh_preview_text(*args):
    if shutting_down["on"]:
        return
    now = current_time()
    preview = window.video_preview_frame
    if rec["on"]:
        row = record_rows()
        key = (row, rec["index"])
        if key == rec.get("shown"):
            return
        rec["shown"] = key
        for i in (0, 1):
            text, pieces = record_line(row + i)
            preview.set_line(i, text, [])
            preview.set_line_row(i, row + i)
            preview.set_alpha(i, 1.0)
            preview.set_record_pieces(i, pieces)
        preview.set_countdowns([])
        preview.set_time(now)
        return
    starts, ends = row_times()
    show_time(now, starts, ends)

lyrics.model().rowsInserted.connect(refresh_preview_text)
lyrics.model().rowsRemoved.connect(refresh_preview_text)
lyrics.model().modelReset.connect(refresh_preview_text)

window.step_in_sbox_2.valueChanged.connect(refresh_preview_text)
window.step_out_sbox_2.valueChanged.connect(refresh_preview_text)

#player.positionChanged.connect(refresh_preview_text)
refresh_preview_text()

cd_colors = [{"fill": QColor(255, 255, 255), "stroke": QColor(0, 0, 0)} for _ in CD_PREFIXES]
cd_images = [{"path": "", "pixmap": None} for _ in CD_PREFIXES]

def update_countdown_style(*args):
    for line in (0, 1):
        use_char = cd_w(line, "color_mode_box").currentIndex() == 1
        cd_w(line, "color_button").setEnabled(not use_char)
        mode = cd_w(line, "type_box").currentIndex()          # 0 = Default, 1 = Custom Image, 2 = Countdown Numbers, 3 = Countdown Numbers (Line)
        window.video_preview_frame.set_countdown_style(line, {
            "x": cd_w(line, "x_sbox").value(), "y": cd_w(line, "y_sbox").value(),
            "size": cd_w(line, "size_sbox").value(),
            "fill": cd_colors[line]["fill"], "stroke": cd_colors[line]["stroke"],
            "stroke_w": cd_w(line, "stroke_w_sbox").value(),
            "use_char": use_char, "mode": mode,
            "pixmap": cd_images[line]["pixmap"] if mode == 1 else None,
            "direction": cd_w(line, "direction_box").currentIndex(),
            "font": cd_w(line, "font_box").currentFont().family(),
            "font_size": cd_w(line, "font_size_sbox").value(),
            "bold": cd_w(line, "bold_checkbox").isChecked(),
            "italic": cd_w(line, "italic_checkbox").isChecked(),
        })
    refresh_preview_text()

def pick_cd_color(line, key):
    color = QColorDialog.getColor(cd_colors[line][key], window, "Choose color")
    if color.isValid():
        cd_colors[line][key] = color
        cd_w(line, "color_button" if key == "fill" else "stroke_button").setStyleSheet(f"background-color: {color.name()};")
        update_countdown_style()
        on_setting_changed()

def load_cd_image(line, path):
    pixmap = QPixmap(path)
    if pixmap.isNull():
        return False
    cd_images[line]["path"] = path
    cd_images[line]["pixmap"] = pixmap
    cd_w(line, "image_label").setText(os.path.basename(path))
    return True

def pick_cd_image(line):
    path, _ = QFileDialog.getOpenFileName(
        window, "Choose countdown image", "",
        "Images (*.png *.jpg *.jpeg *.bmp *.gif *.webp);;All files (*)")
    if not path:
        return
    if not load_cd_image(line, path):
        QMessageBox.warning(window, "Countdown image", "Can't open this image.")
        return
    update_countdown_style()
    on_setting_changed()

def update_cd_type(line):
    mode = cd_w(line, "type_box").currentIndex()
    image, numbers, single = mode == 1, mode in (2, 3), mode == 2     # numbers = có dùng font/chữ số; single = chỉ 1 hình tròn
    cd_w(line, "image_button").setEnabled(image)
    cd_w(line, "image_label").setEnabled(image)
    for name in ("font_label", "font_box", "font_size_label", "font_size_sbox",
                 "font_style_label", "bold_checkbox", "italic_checkbox"):
        cd_w(line, name).setEnabled(numbers)                  # chỉ dùng cho Countdown Numbers
    cd_w(line, "direction_label").setEnabled(not single)      # Countdown Numbers chỉ có 1 hình tròn nên không có hướng
    cd_w(line, "direction_box").setEnabled(not single)

for line in (0, 1):
    cd_w(line, "font_box").setCurrentFont(QFont("Noto Sans"))
    for key, name in (("fill", "color_button"), ("stroke", "stroke_button")):
        button = cd_w(line, name)
        button.setStyleSheet(f"background-color: {cd_colors[line][key].name()};")
        button.clicked.connect(lambda checked=False, l=line, k=key: pick_cd_color(l, k))
    for name in ("x_sbox", "y_sbox", "size_sbox", "stroke_w_sbox", "font_size_sbox"):
        cd_w(line, name).valueChanged.connect(update_countdown_style)
    for name in ("color_mode_box", "type_box", "direction_box"):
        cd_w(line, name).currentIndexChanged.connect(update_countdown_style)
    cd_w(line, "font_box").currentFontChanged.connect(update_countdown_style)
    cd_w(line, "bold_checkbox").toggled.connect(update_countdown_style)
    cd_w(line, "italic_checkbox").toggled.connect(update_countdown_style)
    cd_w(line, "transition_box").currentIndexChanged.connect(refresh_preview_text)
    cd_w(line, "count_sbox").valueChanged.connect(refresh_preview_text)
    cd_w(line, "duration_sbox").valueChanged.connect(refresh_preview_text)
    cd_w(line, "image_button").clicked.connect(lambda checked=False, l=line: pick_cd_image(l))
    cd_w(line, "type_box").currentIndexChanged.connect(lambda *a, l=line: update_cd_type(l))
    update_cd_type(line)
update_countdown_style()

# ---------- Character Indicator ----------
def row_has_ci(row):
    item = lyrics.item(row)
    return item is not None and bool(item.data(CI_ROLE))

window.video_preview_frame.ci_provider = row_has_ci

def update_ci_style(*args):
    custom = window.ci_type_box.currentIndex() == 1
    pixmap = ci_image["pixmap"] if custom else None
    window.video_preview_frame.set_ci_pixmap(pixmap)
    window.video_preview_frame.set_ci_style(window.ci_size_sbox.value(), window.ci_stroke_sbox.value())
    window.video_preview_frame.set_ci_align(window.ci_alignment_box.currentIndex())

window.ci_alignment_box.currentIndexChanged.connect(update_ci_style)
window.ci_size_sbox.valueChanged.connect(update_ci_style)
window.ci_stroke_sbox.valueChanged.connect(update_ci_style)
update_ci_style()

def load_ci_image(path):
    pixmap = QPixmap(path)
    if pixmap.isNull():
        return False
    ci_image["path"] = path
    ci_image["pixmap"] = pixmap
    window.ci_image_label.setText(os.path.basename(path))
    return True

def set_ci_image(path):
    """Đặt ảnh CI theo path; path rỗng hoặc mở không được thì về (none)."""
    if path and load_ci_image(path):
        return
    ci_image["path"] = ""
    ci_image["pixmap"] = None
    window.ci_image_label.setText(CI_LABEL_DEFAULT)

def pick_ci_image():
    path, _ = QFileDialog.getOpenFileName(
        window, "Choose character indicator image", "",
        "Images (*.png *.jpg *.jpeg *.bmp *.gif *.webp);;All files (*)")
    if not path:
        return
    if not load_ci_image(path):
        QMessageBox.warning(window, "Character Indicator", "Can't open this image.")
        return
    update_ci_style()
    on_setting_changed()

window.ci_image_button.clicked.connect(pick_ci_image)

def update_ci_type(*args):
    custom = window.ci_type_box.currentIndex() == 1
    window.ci_image_button.setEnabled(custom)
    window.ci_image_label.setEnabled(custom)
    window.ci_stroke_sbox.setEnabled(not custom)
    window.ci_stroke_label.setEnabled(not custom)

window.ci_type_box.currentIndexChanged.connect(update_ci_type)
window.ci_type_box.currentIndexChanged.connect(update_ci_style)
update_ci_type()

def update_transition(*args):
    global FADE_IN, FADE_OUT
    fade = window.transition_type_box.currentIndex() == 1       # 0 = Default (cắt), 1 = Fade
    window.transition_duration_sbox.setEnabled(fade)
    if fade:
        FADE_OUT = FADE_IN = window.transition_duration_sbox.value() / 1000 / 2
    else:
        FADE_OUT = FADE_IN = 0.0
    refresh_preview_text()

window.transition_type_box.currentIndexChanged.connect(update_transition)
window.transition_duration_sbox.valueChanged.connect(update_transition)
update_transition()

# ---------- Advanced (lưu / nạp) ----------
adv_spins = {"transition_duration": "transition_duration_sbox"}      # key lưu trong file -> tên widget
adv_combos = {"transition_type": "transition_type_box"}
for _p in CD_PREFIXES:           # Line 1 giữ key cũ (cd_x, cd_count...), Line 2 là cd2_x, cd2_count...
    for _key, _name in (("duration", "duration_sbox"), ("count", "count_sbox"), ("x", "x_sbox"), ("y", "y_sbox"),
                        ("size", "size_sbox"), ("stroke_w", "stroke_w_sbox"), ("font_size", "font_size_sbox")):
        adv_spins[f"{_p}_{_key}"] = f"{_p}_{_name}"
    for _key, _name in (("type", "type_box"), ("color_mode", "color_mode_box"),
                        ("transition", "transition_box"), ("direction", "direction_box")):
        adv_combos[f"{_p}_{_key}"] = f"{_p}_{_name}"

def read_advanced_settings():
    d = {key: getattr(window, name).value() for key, name in adv_spins.items()}
    d.update({key: getattr(window, name).currentIndex() for key, name in adv_combos.items()})
    for line, p in enumerate(CD_PREFIXES):
        d[f"{p}_fill"] = cd_colors[line]["fill"].name()
        d[f"{p}_stroke"] = cd_colors[line]["stroke"].name()
        d[f"{p}_font"] = cd_w(line, "font_box").currentFont().family()
        d[f"{p}_bold"] = cd_w(line, "bold_checkbox").isChecked()
        d[f"{p}_italic"] = cd_w(line, "italic_checkbox").isChecked()
    return d

def apply_advanced_settings(d):
    # chặn signal để khỏi vẽ lại preview nhiều lần khi nạp từng ô
    widgets = [getattr(window, n) for n in list(adv_spins.values()) + list(adv_combos.values())]
    for line in (0, 1):
        widgets += [cd_w(line, "font_box"), cd_w(line, "bold_checkbox"), cd_w(line, "italic_checkbox")]
    for w in widgets:
        w.blockSignals(True)
    for key, name in adv_spins.items():
        if key in d:
            getattr(window, name).setValue(d[key])
    for key, name in adv_combos.items():
        if key in d:
            getattr(window, name).setCurrentIndex(d[key])
    if d and "cd_direction" not in d:
        window.cd_direction_box.setCurrentIndex(1)       # project cũ (chưa có Direction): giữ kiểu cũ, chấm bên phải biến mất trước
    for line, p in enumerate(CD_PREFIXES):
        if f"{p}_font" in d:
            cd_w(line, "font_box").setCurrentFont(QFont(d[f"{p}_font"]))
        if f"{p}_bold" in d:
            cd_w(line, "bold_checkbox").setChecked(d[f"{p}_bold"])
        if f"{p}_italic" in d:
            cd_w(line, "italic_checkbox").setChecked(d[f"{p}_italic"])
    for w in widgets:
        w.blockSignals(False)
    for line, p in enumerate(CD_PREFIXES):
        for key, name in (("fill", "color_button"), ("stroke", "stroke_button")):
            if f"{p}_{key}" in d:
                cd_colors[line][key] = QColor(d[f"{p}_{key}"])
                cd_w(line, name).setStyleSheet(f"background-color: {cd_colors[line][key].name()};")
        update_cd_type(line)        # bật/tắt ô theo Type (blockSignals nên phải gọi tay)
    update_countdown_style()        # đồng bộ preview + bật/tắt nút màu theo chế độ
    update_ci_style()               # Character Indicator cũng phải cập nhật lại
    update_transition()             # nạp xong thì áp lại kiểu chuyển dòng

# ---------- Lyrics panel <-> Timeline ----------
def row_at_time(seconds):
    """Dòng đang ở vị trí này = dòng đã bắt đầu hát gần nhất. None nếu chưa tới dòng nào."""
    starts, _ = row_times()
    best = None
    for row, start in starts.items():
        if row < lyrics.count() and start <= seconds and (best is None or start > starts[best]):
            best = row
    return best

def on_lyrics_clicked(item):
    """Bấm vào 1 dòng lyrics: dừng nhạc, nhảy playhead tới đầu dòng đó (nếu đã record)."""
    if rec["on"] or QApplication.keyboardModifiers() != Qt.NoModifier:
        return                                   # đang record, hoặc đang giữ Ctrl/Shift để chọn nhiều dòng
    player.pause()
    start = row_times()[0].get(lyrics.row(item))
    if start is None:
        return                                   # dòng chưa record: chỉ dừng nhạc
    timeline.position = start
    timeline.follow_mode = "center"              # để timeline cuộn tới và đặt playhead ra giữa
    timeline.update_view()
    player.setPosition(int(start * 1000))

def follow_timeline_with_lyrics(seconds):
    """Rê chuột trên timeline: lyrics panel chọn và cuộn tới dòng tương ứng."""
    if rec["on"]:
        return
    row = row_at_time(seconds)
    if row is None or row == lyrics.currentRow():
        return
    lyrics.setCurrentRow(row)
    lyrics.scrollToItem(lyrics.item(row), QAbstractItemView.PositionAtCenter)

lyrics.itemClicked.connect(on_lyrics_clicked)


# ================ Undo / Redo cho Settings ==================
SETTINGS_MERGE = 0.7      # các thay đổi cách nhau dưới 0.7s gộp thành 1 bước undo
settings_hist = {"baseline": None, "last": 0.0, "applying": False}

def read_all_settings():
    store_current_character()
    return {
        "basic": read_basic_settings(),
        "advanced": read_advanced_settings(),
        "stroke_fx": read_stroke_fx_settings(),
        "characters": [{"name": c["name"], "settings": dict(c["settings"])} for c in characters_to_list()],
        "current_character": char_state["current"],
        "layers": read_layers(),
    }

def sync_settings_baseline():
    settings_hist["baseline"] = read_all_settings()

def apply_all_settings(d):
    settings_hist["applying"] = True          # chặn on_setting_changed khi đang nạp
    try:
        load_characters(d["characters"], d["current_character"])
        apply_basic_settings(d["basic"])
        apply_advanced_settings(d["advanced"])
        apply_stroke_fx_settings(d.get("stroke_fx") or {})
        apply_layers(d.get("layers") or {})
    finally:
        settings_hist["applying"] = False
    settings_hist["last"] = 0.0
    sync_settings_baseline()

def on_setting_changed(*args):
    if settings_hist["applying"] or settings_hist["baseline"] is None:
        return
    now = time.monotonic()
    if now - settings_hist["last"] > SETTINGS_MERGE:        # bắt đầu một đợt chỉnh mới
        snap = take_snapshot()
        snap["settings"] = settings_hist["baseline"]        # settings TRƯỚC khi đổi
        history["undo"].append(snap)
        if len(history["undo"]) > HISTORY_LIMIT:
            history["undo"].pop(0)
        history["redo"].clear()
    settings_hist["last"] = now
    sync_settings_baseline()

def reset_settings_history():
    history["undo"].clear()
    history["redo"].clear()
    settings_hist["last"] = 0.0
    sync_settings_baseline()

for name in (list(basic_spins.values()) + list(adv_spins.values())
             + ["font_size_sbox", "font_aspect_sbox",
                "ci_size_sbox", "ci_stroke_sbox",
                "unsung_lyrics_stroke_w_sbox", "sung_lyrics_stroke_w_sbox",
                "unsung_lyrics_stroke_angle_sbox", "sung_lyrics_stroke_angle_sbox",
                "unsung_lyrics_shadow_x_sbox", "unsung_lyrics_shadow_y_sbox",
                "sung_lyrics_shadow_x_sbox", "sung_lyrics_shadow_y_sbox"]):
    getattr(window, name).valueChanged.connect(on_setting_changed)
for name in adv_combos.values():
    getattr(window, name).currentIndexChanged.connect(on_setting_changed)
window.align_mode_box.currentIndexChanged.connect(on_setting_changed)
for _line in (0, 1):
    cd_w(_line, "font_box").currentFontChanged.connect(on_setting_changed)
    cd_w(_line, "bold_checkbox").toggled.connect(on_setting_changed)
    cd_w(_line, "italic_checkbox").toggled.connect(on_setting_changed)
window.font_change_box.currentFontChanged.connect(on_setting_changed)
window.bold_checkbox.toggled.connect(on_setting_changed)
window.italic_checkbox.toggled.connect(on_setting_changed)
window.ci_type_box.currentIndexChanged.connect(on_setting_changed)
window.ci_alignment_box.currentIndexChanged.connect(on_setting_changed)
window.unsung_lyrics_adv_stroke_check.toggled.connect(on_setting_changed)
window.sung_lyrics_adv_stroke_check.toggled.connect(on_setting_changed)
window.rtl_check_2.toggled.connect(on_setting_changed)

sync_settings_baseline()      # chụp mốc đầu tiên, để ở CUỐI khối



# ---------- Hỏi về tự kiểm tra bản mới (lần đầu mở app) ----------
def ask_auto_check_updates():
    global auto_check_updates
    if app_settings.get("update_question_asked", False):     # đã trả lời "Yes" hoặc "Don't ask again" rồi thì không hỏi nữa
        return

    box = QMessageBox(window)
    box.setIcon(QMessageBox.Question)
    box.setWindowTitle("Check for updates")
    box.setText("Do you want the program to check for updates automatically on startup?")
    box.setInformativeText("You can change this in Edit > Preferences.")
    yes_button = box.addButton("Yes", QMessageBox.YesRole)
    no_button = box.addButton("No", QMessageBox.NoRole)
    dont_ask_button = box.addButton("Don't ask again", QMessageBox.ActionRole)
    box.setDefaultButton(yes_button)                         # bấm Enter = Yes
    box.setEscapeButton(no_button)                           # bấm Esc hoặc nút X = No (hỏi lại lần sau)
    box.exec()

    clicked = box.clickedButton()
    if clicked == yes_button:
        auto_check_updates = True
    elif clicked == dont_ask_button:
        auto_check_updates = False
    else:                                                    # "No": không lưu gì cả, lần sau mở app sẽ hỏi lại
        return
    app_settings["auto_check_updates"] = auto_check_updates
    app_settings["update_question_asked"] = True             # nhớ là đã hỏi xong, đừng hỏi nữa
    save_settings(app_settings)

def startup_tasks():
    ask_auto_check_updates()                                 # lần đầu thì hỏi, các lần sau tự bỏ qua
    if auto_check_updates:
        check_for_updates(silent=True)                       # tự kiểm tra, chỉ báo khi có bản mới

# ---------- Hiện cửa sổ ----------
window.show()
QTimer.singleShot(0, startup_tasks)                          # đợi cửa sổ hiện ra rồi mới làm
sys.exit(app.exec())
