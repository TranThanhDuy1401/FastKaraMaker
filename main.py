import sys
from PySide6.QtWidgets import QApplication, QInputDialog, QMenu, QMessageBox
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

# ---------- Hiện cửa sổ ----------
window.show()
sys.exit(app.exec())