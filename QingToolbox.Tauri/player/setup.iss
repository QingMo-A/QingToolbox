[Setup]
AppId=QingMo.QingPlayer
AppName=Qing Player
AppVersion={#AppVersion}
AppPublisher=QingMo-A
DefaultDirName={localappdata}\Programs\QingPlayer
DisableDirPage=yes
DisableProgramGroupPage=yes
UsePreviousAppDir=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
SetupIconFile=icons\qing-player.ico
UninstallDisplayIcon={app}\QingPlayer.exe
OutputDir=..\..\artifacts\qing-player
OutputBaseFilename=QingPlayer-{#AppVersion}-win-x64-setup
Compression=lzma2/fast
SolidCompression=yes

[Files]
Source: "{#BuildDir}\QingPlayer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\artifacts\qing-player\COPYING.LGPL-2.1.txt"; DestDir: "{app}"
Source: "README.md"; DestDir: "{app}"

[Icons]
Name: "{userprograms}\Qing Player"; Filename: "{app}\QingPlayer.exe"

[Registry]
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "QingPlayer"; ValueData: "Software\QingMo-A\QingPlayer\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\QingMo-A\QingPlayer\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Qing Player"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\QingMo-A\QingPlayer\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Local media player for video, audio, images and Wallpaper Engine videos"
Root: HKCU; Subkey: "Software\QingMo-A\QingPlayer\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\QingPlayer.exe,0"
#define public Prog "Applications\QingPlayer.exe"
#sub RegisterType
Root: HKCU; Subkey: "Software\Classes\{#Prog}"; ValueType: string; ValueData: "Qing Player"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#Prog}\DefaultIcon"; ValueType: string; ValueData: "{app}\QingPlayer.exe,0"
Root: HKCU; Subkey: "Software\Classes\{#Prog}\shell\open\command"; ValueType: string; ValueData: """{app}\QingPlayer.exe"" ""%1"""
#endsub
#expr RegisterType
#define public Ext ""
#sub Associate
Root: HKCU; Subkey: "Software\QingMo-A\QingPlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".{#Ext}"; ValueData: "{#Prog}"
Root: HKCU; Subkey: "Software\Classes\.{#Ext}\OpenWithProgids"; ValueType: string; ValueName: "{#Prog}"; ValueData: ""; Flags: uninsdeletevalue
#endsub
#include BuildDir + "\associations.iss"

[Run]
Filename: "{app}\QingPlayer.exe"; Description: "Open Qing Player"; Flags: nowait postinstall skipifsilent
