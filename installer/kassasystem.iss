; Per-user setup: no administrator rights needed, and the app can replace
; its own file when it updates.
#ifndef Version
  #define Version "1.0.0"
#endif
#ifndef Exe
  #define Exe "..\target\x86_64-win7-windows-msvc\release\KassaSystem.exe"
#endif

[Setup]
AppId={{6C0F0E5B-5C0F-4B2C-9E57-2F2B8F2D7A41}
AppName=KassaSystem
AppVersion={#Version}
AppPublisher=ONCExDEV
AppPublisherURL=https://github.com/ONCExDEV/kassasystem
DefaultDirName={localappdata}\Programs\KassaSystem
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
MinVersion=6.1sp1
ArchitecturesAllowed=x64compatible
OutputDir=..\target\installer
OutputBaseFilename=KassaSystem-Setup
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\KassaSystem.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "nl"; MessagesFile: "compiler:Languages\Dutch.isl"

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "KassaSystem.exe"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\KassaSystem"; Filename: "{app}\KassaSystem.exe"
Name: "{userdesktop}\KassaSystem"; Filename: "{app}\KassaSystem.exe"

[Run]
Filename: "{app}\KassaSystem.exe"; Description: "{cm:LaunchProgram,KassaSystem}"; Flags: nowait postinstall skipifsilent

; The shop's data in %APPDATA%\KassaSystem is never removed.
[UninstallDelete]
Type: files; Name: "{app}\KassaSystem.exe.old"
Type: files; Name: "{app}\KassaSystem.exe.new"
