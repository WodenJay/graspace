#define GuiPath "{app}\{code:ActiveVersion}\gsp-gui.exe"

[Setup]
AppId=Graspace
AppName=Graspace
AppVersion={code:ActiveVersion}
AppVerName=Graspace version {#Version}
UninstallDisplayName=Graspace version {code:ActiveVersion}
DefaultDirName={localappdata}\Programs\Graspace
DisableDirPage=auto
UsePreviousAppDir=yes
UsePreviousTasks=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
CloseApplications=no
RestartApplications=no
OutputDir=..\..\target\dist
OutputBaseFilename=Graspace-v{#Version}-windows-x64
SetupIconFile=..\..\icons\graspace.ico
UninstallDisplayIcon={#GuiPath}

; A running core and its ConPTY workers can still have the old images mapped.
[Files]
Source: "{#Package}\*"; Excludes: "gsp-daemon.exe,graspace-files.txt"; DestDir: "{app}\{#Version}"; Flags: recursesubdirs ignoreversion
Source: "{#Package}\graspace-files.txt"; DestDir: "{app}\{#Version}"; Flags: ignoreversion; BeforeInstall: StageManifest
; Finish the handoff after extraction but before Setup resolves shortcut and uninstall targets.
Source: "{#Package}\gsp-daemon.exe"; DestDir: "{app}\{#Version}"; Flags: ignoreversion; AfterInstall: Upgrade

[Tasks]
Name: "startmenuicon"; Description: "Create a &Start menu shortcut"
Name: "desktopicon"; Description: "Create a &desktop shortcut"; Flags: unchecked

[Icons]
Name: "{userprograms}\Graspace"; Filename: "{#GuiPath}"; WorkingDir: "{%USERPROFILE}"; Tasks: startmenuicon
Name: "{userdesktop}\Graspace"; Filename: "{#GuiPath}"; WorkingDir: "{%USERPROFILE}"; Tasks: desktopicon

[UninstallDelete]
Type: files; Name: "{app}\{#Version}\.graspace-installed"
Type: dirifempty; Name: "{app}\{#Version}"
Type: dirifempty; Name: "{app}"

[Code]
var
  Previous: String;
  Failed: Boolean;

function ActiveVersion(Param: String): String;
begin
  if Failed then Result := Previous else Result := '{#Version}';
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpSelectTasks) and (WizardForm.PrevAppDir <> '');
end;

// A reinstall must pass the same readiness check as a first upgrade.
procedure StageManifest;
begin
  RenameFile(ExpandConstant('{app}\{#Version}\.graspace-installed'),
             ExpandConstant('{app}\{#Version}\graspace-files.txt'));
end;

procedure Upgrade;
var
  Status: Integer;
  Daemon: String;
begin
  if not RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Graspace_is1',
                             'DisplayVersion', Previous) then Exit;
  Daemon := ExpandConstant('{app}\') + Previous + '\gsp-daemon.exe';
  if not FileExists(Daemon) then Exit;
  Failed := not Exec(ExpandConstant('{app}\{#Version}\gsp-daemon.exe'), '--upgrade "' + Daemon + '"',
                     ExpandConstant('{%USERPROFILE}'), SW_HIDE, ewWaitUntilTerminated, Status) or (Status <> 0);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not Failed then
    RenameFile(ExpandConstant('{app}\{#Version}\graspace-files.txt'),
               ExpandConstant('{app}\{#Version}\.graspace-installed'));
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if Failed and (CurPageID = wpFinished) then begin
    WizardForm.FinishedHeadingLabel.Caption := 'Could not update Graspace';
    WizardForm.FinishedLabel.Caption := 'Graspace is still on version ' + Previous + '.';
  end;
end;

function GetCustomSetupExitCode: Integer;
begin
  if Failed then Result := 1 else Result := 0;
end;
