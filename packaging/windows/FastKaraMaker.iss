; FastKaraMaker installer script (Inno Setup).
; The version number comes from the command line: ISCC /DAppVersion=0.1.1-beta1 ...

[Setup]
AppId={{70C19359-6DBA-4071-A2E6-543A14050D92}
AppName=FastKaraMaker
AppVersion={#AppVersion}
AppPublisher=Trần Thanh Duy
AppPublisherURL=https://github.com/TranThanhDuy1401/FastKaraMaker
DefaultDirName={autopf}\FastKaraMaker
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\installer-output
OutputBaseFilename=FastKaraMaker-{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "..\..\dist\FastKaraMaker\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\FastKaraMaker"; Filename: "{app}\FastKaraMaker.exe"
