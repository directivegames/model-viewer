; Windows installer for Model Viewer (Inno Setup 6). `cargo xtask dist`
; compiles it from the staged package folder, after signing the exe and DLL:
;
;   ISCC /DVersion=0.3.0 /DFileVersion=0.3.0 /DSource=<stage folder>
;        /DOutputDir=<folder> /DOutputName=<file name without .exe>
;        platform\windows\installer.iss
;
; It asks whether to install for the current user (the default, no
; administrator rights, into %LOCALAPPDATA%\Programs\Model Viewer) or for
; all users (Program Files); /CURRENTUSER and /ALLUSERS choose on the
; command line. The tasks run the app's own registration (`--register`,
; `--register --all-users`); the uninstaller undoes them.
;
; The app updates itself by running a newer setup silently with
; /RELAUNCH=yes [/OPEN=<model>] (crates/mv-viewer/src/update/mod.rs, with dg-update),
; which starts it again afterwards. Keep AppId: the app finds its install
; by the uninstall entry (mv-shell-win `register::installer_scope`).

#ifndef Version
  #error Pass /DVersion=<version>
#endif
#ifndef FileVersion
  #define FileVersion Version
#endif
#ifndef Source
  #error Pass /DSource=<staged package folder>
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif
#ifndef OutputName
  #define OutputName "ModelViewer-" + Version + "-windows-x64-setup"
#endif

#define Exe "ModelViewer.exe"
#define Dll "ModelViewerShell.dll"

