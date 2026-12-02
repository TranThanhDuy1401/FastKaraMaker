import sys
from PySide6.QtWidgets import QApplication, QInputDialog, QMenu
from PySide6.QtUiTools import QUiLoader
from PySide6.QtCore import QFile, Qt
from PySide6.QtGui import QShortcut, QKeySequence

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
    new_text, ok = QInputDialog.getMultiLineText(window, "Sửa lời", "Mỗi hàng là một dòng lời:", old_text)
    if not ok:
        return
    for r in reversed(rows):
        window.lyrics_list.takeItem(r)
    window.lyrics_list.insertItems(rows[0], new_text.split("\n"))

def delete_selected():                                       #xoá lời đang chọn
    for item in window.lyrics_list.selectedItems():
        window.lyrics_list.takeItem(window.lyrics_list.row(item))

def show_menu(pos):                                          #mở menu nhỏ khi click chuột phải lên 1 hoặc nhiều lời
    if not window.lyrics_list.selectedItems():
        return
    menu = QMenu(window.lyrics_list)
    edit_action = menu.addAction("Sửa")
    delete_action = menu.addAction("Xóa")
    chosen = menu.exec(window.lyrics_list.mapToGlobal(pos))
    if chosen == edit_action:
        edit_selected()
    elif chosen == delete_action:
        delete_selected()

def update_add_button(*args):
    add_button.setVisible(lyrics.count() == 0)

def add_lyrics():
    text, ok = QInputDialog.getMultiLineText(window, "Thêm lời", "Dán lời bài hát (mỗi hàng một dòng):")
    if ok and text.strip():
        lyrics.addItems(text.splitlines())

# ---------- Nối sự kiện với hàm ----------
window.lyrics_list.itemDoubleClicked.connect(edit_selected)
QShortcut(QKeySequence("F2"), window.lyrics_list).activated.connect(edit_selected)
window.lyrics_list.setContextMenuPolicy(Qt.CustomContextMenu)
window.lyrics_list.customContextMenuRequested.connect(show_menu)

add_button.clicked.connect(add_lyrics)
lyrics.model().rowsInserted.connect(update_add_button)
lyrics.model().rowsRemoved.connect(update_add_button)
lyrics.model().modelReset.connect(update_add_button)
update_add_button()

# ---------- Hiện cửa sổ ----------
window.show()
sys.exit(app.exec())