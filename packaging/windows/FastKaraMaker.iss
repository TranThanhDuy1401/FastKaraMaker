; FastKaraMaker installer script (Inno Setup).
; The version number comes from the command line: ISCC /DAppVersion=0.1.1-beta1 ...
; Optional: /DArch=arm64 builds the ARM64 installer. Without it, the x64 installer is built.
#ifndef Arch
#define Arch "x64"
#endif

[Setup]
AppId={{70C19359-6DBA-4071-A2E6-543A14050D92}
AppName=FastKaraMaker
AppVersion={#AppVersion}
AppPublisher=Trần Thanh Duy
AppPublisherURL=https://github.com/TranThanhDuy1401/FastKaraMaker
DefaultDirName={autopf}\FastKaraMaker
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
OutputDir=..\..\installer-output
OutputBaseFilename=FastKaraMaker-{#AppVersion}-windows-{#Arch}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
LicenseFile=license-installer.txt
SetupIconFile=FastKaraMaker.ico
UninstallDisplayIcon={app}\FastKaraMaker.ico

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "..\..\dist\FastKaraMaker\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "FastKaraMaker.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\FastKaraMaker"; Filename: "{app}\FastKaraMaker.exe"; IconFilename: "{app}\FastKaraMaker.ico"
Name: "{autodesktop}\FastKaraMaker"; Filename: "{app}\FastKaraMaker.exe"; IconFilename: "{app}\FastKaraMaker.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\FastKaraMaker.exe"; Description: "Launch FastKaraMaker"; Flags: nowait postinstall skipifsilent
