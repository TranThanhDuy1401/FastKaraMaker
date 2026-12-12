%global upstream_tag v0.1.1-beta1
%global appid io.github.TranThanhDuy1401.FastKaraMaker
Name:           fastkaramaker
Version:        0.1.1~beta1
Release:        1%{?dist}
Summary:        Karaoke lyrics timing and video overlay maker
License:        GPL-3.0-or-later AND CC-BY-SA-4.0
URL:            https://github.com/TranThanhDuy1401/FastKaraMaker
Source0:        %{url}/archive/refs/tags/%{upstream_tag}.tar.gz
BuildArch:      noarch

Requires:       python3-pyside6
Requires:       /usr/bin/ffmpeg
Requires:       /usr/bin/ffprobe

%description
FastKaraMaker is a tool for making karaoke videos. Time lyrics to your
music, preview them live, and export subtitles (.srt, .ass) or a video
overlay for editors such as Shotcut, Kdenlive and DaVinci Resolve.

%prep
%autosetup -n FastKaraMaker-0.1.1-beta1

%install
install -d %{buildroot}%{_datadir}/fastkaramaker
install -m 644 main.py overlay_formats.py video_export.py karaoke-maker-ui.ui %{buildroot}%{_datadir}/fastkaramaker/
install -m 644 main.py overlay_formats.py video_export.py karaoke-maker-ui.ui about-logo.png %{buildroot}%{_datadir}/fastkaramaker/
install -d %{buildroot}%{_bindir}
cat > %{buildroot}%{_bindir}/fastkaramaker << 'EOF'
#!/bin/sh
exec python3 %{_datadir}/fastkaramaker/main.py "$@"
EOF
chmod 755 %{buildroot}%{_bindir}/fastkaramaker
install -Dm 644 packaging/%{appid}.desktop %{buildroot}%{_datadir}/applications/%{appid}.desktop
install -Dm 644 packaging/%{appid}.metainfo.xml %{buildroot}%{_datadir}/metainfo/%{appid}.metainfo.xml
install -Dm 644 packaging/%{appid}.png %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/%{appid}.png

%files
%license LICENSE
%license THIRD_PARTY_NOTICES.md
%{_bindir}/fastkaramaker
%{_datadir}/fastkaramaker/
%{_datadir}/applications/%{appid}.desktop
%{_datadir}/metainfo/%{appid}.metainfo.xml
%{_datadir}/icons/hicolor/512x512/apps/%{appid}.png

%changelog
* Thu Dec 10 2026 Tran Thanh Duy <tranthanhduyst246@gmail.com> - 0.1.1~beta1-1
- Update to 0.1.1~beta1

* Thu Dec 10 2026 Tran Thanh Duy <tranthanhduyst246@gmail.com> - 0.1.0~beta5-1
- Update to 0.1.0~beta5

* Thu Dec 10 2026 Tran Thanh Duy <tranthanhduyst246@gmail.com> - 0.1.0~beta4-1
- Update to 0.1.0~beta4

* Thu Dec 10 2026 Tran Thanh Duy <tranthanhduyst246@gmail.com> - 0.1.0~beta3-1
- Initial RPM package
