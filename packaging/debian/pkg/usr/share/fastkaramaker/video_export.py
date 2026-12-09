# SPDX-License-Identifier: GPL-3.0-or-later
"""Windows for "Export Video Overlay" and "Export Video" (the ffmpeg details are in overlay_formats.py)."""
import os
import shutil
import subprocess
import time
from html import escape

from PySide6.QtCore import Qt, QTimer, QProcess, QSettings, QProcessEnvironment
from PySide6.QtGui import QColor, QFont, QPalette
from PySide6.QtWidgets import (QApplication, QFileDialog, QDialog, QVBoxLayout, QHBoxLayout, QFormLayout, QLabel, QComboBox,
                               QDoubleSpinBox, QPushButton, QProgressBar, QColorDialog, QMessageBox,
                               QCheckBox, QTabWidget, QWidget, QFrame, QScrollArea)

import overlay_formats as F


def clean_process_environment():
    """Same as F.ffmpeg_environment(), but in the form a QProcess wants."""
    env = QProcessEnvironment()
    for name, value in F.ffmpeg_environment().items():
        env.insert(name, value)
    return env

# A text color closer than this (in RGB distance) to the Key Color gets a warning
KEY_WARN_DISTANCE = 90


def color_distance(a, b):
    return ((a.red() - b.red()) ** 2 + (a.green() - b.green()) ** 2 + (a.blue() - b.blue()) ** 2) ** 0.5


GPU_HINT = "GPU encoding is much faster. At the same quality the file can be a little bigger than with the CPU."


def fill_encoder_box(box, base_fmt, gpu_map, cpu_name_fallback=""):
    """Fill the "Encoder:" list for a format: the CPU first, then every GPU encoder that works here.
    The previous choice is kept when the new format has it too."""
    previous = box.currentData()
    box.blockSignals(True)
    box.clear()
    if base_fmt is not None:
        box.addItem(f"CPU ({base_fmt['encoder']})", "cpu")
        for gpu in gpu_map.get(base_fmt["id"], []):
            box.addItem(f"{gpu['label']} ({gpu['encoder']})", gpu["id"])
        index = box.findData(previous)
        box.setCurrentIndex(index if index >= 0 else 0)
    box.setEnabled(box.count() > 1)
    box.blockSignals(False)


def chosen_gpu(box, base_fmt, gpu_map):
    if base_fmt is None:
        return None
    for gpu in gpu_map.get(base_fmt["id"], []):
        if gpu["id"] == box.currentData():
            return gpu
    return None


_remembered_ffmpeg = {"label": None}      # the ffmpeg chosen last time, so the next dialog starts with it


def load_custom_ffmpegs():
    """Paths of the ffmpeg programs the user added with the "Add..." button (kept between runs)."""
    value = QSettings("FastKaraMaker", "ffmpeg").value("custom_paths", [])
    if isinstance(value, str):
        value = [value]
    return [p for p in (value or []) if isinstance(p, str)]


def save_custom_ffmpegs(paths):
    QSettings("FastKaraMaker", "ffmpeg").setValue("custom_paths", list(paths))


CUSTOM_PREFIX = "Custom: "


