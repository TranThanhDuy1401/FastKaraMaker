; Inno Setup script cho FastKaraMaker.
; Workflow truyền vào các define sau (xem build-windows.yml):
;   /DAppVersion=0.2.0-beta   /DNumericVersion=0.2.0.0
;   /DAppArch=x64|arm64       /DStageDir=<thu muc da gom file>   /DOutDir=<noi xuat setup>

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef NumericVersion
  #define NumericVersion "0.0.0.0"
#endif
#ifndef AppArch
  #define AppArch "x64"
#endif
#ifndef StageDir
  #define StageDir "..\..\stage\FastKaraMaker"
#endif
#ifndef OutDir
  #define OutDir "..\..\dist"
#endif

[Setup]
; GUID nay dinh danh app de nang cap / go cai dat. KHONG doi sau khi da phat hanh.
AppId={{353D8658-3D6B-46E1-BF7F-82670AC2A71D}
AppName=FastKaraMaker
AppVersion={#AppVersion}
AppVerName=FastKaraMaker {#AppVersion}
AppPublisher=Trần Thanh Duy
AppPublisherURL=https://github.com/TranThanhDuy1401/FastKaraMaker
AppSupportURL=https://github.com/TranThanhDuy1401/FastKaraMaker/issues
AppUpdatesURL=https://github.com/TranThanhDuy1401/FastKaraMaker/releases
VersionInfoVersion={#NumericVersion}
DefaultDirName={autopf}\FastKaraMaker
DefaultGroupName=FastKaraMaker
DisableProgramGroupPage=yes
; Cho nguoi dung chon cai cho rieng minh (khong can admin) hoac cho tat ca
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
LicenseFile={#StageDir}\LICENSE
SetupIconFile={#StageDir}\FastKaraMaker.ico
UninstallDisplayIcon={app}\FastKaraMaker.ico
OutputDir={#OutDir}
OutputBaseFilename=FastKaraMaker-{#AppVersion}-windows-{#AppArch}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
#if AppArch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\FastKaraMaker"; Filename: "{app}\FastKaraMaker.exe"; IconFilename: "{app}\FastKaraMaker.ico"
Name: "{autodesktop}\FastKaraMaker"; Filename: "{app}\FastKaraMaker.exe"; IconFilename: "{app}\FastKaraMaker.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\FastKaraMaker.exe"; Description: "{cm:LaunchProgram,FastKaraMaker}"; Flags: nowait postinstall skipifsilent
