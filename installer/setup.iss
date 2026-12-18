#ifndef MyAppVersion
  #define MyAppVersion "0.2.0"
#endif

#define MyAppName "CGTypeVN"
#define MyAppPublisher "CheemsGalaxy"
#define MyAppURL "https://github.com/CheemsGalaxy/CGTypeVN"
#define MyAppExeName "cgtypevn.exe"
#define MySettingsExeName "cgtypevn-settings.exe"
#define MyTaskName "CGTypeVN_AutoStart"

[Setup]
AppId={{8B6E4A2C-9F1D-4D7E-A35C-2F0E8C1B7D42}}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
AppMutex=Local\CGTypeVN_SingleInstance,Local\CGTypeVN_Settings_SingleInstance
CloseApplications=yes
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
OutputDir=..\dist
OutputBaseFilename=CGTypeVN-{#MyAppVersion}-Setup
UninstallDisplayIcon={app}\{#MyAppExeName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Dirs]
; allow portable config, whitelist, macros, and crash logs beside exe for non-admin sessions
Name: "{app}"; Permissions: users-modify

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Khởi động ẩn cùng Windows"; GroupDescription: "Tùy chọn hệ thống:"

[Files]
Source: "..\target\release\cgtypevn.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\cgtypevn-settings.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "defaults\config.toml"; DestDir: "{app}"; Flags: onlyifdoesntexist
Source: "defaults\whitelist.txt"; DestDir: "{app}"; Flags: onlyifdoesntexist

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\{#MyAppName} Cài đặt"; Filename: "{app}\{#MySettingsExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "CGTypeVN"; ValueData: """{app}\{#MyAppExeName}"" --silent"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "Khởi chạy {#MyAppName}"; Flags: postinstall nowait skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""{#MyTaskName}"" /F"; Flags: runhidden; RunOnceId: "DeleteCGTypeVNAutoStartTask"

[Code]
const
  WM_CLOSE = $0010;

procedure StopRunningInstances();
var
  DaemonWnd: HWND;
  SettingsWnd: HWND;
  ResultCode: Integer;
begin
  DaemonWnd := FindWindowByClassName('CGTypeVN_TrayDaemon_Class');
  if DaemonWnd <> 0 then
    PostMessage(DaemonWnd, WM_CLOSE, 0, 0);

  SettingsWnd := FindWindowByWindowName('CGTypeVN — Cài đặt');
  if SettingsWnd <> 0 then
    PostMessage(SettingsWnd, WM_CLOSE, 0, 0);

  if (DaemonWnd <> 0) or (SettingsWnd <> 0) then
    Sleep(300);

  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#MySettingsExeName}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#MyAppExeName}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(150);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningInstances();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopRunningInstances();
  Result := True;
end;
