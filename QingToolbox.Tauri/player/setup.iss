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
CloseApplications=no
RestartApplications=no

[Files]
Source: "{#BuildDir}\QingPlayer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion; Check: NeedsDecoder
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
Filename: "{app}\QingPlayer.exe"; Description: "Open Qing Player"; Flags: nowait postinstall skipifsilent; Check: NotRunningBefore
Filename: "{app}\QingPlayer.exe"; WorkingDir: "{app}"; Flags: nowait; Check: RestorePlayer

[Code]
var
  WasRunning: Boolean;

function FindNextWindow(Parent, After: HWND; ClassName: String; Caption: Integer): HWND;
  external 'FindWindowExW@user32.dll stdcall';
function WindowProperty(Window: HWND; Name: String): THandle;
  external 'GetPropW@user32.dll stdcall';
function WindowProcess(Window: HWND; var Pid: DWORD): DWORD;
  external 'GetWindowThreadProcessId@user32.dll stdcall';
function OpenProcess(Access: DWORD; Inherit: BOOL; Pid: DWORD): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function QueryImage(Process: THandle; Flags: DWORD; Path: String; var Size: DWORD): BOOL;
  external 'QueryFullProcessImageNameW@kernel32.dll stdcall';
function WaitExit(Process: THandle; Ms: DWORD): DWORD;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';
function UpgradeMessage(Name: String): DWORD;
  external 'RegisterWindowMessageW@user32.dll stdcall';
function ProbeWrite(Name: String; Access, Share, Security, Creation, Flags, Template: DWORD): THandle;
  external 'CreateFileW@kernel32.dll stdcall';

function NotRunningBefore(): Boolean;
begin
  Result := not WasRunning;
end;

function RestorePlayer(): Boolean;
begin
  Result := WasRunning;
end;

function NeedsDecoder(): Boolean;
var
  Path: String;
begin
  Path := ExpandConstant('{app}\libmpv-2.dll');
  Result := True;
  if FileExists(Path) then
    try
      Result := CompareText(GetSHA256OfFile(Path), '{#GetSHA256OfFile(BuildDir + "\libmpv-2.dll")}') <> 0;
    except
      Log('Unable to check decoder; require a writable file.');
    end;
end;

function Writable(Path: String): Boolean;
var
  H: THandle;
begin
  Result := True;
  if not FileExists(Path) then exit;
  H := ProbeWrite(Path, $40000000, 0, 0, 3, 0, 0);
  Result := H <> THandle(-1);
  if Result then CloseHandle(H);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Window: HWND;
  Pid, Size, Msg: DWORD;
  Process: THandle;
  Image, Target: String;
  I: Integer;
begin
  Result := '';
  Target := ExpandConstant('{app}\QingPlayer.exe');
  if not FileExists(Target) then exit;
  Msg := UpgradeMessage('QingPlayer.Upgrade.v1');
  Window := 0;
  repeat
    Window := FindNextWindow(0, Window, 'Tauri Window', 0);
    if Window = 0 then break;
    if WindowProperty(Window, 'QingPlayer.Upgrade.v1') = 0 then continue;
    Pid := 0;
    WindowProcess(Window, Pid);
    Process := OpenProcess($00101000, False, Pid);
    if Process = 0 then continue;
    try
      Size := 32768;
      SetLength(Image, Size);
      if not QueryImage(Process, 0, Image, Size) then continue;
      SetLength(Image, Size);
      if CompareText(Image, Target) <> 0 then continue;
      Log('Requesting graceful Qing Player shutdown for update.');
      if (Msg = 0) or not PostMessage(Window, Msg, 0, 0) or (WaitExit(Process, 15000) <> 0) then begin
        Result := '青影仍在退出，未替换程序文件。请稍后重试。';
        exit;
      end;
      WasRunning := True;
      break;
    finally
      CloseHandle(Process);
    end;
  until False;
  for I := 1 to 20 do begin
    if Writable(Target) then break;
    Sleep(100);
  end;
  if not Writable(Target) or (NeedsDecoder() and not Writable(ExpandConstant('{app}\libmpv-2.dll'))) then
    Result := '青影仍被占用，未替换程序文件。旧版请使用 Ctrl+Q 或托盘的「停止播放并退出青影」，再重试。';
end;