[Setup]
AppId={{A6996741-020F-41AD-A27F-7EFEF650C439}
AppName=Model Viewer
AppVersion={#Version}
AppVerName=Model Viewer {#Version}
AppPublisher=The Model Viewer contributors
AppPublisherURL=https://github.com/directivegames/model-viewer
AppSupportURL=https://github.com/directivegames/model-viewer/issues
AppUpdatesURL=https://github.com/directivegames/model-viewer/releases
VersionInfoVersion={#FileVersion}
VersionInfoProductName=Model Viewer
VersionInfoDescription=Model Viewer Setup
DefaultDirName={autopf}\Model Viewer
DefaultGroupName=Model Viewer
DisableProgramGroupPage=yes
DisableDirPage=auto
; Just me by default; the first page offers all users.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename={#OutputName}
SetupIconFile=..\..\assets\icon\ModelViewer.ico
UninstallDisplayIcon={app}\{#Exe}
UninstallDisplayName=Model Viewer
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ChangesAssociations=yes
; Close a running Model Viewer, but never Explorer or dllhost for the
; thumbnail DLL they have loaded: that one is renamed instead
; (MoveAsideInUse).
CloseApplications=yes
CloseApplicationsFilter={#Exe}
RestartApplications=no

[Tasks]
; Just me: file types for this account, thumbnails (machine-wide) elevated.
Name: associate; Description: "Open model files (glTF, FBX, USD) with Model Viewer"; Check: not IsAdminInstallMode
Name: thumbnails; Description: "Show model thumbnails in Explorer (for all users; asks for administrator rights)"; Check: not IsAdminInstallMode
; All users: both machine-wide in one step (`--register --all-users`).
Name: allusers; Description: "Open model files (glTF, FBX, USD) with Model Viewer and show their thumbnails in Explorer, for all users"; Check: IsAdminInstallMode
Name: desktopicon; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#Source}\{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\{#Dll}"; DestDir: "{app}"; Flags: ignoreversion; BeforeInstall: MoveAsideInUse
Source: "{#Source}\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\LICENSE-MIT.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\LICENSE-APACHE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Model Viewer"; Filename: "{app}\{#Exe}"
Name: "{autodesktop}\Model Viewer"; Filename: "{app}\{#Exe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#Exe}"; Description: "Start Model Viewer"; Flags: postinstall nowait skipifsilent
; After an update from the app (silent, /RELAUNCH=yes).
Filename: "{app}\{#Exe}"; Parameters: "{code:RelaunchParams}"; Flags: nowait runasoriginaluser; Check: Relaunch

[InstallDelete]
; Thumbnail DLLs moved aside by an earlier upgrade (MoveAsideInUse), and
; files left by the zip-based updates of 0.3 and earlier.
Type: files; Name: "{app}\*.old"

[UninstallDelete]
Type: files; Name: "{app}\*.old"
Type: dirifempty; Name: "{app}"

[Code]
const
  ThumbnailClass = 'Software\Classes\CLSID\{6ACE45E0-837A-43A9-AA4B-58BF7BF3E323}\InprocServer32';

function AppFile(const Name: String): String;
begin
  Result := ExpandConstant('{app}\') + Name;
end;

function Stamp: String;
begin
  Result := GetDateTimeString('yyyymmddhhnnss', #0, #0);
end;

{ Explorer's thumbnail handler for all users is this copy's DLL. }
function ThumbnailsHere: Boolean;
var
  Path: String;
begin
  Result := RegQueryStringValue(HKLM, ThumbnailClass, '', Path)
    and (CompareText(Path, AppFile('{#Dll}')) = 0);
end;

{ Explorer (or its dllhost) may have the old thumbnail DLL loaded. Windows
  lets a loaded DLL be renamed, so it goes aside; the next upgrade, the app
  (when it may write here) or the uninstaller deletes it. }
procedure MoveAsideInUse;
var
  Path: String;
begin
  Path := AppFile('{#Dll}');
  if FileExists(Path) and not DeleteFile(Path) then
    if not RenameFile(Path, Path + '.' + Stamp + '.old') then
      Log('Cannot move aside ' + Path);
end;

{ Runs ModelViewer.exe with Params and waits; Elevated asks for
  administrator rights (Setup already has them for all users). A refused
  prompt or a failure is logged, not shown: the Details panel offers the
  same steps later. }
procedure RunApp(const Params: String; Elevated: Boolean);
var
  Code: Integer;
  Started: Boolean;
begin
  if Elevated then
    Started := ShellExec('runas', AppFile('{#Exe}'), Params, '', SW_HIDE,
      ewWaitUntilTerminated, Code)
  else
    Started := Exec(AppFile('{#Exe}'), Params, '', SW_HIDE,
      ewWaitUntilTerminated, Code);
  if Started then
    Log(Format('{#Exe} %s: exit code %d', [Params, Code]))
  else
    Log(Format('{#Exe} %s did not run: %s', [Params, SysErrorMessage(Code)]));
end;

{ Silent update started by the app: start it again afterwards. }
function Relaunch: Boolean;
begin
  Result := WizardSilent and (CompareText(ExpandConstant('{param:relaunch|no}'), 'yes') = 0);
end;

function RelaunchParams(Param: String): String;
begin
  Result := ExpandConstant('{param:open|}');
  if Result <> '' then
    Result := AddQuotes(Result);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('associate') then
      RunApp('--register', False);
    if WizardIsTaskSelected('thumbnails') then
      RunApp('--register --all-users', True);
    if WizardIsTaskSelected('allusers') then
      RunApp('--register --all-users', False);
  end;
end;

{ Deletes Path, or, when Explorer still has it loaded, moves it to the temp
  folder (same drive), so the install folder can go away. }
procedure DeleteOrMoveToTemp(const Path: String);
begin
  if FileExists(Path) and not DeleteFile(Path) then
    if not RenameFile(Path, ExpandConstant('{%TEMP}\ModelViewer-') + Stamp + '-' + ExtractFileName(Path)) then
      Log('Cannot move aside ' + Path);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  FindRec: TFindRec;
begin
  if CurUninstallStep = usUninstall then
  begin
    if IsAdminInstallMode then
      { Elevated already; HKCU here may be another (administrator) account. }
      RunApp('--unregister --all-users', False)
    else
    begin
      if ThumbnailsHere then
        RunApp('--unregister --all-users', True);
      RunApp('--unregister', False);
    end;
    { The thumbnail DLL, and copies an upgrade renamed (MoveAsideInUse). }
    DeleteOrMoveToTemp(AppFile('{#Dll}'));
    if FindFirst(AppFile('*.old'), FindRec) then
      try
        repeat
          DeleteOrMoveToTemp(AppFile(FindRec.Name));
        until not FindNext(FindRec);
      finally
        FindClose(FindRec);
      end;
  end;
end;
