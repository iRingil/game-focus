; Installer of the release build: GameFocus for all users of this PC, in Program Files. GameFocus always runs as
; administrator (it closes and starts programs that have those rights), so the installer asks for them too, and the
; program lands in a folder only administrators can change.

#define AppName "GameFocus"
#define AppExeName "GameFocus.exe"
#define BuiltExe "..\..\target\release\GameFocus.exe"
#define Art "..\..\assets\installer\"
; The version comes from the executable's properties; Windows pads it to four numbers, the app's has three.
#define VerMajor
#define VerMinor
#define VerPatch
#define VerBuild
#expr GetVersionComponents(BuiltExe, VerMajor, VerMinor, VerPatch, VerBuild)
#define AppVersion Str(VerMajor) + "." + Str(VerMinor) + "." + Str(VerPatch)
#define WizardImages Art + "wizard-202x386.png," + Art + "wizard-269x515.png," + Art + "wizard-336x643.png," + Art + "wizard-403x772.png," + Art + "wizard-430x824.png," + Art + "wizard-498x953.png," + Art + "wizard-534x1022.png"
#define WizardSmallImages Art + "wizard-small-58.png," + Art + "wizard-small-77.png," + Art + "wizard-small-97.png," + Art + "wizard-small-116.png," + Art + "wizard-small-124.png," + Art + "wizard-small-143.png," + Art + "wizard-small-159.png"