class FfmpegChoice:
    """Shared by both dialogs: the "ffmpeg:" list (the system ffmpeg, and any ffmpeg the user adds)
    and what depends on it (the encoders of that ffmpeg and which of them can use the GPU)."""

    def init_ffmpeg(self, form):
        self.ffmpeg_box = QComboBox()
        self.ffmpeg_add = QPushButton("Add...")
        self.ffmpeg_add.setToolTip("Choose another ffmpeg program on this computer")
        self.ffmpeg_remove = QPushButton("Remove")
        self.ffmpeg_remove.setToolTip("Forget this ffmpeg (the file itself is not deleted)")
        row = QHBoxLayout()
        row.addWidget(self.ffmpeg_box, 1)
        row.addWidget(self.ffmpeg_add)
        row.addWidget(self.ffmpeg_remove)
        form.addRow("ffmpeg:", row)
        self.ffmpeg_add.clicked.connect(self.add_ffmpeg)
        self.ffmpeg_remove.clicked.connect(self.remove_ffmpeg)
        self.fill_ffmpeg_box(_remembered_ffmpeg["label"])
        self.load_ffmpeg()

    def fill_ffmpeg_box(self, select_label):
        custom = [(CUSTOM_PREFIX + p, (p,)) for p in load_custom_ffmpegs() if os.path.isfile(p)]
        self.ffmpeg_options = F.list_ffmpegs() + custom
        self.ffmpeg_box.blockSignals(True)
        self.ffmpeg_box.clear()
        for label, _ in self.ffmpeg_options:
            self.ffmpeg_box.addItem(label)
        index = self.ffmpeg_box.findText(select_label or "")
        self.ffmpeg_box.setCurrentIndex(index if index >= 0 else 0)
        self.ffmpeg_box.blockSignals(False)
        self.update_ffmpeg_buttons()

    def update_ffmpeg_buttons(self):
        self.ffmpeg_remove.setVisible(self.ffmpeg_box.currentText().startswith(CUSTOM_PREFIX))

    def add_ffmpeg(self):
        path, _ = QFileDialog.getOpenFileName(self, "Choose an ffmpeg program")
        if not path:
            return
        try:
            out = subprocess.run([path, "-version"], capture_output=True, text=True, timeout=15,
                                 env=F.ffmpeg_environment())
            good = out.returncode == 0 and "ffmpeg" in out.stdout.lower()
        except (OSError, subprocess.SubprocessError):
            good = False
        if not good:
            QMessageBox.warning(self, "Add ffmpeg", "That file does not look like a working ffmpeg program.")
            return
        paths = load_custom_ffmpegs()
        if path not in paths:
            paths.append(path)
            save_custom_ffmpegs(paths)
        self.fill_ffmpeg_box(CUSTOM_PREFIX + path)
        self.on_ffmpeg_changed()

    def remove_ffmpeg(self):
        label = self.ffmpeg_box.currentText()
        if not label.startswith(CUSTOM_PREFIX):
            return
        path = label[len(CUSTOM_PREFIX):]
        save_custom_ffmpegs([p for p in load_custom_ffmpegs() if p != path])
        self.fill_ffmpeg_box(None)
        self.on_ffmpeg_changed()

    def load_ffmpeg(self):
        index = self.ffmpeg_box.currentIndex()
        if not 0 <= index < len(self.ffmpeg_options):
            self.ffmpeg, self.encoders, self.gpu = None, set(), {}
            self.update_gpu_hint()
            return
        label, command = self.ffmpeg_options[index]
        _remembered_ffmpeg["label"] = label
        QApplication.setOverrideCursor(Qt.WaitCursor)        # testing the GPU encoders takes a moment
        try:
            self.ffmpeg = command
            self.encoders = F.available_encoders(command)
            self.gpu = F.available_gpu_encoders(command, self.encoders)
        finally:
            QApplication.restoreOverrideCursor()
        self.update_gpu_hint()

    def make_note_label(self, text, light_color, dark_color):
        """A wrapped, colored one-paragraph label. Two colors because the app has a Light and a Dark theme."""
        label = QLabel()
        label.setWordWrap(True)
        label.setTextFormat(Qt.RichText)
        label.setOpenExternalLinks(True)                       # clicking a link opens the browser
        dark = self.palette().window().color().lightness() < 128
        color = QColor(dark_color if dark else light_color)
        palette = label.palette()
        for role in (QPalette.WindowText, QPalette.Link, QPalette.LinkVisited):
            palette.setColor(role, color)
        label.setPalette(palette)
        label.setText(text)
        return label

    def init_gpu_hint(self, form):
        """Two lines under the ffmpeg row: a soft red warning (driver does not fit this ffmpeg)
        and a soft green note (GPU encoding works). Only one of them is visible at a time."""
        self.gpu_hint = self.make_note_label(
            "GPU encoding is unavailable: Your NVIDIA driver is not compatible with this version of FFmpeg. "
            'Click "Add..." to use another FFmpeg version, or '
            f'<a href="{F.FFMPEG_DOWNLOAD_URL}"><b><i>download a suitable version here first</i></b></a>. '
            "CPU export still works.", "#B04A4A", "#E08A8A")
        self.gpu_ok = self.make_note_label(
            "GPU encoding is supported. This FFmpeg version is compatible with your graphics card's driver.",
            "#3B7D4F", "#7CC58F")
        form.addRow(self.gpu_hint)
        form.addRow(self.gpu_ok)
        self.update_gpu_hint()

    def update_gpu_hint(self):
        hint = getattr(self, "gpu_hint", None)
        if hint is None:                                       # this dialog has no hint lines
            return
        problem = bool(self.ffmpeg) and F.nvenc_version_problem(self.ffmpeg)
        hint.setVisible(problem)
        self.gpu_ok.setVisible(bool(self.gpu) and not problem)

    def on_ffmpeg_changed(self, *args):
        self.update_ffmpeg_buttons()
        self.load_ffmpeg()
        self.fill_formats()
        self.on_format_changed()


