import sys
from PySide6.QtWidgets import QApplication, QInputDialog, QMenu, QMessageBox, QStyle, QFileDialog, QWidget, QVBoxLayout
from PySide6.QtUiTools import QUiLoader
from PySide6.QtCore import QFile, Qt, QSize, QUrl, QByteArray, QRectF
from PySide6.QtMultimedia import QMediaPlayer, QAudioOutput
from PySide6.QtGui import QShortcut, QKeySequence, QPixmap, QPainter, QColor, QIcon, QPalette
from PySide6.QtSvg import QSvgRenderer

# ---------- Khởi động app và nạp giao diện ----------
app = QApplication(sys.argv)

ui_file = QFile("karaoke-maker-ui.ui")
ui_file.open(QFile.ReadOnly)
window = QUiLoader().load(ui_file)
ui_file.close()

# Lấy các mảnh giao diện đã vẽ trong Designer
lyrics = window.lyrics_list
add_button = window.add_lyrics_button

# ---------- Các hàm "làm việc gì" ----------
def edit_selected(item=None):                                #mở hộp thoại chỉnh lời
    items = window.lyrics_list.selectedItems()
    if not items:
        return
    rows = sorted(window.lyrics_list.row(i) for i in items)
    old_text = "\n".join(window.lyrics_list.item(r).text() for r in rows)
    new_text, ok = QInputDialog.getMultiLineText(window, "Edit lyrics"," ", old_text)
    if not ok:
        return
    for r in reversed(rows):
        window.lyrics_list.takeItem(r)
    new_lines = [line for line in new_text.split("\n") if line.strip()]  #xoá line nếu ng dùng để trống
    window.lyrics_list.insertItems(rows[0], new_lines)



def delete_selected():                                 #xoá lời đang chọn
    items = window.lyrics_list.selectedItems()
    if not items:
        return
    answer = QMessageBox.question(window, "Confirm Delete", f"Delete {len(items)} selected lines?")
    if answer != QMessageBox.Yes:
        return
    for item in items:
        window.lyrics_list.takeItem(window.lyrics_list.row(item))



def show_menu(pos):                                          #mở menu nhỏ khi click chuột phải lên 1 hoặc nhiều lời
    if not window.lyrics_list.selectedItems():
        return
    menu = QMenu(window.lyrics_list)
    edit_action = menu.addAction("Edit")
    delete_action = menu.addAction("Delete")
    chosen = menu.exec(window.lyrics_list.mapToGlobal(pos))
    if chosen == edit_action:
        edit_selected()
    elif chosen == delete_action:
        delete_selected()

def update_add_button(*args):
    add_button.setVisible(lyrics.count() == 0)

def add_lyrics():
    text, ok = QInputDialog.getMultiLineText(window, "Add lyrics", "")
    if ok and text.strip():
        lyrics.addItems([line for line in text.splitlines() if line.strip()])       #xoá line nếu ng dùng để trống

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

def open_music():
    path, _ = QFileDialog.getOpenFileName(window, "Open music file", "", "Audio (*.mp3 *.wav *.flac *.ogg *.m4a)")
    if not path:
        return
    player.setSource(QUrl.fromLocalFile(path))
    window.statusBar().showMessage(f"Loaded: {path}")

window.open_music_button.clicked.connect(open_music)
window.play_music_button.clicked.connect(player.play)
window.pause_music_button.clicked.connect(player.pause)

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

    def paintEvent(self, event):
        painter = QPainter(self)

        w = self.width()
        lane_h = self.height() // 3
        names = ["Line 1", "Line 2", ""]

        palette = self.palette()
        text_color = palette.color(QPalette.ColorRole.Text)

        # SVG nốt nhạc đôi
        music_svg = f"""
        <svg xmlns="http://www.w3.org/2000/svg"
     version="1.0" width="90" height="90"
     viewBox="0 0 90 90">

    <path fill="{text_color.name()}"
    d="M 23.7,87.9 C 18.1,82.8 21.2,74.7 30.4,69.9 C 33.5,68.4 35.8,67.7 39.8,67.8 C 42.3,67.9 45.1,69.3 45.1,69.3 C 45.1,51.2 45.0,17.0 45.0,0.2 C 46.0,0.2 46.7,0.1 48.1,0.1 C 48.1,1.1 48.1,1.9 48.1,2.7 C 48.1,3.6 48.1,4.1 48.2,4.7 C 49.2,11.0 50.6,13.5 57.6,21.2 C 66.5,31.1 69.1,37.0 69.1,44.9 C 69.0,52.3 62.5,68.1 61.1,67.5 C 63.1,61.9 65.9,55.9 66.6,50.9 C 67.5,44.8 65.0,36.2 61.0,31.7 C 57.8,27.9 50.2,24.6 48.1,24.6 C 48.1,24.6 48.0,61.0 48.0,74.8 C 48.0,77.1 45.9,81.2 44.7,82.6 C 39.2,89.2 28.5,92.2 23.7,87.9 z"/>
    </svg>
    """

        music_icon = QSvgRenderer(
            QByteArray(music_svg.encode("utf-8"))
        )

        for i, name in enumerate(names):
            top = i * lane_h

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

        painter.setPen(
            palette.color(QPalette.ColorRole.Mid)
        )

        painter.drawLine(
            self.LABEL_WIDTH, 0,
            self.LABEL_WIDTH, self.height()
        )


timeline = TimelineView()
timeline_layout = QVBoxLayout(window.timeline_view)
timeline_layout.setContentsMargins(0, 0, 0, 0)
timeline_layout.addWidget(timeline)








#------------- Nhóm vẽ symbol ---------------
window.play_music_button.setIcon(window.style().standardIcon(QStyle.SP_MediaPlay))
window.pause_music_button.setIcon(window.style().standardIcon(QStyle.SP_MediaPause))

def make_record_icon():    #icon record
    pixmap = QPixmap(32, 32)
    pixmap.fill(Qt.transparent)
    painter = QPainter(pixmap)
    painter.setRenderHint(QPainter.Antialiasing)
    painter.setBrush(QColor("#e53935"))
    painter.setPen(Qt.NoPen)
    painter.drawEllipse(4, 4, 24, 24)
    painter.end()
    return QIcon(pixmap)

window.record_button.setIcon(make_record_icon())
window.record_button.setIconSize(QSize(18, 18))  #kích thước nút record

# ---------- Hiện cửa sổ ----------
window.show()
sys.exit(app.exec())