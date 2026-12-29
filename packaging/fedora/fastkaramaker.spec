%global debug_package %{nil}
%global appid io.github.TranThanhDuy1401.FastKaraMaker

Name:           fastkaramaker
Version:        0.2.3~beta
Release:        1%{?dist}
Summary:        A tool for making karaoke lyrics timing and subtitle files
License:        GPL-3.0-or-later
URL:            https://github.com/TranThanhDuy1401/FastKaraMaker
ExclusiveArch:  x86_64 aarch64
Requires:       /usr/bin/ffmpeg
Requires:       /usr/bin/fc-list
Requires:       /usr/bin/xdg-open

%description
FastKaraMaker lets you time lyrics to music, preview the karaoke
effect and export subtitles or a video overlay.

%install
install -Dm755 target-rpm/release/fastkaramaker %{buildroot}%{_bindir}/fastkaramaker
install -Dm644 packaging/%{appid}.desktop %{buildroot}%{_datadir}/applications/%{appid}.desktop
install -Dm644 packaging/%{appid}.metainfo.xml %{buildroot}%{_datadir}/metainfo/%{appid}.metainfo.xml
install -Dm644 packaging/%{appid}.png %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/%{appid}.png

%files
%{_bindir}/fastkaramaker
%{_datadir}/applications/%{appid}.desktop
%{_datadir}/metainfo/%{appid}.metainfo.xml
%{_datadir}/icons/hicolor/512x512/apps/%{appid}.png

%changelog
* Tue Dec 29 2026 Tran Thanh Duy <tranthanhduyst246@gmail.com> - 0.2.3~beta-1
- Update to 0.2.3~beta

* Wed Dec 23 2026 Tran Thanh Duy <tranthanhduyst246@gmail.com> - 0.2.2~beta-1
- Update to 0.2.2~beta

* Mon Dec 21 2026 Tran Thanh Duy <tranthanhduyst246@gmail.com> - 0.2.1~beta-1
- Update to 0.2.1~beta

* Sat Dec 19 2026 Tran Thanh Duy <tranthanhduyst246@gmail.com> - 0.2.0~beta-1
- Initial package for the Rust version