class ExportOverlayDialog(QDialog, FfmpegChoice):
    """The popup with two tabs (Export / What to Choose) and the buttons."""

    def __init__(self, parent, width, height, text_colors, has_audio, settings_key=None):
        super().__init__(parent)
        self.setWindowTitle("Export Video Overlay")
        self.setMinimumWidth(520)
        self.setMaximumHeight(int(self.screen().availableGeometry().height() * 0.9))   # never taller than the screen
        self.video_w = width
        self.video_h = height
        self.text_colors = text_colors            # list of QColor used by the lyrics
        self.has_audio = has_audio
        self.ffmpeg, self.encoders, self.gpu = None, set(), {}       # set by init_ffmpeg()
        self.with_audio = False                   # set to True when "Export with Audio" is pressed
        self.custom_key = QColor(255, 128, 0)
        self.settings_key = QColor(settings_key) if settings_key is not None else QColor(0, 255, 0)   # Key Color of the settings panel
        self.custom_index = len(F.KEY_COLORS) + 1       # 0 = Settings Key Color, then the presets, then Custom...
        self.last_key_index = 0

        layout = QVBoxLayout(self)

        # ---- Two tabs: "Export" (the settings) and "What to Choose" (the guide) ----
        tabs = QTabWidget()
        layout.addWidget(tabs)
        export_page = QWidget()
        export_layout = QVBoxLayout(export_page)      # everything of the "Export" tab goes in here
        tabs.addTab(export_page, "Export")
        tabs.addTab(self.build_choose_page(), "What to Choose")

        form = QFormLayout()
        export_layout.addLayout(form)

        # ---- Resolution (display only) ----
        form.addRow("Video resolution:", QLabel(f"{width} x {height}  (from Settings)"))

        # ---- FPS ----
        self.fps_box = QComboBox()
        for label, _, _ in F.FPS_PRESETS:
            self.fps_box.addItem(label)
        self.fps_box.addItem("Custom...")
        self.fps_box.setCurrentIndex(F.DEFAULT_FPS_INDEX)
        self.fps_custom = QDoubleSpinBox()
        self.fps_custom.setRange(1.0, 240.0)
        self.fps_custom.setDecimals(3)
        self.fps_custom.setValue(30.0)
        self.fps_custom.setVisible(False)
        fps_row = QHBoxLayout()
        fps_row.addWidget(self.fps_box, 1)
        fps_row.addWidget(self.fps_custom)
        form.addRow("FPS:", fps_row)

        self.init_ffmpeg(form)

        # ---- Format (two groups, headers cannot be selected) ----
        self.format_box = QComboBox()
        self.fill_formats()
        form.addRow("Format:", self.format_box)

        self.encoder_box = QComboBox()
        form.addRow("Encoder:", self.encoder_box)

        self.hint_label = QLabel()
        self.hint_label.setWordWrap(True)
        self.hint_label.setStyleSheet("color: gray;")
        form.addRow("", self.hint_label)

        # ---- Key Color ----
        self.key_box = QComboBox()
        self.key_box.addItem(f"Settings Key Color ({self.settings_key.name()})")     # always the first option
        for label, _ in F.KEY_COLORS:
            self.key_box.addItem(label)
        self.key_box.addItem("Custom...")
        self.key_swatch = QPushButton()
        self.key_swatch.setFixedSize(28, 22)
        key_row = QHBoxLayout()
        key_row.addWidget(self.key_box, 1)
        key_row.addWidget(self.key_swatch)
        self.key_label = QLabel("Key Color:")
        form.addRow(self.key_label, key_row)

        # ---- Warnings ----
        self.warn_label = QLabel()
        self.warn_label.setWordWrap(True)
        self.warn_label.setStyleSheet("color: #d98200;")
        export_layout.addWidget(self.warn_label)

        # ---- Speed tip ----
        tip = QLabel("Tip: lightly compressed formats (DNxHR, Ut Video, QuickTime Animation) usually export faster "
                     "but make much bigger files. Heavily compressed formats (H.265, VP9) are slower but smaller. "
                     "ProRes is big and not especially fast. Real speed depends on your computer.")
        tip.setWordWrap(True)
        tip.setStyleSheet("color: gray;")
        export_layout.addWidget(tip)

        # ---- Buttons (below the tabs, shared by both) ----
        buttons = QHBoxLayout()
        buttons.addStretch(1)
        self.export_button = QPushButton("Export Video")
        self.export_audio_button = QPushButton("Export with Audio")
        self.cancel_button = QPushButton("Cancel")
        buttons.addWidget(self.export_button)
        buttons.addWidget(self.export_audio_button)
        buttons.addWidget(self.cancel_button)
        layout.addLayout(buttons)

        # ---- Connections ----
        self.fps_box.currentIndexChanged.connect(self.on_fps_changed)
        self.ffmpeg_box.currentIndexChanged.connect(self.on_ffmpeg_changed)
        self.format_box.currentIndexChanged.connect(self.on_format_changed)
        self.encoder_box.currentIndexChanged.connect(self.refresh)
        self.key_box.currentIndexChanged.connect(self.on_key_changed)
        self.key_swatch.clicked.connect(self.on_swatch_clicked)
        self.export_button.clicked.connect(lambda: self.finish(False))
        self.export_audio_button.clicked.connect(lambda: self.finish(True))
        self.cancel_button.clicked.connect(self.reject)

        self.on_format_changed()

    def on_format_changed(self, *args):
        fill_encoder_box(self.encoder_box, self.base_format(), self.gpu)
        self.refresh()

    # ----- the "What to Choose" tab -----
    def build_choose_page(self):
        html = []
        name, note = F.BEST_CHOICE
        html.append(f"<p><b>Best choice: {escape(name)}</b><br>{escape(note)}</p>")
        html.append("<hr>")                              # the dividing line
        for group in F.OTHER_CHOICES:
            html.append(f"<p><b>Other choices for {escape(group['title'])}:</b>")
            if group["intro"]:
                html.append(f"<br>{escape(group['intro'])}")
            html.append("</p><ul style='margin-top: 0px;'>")
            for item_name, item_note in group["items"]:
                html.append(f"<li><b>{escape(item_name)}</b>: {escape(item_note)}</li>")
            html.append("</ul>")
        html.append(f"<p style='color: gray;'>{escape(F.KEY_COLOR_NOTE)}<br>{escape(F.PAID_LINUX_NOTE)}</p>")
        label = QLabel("".join(html))
        label.setTextFormat(Qt.RichText)
        label.setWordWrap(True)
        label.setAlignment(Qt.AlignTop | Qt.AlignLeft)
        page = QWidget()
        QVBoxLayout(page).addWidget(label)
        scroll = QScrollArea()                           # not enough room -> a scroll bar appears
        scroll.setWidgetResizable(True)                  # the page follows the width of the window
        scroll.setFrameShape(QFrame.NoFrame)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        scroll.setWidget(page)
        return scroll

    # ----- building the Format list -----
    def fill_formats(self):
        previous = self.format_box.currentData()               # keep the same format when the ffmpeg changes
        self.format_box.blockSignals(True)
        self.format_box.clear()
        model = self.format_box.model()
        groups = [("With alpha (transparent background)", True),
                  ("Without alpha (uses Key Color)", False)]
        first_usable = -1
        for title, alpha in groups:
            self.format_box.addItem(title)                       # group header
            header = model.item(self.format_box.count() - 1)
            header.setEnabled(False)                             # cannot be chosen
            font = QFont(self.format_box.font())
            font.setBold(True)
            header.setFont(font)
            for fmt in F.FORMATS:
                if fmt["alpha"] != alpha:
                    continue
                usable = fmt["encoder"] in self.encoders
                text = "    " + fmt["label"] + ("" if usable else "  (encoder not found)")
                self.format_box.addItem(text, fmt["id"])
                item = model.item(self.format_box.count() - 1)
                item.setEnabled(usable)
                if usable and first_usable < 0:
                    first_usable = self.format_box.count() - 1
        keep = self.format_box.findData(previous) if previous else -1
        if keep >= 0 and model.item(keep).isEnabled():
            self.format_box.setCurrentIndex(keep)
        elif first_usable >= 0:
            self.format_box.setCurrentIndex(first_usable)
        self.format_box.blockSignals(False)

    def base_format(self):
        fmt_id = self.format_box.currentData()
        for fmt in F.FORMATS:
            if fmt["id"] == fmt_id:
                return fmt
        return None

    def current_format(self):
        """The chosen format, already using the chosen encoder (CPU or GPU)."""
        base = self.base_format()
        return F.with_encoder(base, chosen_gpu(self.encoder_box, base, self.gpu)) if base else None

    # ----- reading the choices -----
    def fps_values(self):
        """(numerator, denominator) of the chosen FPS."""
        index = self.fps_box.currentIndex()
        if index < len(F.FPS_PRESETS):
            _, num, den = F.FPS_PRESETS[index]
            return num, den
        return int(round(self.fps_custom.value() * 1000)), 1000

    def fps_text(self):
        num, den = self.fps_values()
        return f"{num}/{den}"

    def fps_float(self):
        num, den = self.fps_values()
        return num / den

    def key_color(self):
        index = self.key_box.currentIndex()
        if index == 0:
            return QColor(self.settings_key)
        if index < self.custom_index:
            r, g, b = F.KEY_COLORS[index - 1][1]
            return QColor(r, g, b)
        return QColor(self.custom_key)

    # ----- reacting to changes -----
    def on_fps_changed(self):
        self.fps_custom.setVisible(self.fps_box.currentIndex() == len(F.FPS_PRESETS))

    def on_key_changed(self):
        if self.key_box.currentIndex() == self.custom_index:     # "Custom..."
            color = QColorDialog.getColor(self.custom_key, self, "Choose Key Color")
            if color.isValid():
                self.custom_key = color
            else:                                                # cancelled: go back to the previous choice
                self.key_box.blockSignals(True)
                self.key_box.setCurrentIndex(self.last_key_index)
                self.key_box.blockSignals(False)
        self.last_key_index = self.key_box.currentIndex()
        self.refresh()

    def on_swatch_clicked(self):
        if self.key_box.currentIndex() == self.custom_index:
            color = QColorDialog.getColor(self.custom_key, self, "Choose Key Color")
            if color.isValid():
                self.custom_key = color
                self.refresh()

    def refresh(self, *args):
        fmt = self.current_format()
        warnings = []

        if not self.ffmpeg:
            warnings.append("ffmpeg was not found. Please install ffmpeg, or choose one with the Add... button next to ffmpeg.")
        if fmt is None:
            self.hint_label.setText("")
        else:
            self.hint_label.setText(fmt["hint"] + ("\n" + GPU_HINT if fmt.get("gpu_label") else ""))

        # Key Color only matters for formats without alpha
        uses_key = fmt is not None and not fmt["alpha"]
        self.key_label.setEnabled(uses_key)
        self.key_box.setEnabled(uses_key)
        self.key_swatch.setEnabled(uses_key)
        key = self.key_color()
        self.key_swatch.setStyleSheet(f"background-color: {key.name()};")

        if fmt is not None and uses_key:
            for text_color in self.text_colors:
                if color_distance(text_color, key) < KEY_WARN_DISTANCE:
                    warnings.append(f"The lyrics use {text_color.name()}, which is close to the Key Color. "
                                    "Those parts may disappear when you key the video. Try another Key Color.")
                    break
        if fmt is not None and fmt["needs_even"] and (self.video_w % 2 or self.video_h % 2):
            warnings.append(f"{self.video_w} x {self.video_h} has an odd side and this format needs even sizes. "
                            "One extra empty row or column will be added.")

        self.warn_label.setText("\n".join(warnings))
        self.warn_label.setVisible(bool(warnings))

        # Buttons
        can_export = bool(self.ffmpeg) and fmt is not None
        self.export_button.setEnabled(can_export)
        audio_ok = can_export and self.has_audio and F.audio_args_for(fmt, self.encoders) is not None
        self.export_audio_button.setEnabled(audio_ok)
        if not self.has_audio:
            self.export_audio_button.setToolTip("Open a music file first.")
        elif fmt is not None and fmt["audio"] is None:
            self.export_audio_button.setToolTip("This format cannot include audio.")
        elif can_export and not audio_ok:
            self.export_audio_button.setToolTip("No audio encoder for this format was found in ffmpeg.")
        else:
            self.export_audio_button.setToolTip("Adds the loaded music to the exported video.")

    def finish(self, with_audio):
        self.with_audio = with_audio
        self.accept()


