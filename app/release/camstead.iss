; The Windows installer of the desktop app (Inno Setup 7; README.md here,
; "Windows"). windows.ps1 compiles it on the PC:
;   ISCC.exe /DAppVersion=0.1.0 /DAppBuild=23 /DSourceDir=<Release folder> /DRepoRoot=<sources> /DOutputDir=<out> camstead.iss
; and, with a code-signing certificate, /DSign plus ISCC's /Scamstead=… (the
; sign tool), which signs the installer and its uninstaller.
;
; Per user, no administrator: the app goes to %LOCALAPPDATA%\Programs\Camstead,
; its shortcut to the user's Start menu, its keys to HKCU. What it writes:
; - the Start menu shortcut, with the app's AppUserModelID and toast
;   activator (lib/core/push/socket_alerts.dart, DesktopAlertSink), so
;   Windows shows its notifications as Camstead's;
; - camstead:// links (HKCU\Software\Classes\camstead), the same keys the
;   app writes at each launch (windows/runner/main.cpp);
; - the toast activator's COM server, so a click on an alert opens the app.
; Not written: the Run key, which the app sets itself when it becomes the
; hub and removes when it stops being one (ADR 0109); the firewall rules,
; which need an administrator (the app asks Windows once). The uninstaller
; removes both, the firewall rules through the app itself (one prompt
; that names Camstead, none when already an administrator; no netsh), and
; every key above, and keeps the user's data (%LOCALAPPDATA%\Camstead App,
; the app's settings in %APPDATA%\Lightning Studio LLC).

#ifndef AppVersion
  #error Pass /DAppVersion=<version> (app/pubspec.yaml)
#endif
#ifndef AppBuild
  #define AppBuild "0"
#endif
#ifndef SourceDir
  #error Pass /DSourceDir=<the app's build\windows\x64\runner\Release>
#endif
#ifndef RepoRoot
  #error Pass /DRepoRoot=<the sources: LICENSE, NOTICE, LICENSES\, app\>
#endif
#ifndef OutputDir
  #define OutputDir "out"
#endif

; DesktopAlertSink.windowsAppId and windowsGuid: keep them the same.
#define AppUserModelId "LightningStudio.Camstead"
#define ToastActivator "d9f30b07-5a72-4c4c-9904-8b7774912d41"
; The hub's two inbound rules (windows/runner/desktop_hub.cpp, kRuleName).
#define FirewallRule "Camstead hub"

