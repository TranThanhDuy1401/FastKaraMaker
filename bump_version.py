#!/usr/bin/env python3
"""Cap nhat version cho tat ca file packaging cua FastKaraMaker (Python va Rust).

Cach dung (chay o thu muc goc cua repo):

    python3 bump_version.py 0.1.0-beta5
    python3 bump_version.py 0.1.0-beta5 "Them tinh nang X, sua loi Y"

Chi can ghi version dang git tag (khong co chu 'v'), vi du 0.1.0-beta5.
Script tu doi sang dung dang cua tung noi:

    git tag / Fedora %autosetup   v0.1.0-beta5 / 0.1.0-beta5
    Debian, Fedora, metainfo      0.1.0~beta5
    Arch PKGBUILD                 0.1.0.beta5

Chay lai nhieu lan cung khong sao (khong them trung entry).
Neu khong truyen version, script doc tu file VERSION.
"""
import re
import sys
from datetime import date
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent
PKG = ROOT / "packaging"

MAINTAINER = "Tran Thanh Duy <tranthanhduyst246@gmail.com>"
DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun",
          "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]


def edit(path: Path, pattern: str, repl: str, label: str = "") -> None:
    """Thay the theo regex (multiline), bao neu khong tim thay."""
    text = path.read_text(encoding="utf-8")
    new, n = re.subn(pattern, repl, text, count=1, flags=re.M)
    if n == 0:
        print(f"  ! khong tim thay {label or pattern!r} trong {path.relative_to(ROOT)}")
        return
    if new != text:
        path.write_text(new, encoding="utf-8")


def bump_main(ver: str) -> None:
    """Sua APP_VERSION trong main.py (so hien trong hop About)."""
    f = ROOT / "main.py"
    if not f.exists():
        return
    print(f"- {f.relative_to(ROOT)}")
    edit(f, r'^APP_VERSION = "[^"]*"', f'APP_VERSION = "{ver}"', "APP_VERSION")


def bump_cargo(ver: str) -> None:
    """Sua version trong Cargo.toml (ban Rust lay so hien trong About tu day)."""
    f = ROOT / "Cargo.toml"
    if not f.exists():
        return
    print(f"- {f.relative_to(ROOT)}")
    # Chi sua dong `version = "..."` dau tien, nam trong muc [package]
    edit(f, r'^version = "[^"]*"', f'version = "{ver}"', "version")


def bump_debian(deb: str) -> None:
    f = PKG / "debian/pkg/DEBIAN/control"
    if not f.exists():
        return
    print(f"- {f.relative_to(ROOT)}")
    edit(f, r"^Version:.*$", f"Version: {deb}", "Version:")


def bump_metainfo(deb: str, iso: str, note: str) -> None:
    files = list(PKG.glob("*.metainfo.xml"))
    files += list(PKG.glob("debian/pkg/usr/share/metainfo/*.metainfo.xml"))
    for f in files:
        print(f"- {f.relative_to(ROOT)}")
        text = f.read_text(encoding="utf-8")
        if f'<release version="{deb}"' in text:
            # da co entry cho version nay -> chi cap nhat ngay
            text = re.sub(
                rf'(<release version="{re.escape(deb)}" date=")[^"]*(")',
                rf"\g<1>{iso}\g<2>", text, count=1)
        else:
            entry = (
                f'\n    <release version="{deb}" date="{iso}">\n'
                f"      <description>\n"
                f"        <p>{escape(note)}</p>\n"
                f"      </description>\n"
                f"    </release>"
            )
            text, n = re.subn(r"(<releases>)", lambda m: m.group(1) + entry,
                              text, count=1)
            if n == 0:
                print("  ! khong thay the <releases>")
        f.write_text(text, encoding="utf-8")


def bump_fedora(tag: str, ver: str, deb: str, rpm_date: str) -> None:
    f = PKG / "fedora/fastkaramaker.spec"
    if not f.exists():
        return
    print(f"- {f.relative_to(ROOT)}")
    edit(f, r"^%global upstream_tag .*$", f"%global upstream_tag {tag}")
    edit(f, r"^Version:\s+.*$", f"Version:        {deb}")
    edit(f, r"^%autosetup -n .*$", f"%autosetup -n FastKaraMaker-{ver}")
    text = f.read_text(encoding="utf-8")
    if f"- {deb}-1" not in text:
        entry = (f"%changelog\n* {rpm_date} {MAINTAINER} - {deb}-1\n"
                 f"- Update to {deb}\n\n")
        text = text.replace("%changelog\n", entry, 1)
        f.write_text(text, encoding="utf-8")


def bump_arch(tag: str, arch: str) -> None:
    f = PKG / "arch/PKGBUILD"
    if not f.exists():
        return
    print(f"- {f.relative_to(ROOT)}")
    edit(f, r"^_tag=.*$", f"_tag={tag}")
    edit(f, r"^pkgver=.*$", f"pkgver={arch}")
    edit(f, r"^pkgrel=.*$", "pkgrel=1")


def main() -> int:
    args = sys.argv[1:]
    if args:
        ver = args[0].lstrip("v")
    elif (ROOT / "VERSION").exists():
        ver = (ROOT / "VERSION").read_text().strip()
    else:
        print(__doc__)
        return 1
    note = args[1] if len(args) > 1 else "See the GitHub release notes."

    if not re.fullmatch(r"\d+\.\d+\.\d+(-[A-Za-z0-9]+)?", ver):
        print(f"Version '{ver}' sai dang. Vi du dung: 0.1.0-beta5 hoac 0.2.0")
        return 1

    tag = f"v{ver}"
    deb = ver.replace("-", "~")     # Debian / RPM / AppStream
    arch = ver.replace("-", ".")    # Arch pkgver khong cho dau '-'
    today = date.today()
    iso = today.isoformat()
    rpm_date = f"{DAYS[today.weekday()]} {MONTHS[today.month - 1]} {today.day:02d} {today.year}"

    print(f"Version {ver}  (tag {tag}, deb/rpm {deb}, arch {arch})\n")
    (ROOT / "VERSION").write_text(ver + "\n", encoding="utf-8")
    print("- VERSION")
    bump_main(ver)
    bump_cargo(ver)
    bump_debian(deb)
    bump_metainfo(deb, iso, note)
    bump_fedora(tag, ver, deb, rpm_date)
    bump_arch(tag, arch)

    print(f"""
Xong. Cac buoc tiep theo:
  git add -A && git commit -m "Release {ver}"
  git tag {tag} && git push && git push origin {tag}
""")
    return 0


if __name__ == "__main__":
    sys.exit(main())