class ExportVideoDialog(QDialog, FfmpegChoice):
    """The popup for "Export Video": the imported video with the lyrics drawn on top of it."""

    def __init__(self, parent, width, height, video_name, duration, source_fps, audio_source):
        # audio_source: "music" = use the loaded music, "video" = use the audio of the imported video
        super().__init__(parent)
        self.setWindowTitle("Export Video")
        self.setMinimumWidth(520)
        self.video_w = width
        self.video_h = height
        self.audio_source = audio_source
        self.ffmpeg, self.encoders, self.gpu = None, set(), {}       # set by init_ffmpeg()

        layout = QVBoxLayout(self)
        minutes, seconds = divmod(int(round(duration)), 60)
        info = QLabel(f"Video: <b>{escape(video_name)}</b><br>Length to export: <b>{minutes}:{seconds:02d}</b>")
        info.setWordWrap(True)
        layout.addWidget(info)

        form = QFormLayout()
        layout.addLayout(form)
        form.addRow("Video resolution:", QLabel(f"{width} x {height}  (from Settings; the video is fitted "
                                                "inside, with black bars if the shape is different)"))

        # ---- FPS: starts at the frame rate of the imported video when we can read it ----
        self.fps_box = QComboBox()
        for label, _, _ in F.FPS_PRESETS:
            self.fps_box.addItem(label)
        self.fps_box.addItem("Custom...")
        self.fps_custom = QDoubleSpinBox()
        self.fps_custom.setRange(1.0, 240.0)
        self.fps_custom.setDecimals(3)
        self.fps_custom.setValue(30.0)
        start_index = F.DEFAULT_FPS_INDEX
        if source_fps:
            diffs = [abs(num / den - source_fps) for _, num, den in F.FPS_PRESETS]
            best = diffs.index(min(diffs))
            if diffs[best] < 0.02:
                start_index = best
            else:
                start_index = len(F.FPS_PRESETS)                 # Custom...
                self.fps_custom.setValue(min(max(source_fps, 1.0), 240.0))
        self.fps_box.setCurrentIndex(start_index)
        fps_row = QHBoxLayout()
        fps_row.addWidget(self.fps_box, 1)
        fps_row.addWidget(self.fps_custom)
        form.addRow("FPS:", fps_row)

        self.init_ffmpeg(form)
        self.init_gpu_hint(form)

        # ---- Format: only the ones without alpha, saved as one video file ----
        self.format_box = QComboBox()
        self.formats = [f for f in F.FORMATS if not f["alpha"] and f["kind"] == "file"]
        self.fill_formats()
        form.addRow("Format:", self.format_box)

        self.encoder_box = QComboBox()
        form.addRow("Encoder:", self.encoder_box)

        self.hint_label = QLabel()
        self.hint_label.setWordWrap(True)
        self.hint_label.setStyleSheet("color: gray;")
        form.addRow("", self.hint_label)

        # ---- Audio ----
        source_text = "the loaded music" if audio_source == "music" else "the audio of the imported video"
        self.audio_check = QCheckBox(f"Include audio ({source_text})")
        self.audio_check.setChecked(True)
        form.addRow("", self.audio_check)

        self.warn_label = QLabel()
        self.warn_label.setWordWrap(True)
        self.warn_label.setStyleSheet("color: #d98200;")
        layout.addWidget(self.warn_label)

        tip = QLabel("Tip: H.264 is the fastest and the most compatible. H.265 and VP9 make smaller files but are "
                     "slower. Real speed depends on your computer.")
        tip.setWordWrap(True)
        tip.setStyleSheet("color: gray;")
        layout.addWidget(tip)

        buttons = QHBoxLayout()
        buttons.addStretch(1)
        self.export_button = QPushButton("Export Video")
        self.cancel_button = QPushButton("Cancel")
        buttons.addWidget(self.export_button)
        buttons.addWidget(self.cancel_button)
        layout.addLayout(buttons)

        self.fps_box.currentIndexChanged.connect(self.on_fps_changed)
        self.ffmpeg_box.currentIndexChanged.connect(self.on_ffmpeg_changed)
        self.format_box.currentIndexChanged.connect(self.on_format_changed)
        self.encoder_box.currentIndexChanged.connect(self.refresh)
        self.export_button.clicked.connect(self.accept)
        self.cancel_button.clicked.connect(self.reject)
        self.on_fps_changed()
        self.on_format_changed()

    def on_format_changed(self, *args):
        fill_encoder_box(self.encoder_box, self.base_format(), self.gpu)
        self.refresh()

    def fill_formats(self):
        previous = self.format_box.currentData()               # keep the same format when the ffmpeg changes
        self.format_box.blockSignals(True)
        self.format_box.clear()
        usable_indexes = []
        model = self.format_box.model()
        for i, fmt in enumerate(self.formats):
            usable = fmt["encoder"] in self.encoders
            self.format_box.addItem(fmt["label"] + ("" if usable else "  (encoder not found)"), fmt["id"])
            model.item(i).setEnabled(usable)
            if usable:
                usable_indexes.append(i)
        pick = next((i for i in usable_indexes if self.formats[i]["id"] == previous), None)
        if pick is None:                                             # H.264 first if the computer has it
            pick = next((i for i in usable_indexes if self.formats[i]["id"] == "h264"), None)
        if pick is None and usable_indexes:
            pick = usable_indexes[0]
        if pick is not None:
            self.format_box.setCurrentIndex(pick)
        self.format_box.blockSignals(False)

    def base_format(self):
        index = self.format_box.currentIndex()
        return self.formats[index] if 0 <= index < len(self.formats) else None

    def current_format(self):
        """The chosen format, already using the chosen encoder (CPU or GPU)."""
        base = self.base_format()
        return F.with_encoder(base, chosen_gpu(self.encoder_box, base, self.gpu)) if base else None

    def fps_values(self):
        """(numerator, denominator) of the chosen FPS."""
        index = self.fps_box.currentIndex()
        if index < len(F.FPS_PRESETS):
            _, num, den = F.FPS_PRESETS[index]
            return num, den
        return int(round(self.fps_custom.value() * 1000)), 1000

    def fps_text(self):
        num, den = self.fps_values()
        return f"{num}/{den}"

    def fps_float(self):
        num, den = self.fps_values()
        return num / den

    def include_audio(self):
        return self.audio_check.isEnabled() and self.audio_check.isChecked()

    def on_fps_changed(self):
        self.fps_custom.setVisible(self.fps_box.currentIndex() == len(F.FPS_PRESETS))

    def refresh(self, *args):
        fmt = self.current_format()
        warnings = []
        if not self.ffmpeg:
            warnings.append("ffmpeg was not found. Please install ffmpeg, or choose one with the Add... button next to ffmpeg.")
        self.hint_label.setText((fmt["hint"] + ("\n" + GPU_HINT if fmt.get("gpu_label") else "")) if fmt else "")
        if fmt is not None and fmt["needs_even"] and (self.video_w % 2 or self.video_h % 2):
            warnings.append(f"{self.video_w} x {self.video_h} has an odd side and this format needs even sizes. "
                            "One extra empty row or column will be added.")
        audio_ok = fmt is not None and F.audio_args_for(fmt, self.encoders) is not None
        self.audio_check.setEnabled(audio_ok)
        if not audio_ok:
            self.audio_check.setToolTip("No audio encoder for this format was found in ffmpeg.")
        else:
            self.audio_check.setToolTip("")
        self.warn_label.setText("\n".join(warnings))
        self.warn_label.setVisible(bool(warnings))
        self.export_button.setEnabled(bool(self.ffmpeg) and fmt is not None)