[Setup]
AppId={{DB2932EC-5C03-42D8-A1F2-CE483B2D5176}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=iRingil
AppPublisherURL=https://github.com/iRingil/game-focus
AppSupportURL=https://github.com/iRingil/game-focus/issues
AppCopyright=Copyright (c) 2026 iRingil
VersionInfoVersion={#AppVersion}
; For all users, with administrator rights: C:\Program Files\GameFocus.
PrivilegesRequired=admin
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; The uninstaller cleans up the signed-in user's own traces (sign-in task, notification registration, data folder):
; GameFocus keeps them per user, while the installer needs administrator rights.
UsedUserAreasWarning=no
UninstallDisplayIcon={app}\{#AppExeName}
UninstallDisplayName={#AppName}
; The icon build.rs made for the exe (build.cmd copies it from the build).
SetupIconFile=..\..\build\GameFocus.ico
LicenseFile=..\..\LICENSE.md
OutputDir=..\..\build
OutputBaseFilename=GameFocus-{#AppVersion}-setup
Compression=lzma2/max
SolidCompression=yes
; A running GameFocus is asked to quit before its files are replaced (PrepareToInstall below); the Restart Manager
; stays as a fallback for other programs holding the files.
CloseApplications=yes
; Light or dark as Windows is set, like the program itself.
WizardStyle=modern dynamic
DisableWelcomePage=no
; One file per display scale; Setup picks the one closest to the image area.
WizardImageFile={#WizardImages}
WizardImageFileDynamicDark={#WizardImages}
WizardSmallImageFile={#WizardSmallImages}
WizardSmallImageFileDynamicDark={#WizardSmallImages}
ShowLanguageDialog=auto

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"

[CustomMessages]
en.DeleteUserData=Delete the settings and the lists of {#AppName} as well?
en.StillRunning={#AppName} is still running and couldn't be closed. Quit it (its icon in the notification area → Exit), then run this again.
ru.DeleteUserData=Удалить также настройки и списки {#AppName}?
ru.StillRunning={#AppName} всё ещё работает, и закрыть его не удалось. Закройте его (значок в области уведомлений → «Выход») и запустите это снова.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#BuiltExe}"; DestDir: "{app}"; DestName: "{#AppExeName}"; Flags: ignoreversion
Source: "..\..\LICENSE.md"; DestDir: "{app}"; Flags: ignoreversion
; License notices of the components, egui's embedded fonts among them (build.cmd generates the file with cargo-about).
Source: "..\..\build\THIRD-PARTY.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
const
  EVENT_MODIFY_STATE = $0002;
  // Named objects of a running GameFocus (src/system/single_instance.rs): the mutex it holds while it runs, and the
  // event that asks it to quit.
  RunningMark = 'Local\iRingil.GameFocus.Running';
  QuitEvent = 'Local\iRingil.GameFocus.Quit';

function OpenEvent(DesiredAccess: Cardinal; InheritHandle: Boolean; Name: String): THandle;
  external 'OpenEventW@kernel32.dll stdcall';
function SetEvent(Event: THandle): Boolean;
  external 'SetEvent@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

// Asks a running GameFocus to quit (as its tray menu's Exit does: apps closed for a game stay remembered and come
// back at its next start) and waits for it; Windows' Restart Manager can't close a window that hides to the tray.
// True when no GameFocus runs any more.
function QuitGameFocus: Boolean;
var
  Event: THandle;
  Waited: Integer;
begin
  Result := not CheckForMutexes(RunningMark);
  if Result then
    Exit;
  Event := OpenEvent(EVENT_MODIFY_STATE, False, QuitEvent);
  if Event <> 0 then
  begin
    SetEvent(Event);
    CloseHandle(Event);
  end;
  // It may be closing apps for a game: up to their grace period of 5 s, then its own exit.
  for Waited := 1 to 75 do
  begin
    Sleep(200);
    if not CheckForMutexes(RunningMark) then
    begin
      Result := True;
      Exit;
    end;
  end;
  Log('GameFocus did not quit');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if QuitGameFocus then
    Result := ''
  else
    Result := CustomMessage('StillRunning');
end;

// Removes the Task Scheduler task that starts GameFocus at sign-in (src/system/sign_in.rs), if "Start with Windows"
// was on: left behind, it would start whatever is put where the program was, with administrator rights.
procedure RemoveSignInTask;
var
  Service, Folder: Variant;
begin
  try
    Service := CreateOleObject('Schedule.Service');
    Service.Connect;
    Folder := Service.GetFolder('\');
    Folder.DeleteTask('{#AppName} (' + GetUserNameString + ')', 0);
  except
    // No such task: "Start with Windows" was off.
  end;
end;

// Removes the program's entries among the notification area icons Windows remembers (shown in Settings >
// Personalization > Taskbar).
procedure RemoveTrayIconEntries;
var
  Names: TArrayOfString;
  I: Integer;
  Key, Path: String;
begin
  if not RegGetSubkeyNames(HKEY_CURRENT_USER, 'Control Panel\NotifyIconSettings', Names) then
    Exit;
  for I := 0 to GetArrayLength(Names) - 1 do
  begin
    Key := 'Control Panel\NotifyIconSettings\' + Names[I];
    if RegQueryStringValue(HKEY_CURRENT_USER, Key, 'ExecutablePath', Path) and
       SameText(Path, ExpandConstant('{app}\{#AppExeName}')) then
      RegDeleteKeyIncludingSubkeys(HKEY_CURRENT_USER, Key);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  UserData: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    // Only now, after the user confirmed the removal: answering "No" leaves a running GameFocus running.
    if not QuitGameFocus then
    begin
      SuppressibleMsgBox(CustomMessage('StillRunning'), mbError, MB_OK, IDOK);
      Abort;
    end;
    RemoveSignInTask;
    RemoveTrayIconEntries;
    // The program registers itself for notifications on first start (src/system/notify.rs).
    RegDeleteKeyIncludingSubkeys(HKEY_CURRENT_USER, 'Software\Classes\AppUserModelId\iRingil.GameFocus');
  end;
  if CurUninstallStep = usPostUninstall then
  begin
    UserData := ExpandConstant('{localappdata}\{#AppName}');
    if DirExists(UserData) and
       (SuppressibleMsgBox(CustomMessage('DeleteUserData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
      DelTree(UserData, True, True, True);
  end;
end;
