; Windows installer for Model Viewer (Inno Setup 6). `cargo xtask dist`
; compiles it from the staged package folder, after signing the exe and DLL:
;
;   ISCC /DVersion=0.3.0 /DFileVersion=0.3.0 /DSource=<stage folder>
;        /DOutputDir=<folder> /DOutputName=<file name without .exe>
;        platform\windows\installer.iss
;
; It installs for the current user (no administrator rights) into
; %LOCALAPPDATA%\Programs\Model Viewer, so the app can still update itself.
; The tasks run the app's own registration (`--register`, and
; `--register --all-users` elevated for Explorer thumbnails); the
; uninstaller undoes them. Keep AppId: the app's updater finds the
; uninstall entry by it (mv-shell-win `register::INSTALLER_KEY`).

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
; Current user only: an install in Program Files could not update itself.
PrivilegesRequired=lowest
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
Name: associate; Description: "Open model files (glTF, FBX, USD) with Model Viewer"
Name: thumbnails; Description: "Show model thumbnails in Explorer (for all users; asks for administrator rights)"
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

[UninstallDelete]
; Left by the app's own updates (see crates/mv-viewer/src/update/install.rs).
Type: files; Name: "{app}\*.old"
Type: files; Name: "{app}\*.new"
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
  lets a loaded DLL be renamed, so it goes aside; the app deletes *.old
  files on its next start, the uninstaller deletes them too. }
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
  administrator rights. A refused prompt or a failure is logged, not shown:
  the Details panel offers the same steps later. }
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

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('associate') then
      RunApp('--register', False);
    if WizardIsTaskSelected('thumbnails') then
      RunApp('--register --all-users', True);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Path: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    if ThumbnailsHere then
      RunApp('--unregister --all-users', True);
    RunApp('--unregister', False);
    { A DLL Explorer still has loaded cannot be deleted, but it can move
      to the temp folder (same drive), so the install folder goes away. }
    Path := AppFile('{#Dll}');
    if FileExists(Path) and not DeleteFile(Path) then
      if not RenameFile(Path, ExpandConstant('{%TEMP}\ModelViewerShell-') + Stamp + '.dll') then
        Log('Cannot move aside ' + Path);
  end;
end;