[Setup]
; Never change it: it is how Windows knows a newer installer updates this app.
AppId={{9E202336-A95E-4656-808D-472C6CE530A4}
AppName=Camstead
AppVersion={#AppVersion}
AppVerName=Camstead {#AppVersion}
AppPublisher=Lightning Studio LLC
AppPublisherURL=https://mycamstead.com/
AppSupportURL=https://mycamstead.com/support
AppUpdatesURL=https://mycamstead.com/download
AppCopyright=Copyright (C) 2026 Lightning Studio LLC
; Windows keeps each part of a version in 16 bits, and a dev build's number is
; above 100000 (dev.yml): wrapped, as the compiler does in camstead.exe.
VersionInfoVersion={#AppVersion}.{#Int(AppBuild) % 65536}
VersionInfoCompany=Lightning Studio LLC
VersionInfoProductName=Camstead
VersionInfoDescription=Camstead setup
SetupArchitecture=x64
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
PrivilegesRequired=lowest
DefaultDirName={autopf}\Camstead
DisableProgramGroupPage=yes
DisableReadyPage=yes
UninstallDisplayIcon={app}\camstead.exe
UninstallDisplayName=Camstead
SetupIconFile={#RepoRoot}\app\windows\runner\resources\app_icon.ico
WizardStyle=modern
OutputDir={#OutputDir}
OutputBaseFilename=camstead-{#AppVersion}-windows-x86_64-setup
Compression=lzma2/ultra64
SolidCompression=yes
; A running app (the hub in the tray) is closed before its files change.
CloseApplications=yes
RestartApplications=no
#ifdef Sign
SignTool=camstead
SignedUninstaller=yes
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#RepoRoot}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#RepoRoot}\NOTICE"; DestDir: "{app}"; DestName: "NOTICE.txt"; Flags: ignoreversion
Source: "{#RepoRoot}\LICENSES\*"; DestDir: "{app}\LICENSES"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Camstead"; Filename: "{app}\camstead.exe"; WorkingDir: "{app}"; \
  AppUserModelID: "{#AppUserModelId}"; AppUserModelToastActivatorCLSID: "{#ToastActivator}"

[Registry]
; camstead:// links (pairing, ADR 0109).
Root: HKCU; Subkey: "Software\Classes\camstead"; ValueType: string; ValueName: ""; ValueData: "URL:Camstead"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\camstead"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\camstead\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\camstead.exe"",0"
Root: HKCU; Subkey: "Software\Classes\camstead\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\camstead.exe"" ""%1"""
; The alerts' toast activator: Windows starts the app when an alert is
; clicked while it isn't running.
Root: HKCU; Subkey: "Software\Classes\CLSID\{{{#ToastActivator}}"; ValueType: string; ValueName: ""; ValueData: "Camstead"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\CLSID\{{{#ToastActivator}}\LocalServer32"; ValueType: string; ValueName: ""; ValueData: """{app}\camstead.exe"""

[Run]
Filename: "{app}\camstead.exe"; Description: "Open Camstead"; Flags: nowait postinstall skipifsilent

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  ApprovedKey = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run';

function AppExe: String;
begin
  Result := ExpandConstant('{app}\camstead.exe');
end;

// The Run entry the app wrote while it was the hub ("<exe>" --hidden), if
// it names this copy of the app (another copy keeps its own).
procedure RemoveRunEntry;
var
  Command: String;
begin
  if RegQueryStringValue(HKCU, RunKey, 'Camstead', Command) and
     (Pos(Lowercase(AppExe), Lowercase(Command)) > 0) then
  begin
    RegDeleteValue(HKCU, RunKey, 'Camstead');
    RegDeleteValue(HKCU, ApprovedKey, 'Camstead');
  end;
end;

// The hub's firewall rules (windows/runner/firewall_rules.h): whether any
// has this name, read through the Firewall API, which needs no
// administrator. It can be another copy's: the app sorts that out.
function HasFirewallRules: Boolean;
var
  Policy, Rule: Variant;
begin
  try
    Policy := CreateOleObject('HNetCfg.FwPolicy2');
    Rule := Policy.Rules.Item('{#FirewallRule}');
    Result := True;
  except
    Result := False;
  end;
end;

// Removing them needs an administrator, and the app does it itself
// (camstead.exe --remove-firewall-rules: this program's rules only, through
// the Firewall API), so Windows' one prompt names Camstead; already an
// administrator, no prompt. No netsh. Declined, the uninstaller says where
// to remove them.
procedure RemoveFirewallRules;
var
  Code: Integer;
  Ran: Boolean;
begin
  if not HasFirewallRules then
  begin
    Log('Firewall: no "{#FirewallRule}" rules');
    Exit;
  end;
  Code := -1;
  if IsAdmin then
  begin
    Log('Firewall: ' + AppExe + ' --remove-firewall-rules (already an administrator)');
    Ran := Exec(AppExe, '--remove-firewall-rules', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end
  else
  begin
    Log('Firewall: ' + AppExe + ' --remove-firewall-rules as an administrator');
    Ran := ShellExec('runas', AppExe, '--remove-firewall-rules', '', SW_HIDE,
      ewWaitUntilTerminated, Code);
  end;
  Log(Format('Firewall: started %d, exit code %d', [Ord(Ran), Code]));
  if (not Ran or (Code <> 0)) and not UninstallSilent then
    MsgBox('Camstead''s firewall rules are still there. To remove them: Windows Defender Firewall, Advanced settings, Inbound Rules, "{#FirewallRule}".',
      mbInformation, MB_OK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    RemoveRunEntry;
    RemoveFirewallRules;
  end;
  if CurUninstallStep = usPostUninstall then
  begin
    // What the notifications plugin registers at each launch
    // (flutter_local_notifications_windows: the app's name and activator).
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\AppUserModelId\{#AppUserModelId}');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Microsoft\Windows\CurrentVersion\PushNotifications\Backup\{#AppUserModelId}');
  end;
end;