class ExportProgressDialog(QDialog):
    """Draws the frames one by one, sends them to ffmpeg, and shows progress with Pause / Cancel."""

    def __init__(self, parent, command, total_frames, frame_bytes, render_frame, cleanup_path=None, on_preview=None):
        super().__init__(parent)
        self.setWindowTitle("Exporting video overlay")
        self.setModal(True)
        self.setMinimumWidth(420)
        self.command = command
        self.total = total_frames
        self.render_frame = render_frame          # function: frame number -> bytes (raw RGBA)
        self.cleanup_path = cleanup_path          # file or folder to delete if the export fails or is cancelled
        self.on_preview = on_preview              # function: JPEG bytes -> None (small pictures ffmpeg sends on stdout)
        self.preview_buffer = b""
        self.max_pending = frame_bytes * 3        # do not send more than ~3 frames ahead of ffmpeg
        self.next_frame = 0
        self.paused = False
        self.finished_ok = False
        self.stopping = False
        self.errors = ""
        self.blocked_ticks = 0                     # how many times we had to wait because ffmpeg was behind
        self.started_at = time.perf_counter()

        layout = QVBoxLayout(self)
        self.status = QLabel("Starting...")
        layout.addWidget(self.status)
        self.bar = QProgressBar()
        self.bar.setRange(0, max(1, total_frames))
        layout.addWidget(self.bar)
        buttons = QHBoxLayout()
        buttons.addStretch(1)
        self.pause_button = QPushButton("Pause")
        self.cancel_button = QPushButton("Cancel")
        buttons.addWidget(self.pause_button)
        buttons.addWidget(self.cancel_button)
        layout.addLayout(buttons)
        self.pause_button.clicked.connect(self.toggle_pause)
        self.cancel_button.clicked.connect(self.cancel)

        self.proc = QProcess(self)
        self.proc.setProcessEnvironment(clean_process_environment())
        self.proc.setProgram(command[0])
        self.proc.setArguments(command[1:])
        self.proc.readyReadStandardError.connect(self.read_errors)
        if on_preview:
            self.proc.readyReadStandardOutput.connect(self.read_preview)
        self.proc.finished.connect(self.on_finished)
        self.proc.errorOccurred.connect(self.on_process_error)

        self.timer = QTimer(self)
        self.timer.timeout.connect(self.tick)

    def start(self):
        self.proc.start()
        self.timer.start(0)
        return self.exec()

    # ----- the main loop: runs again and again while the window is open -----
    def tick(self):
        began = time.perf_counter()
        blocked = False
        while self.next_frame < self.total and time.perf_counter() - began < 0.03:
            if self.proc.bytesToWrite() > self.max_pending:     # ffmpeg is behind: wait a little
                blocked = True
                self.blocked_ticks += 1
                break
            self.proc.write(self.render_frame(self.next_frame))
            self.next_frame += 1
        self.timer.setInterval(10 if blocked else 0)
        self.bar.setValue(self.next_frame)
        self.update_status()
        if self.next_frame >= self.total:                       # all frames sent
            self.timer.stop()
            self.pause_button.setEnabled(False)
            self.status.setText("Finishing...")
            self.proc.closeWriteChannel()                       # tells ffmpeg "no more frames"

    def update_status(self):
        elapsed = time.perf_counter() - self.started_at
        text = f"Frame {self.next_frame} / {self.total}"
        if self.next_frame > 10 and not self.paused:
            left = elapsed / self.next_frame * (self.total - self.next_frame)
            text += f"     about {int(left // 60)}:{int(left % 60):02d} left"
        if self.paused:
            text += "     (paused)"
        self.status.setText(text)

    def toggle_pause(self):
        self.paused = not self.paused
        if self.paused:
            self.timer.stop()
            self.pause_button.setText("Resume")
        else:
            self.timer.start(0)
            self.pause_button.setText("Pause")
        self.update_status()

    def read_preview(self):
        """ffmpeg writes JPEG pictures one after another on stdout; cut them apart and show the newest one."""
        self.preview_buffer += bytes(self.proc.readAllStandardOutput())
        newest = None
        while True:
            start = self.preview_buffer.find(b"\xff\xd8")           # start of a JPEG
            if start < 0:
                self.preview_buffer = b""
                break
            end = self.preview_buffer.find(b"\xff\xd9", start + 2)  # end of the same JPEG
            if end < 0:                                             # not all of it arrived yet
                self.preview_buffer = self.preview_buffer[start:]
                break
            newest = self.preview_buffer[start:end + 2]
            self.preview_buffer = self.preview_buffer[end + 2:]
        if newest is not None and not self.stopping:
            self.on_preview(newest)

    def read_errors(self):
        self.errors += bytes(self.proc.readAllStandardError()).decode("utf-8", errors="replace")
        self.errors = self.errors[-3000:]

    def on_process_error(self, error):
        if self.stopping:
            return
        if error == QProcess.FailedToStart:
            self.errors += "ffmpeg could not be started."
            self.fail()

    def on_finished(self, exit_code, exit_status):
        if self.stopping:
            return
        self.timer.stop()
        self.read_errors()
        if exit_code == 0 and self.next_frame >= self.total:
            self.finished_ok = True
            self.accept()
        else:
            self.fail()

    def fail(self):
        self.stopping = True
        self.timer.stop()
        if self.proc.state() != QProcess.NotRunning:
            self.proc.kill()
            self.proc.waitForFinished(2000)
        self.remove_partial()
        QMessageBox.warning(self, "Export failed",
                            "ffmpeg stopped before the export was finished.\n\n" + (self.errors.strip() or "No details."))
        self.reject()

    def cancel(self):
        self.stopping = True
        self.timer.stop()
        if self.proc.state() != QProcess.NotRunning:
            self.proc.kill()
            self.proc.waitForFinished(2000)
        self.remove_partial()
        self.reject()

    def reject(self):                                           # also used by the window's X button and Esc
        if not self.stopping and not self.finished_ok:
            self.cancel()
            return
        super().reject()

    def remove_partial(self):
        if not self.cleanup_path:
            return
        try:
            if os.path.isdir(self.cleanup_path):
                shutil.rmtree(self.cleanup_path)
            elif os.path.exists(self.cleanup_path):
                os.remove(self.cleanup_path)
        except OSError:
            pass
